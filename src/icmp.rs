//! Connected ICMP echo sockets. Linux ping sockets supply the identifier,
//! while raw sockets and Darwin datagram sockets use our own identifier.
use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::io::{self, IoSliceMut};
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::os::fd::{AsFd, AsRawFd};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use nix::errno::Errno;
use nix::poll::{PollFd, PollFlags, poll};
#[cfg(any(target_os = "linux", target_os = "freebsd", target_os = "macos"))]
use nix::sys::socket::ControlMessageOwned;
use nix::sys::socket::{MsgFlags, recvmsg};
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
use nix::sys::socket::{setsockopt, sockopt};
use socket2::{Domain, Protocol, Socket, Type};

use crate::cli::Args;

pub const HEADER: usize = 8;

pub struct Icmp {
    pub target: SocketAddr,
    socket: Socket,
    echo: Echo,
    tx: Vec<u8>,
    rx: Vec<u8>,
    control: Vec<u8>,
}

pub struct Response {
    pub seq: u64,
    pub at: Instant,
    pub ttl: Option<u8>,
    pub error: Option<&'static str>,
}

impl Icmp {
    pub fn open(args: &Args) -> Result<Self> {
        let addresses = (args.host.as_str(), 0)
            .to_socket_addrs()
            .with_context(|| format!("cannot resolve {}", args.host))?;
        let mut last_error = None;
        for target in addresses.filter(|a| args.accepts(a.ip())) {
            match Self::connect(args, target) {
                Ok(icmp) => return Ok(icmp),
                Err(err) => last_error = Some(err.context(format!("cannot ping {}", target.ip()))),
            }
        }
        Err(last_error.unwrap_or_else(|| {
            anyhow::anyhow!("{} has no address in the requested family", args.host)
        }))
    }

    fn connect(args: &Args, target: SocketAddr) -> Result<Self> {
        let v6 = target.is_ipv6();
        let (domain, protocol) = if v6 {
            (Domain::IPV6, Protocol::ICMPV6)
        } else {
            (Domain::IPV4, Protocol::ICMPV4)
        };
        ensure!(
            !target.ip().is_multicast(),
            "expected a single unicast destination"
        );
        let (socket, datagram) = match Socket::new(domain, Type::DGRAM, Some(protocol)) {
            Ok(socket) => (socket, true),
            Err(_) => {
                let socket = Socket::new(domain, Type::RAW, Some(protocol))
                    .context("ICMP unavailable (check ping socket or raw socket permissions)")?;
                (socket, false)
            }
        };
        if let Some(source) = &args.interface {
            bind(&socket, source, v6).with_context(|| format!("cannot bind to {source:?}"))?;
        }
        if let Some(ttl) = args.ttl {
            if v6 {
                socket.set_unicast_hops_v6(ttl.get().into())?;
            } else {
                socket.set_ttl_v4(ttl.get().into())?;
            }
        }
        // A connected socket filters incoming packets by peer address.
        socket.connect(&target.into())?;
        socket.set_nonblocking(true)?;

        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        if v6 {
            setsockopt(&socket, sockopt::Ipv6RecvHopLimit, &true)?;
            #[cfg(target_os = "linux")]
            setsockopt(&socket, sockopt::Ipv6RecvErr, &true)?;
        } else {
            setsockopt(&socket, sockopt::Ipv4RecvTtl, &true)?;
            #[cfg(target_os = "linux")]
            setsockopt(&socket, sockopt::Ipv4RecvErr, &true)?;
        }
        #[cfg(target_os = "macos")]
        if v6 {
            socket.set_recv_hoplimit_v6(true)?;
        }
        let token = RandomState::new().hash_one(std::process::id());
        let id = if datagram && cfg!(target_os = "linux") {
            socket
                .local_addr()?
                .as_socket()
                .context("missing ICMP identifier")?
                .port()
        } else {
            token as u16
        };
        let size = HEADER + usize::from(args.size);
        Ok(Self {
            target,
            socket,
            echo: Echo {
                v6,
                id,
                token,
                size,
            },
            tx: vec![0; size],
            rx: vec![0; 65535],
            // Receive TTL and, on Linux, an extended error with its source address.
            control: nix::cmsg_space!(i32, [u8; 128]),
        })
    }

