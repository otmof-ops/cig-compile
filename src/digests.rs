// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2
//! The sha256 of every runtime this compiler accepts from a release, the
//! stages of program those runtimes run and the bytecode they read: cig
//! v1.26.0's assets, as its release published them. Written by
//! `ci/digests.sh v1.26.0`; the version below must be the one Cargo.toml
//! pins (a test holds it to `cigscript::VERSION`).

/// The cig version these are for.
pub const VERSION: &str = "1.26.0";

/// The stages of program that release's runtimes run, as their letters:
/// what its Linux x86-64 asset says in its own bytes
/// (`cigscript::program::runtime_stages`; a cig that says nothing runs
/// `a` and `b`). A build with no flag for another machine, whose
/// runtime is the release's, makes a stage `c` program only when `c`
/// is here, and one with bytecode only where the release reads what this
/// compiler writes ([`stages`]).
pub const STAGES: &str = "abc";

/// The bytecode format version that release's runtimes read, from the same
/// asset's bytes (`cigscript::program::runtime_bytecode`).
pub const BYTECODE: u32 = 2;

/// Asset name and sha256, hex.
pub const DIGESTS: &[(&str, &str)] = &[
    (
        "cig-v1.26.0-freebsd-x86_64",
        "f5fb04faf361a9e64dceab4bdfdc3b54c9189f04dcde5f3ae7eaa8448cd0c0e5",
    ),
    (
        "cig-v1.26.0-linux-aarch64",
        "c9a5bcbf88ac4fb8483658b58aeebba624c709e213fb5929e24a57b0d5fb74b7",
    ),
    (
        "cig-v1.26.0-linux-arm",
        "5c2a3c76f4f3a82dedaa6e7fba50433ed80ffee25420d0542ded5ce4462c373a",
    ),
    (
        "cig-v1.26.0-linux-x86_64",
        "0f0a5a53cdde9918e0a56fbe08ae4beb28027ab2c2cccba68b47c4cf0aa99424",
    ),
    (
        "cig-v1.26.0-macos-aarch64",
        "49287cdec5a352a02858f2cd807eb7adea291bbf7c232870fcc14de54471cb5c",
    ),
    (
        "cig-v1.26.0-macos-x86_64",
        "58df954e8a6b02753854dfe4636b685da5e4f4ae74a26d2be609041f779ce56a",
    ),
    (
        "cig-v1.26.0-windows-aarch64.exe",
        "d5a73d7b6a5d4c3dc31d837ba4863eeaeb52e3bb9761aeb89eede7fc28f54bfa",
    ),
    (
        "cig-v1.26.0-windows-x86_64.exe",
        "91c503e366332573444cd7d8c89f1bb6be61354d6c835eaa997214506f9e5df0",
    ),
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
