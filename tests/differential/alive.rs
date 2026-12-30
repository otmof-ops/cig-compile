// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2
//! How many values a run has, in a build that counts them (`--features count-values`).
//!
//! What native code does with a value's holders no script prints. With one too many the
//! value is never freed. With one that goes too late a program needs more memory than its
//! bytecode does: a call that kept what the last turn had made gave Json 2 MB more, and
//! every row of the suite was the same. So such a runtime counts its lists, maps, scopes,
//! cells and closures, and says two numbers when its process ends: how many it leaves, and
//! how many there were at the most. A run with native code is held to the same run on the
//! bytecode:
//!
//! - it leaves as many, exactly;
//! - it had [`LONGER`] more at a time and no more than that.
//!
//! The second says something of a program only where its bytecode has little else when it
//! makes much: `one-large-list-*.cig` of tests/corpus/walk are made for that.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicI64, Ordering};

/// How many more values native code may have at a time than the bytecode has.
///
/// The bytecode lets go of what a register had where it writes the register. Native code
/// waits with that for the next call or the end of the loop's turn, and what a loop makes
/// waits for what its next turn makes. So in straight code there may be a few more for a
/// moment: what each register had that was written over since, with all that's in it. An object
/// of functions is a dozen values, a closure for each function and a cell for each variable
/// they share. A program that makes three of them in one line has 11 more, after four hundred
/// turns as after a hundred, and leaves nothing behind.
///
/// It is a number and not a share of what there is. A program with ten values that has two
/// more has them for a reason, and one with ten thousand that has a hundred more keeps
/// something.
pub(super) const LONGER: i64 = 16;

/// By how many the one that was furthest above its bytecode was above it.
static FURTHEST: AtomicI64 = AtomicI64::new(0);

/// What a run said of its values when its process ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Alive {
    left: i64,
    most: i64,
}

/// The files that a run writes that to.
pub(super) struct Counts {
    left: PathBuf,
    most: PathBuf,
}

impl Counts {
    pub(super) fn under(folder: &Path) -> Counts {
        Counts {
            left: folder.join("values-left"),
            most: folder.join("values-at-the-most"),
        }
    }

    /// The run that `c` starts is to say it.
    pub(super) fn ask(&self, c: &mut Command) {
        let files = [
            ("CIG_INTERNAL_LIVE", &self.left),
            ("CIG_INTERNAL_MOST", &self.most),
        ];
        for (variable, at) in files {
            let _ = std::fs::remove_file(at);
            c.env(variable, at);
        }
    }

    /// What it said: nothing where nobody counts.
    pub(super) fn said(&self) -> Option<Alive> {
        let number = |at: &Path| -> Option<i64> {
            let text = std::fs::read_to_string(at).ok()?;
            text.trim().parse().ok()
        };
        Some(Alive {
            left: number(&self.left)?,
            most: number(&self.most)?,
        })
    }
}

/// What is wrong with a run that said `its`, where the same one on the bytecode said this.
pub(super) fn wrong(its: Option<Alive>, bytecode: Option<Alive>) -> Option<String> {
    let (its, bytecode) = match (its, bytecode) {
        (None, None) => return None,
        (Some(its), Some(bytecode)) => (its, bytecode),
        _ => {
            return Some(format!(
                "one of two runs didn't say how many values it had: {its:?}, and the bytecode's {bytecode:?}"
            ))
        }
    };
    if its.left != bytecode.left {
        return Some(format!(
            "it leaves {} lists, maps and scopes behind, and the bytecode {}",
            its.left, bytecode.left
        ));
    }
    let more = its.most - bytecode.most;
    FURTHEST.fetch_max(more, Ordering::Relaxed);
    (more > LONGER).then(|| {
        format!(
            "it has {} lists, maps and scopes at a time, and the bytecode {}: {more} more, where {LONGER} may be",
            its.most, bytecode.most
        )
    })
}

/// The suite's line on it, in a build that counts.
pub(super) fn summary() -> Option<String> {
    cfg!(feature = "count-values").then(|| {
        let more = FURTHEST.load(Ordering::Relaxed);
        format!("  native code had at most {more} values more at a time than the bytecode, and {LONGER} may be")
    })
}

/// It tells a value that is never freed and one that goes too late from what may be.
pub(super) fn knows_a_value_that_goes_too_late() {
    let said = |left, most| Some(Alive { left, most });
    let bytecode = said(2, 40);
    for (its, is_so) in [
        (bytecode, None),
        (said(2, 12), None),
        (said(2, 40 + LONGER), None),
        (said(2, 41 + LONGER), Some("at a time")),
        (said(3, 40), Some("behind")),
        (None, Some("didn't say")),
    ] {
        let why = wrong(its, bytecode);
        let right = match (&why, is_so) {
            (None, None) => true,
            (Some(why), Some(what)) => why.contains(what),
            _ => false,
        };
        assert!(right, "{its:?} beside {bytecode:?}: {why:?}");
    }
    assert_eq!(wrong(None, None), None, "nobody counts");
    FURTHEST.store(0, Ordering::Relaxed);
}