    pub fn send(&mut self, seq: u64) -> io::Result<Instant> {
        self.echo.encode(seq, &mut self.tx);
        let sent = Instant::now();
        self.socket.send(&self.tx)?;
        Ok(sent)
    }

    pub fn receive(&mut self, last_seq: u64, wait: Duration) -> io::Result<Option<Response>> {
        let mut fds = [PollFd::new(self.socket.as_fd(), PollFlags::POLLIN)];
        let millis = wait.as_nanos().div_ceil(1_000_000).min(u16::MAX as u128) as u16;
        match poll(&mut fds, millis) {
            Ok(0) | Err(Errno::EINTR) => return Ok(None),
            Err(e) => return Err(e.into()),
            _ => {}
        }

        #[cfg(target_os = "linux")]
        let flags = if fds[0]
            .revents()
            .unwrap_or(PollFlags::empty())
            .contains(PollFlags::POLLERR)
        {
            MsgFlags::MSG_ERRQUEUE
        } else {
            MsgFlags::empty()
        };
        #[cfg(not(target_os = "linux"))]
        let flags = MsgFlags::empty();

        let mut iov = [IoSliceMut::new(&mut self.rx)];
        let msg = match recvmsg::<()>(
            self.socket.as_raw_fd(),
            &mut iov,
            Some(&mut self.control),
            flags,
        ) {
            Ok(msg) => msg,
            Err(Errno::EINTR | Errno::EAGAIN) => return Ok(None),
            Err(err) => return Err(err.into()),
        };
        let at = Instant::now();
        let len = msg.bytes;
        let ttl = msg.cmsgs()?.find_map(|item| match item {
            #[cfg(target_os = "freebsd")]
            ControlMessageOwned::Ipv4Ttl(n) => Some(n),
            #[cfg(target_os = "linux")]
            ControlMessageOwned::Ipv4Ttl(n) => Some(n as u8),
            #[cfg(any(target_os = "linux", target_os = "freebsd"))]
            ControlMessageOwned::Ipv6HopLimit(n) => Some(n as u8),
            // nix doesn't yet decode Darwin's IPV6_HOPLIMIT control message.
            #[cfg(target_os = "macos")]
            ControlMessageOwned::Unknown(c)
                if c.cmsg_header.cmsg_level == nix::libc::IPPROTO_IPV6
                    && c.cmsg_header.cmsg_type == nix::libc::IPV6_HOPLIMIT =>
            {
                i32::from_ne_bytes(c.data_bytes.try_into().ok()?)
                    .try_into()
                    .ok()
            }
            _ => None,
        });
        #[cfg(target_os = "linux")]
        let error = msg.cmsgs()?.find_map(|item| match item {
            ControlMessageOwned::Ipv4RecvErr(e, _) | ControlMessageOwned::Ipv6RecvErr(e, _) => {
                Some(match (self.echo.v6, e.ee_type, e.ee_code) {
                    (false, 11, _) | (true, 3, _) => "Time to live exceeded",
                    (false, 3, 4) | (true, 2, _) => "Packet too big",
                    (false, 3, _) | (true, 1, _) => "Destination unreachable",
                    _ => "ICMP error",
                })
            }
            _ => None,
        });
        #[cfg(not(target_os = "linux"))]
        let error = None;
        let Some((seq, header_ttl)) = self.echo.decode(&self.rx[..len], last_seq, error.is_some())
        else {
            return Ok(None);
        };
        Ok(Some(Response {
            seq,
            at,
            ttl: ttl.or(header_ttl),
            error,
        }))
    }
}

