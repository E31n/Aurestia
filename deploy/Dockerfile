# Build from the workspace root with -f deploy/Dockerfile.
FROM rust:1.100.1-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY .cargo/config.toml .cargo/config.toml
COPY crates crates
COPY vendor/symphonia-codec-aac vendor/symphonia-codec-aac
COPY ui ui
COPY apps apps
COPY assets assets
COPY tools tools
COPY LICENSE NOTICE.md ./
COPY packaging/*-LICENSE.txt packaging/
COPY packaging/notices packaging/notices
COPY android/design/src/main/assets android/design/src/main/assets
COPY plan/contracts plan/contracts
RUN cargo build --locked --release -p aurestia-relay && strip target/release/aurestia-relay

# Accept a prepared web bundle, or build it in a clean checkout.
RUN apt-get update && apt-get install -y --no-install-recommends python3
RUN if [ ! -f apps/web/dist/index.html ]; then \
        set -eu; \
        test -f apps/web/index.html || { echo 'Supply apps/web/dist or the web app source with its Trunk index.html.' >&2; exit 1; }; \
        apt-get install -y --no-install-recommends clang llvm nodejs ffmpeg; \
        rustup target add wasm32-unknown-unknown; \
        cargo install --locked trunk --version 0.22.3; \
        cd apps/web; \
        CARGO_PROFILE_RELEASE_OPT_LEVEL=s CARGO_PROFILE_RELEASE_LTO=thin \
        CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 CARGO_PROFILE_RELEASE_STRIP=debuginfo \
        CC_wasm32_unknown_unknown=clang AR_wasm32_unknown_unknown=llvm-ar trunk build --locked --release --dist dist; \
        node size_budget.mjs; \
        test -s dist/index.html; \
    fi
RUN python3 tools/release.py notices web --out apps/web/dist

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build /src/target/release/aurestia-relay /usr/local/bin/aurestia-relay
COPY --from=build /src/apps/web/dist/ /srv/web/
ENV AURESTIA_LISTEN=0.0.0.0:7700 AURESTIA_WEB_DIR=/srv/web
USER 65532:65532
EXPOSE 7700
HEALTHCHECK --interval=30s --timeout=3s --start-period=5s CMD ["curl", "--noproxy", "*", "-fsS", "http://127.0.0.1:7700/health"]
ENTRYPOINT ["/usr/local/bin/aurestia-relay"]
