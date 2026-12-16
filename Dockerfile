FROM rust:1.96.1-slim-trixie AS build
WORKDIR /app
COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN --mount=type=cache,target=/usr/local/cargo/registry \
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
