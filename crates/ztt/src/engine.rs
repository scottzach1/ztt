//! Turns samples into text. The only file that knows transcribe.cpp.

use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

use transcribe_cpp::{
    Backend, CancelToken, Error, Feature, Model, ModelOptions, RunOptions, Session,
};
use ztt_core::catalog;
use ztt_core::config::Device;
use ztt_core::event::{Loaded, Model as About, Take, Transcript};

use crate::daemon::Message;
use crate::files;
use crate::wake::Outbox;

/// Some models cannot be cancelled in the middle.
const ENDING: Duration = Duration::from_secs(10);
/// All previews have 15 seconds. Shorter ones get silence at the end, because the driver
/// prepares shaders for each new length, which can take longer than the preview.
pub const PREVIEW: usize = 15 * 16_000;

enum Work {
    Load(String, Device),
    Transcribe(Vec<f32>, Vec<String>, CancelToken),
    /// The same for what was said so far.
    Preview(Take, Vec<f32>, Vec<String>, CancelToken),
}

/// Answers each piece of work with one message.
pub struct Engine {
    work: Option<mpsc::Sender<Work>>,
    /// Closes when the thread ends.
    end: mpsc::Receiver<()>,
    /// Of the last transcription or preview. Each has its own, so that a late `cancel` cannot hit the
    /// next one.
    token: CancelToken,
}

impl Engine {
    pub fn start(outbox: Outbox<Message>) -> Result<Self, String> {
        // They could quote what was said, and the journal is on disk.
        transcribe_cpp::disable_logging();
        let (work, orders) = mpsc::channel();
        let (alive, end) = mpsc::channel();
        std::thread::Builder::new()
            .name("engine".into())
            .spawn(move || {
                let _alive = alive;
                run(&orders, &outbox);
            })
            .map_err(|error| format!("cannot start the engine: {error}"))?;
        Ok(Self {
            work: Some(work),
            end,
            token: CancelToken::new(),
        })
    }

    pub fn load(&self, name: String, device: Device) {
        self.send(Work::Load(name, device));
    }

    pub fn transcribe(&mut self, samples: Vec<f32>, vocabulary: Vec<String>) {
        // A preview that nobody needs any more.
        self.token.cancel();
        self.token = CancelToken::new();
        self.send(Work::Transcribe(samples, vocabulary, self.token.clone()));
    }

    /// Of `PREVIEW` samples at most.
    pub fn preview(&mut self, take: Take, mut samples: Vec<f32>, vocabulary: Vec<String>) {
        samples.resize(PREVIEW, 0.0);
        self.token = CancelToken::new();
        let token = self.token.clone();
        self.send(Work::Preview(take, samples, vocabulary, token));
    }

    pub fn cancel(&self) {
        self.token.cancel();
    }

    pub fn is_cancelled(&self) -> bool {
        self.token.is_cancelled()
    }

    fn send(&self, work: Work) {
        // The thread only ends with the daemon.
        let _ = self.work.as_ref().map(|orders| orders.send(work));
    }
}

/// The driver can crash if the process ends while the thread still uses it.
impl Drop for Engine {
    fn drop(&mut self) {
        self.cancel();
        self.work = None;
        let end = self.end.recv_timeout(ENDING);
        if end == Err(mpsc::RecvTimeoutError::Timeout) {
            eprintln!("ztt: the engine does not stop, so ztt ends without it");
            std::process::abort();
        }
    }
}

/// A model that is ready.
struct Ready {
    session: Session,
    about: About,
    device: Device,
}

fn run(orders: &mpsc::Receiver<Work>, outbox: &Outbox<Message>) {
    // Only does something with the feature `modules`.
    if let Err(error) = transcribe_cpp::init_backends_default() {
        eprintln!("ztt: cannot load the engine's libraries: {error}");
    }
    let mut ready = None;
    for work in orders {
        outbox.send(match work {
            Work::Load(name, device) => {
                let error = replace(&mut ready, &name, device).err();
                Message::Loaded(Loaded {
                    model: ready.as_ref().map(|ready| ready.about.clone()),
                    error,
                })
            }
            Work::Transcribe(samples, vocabulary, token) => {
                Message::Transcribed(match &mut ready {
                    Some(ready) => transcribe(ready, &samples, vocabulary, &token),
                    None => Err("there is no model".into()),
                })
            }
            Work::Preview(take, samples, vocabulary, token) => {
                let ready = ready.as_mut();
                let result = ready.map(|it| transcribe(it, &samples, vocabulary, &token));
                // If it fails, so will the real one, which reports it.
                let text = result.and_then(Result::ok).map(|it| it.text);
                Message::Previewed(take, text)
            }
        });
    }
}

