//! Listing, downloading and choosing models. Only commands do this, not the daemon, which
//! has no network.

use std::fs::{self, File, TryLockError};
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use ztt_core::catalog::{self, CATALOG, Entry};
use ztt_core::config::{check_model_name, with_model};
use ztt_core::message::Command;

use crate::{client, files, programs};

pub fn list() -> Result<(), String> {
    let config = files::read_config()?;
    let line = |name: &str, about: &str| {
        let mark = if name == config.model { '*' } else { ' ' };
        client::print(format!("{mark} {name:<27} {about}").trim_end())
    };
    for entry in &CATALOG {
        let state = if files::model(entry.name)?.is_file() {
            "here"
        } else {
            ""
        };
        let size = (entry.size + 500_000) / 1_000_000;
        let about = format!(
            "{:<14}{size:>4} MB  {:<27}{state}",
            entry.languages, entry.licence
        );
        line(entry.name, &about)?;
    }
    let mut own = own_models()?;
    own.sort();
    own.iter().try_for_each(|name| line(name, "your own"))?;
    if catalog::find(&config.model).is_some() || own.contains(&config.model) {
        Ok(())
    } else {
        line(&config.model, "there is no such file")
    }
}

/// Files that the user put there.
fn own_models() -> Result<Vec<String>, String> {
    let folder = files::models()?;
    let entries = match fs::read_dir(&folder) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        result => result.map_err(|error| format!("{}: {error}", folder.display()))?,
    };
    let names = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.path().is_file())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter_map(|file| file.strip_suffix(".gguf").map(String::from))
        .filter(|name| check_model_name(name).is_ok() && catalog::find(name).is_none());
    Ok(names.collect())
}

pub fn get(name: &str) -> Result<(), String> {
    let entry = catalog::find(name)
        .ok_or_else(|| format!("{name} is not one of those in `ztt model list`"))?;
    fetch(entry, &files::models()?, |file| download(entry, file))?;
    client::print(&format!("Switch to it with `ztt model use {name}`"))
}

/// Puts the model into the folder, unless it is there. `fill` writes it to a file.
fn fetch(
    entry: &Entry,
    folder: &Path,
    fill: impl FnOnce(File) -> Result<(), String>,
) -> Result<(), String> {
    let failed = |path: &Path, error: io::Error| format!("{}: {error}", path.display());
    fs::create_dir_all(folder).map_err(|error| failed(folder, error))?;
    // One download at a time, until the end of this function. The file always stays, as
    // others could otherwise lock one that is gone. No model can have such a name, with a dot.
    let lock = folder.join(".lock");
    let mut options = File::options();
    options.write(true).create(true).truncate(false);
    let locked = options.open(&lock).map_err(|error| failed(&lock, error))?;
    locked.try_lock().map_err(|error| match error {
        TryLockError::WouldBlock => "another download is running".into(),
        TryLockError::Error(error) => failed(&lock, error),
    })?;

    let path = folder.join(format!("{}.gguf", entry.name));
    if path.exists() {
        return check(&path, entry).map_err(|error| {
            format!("{error}, but was there already. Delete it first to download it again")
        });
    }
    let part = folder.join(".part");
    // A new file, as the `curl` of a download that was killed may still write to the old one.
    let _ = fs::remove_file(&part);
    let result = File::create_new(&part)
        .map_err(|error| failed(&part, error))
        .and_then(fill)
        .and_then(|()| check(&part, entry))
        .and_then(|()| fs::rename(&part, &path).map_err(|error| failed(&path, error)));
    if result.is_err() {
        let _ = fs::remove_file(&part);
    }
    result
}

fn download(entry: &Entry, file: File) -> Result<(), String> {
    let mut curl =
        programs::curl(&entry.url(), entry.size, file).map_err(|error| format!("curl: {error}"))?;
    #[allow(clippy::disallowed_methods, reason = "a command may wait")]
    let status = curl.wait().map_err(|error| format!("curl: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("the download failed: curl ended with {status}"))
    }
}

fn check(path: &Path, entry: &Entry) -> Result<(), String> {
    let failed = |error: io::Error| format!("{}: {error}", path.display());
    let mut file = File::open(path).map_err(failed)?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 1 << 20];
    loop {
        match file.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => hash.update(&buffer[..count]),
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) => return Err(failed(error)),
        }
    }
    let hash: String = hash
        .finalize()
        .iter()
        .map(|it| format!("{it:02x}"))
        .collect();
    if hash == entry.sha256 {
        file.sync_all().map_err(failed)
    } else {
        Err(format!("{} has the wrong checksum", path.display()))
    }
}

/// The config only changes once the daemon could load the model.
pub fn choose(name: &str) -> Result<(), String> {
    check_model_name(name)?;
    let path = files::config()?;
    // Before the daemon does anything, as this can be refused too.
    changed(&path, name)?;
    client::run(&Command::Use(name.into()))?;
    remember(&path, name).map_err(|error| {
        format!("{name} is loaded, but not in the config, so only until ztt restarts. {error}")
    })
}

