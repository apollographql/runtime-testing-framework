# Rust build image
FROM --platform=$BUILDPLATFORM rust:1.98.1@sha256:a8a5f0a1e5fe7dfe1d352591e4a1c7dd2c08fd70475cae872cf3458ba0df0546 AS builder

# aws-lc-rs (required by kube) needs cmake and clang
RUN apt-get update && apt-get install -y cmake clang && rm -rf /var/lib/apt/lists/*

WORKDIR /rtf

COPY Cargo.toml Cargo.lock ./
COPY crates/ ./crates/

# Build Rust binaries
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    --mount=type=cache,target=/rtf/target \
    cargo build --release --bin rtf --bin rtf-orchestrator-cli \
    && cp target/release/rtf /rtf-bin \
    && cp target/release/rtf-orchestrator-cli /rtf-orchestrator-cli-bin


# Runtime image build
FROM --platform=$BUILDPLATFORM rust:1.98.1-slim@sha256:4cd829461bd5c4d511c32e269da9cb8929223b666519d8004e35fc8d1d771ab7

# renovate: datasource=github-releases depName=kubernetes/kubernetes
ENV KUBECTL_VERSION=v1.35.2
# renovate: datasource=github-releases depName=kubernetes/kompose
ENV KOMPOSE_VERSION=v1.38.0
# renovate: datasource=github-releases depName=helm/helm
ENV HELM_VERSION=v4.3.0

# Install tools available via apt
RUN apt-get update && apt-get install -y \
    curl \
    jq \
    zip \
    docker.io \
    docker-compose \
    ca-certificates \
    iputils-ping \
    && rm -rf /var/lib/apt/lists/*

# https://kubernetes.io/docs/tasks/tools/install-kubectl-linux/#install-kubectl-binary-with-curl-on-linux
RUN curl -L "https://dl.k8s.io/release/$KUBECTL_VERSION/bin/linux/$(dpkg --print-architecture)/kubectl" -o /usr/local/bin/kubectl \
    && chmod +x /usr/local/bin/kubectl

# https://kompose.io/installation/#github-release
RUN curl -L "https://github.com/kubernetes/kompose/releases/download/$KOMPOSE_VERSION/kompose-linux-$(dpkg --print-architecture)" -o /usr/local/bin/kompose \
    && chmod +x /usr/local/bin/kompose

# https://helm.sh/docs/intro/install/#from-the-binary-releases
RUN HELM_TARBALL="helm-${HELM_VERSION}-linux-$(dpkg --print-architecture).tar.gz" \
    && curl -fsSLO "https://get.helm.sh/${HELM_TARBALL}" \
    && curl -fsSLO "https://get.helm.sh/${HELM_TARBALL}.sha256sum" \
    && sha256sum -c "${HELM_TARBALL}.sha256sum" \
    && tar -xzf "${HELM_TARBALL}" --strip-components=1 -C /usr/local/bin "linux-$(dpkg --print-architecture)/helm" \
    && rm "${HELM_TARBALL}" "${HELM_TARBALL}.sha256sum"

# Copy over Rust binaries from the build image
COPY --from=builder /rtf-bin /usr/local/bin/rtf
COPY --from=builder /rtf-orchestrator-cli-bin /usr/local/bin/rtf-orchestrator-cli


# Copy over scripts and add them to the PATH
COPY toolbox/scripts/ /toolbox/scripts/
RUN chmod +x /toolbox/scripts/* 2>/dev/null || true
ENV PATH="/toolbox/scripts:${PATH}"


CMD ["/bin/bash"]
