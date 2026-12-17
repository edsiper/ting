use std::time::Duration;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Paragraph, Widget, Wrap};

use super::Dashboard;
use super::chart::{Scale, sparkline};
use crate::stats::{Stats, Status};

#[derive(Clone, Copy)]
pub(super) struct Theme {
    pub base: Color,
    pub band: Color,
    pub highlight: Color,
    pub text: Color,
    pub muted: Color,
    pub grid: Color,
    pub mint: Color,
    pub blue: Color,
    pub amber: Color,
    pub red: Color,
    pub bars: [Color; 4],
}

impl Theme {
    pub fn new(enabled: bool) -> Self {
        let rgb = std::env::var("COLORTERM").is_ok_and(|v| v == "truecolor" || v == "24bit");
        let color = |r, g, b, index| {
            if !enabled {
                Color::Reset
            } else if rgb {
                Color::Rgb(r, g, b)
            } else {
                Color::Indexed(index)
            }
        };
        Self {
            base: color(13, 19, 30, 233),
            band: color(22, 32, 47, 235),
            highlight: color(33, 49, 68, 237),
            text: color(231, 241, 251, 255),
            muted: color(143, 163, 185, 110),
            grid: color(46, 63, 82, 239),
            mint: color(91, 237, 199, 85),
            blue: color(123, 180, 255, 111),
            amber: color(255, 198, 104, 221),
            red: color(255, 116, 132, 210),
            bars: [
                color(34, 116, 159, 31),
                color(31, 159, 182, 37),
                color(48, 199, 189, 43),
                color(95, 234, 196, 85),
            ],
        }
    }
}

fn bold(color: Color) -> Style {
    Style::new().fg(color).bold()
}

