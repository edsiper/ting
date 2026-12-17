use std::io::{self, Write};
use std::net::IpAddr;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::cli::Args;
use crate::icmp::HEADER;
use crate::stats::{Event, Stats, Status};

pub fn header(out: &mut impl Write, args: &Args, ip: IpAddr) -> io::Result<()> {
    writeln!(out, "PING {} ({ip}) {} data bytes", args.host, args.size)
}

pub fn line(out: &mut impl Write, args: &Args, ip: IpAddr, event: Event) -> io::Result<()> {
    let Event::Finished { seq, status } = event else {
        return Ok(());
    };
    if args.quiet {
        return Ok(());
    }
    if args.timestamp {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        write!(out, "[{}.{:06}] ", now.as_secs(), now.subsec_micros())?;
    }
    match status {
        Status::Reply { ms, ttl } => {
            write!(out, "{} bytes from ", usize::from(args.size) + HEADER)?;
            if !args.numeric && args.host.parse::<IpAddr>().is_err() {
                write!(out, "{} ({ip})", args.host)?;
            } else {
                write!(out, "{ip}")?;
            }
            write!(out, ": icmp_seq={seq}")?;
            if let Some(ttl) = ttl {
                write!(out, " ttl={ttl}")?;
            }
            writeln!(out, " time={ms:.3} ms")
        }
        Status::Timeout => writeln!(out, "Request timeout for icmp_seq={seq}"),
        Status::Error(reason) => writeln!(out, "icmp_seq={seq} {reason}"),
        Status::Pending => unreachable!(),
    }
}

pub fn summary(
    out: &mut impl Write,
    host: &str,
    stats: &Stats,
    elapsed: Duration,
) -> io::Result<()> {
    let loss = 100.0 * (stats.sent - stats.received) as f64 / stats.sent.max(1) as f64;
    let loss = format!("{loss:.2}");
    let loss = loss.trim_end_matches('0').trim_end_matches('.');
    writeln!(out, "--- {host} ping statistics ---")?;
    writeln!(
        out,
        "{} packets transmitted, {} received, {loss}% packet loss, time {}ms",
        stats.sent,
        stats.received,
        elapsed.as_millis()
    )?;
    if stats.received > 0 {
        writeln!(
            out,
            "rtt min/avg/max/mdev = {:.3}/{:.3}/{:.3}/{:.3} ms",
            stats.min,
            stats.mean,
            stats.max,
            stats.deviation()
        )?;
    }
    Ok(())
}
