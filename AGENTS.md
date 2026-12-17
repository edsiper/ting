# Working on ting

ting is a Rust terminal ping monitor for Linux, macOS and other Unix systems.
Use Rust 1.88 or newer and the 2024 edition. Keep the binary compatible with
`#![forbid(unsafe_code)]`.

## Where to make changes

- `src/cli.rs` defines flags and selects interactive or plain output.
  `src/main.rs` handles signals, the final report and exit status.
- `src/icmp.rs` handles native IPv4 and IPv6 sockets, platform differences,
  packet encoding and reply validation.
- `src/probe.rs` schedules requests and timeouts. `src/stats.rs` keeps session
  totals and a bounded history of recent requests.
- `src/ui/` contains the Ratatui dashboard, keyboard controls and chart.
  `src/output.rs` formats plain output and the final summary.
- `Dockerfile` builds the static Linux binary for the Distroless image.
  `.github/workflows/container.yml` tests AMD64 and ARM64 images and publishes
  them together on Docker Hub as `edsiper/ting`.
- `Formula/ting.rb` makes this repository a Homebrew tap. The Homebrew
  workflow updates the source revision, version and checksum after testing
  a release tag on macOS.

## Behavior to preserve

- Keep timing independent of rendering. Freezing the view must leave probes
  running. Use monotonic time for round trips, intervals and deadlines.
- Match replies to requests even when they arrive out of order or the 16-bit
  sequence number wraps. Count each request once. Exclude pending requests
  from live loss and count unanswered requests in the final report.
- Keep redirected output free of terminal control sequences. Restore the
  screen, cursor and input settings on exit, including errors and interrupts.
- Update `README.md` and CLI help when flags, controls or defaults change.
- Keep Docker Hub credentials out of pull request builds. Only publish the
  images that passed both architecture checks.

## Verification

Check `rustc --version` and `cargo --version` if a build fails before
compilation. When a system compiler shadows rustup, select the matching
toolchain in the current shell.

```sh
export PATH="$(dirname "$(rustup which rustc)"):$PATH"
```

Run these checks from the repository root for Rust changes.

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

Keep the default suite independent of network access. Use local socket pairs
for packet loss or reordering tests and Ratatui buffers for layout tests.
With IPv4 and IPv6 loopback ICMP access, run
`cargo test --locked -- --include-ignored` to include live probes and the
pseudo-terminal cleanup test.

For visual changes, run `cargo run --locked -- -i 0.2 localhost`. Check a
narrow window, monochrome output, freeze and resume, and the summary after
quitting. Check that packet bars remain separate at default line spacing.
Capture `docs/ting.png` from the running dashboard in a 95 × 30 truecolor
terminal and update the README caption when the appearance changes.

For platform changes, distinguish cross-compilation from tests run on the
target OS. For container changes, build the image and run the workflow's
loopback check with all capabilities dropped.