fn clock(elapsed: Duration) -> String {
    let s = elapsed.as_secs();
    format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

fn sent_time(at: Duration, interval: Duration) -> String {
    if interval < Duration::from_secs(1) && at.as_secs() < 3600 {
        format!(
            "{:02}:{:02}.{:03}",
            at.as_secs() / 60,
            at.as_secs() % 60,
            at.subsec_millis()
        )
    } else {
        clock(at)
    }
}

fn latency(ms: f64) -> String {
    match ms {
        n if n < 1.0 => format!("{:.0} µs", n * 1000.0),
        n if n < 10.0 => format!("{n:.2} ms"),
        n if n < 100.0 => format!("{n:.1} ms"),
        n if n < 1000.0 => format!("{n:.0} ms"),
        n => format!("{:.2} s", n / 1000.0),
    }
}

fn latency_change(diff_ms: f64) -> String {
    // Match the whole-microsecond rounding in latency() before adding a sign.
    if (diff_ms * 1000.0).round_ties_even() == 0.0 {
        return latency(0.0);
    }
    let sign = if diff_ms < 0.0 { "−" } else { "+" };
    format!("{sign}{}", latency(diff_ms.abs()))
}

pub(super) fn result(status: Status) -> String {
    match status {
        Status::Reply { ms, .. } => latency(ms),
        Status::Pending => "Waiting".to_owned(),
        Status::Timeout => "Timeout".to_owned(),
        Status::Error(reason) => reason.to_owned(),
    }
}

impl Dashboard<'_> {
    pub(super) fn draw(&self, buf: &mut Buffer, live: &Stats, elapsed: Duration) {
        let (stats, elapsed) = match &self.held {
            Some((s, e)) => (s, *e),
            None => (live, elapsed),
        };
        let area = buf.area;
        let t = &self.theme;
        buf.set_style(area, Style::new().bg(t.base).fg(t.text));
        if area.width < 34 || area.height < 12 {
            self.mini(buf, stats);
            return;
        }
        let pad = if area.width >= 64 { 2 } else { 1 };
        let width = area.width - 2 * pad;
        let roomy = area.height >= 28;
        let header_height = if roomy { 3 } else { 1 };
        let footer = area.height - 1;
        self.header(buf, Rect::new(pad, 0, width, header_height), elapsed);
        self.metrics(buf, Rect::new(pad, header_height + 1, width, 2), stats);

        let chart_y = header_height + 4;
        let available = footer - chart_y;
        let log_height = if !self.chart_only && available >= 13 && width >= 48 {
            (available * 2 / 5).min(14)
        } else {
            0
        };
        let scale = self.chart(
            buf,
            Rect::new(pad, chart_y, width, available - log_height),
            stats,
        );
        if log_height > 0 {
            let log = Rect::new(pad, footer - log_height + 1, width, log_height - 1);
            self.recent(buf, log, stats, &scale);
        }
        self.footer(buf, Rect::new(pad, footer, width, 1));
        if self.help {
            self.help_panel(buf);
        }
    }

    fn header(&self, buf: &mut Buffer, area: Rect, elapsed: Duration) {
        let t = self.theme;
        let y = area.height / 2;
        buf.set_style(
            Rect::new(0, 0, buf.area.width, area.height),
            Style::new().bg(t.band),
        );
        buf.set_string(area.x, y, "▂▄▆█ ting", bold(t.mint));
        let (state, color) = if self.held.is_some() {
            ("Ⅱ HOLD", t.amber)
        } else {
            ("● LIVE", t.mint)
        };
        let mut right = area.right();
        if area.width >= 48 {
            let time = clock(elapsed);
            right -= time.len() as u16;
            buf.set_string(right, y, time, t.muted);
            right -= 2;
        }
        buf.set_string(right - 6, y, state, bold(color));
        let x = area.x + 12;
        let end = right - 8;
        let (next, _) = buf.set_stringn(x, y, &self.args.host, (end - x) as usize, bold(t.text));
        let ip = self.ip.to_string();
        if ip != self.args.host && ip.len() + 3 <= usize::from(end - next) {
            buf.set_string(next, y, format!(" · {ip}"), t.muted);
        }
    }

    fn metrics(&self, buf: &mut Buffer, area: Rect, stats: &Stats) {
        let t = self.theme;
        let last = stats
            .history
            .iter()
            .rev()
            .find(|p| p.status != Status::Pending);
        let value = |ms| {
            if stats.received == 0 {
                "—".to_owned()
            } else {
                latency(ms)
            }
        };
        let last_status = last.map_or(Status::Pending, |p| p.status);
        let last_text = if matches!(last_status, Status::Error(_)) {
            "Error".to_owned()
        } else {
            result(last_status)
        };
        let mut entries = vec![(
            "LAST",
            last_text,
            if matches!(last_status, Status::Timeout | Status::Error(_)) {
                t.red
            } else {
                t.mint
            },
        )];
        if area.width >= 41 {
            entries.push(("AVG", value(stats.mean), t.text));
        }
        if area.width >= 60 {
            entries.push(("MIN", value(stats.min), t.text));
        }
        if area.width >= 51 {
            entries.push(("MAX", value(stats.max), t.text));
        }
        if area.width >= 72 {
            entries.push(("MDEV", value(stats.deviation()), t.text));
        }
        entries.push((
            "LOSS",
            format!("{:.1}%", stats.loss()),
            if stats.lost == 0 { t.mint } else { t.red },
        ));
        // Reserve enough space for both counters as the session grows.
        // A clipped denominator could make packet loss look like extra replies.
        let width = usize::from(area.width);
        let n = entries.len();
        let mut packets = format!("{}/{}", stats.received, stats.sent);
        let mut label = "RECV/SENT";
        if packets.len() + n * 9 > width {
            packets = stats.sent.to_string();
            label = "SENT";
        }
        let end = (width * n / (n + 1)).min(width - packets.len());
        let column = |i: usize| area.x + (i * end / n) as u16;
        for (i, (name, value, color)) in entries.iter().enumerate() {
            let x = column(i);
            buf.set_string(x, area.y, name, t.muted);
            buf.set_stringn(
                x,
                area.y + 1,
                value,
                (column(i + 1) - x) as usize,
                bold(*color),
            );
        }
        buf.set_string(column(n), area.y, label, t.muted);
        buf.set_string(column(n), area.y + 1, packets, bold(t.blue));
    }

    fn recent(&self, buf: &mut Buffer, area: Rect, stats: &Stats, scale: &Scale) {
        let t = self.theme;
        let x = area.x;
        let y = area.y;
        let rows = (area.height - 1) as usize;
        let start = self.window(stats, rows);
        let end = stats.history.len().min(start + rows);
        let rtt = x + if area.width >= 86 { 38 } else { 29 };
        let delta = area.right() - 11;
        let bar = rtt + 12;
        buf.set_style(Rect::new(0, y, buf.area.width, 1), Style::new().bg(t.band));
        for (offset, label) in [(2, "SEQ"), (12, "ELAPSED"), (23, "TTL")] {
            buf.set_string(x + offset, y, label, t.muted);
        }
        if area.width >= 86 {
            buf.set_string(x + 29, y, "BYTES", t.muted);
        }
        buf.set_string(rtt, y, "RTT", t.muted);
        if delta > bar {
            buf.set_string(delta, y, "RTT CHANGE", t.muted);
        }
        for (i, idx) in (start..end).rev().enumerate() {
            let p = stats.history[idx];
            let row = y + 1 + i as u16;
            let selected = if self.held.is_some() {
                idx == self.cursor
            } else {
                i == 0
            };
            if selected {
                buf.set_style(
                    Rect::new(0, row, buf.area.width, 1),
                    Style::new().bg(t.highlight),
                );
                buf.set_string(x, row, "›", bold(t.mint));
            }
            buf.set_stringn(x + 2, row, p.seq.to_string(), 9, t.text);
            buf.set_stringn(
                x + 12,
                row,
                sent_time(p.sent_at, self.args.interval),
                10,
                t.muted,
            );
            if let Status::Reply { ms, ttl } = p.status {
                if let Some(ttl) = ttl {
                    buf.set_string(x + 23, row, ttl.to_string(), t.muted);
                }
                if area.width >= 86 {
                    buf.set_string(
                        x + 29,
                        row,
                        (self.args.size as usize + crate::icmp::HEADER).to_string(),
                        t.muted,
                    );
                }
                let color = if scale.spike(ms) { t.amber } else { t.mint };
                buf.set_stringn(rtt, row, latency(ms), 11, color);
                if scale.spike(ms) && t.amber == Color::Reset {
                    buf.set_string(rtt - 2, row, "!", bold(t.amber));
                }
                if delta > bar + 2 {
                    scale.bar(buf, Rect::new(bar, row, delta - bar - 2, 1), ms, color);
                }
                if delta > bar
                    && idx > 0
                    && let Some(previous) = stats.history[idx - 1].status.ms()
                {
                    buf.set_stringn(delta, row, latency_change(ms - previous), 11, t.muted);
                }
            } else {
                buf.set_string(x + 23, row, "—", t.muted);
                let color = if p.status == Status::Pending {
                    t.blue
                } else {
                    t.red
                };
                buf.set_stringn(
                    rtt,
                    row,
                    result(p.status),
                    (area.right() - rtt) as usize,
                    color,
                );
            }
        }
    }

    fn footer(&self, buf: &mut Buffer, area: Rect) {
        let t = self.theme;
        buf.set_style(
            Rect::new(0, area.y, buf.area.width, 1),
            Style::new().bg(t.band),
        );
        let mode = if self.held.is_some() {
            "live"
        } else {
            "freeze"
        };
        let mut spans = Vec::new();
        for (key, action, min) in [
            ("space", mode, 0),
            ("←→", "inspect", 45),
            ("+−", "zoom", 55),
            ("tab", "view", 88),
            ("?", "help", 0),
            ("q", "quit", 0),
        ] {
            if area.width >= min {
                spans.push(Span::styled(key, bold(t.blue)));
                spans.push(Span::styled(format!(" {action}  "), t.muted));
            }
        }
        let keys = Line::from(spans);
        buf.set_line(area.x, area.y, &keys, area.width);
        let ip = if self.ip.is_ipv6() { "IPv6" } else { "IPv4" };
        let info = format!(
            "{ip} · {} B · {}s",
            self.args.size,
            self.args.interval.as_secs_f64()
        );
        if keys.width() + info.chars().count() <= area.width.into() {
            buf.set_string(
                area.right() - info.chars().count() as u16,
                area.y,
                info,
                t.muted,
            );
        }
    }

    fn help_panel(&self, buf: &mut Buffer) {
        let t = self.theme;
        let width = buf.area.width.min(55);
        let height = buf.area.height.min(15);
        let area = Rect::new(
            (buf.area.width - width) / 2,
            (buf.area.height - height) / 2,
            width,
            height,
        );
        let mut lines = Vec::new();
        for (key, hint) in [
            ("space", "Freeze / resume view"),
            ("← →", "Inspect replies"),
            ("home", "Oldest request"),
            ("end", "Return to live view"),
            ("+ −", "Adjust bar width"),
            ("tab", "Toggle packet list"),
            ("? / F1", "Show this help"),
            ("q", "Quit with summary"),
        ] {
            lines.push(Line::from(vec![
                Span::styled(format!("  {key:<10}"), bold(t.blue)),
                Span::raw(hint),
            ]));
        }
        if height >= 15 {
            lines.push(Line::raw(""));
        }
        if height >= 13 {
            lines.push(Line::styled("  Pings continue while frozen.", t.mint));
        }
        if height >= 14 {
            lines.push(Line::raw(""));
        }
        lines.push(Line::styled(concat!("Author  ", env!("CARGO_PKG_AUTHORS")), t.text).centered());
        lines.push(Line::styled(env!("CARGO_PKG_REPOSITORY"), t.blue).centered());
        Clear.render(area, buf);
        Paragraph::new(lines)
            .style(Style::new().bg(t.band).fg(t.text))
            .block(
                Block::bordered()
                    .title(" ting · controls ")
                    .border_style(t.muted),
            )
            .render(area, buf);
    }

    fn mini(&self, buf: &mut Buffer, stats: &Stats) {
        let t = self.theme;
        if self.help {
            Paragraph::new(vec![
                Line::styled(concat!("ting by ", env!("CARGO_PKG_AUTHORS")), bold(t.mint)),
                Line::styled(env!("CARGO_PKG_REPOSITORY"), t.blue),
                Line::raw("? close help   q quit"),
            ])
            .wrap(Wrap { trim: true })
            .render(buf.area, buf);
            return;
        }
        let lines = [
            format!("ting  {}", self.args.host),
            format!(
                "{} rx  {} tx  {:.1}% loss",
                stats.received,
                stats.sent,
                stats.loss()
            ),
            sparkline(stats, buf.area.width.into()),
            stats
                .history
                .back()
                .map(|p| result(p.status))
                .unwrap_or_default(),
            "q quit".to_owned(),
        ];
        for (i, line) in lines.iter().take(buf.area.height.into()).enumerate() {
            buf.set_string(0, i as u16, line, if i == 2 { t.mint } else { t.text });
        }
    }
}
