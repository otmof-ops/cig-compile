// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! What a heap with a fence held (`--features fence-heap`, decision 0030): how many blocks
//! of all runs had one, and how many lay on the other heap. A suite whose runtime fenced
//! nothing would pass as if nobody had ever touched what was freed.

use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;

/// Whether this build's runtime has one.
const IS_ON: bool = cfg!(all(unix, feature = "fence-heap"));

/// So many fenced blocks a row of the log, at the least. The smallest run there is, which
/// prints a number and ends, has 777. The corpora's have 14,000 on average.
const A_ROW: u64 = 500;

/// The file that every run counts into: two numbers of eight bytes each.
fn file() -> &'static PathBuf {
    static FILE: OnceLock<PathBuf> = OnceLock::new();
    FILE.get_or_init(|| {
        let name = format!("cig-fenced-{}", std::process::id());
        let file = std::env::temp_dir().join(name);
        std::fs::write(&file, [0; 16]).expect("a file for the counts");
        file
    })
}

/// The run `c` adds its blocks to the suite's.
pub fn counts(c: &mut Command) {
    if IS_ON {
        c.env("CIG_INTERNAL_FENCED", file());
    }
}

/// What all runs together had, for the log, and what is wrong with it: `rows` are the rows
/// that were compared.
pub fn in_all(rows: usize) -> Option<(String, Option<String>)> {
    if !IS_ON {
        return None;
    }
    let both = std::fs::read(file()).expect("the counts");
    let _ = std::fs::remove_file(file());
    let one = |at: usize| u64::from_ne_bytes(both[at..at + 8].try_into().expect("eight bytes"));
    let (fenced, others) = (one(0), one(8));
    let floor = rows as u64 * A_ROW;
    let said = format!(
        "  on a heap with a fence: {fenced} blocks had one (the floor is {floor}), and {others} lay on the other heap"
    );
    let wrong = (fenced < floor).then(|| {
        format!("the_heap_has_a_fence: {fenced} blocks had one in {rows} rows, and the floor is {floor} (tests/differential/fenced.rs)")
    });
    Some((said, wrong))
}
