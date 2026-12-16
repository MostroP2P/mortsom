#!/usr/bin/env bash
# Point the runner's Docker daemon at mirror.gcr.io, Google's public cache of
# Docker Hub, before the regtest stack pulls and builds its images.
#
# GitHub-hosted runners share Docker Hub's anonymous rate limits, and Docker
# Hub can refuse them outright ("401 Unauthorized" and then "too many failed
# login attempts"), which fails `mortsom stack up` before any scenario runs.
# A mirror needs no credentials, so the job still holds no secret, and an
# image the mirror does not hold is pulled from Docker Hub as before.
#
# Keeps whatever the runner image already set in /etc/docker/daemon.json.
set -euo pipefail

MIRROR="${DOCKER_HUB_MIRROR:-https://mirror.gcr.io}"
CONFIG=/etc/docker/daemon.json

current='{}'
if [ -s "$CONFIG" ]; then
  current="$(sudo cat "$CONFIG")"
fi
echo "$current" \
  | jq --arg mirror "$MIRROR" \
      '."registry-mirrors" = ((."registry-mirrors" // []) + [$mirror] | unique)' \
  | sudo tee "$CONFIG.new" >/dev/null
sudo mv "$CONFIG.new" "$CONFIG"
sudo systemctl restart docker

# The restart is asynchronous: wait until the daemon answers with the mirror.
for _ in $(seq 1 30); do
  if docker info --format '{{json .RegistryConfig.Mirrors}}' 2>/dev/null | grep -Fq "$MIRROR"; then
    echo "Docker Hub mirror: $MIRROR"
    exit 0
  fi
  sleep 1
done
echo "::error::the Docker daemon did not come back with the mirror $MIRROR"
exit 1
