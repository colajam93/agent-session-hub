#![cfg(unix)]

use std::io::{BufRead, BufReader};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn assert_ctrl_c_stops_server(ignore_sigint: bool) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_agent-session-hub"));
    command.args(["--no-open", "--port", "0"])
        .env("SHELL", "/bin/false")
        .env("CCS_CAN_TERMINAL", "0")
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());
    unsafe {
        command.pre_exec(move || {
            libc::signal(libc::SIGINT, if ignore_sigint { libc::SIG_IGN } else { libc::SIG_DFL });
            Ok(())
        });
    }
    let mut server = Server(command.spawn().unwrap());
    let stdout = server.0.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        BufReader::new(stdout).read_line(&mut line).unwrap();
        let _ = tx.send(line);
    });
    let ready = rx.recv_timeout(Duration::from_secs(10)).expect("server did not start");
    assert!(ready.contains("live server:"), "{ready}");
    assert_eq!(unsafe { libc::kill(server.0.id() as libc::pid_t, libc::SIGINT) }, 0);
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(status) = server.0.try_wait().unwrap() {
            assert!(status.success(), "server did not shut down cleanly: {status}");
            break;
        }
        assert!(Instant::now() < deadline, "server did not stop after Ctrl+C");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn ctrl_c_shuts_down_server() {
    assert_ctrl_c_stops_server(false);
}

#[test]
fn ctrl_c_shuts_down_server_when_sigint_was_ignored_by_parent() {
    assert_ctrl_c_stops_server(true);
}

#[test]
fn ghq_probe_does_not_steal_terminal_ctrl_c() {
    use std::fs::{self, File};
    use std::io::Write;
    use std::os::fd::FromRawFd;
    use std::os::unix::fs::PermissionsExt;

    if !std::path::Path::new("/bin/zsh").exists() {
        eprintln!("skipping zsh job-control regression: /bin/zsh is unavailable");
        return;
    }
    struct Scratch(std::path::PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
    }
    let scratch = Scratch(std::env::temp_dir().join(format!("ash-shutdown-{}", std::process::id())));
    fs::create_dir(&scratch.0).unwrap();
    let shell = scratch.0.join("shell");
    let ghq = scratch.0.join("ghq");
    let done = scratch.0.join("done");
    fs::write(&shell, "#!/bin/sh\nexec /bin/zsh -df \"$@\"\n").unwrap();
    fs::write(&ghq, "#!/bin/sh\ncase $1 in\nroot) echo /tmp;;\nlist) : > \"$PROBE_DONE\";;\nesac\n").unwrap();
    for path in [&shell, &ghq] {
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    let (mut master, mut slave) = (-1, -1);
    assert_eq!(unsafe {
        libc::openpty(&mut master, &mut slave, std::ptr::null_mut(), std::ptr::null(), std::ptr::null())
    }, 0);
    let mut master = unsafe { File::from_raw_fd(master) };
    let slave = unsafe { File::from_raw_fd(slave) };
    let mut command = Command::new(env!("CARGO_BIN_EXE_agent-session-hub"));
    command.args(["--no-open", "--port", "0"])
        .env("SHELL", &shell)
        .env("PATH", &scratch.0)
        .env("PROBE_DONE", &done)
        .env("CCS_CAN_TERMINAL", "0")
        .stdin(slave.try_clone().unwrap())
        .stdout(slave.try_clone().unwrap())
        .stderr(slave);
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() == -1 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut server = Server(command.spawn().unwrap());
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done.exists() {
        assert!(server.0.try_wait().unwrap().is_none(), "server exited during startup");
        assert!(Instant::now() < deadline, "ghq probe did not finish");
        std::thread::sleep(Duration::from_millis(10));
    }
    master.write_all(b"\x03").unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(status) = server.0.try_wait().unwrap() {
            assert!(status.success(), "server did not shut down cleanly: {status}");
            break;
        }
        assert!(Instant::now() < deadline, "terminal Ctrl+C did not stop server after ghq probe");
        std::thread::sleep(Duration::from_millis(10));
    }
}
