use std::collections::BTreeMap;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};

use crate::cli::Args;
use crate::icmp::{Icmp, Response};
use crate::stats::{Event, Status};

/// Track outstanding requests independently of the visible history. Both
/// sequence numbers and send times increase, so the first key expires first.
#[derive(Default)]
struct Pending(BTreeMap<u64, Instant>);

impl Pending {
    fn expires(&self, timeout: Duration) -> Option<Instant> {
        self.0.first_key_value().map(|(_, sent)| *sent + timeout)
    }

    fn complete(&mut self, reply: Response, timeout: Duration) -> Option<Event> {
        let sent = self.0.remove(&reply.seq)?;
        let rtt = reply.at.duration_since(sent);
        let status = if rtt > timeout {
            Status::Timeout
        } else if let Some(reason) = reply.error {
            Status::Error(reason)
        } else {
            Status::Reply {
                ms: rtt.as_secs_f64() * 1000.0,
                ttl: reply.ttl,
            }
        };
        Some(Event::Finished {
            seq: reply.seq,
            status,
        })
    }
}

pub fn run(
    mut socket: Icmp,
    args: &Args,
    started: Instant,
    stop: &AtomicBool,
    mut emit: impl FnMut(Event) -> io::Result<()>,
) -> Result<Duration> {
    // Sequence numbers in the ICMP header are only 16 bits wide.
    let count = args.count.map_or(u64::MAX, |n| n.get());
    ensure!(
        count <= 65536 || args.timeout <= args.interval * 65536,
        "more than 65536 requests could overlap, reduce -W or increase -i"
    );
    let deadline = args.deadline.map(|d| started + d);
    let mut pending = Pending::default();
    let mut next = started;
    let mut sent = 0;

    while !stop.load(Ordering::Relaxed) {
        let now = Instant::now();
        if deadline.is_some_and(|end| now >= end) {
            break;
        }
        while pending.expires(args.timeout).is_some_and(|end| now >= end) {
            let (seq, _) = pending.0.pop_first().unwrap();
            emit(Event::Finished {
                seq,
                status: Status::Timeout,
            })?;
        }
        if sent < count && now >= next {
            sent += 1;
            let at = socket.send(sent).context("cannot send echo request")?;
            pending.0.insert(sent, at);
            emit(Event::Sent {
                seq: sent,
                at: at.duration_since(started),
            })?;
            next = at + args.interval;
        }
        if sent == count && pending.0.is_empty() {
            break;
        }
        // Bound idle waits so cancellation also works with long intervals.
        let mut wake = now + Duration::from_millis(75);
        if sent < count {
            wake = wake.min(next);
        }
        if let Some(end) = pending.expires(args.timeout) {
            wake = wake.min(end);
        }
        if let Some(end) = deadline {
            wake = wake.min(end);
        }
        let wait = wake.saturating_duration_since(Instant::now());
        if let Some(reply) = socket
            .receive(sent, wait)
            .context("cannot receive echo reply")?
            && deadline.is_none_or(|end| reply.at <= end)
            && let Some(event) = pending.complete(reply, args.timeout)
        {
            emit(event)?;
        }
    }
    Ok(started.elapsed())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reordered_duplicate_and_late_replies_settle_once() {
        let mut pending = Pending::default();
        let start = Instant::now();
        let timeout = Duration::from_secs(1);
        pending.0.insert(1, start);
        pending.0.insert(2, start + Duration::from_millis(100));
        let packet = |seq, millis| Response {
            seq,
            ttl: Some(32),
            at: start + Duration::from_millis(millis),
            error: None,
        };
        assert!(pending.complete(packet(3, 150), timeout).is_none());
        let event = pending.complete(packet(2, 225), timeout).unwrap();
        assert!(matches!(
            event,
            Event::Finished {
                seq: 2,
                status: Status::Reply {
                    ms: 125.0,
                    ttl: Some(32)
                }
            }
        ));
        assert!(pending.complete(packet(2, 230), timeout).is_none());
        assert_eq!(pending.expires(timeout), Some(start + timeout));
        assert!(matches!(
            pending.complete(packet(1, 1100), timeout),
            Some(Event::Finished {
                seq: 1,
                status: Status::Timeout
            })
        ));
        assert!(pending.expires(timeout).is_none());
    }
}
