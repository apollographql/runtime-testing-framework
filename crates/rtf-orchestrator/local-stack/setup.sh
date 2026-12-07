#!/usr/bin/env bash
set -euo pipefail

# Matches the production GKE minor version; see the Kubernetes packageRule in renovate.json5.
# renovate: datasource=docker depName=kindest/node
KIND_NODE_VERSION="v1.35.8@sha256:07b2536e30b803ed61d1677a79df6115f798ce64c80f9e22f6ed45afd09323c0"

cluster_exists() {
  kind get clusters 2>/dev/null | grep -qx "$1"
}

create_cluster() {
  if cluster_exists "$1"; then
    echo "Cluster '$1' already exists, skipping creation"
  else
    kind create cluster --name "$1" --image "kindest/node:${KIND_NODE_VERSION}"
  fi
}

echo "Checking local stack dependencies..."
dependencies="docker kind kubectl helm tilt"

missing=()
for dependency in $dependencies; do
  if ! which "${dependency}" > /dev/null 2>&1; then
    missing+=("${dependency}")
  fi
done

if (( ${#missing[@]} != 0 )); then
  echo "You need the following components to use this command:"
  echo "    $dependencies"
  echo "You are missing: ${missing[*]}"
  echo ""
  echo "Install docker, then run \`mise install\` for the pinned versions of the rest."
  exit 1
fi

echo "Configuring Helm repos..."
helm repo add bitnami https://charts.bitnami.com/bitnami
helm repo update bitnami
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
helm dependency update "$SCRIPT_DIR/helm/postgres"

echo "Creating kind clusters..."
create_cluster "rtf-mgmt"
create_cluster "rtf-workload"

echo "Creating workload Cluster Roles"
kubectl apply --context kind-rtf-workload -f "$SCRIPT_DIR/k8s/workload-rbac-clusterroles.yaml"

REPO_ROOT="$(git rev-parse --show-toplevel)"
echo "Building toolbox image..."
docker build -t rtf-toolbox:edge -f "$REPO_ROOT/toolbox/Dockerfile" "$REPO_ROOT"
echo ""
echo "  Management cluster context: kind-rtf-mgmt"
echo "  Workload cluster context:   kind-rtf-workload"