/// The file behind the config, and its text with another model.
fn changed(path: &Path, name: &str) -> Result<(PathBuf, String), String> {
    let failed = |error: String| format!("{}: {error}", path.display());
    // It can be a link to where the user keeps all their configs.
    let file = if path.is_symlink() {
        path.canonicalize()
            .map_err(|error| failed(error.to_string()))?
    } else {
        path.to_owned()
    };
    let text = with_model(&files::read(&file)?, name).map_err(failed)?;
    Ok((file, text))
}

/// Reads the config again, as the user may have changed it while the model was loaded.
fn remember(path: &Path, name: &str) -> Result<(), String> {
    let (file, text) = changed(path, name)?;
    replace(&file, &text).map_err(|error| format!("{}: {error}", path.display()))
}

/// Nobody ever sees half a file.
fn replace(path: &Path, text: &str) -> io::Result<()> {
    let folder = path.parent().ok_or(ErrorKind::InvalidInput)?;
    fs::create_dir_all(folder)?;
    let mode = fs::metadata(path).map_or(0o644, |old| old.permissions().mode() & 0o777);
    let new = folder.join(format!(".config.toml.{}", std::process::id()));
    // `create_new`, so that it never writes to something that is there, such as a link.
    let mut options = File::options();
    let mut file = options.write(true).create_new(true).mode(mode).open(&new)?;
    let result = file
        .write_all(text.as_bytes())
        .and_then(|()| file.sync_all())
        .and_then(|()| fs::rename(&new, path));
    if result.is_err() {
        let _ = fs::remove_file(&new);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder for one test, and a model that is only `hello`.
    fn prepare(name: &str) -> (PathBuf, Entry) {
        let folder = std::env::temp_dir().join(format!("ztt-unit-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let mut entry = CATALOG[0];
        entry.sha256 = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";
        (folder, entry)
    }

    fn write(text: &str) -> impl FnOnce(File) -> Result<(), String> {
        move |mut file| file.write_all(text.as_bytes()).map_err(|it| it.to_string())
    }

    fn files_in(folder: &Path) -> Vec<String> {
        let entries = fs::read_dir(folder).unwrap();
        let mut names: Vec<_> = entries
            .map(|it| it.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn keeps_only_the_right_model() {
        let (folder, entry) = prepare("right");
        assert!(fetch(&entry, &folder, write("hallo")).is_err());
        assert!(fetch(&entry, &folder, |_| Err("no".into())).is_err());
        assert_eq!(files_in(&folder), [".lock"]);
        // From a download that was interrupted.
        let mut old = File::create(folder.join(".part")).unwrap();
        old.write_all(b"a longer text").unwrap();
        assert_eq!(fetch(&entry, &folder, write("hello")), Ok(()));
        // Its `curl` could still be there.
        old.write_all(b"and more").unwrap();
        let model = format!("{}.gguf", entry.name);
        assert_eq!(files_in(&folder), [".lock", &model]);
        assert_eq!(fs::read_to_string(folder.join(&model)).unwrap(), "hello");

        let never = |_| panic!("it is there already");
        assert_eq!(fetch(&entry, &folder, never), Ok(()));
        fs::write(folder.join(&model), "mine").unwrap();
        assert!(fetch(&entry, &folder, never).is_err());
        assert_eq!(fs::read_to_string(folder.join(&model)).unwrap(), "mine");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn one_download_at_a_time() {
        let (folder, entry) = prepare("once");
        let result = fetch(&entry, &folder, |file| {
            let second = fetch(&entry, &folder, |_| panic!("two at once"));
            assert_eq!(second, Err("another download is running".into()));
            write("hello")(file)
        });
        assert_eq!(result, Ok(()));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn replaces_a_config_and_leaves_nothing_else() {
        let (folder, _) = prepare("config");
        let config = folder.join("ztt/config.toml");
        remember(&config, "a").unwrap();
        fs::set_permissions(&config, fs::Permissions::from_mode(0o600)).unwrap();
        // What else changed meanwhile stays.
        fs::write(&config, "model = \"a\"\nhistory = 3\n").unwrap();
        remember(&config, "b").unwrap();
        let text = fs::read_to_string(&config).unwrap();
        assert_eq!(text, "model = \"b\"\nhistory = 3\n");
        let mode = fs::metadata(&config).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert_eq!(files_in(&folder.join("ztt")), ["config.toml"]);

        // A link to nothing is a mistake that the user should see.
        fs::remove_file(&config).unwrap();
        std::os::unix::fs::symlink("nowhere", &config).unwrap();
        assert!(changed(&config, "c").is_err());
        assert!(remember(&config, "c").is_err());
        assert!(config.is_symlink());
        fs::remove_dir_all(folder).unwrap();
    }
}