/// If the new model does not work, the old one stays or comes back.
fn replace(ready: &mut Option<Ready>, name: &str, device: Device) -> Result<(), String> {
    let path = files::model(name)?;
    if !path.is_file() {
        let advice = catalog::find(name).map(|_| format!(". Run `ztt model get {name}`"));
        return Err(format!(
            "there is no model at {}{}",
            path.display(),
            advice.unwrap_or_default()
        ));
    }
    let header = ModelOptions {
        metadata_only: true,
        ..ModelOptions::default()
    };
    Model::load_with(&path, &header).map_err(|error| format!("{name}: {error}"))?;
    // Both at once could be more than the memory of the GPU.
    let old = ready.take().map(|old| (old.about.name, old.device));
    match load(&path, name, device) {
        Ok(new) => {
            *ready = Some(new);
            Ok(())
        }
        Err(error) => {
            if let Some((name, device)) = old {
                let old = files::model(&name).and_then(|path| load(&path, &name, device));
                *ready = old
                    .inspect_err(|error| eprintln!("ztt: it does not come back: {error}"))
                    .ok();
            }
            Err(error)
        }
    }
}

fn load(path: &Path, name: &str, device: Device) -> Result<Ready, String> {
    let on_cpu = || warm(path, Backend::Cpu).map_err(|error| format!("{name}: {error}"));
    let mut on_gpu = false;
    let (session, problem) = match device {
        Device::Cpu => (on_cpu()?, None),
        // Not `Auto`, which would hide the reason.
        Device::Gpu => match warm(path, Backend::Vulkan) {
            Ok(session) => {
                on_gpu = true;
                (session, None)
            }
            Err(error) => {
                let problem = format!("cannot use the GPU: {error}");
                (on_cpu()?, Some(problem))
            }
        },
    };
    let model = session.model();
    let about = About {
        name: name.into(),
        device: model
            .device()
            .map_or_else(|_| model.backend(), |device| device.description),
        vocabulary: model.supports(Feature::Vocabulary),
        on_gpu,
        problem,
    };
    Ok(Ready {
        session,
        about,
        device,
    })
}

/// Six seconds of LibriSpeech (CC BY 4.0), as 16-bit samples.
const SPEECH: &[u8] = include_bytes!("speech.s16");

/// The first run on a GPU takes seconds, so it should not be somebody's dictation. Silence
/// would not do, because nothing is then written.
fn warm(path: &Path, backend: Backend) -> Result<Session, Error> {
    let options = ModelOptions {
        backend,
        ..ModelOptions::default()
    };
    let mut session = Model::load_with(path, &options)?.session()?;
    let (samples, _) = SPEECH.as_chunks();
    let samples = samples.iter().copied().map(i16::from_le_bytes);
    let mut samples: Vec<f32> = samples.map(|it| f32::from(it) / 32768.0).collect();
    session.run(&samples, &RunOptions::default())?;
    if backend == Backend::Vulkan {
        samples.resize(PREVIEW, 0.0);
        // Only for the shaders. Whisper may not like the silence.
        let _ = session.run(&samples, &RunOptions::default());
    }
    Ok(session)
}

fn transcribe(
    ready: &mut Ready,
    samples: &[f32],
    vocabulary: Vec<String>,
    token: &CancelToken,
) -> Result<Transcript, String> {
    let options = RunOptions {
        // The others would log that they ignore it.
        vocabulary: if ready.about.vocabulary {
            vocabulary
        } else {
            Vec::new()
        },
        ..RunOptions::default()
    };
    ready.session.set_cancel_token(token);
    let result = ready.session.run(samples, &options);
    ready.session.clear_cancel_token();
    match result {
        Ok(transcript) => Ok(Transcript {
            text: transcript.text,
            is_complete: true,
        }),
        Err(
            Error::OutputTruncated {
                partial: Some(partial),
                ..
            }
            | Error::OutputRepetition {
                partial: Some(partial),
                ..
            },
        ) => Ok(Transcript {
            text: partial.text,
            is_complete: false,
        }),
        Err(error) => Err(error.to_string()),
    }
}
