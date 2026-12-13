# syntax=docker/dockerfile:1.7

ARG OWLSPACE_BINARY_SOURCE=source

FROM node:24-slim AS pwa

WORKDIR /web
COPY crates/owlspace-server/web/package.json crates/owlspace-server/web/pnpm-lock.yaml crates/owlspace-server/web/pnpm-workspace.yaml ./
RUN corepack pnpm install --frozen-lockfile
COPY crates/owlspace-server/web/ ./
RUN corepack pnpm run build

FROM rust:1-trixie AS binary-source

WORKDIR /workspace
COPY Cargo.toml Cargo.lock rust-toolchain.toml README.md ./
COPY crates/owlspace-types crates/owlspace-types
COPY crates/owlspace-client crates/owlspace-client
COPY crates/owlspace-cli crates/owlspace-cli
COPY crates/owlspace-server/Cargo.toml crates/owlspace-server/build.rs crates/owlspace-server/
COPY crates/owlspace-server/src crates/owlspace-server/src
COPY crates/owlspace-server/migrations crates/owlspace-server/migrations
COPY crates/owlspace-server/skills crates/owlspace-server/skills
COPY --from=pwa /web/dist crates/owlspace-server/web/dist

RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/usr/local/cargo/git,sharing=locked \
    --mount=type=cache,target=/workspace/target,sharing=locked \
    cargo build --release --locked --package owlspace-server --bin owlspace-server \
    && install -D -m 0755 /workspace/target/release/owlspace-server /out/owlspace-server

FROM debian:trixie-slim AS binary-prebuilt

ARG TARGETARCH
COPY dist/docker-binaries/${TARGETARCH}/owlspace-server /out/owlspace-server
RUN chmod 0755 /out/owlspace-server

FROM binary-${OWLSPACE_BINARY_SOURCE} AS binary

# The runtime must support binaries built on Ubuntu 24.04 in CI.
FROM debian:trixie-slim AS runtime

ARG OWLSPACE_VERSION=dev
ARG VCS_REF=unknown
ARG SOURCE_URL=https://github.com/owlfoundry/owlspace

LABEL org.opencontainers.image.title="OwlSpace" \
      org.opencontainers.image.description="Coordinate humans and AI agents across machines" \
      org.opencontainers.image.source="${SOURCE_URL}" \
      org.opencontainers.image.url="https://owlspace.app" \
      org.opencontainers.image.version="${OWLSPACE_VERSION}" \
      org.opencontainers.image.revision="${VCS_REF}" \
      org.opencontainers.image.licenses="AGPL-3.0-only"

RUN apt-get update \
    && apt-get install --yes --no-install-recommends ca-certificates curl tini \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --gid 10001 owlspace \
    && useradd --uid 10001 --gid owlspace --no-create-home --home-dir /nonexistent --shell /usr/sbin/nologin owlspace \
    && install -d -o owlspace -g owlspace -m 0750 /var/lib/owlspace

COPY --from=binary --chown=owlspace:owlspace /out/owlspace-server /usr/local/bin/owlspace-server
COPY --chown=owlspace:owlspace LICENSE /usr/share/licenses/owlspace/LICENSE

USER owlspace
WORKDIR /var/lib/owlspace

EXPOSE 8080

HEALTHCHECK --interval=30s --timeout=3s --start-period=5s --retries=3 \
  CMD curl --fail --silent --show-error http://127.0.0.1:8080/healthz >/dev/null || exit 1

ENTRYPOINT ["/usr/bin/tini", "--", "/usr/local/bin/owlspace-server"]
