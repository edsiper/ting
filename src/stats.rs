use std::collections::VecDeque;
use std::time::Duration;

pub const HISTORY: usize = 1024;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Status {
    Pending,
    Reply { ms: f64, ttl: Option<u8> },
    Timeout,
    Error(&'static str),
}

impl Status {
    pub fn ms(self) -> Option<f64> {
        if let Self::Reply { ms, .. } = self {
            Some(ms)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Probe {
    pub seq: u64,
    pub sent_at: Duration,
    pub status: Status,
}

#[derive(Debug, Clone, Copy)]
pub enum Event {
    Sent { seq: u64, at: Duration },
    Finished { seq: u64, status: Status },
}

#[derive(Clone, Default)]
pub struct Stats {
    pub sent: u64,
    pub received: u64,
    pub lost: u64,
    pub min: f64,
    pub max: f64,
    pub mean: f64,
    m2: f64,
    pub history: VecDeque<Probe>,
}

impl Stats {
    // The probe scheduler emits exactly one completion per settled request.
    pub fn record(&mut self, event: Event) {
        match event {
            Event::Sent { seq, at } => {
                self.sent += 1;
                if self.history.len() == HISTORY {
                    self.history.pop_front();
                }
                self.history.push_back(Probe {
                    seq,
                    sent_at: at,
                    status: Status::Pending,
                });
            }
            Event::Finished { seq, status } => {
                // Replies can arrive out of order, even after a bar has scrolled away.
                if let Some(offset) = seq.checked_sub(self.history.front().unwrap().seq)
                    && let Some(probe) = self.history.get_mut(offset as usize)
                {
                    probe.status = status;
                }
                if let Status::Reply { ms, .. } = status {
                    self.received += 1;
                    self.min = if self.received == 1 {
                        ms
                    } else {
                        self.min.min(ms)
                    };
                    self.max = self.max.max(ms);
                    // Welford's algorithm keeps whole-run stats in constant space.
                    let delta = ms - self.mean;
                    self.mean += delta / self.received as f64;
                    self.m2 += delta * (ms - self.mean);
                } else {
                    self.lost += 1;
                }
            }
        }
    }

    pub fn pending(&self) -> u64 {
        self.sent - self.received - self.lost
    }

    pub fn deviation(&self) -> f64 {
        (self.m2 / self.received.max(1) as f64).sqrt()
    }

    pub fn loss(&self) -> f64 {
        100.0 * self.lost as f64 / (self.received + self.lost).max(1) as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sent(seq: u64) -> Event {
        Event::Sent {
            seq,
            at: Duration::from_secs(seq),
        }
    }

    fn reply(seq: u64, ms: f64) -> Event {
        Event::Finished {
            seq,
            status: Status::Reply { ms, ttl: None },
        }
    }

    #[test]
    fn statistics_ignore_pending_requests_and_count_timeouts() {
        let mut stats = Stats::default();
        for n in 1..=5 {
            stats.record(sent(n));
        }
        stats.record(reply(3, 9.0));
        stats.record(reply(1, 3.0));
        stats.record(Event::Finished {
            seq: 2,
            status: Status::Timeout,
        });
        stats.record(Event::Finished {
            seq: 4,
            status: Status::Error("unreachable"),
        });
        assert_eq!((stats.sent, stats.received, stats.pending()), (5, 2, 1));
        assert_eq!(stats.loss(), 50.0);
        assert_eq!((stats.min, stats.mean, stats.max), (3.0, 6.0, 9.0));
        assert_eq!(stats.deviation(), 3.0);
        assert_eq!(stats.history[0].status.ms(), Some(3.0));
        assert_eq!(stats.history[1].status, Status::Timeout);
        assert_eq!(stats.history[4].status, Status::Pending);
    }

    #[test]
    fn a_long_run_keeps_whole_session_statistics_but_bounded_history() {
        let mut stats = Stats::default();
        let count = HISTORY as u64 + 200;
        stats.record(sent(1));
        for seq in 2..=count {
            stats.record(sent(seq));
            stats.record(reply(seq, 5.0));
        }
        stats.record(reply(1, 15.0));
        assert_eq!(stats.history.len(), HISTORY);
        assert_eq!(stats.history[0].seq, 201);
        assert_eq!(stats.history[0].status.ms(), Some(5.0));
        assert_eq!(stats.received, count);
        assert_eq!(stats.max, 15.0);
        assert_eq!(stats.pending(), 0);
    }
}
