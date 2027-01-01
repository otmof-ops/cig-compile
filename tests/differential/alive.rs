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
//! - it had [`LONGER`] more at a time and no more than that, but for two kinds of generated
//!   programs, which have a [`Pace`]: objects that hold themselves, and straight code that writes over
//!   one object after the other.
//!
//! The second says something of a program only where its bytecode has little else when it
//! makes much: `one-large-list-*.cig` of tests/corpus/walk are made for that.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};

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

/// How the searches come in a run, for what only a search lets go of: an object that holds itself
/// by a longer way (cig-script's decision 0027), or data that does (0050). Nobody but the generated
/// programs of such things has many of those.
///
/// They come after so many functions that were made and so many variables whose call has ended. That
/// is a clock, and native code's goes a little differently, since it lets go of a call's registers
/// at other places. So a search finds here what it finds some turns later there, and there may
/// be more at a time or less, as many as wait. That's no value that is kept too long.
///
/// So every other one of these programs runs with a look at all of them at each function that is
/// made, and at each list or map that is put where it may close a ring (`CIG_LOOKS`, which a build
/// that counts knows). Nothing waits then, and [`LONGER`] is what there may be, as for any other
/// script. The rest run as they ship, and [`Pace::waits`] is. The scripts of the corpus that are about
/// a look at the wrong moment have one each time, too, and so have the programs of
/// [`super::looped`]: some of their objects go only with a look.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pace {
    /// Any other script.
    Any,
    /// A look at each function that is made, and at each store that may close a ring.
    Always,
    /// The runtime's own.
    Its,
    /// Any other script's, of a program that writes over what its variables have, one line after the
    /// other ([`super::held`]). All of what they had may wait for a moment.
    Held,
}

impl Pace {
    pub(super) fn of(script: &str) -> Pace {
        let about_a_look = [
            "walk/what-hangs-on-what-holds-itself.cig",
            "walk/what-was-read-out-of-two.cig",
            "walk/what-hangs-on-a-tree-that-holds-itself.cig",
            "walk/data-that-holds-itself.cig",
            "walk/rings-that-one-store-closes.cig",
            "walk/rings-by-every-way.cig",
            "walk/rings-by-a-name-that-maps-have.cig",
        ];
        // An object of `looped` lies in a variable that its own functions share.
        let is_looked_at = script.starts_with("looped-random/")
            || about_a_look.iter().any(|name| script.ends_with(name));
        if is_looked_at {
            return Pace::Always;
        }
        if script.starts_with("held-random/") {
            return Pace::Held;
        }
        let families = ["rings-random/", "linked-random/"];
        let seed = families.iter().find_map(|of| script.strip_prefix(of));
        match seed.map(|seed| seed.ends_with(['0', '2', '4', '6', '8'])) {
            None => Pace::Any,
            Some(true) => Pace::Always,
            Some(false) => Pace::Its,
        }
    }

    /// How many more values native code may have at a time than the bytecode, which has `most`.
    fn more(self, most: i64) -> i64 {
        match self {
            Pace::Any | Pace::Always => LONGER,
            Pace::Its => Self::waits(most),
            Pace::Held => Self::WRITTEN_OVER,
        }
    }

    /// The function of such a program has five variables, and the largest object that it writes into
    /// one has six more values in it.
    const WRITTEN_OVER: i64 = 5 * 7;

    /// What waits is at most as much as what lives, and what sixteen functions are made for, which
    /// is how long the first look takes to come (decision 0027 says why). So the bytecode's most is
    /// one bound for it, and both ways have the same that lives. The generator's objects have a
    /// dozen values, and at most one of them to a function.
    fn waits(most: i64) -> i64 {
        const FUNCTIONS: i64 = 16;
        const AN_OBJECT: i64 = 12;
        most + FUNCTIONS * AN_OBJECT
    }
}

