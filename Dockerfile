FROM docker.io/library/rust:1.100.1-alpine3.25@sha256:b8769b1979dc43609b76fbdedeef1cf9eab05958d18dea18cf8a73e6f50a4ba8 AS build
WORKDIR /build
COPY Cargo.toml Cargo.lock ./
COPY src/ src/
COPY tests/ tests/

# Apply static linking to the target while keeping procedural macros loadable.
RUN set -eu; \
    target="$(rustc -vV | sed -n 's/^host: //p')"; \
    export RUSTFLAGS="-C target-feature=+crt-static"; \
    cargo test --locked --release --target "$target"; \
    cargo build --locked --release --target "$target" --bin ting; \
    cp "target/$target/release/ting" /ting

FROM gcr.io/distroless/static-debian13:nonroot@sha256:8ce6dd87e9823c5b48dcfb2c8604714ccb351ce59607327bcc4957448da279b5
LABEL org.opencontainers.image.title="ting" \
      org.opencontainers.image.authors="Eduardo Silva" \
      org.opencontainers.image.description="A terminal ping monitor with live latency bars" \
      org.opencontainers.image.licenses="Apache-2.0"
COPY --from=build /ting /ting
COPY LICENSE /usr/share/licenses/ting/LICENSE
USER 65532:65532
ENTRYPOINT ["/ting"]
CMD ["--help"]
