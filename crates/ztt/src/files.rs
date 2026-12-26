//! Where ztt's files are.

use std::ffi::OsString;
use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;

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
    let file = format!("ztt/models/{name}.gguf");
    Ok(in_home("XDG_DATA_HOME", ".local/share")?.join(file))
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

pub fn compositor() -> Result<PathBuf, String> {
    Ok(runtime_dir()?.join(display()?))
}

/// The defaults if there is no file.
pub fn read_config() -> Result<Config, String> {
    let path = in_home("XDG_CONFIG_HOME", ".config")?.join("ztt/config.toml");
    let text = match fs::read_to_string(&path) {
        Err(error) if error.kind() == ErrorKind::NotFound => String::new(),
        result => result.map_err(|error| format!("{}: {error}", path.display()))?,
    };
    Config::parse(&text).map_err(|error| format!("{}: {error}", path.display()))
}
