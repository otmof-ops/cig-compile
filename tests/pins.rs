// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2
//! The pinned cig is named in four files, and they agree.

/// Every cig-script commit or tag a manifest or a lockfile names.
fn named(file: &str) -> Vec<String> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(file);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{file}: {e}"));
    let mut found: Vec<String> = text
        .lines()
        .filter(|l| l.contains("otmof-ops/cig-script") && !l.trim_start().starts_with('#'))
        .filter_map(|l| {
            // `rev = "..."` in a manifest, `?rev=...#` in a lockfile, and
            // `tag` in a release's.
            let at = ["rev", "tag"].iter().find_map(|k| {
                l.find(&format!("{k} = \""))
                    .map(|i| i + k.len() + 4)
                    .or_else(|| l.find(&format!("?{k}=")).map(|i| i + k.len() + 2))
            })?;
            let rest = l.get(at..)?;
            Some(rest.split(['"', '#', ')']).next()?.to_string())
        })
        .collect();
    found.sort();
    found.dedup();
    found
}

/// The fuzz crate is a workspace of its own, which no build of the
/// compiler touches: a pin left behind there shows in the nightly fuzz
/// run, as two cigs in one binary, and nowhere before it. (Both lockfiles
/// name an older cig besides, the one CigarScript is built with.)
#[test]
fn the_fuzz_crate_pins_the_cig_the_compiler_does() {
    let pin = named("Cargo.toml");
    assert_eq!(pin.len(), 1, "Cargo.toml names {pin:?}");
    assert_eq!(named("fuzz/Cargo.toml"), pin, "fuzz/Cargo.toml");
    let locked = named("Cargo.lock");
    assert!(
        locked.contains(&pin[0]),
        "Cargo.lock names {locked:?}, Cargo.toml {pin:?}"
    );
    assert_eq!(named("fuzz/Cargo.lock"), locked, "fuzz/Cargo.lock");
}
