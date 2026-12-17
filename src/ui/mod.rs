//! The socket runs on a separate thread so painting a frame or inspecting
//! history never adds to a round-trip time.
mod chart;
mod render;
pub use chart::sparkline;

use std::io;
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::Result;
use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use crate::cli::Args;
use crate::icmp::Icmp;
use crate::probe;
use crate::stats::{Event as ProbeEvent, Stats};

const SLOTS: [u16; 5] = [1, 2, 3, 4, 6];

struct Dashboard<'a> {
    args: &'a Args,
    ip: IpAddr,
    held: Option<(Stats, Duration)>,
    cursor: usize,
    zoom: usize,
    chart_only: bool,
    help: bool,
    theme: render::Theme,
}

impl<'a> Dashboard<'a> {
    fn new(args: &'a Args, ip: IpAddr) -> Self {
        Self {
            args,
            ip,
            held: None,
            cursor: 0,
            zoom: 2,
            chart_only: false,
            help: false,
            theme: render::Theme::new(args.color_enabled()),
        }
    }

    fn freeze(&mut self, stats: &Stats, elapsed: Duration) {
        if self.held.is_none() && !stats.history.is_empty() {
            self.held = Some((stats.clone(), elapsed));
            self.cursor = stats.history.len() - 1;
        }
    }

    // Return true to quit. Holding a view takes a snapshot, leaving the live
    // statistics and the network scheduler entirely independent.
    fn key(&mut self, key: KeyEvent, stats: &Stats, elapsed: Duration) -> bool {
        use KeyCode::*;
        if key.kind == KeyEventKind::Release {
            return false;
        }
        if matches!(key.code, Char('q' | 'Q'))
            || (key.modifiers.contains(KeyModifiers::CONTROL) && key.code == Char('c'))
        {
            return true;
        }
        if self.help {
            self.help = false;
            return false;
        }
        match key.code {
            Esc if self.held.is_some() => self.held = None,
            Esc => return true,
            Char('?') | F(1) => self.help = true,
            Tab => self.chart_only = !self.chart_only,
            Char('+' | '=') => self.zoom = (self.zoom + 1).min(SLOTS.len() - 1),
            Char('-' | '_') => self.zoom = self.zoom.saturating_sub(1),
            Char(' ') if self.held.is_none() => self.freeze(stats, elapsed),
            Char(' ') | End | Enter => self.held = None,
            Left | Right | Home => {
                self.freeze(stats, elapsed);
                if let Some((frozen, _)) = &self.held {
                    self.cursor = match key.code {
                        Home => 0,
                        Left => self.cursor.saturating_sub(1),
                        _ => (self.cursor + 1).min(frozen.history.len() - 1),
                    };
                }
            }
            _ => {}
        }
        false
    }

    fn interact(
        &mut self,
        terminal: &mut DefaultTerminal,
        rx: &Receiver<ProbeEvent>,
        stats: &mut Stats,
        start: Instant,
    ) -> io::Result<()> {
        let mut dirty = true;
        let mut last_draw = 0;
        loop {
            let mut done = false;
            loop {
                match rx.try_recv() {
                    Ok(event) => {
                        stats.record(event);
                        dirty |= self.held.is_none();
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        done = true;
                        break;
                    }
                }
            }
            let elapsed = start.elapsed();
            if dirty || (self.held.is_none() && elapsed.as_secs() != last_draw) {
                terminal.draw(|frame| self.draw(frame.buffer_mut(), stats, elapsed))?;
                last_draw = elapsed.as_secs();
                dirty = false;
            }
            if done {
                return Ok(());
            }
            if event::poll(Duration::from_millis(40))? {
                match event::read()? {
                    Event::Key(key) => {
                        if self.key(key, stats, elapsed) {
                            return Ok(());
                        }
                        dirty = true;
                    }
                    Event::Resize(..) => dirty = true,
                    _ => {}
                }
            }
        }
    }
}

struct Restore<'a>(&'a AtomicBool);

impl Drop for Restore<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
        ratatui::restore();
    }
}

pub fn run(socket: Icmp, args: &Args, stop: &AtomicBool, stats: &mut Stats) -> Result<Duration> {
    // Crossterm also reads NO_COLOR, so pass it our explicit CLI decision.
    ratatui::crossterm::style::force_color_output(args.color_enabled());
    let mut dashboard = Dashboard::new(args, socket.target.ip());
    let mut terminal = ratatui::try_init().inspect_err(|_| ratatui::restore())?;
    thread::scope(|scope| {
        let guard = Restore(stop);
        let (tx, rx) = sync_channel(128);
        let start = Instant::now();
        let worker = scope.spawn(move || {
            probe::run(socket, args, start, stop, |event| {
                tx.send(event).map_err(io::Error::other)
            })
        });
        let result = dashboard.interact(&mut terminal, &rx, stats, start);
        drop(guard);
        // A key press may have raced with the last reply.
        for event in rx {
            stats.record(event);
        }
        let elapsed = worker.join().expect("probe thread panicked")?;
        result?;
        Ok(elapsed)
    })
}

#[cfg(test)]
mod tests;
