use std::process::{Command, Output};

fn ting(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ting"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn help_and_version_do_not_require_a_destination() {
    for flag in ["-h", "--help"] {
        let help = ting(&[flag]);
        assert!(help.status.success());
        let text = String::from_utf8(help.stdout).unwrap();
        assert!(text.contains("ting [OPTIONS] <HOST>"));
        assert!(text.contains("-W, --timeout"));
        assert!(text.contains("Eduardo Silva"));
        assert!(text.contains("https://github.com/edsiper/ting"));
    }
    let version = ting(&["-V"]);
    assert!(version.status.success());
    assert_eq!(
        String::from_utf8(version.stdout).unwrap().trim(),
        concat!("ting ", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn rejects_bad_options_before_probing() {
    for options in [
        &["-4", "-6"][..],
        &["-s", "65508"],
        &["-c", "0"],
        &["-t", "0"],
        &["-t", "256"],
        &["-i", "0.001"],
        &["-W", "0"],
        &["-W", "inf"],
        &["--bogus"],
    ] {
        let result = ting(&[options, &["127.0.0.1", "-w", "0.2"]].concat());
        assert_eq!(result.status.code(), Some(2), "{options:?}");
        assert!(result.stdout.is_empty());
        assert!(!result.stderr.is_empty());
    }
    for args in [
        &[][..],
        &["-6", "127.0.0.1"],
        &["bad\nhost"],
        &["-w", "NaN", "-c1", "127.0.0.1"],
    ] {
        assert_eq!(ting(args).status.code(), Some(2));
    }
}

#[test]
#[ignore = "requires IPv4 loopback ICMP"]
fn redirected_output_is_plain_and_respects_count_and_size() {
    let output = ting(&[
        "-4",
        "-c3",
        "-i0.02",
        "-s17",
        "-t4",
        "-n",
        "-D",
        "127.0.0.1",
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(!text.contains('\x1b'));
    assert_eq!(text.matches("25 bytes from 127.0.0.1:").count(), 3);
    assert_eq!(text.lines().filter(|s| s.starts_with('[')).count(), 3);
    assert!(text.contains("icmp_seq=3"));
    assert!(text.contains("3 packets transmitted, 3 received, 0% packet loss"));
    assert!(text.contains("rtt min/avg/max/mdev = "));
}

#[test]
#[ignore = "requires IPv6 loopback ICMP"]
fn ipv6_and_zero_payload_work() {
    let output = ting(&["-6", "-c1", "-s0", "-I", "::1", "::1"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8(output.stdout)
            .unwrap()
            .contains("8 bytes from ::1: icmp_seq=1")
    );
}

#[test]
#[ignore = "requires IPv4 loopback ICMP"]
fn quiet_mode_and_unmet_deadline() {
    let output = ting(&["127.0.0.1", "-q", "-c2", "-i10", "-w0.1"]);
    assert_eq!(output.status.code(), Some(1));
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(!text.contains("icmp_seq"));
    assert!(text.contains("1 packets transmitted, 1 received, 0% packet loss"));
}
