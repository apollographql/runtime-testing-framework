FROM --platform=$BUILDPLATFORM rust:1.100.1@sha256:df62ac7989cb1de3fe91497ed50fdb5148534baafcb75bdabef0a5f7b965f7a2 AS build

# aws-lc-rs (pulled in via rustls/reqwest) needs cmake and clang
RUN apt-get update && apt-get install -y cmake clang && rm -rf /var/lib/apt/lists/*

WORKDIR /runtime-testing-framework

COPY ./Cargo.lock ./Cargo.lock
COPY ./Cargo.toml ./Cargo.toml
COPY ./crates ./crates

# Cache mounts persist the cargo registry and compiled deps between builds so only
# rtf-orchestrator-ui (and any locally-changed workspace crates) need recompiling.
# The HTML templates and vendored htmx are embedded into the binary at compile time,
# so no assets need to be copied into the runtime image.
# The binary is copied out to / because cache mounts are not available to later stages.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    --mount=type=cache,target=/runtime-testing-framework/target \
    cargo build --release --package rtf-orchestrator-ui \
    && cp target/release/rtf-orchestrator-ui /rtf-orchestrator-ui


FROM --platform=$BUILDPLATFORM debian:trixie-slim@sha256:8aa5a7bf5a1955bddbe7d74fcdd0b91ab30e74362a8b73af672b0481b35b44a0

RUN apt-get update && apt-get install -y ca-certificates curl && rm -rf /var/lib/apt/lists/*

COPY --from=build /rtf-orchestrator-ui .

ENTRYPOINT ["./rtf-orchestrator-ui"]
