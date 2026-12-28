//! Where ztt's files are.

use std::ffi::OsString;
use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use rustix::process::getuid;
use ztt_core::config::Config;

fn variable(name: &str) -> Option<OsString> {
    std::env::var_os(name).filter(|value| !value.is_empty())
}

fn folder(name: &str) -> Option<PathBuf> {
    variable(name)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

fn in_home(variable: &str, default: &str) -> Result<PathBuf, String> {
    folder(variable)
        .or_else(|| folder("HOME").map(|home| home.join(default)))
        .ok_or_else(|| "HOME is not an absolute path".into())
}

/// `name` has to be one that the config accepts.
pub fn model(name: &str) -> Result<PathBuf, String> {
    Ok(models()?.join(format!("{name}.gguf")))
}

pub fn models() -> Result<PathBuf, String> {
    Ok(in_home("XDG_DATA_HOME", ".local/share")?.join("ztt/models"))
}

fn runtime_dir() -> Result<PathBuf, String> {
    folder("XDG_RUNTIME_DIR").ok_or_else(|| "XDG_RUNTIME_DIR is not an absolute path".into())
}

/// The name of the compositor's socket. It names ztt's too, so it cannot be a path, which
/// would put that outside of the private folder.
fn display() -> Result<String, String> {
    variable("WAYLAND_DISPLAY")
        .and_then(|name| name.into_string().ok())
        .filter(|name| !name.contains('/'))
        .ok_or_else(|| "WAYLAND_DISPLAY is not a plain name".into())
}

/// The socket of this session, in a folder of its own.
pub fn socket() -> Result<PathBuf, String> {
    Ok(runtime_dir()?
        .join("ztt")
        .join(format!("{}.sock", display()?)))
}

/// How loud it was before a recording, next to the socket.
pub fn volume() -> Result<PathBuf, String> {
    Ok(socket()?.with_extension("volume"))
}

pub fn compositor() -> Result<PathBuf, String> {
    Ok(runtime_dir()?.join(display()?))
}

pub fn config() -> Result<PathBuf, String> {
    Ok(in_home("XDG_CONFIG_HOME", ".config")?.join("ztt/config.toml"))
}

/// Fails if others can use the folder, or put another one in its place.
pub fn check_private(folder: &Path) -> Result<(), String> {
    let is_private = fs::symlink_metadata(folder).is_ok_and(|found| {
        found.is_dir() && found.uid() == getuid().as_raw() && found.mode() & 0o077 == 0
    });
    is_private
        .then_some(())
        .ok_or_else(|| format!("{} is not a folder for you alone", folder.display()))
}

/// Empty if there is no file.
pub fn read(path: &Path) -> Result<String, String> {
    match fs::read_to_string(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(String::new()),
        result => result.map_err(|error| format!("{}: {error}", path.display())),
    }
}

/// The defaults if there is no file.
pub fn read_config() -> Result<Config, String> {
    let path = config()?;
    Config::parse(&read(&path)?).map_err(|error| format!("{}: {error}", path.display()))
}
