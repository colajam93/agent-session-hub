use std::io::Read;
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_millis(10);

pub struct Output {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
}

pub fn run(bin: &Path, args: &[&str], deadline: Instant) -> Option<Output> {
    if Instant::now() >= deadline {
        return None;
    }
    let mut command = Command::new(bin);
    let drive = Path::new("/mnt/c");
    if drive.is_dir() {
        command.current_dir(drive);
    }
    let mut child = command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut pipe = child.stdout.take()?;
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = tx.send(pipe.read_to_end(&mut buf).map(|_| buf));
    });
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let left = deadline.saturating_duration_since(Instant::now());
                let stdout = rx.recv_timeout(left).ok()?.ok()?;
                return Some(Output { status, stdout });
            }
            Ok(None) if Instant::now() < deadline => std::thread::sleep(POLL),
            _ => {
                let _ = child.kill();
                std::thread::spawn(move || child.wait());
                return None;
            }
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn sh(script: &str, limit: Duration) -> (Option<Output>, Duration) {
        let start = Instant::now();
        let out = run(Path::new("/bin/sh"), &["-c", script], start + limit);
        (out, start.elapsed())
    }

    #[test]
    fn output_larger_than_a_pipe_is_read_to_the_end() {
        let (out, _) = sh("head -c 300000 /dev/zero; exit 3", Duration::from_secs(10));
        let out = out.unwrap();
        assert_eq!(out.stdout.len(), 300_000);
        assert_eq!(out.status.code(), Some(3));
    }

    #[test]
    fn a_command_that_hangs_is_given_up_at_the_deadline() {
        let (out, took) = sh("echo partial; exec sleep 30", Duration::from_millis(200));
        assert!(out.is_none());
        assert!(took < Duration::from_secs(5), "{took:?}");
    }

    #[test]
    fn a_child_that_keeps_the_pipe_open_does_not_block() {
        let (out, took) = sh("sleep 8 & echo done", Duration::from_millis(200));
        assert!(out.is_none());
        assert!(took < Duration::from_secs(5), "{took:?}");
    }

    #[test]
    fn nothing_is_started_after_the_deadline() {
        let (out, _) = sh("exit 0", Duration::ZERO);
        assert!(out.is_none());
    }
}
