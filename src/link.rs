//! Lets a second launch, or the top bar icon, reach the window that is open.

use iced::futures::channel::mpsc;
use socket::{Stream, bind, connect};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    Show,
    NewTask,
}

impl Request {
    fn code(self) -> u8 {
        match self {
            Request::Show => b's',
            Request::NewTask => b't',
        }
    }

    fn from_code(code: u8) -> Option<Self> {
        [Request::Show, Request::NewTask]
            .into_iter()
            .find(|r| r.code() == code)
    }
}

/// Next to the database, so there is one window per set of data.
pub fn path(database: &Path) -> PathBuf {
    database.with_file_name(if cfg!(unix) {
        "window.sock"
    } else {
        "window.port"
    })
}

/// True once an open window has taken the request.
pub fn send(path: &Path, request: Request) -> bool {
    let ask = || -> std::io::Result<bool> {
        let mut stream = connect(path)?;
        stream.set_read_timeout(Some(Duration::from_secs(2)))?;
        stream.write_all(&[request.code()])?;
        let mut answer = [0];
        stream.read_exact(&mut answer)?;
        Ok(answer == [request.code()])
    };
    ask().unwrap_or(false)
}

/// Requests from other launches, for as long as the receiver is kept.
// `Subscription::run_with` hands over exactly what it stores.
#[allow(clippy::ptr_arg)]
pub fn listen(path: &PathBuf) -> mpsc::UnboundedReceiver<Request> {
    let (sender, receiver) = mpsc::unbounded();
    match bind(path) {
        Ok(listener) => {
            std::thread::spawn(move || {
                for stream in listener.incoming().flatten() {
                    if let Some(request) = answer(stream)
                        && sender.unbounded_send(request).is_err()
                    {
                        return;
                    }
                }
            });
        }
        // The window works without it; launching again opens a second one.
        Err(error) => eprintln!("dayboard: {}: {error}", path.display()),
    }
    receiver
}

fn answer(mut stream: Stream) -> Option<Request> {
    stream.set_read_timeout(Some(Duration::from_secs(1))).ok()?;
    let mut code = [0];
    stream.read_exact(&mut code).ok()?;
    let request = Request::from_code(code[0])?;
    stream.write_all(&code).ok()?;
    Some(request)
}

#[cfg(unix)]
mod socket {
    use std::io::{ErrorKind, Result};
    use std::os::unix::net::UnixListener;
    pub use std::os::unix::net::UnixStream as Stream;
    use std::path::Path;

    pub fn connect(path: &Path) -> Result<Stream> {
        Stream::connect(path)
    }

    pub fn bind(path: &Path) -> Result<UnixListener> {
        match UnixListener::bind(path) {
            // Left behind by a window that is gone.
            Err(error)
                if error.kind() == ErrorKind::AddrInUse
                    && connect(path).is_err_and(|e| e.kind() == ErrorKind::ConnectionRefused) =>
            {
                std::fs::remove_file(path)?;
                UnixListener::bind(path)
            }
            result => result,
        }
    }
}

/// A port that only this computer can reach, with its number kept in the file.
#[cfg(not(unix))]
mod socket {
    use std::io::{Error, Result};
    pub use std::net::TcpStream as Stream;
    use std::net::{Ipv4Addr, TcpListener};
    use std::path::Path;

    pub fn connect(path: &Path) -> Result<Stream> {
        let port: u16 = std::fs::read_to_string(path)?
            .trim()
            .parse()
            .map_err(Error::other)?;
        Stream::connect((Ipv4Addr::LOCALHOST, port))
    }

    pub fn bind(path: &Path) -> Result<TcpListener> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        std::fs::write(path, listener.local_addr()?.port().to_string())?;
        Ok(listener)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_launch_reaches_the_open_window() {
        let dir = std::env::temp_dir().join(format!("dayboard-link-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = path(&dir.join("dayboard.db"));
        assert!(!send(&path, Request::Show), "nothing is open");

        // A socket file whose window has gone must not get in the way.
        drop(bind(&path).unwrap());
        assert!(path.exists() && !send(&path, Request::Show));

        let mut requests = listen(&path);
        for request in [Request::Show, Request::NewTask] {
            assert!(send(&path, request));
            let got =
                iced::futures::executor::block_on(iced::futures::StreamExt::next(&mut requests));
            assert_eq!(got, Some(request));
        }
        #[cfg(unix)]
        assert!(bind(&path).is_err(), "a live window keeps its socket");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
