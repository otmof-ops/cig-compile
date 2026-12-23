#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
# SPDX-License-Identifier: FSL-1.1-ALv2
# Write src/digests.rs from a CigScript release: its published checksums,
# which are the runtimes cigcompile accepts, pinned in the compiler itself
# (#10), the stages of program its runtimes run and the bytecode they read.
#
#   bash ci/digests.sh v1.15.0 > src/digests.rs
#
# What it prints is the file as `cargo fmt` leaves it.
set -euo pipefail
tag=${1:?usage: digests.sh <tag>}
version=${tag#v}
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
gh release download "$tag" -R otmof-ops/cig-script -p 'cig-*.sha256' -D "$tmp" >/dev/null
# The stages, from the Linux x86-64 asset's own mark, as
# cigscript::program::runtime_stages reads it: `cig-runtime-stages=` and
# one to eight of the letters a to c, between two NUL bytes. A cig from
# before stage c has no mark, and runs `a` and `b`. The asset is held to
# its published checksum before it is read.
asset="cig-${tag}-linux-x86_64"
mkdir "$tmp/asset"
gh release download "$tag" -R otmof-ops/cig-script -p "$asset" -D "$tmp/asset" >/dev/null
read -r want _ < "$tmp/$asset.sha256"
got=$(sha256sum "$tmp/asset/$asset" | cut -d' ' -f1)
if [ "$got" != "$want" ]; then
  echo "digests.sh: $asset has sha256 $got; its release says $want" >&2
  exit 1
fi
stages=$(LC_ALL=C tr '\n\0' ' \n' < "$tmp/asset/$asset" \
  | LC_ALL=C grep -a -x -m1 'cig-runtime-stages=[abc]\{1,8\}' | cut -d= -f2 || true)
if [ -z "$stages" ]; then
  echo "digests.sh: $asset names no stages, so it runs a and b (a cig from before stage c)" >&2
  stages=ab
fi
# The bytecode format version it reads, from the same bytes, as
# cigscript::program::runtime_bytecode reads it. A cig from before that
# mark is 1.26.0 or older, and reads 2.
bytecode=$(LC_ALL=C tr '\n\0' ' \n' < "$tmp/asset/$asset" \
  | LC_ALL=C grep -a -x -m1 'cig-runtime-bytecode=[0-9]\{1,9\}' | cut -d= -f2 || true)
if [ -z "$bytecode" ]; then
  echo "digests.sh: $asset names no bytecode, so it reads format 2 (cig 1.26.0 or older)" >&2
  bytecode=2
fi
cat <<HEAD
// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2
//! The sha256 of every runtime this compiler accepts from a release, the
//! stages of program those runtimes run and the bytecode they read: cig
//! ${tag}'s assets, as its release published them. Written by
//! \`ci/digests.sh ${tag}\`; the version below must be the one Cargo.toml
//! pins (a test holds it to \`cigscript::VERSION\`).

/// The cig version these are for.
pub const VERSION: &str = "${version}";

/// The stages of program that release's runtimes run, as their letters:
/// what its Linux x86-64 asset says in its own bytes
/// (\`cigscript::program::runtime_stages\`; a cig that says nothing runs
/// \`a\` and \`b\`). A build with no flag for another machine, whose
/// runtime is the release's, makes a stage \`c\` program only when \`c\`
/// is here, and one with bytecode only where the release reads what this
/// compiler writes ([\`stages\`]).
pub const STAGES: &str = "${stages}";

/// The bytecode format version that release's runtimes read, from the same
/// asset's bytes (\`cigscript::program::runtime_bytecode\`).
pub const BYTECODE: u32 = ${bytecode};

/// Asset name and sha256, hex.
pub const DIGESTS: &[(&str, &str)] = &[
HEAD
for f in "$tmp"/*.sha256; do
  read -r sum name < "$f"
  name=${name#\*}
  printf '    (\n        "%s",\n        "%s",\n    ),\n' "$name" "$sum"
done
cat <<'TAIL'
];

/// The stages of this compiler's programs that release's runtimes run:
/// [`STAGES`], and of them only `a` where they read another bytecode than
/// this compiler writes. A compiler built between two releases of cig, from
/// a pin of cig's source, may write bytecode that the release its version
/// names does not read.
pub fn stages() -> String {
    let reads = BYTECODE == u32::from(cigscript::cig_bytecode::FORMAT_VERSION);
    let runs = |stage: &char| reads || *stage == 'a';
    STAGES.chars().filter(runs).collect()
}

/// The pinned sha256 of an asset, if this compiler knows it.
pub fn of(asset: &str) -> Option<&'static str> {
    DIGESTS.iter().find(|(n, _)| *n == asset).map(|(_, d)| *d)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_digests_are_for_the_pinned_cig() {
        assert_eq!(
            super::VERSION,
            cigscript::VERSION,
            "run ci/digests.sh for the pinned tag"
        );
        assert!(super::DIGESTS.len() >= 6);
        assert!(super::DIGESTS.iter().all(|(_, d)| d.len() == 64));
    }

    /// `STAGES` is `ab` or `abc`: every cig a program is made from runs
    /// `a` and `b`, and a build with no flag makes stage `b` without
    /// asking. Where the release's Linux x86-64 asset is on this machine
    /// (the file `CIGCOMPILE_RELEASE_ASSET` names, else the copy
    /// `cigcompile fetch` keeps), `STAGES` is what that file says.
    #[test]
    fn the_stages_are_what_the_pinned_release_runs() {
        use sha2::{Digest, Sha256};
        let stages = super::STAGES;
        assert!(
            matches!(stages, "ab" | "abc"),
            "STAGES is {stages:?}: run ci/digests.sh for the pinned tag"
        );
        let linux = crate::runtime::target(Some("x86_64-unknown-linux-musl")).expect("a target");
        let given = std::env::var_os("CIGCOMPILE_RELEASE_ASSET").map(std::path::PathBuf::from);
        let Some(path) = given.or_else(|| crate::fetch::kept(linux)) else {
            return;
        };
        let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert_eq!(
            Some(hex::encode(Sha256::digest(&bytes)).as_str()),
            super::of(&crate::fetch::asset_file(linux)),
            "{} is not the pinned release's Linux x86-64 asset",
            path.display()
        );
        assert_eq!(
            cigscript::program::runtime_stages(&bytes),
            stages,
            "{} says otherwise: run ci/digests.sh for the pinned tag",
            path.display()
        );
        assert_eq!(
            cigscript::program::runtime_bytecode(&bytes),
            super::BYTECODE,
            "{} says otherwise: run ci/digests.sh for the pinned tag",
            path.display()
        );
        assert_eq!(cigscript::program::stages_made_for(&bytes), super::stages());
    }

    /// A pin of a release of cig writes the bytecode that release reads, so
    /// a released cigcompile makes the best program there is everywhere. A
    /// pin of cig's source between two releases may not.
    #[test]
    fn a_pinned_release_reads_what_this_compiler_writes() {
        let manifest = include_str!("../Cargo.toml");
        let pin = manifest
            .lines()
            .find(|l| l.starts_with("cigscript = "))
            .expect("Cargo.toml pins cigscript");
        let ours = u32::from(cigscript::cig_bytecode::FORMAT_VERSION);
        if pin.contains("tag = \"v") {
            assert_eq!(super::BYTECODE, ours, "run ci/digests.sh for {pin}");
        }
        let all = super::BYTECODE == ours;
        assert_eq!(super::stages(), if all { super::STAGES } else { "a" });
    }
}
TAIL
