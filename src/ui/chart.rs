use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};

use super::{Dashboard, SLOTS};
use crate::stats::{Probe, Stats, Status};

const BARS: [&str; 9] = [" ", "▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"];
// Reserve the top eighth of each cell so bars stay distinct even when
// the terminal draws block glyphs edge to edge.
const SEGMENT: usize = 7;

pub(super) struct Scale {
    top: f64,
    spike: f64,
}

impl Scale {
    fn from_probes<'a>(probes: impl Iterator<Item = &'a Probe>) -> Self {
        let mut rtts: Vec<_> = probes.filter_map(|p| p.status.ms()).collect();
        rtts.sort_unstable_by(f64::total_cmp);
        let median = if rtts.is_empty() {
            0.0
        } else {
            (rtts[rtts.len() / 2] + rtts[(rtts.len() - 1) / 2]) / 2.0
        };
        let peak = rtts.last().copied().unwrap_or(1.0).max(0.001);
        // Snap to readable steps so small changes don't rescale every bar.
        let base = 10.0_f64.powf(peak.log10().floor());
        let top = [1.0, 1.25, 1.5, 2.0, 2.5, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0]
            .into_iter()
            .map(|step| step * base)
            .find(|value| *value >= peak)
            .unwrap_or(peak);
        Self {
            top,
            spike: median * 1.5,
        }
    }

    fn units(&self) -> (&'static str, f64) {
        if self.top < 1.0 {
            ("µs", 1000.0)
        } else if self.top >= 1000.0 {
            ("s", 0.001)
        } else {
            ("ms", 1.0)
        }
    }

    fn extent(&self, ms: f64, steps: usize) -> usize {
        ((ms / self.top * steps as f64).round() as usize).clamp(1, steps)
    }

    pub(super) fn bar(&self, buf: &mut Buffer, area: Rect, ms: f64, color: Color) {
        let width = self.extent(ms, area.width.into());
        for i in 0..width {
            buf[(area.x + i as u16, area.y)]
                .set_symbol("▆")
                .set_fg(color);
        }
    }

    pub(super) fn spike(&self, ms: f64) -> bool {
        ms > self.spike
    }
}

impl Dashboard<'_> {
    pub(super) fn window(&self, stats: &Stats, count: usize) -> usize {
        let last = stats.history.len().saturating_sub(count);
        if self.held.is_some() {
            self.cursor.saturating_sub(count / 2).min(last)
        } else {
            last
        }
    }

    pub(super) fn chart(&self, buf: &mut Buffer, area: Rect, stats: &Stats) -> Scale {
        let t = &self.theme;
        let slot = SLOTS[self.zoom];
        let left = area.x + 7;
        let count = (area.right() - left) / slot;
        let start = self.window(stats, count.into());
        let visible = stats.history.iter().skip(start).take(count as usize);
        let scale = Scale::from_probes(visible.clone());
        let (unit, factor) = scale.units();

        buf.set_string(area.x, area.y, "Latency", Style::new().fg(t.text).bold());
        buf.set_string(area.x + 9, area.y, unit, t.muted);
        if self.held.is_some() {
            let p = stats.history[self.cursor];
            let detail = format!("#{}  {}", p.seq, super::render::result(p.status));
            buf.set_stringn(
                area.x + 14,
                area.y,
                detail,
                (area.width - 14) as usize,
                t.amber,
            );
        } else if area.width >= 60 {
            let mut right = area.right();
            let pending = match stats.pending() {
                0 => "pending".to_owned(),
                n => format!("{n} pending"),
            };
            for (sign, label, color) in [
                ("•", pending.as_str(), t.blue),
                ("×", "lost", t.red),
                (
                    if t.amber == Color::Reset {
                        "▒"
                    } else {
                        "▮"
                    },
                    "spike",
                    t.amber,
                ),
                ("▮", "reply", t.mint),
            ] {
                right -= label.len() as u16;
                buf.set_string(right, area.y, label, t.muted);
                buf.set_string(right - 2, area.y, sign, color);
                right -= 5;
            }
        }

        let top = area.y + if area.height >= 10 { 2 } else { 1 };
        let baseline = area.bottom() - 2;
        let rows = baseline - top;
        let ticks = if rows >= 12 {
            4
        } else if rows >= 4 {
            2
        } else {
            1
        };
        for y in top..baseline {
            buf.set_string(left - 2, y, "│", t.grid);
        }
        for tick in 0..=ticks {
            let y = baseline - (rows * tick + ticks / 2) / ticks;
            let value = scale.top * factor * f64::from(tick) / f64::from(ticks);
            let label = format!("{value:.2}");
            let label = label.trim_end_matches('0').trim_end_matches('.');
            buf.set_string(area.x, y, format!("{label:>4}"), t.muted);
            let (joint, rule) = if tick == 0 {
                ("└", "─")
            } else {
                ("┤", "┄")
            };
            buf.set_string(left - 2, y, joint, t.grid);
            buf.set_string(
                left - 1,
                y,
                rule.repeat((area.right() - left + 1).into()),
                t.grid,
            );
        }

        let mut next_label = left;
        let every = match slot {
            1 => 15,
            2 => 10,
            3..=4 => 5,
            _ => 2,
        };
        for (i, probe) in visible.enumerate() {
            let x = left + i as u16 * slot;
            let width = (slot - 1).max(1);
            let selected = self.held.is_some() && start + i == self.cursor;
            if selected {
                buf.set_style(Rect::new(x, top, width, rows), Style::new().bg(t.highlight));
                buf.set_string(x, baseline, "▲", t.amber);
            }
            if let Some(ms) = probe.status.ms() {
                let height = scale.extent(ms, usize::from(rows) * SEGMENT);
                let segments = height.div_ceil(SEGMENT);
                for row in 0..segments {
                    let color = if selected {
                        t.text
                    } else if scale.spike(ms) {
                        t.amber
                    } else {
                        t.bars[((row + 1) * 4 / segments).saturating_sub(1)]
                    };
                    let symbol = if scale.spike(ms) && t.amber == Color::Reset {
                        "▒"
                    } else {
                        BARS[(height - row * SEGMENT).min(SEGMENT)]
                    };
                    for j in 0..width {
                        buf[(x + j, baseline - 1 - row as u16)]
                            .set_symbol(symbol)
                            .set_fg(color);
                    }
                }
            } else {
                let (symbol, color) = if probe.status == Status::Pending {
                    ("•", t.blue)
                } else {
                    ("×", t.red)
                };
                buf.set_string(x, baseline - 1, symbol, Style::new().fg(color).bold());
            }
            let label = format!("#{}", probe.seq);
            if (i == 0 || probe.seq % every == 0)
                && x >= next_label
                && label.len() <= usize::from(area.right() - x)
            {
                buf.set_string(x, baseline + 1, &label, t.muted);
                next_label = x.saturating_add((label.len() as u16 + 3).max(11));
            }
        }
        if stats.history.is_empty() {
            buf.set_string(left + 1, baseline - 1, "Waiting for reply…", t.muted);
        }
        scale
    }
}

/// A single row of recent results survives after leaving the alternate screen.
pub fn sparkline(stats: &Stats, width: usize) -> String {
    let recent = stats
        .history
        .iter()
        .skip(stats.history.len().saturating_sub(width));
    let scale = Scale::from_probes(recent.clone());
    recent
        .map(|p| match p.status {
            Status::Reply { ms, .. } => BARS[scale.extent(ms, 8)],
            Status::Pending => "•",
            Status::Timeout | Status::Error(_) => "×",
        })
        .collect()
}
