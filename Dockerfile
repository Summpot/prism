# syntax=docker/dockerfile:1

ARG RUST_MUSL_IMAGE=x86_64-musl-stable
ARG MUSL_TARGET=x86_64-unknown-linux-musl

# ---------- Stage 1: build Rust binary ----------
FROM docker.io/blackdex/rust-musl:${RUST_MUSL_IMAGE} AS build

WORKDIR /home/rust/src

# Cache deps first.
COPY Cargo.toml Cargo.lock ./
COPY crates/prism/Cargo.toml crates/prism/Cargo.toml
COPY thirdparty/yggdrasil-rs/Cargo.toml thirdparty/yggdrasil-rs/Cargo.toml
COPY thirdparty/yggdrasil-rs/crates/ thirdparty/yggdrasil-rs/crates/

# Cargo requires at least one target file (src/main.rs or src/lib.rs) to exist
# when parsing a package manifest. Create placeholder files so `cargo fetch`
# can run before we copy the Rust sources. Restrict the build workspace
# before Cargo resolves the desktop's sibling CPUI path dependencies.
RUN sed -i '/"crates\/prism-gui",/d' Cargo.toml \
    && mkdir -p crates/prism/src \
    && printf 'fn main() {}\n' > crates/prism/src/main.rs \
    && touch crates/prism/src/lib.rs \
    && printf 'fn main() {}\n' > crates/prism/build.rs

RUN --mount=type=cache,target=/home/rust/.cargo/registry \
    --mount=type=cache,target=/home/rust/src/target \
    cargo fetch

# Copy the headless application and its embedded middleware.
COPY rust-toolchain.toml ./
COPY crates/prism/build.rs crates/prism/
COPY crates/prism/src/ crates/prism/src/
COPY middlewares/ middlewares/

ARG MUSL_TARGET
RUN --mount=type=cache,target=/home/rust/.cargo/registry \
    --mount=type=cache,target=/home/rust/src/target \
    cargo build --locked --release -p prism_native --bin prism --no-default-features --target ${MUSL_TARGET} \
    && cp -f /home/rust/src/target/${MUSL_TARGET}/release/prism /home/rust/prism

# ---------- Stage 2: minimal runtime image ----------
FROM alpine:3.20

ARG MUSL_TARGET

RUN apk add --no-cache ca-certificates su-exec \
    && addgroup -S -g 10001 prism \
    && adduser -S -D -H -u 10001 -G prism prism

# Default workdir on Linux is /var/lib/prism. Ensure the non-root user can write there.
RUN mkdir -p /var/lib/prism \
    && chown -R prism:prism /var/lib/prism

COPY --from=build /home/rust/prism /usr/local/bin/prism

COPY docker-entrypoint.sh /usr/local/bin/docker-entrypoint.sh
RUN chmod +x /usr/local/bin/docker-entrypoint.sh

# Prism auto-detects prism.toml > prism.yaml > prism.yml from CWD.
# Use /etc/prism to align with the Linux default config path (/etc/prism/prism.toml).
WORKDIR /etc/prism

# Prism runs as a non-root user by default, but bind mounts (especially on Docker Desktop)
# can cause permission mismatches; the entrypoint will attempt to drop privileges when safe.
RUN mkdir -p /etc/prism \
    && chown -R prism:prism /etc/prism

EXPOSE 25565 8080 7000

USER prism

ENTRYPOINT ["/usr/local/bin/docker-entrypoint.sh"]
