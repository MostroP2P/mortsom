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
# The mirror only serves what it has cached: for an image it lacks it asks
# Docker Hub itself and can answer 429, and Docker does not fall back on
# that. So the stack's fixed images (stack/compose.yml) are pulled here
# first, with retries that alternate the mirror and Docker Hub directly
# (`registry-1.docker.io/…` bypasses the mirror), then tagged as compose
# names them.
#
# Keeps whatever the runner image already set in /etc/docker/daemon.json.
set -euo pipefail

ATTEMPTS="${DOCKER_PULL_ATTEMPTS:-6}"
COMPOSE="${STACK_COMPOSE:-stack/compose.yml}"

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
ready=false
for _ in $(seq 1 30); do
  if docker info --format '{{json .RegistryConfig.Mirrors}}' 2>/dev/null | grep -Fq "$MIRROR"; then
    ready=true
    break
  fi
  sleep 1
done
if [ "$ready" != true ]; then
  echo "::error::the Docker daemon did not come back with the mirror $MIRROR"
  exit 1
fi
echo "Docker Hub mirror: $MIRROR"

# `image` once present locally: through the mirror on odd attempts, from
# Docker Hub directly on even ones, waiting longer after each failure.
pull() {
  local image="$1" attempt
  for attempt in $(seq 1 "$ATTEMPTS"); do
    if [ $((attempt % 2)) -eq 1 ]; then
      docker pull --quiet "$image" && return 0
    else
      docker pull --quiet "registry-1.docker.io/$image" \
        && docker tag "registry-1.docker.io/$image" "$image" && return 0
    fi
    echo "::warning::pull of $image failed (attempt $attempt of $ATTEMPTS)"
    sleep $((attempt * 15))
  done
  echo "::error::could not pull $image"
  return 1
}

# Every fixed `image:` of the stack; a variable one (the daemon) is built or
# chosen by `stack up`.
grep -E '^[[:space:]]*image:[[:space:]]*[^$[:space:]]+' "$COMPOSE" \
  | sed -E 's/^[[:space:]]*image:[[:space:]]*//; s/[[:space:]]*(#.*)?$//' \
  | sort -u \
  | while read -r image; do
      pull "$image"
    done
