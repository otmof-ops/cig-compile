#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
# SPDX-License-Identifier: FSL-1.1-ALv2
# Install the musl C toolchain on a hosted Ubuntu runner: cig builds C (zstd,
# mimalloc), and its static runtime needs it.
#
# Canonical's names can stop resolving for hours (2026-11-11: the runner's
# mirror list and archive.ubuntu.com alike, while public resolvers still
# answered). Each try is time-bound; after a failed one apt goes to the main
# archive, and a name this runner cannot resolve is pinned in /etc/hosts from
# DNS over HTTPS to 1.1.1.1, which needs no lookup. apt still checks
# signatures.
set -uo pipefail
if command -v musl-gcc >/dev/null; then
  echo "musl-gcc is here already"
  exit 0
fi
for i in 1 2 3 4; do
  if timeout 300 sudo apt-get -o Acquire::Retries=3 update \
    && timeout 300 sudo apt-get -o Acquire::Retries=3 install -y --no-install-recommends musl-tools; then
    exit 0
  fi
  if [ "$i" -eq 4 ]; then break; fi
  for f in /etc/apt/sources.list /etc/apt/sources.list.d/*; do
    if [ -f "$f" ] && grep -q 'mirror+file:' "$f"; then
      sudo sed -i 's#mirror+file:/etc/apt/apt-mirrors.txt#http://archive.ubuntu.com/ubuntu/#g' "$f"
      echo "apt: $f now uses archive.ubuntu.com"
    fi
  done
  for h in archive.ubuntu.com security.ubuntu.com; do
    if ! getent hosts "$h" >/dev/null; then
      ip=$(curl -fsS --max-time 10 -H 'accept: application/dns-json' "https://1.1.1.1/dns-query?name=$h&type=A" \
        | jq -r '[.Answer[]? | select(.type == 1) | .data][0] // empty' || true)
      if [ -n "$ip" ]; then
        echo "$ip $h" | sudo tee -a /etc/hosts >/dev/null
        echo "apt: $h pinned to $ip"
      fi
    fi
  done
  sleep $((i * 15))
done
echo "musl-tools could not be installed in four tries" >&2
exit 1
