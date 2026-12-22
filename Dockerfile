# syntax=docker/dockerfile:1

# ── Toolchain stage ────────────────────────────────────────────────────────
FROM rust:1-slim-bookworm AS toolchain

# The app workspace builds on nightly (edition 2024).
ARG NIGHTLY_TOOLCHAIN=nightly-2026-05-08

# Install build dependencies. jq reads the leptoskit CLI pin from
# [workspace.metadata.bin] so the image never copies the revision into this
# file.
RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        brotli \
        zip \
        jq \
        perl \
        pkg-config \
        fonttools \
        libssl-dev \
        curl \
        ca-certificates \
        xz-utils \
    && rm -rf /var/lib/apt/lists/*

RUN rustup toolchain install ${NIGHTLY_TOOLCHAIN} \
    && rustup default ${NIGHTLY_TOOLCHAIN}

WORKDIR /app

# ── CLI pin stage ──────────────────────────────────────────────────────────
# Resolve the leptoskit CLI pin from [workspace.metadata.bin] on its own. Root
# `cargo metadata` parses every workspace member, so the crates and the docs
# manifest must exist before it runs. The builder copies only the resolved
# version, so BuildKit reuses the cached CLI install below until the pin itself
# changes.
FROM toolchain AS cli-pin

COPY Cargo.toml Cargo.lock ./
COPY crates/ crates/
COPY docs/Cargo.toml docs/Cargo.toml
COPY docs/src/ docs/src/
RUN cargo metadata --no-deps --format-version 1 \
        | jq -re '.metadata.bin.leptoskit_cli.version' >/leptoskit-cli-version

# ── Builder stage ──────────────────────────────────────────────────────────
FROM toolchain AS builder

COPY --from=cli-pin /leptoskit-cli-version /leptoskit-cli-version

# Install the leptoskit CLI from the SAME release the workspaces pin in
# [workspace.metadata.bin]. Compiling it here takes as long as compiling the
# website, and leptoskit Cloud stops a build after 60 minutes, so this takes
# the binary that release published. The digests below belong to the pinned
# version: after a leptoskit bump the build stops here until they are replaced
# with those of the new release.
#
# `leptoskit generate deploy` cannot export this workspace (the root crates
# monochange_core, monochange_github, and monochange_hosting are path
# dependencies outside the app/ workspace, which the upstream exporter refuses
# to move or vendor), so this hand-maintained recipe follows the upstream
# deployment and runtime conventions with the real schemas instead: it is a
# reviewed deployment, not generated output.
RUN set -eu \
    && version="$(cat /leptoskit-cli-version)" \
    && arch="$(dpkg --print-architecture)" \
    && case "$arch" in \
        amd64) target=x86_64-unknown-linux-musl; sha=436c4c0e5c511fc51cf9bb742703c5672de77754ed1ab204b417b64f3664d36f ;; \
        arm64) target=aarch64-unknown-linux-musl; sha=6bf9f0537f796bd54f4f9b3006ad03a8ab131cb359d68f3efe06936ca806f093 ;; \
        *) echo "unsupported architecture: $arch" >&2; exit 1 ;; \
    esac \
    && curl -fsSL "https://github.com/leptoskit/leptoskit/releases/download/v${version}/leptoskit-${target}-v${version}.tar.gz" -o /tmp/leptoskit.tar.gz \
    && { printf '%s  /tmp/leptoskit.tar.gz\n' "$sha" | sha256sum -c - \
        || { echo "The Dockerfile has no digest for leptoskit ${version}: copy the sha256 of leptoskit-${target}-v${version}.tar.gz from its GitHub release" >&2; exit 1; }; } \
    && tar -xzf /tmp/leptoskit.tar.gz -C /usr/local/bin --no-same-owner leptoskit \
    && rm -f /tmp/leptoskit.tar.gz \
    && test "$(leptoskit --version)" = "leptoskit ${version}"

# Install Tailwind CSS v4 standalone binary (Linux glibc). The leptoskit
# tooling plugin compiles the site CSS with it before precompression.
RUN arch="$(dpkg --print-architecture)" \
    && case "$arch" in \
        amd64) tw_arch=x64 ;; \
        arm64) tw_arch=arm64 ;; \
        *) echo "unsupported architecture: $arch" >&2; exit 1 ;; \
    esac \
    && curl -fsSLO "https://github.com/tailwindlabs/tailwindcss/releases/download/v4.2.1/tailwindcss-linux-${tw_arch}" \
    && chmod +x "tailwindcss-linux-${tw_arch}" \
    && mv "tailwindcss-linux-${tw_arch}" /usr/local/bin/tailwindcss \
    && tailwindcss --help

# Pinned Node.js 24.24.0, the same release CI's actions/setup-node installs,
# so the leptoskit tooling plugin runs here exactly as it does in CI. The
# plugin is dependency-free TypeScript (Node type stripping, no node_modules);
# verify the pinned digest from the official SHASUMS256.txt before extracting.
RUN arch="$(dpkg --print-architecture)" \
    && case "$arch" in \
        amd64) node_arch=x64; node_sha=e18f625c59096773a08eabc889e41a9b44a265478ca3ad36441b66f8216dde17 ;; \
        arm64) node_arch=arm64; node_sha=1d72b6c0f94bed300f455af7a57c373b1b899cf6768c51176b336a200db5de31 ;; \
        *) echo "unsupported architecture: $arch" >&2; exit 1 ;; \
    esac \
    && curl -fsSL "https://nodejs.org/dist/v24.24.0/node-v24.24.0-linux-${node_arch}.tar.xz" -o /tmp/node.tar.xz \
    && printf '%s  /tmp/node.tar.xz\n' "$node_sha" | sha256sum -c - \
    && tar -xJf /tmp/node.tar.xz -C /usr/local --strip-components=1 --no-same-owner \
    && rm -f /tmp/node.tar.xz \
    && node --version

# Copy the workspace. The leptoskit tooling plugin (on PATH as
# `leptoskit-plugin-monochange-web-assets`) compiles the site CSS and subsets
# the fonts inside the build.
COPY Cargo.toml Cargo.lock ./
COPY crates/ crates/
COPY docs/Cargo.toml docs/Cargo.toml
COPY docs/src/ docs/src/
COPY app/ app/
COPY scripts/leptoskit-plugin/ scripts/leptoskit-plugin/
RUN chmod +x scripts/leptoskit-plugin/leptoskit-plugin-monochange-web-assets \
    && ln -s /app/scripts/leptoskit-plugin/leptoskit-plugin-monochange-web-assets /usr/local/bin/leptoskit-plugin-monochange-web-assets \
    && printf '%s' '{"protocol":1,"plugin":"monochange-web-assets","hook":"describe","context":{}}' \
        | leptoskit-plugin-monochange-web-assets \
        | grep '"ok":true'

# Build the server and its site with the provenance-verified leptoskit CLI. The
# site lands in a fresh directory of this layer, precompressed, so nothing from
# an earlier build can end up in it.
# The cargo registry and target directory live in BuildKit cache mounts so
# dependency artifacts survive between image builds; anything the final image
# needs is copied out of the mounts because their contents are not part of the
# layer. The server binary is stripped here rather than through a cargo profile,
# which would also strip proc-macro dylibs and corrupt them on macOS hosts.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/app/app/target \
    set -eu \
    && (cd app && leptoskit build --release --platform web --out /site) \
    && strip app/target/release/monochange_app \
    && cp app/target/release/monochange_app /monochange_app \
    && app/deploy/mcp-plugins.sh leptoskit /monochange_app /site/monochange-mcp.zip \
    && test -f /site/pkg/site/monochange_app.css \
    && test -f /site/pkg/site/monochange_app.css.br \
    && test -f /site/pkg/site/monochange_app.css.gz \
    && test -f /site/fonts/bricolage-800.woff2 \
    && test -f /site/fonts/hanken-400.woff2 \
    && test -f /site/fonts/hanken-700.woff2 \
    && test -f /site/favicon.svg \
    && test -f /site/branding/social.png

# ── Final stage ────────────────────────────────────────────────────────────
FROM debian:bookworm-slim

# Monosecret's 1Password provider reads items through the `op` CLI, so the
# image bundles it for the production profile.
ARG OP_VERSION=v2.30.3
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl unzip util-linux sqlite3 restic \
    && arch="$(dpkg --print-architecture)" \
    && case "$arch" in \
        amd64) op_arch=amd64 ;; \
        arm64) op_arch=arm64 ;; \
        *) echo "unsupported architecture: $arch" >&2; exit 1 ;; \
    esac \
    && curl -fsSL "https://cache.agilebits.com/dist/1P/op2/pkg/${OP_VERSION}/op_linux_${op_arch}_${OP_VERSION}.zip" -o /tmp/op.zip \
    && unzip /tmp/op.zip op -d /usr/local/bin \
    && chmod +x /usr/local/bin/op \
    && rm -f /tmp/op.zip \
    && op --version \
    && apt-get purge -y --auto-remove curl unzip \
    && rm -rf /var/lib/apt/lists/*

# Create app user
RUN useradd -m -u 1000 app

# Copy static assets and binary from builder
# leptoskit Cloud reads the site's /pkg files out of the image at /app/dist to
# serve them from its edge, so the site has to be there.
COPY --from=builder /site /app/dist
COPY --from=builder /monochange_app /app/monochange_app
COPY app/monosecret.toml /app/monosecret.toml
COPY --chmod=755 app/deploy/cloud-data.sh /usr/local/bin/cloud-data
COPY app/deploy/docker-entrypoint.sh /usr/local/bin/monochange-app-entrypoint

# Ensure correct permissions and create the SQLite data directory.
RUN mkdir -p /data \
    && chmod +x /usr/local/bin/monochange-app-entrypoint \
    && chown -R app:app /app /data

# Cloud requires a numeric, unprivileged image user. Compose explicitly
# starts the credential bootstrap as root, then drops to this same uid.
USER 1000:1000
WORKDIR /app

# Monosecret (its config and audit log) and the 1Password CLI must use the
# unprivileged user's home after the entrypoint drops privileges, rather than
# probing root's private config.
ENV HOME=/home/app
ENV MONOSECRET_PROFILE=cloud
ENV DATABASE_URL=sqlite:///data/app.db
ENV LEPTOSKIT_SITE_ROOT=/app/dist
ENV RUST_LOG=info
ENV PORT=3000

VOLUME ["/data"]

EXPOSE 3000

ENTRYPOINT ["monochange-app-entrypoint"]
CMD ["./monochange_app"]
