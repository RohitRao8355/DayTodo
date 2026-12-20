//! Where each system keeps an app's files.

use std::path::PathBuf;

const APP: &str = "dayboard";

fn variable(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

/// The task database.
pub fn data() -> Option<PathBuf> {
    variable("XDG_DATA_HOME")
        .or_else(|| home(".local/share"))
        .map(|dir| dir.join(APP))
}

/// The GitLab connection.
pub fn config() -> Option<PathBuf> {
    variable("XDG_CONFIG_HOME")
        .or_else(|| home(".config"))
        .map(|dir| dir.join(APP))
}

#[cfg(windows)]
fn home(_: &str) -> Option<PathBuf> {
    variable("APPDATA")
}

#[cfg(target_os = "macos")]
fn home(_: &str) -> Option<PathBuf> {
    Some(variable("HOME")?.join("Library/Application Support"))
}

#[cfg(not(any(windows, target_os = "macos")))]
fn home(folder: &str) -> Option<PathBuf> {
    Some(variable("HOME")?.join(folder))
}
