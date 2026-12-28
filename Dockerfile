FROM scratch AS nsh-amd64
ADD --checksum=sha256:2458511b198e31e2c561a5ca4ac34bc84d0f4bcf3359eff6980d3c23385087b5 https://github.com/longbridge/nsh/releases/download/v0.11.1/nsh-linux-x86_64.tar.gz /cli.tar.gz
FROM scratch AS nsh-arm64
ADD --checksum=sha256:e5e0d2682134d42f060d3e081e18db92f96632b795269995d5ddeb85867a2e23 https://github.com/longbridge/nsh/releases/download/v0.11.1/nsh-linux-arm64.tar.gz /cli.tar.gz
FROM nsh-${TARGETARCH} AS nsh
ADD --checksum=sha256:ff93fe790e0443219fe157598dee6bf35bc5cd7c7b6cfbd9a352f2ad72d613f3 https://github.com/longbridge/nsh/releases/download/v0.11.1/nsh-web.tar.gz /web.tar.gz

FROM rust:1.100.0-slim-trixie AS build
ARG CARGO_BUILD_JOBS=3
WORKDIR /app
RUN apt-get update && apt-get install -y --no-install-recommends clang llvm && rm -rf /var/lib/apt/lists/* \
    && rustup target add wasm32-unknown-unknown
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    cargo install wasm-bindgen-cli --version 0.2.130 --locked
RUN --mount=from=nsh,target=/nsh \
    tar -xzf /nsh/cli.tar.gz -C /usr/local --strip-components=1 nsh/bin/nsh \
    && tar -xzf /nsh/web.tar.gz -C /usr/local --strip-components=1
COPY Cargo.toml Cargo.lock build.rs nsh.json nsh.lock ./
COPY ext ./ext
COPY web ./web
COPY src ./src
COPY skills/herdrd ./skills/herdrd
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/app/.nsh \
    --mount=type=cache,target=/app/target \
    cargo build --release --locked && cp target/release/herdrd /herdrd

# SHA-256 values from https://releases.herdr.dev/core/0.1.23/manifest.json
FROM scratch AS core-amd64
ADD --checksum=sha256:c2779a183d8dae5183e08a3492b7fcb24e95d5da26386428365a884a9c02066d https://releases.herdr.dev/core/0.1.23/herdr-core-linux-x86_64.tar.gz /core.tar.gz
FROM scratch AS core-arm64
ADD --checksum=sha256:7ea2d4a3ed1d5b8b93331f72666aabf6e219dc73c1791a84ab4ff4a6ef93483d https://releases.herdr.dev/core/0.1.23/herdr-core-linux-aarch64.tar.gz /core.tar.gz
FROM core-${TARGETARCH} AS core

FROM debian:trixie-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates iproute2 iptables \
    && rm -rf /var/lib/apt/lists/* && useradd -m -s /bin/sh member \
    && install -d -m 700 -o member -g member /var/lib/herdrd
RUN --mount=from=core,source=/core.tar.gz,target=/core.tar.gz \
    tar -xzf /core.tar.gz -C /usr/local/bin herdr-core \
    && ln -s herdr-core /usr/local/bin/hc
COPY --from=build /herdrd /usr/local/bin/
COPY --chown=member:member config.example.yaml /home/member/.config/herdrd/config.yaml
ENV HOME=/home/member PATH=/usr/local/bin:/usr/sbin:/usr/bin:/bin
USER member
WORKDIR /home/member
ENTRYPOINT ["herdrd"]
