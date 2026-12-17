#![forbid(unsafe_code)]

mod cli;
mod icmp;
mod output;
mod probe;
mod stats;
mod ui;

use std::io::{self, Write};
use std::process::ExitCode;
use std::sync::{Arc, atomic::AtomicBool};
use std::time::Instant;

use anyhow::Result;
use clap::Parser;
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};

use cli::Args;
use icmp::Icmp;
use stats::Stats;

fn main() -> ExitCode {
    match run(Args::parse()) {
        Ok(status) => status,
        Err(error)
            if error
                .downcast_ref::<io::Error>()
                .is_some_and(|e| e.kind() == io::ErrorKind::BrokenPipe) =>
        {
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("ting: {error:#}");
            ExitCode::from(2)
        }
    }
}

fn run(args: Args) -> Result<ExitCode> {
    let socket = Icmp::open(&args)?;
    let ip = socket.target.ip();
    let stop = Arc::new(AtomicBool::new(false));
    for signal in [SIGINT, SIGTERM, SIGHUP] {
        signal_hook::flag::register(signal, Arc::clone(&stop))?;
    }
    let mut stats = Stats::default();
    let elapsed = if args.interactive() {
        let elapsed = ui::run(socket, &args, &stop, &mut stats)?;
        let width = ratatui::crossterm::terminal::size().map_or(80, |size| size.0);
        writeln!(
            io::stdout(),
            "ting  {}",
            ui::sparkline(&stats, width.saturating_sub(7).into())
        )?;
        elapsed
    } else {
        let mut out = io::stdout().lock();
        output::header(&mut out, &args, ip)?;
        let elapsed = probe::run(socket, &args, Instant::now(), &stop, |event| {
            stats.record(event);
            output::line(&mut out, &args, ip, event)
        })?;
        writeln!(out)?;
        elapsed
    };
    output::summary(&mut io::stdout().lock(), &args.host, &stats, elapsed)?;
    let missed_goal =
        args.deadline.is_some() && args.count.is_some_and(|n| stats.received < n.get());
    Ok(if stats.received > 0 && !missed_goal {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}
