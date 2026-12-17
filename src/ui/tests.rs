use clap::Parser;
use ratatui::{buffer::Buffer, layout::Rect};

use super::*;
use crate::stats::Status;

fn args() -> Args {
    Args::parse_from(["ting", "-i0.25", "--color", "never", "router.example"])
}

fn sample() -> Stats {
    let mut stats = Stats::default();
    for seq in 1..=24 {
        stats.record(ProbeEvent::Sent {
            seq,
            at: Duration::from_millis((seq - 1) * 250),
        });
        let status = match seq {
            24 => continue,
            12 => Status::Timeout,
            18 => Status::Error("Destination unreachable"),
            21 => Status::Reply {
                ms: 56.4,
                ttl: Some(52),
            },
            _ => Status::Reply {
                ms: 12.5 + (seq % 9) as f64,
                ttl: Some(52),
            },
        };
        stats.record(ProbeEvent::Finished { seq, status });
    }
    stats
}

fn render(view: &Dashboard, stats: &Stats, width: u16, height: u16) -> String {
    let mut buf = Buffer::empty(Rect::new(0, 0, width, height));
    view.draw(&mut buf, stats, Duration::from_secs(6));
    buf.content
        .chunks(usize::from(width.max(1)))
        .map(|row| row.iter().map(|cell| cell.symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn dashboard_draws_distinct_bars_loss_spikes_and_pending_in_monochrome() {
    let args = args();
    let view = Dashboard::new(&args, "192.0.2.1".parse().unwrap());
    let stats = sample();
    let text = render(&view, &stats, 100, 32);
    assert!(text.contains("router.example · 192.0.2.1"));
    assert!(text.contains("8.7%") && text.contains("21/24"));
    assert!(text.contains("00:05.750") && text.contains("56.4 ms"));
    assert!(text.contains("Destination unreachable"));
    let chart: String = text
        .lines()
        .skip(8)
        .take_while(|s| !s.contains("ELAPSED"))
        .collect();
    for mark in ["×", "•", "▇", "▒"] {
        assert!(chart.contains(mark), "expected {mark} in chart\n{text}");
    }
    assert_eq!(sparkline(&stats, 1), "•");
    assert_eq!(sparkline(&stats, 14).matches('×').count(), 2);
    assert!(sparkline(&stats, 0).is_empty());
}

#[test]
fn packet_list_distinguishes_rtt_from_signed_changes() {
    let args = args();
    let view = Dashboard::new(&args, "192.0.2.1".parse().unwrap());
    let mut stats = Stats::default();
    for (i, ms) in [50.0, 49.735, 49.718, 49.999, 49.9987, 49.9991]
        .into_iter()
        .enumerate()
    {
        let seq = i as u64 + 1;
        stats.record(ProbeEvent::Sent {
            seq,
            at: Duration::from_secs(seq - 1),
        });
        stats.record(ProbeEvent::Finished {
            seq,
            status: Status::Reply { ms, ttl: Some(64) },
        });
    }
    let text = render(&view, &stats, 95, 30);
    let mut rows = text.lines().skip_while(|row| !row.contains("ELAPSED"));
    let header = rows.next().unwrap();
    let rtt = header.find("RTT").unwrap();
    let change = header.find("RTT CHANGE").unwrap();
    for (time, diff) in [
        ("50.0 ms", "0 µs"),
        ("50.0 ms", "0 µs"),
        ("50.0 ms", "+281 µs"),
        ("49.7 ms", "−17 µs"),
        ("49.7 ms", "−265 µs"),
        ("50.0 ms", ""),
    ] {
        let row = rows.next().unwrap();
        assert!(
            row.chars().skip(rtt).collect::<String>().starts_with(time),
            "{row}"
        );
        assert_eq!(row.chars().skip(change).collect::<String>().trim(), diff);
    }
}

#[test]
fn steady_replies_leave_gaps_between_segments_and_packet_rows() {
    let args = args();
    let view = Dashboard::new(&args, "192.0.2.1".parse().unwrap());
    let mut stats = Stats::default();
    for seq in 1..=36 {
        stats.record(ProbeEvent::Sent {
            seq,
            at: Duration::from_secs(seq - 1),
        });
        stats.record(ProbeEvent::Finished {
            seq,
            status: Status::Reply {
                ms: 51.2,
                ttl: Some(247),
            },
        });
    }
    let text = render(&view, &stats, 150, 76);
    let (_, dashboard) = text.split_once("Latency").unwrap();
    let (chart, packets) = dashboard.split_once("ELAPSED").unwrap();
    assert!(chart.contains("▇▇ ▇▇"));
    assert!(!dashboard.contains('█'));
    let rows: Vec<_> = packets
        .lines()
        .filter(|line| line.contains("51.2 ms"))
        .collect();
    assert!(rows.len() >= 2);
    assert!(rows.iter().all(|line| line.contains("▆▆")));
}

#[test]
fn freeze_and_inspection_do_not_change_live_stats() {
    let args = args();
    let mut view = Dashboard::new(&args, "::1".parse().unwrap());
    let mut stats = sample();
    let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
    view.key(key(KeyCode::Left), &stats, Duration::from_secs(6));
    stats.record(ProbeEvent::Finished {
        seq: 24,
        status: Status::Reply {
            ms: 13.0,
            ttl: Some(58),
        },
    });
    let held = render(&view, &stats, 80, 24);
    assert!(held.contains("HOLD") && held.contains("#23") && held.contains("21/24"));
    view.key(key(KeyCode::Home), &stats, Duration::ZERO);
    assert!(render(&view, &stats, 80, 24).contains("#1  13.5 ms"));
    view.key(key(KeyCode::End), &stats, Duration::ZERO);
    let live = render(&view, &stats, 80, 24);
    assert!(live.contains("LIVE") && live.contains("22/24"));
    view.key(key(KeyCode::Tab), &stats, Duration::ZERO);
    assert!(!render(&view, &stats, 80, 24).contains("ELAPSED"));
    view.key(key(KeyCode::Char('?')), &stats, Duration::ZERO);
    assert!(render(&view, &stats, 80, 24).contains("controls"));
    assert!(view.key(key(KeyCode::Char('q')), &stats, Duration::ZERO));
}

#[test]
fn help_shows_the_author_and_repository_at_different_sizes() {
    let args = args();
    let mut view = Dashboard::new(&args, "::1".parse().unwrap());
    let stats = sample();
    let key = KeyEvent::new(KeyCode::Char('?'), KeyModifiers::NONE);
    view.key(key, &stats, Duration::ZERO);
    for (width, height) in [(32, 8), (34, 12), (55, 14), (80, 24)] {
        let help = render(&view, &stats, width, height);
        assert!(help.contains("Eduardo Silva"), "{help}");
        assert!(help.contains("https://github.com/edsiper/ting"), "{help}");
    }
}

#[test]
fn renders_at_layout_breakpoints_including_resize_to_zero() {
    let args = args();
    let mut view = Dashboard::new(&args, "::1".parse().unwrap());
    let stats = sample();
    for width in [0, 1, 10, 33, 34, 48, 50, 59, 63, 64, 76, 80, 90, 120, 240] {
        for height in [0, 1, 5, 11, 12, 18, 19, 24, 27, 28, 50] {
            let mut buf = Buffer::empty(Rect::new(0, 0, width, height));
            for zoom in [0, 2, SLOTS.len() - 1] {
                view.zoom = zoom;
                view.draw(&mut buf, &stats, Duration::from_secs(3));
            }
        }
    }
}

#[test]
fn large_packet_counts_keep_the_complete_denominator() {
    let args = args();
    let view = Dashboard::new(&args, "::1".parse().unwrap());
    let mut stats = Stats::default();
    stats.sent = 100_000;
    stats.received = 100_000;
    for width in [34, 43, 53, 62, 76, 80, 120] {
        let text = render(&view, &stats, width, 24);
        assert!(text.contains("100000/100000"), "{text}");
    }
}