/// How many runs were held to their bytecode, by their [`Pace`].
static HELD: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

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

    /// The run that `c` starts is to say it, and goes at this pace.
    pub(super) fn ask(&self, c: &mut Command, pace: Pace) {
        if cfg!(feature = "count-values") && pace == Pace::Always {
            c.env("CIG_LOOKS", "always");
        }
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

/// What is wrong with a run that said `its`, where the same one on the bytecode said this, both at
/// this pace.
pub(super) fn wrong(its: Option<Alive>, bytecode: Option<Alive>, pace: Pace) -> Option<String> {
    let (its, bytecode) = match (its, bytecode) {
        (None, None) => return None,
        (Some(its), Some(bytecode)) => (its, bytecode),
        _ => {
            return Some(format!(
                "one of two runs didn't say how many values it had: {its:?}, and the bytecode's {bytecode:?}"
            ))
        }
    };
    HELD[pace as usize].fetch_add(1, Ordering::Relaxed);
    if its.left != bytecode.left {
        return Some(format!(
            "it leaves {} lists, maps and scopes behind, and the bytecode {}",
            its.left, bytecode.left
        ));
    }
    let (more, may) = (its.most - bytecode.most, pace.more(bytecode.most));
    if may == LONGER {
        FURTHEST.fetch_max(more, Ordering::Relaxed);
    }
    (more > may).then(|| {
        format!(
            "it has {} lists, maps and scopes at a time, and the bytecode {}: {more} more, where {may} may be",
            its.most, bytecode.most
        )
    })
}

/// The suite's lines on it, in a build that counts, and what is wrong with them.
///
/// Nobody would see in a log of a thousand rows that none of them ran the way that can tell what is
/// kept. So where some of the objects that hold themselves ran at their own pace and none with a
/// look at each function, the suite is red. (Of two seeds, one after the other, each goes one way.)
pub(super) fn summary() -> Option<(String, Option<String>)> {
    if !cfg!(feature = "count-values") {
        return None;
    }
    let more = FURTHEST.load(Ordering::Relaxed);
    let held = |pace: Pace| HELD[pace as usize].load(Ordering::Relaxed);
    let (always, its) = (held(Pace::Always), held(Pace::Its));
    let mut said = format!(
        "  native code had at most {more} values more at a time than the bytecode, and {LONGER} may be"
    );
    if always + its > 0 {
        said += &format!(
            "\n  objects that hold themselves: {always} runs with a look at each function that is made were held to that, and {its} at their own pace to what may wait"
        );
    }
    let wrong = (its > 1 && always == 0).then(|| {
        format!("nobody_is_kept_too_long: {its} runs of objects that hold themselves went at their own pace and none was always looked at (tests/differential/alive.rs)")
    });
    Some((said, wrong))
}

/// Objects that only a search lets go of: each has a function of its own in a map of its own.
const WAITING: &str = "pull made(n) {
  stick self = {n: n}
  self.get = pack() => self.n
  self.does = {get: self.get}
  snuff self
}
roll t = 0
for i in 0..60 { t += made(i).get() }
exhale t
";

/// The runtime hears [`Pace::Always`]: the bytecode of a script with such objects has far fewer
/// values at a time then. If nobody heard it, half of these programs would run at their own pace
/// and be held to a number that isn't for that. They'd pass, but for one in some hundreds.
pub(super) fn knows_a_look_at_each_function(cig: &Path) {
    if !cfg!(feature = "count-values") {
        return;
    }
    let at = tempfile::tempdir().expect("a folder");
    let script = at.path().join("waiting.cig");
    std::fs::write(&script, WAITING).expect("the script");
    let most = |pace: Pace| {
        let counts = Counts::under(at.path());
        let mut c = Command::new(cig);
        c.arg("run").arg(&script).current_dir(at.path());
        c.env("HOME", at.path().join("h"))
            .env("CIGSCRIPT_HOME", at.path().join("home"))
            .envs([("CIG_SEAL_KEY", "file"), ("CIG_REPORTS", "never")])
            .envs([("CIG_NATIVE", "0"), ("CIG_PROFILE", "off")])
            .env_remove("CIG_ENGINE")
            .env_remove("CIG_LOOKS");
        counts.ask(&mut c, pace);
        let done = c.output().expect("a run");
        assert!(done.status.success(), "{done:?}");
        assert_eq!(String::from_utf8_lossy(&done.stdout).trim(), "1770");
        counts.said().expect("its counts").most
    };
    let (its, always) = (most(Pace::Its), most(Pace::Always));
    assert!(
        always + LONGER < its,
        "{always} values at a time with a look at each function, and {its} without: nobody heard it"
    );
}

/// It tells a value that is never freed and one that goes too late from what may be.
pub(super) fn knows_a_value_that_goes_too_late() {
    let said = |left, most| Some(Alive { left, most });
    let bytecode = said(2, 40);
    let waits = Pace::waits(40);
    for (its, pace, is_so) in [
        (bytecode, Pace::Any, None),
        (said(2, 12), Pace::Any, None),
        (said(2, 40 + LONGER), Pace::Any, None),
        (said(2, 41 + LONGER), Pace::Any, Some("at a time")),
        (said(3, 40), Pace::Any, Some("behind")),
        (None, Pace::Any, Some("didn't say")),
        (said(2, 41 + LONGER), Pace::Always, Some("at a time")),
        (said(2, 40 + waits), Pace::Its, None),
        (said(2, 41 + waits), Pace::Its, Some("at a time")),
        (said(3, 40), Pace::Its, Some("behind")),
        (said(2, 40 + Pace::WRITTEN_OVER), Pace::Held, None),
        (
            said(2, 41 + Pace::WRITTEN_OVER),
            Pace::Held,
            Some("at a time"),
        ),
        (said(3, 40), Pace::Held, Some("behind")),
    ] {
        let why = wrong(its, bytecode, pace);
        let right = match (&why, is_so) {
            (None, None) => true,
            (Some(why), Some(what)) => why.contains(what),
            _ => false,
        };
        assert!(right, "{its:?} beside {bytecode:?}: {why:?}");
    }
    assert_eq!(wrong(None, None, Pace::Any), None, "nobody counts");
    FURTHEST.store(0, Ordering::Relaxed);
}
