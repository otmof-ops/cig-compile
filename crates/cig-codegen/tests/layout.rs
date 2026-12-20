// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! The offsets the generator writes into native code are the 64-bit
//! layout on every host (#132). The code it makes is x86-64 or aarch64
//! code, so where the context's fields and the helpers lie is
//! `cig_native::layout`'s numbers, never this build's own: on a 32-bit
//! host `Context` and `Helpers` are laid out otherwise, and code made
//! there would read its context at the wrong offsets with no error.
//!
//! `body.rs` and `lower.rs` assert each offset against its number, which
//! fails where a 32-bit build takes one from its own types (CI checks
//! `cigcompile` for armv7). This test fails on any host, where the
//! source takes an offset, a size or an alignment of a `cig-native` type
//! from the build at all.

use std::path::{Path, PathBuf};

/// Every `.rs` file under `dir`, in a stable order.
fn sources(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut dirs = vec![dir.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).expect("reads the source folder") {
            let path = entry.expect("reads an entry").path();
            if path.is_dir() {
                dirs.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

/// A line of code (not a comment) that takes a layout from this build:
/// any `offset_of!`, or a size or an alignment of a `cig-native` type.
fn takes_the_hosts_layout(line: &str) -> bool {
    let code = line.trim_start();
    if code.starts_with("//") {
        return false;
    }
    let layout_of_a_native_type = (code.contains("size_of") || code.contains("align_of"))
        && (code.contains("cig_native") || code.contains("Context") || code.contains("Helpers"));
    code.contains("offset_of!") || layout_of_a_native_type
}

#[test]
fn no_offset_is_taken_from_the_hosts_own_layout() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let files = sources(&src);
    assert!(
        files.iter().any(|f| f.ends_with("body.rs"))
            && files.iter().any(|f| f.ends_with("lower.rs")),
        "the generator's sources were not found under {}",
        src.display()
    );
    let mut found = Vec::new();
    for file in &files {
        let text = std::fs::read_to_string(file).expect("reads a source file");
        for (i, line) in text.lines().enumerate() {
            if takes_the_hosts_layout(line) {
                found.push(format!("{}:{}: {}", file.display(), i + 1, line.trim()));
            }
        }
    }
    assert!(
        found.is_empty(),
        "the generator takes a layout from its own build; use `cig_native::layout`:\n{}",
        found.join("\n")
    );
}

#[test]
fn the_check_sees_what_it_is_for() {
    assert!(takes_the_hosts_layout(
        "const CTX_SITES: i32 = core::mem::offset_of!(cig_native::Context, sites) as i32;"
    ));
    assert!(takes_the_hosts_layout(
        "let n = core::mem::size_of::<cig_native::Helpers>();"
    ));
    assert!(takes_the_hosts_layout(
        "let a = std::mem::align_of::<Context>();"
    ));
    assert!(!takes_the_hosts_layout(
        "const CTX_SITES: i32 = cig_native::layout::CONTEXT_SITES as i32;"
    ));
    assert!(!takes_the_hosts_layout(
        "// never `offset_of!` of its own build"
    ));
    assert!(!takes_the_hosts_layout(
        "let n = core::mem::size_of::<u64>();"
    ));
}
