//! `ztt`: the commands and the background process.
#![forbid(unsafe_code)]

mod appearance;
mod cli;
mod client;
mod daemon;
mod engine;
mod files;
mod font;
mod models;
mod orb;
mod pick;
mod programs;
mod recorder;
mod socket;
mod typist;
mod volume;
mod wake;
mod window;

use std::process::ExitCode;

use rustix::process::{DumpableBehavior, Resource, Rlimit, set_dumpable_behavior, setrlimit};

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() -> ExitCode {
    // The commands too, as some of them get the history.
    let result = protect_memory().map_err(Into::into);
    match result.and_then(|()| cli::run(std::env::args_os().skip(1))) {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => {
            eprintln!("ztt: {}", failure.message);
            ExitCode::from(failure.code)
        }
    }
}

/// Nothing that was said may reach the disk, not even if ztt crashes.
fn protect_memory() -> Result<(), String> {
    set_dumpable_behavior(DumpableBehavior::NotDumpable)
        .and_then(|()| {
            // Also for the programs that ztt starts, which are dumpable again. `parec` hears
            // the same, and the menu gets the history.
            let none = Rlimit {
                current: Some(0),
                maximum: Some(0),
            };
            setrlimit(Resource::Core, none)
        })
        .map_err(|error| format!("cannot turn off core dumps: {error}"))?;
    // The message of a panic can quote a text, and the journal is on disk.
    std::panic::set_hook(Box::new(|panic| match panic.location() {
        Some(place) => eprintln!("ztt: crashed at {place}"),
        None => eprintln!("ztt: crashed"),
    }));
    Ok(())
}
