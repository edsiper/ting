//! Exercise terminal mode with a real pseudo-terminal, including cleanup on exit.
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::AsFd;
use std::process::Command;
use std::time::{Duration, Instant};

use nix::poll::{PollFd, PollFlags, poll};
use nix::pty::{Winsize, openpty};
use nix::sys::signal::{Signal, kill};
use nix::sys::termios::{SpecialCharacterIndices as Control, tcgetattr};
use nix::unistd::Pid;

#[test]
#[ignore = "requires a pseudo-terminal and IPv4 loopback ICMP"]
fn restores_screen_cursor_and_input_after_quit_ctrl_c_or_signal() {
    let size = Winsize {
        ws_row: 24,
        ws_col: 80,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    for (quit, color) in [(Some(b'q'), "always"), (Some(3), "never"), (None, "auto")] {
        let pty = openpty(&size, None).unwrap();
        let before = tcgetattr(&pty.slave).unwrap();
        let mut terminal = File::from(pty.master);
        let mut child = Command::new(env!("CARGO_BIN_EXE_ting"))
            .env("TERM", "xterm-256color")
            .env("COLORTERM", "truecolor")
            .env("NO_COLOR", "1")
            .args(["--color", color])
            .args(["-i", "0.05", "-w", "5", "127.0.0.1"])
            .stdin(pty.slave.try_clone().unwrap())
            .stdout(pty.slave.try_clone().unwrap())
            .stderr(pty.slave.try_clone().unwrap())
            .spawn()
            .unwrap();

        let mut data = vec![];
        let mut sent = false;
        let start = Instant::now();
        loop {
            if start.elapsed() > Duration::from_secs(3) {
                let _ = child.kill();
                let _ = child.wait();
                panic!(
                    "terminal did not exit, output was {}",
                    String::from_utf8_lossy(&data)
                );
            }
            let mut pollfd = [PollFd::new(terminal.as_fd(), PollFlags::POLLIN)];
            if poll(&mut pollfd, 50_u16).unwrap() == 0 {
                if child.try_wait().unwrap().is_some() {
                    break;
                }
                continue;
            }
            let mut buf = [0; 8192];
            let n = terminal.read(&mut buf).unwrap();
            data.extend_from_slice(&buf[..n]);
            // Wait for a filled reply bar before sending the quit event.
            if !sent && String::from_utf8_lossy(&data).contains("▇▇") {
                if let Some(key) = quit {
                    terminal.write_all(&[key]).unwrap();
                } else {
                    kill(Pid::from_raw(child.id() as i32), Signal::SIGTERM).unwrap();
                }
                sent = true;
            }
        }
        let text = String::from_utf8_lossy(&data);
        assert!(child.wait().unwrap().success(), "{text}");
        assert!(sent);
        assert_eq!(text.contains("38;2;"), color == "always");
        // musl leaves unused termios slots unspecified. Compare the flags
        // and control characters affected by raw mode.
        let after = tcgetattr(&pty.slave).unwrap();
        assert_eq!(after.input_flags, before.input_flags);
        assert_eq!(after.output_flags, before.output_flags);
        assert_eq!(after.control_flags, before.control_flags);
        assert_eq!(after.local_flags, before.local_flags);
        for key in [Control::VMIN, Control::VTIME, Control::VINTR] {
            let index = key as usize;
            assert_eq!(after.control_chars[index], before.control_chars[index]);
        }
        assert!(text.contains("\x1b[?1049h") && text.contains("Latency"));
        let (_, report) = text
            .split_once("\x1b[?1049l")
            .expect("left the alternate screen");
        assert!(text.contains("\x1b[?25h"));
        assert!(report.contains("ping statistics") && report.contains("0% packet loss"));
    }
}
