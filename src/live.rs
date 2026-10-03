//! `view --live` and `view --serve`: keep a rendering current while the
//! model it came from is edited.
//!
//! **Watching.** Polls the modification time of `path` and every file the
//! last render loaded (imports, schemas), so editing a dependency counts.
//! Polling rather than a filesystem-events crate: one fewer dependency
//! (CLAUDE.md), and half a second is invisible when editing by hand. A
//! render that fails (YAML half-typed mid-edit) reports its diagnostics
//! and leaves the last good output in place; the next save tries again.
//!
//! **Output.** `--save-to` rewrites a *static* file atomically on every
//! change — it never refreshes a browser by itself. `--serve` is the
//! self-updating one: a small HTTP server on `127.0.0.1` (standard library
//! only, no new dependency) serves the page and a Server-Sent-Events
//! stream; the page listens, and reloads when the server announces a new
//! version. The server only ever binds the loopback interface and refuses
//! requests whose `Host` isn't `127.0.0.1`/`localhost`, so neither another
//! machine nor a hostile web page (DNS rebinding) can read your model's
//! rendering.

use crate::model::view::{ServedPage, html_page};
use crate::{ViewOptions, render_view_once, render_yaml, write_atomically};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, SystemTime};

const POLL: Duration = Duration::from_millis(500);
/// Pause after noticing a change, so an editor's write-then-rename (or a
/// formatter touching several files) has finished before we re-read.
const SETTLE: Duration = Duration::from_millis(150);
const KEEPALIVE: Duration = Duration::from_secs(15);

type FileStamp = Option<(SystemTime, u64)>;

fn stamp(path: &Path) -> FileStamp {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

/// Runs until the process is stopped (Ctrl-C).
pub fn run(path: &Path, options: &ViewOptions) -> ! {
    let server = options.serve.then(|| {
        Server::start(options.port.unwrap_or(0)).unwrap_or_else(|error| {
            eprintln!("failed to start the server: {error}");
            std::process::exit(1)
        })
    });

    let mut watched: Vec<PathBuf> = vec![path.to_path_buf()];
    let mut first = true;
    loop {
        match render_view_once(path, options) {
            Ok(rendered) => {
                watched = std::iter::once(path.to_path_buf())
                    .chain(rendered.loaded)
                    .collect();
                if let Some((shared, _)) = &server {
                    shared.update(Some(rendered.mermaid), None);
                }
                match &options.save_to {
                    Some(target) => match write_atomically(target, &rendered.text) {
                        Ok(()) => eprintln!("wrote {}", target.display()),
                        Err(error) => eprint!("{}", render_yaml(&error)),
                    },
                    None if server.is_none() => print!("{}", rendered.text),
                    None => {}
                }
            }
            Err(error) => {
                let message = render_yaml(&error);
                eprint!("{message}");
                if let Some((shared, _)) = &server {
                    shared.update(None, Some(message));
                }
            }
        }

        if first {
            first = false;
            if let Some((_, address)) = &server {
                let url = format!("http://{address}/");
                eprintln!("serving {url} — Ctrl-C to stop");
                if options.open {
                    open_browser(&url);
                }
            }
            eprintln!("watching {} file(s)", watched.len());
        }

        let before: Vec<FileStamp> = watched.iter().map(|p| stamp(p)).collect();
        loop {
            std::thread::sleep(POLL);
            if watched.iter().map(|p| stamp(p)).ne(before.iter().copied()) {
                std::thread::sleep(SETTLE);
                break;
            }
        }
    }
}

/// What the server shows, and a counter that changes whenever it does.
struct State {
    version: u64,
    /// Mermaid text of the last render that succeeded.
    mermaid: String,
    /// The most recent render's error, if it failed.
    error: Option<String>,
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

impl Shared {
    /// Records a render: `Some(mermaid)` is a success (clears any error),
    /// `None` keeps the last good diagram and shows `error` above it.
    fn update(&self, mermaid: Option<String>, error: Option<String>) {
        let mut state = self.state.lock().expect("state lock poisoned");
        if let Some(mermaid) = mermaid {
            state.mermaid = mermaid;
        }
        state.error = error;
        state.version += 1;
        self.changed.notify_all();
    }

    fn page(&self) -> String {
        let state = self.state.lock().expect("state lock poisoned");
        html_page(
            &state.mermaid,
            Some(&ServedPage {
                version: state.version,
                error: state.error.as_deref(),
            }),
        )
    }
}

struct Server;

impl Server {
    fn start(port: u16) -> std::io::Result<(Arc<Shared>, SocketAddr)> {
        let listener = TcpListener::bind(("127.0.0.1", port))?;
        let address = listener.local_addr()?;
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                version: 0,
                mermaid: String::new(),
                error: None,
            }),
            changed: Condvar::new(),
        });
        let accepting = Arc::clone(&shared);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let shared = Arc::clone(&accepting);
                std::thread::spawn(move || handle(stream, &shared));
            }
        });
        Ok((shared, address))
    }
}

struct Request {
    path: String,
    host: Option<String>,
}

