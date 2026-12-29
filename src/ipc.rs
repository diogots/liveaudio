//! Windows Single-Instance (Singleton) guard & local IPC bridge.
//!
//! Ensures only one `liveaudio.exe` instance runs per user session:
//! - Acquires an OS kernel named mutex (`Local\LiveAudio_SingleInstance_v1`).
//! - Primary instance binds a loopback TCP server on an ephemeral local port,
//!   persists the port to `%LOCALAPPDATA%\LiveAudio\ipc_port`, and forwards incoming
//!   file paths directly into the running player's execution queue.
//! - Secondary instances (e.g., double-clicking an MP3/WMA/WAV in Windows Explorer)
//!   forward their CLI file arguments to the primary instance and exit cleanly.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

#[cfg(windows)]
use windows::core::w;
#[cfg(windows)]
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
#[cfg(windows)]
use windows::Win32::System::Threading::CreateMutexW;

/// Message received by the primary instance from a secondary launch.
#[derive(Debug, Clone)]
pub enum IpcEvent {
    /// Bring the primary window to foreground.
    Focus,
    /// Enqueue (or play if stopped) audio files opened via Explorer / CLI.
    OpenFiles(Vec<PathBuf>),
}

/// Result of attempting to acquire the Singleton lock at startup.
pub enum InstanceRole {
    /// This process is the primary (only) instance. Keep `SingleInstanceGuard` alive until exit.
    Primary {
        guard: SingleInstanceGuard,
        rx: Receiver<IpcEvent>,
        wakeup_tx: Sender<Box<dyn Fn() + Send + 'static>>,
    },
    /// Another instance is already running; CLI args were forwarded cleanly.
    ForwardedToExisting,
}

/// Holds the Windows named mutex & cleans up the IPC port file on drop.
pub struct SingleInstanceGuard {
    #[cfg(windows)]
    mutex_handle: HANDLE,
    port_file: PathBuf,
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.port_file);
        #[cfg(windows)]
        unsafe {
            if !self.mutex_handle.is_invalid() {
                let _ = CloseHandle(self.mutex_handle);
            }
        }
    }
}

fn ipc_port_file_path() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("LiveAudio").join("ipc_port")
}

/// Collect audio file paths passed on the command line (e.g., Explorer "Open with").
pub fn collect_cli_file_args() -> Vec<PathBuf> {
    std::env::args_os()
        .skip(1)
        .map(PathBuf::from)
        .filter(|p| {
            // Skip flags (e.g., --something) and keep real file paths.
            !p.to_string_lossy().starts_with("--")
        })
        .collect()
}

/// Acquire the Singleton lock or forward `cli_files` to the already-running instance.
pub fn acquire_or_forward(cli_files: &[PathBuf]) -> InstanceRole {
    let port_file = ipc_port_file_path();

    #[cfg(windows)]
    let (mutex_handle, already_exists) = unsafe {
        match CreateMutexW(None, false, w!("Local\\LiveAudio_SingleInstance_v1")) {
            Ok(handle) => {
                let exists = GetLastError() == ERROR_ALREADY_EXISTS;
                (handle, exists)
            }
            Err(_) => (HANDLE::default(), false),
        }
    };

    #[cfg(not(windows))]
    let already_exists = false;

    if already_exists {
        if forward_to_primary(&port_file, cli_files).is_ok() {
            #[cfg(windows)]
            unsafe {
                if !mutex_handle.is_invalid() {
                    let _ = CloseHandle(mutex_handle);
                }
            }
            return InstanceRole::ForwardedToExisting;
        }
        // If forwarding failed (stale lock/startup race), retry briefly before giving up.
        thread::sleep(Duration::from_millis(150));
        if forward_to_primary(&port_file, cli_files).is_ok() {
            #[cfg(windows)]
            unsafe {
                if !mutex_handle.is_invalid() {
                    let _ = CloseHandle(mutex_handle);
                }
            }
            return InstanceRole::ForwardedToExisting;
        }
    }

    // Primary instance: start local loopback IPC listener.
    let (event_tx, event_rx) = mpsc::channel::<IpcEvent>();
    let (wakeup_reg_tx, wakeup_reg_rx) = mpsc::channel::<Box<dyn Fn() + Send + 'static>>();

    if let Ok(listener) = TcpListener::bind("127.0.0.1:0") {
        if let Ok(addr) = listener.local_addr() {
            if let Some(parent) = port_file.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let _ = fs::write(&port_file, addr.port().to_string());

            thread::Builder::new()
                .name("liveaudio-ipc-server".to_string())
                .spawn(move || {
                    run_ipc_server(listener, event_tx, wakeup_reg_rx);
                })
                .ok();
        }
    }

    InstanceRole::Primary {
        guard: SingleInstanceGuard {
            #[cfg(windows)]
            mutex_handle,
            port_file,
        },
        rx: event_rx,
        wakeup_tx: wakeup_reg_tx,
    }
}

