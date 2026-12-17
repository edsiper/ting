# ting

A live terminal ping monitor written in Rust. Each vertical bar represents one
ICMP echo request. The packet list shows the exact sequence, elapsed send time,
TTL, round-trip time and change from the previous reply.

![ting showing 64 localhost replies, zero packet loss and two latency spikes in amber](docs/ting.png)

*Captured live with `ting -i 0.2 localhost` in a 95 × 30 truecolor terminal.
RTT fell from 98 µs on request 63 to 63 µs on request 64, a change of −35 µs.*

## Install with Homebrew

This repository doubles as a [Homebrew tap](https://docs.brew.sh/Taps).
The formula builds ting from a pinned source archive and installs Rust as a
build dependency.

```sh
brew tap edsiper/ting https://github.com/edsiper/ting.git
brew install edsiper/ting/ting
ting -i 0.2 localhost
```

For updates, run `brew update` and `brew upgrade edsiper/ting/ting`.

## Run from source

Use Rust 1.88 or newer and a UTF-8 terminal.

```sh
cargo run --release --locked -- -i 0.2 localhost
```

To install the binary from this checkout, run `cargo install --locked --path .`.
You can also run `./target/release/ting` directly after building.

```sh
ting example.org
ting -4 -c 10 -i 0.5 -W 1 127.0.0.1
ting -6 -s 1200 ::1
ting -n -D -c 5 --plain example.org
ting -q -w 10 localhost
```

If a system compiler shadows rustup, put the matching toolchain first in the
current shell before running Cargo.

```sh
export PATH="$(dirname "$(rustup which rustc)"):$PATH"
```

## Read the display

Each column of segments represents one request, from oldest to newest.
The vertical scale adjusts to the visible requests and switches between
microseconds, milliseconds and seconds. Amber bars exceed 1.5 times the
median of the visible replies. A `×` marks a timeout or ICMP error.
A `•` marks a request still waiting for a reply.

The packet list shows the newest request first. **RTT** is the round-trip
time. **RTT CHANGE** compares it with the request one row below. For example,
`−17 µs` means the reply was 17 microseconds faster, and `+281 µs` means it
was 281 microseconds slower. The change uses the measurements before rounding
and stays blank unless both requests have replies.

The top row summarizes the entire session. **MDEV** is the population standard
deviation of round-trip times. Live loss excludes pending requests. The final
summary counts all unanswered requests as lost, including any still pending
when you quit. The graph retains the most recent 1,024 requests.

| Key | Action |
| --- | --- |
| Space | Freeze or resume the display. Pings continue in the background. |
| ← / → | Inspect an older or newer request in a frozen snapshot. |
| Home / End | Go to the oldest retained request or return to live data. |
| + / − | Widen or narrow the bars. |
| Tab | Toggle the packet list. |
| ? / F1 | Show keyboard shortcuts, the author and the project URL. |
| q / Ctrl+C | Restore the terminal and print final statistics. |

Small terminals use a compact chart. The dashboard respects `NO_COLOR`.
Use `--color always` or `--color never` to override it. ting uses the palette
shown above when `COLORTERM` is `truecolor` or `24bit`. Other color terminals
use the 256-color palette.

## Command line

`ting [OPTIONS] HOST` accepts one hostname or unicast IP address. With no
count or deadline it sends one request per second until interrupted.

| Option | Meaning |
| --- | --- |
| `-4`, `-6` | Select IPv4 or IPv6. The default follows the system resolver. |
| `-c N` | Send N requests and wait for their replies or timeouts. |
| `-i SEC` | Time between requests. Fractions down to 0.01 s are supported. |
| `-W SEC` | Per-request timeout, default 2 s. Requests can overlap. |
| `-w SEC` | Overall deadline from the start of probing. |
| `-s BYTES` | Payload size, default 56. The ICMP header adds 8 bytes. |
| `-t TTL` | Set the IPv4 TTL or IPv6 hop limit. |
| `-I SOURCE` | Bind to a local address or interface. |
| `-n`, `-D` | Use numeric reply addresses or prefix lines with Unix timestamps in plain mode. |
| `--plain` | Write one line per result. Also available as `--no-tui`. |
| `-q` | Only print the header and final summary. |

All time options use seconds on every platform. Run `ting --help` for the full
list. When either standard input or output is redirected, or `TERM=dumb`,
ting automatically uses plain output without screen control sequences.

Exit status is **0** if a reply arrived, **1** if none arrived, and **2** for
invalid arguments or a runtime error. When both `-c` and `-w` are set, success
requires the requested number of replies before the deadline.

## Platform notes

ting uses native ICMP sockets for IPv4 and IPv6. It does not spawn a system
`ping` process. On Linux, access to datagram ping sockets depends on
[`net.ipv4.ping_group_range`](https://man7.org/linux/man-pages/man7/icmp.7.html).
[macOS](https://developer.apple.com/library/archive/samplecode/SimplePing/Introduction/Intro.html)
also supports ICMP datagram sockets. If the datagram socket is unavailable,
ting tries a raw ICMP socket. Some Unix systems, including
[FreeBSD](https://man.freebsd.org/cgi/man.cgi?query=icmp6&sektion=4), may
require additional socket privileges. On BSD, an interface name selects a
matching local address. A firewall or destination that ignores echo requests
can produce 100% loss even when other services work.

## Docker

The [`edsiper/ting` image on Docker Hub](https://hub.docker.com/r/edsiper/ting)
supports Linux AMD64 and ARM64. It runs a statically linked `ting` binary as
an unprivileged user on a Distroless base.

```sh
docker run --rm -it --read-only --cap-drop ALL --security-opt no-new-privileges \
  --sysctl 'net.ipv4.ping_group_range=65532 65532' \
  edsiper/ting:latest -i 0.2 localhost
```

The sysctl allows the container's group to open ICMP datagram sockets.
Replace `localhost` with the destination you want to ping. Omit `-it` for
plain output. To build locally, run `docker build -t ting .` and use `ting`
as the image name.

### Publishing images

The [container workflow](.github/workflows/container.yml) builds and tests
both architectures on native runners. It saves each image as an artifact
that you can load with `docker load -i ting-linux-amd64.tar.gz` or
`docker load -i ting-linux-arm64.tar.gz`.

After both checks pass, pushes to `main` and manual runs on `main` publish
`edsiper/ting:latest`. A Git tag such as `v1.2.3` publishes `edsiper/ting:1.2.3`.
Each published image also gets a `sha-<full-commit-sha>` tag. Pull requests
only build and test.

Publishing requires the `DOCKERHUB_TOKEN` repository secret in GitHub Actions.
Use a Docker Hub access token for `edsiper` with read and write access.
Without the secret, the workflow saves the artifacts and skips publishing.

## Development

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

To include the real IPv4, IPv6 and pseudo-terminal checks, run
`cargo test --locked -- --include-ignored` on a machine with loopback ICMP
access. The default suite exercises the scheduler over a local socket pair
and renders the dashboard at multiple terminal sizes.

### Homebrew releases

Push a stable tag such as `v1.2.3` on a commit already on `main` with the
matching version in `Cargo.toml` and `Cargo.lock`. The [Homebrew workflow](.github/workflows/homebrew.yml)
pins the formula to that commit, computes the SHA-256 checksum and runs
`brew install` and `brew test` on macOS. After the checks pass, it updates
[`Formula/ting.rb`](Formula/ting.rb) on `main` using the repository's built-in
GitHub Actions token.

## Author

[Eduardo Silva](https://github.com/edsiper)

## License

ting is licensed under the [Apache License, Version 2.0](LICENSE).