fn read_request(stream: &mut TcpStream) -> Option<Request> {
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 1024];
    while !buffer.windows(4).any(|w| w == b"\r\n\r\n") {
        if buffer.len() > 8192 {
            return None;
        }
        let read = stream.read(&mut chunk).ok()?;
        if read == 0 {
            return None;
        }
        buffer.extend_from_slice(&chunk[..read]);
    }
    let text = String::from_utf8_lossy(&buffer);
    let mut lines = text.lines();
    let mut request_line = lines.next()?.split_whitespace();
    if request_line.next()? != "GET" {
        return None;
    }
    let path = request_line.next()?.to_string();
    let host = lines.find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.eq_ignore_ascii_case("host")
            .then(|| value.trim().to_string())
    });
    Some(Request { path, host })
}

fn handle(mut stream: TcpStream, shared: &Shared) {
    let Some(request) = read_request(&mut stream) else {
        let _ = respond(
            &mut stream,
            "400 Bad Request",
            "text/plain",
            "bad request\n",
        );
        return;
    };
    let host_name = request
        .host
        .as_deref()
        .and_then(|host| host.split(':').next())
        .unwrap_or("");
    if !matches!(host_name, "127.0.0.1" | "localhost") {
        let _ = respond(&mut stream, "403 Forbidden", "text/plain", "forbidden\n");
        return;
    }
    let route = request.path.split('?').next().unwrap_or("");
    let _ = match route {
        "/" => respond(
            &mut stream,
            "200 OK",
            "text/html; charset=utf-8",
            &shared.page(),
        ),
        "/events" => stream_events(&mut stream, shared),
        _ => respond(&mut stream, "404 Not Found", "text/plain", "not found\n"),
    };
}

fn respond(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &str,
) -> std::io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )?;
    stream.flush()
}

/// Server-Sent Events: announces the current version on connect, then
/// again each time it changes, with a comment line every 15s so idle
/// connections aren't dropped. Ends when the browser goes away (a write
/// fails).
fn stream_events(stream: &mut TcpStream, shared: &Shared) -> std::io::Result<()> {
    stream.set_read_timeout(None)?;
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\n\
         Connection: keep-alive\r\n\r\n"
    )?;
    let mut last_sent: Option<u64> = None;
    loop {
        let version = {
            let mut state = shared.state.lock().expect("state lock poisoned");
            if last_sent == Some(state.version) {
                state = shared
                    .changed
                    .wait_timeout(state, KEEPALIVE)
                    .expect("state lock poisoned")
                    .0;
            }
            state.version
        };
        if last_sent == Some(version) {
            write!(stream, ": keepalive\n\n")?;
        } else {
            write!(stream, "data: {version}\n\n")?;
        }
        stream.flush()?;
        last_sent = Some(version);
    }
}

/// Opens `url` in the default browser — the same thing Jupyter does, via
/// the platform's own launcher.
fn open_browser(url: &str) {
    let launcher: (&str, &[&str]) = if cfg!(target_os = "macos") {
        ("open", &[])
    } else if cfg!(target_os = "windows") {
        ("cmd", &["/C", "start", ""])
    } else {
        ("xdg-open", &[])
    };
    let result = std::process::Command::new(launcher.0)
        .args(launcher.1)
        .arg(url)
        .spawn();
    if result.is_err() {
        eprintln!("couldn't open a browser — visit {url}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn get(address: SocketAddr, path: &str, host: &str) -> String {
        let mut stream = TcpStream::connect(address).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        write!(stream, "GET {path} HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
        let mut response = String::new();
        let _ = stream.read_to_string(&mut response);
        response
    }

    #[test]
    fn serves_the_page_and_refuses_foreign_hosts_and_unknown_paths() {
        let (shared, address) = Server::start(0).unwrap();
        shared.update(Some("flowchart TD\n".to_string()), None);

        let page = get(address, "/", "127.0.0.1");
        assert!(page.starts_with("HTTP/1.1 200 OK"));
        assert!(page.contains("flowchart TD"));
        assert!(page.contains("const mine = 1;"));

        assert!(get(address, "/", "evil.example").starts_with("HTTP/1.1 403"));
        assert!(get(address, "/nope", "localhost").starts_with("HTTP/1.1 404"));
    }

    #[test]
    fn a_failed_render_keeps_the_last_good_diagram_and_shows_the_error() {
        let (shared, address) = Server::start(0).unwrap();
        shared.update(Some("flowchart TD\n  a\n".to_string()), None);
        shared.update(None, Some("broken yaml".to_string()));

        let page = get(address, "/", "127.0.0.1");
        assert!(page.contains("flowchart TD"), "last good diagram stays");
        assert!(page.contains("broken yaml"), "error is shown");
        assert!(page.contains("const mine = 2;"), "and the version moved on");
    }

    #[test]
    fn the_event_stream_announces_the_current_version_then_changes() {
        let (shared, address) = Server::start(0).unwrap();
        shared.update(Some(String::new()), None);

        let mut stream = TcpStream::connect(address).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        write!(stream, "GET /events HTTP/1.1\r\nHost: localhost\r\n\r\n").unwrap();

        let mut seen = String::new();
        let mut chunk = [0u8; 256];
        while !seen.contains("data: 1\n\n") {
            let n = stream.read(&mut chunk).unwrap();
            seen.push_str(&String::from_utf8_lossy(&chunk[..n]));
        }
        shared.update(Some("x".to_string()), None);
        while !seen.contains("data: 2\n\n") {
            let n = stream.read(&mut chunk).unwrap();
            seen.push_str(&String::from_utf8_lossy(&chunk[..n]));
        }
        assert!(seen.contains("text/event-stream"));
    }
}