fn clean_windows_verbatim_path(path: &std::path::Path) -> String {
    let raw = path.to_string_lossy();
    if let Some(rest) = raw.strip_prefix(r"\\?\") {
        if rest.len() >= 4
            && rest.is_char_boundary(4)
            && rest[..4].eq_ignore_ascii_case(r"UNC\")
        {
            return format!(r"\\{}", &rest[4..]);
        }
        return rest.to_string();
    }
    raw.into_owned()
}

fn forward_to_primary(port_file: &PathBuf, files: &[PathBuf]) -> Result<(), String> {
    let port_str = fs::read_to_string(port_file)
        .map_err(|e| format!("IPC port file unreadable: {e}"))?;
    let port: u16 = port_str
        .trim()
        .parse()
        .map_err(|e| format!("Invalid IPC port: {e}"))?;

    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(500))
        .map_err(|e| format!("IPC connect failed: {e}"))?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));

    if files.is_empty() {
        writeln!(stream, "FOCUS").map_err(|e| e.to_string())?;
    } else {
        for path in files {
            let abs = fs::canonicalize(path).unwrap_or_else(|_| path.clone());
            // Strip Windows extended-length prefixes (\\?\ and \\?\UNC\) for clean UI/Media Foundation/network paths.
            let clean = clean_windows_verbatim_path(&abs);
            writeln!(stream, "FILE:{clean}").map_err(|e| e.to_string())?;
        }
    }
    writeln!(stream, "END").map_err(|e| e.to_string())?;
    let _ = stream.flush();

    let mut reader = BufReader::new(stream);
    let mut ack = String::new();
    let _ = reader.read_line(&mut ack);
    Ok(())
}

fn run_ipc_server(
    listener: TcpListener,
    event_tx: Sender<IpcEvent>,
    wakeup_reg_rx: Receiver<Box<dyn Fn() + Send + 'static>>,
) {
    let mut wakeup_cb: Option<Box<dyn Fn() + Send + 'static>> = None;

    for conn in listener.incoming() {
        while let Ok(cb) = wakeup_reg_rx.try_recv() {
            wakeup_cb = Some(cb);
        }

        let Ok(mut stream) = conn else {
            continue;
        };
        let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));

        let mut files = Vec::new();
        let mut focus_only = false;

        {
            let reader = BufReader::new(&stream);
            for line in reader.lines().map_while(Result::ok) {
                if line == "END" {
                    break;
                } else if line == "FOCUS" {
                    focus_only = true;
                } else if let Some(path_str) = line.strip_prefix("FILE:") {
                    if !path_str.trim().is_empty() {
                        files.push(PathBuf::from(path_str.trim()));
                    }
                }
            }
        }

        let _ = writeln!(stream, "OK");
        let _ = stream.flush();

        if !files.is_empty() {
            if event_tx.send(IpcEvent::OpenFiles(files)).is_err() {
                break;
            }
            if let Some(ref cb) = wakeup_cb {
                cb();
            }
        } else if focus_only {
            if event_tx.send(IpcEvent::Focus).is_err() {
                break;
            }
            if let Some(ref cb) = wakeup_cb {
                cb();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ipc_loopback_forwards_files() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let port_file = std::env::temp_dir().join(format!("liveaudio_ipc_test_{port}"));
        fs::write(&port_file, port.to_string()).unwrap();

        let (tx, rx) = mpsc::channel();
        let (_wtx, wrx) = mpsc::channel();
        thread::spawn(move || run_ipc_server(listener, tx, wrx));

        let sample = vec![PathBuf::from("C:\\Shows\\musica_01.mp3")];
        forward_to_primary(&port_file, &sample).expect("forward must succeed");
        let _ = fs::remove_file(&port_file);

        let evt = rx.recv_timeout(Duration::from_secs(2)).expect("must receive IPC event");
        match evt {
            IpcEvent::OpenFiles(paths) => {
                assert_eq!(paths.len(), 1);
                assert!(paths[0].to_string_lossy().ends_with("musica_01.mp3"));
            }
            _ => panic!("expected OpenFiles event"),
        }
    }

    #[test]
    fn test_clean_windows_verbatim_path_preserves_unc_and_drive() {
        assert_eq!(
            clean_windows_verbatim_path(std::path::Path::new(r"\\?\C:\Shows\01.wav")),
            r"C:\Shows\01.wav"
        );
        assert_eq!(
            clean_windows_verbatim_path(std::path::Path::new(
                r"\\?\UNC\PC-MESA\Shows\Sexta\01.mp3"
            )),
            r"\\PC-MESA\Shows\Sexta\01.mp3"
        );
        assert_eq!(
            clean_windows_verbatim_path(std::path::Path::new(r"\\?\unc\nas\vs\setlist.json")),
            r"\\nas\vs\setlist.json"
        );
        assert_eq!(
            clean_windows_verbatim_path(std::path::Path::new(r"\\nas\vs\setlist.json")),
            r"\\nas\vs\setlist.json"
        );
    }
}
