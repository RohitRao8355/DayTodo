//! Where each system keeps an app's files.

use std::path::PathBuf;

const APP: &str = "daytodo";
/// The name before 0.4.0; its folders are moved over once.
const OLD: &str = "dayboard";

fn variable(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

/// The task database.
pub fn data() -> Option<PathBuf> {
    variable("XDG_DATA_HOME")
        .or_else(|| home(".local/share"))
        .map(moved)
}

/// The GitLab and Jira connections.
pub fn config() -> Option<PathBuf> {
    variable("XDG_CONFIG_HOME")
        .or_else(|| home(".config"))
        .map(moved)
}

/// `parent/daytodo`, first moving `parent/dayboard` there if only that exists.
/// Its files are renamed before the folder moves, so a second copy of the app
/// starting at the same time never finds the new folder without its database.
fn moved(parent: PathBuf) -> PathBuf {
    let dir = parent.join(APP);
    let old = parent.join(OLD);
    if !dir.exists() && old.is_dir() {
        for folder in [old.clone(), old.join("backups")] {
            for file in std::fs::read_dir(folder).into_iter().flatten().flatten() {
                let name = file.file_name().to_string_lossy().into_owned();
                if let Some(rest) = name.strip_prefix(OLD) {
                    let _ = std::fs::rename(
                        file.path(),
                        file.path().with_file_name(format!("{APP}{rest}")),
                    );
                }
            }
        }
        let _ = std::fs::rename(&old, &dir);
    }
    dir
}

#[cfg(test)]
mod tests {
    #[test]
    fn moves_the_old_folder() {
        let parent = std::env::temp_dir().join(format!("daytodo-paths-{}", std::process::id()));
        let old = parent.join("dayboard");
        std::fs::create_dir_all(old.join("backups")).unwrap();
        for file in [
            "dayboard.db",
            "gitlab.json",
            "backups/dayboard-2026-12-01.db",
        ] {
            std::fs::write(old.join(file), file).unwrap();
        }
        let dir = super::moved(parent.clone());
        assert_eq!(dir, parent.join("daytodo"));
        assert!(!old.exists());
        assert_eq!(
            std::fs::read_to_string(dir.join("daytodo.db")).unwrap(),
            "dayboard.db"
        );
        assert!(dir.join("gitlab.json").exists());
        assert!(dir.join("backups/daytodo-2026-12-01.db").exists());
        // A new folder is left alone, even if an old one turns up again.
        std::fs::create_dir_all(&old).unwrap();
        assert_eq!(super::moved(parent.clone()), dir);
        assert!(old.exists());
        std::fs::remove_dir_all(parent).unwrap();
    }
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
