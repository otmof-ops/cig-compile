#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
# SPDX-License-Identifier: FSL-1.1-ALv2
# ci/pinned-runtime.sh: the pinned cig's static runtime, where it is no release's.
#
# A plain build on Linux takes cig's release. Between two releases of cig this repository pins
# cig's source, whose bytecode the release may not read, and every program would be a stage a one
# (E1012, decision 0012). Then the runtime is built here, as its release will build it, and
# PINNED_RUNTIME in the job's environment is its path. Where the pin is a tag nothing is built and
# the variable is not set: ${PINNED_RUNTIME:+--runtime "$PINNED_RUNTIME"} is right in both.
#
# Run at the top of the checkout, on Linux, with CC_<target>=musl-gcc set for the C cig builds.
set -euo pipefail
if grep -qE '^cigscript = \{ git = "[^"]+", tag = "v' Cargo.toml; then exit 0; fi
bash ci/musl-tools.sh
target="$(uname -m)-unknown-linux-musl"
rustup target add "$target"
cargo build --release --target "$target" --bin cig-runtime
echo "PINNED_RUNTIME=$PWD/target/$target/release/cig-runtime" >> "${GITHUB_ENV:-/dev/stdout}"
