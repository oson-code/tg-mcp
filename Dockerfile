# syntax=docker/dockerfile:1
# telegram-mcp and telegram-mcp-login for a server. compose.yaml runs both from this image.
# A release puts its own programs in place of the build stage (see .github/workflows/release.yml).

# The version matches rust-toolchain.toml, which is left out so rustup does not fetch the lint
# and coverage tools it also asks for.
FROM rust:1.100.1-trixie AS build
WORKDIR /src
# The release profile's full LTO needs more memory than small servers have.
ENV CARGO_PROFILE_RELEASE_LTO=thin CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
COPY Cargo.toml Cargo.lock ./
COPY crates crates
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p telegram-mcp -p telegram-mcp-login \
    && mkdir /out \
    && cp target/release/telegram-mcp target/release/telegram-mcp-login /out/

FROM debian:trixie-slim
LABEL org.opencontainers.image.source="https://github.com/oson-code/tg-mcp" \
      org.opencontainers.image.description="Telegram MCP server for your own server, behind a passcode" \
      org.opencontainers.image.licenses="Apache-2.0"
# ffmpeg is for the view_video tool.
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates ffmpeg \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --uid 10001 --home-dir /data --shell /usr/sbin/nologin telegram \
    && install -d -o telegram -g telegram -m 700 /data /data/Downloads
COPY --from=build /out/ /usr/local/bin/
COPY LICENSE NOTICE /usr/share/doc/telegram-mcp/
ENV HOME=/data
WORKDIR /data
USER telegram
VOLUME /data
CMD ["telegram-mcp"]
