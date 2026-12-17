use std::io::{self, IsTerminal};
use std::net::IpAddr;
use std::num::{NonZeroU8, NonZeroU64};
use std::time::Duration;

use clap::{Parser, ValueEnum};

#[derive(Debug, Parser)]
#[command(
    version,
    about,
    after_help = concat!("\
Examples:
  ting example.org
  ting -6 -i 0.25 ::1
  ting -c 5 -W 1 --plain 127.0.0.1

In the dashboard press ? for help or q to print statistics and quit.

Author  ", env!("CARGO_PKG_AUTHORS"), "\nGitHub  ", env!("CARGO_PKG_REPOSITORY"))
)]
pub struct Args {
    /// Hostname or IP address
    #[arg(value_parser = destination)]
    pub host: String,

    /// Use IPv4 only
    #[arg(short = '4', long, conflicts_with = "ipv6")]
    pub ipv4: bool,

    /// Use IPv6 only
    #[arg(short = '6', long)]
    pub ipv6: bool,

    /// Stop after sending COUNT requests and waiting for replies
    #[arg(short, long)]
    pub count: Option<NonZeroU64>,

    /// Time between requests in seconds (minimum 0.01)
    #[arg(short, long, value_name = "SEC", default_value = "1", value_parser = interval)]
    pub interval: Duration,

    /// Reply timeout for each request in seconds
    #[arg(short = 'W', long, value_name = "SEC", default_value = "2", value_parser = seconds)]
    pub timeout: Duration,

    /// Stop after this many seconds, even with requests in flight
    #[arg(short = 'w', long, value_name = "SEC", value_parser = seconds)]
    pub deadline: Option<Duration>,

    /// Payload size in bytes, excluding the ICMP header
    #[arg(short, long, value_name = "BYTES", default_value = "56",
          value_parser = clap::value_parser!(u16).range(0..=65507))]
    pub size: u16,

    /// Set the outgoing time to live or IPv6 hop limit (1–255)
    #[arg(short, long)]
    pub ttl: Option<NonZeroU8>,

    /// Bind to a local IP address or network interface
    #[arg(short = 'I', long, value_name = "SOURCE")]
    pub interface: Option<String>,

    /// Show only numeric addresses in reply lines
    #[arg(short, long)]
    pub numeric: bool,

    /// Prefix plain reply lines with Unix timestamps
    #[arg(short = 'D', long)]
    pub timestamp: bool,

    /// Only print the header and final statistics
    #[arg(short, long)]
    pub quiet: bool,

    /// Print one line per result (automatic when redirected)
    #[arg(long, visible_alias = "no-tui")]
    pub plain: bool,

    /// Dashboard color mode (auto respects NO_COLOR)
    #[arg(long, value_enum, default_value = "auto")]
    pub color: ColorMode,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum ColorMode {
    Auto,
    Always,
    Never,
}

impl Args {
    pub fn interactive(&self) -> bool {
        !self.plain
            && !self.quiet
            && io::stdin().is_terminal()
            && io::stdout().is_terminal()
            && std::env::var("TERM").as_deref() != Ok("dumb")
    }

    pub fn color_enabled(&self) -> bool {
        match self.color {
            ColorMode::Auto => std::env::var_os("NO_COLOR").is_none_or(|v| v.is_empty()),
            ColorMode::Always => true,
            ColorMode::Never => false,
        }
    }

    pub fn accepts(&self, ip: IpAddr) -> bool {
        !(self.ipv4 && ip.is_ipv6() || self.ipv6 && ip.is_ipv4())
    }
}

fn destination(s: &str) -> Result<String, &'static str> {
    if s.is_empty() || s.chars().any(|c| c.is_control() || c.is_whitespace()) {
        Err("expected a hostname or IP address")
    } else {
        Ok(s.to_owned())
    }
}

fn seconds(s: &str) -> Result<Duration, &'static str> {
    let error = "expected seconds between 0.001 and 4294967295";
    let value: f64 = s.parse().map_err(|_| error)?;
    if !(0.001..=u32::MAX as f64).contains(&value) {
        return Err(error);
    }
    Ok(Duration::from_secs_f64(value))
}

fn interval(s: &str) -> Result<Duration, &'static str> {
    let duration = seconds(s)?;
    if duration < Duration::from_millis(10) {
        return Err("the minimum interval is 0.01 seconds");
    }
    Ok(duration)
}