fn bind(socket: &Socket, source: &str, v6: bool) -> Result<()> {
    if let Ok(ip) = source.parse::<IpAddr>() {
        ensure!(
            ip.is_ipv6() == v6,
            "source and destination address families differ"
        );
        socket.bind(&SocketAddr::new(ip, 0).into())?;
        return Ok(());
    }
    #[cfg(target_os = "linux")]
    {
        ensure!(!source.is_empty(), "empty device name");
        socket.bind_device(Some(source.as_bytes()))?;
    }
    #[cfg(target_os = "macos")]
    {
        let index = std::num::NonZeroU32::new(nix::net::if_::if_nametoindex(source)?);
        if v6 {
            socket.bind_device_by_index_v6(index)?;
        } else {
            socket.bind_device_by_index_v4(index)?;
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let addr = nix::ifaddrs::getifaddrs()?
            .filter(|iface| iface.interface_name == source)
            .filter_map(|iface| iface.address)
            .find_map(|addr| {
                if v6 {
                    addr.as_sockaddr_in6().map(|a| SocketAddr::V6((*a).into()))
                } else {
                    addr.as_sockaddr_in().map(|a| SocketAddr::V4((*a).into()))
                }
            })
            .context("no matching local address")?;
        socket.bind(&addr.into())?;
    }
    Ok(())
}

struct Echo {
    v6: bool,
    id: u16,
    token: u64,
    size: usize,
}

impl Echo {
    fn encode(&self, seq: u64, packet: &mut [u8]) {
        packet[0] = if self.v6 { 128 } else { 8 };
        packet[1..4].fill(0);
        packet[4..6].copy_from_slice(&self.id.to_be_bytes());
        packet[6..8].copy_from_slice(&(seq as u16).to_be_bytes());
        let len = (packet.len() - HEADER).min(8);
        packet[HEADER..HEADER + len].copy_from_slice(&self.tag(seq)[..len]);
        // The kernel supplies the ICMPv6 checksum, including the pseudo-header.
        if !self.v6 {
            let sum = checksum(packet);
            packet[2..4].copy_from_slice(&sum.to_be_bytes());
        }
    }

    fn tag(&self, seq: u64) -> [u8; 8] {
        // Include the wrap count even when the payload has room for only one byte.
        (self.token ^ (seq >> 16)).to_le_bytes()
    }

    fn decode(&self, mut packet: &[u8], last: u64, error: bool) -> Option<(u64, Option<u8>)> {
        let mut ttl = None;
        // Raw IPv4 and Darwin ICMP sockets include the IP header and its options.
        if !self.v6 && packet.first()? >> 4 == 4 {
            let header = usize::from(packet[0] & 0xf) * 4;
            if header < 20 || *packet.get(9)? != 1 {
                return None;
            }
            ttl = Some(packet[8]);
            packet = packet.get(header..)?;
        }
        // Linux's error queue returns the original, possibly truncated, request.
        let kind = match (self.v6, error) {
            (false, false) => 0,
            (true, false) => 129,
            (false, true) => 8,
            (true, true) => 128,
        };
        if packet.len() < HEADER
            || packet[0] != kind
            || packet[1] != 0
            || packet[4..6] != self.id.to_be_bytes()
        {
            return None;
        }
        let wire = u16::from_be_bytes([packet[6], packet[7]]);
        let seq = last.checked_sub((last as u16).wrapping_sub(wire) as u64)?;
        let len = (packet.len() - HEADER).min(8);
        if !error
            && (packet.len() != self.size
                || packet[HEADER..HEADER + len] != self.tag(seq)[..len]
                || (!self.v6 && checksum(packet) != 0))
        {
            return None;
        }
        Some((seq, ttl))
    }
}

fn checksum(packet: &[u8]) -> u16 {
    let mut words = packet.chunks_exact(2);
    let mut sum: u32 = words
        .by_ref()
        .map(|w| u16::from_be_bytes([w[0], w[1]]) as u32)
        .sum();
    if let [last] = words.remainder() {
        sum += u32::from(*last) << 8;
    }
    while sum > 0xffff {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    !(sum as u16)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn echo(v6: bool, size: usize) -> Echo {
        Echo {
            v6,
            id: 0x1234,
            token: 0x5678,
            size,
        }
    }

    fn reply(echo: &Echo, seq: u64) -> Vec<u8> {
        let mut packet = vec![0; echo.size];
        echo.encode(seq, &mut packet);
        packet[0] = if echo.v6 { 129 } else { 0 };
        if !echo.v6 {
            packet[2..4].fill(0);
            let sum = checksum(&packet);
            packet[2..4].copy_from_slice(&sum.to_be_bytes());
        }
        packet
    }

    #[test]
    fn checksum_handles_odd_bytes_and_carry() {
        assert_eq!(checksum(&[0x08, 0, 0, 0, 0, 1, 0, 1]), 0xf7fd);
        assert_eq!(checksum(&[0x01]), 0xfeff);
        assert_eq!(checksum(&[0xff, 0xff, 0x01]), 0xfeff);
        let mut packet = [0; 23];
        echo(false, 23).encode(42, &mut packet);
        assert_eq!(&packet[4..8], &[0x12, 0x34, 0, 42]);
        assert_eq!(checksum(&packet), 0);
    }

    #[test]
    fn accepts_ping_replies_in_both_families_with_short_payloads() {
        for v6 in [false, true] {
            for size in [8, 9, 15, 16, 64] {
                let codec = echo(v6, size);
                let packet = reply(&codec, 17);
                assert_eq!(codec.decode(&packet, 18, false), Some((17, None)));
                for len in 0..size {
                    assert!(codec.decode(&packet[..len], 17, false).is_none());
                }
            }
        }
    }

    #[test]
    fn strips_ipv4_options_and_reads_ttl() {
        let codec = echo(false, 64);
        let mut packet = vec![0; 24];
        packet[0] = 0x46;
        packet[8] = 57;
        packet[9] = 1;
        packet.extend(reply(&codec, 1));
        assert_eq!(codec.decode(&packet, 1, false), Some((1, Some(57))));
        for len in 0..packet.len() {
            assert!(codec.decode(&packet[..len], 1, false).is_none());
        }
        packet[0] = 0x42;
        assert!(codec.decode(&packet, 1, false).is_none());
    }

    #[test]
    fn rejects_unrelated_echo_traffic_and_mismatched_payloads() {
        let codec = echo(false, 64);
        let packet = reply(&codec, 2);
        for field in [0, 1, 2, 4, 5, 8, 63] {
            let mut corrupted = packet.clone();
            corrupted[field] ^= 1;
            assert!(codec.decode(&corrupted, 2, false).is_none());
        }
        assert!(codec.decode(&packet, 1, false).is_none());
        let mut request = vec![0; 64];
        codec.encode(2, &mut request);
        assert!(codec.decode(&request, 2, false).is_none());
        assert_eq!(codec.decode(&request[..8], 2, true), Some((2, None)));
    }

    #[test]
    fn expands_sequence_numbers_across_wrap_and_rejects_stale_packets() {
        let codec = echo(true, 9);
        let previous = reply(&codec, 65535);
        let current = reply(&codec, 65536);
        assert_eq!(codec.decode(&previous, 65537, false), Some((65535, None)));
        assert_eq!(codec.decode(&current, 65537, false), Some((65536, None)));
        assert!(codec.decode(&reply(&codec, 1), 65537, false).is_none());
    }

    #[test]
    fn scheduler_keeps_sending_during_loss_and_counts_duplicate_replies_once() {
        use crate::stats::{Event, Stats, Status};
        use clap::Parser;
        use std::os::unix::net::UnixDatagram;
        use std::sync::atomic::AtomicBool;

        // Drive the real polling and timeout loop without depending on network conditions.
        let (sender, peer) = UnixDatagram::pair().unwrap();
        sender.set_nonblocking(true).unwrap();
        let socket = Icmp {
            target: "127.0.0.1:0".parse().unwrap(),
            socket: sender.into(),
            echo: echo(false, 64),
            tx: vec![0; 64],
            rx: vec![0; 128],
            control: nix::cmsg_space!(i32),
        };
        let args = Args::parse_from(["ting", "-c3", "-i0.01", "-W0.15", "127.0.0.1"]);
        let mut stats = Stats::default();
        let mut completions = Vec::new();
        let elapsed = crate::probe::run(
            socket,
            &args,
            Instant::now(),
            &AtomicBool::new(false),
            |event| {
                stats.record(event);
                match event {
                    Event::Sent { seq: 3, .. } => {
                        for seq in [3, 3, 2] {
                            peer.send(&reply(&echo(false, 64), seq))?;
                        }
                    }
                    Event::Finished { seq, .. } => completions.push(seq),
                    _ => {}
                }
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(completions, [3, 2, 1]);
        assert_eq!((stats.sent, stats.received, stats.lost), (3, 2, 1));
        assert_eq!(stats.history[0].status, Status::Timeout);
        assert!(elapsed >= args.timeout);
    }
}
