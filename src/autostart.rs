//! Opening the window when you log in: an autostart entry on Linux, a launch
//! agent on Mac, and a Run value in the registry on Windows.

use std::path::Path;

/// Whether the window opens at login.
pub fn on() -> bool {
    imp::on()
}

/// Opens this copy of the app at login, or stops doing so.
pub fn set(on: bool) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    imp::set(on, &exe)
}

/// Writes `text` to `file`, or removes the file when there is none.
#[cfg_attr(windows, allow(dead_code))]
fn write(file: &Path, text: Option<String>) -> Result<(), String> {
    let result = match text {
        Some(text) => file
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(file, text)),
        None => match std::fs::remove_file(file) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            other => other,
        },
    };
    result.map_err(|e| format!("{}: {e}", file.display()))
}

#[cfg(not(windows))]
mod imp {
    use std::path::{Path, PathBuf};

    pub fn on() -> bool {
        file().is_some_and(|f| f.exists())
    }

    pub fn set(on: bool, exe: &Path) -> Result<(), String> {
        let file = file().ok_or("no home folder was found")?;
        super::write(&file, on.then(|| text(exe)))
    }

    fn home() -> Option<PathBuf> {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    }

    #[cfg(not(target_os = "macos"))]
    fn file() -> Option<PathBuf> {
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| Some(home()?.join(".config")))?;
        Some(config.join("autostart/daytodo.desktop"))
    }

    #[cfg(not(target_os = "macos"))]
    pub fn text(exe: &Path) -> String {
        // Desktop entries quote with "…" and escape these four with a backslash.
        let mut quoted = String::new();
        for c in exe.display().to_string().chars() {
            if matches!(c, '"' | '`' | '$' | '\\') {
                quoted.push('\\');
            }
            quoted.push(c);
        }
        format!(
            "[Desktop Entry]\nType=Application\nName=Daytodo\nExec=\"{quoted}\"\n\
             Icon=daytodo\nX-GNOME-Autostart-enabled=true\n"
        )
    }

    #[cfg(target_os = "macos")]
    fn file() -> Option<PathBuf> {
        Some(home()?.join("Library/LaunchAgents/io.github.rohitrao8355.daytodo.plist"))
    }

    #[cfg(target_os = "macos")]
    pub fn text(exe: &Path) -> String {
        let exe = exe
            .display()
            .to_string()
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
             \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
             <plist version=\"1.0\"><dict>\n\
             <key>Label</key><string>io.github.rohitrao8355.daytodo</string>\n\
             <key>ProgramArguments</key><array><string>{exe}</string></array>\n\
             <key>RunAtLoad</key><true/>\n\
             </dict></plist>\n"
        )
    }
}

#[cfg(windows)]
mod imp {
    use std::os::windows::process::CommandExt;
    use std::path::Path;
    use std::process::{Command, Output};

    const KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

    fn reg(args: &[&str]) -> std::io::Result<Output> {
        // CREATE_NO_WINDOW, so no console flashes up.
        Command::new("reg")
            .args(args)
            .creation_flags(0x0800_0000)
            .output()
    }

    pub fn on() -> bool {
        reg(&["query", KEY, "/v", "Daytodo"]).is_ok_and(|out| out.status.success())
    }

    pub fn set(on: bool, exe: &Path) -> Result<(), String> {
        let exe = format!("\"{}\"", exe.display());
        let out = if on {
            reg(&[
                "add", KEY, "/v", "Daytodo", "/t", "REG_SZ", "/d", &exe, "/f",
            ])
        } else {
            reg(&["delete", KEY, "/v", "Daytodo", "/f"])
        }
        .map_err(|e| e.to_string())?;
        // Deleting a value that is not there fails, and is fine.
        if out.status.success() || !on {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
        }
    }
}

#[cfg(all(test, not(windows)))]
mod tests {
    use std::path::Path;

    #[test]
    fn writes_and_removes_the_entry() {
        let dir = std::env::temp_dir().join(format!("daytodo-autostart-{}", std::process::id()));
        let file = dir.join("autostart/daytodo.desktop");
        let text = super::imp::text(Path::new("/opt/My Apps/day$todo"));
        super::write(&file, Some(text)).unwrap();
        let written = std::fs::read_to_string(&file).unwrap();
        #[cfg(not(target_os = "macos"))]
        assert!(
            written.contains("Exec=\"/opt/My Apps/day\\$todo\"\n"),
            "{written}"
        );
        #[cfg(target_os = "macos")]
        assert!(
            written.contains("<string>/opt/My Apps/day$todo</string>"),
            "{written}"
        );
        super::write(&file, None).unwrap();
        assert!(!file.exists());
        // Turning it off twice is fine.
        super::write(&file, None).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }
}
