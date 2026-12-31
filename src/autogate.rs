// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2
//! The `auto` gate (otmof-ops/cig-script#339, phase 1): what
//! `cigcompile bench --auto` decides, apart from running anything.
//!
//! cig has several ways to run one script. Three are **paths** a user has
//! to ask for: `bytecode` (the VM from a kept module, native code off),
//! `warmed` (`cig run` after `cig cherry warm`) and `compiled` (a stage `c`
//! program). Two are **what a user gets** without asking: `run` (`cig run`
//! after a few runs of it) and `build` (the program of a plain `cigcompile
//! build`). The gate is about ways to run a script on one cig, and holds
//! each user side to the best path:
//!
//! - **The best path** of a program is the lowest median of the paths that
//!   were timed. `warmed` where `cig cherry warm` found nothing to warm is
//!   `cig run` again: it is shown, and is no path.
//! - **`cig run` starts later than a compiled program does:** it finds the
//!   script's module and its native code in cig's home. That takes as long
//!   for any script, a few tenths of a millisecond, and beside a program of
//!   five that's more than what the gate is about. So [`START`] is timed in
//!   every run, and what its `run` takes longer than its compiled program is
//!   taken off any other `run` that is held to one. The start itself is held
//!   on that script's own line, by a row like any other gap's, so it can't
//!   grow unseen.
//! - **Held:** a user side whose median is at most 1.05 of the best's.
//! - **Over by the median:** the samples are asked. A one-sided
//!   Mann-Whitney test at 5% that does not find them slower than the
//!   best's samples times 1.05 makes the side `not significant`: said, and
//!   not a failure. A test that does makes it a **gap**.
//! - **A gap needs a cause.** `bench/auto.toml` lists the gaps that are
//!   known, each with its cause and the largest ratio it may have (`most`).
//!   A gap a row covers within its `most` is `known`; past it, by the same
//!   test, it is `over`; with no row it is `unexplained`. `over` and
//!   `unexplained` fail the run, and so does a user side that was not
//!   timed. A row counts as used whenever it applies and the median is
//!   over the limit, whatever the test said.
//! - **A row says when it was true.** A row may name the cig's `version`
//!   and, for `build`, the `stage` the build made. A row that applies to
//!   the run and names another version, or another stage than the build
//!   made, covers nothing and fails the run: its cause has to be looked
//!   at again.
//! - **One cig.** `build` is judged only when the runtime its program was
//!   made from is the cig the paths ran on, by its sha256, and reads the
//!   bytecode this compiler writes: on one that reads another a build is a
//!   stage `a` program and can be no faster. Otherwise it is `not judged`,
//!   shown with why.
//! - **A script run once:** `first` (the first `cig run` in an empty home)
//!   is held to `first-vm` (the same with `--engine vm`) the same way, at
//!   1.03.
//! - **Noise excuses only what it can explain.** A failing gap is `noisy,
//!   not gated` only where a side has a coefficient of variation over 5%
//!   **and** the samples overlap: the side's fastest sample is at or under
//!   the limit times the slowest of what it is held to, that one's single
//!   slowest sample left out. A run in which more than half the judged
//!   lines were excused that way decided nothing, and says so.
//! - **A row that covered nothing** in a run of the whole set is said (`no
//!   longer needed`; a `first` row only where the run ran its program
//!   once), and one whose `most` is over 1.5 times the widest
//!   ratio it covered is said (`wider than needed`). Neither fails.
//! - **A ratio moves when either side does.** A failing line gives both
//!   medians, and what they were in an earlier run when one is given.
//!
//! Nothing here runs a program: `src/bench.rs` does, and hands the samples
//! over.

use crate::benchgate::{mann_whitney_greater, ALPHA, MIN_SAMPLES, NOISY_CV};

/// The paths, as the report orders them.
pub const PATHS: &[&str] = &["bytecode", "warmed", "compiled"];
/// What a user gets, as the report orders them.
pub const USERS: &[&str] = &["run", "build"];
/// A script's first run ever, and what it is held to.
pub const FIRST: &str = "first";
pub const FIRST_VM: &str = "first-vm";
/// The program that shows how much later `cig run` starts: the shortest of the
/// set that its own runs have native code made for. (`hello` has none to load.)
pub const START: &str = "loop";
/// A user side at most this many times the best path is held.
pub const HELD: f64 = 1.05;
/// `first` at most this many times `first-vm` is held.
pub const FIRST_HELD: f64 = 1.03;
/// The least a row's `most` may be: under it the row would cover nothing
/// that is not held already.
pub const LEAST_MOST: f64 = 1.05;
/// A row whose `most` is over this many times the widest ratio it covered
/// is wider than needed.
pub const WIDE: f64 = 1.5;

/// One side of one program: its samples, or why it has none.
#[derive(Clone, Debug, PartialEq)]
pub enum Timing {
    Timed {
        median: f64,
        cv: f64,
        samples: Vec<f64>,
    },
    /// It could not be had here (a cig with no `cherry` command, a runtime
    /// that runs no stage `c`): never a zero.
    Absent(String),
}

impl Timing {
    fn timed(&self) -> Option<(f64, f64, &[f64])> {
        match self {
            Timing::Timed {
                median,
                cv,
                samples,
            } => Some((*median, *cv, samples)),
            Timing::Absent(_) => None,
        }
    }
}

/// One program and its sides, by name.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Program {
    pub name: String,
    pub sides: Vec<(String, Timing)>,
    /// A side that was timed and is no path of this program, with why:
    /// `warmed` where there was nothing to warm.
    pub no_path: Vec<(String, String)>,
    /// A side that was timed and is not judged, with why: `build` on
    /// another cig than the paths', or on one that reads another bytecode
    /// than this compiler writes.
    pub not_judged: Vec<(String, String)>,
    /// The stage the plain build made (`a`, `b` or `c`).
    pub stage: Option<String>,
    /// What cig said of the native code `run` was timed with, where it
    /// was asked: a word for the table, and the sentence under it.
    pub warmed: Option<(String, String)>,
}

impl Program {
    pub fn side(&self, name: &str) -> Option<&Timing> {
        self.sides.iter().find(|(n, _)| n == name).map(|(_, t)| t)
    }

    fn aside<'a>(list: &'a [(String, String)], side: &str) -> Option<&'a str> {
        list.iter()
            .find(|(n, _)| n == side)
            .map(|(_, why)| why.as_str())
    }

    /// The median of a side that counts: timed, a path where it is one of
    /// the paths, and judged.
    fn counted(&self, side: &str) -> Option<f64> {
        if Self::aside(&self.no_path, side).is_some()
            || Self::aside(&self.not_judged, side).is_some()
        {
            return None;
        }
        self.side(side)?.timed().map(|t| t.0)
    }

    /// The best path: the lowest median of the paths that were timed.
    pub fn best(&self) -> Option<(&'static str, f64)> {
        PATHS
            .iter()
            .filter_map(|p| Some((*p, self.counted(p)?)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
    }
}

/// A side's median in an earlier run (`--against`).
#[derive(Clone, Debug, PartialEq)]
pub struct Before {
    pub program: String,
    pub side: String,
    pub ms: f64,
}

/// A run, as the gate reads it.
#[derive(Clone, Debug, Default)]
pub struct Run {
    /// The machine: `x86_64` or `aarch64`.
    pub arch: String,
    /// The cig the paths ran on: `main` (the one built beside this
    /// cigcompile), `release` (cig's release asset, by its pinned sha256)
    /// or `other`.
    pub cig: String,
    /// That cig's version.
    pub version: String,
    /// Was it the whole set? Only then is a row that covered nothing said.
    pub whole: bool,
    /// Each program with its paths and user sides.
    pub programs: Vec<Program>,
    /// [`START`], with its sides.
    pub start: Option<Program>,
    /// The programs run once: `first` and `first-vm`.
    pub first: Vec<Program>,
    /// The medians of an earlier run, where one was given.
    pub before: Vec<Before>,
}

impl Run {
    /// How many milliseconds later than a compiled program `cig run` starts,
    /// by [`START`]'s medians.
    pub fn later(&self) -> f64 {
        let ms = |side| self.start.as_ref()?.counted(side);
        match (ms("run"), ms("compiled")) {
            (Some(run), Some(compiled)) => (run - compiled).max(0.0),
            _ => 0.0,
        }
    }

    fn was(&self, program: &str, side: &str) -> Option<f64> {
        self.before
            .iter()
            .find(|b| b.program == program && b.side == side)
            .map(|b| b.ms)
    }
}

/// A gap that is known: one row of `bench/auto.toml`.
#[derive(Clone, Debug, PartialEq)]
pub struct Known {
    pub side: String,
    /// A program's name, or `*` for every program.
    pub program: String,
    /// A sentence and an issue.
    pub cause: String,
    /// The largest ratio to the best this gap may have.
    pub most: f64,
    pub arch: Option<String>,
    pub cig: Option<String>,
    /// The cig version the cause is true of.
    pub version: Option<String>,
    /// The stage `build` made when the cause was true (`build` rows only).
    pub stage: Option<String>,
}

impl Known {
    /// Is this row for a run on `arch` with `cig`?
    fn applies(&self, arch: &str, cig: &str) -> bool {
        self.arch.as_deref().is_none_or(|a| a == arch)
            && self.cig.as_deref().is_none_or(|c| c == cig)
    }

    /// Is it for this side of this program?
    fn names(&self, side: &str, program: &str) -> bool {
        self.side == side && (self.program == "*" || self.program == program)
    }

    /// Why the row is no longer true of this run or this program's build,
    /// if it is not: it names another cig version, or another stage than
    /// the build made.
    fn stale(&self, run: &Run, stage: Option<&str>) -> Option<String> {
        if let Some(v) = self.version.as_deref().filter(|v| *v != run.version) {
            return Some(format!(
                "it names cig {v}, and this run's cig is {}",
                run.version
            ));
        }
        match (self.stage.as_deref(), stage) {
            (Some(want), Some(made)) if want != made => Some(format!(
                "it names stage {want}, and the build made a stage {made} program"
            )),
            _ => None,
        }
    }

    /// How narrowly it names what it covers: a program's own row wins over
    /// `*`, then a row that names the machine or the cig over one that
    /// does not.
    fn narrowness(&self) -> usize {
        usize::from(self.program != "*") * 4
            + usize::from(self.arch.is_some())
            + usize::from(self.cig.is_some())
    }

    pub fn named(&self) -> String {
        let mut s = format!("`{}` on `{}`", self.side, self.program);
        if let Some(a) = &self.arch {
            s.push_str(&format!(", {a}"));
        }
        if let Some(c) = &self.cig {
            s.push_str(&format!(", cig {c}"));
        }
        s
    }
}

/// The known gaps, read strictly.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Gaps {
    pub rows: Vec<Known>,
}

impl Gaps {
    /// Read `bench/auto.toml`. An unknown key, a missing one, a `most`
    /// under 1.05, a side, machine, cig, version or stage the gate does not
    /// know, a `stage` on a row that is not `build`'s, or the same row
    /// twice is an error: a row that cannot be read as written would
    /// otherwise cover nothing, or everything.
    pub fn parse(text: &str) -> Result<Gaps, String> {
        let doc: toml::Value = text
            .parse()
            .map_err(|e: toml::de::Error| format!("not TOML: {}", e.message()))?;
        let top = doc.as_table().ok_or("not a TOML table")?;
        if let Some(k) = top.keys().find(|k| *k != "gap") {
            return Err(format!("unknown key `{k}` (the file holds `[[gap]]` rows)"));
        }
        let mut rows: Vec<Known> = Vec::new();
        let list = match top.get("gap") {
            None => return Ok(Gaps::default()),
            Some(v) => v
                .as_array()
                .ok_or("`gap` is not a list of `[[gap]]` rows")?,
        };
        for (i, v) in list.iter().enumerate() {
            let n = i + 1;
            let t = v
                .as_table()
                .ok_or_else(|| format!("row {n} is not a table"))?;
            const KEYS: &[&str] = &[
                "side", "program", "cause", "most", "arch", "cig", "version", "stage",
            ];
            if let Some(k) = t.keys().find(|k| !KEYS.contains(&k.as_str())) {
                return Err(format!(
                    "row {n}: unknown key `{k}` (a row has {})",
                    KEYS.join(", ")
                ));
            }
            let text = |key: &str, need: bool| -> Result<Option<String>, String> {
                match t.get(key) {
                    None if need => Err(format!("row {n}: no `{key}`")),
                    None => Ok(None),
                    Some(v) => match v.as_str().map(str::trim) {
                        Some(s) if !s.is_empty() => Ok(Some(s.to_string())),
                        _ => Err(format!("row {n}: `{key}` is not a string with text in it")),
                    },
                }
            };
            let among = |key: &str, value: &str, known: &[&str]| -> Result<(), String> {
                if known.contains(&value) {
                    Ok(())
                } else {
                    Err(format!(
                        "row {n}: `{key}` is `{value}`, not one of {}",
                        known.join(", ")
                    ))
                }
            };
            let side = text("side", true)?.expect("needed");
            among("side", &side, &[USERS[0], USERS[1], FIRST])?;
            let program = text("program", true)?.expect("needed");
            let cause = text("cause", true)?.expect("needed");
            let most = match t.get("most") {
                None => return Err(format!("row {n}: no `most`")),
                Some(v) => v
                    .as_float()
                    .or_else(|| v.as_integer().map(|i| i as f64))
                    .filter(|m| m.is_finite())
                    .ok_or_else(|| format!("row {n}: `most` is not a number"))?,
            };
            if most < LEAST_MOST {
                return Err(format!(
                    "row {n}: `most` is {most}, under {LEAST_MOST}: a side within {LEAST_MOST} of the best is held and needs no row"
                ));
            }
            let arch = text("arch", false)?;
            if let Some(a) = &arch {
                among("arch", a, &["x86_64", "aarch64"])?;
            }
            let cig = text("cig", false)?;
            if let Some(c) = &cig {
                among("cig", c, &["main", "release"])?;
            }
            let version = text("version", false)?;
            if let Some(v) = &version {
                let numbers = v.split('.').collect::<Vec<_>>();
                if numbers.len() != 3
                    || !numbers
                        .iter()
                        .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
                {
                    return Err(format!(
                        "row {n}: `version` is `{v}`, not a cig version such as 1.25.0"
                    ));
                }
            }
            let stage = text("stage", false)?;
            if let Some(s) = &stage {
                among("stage", s, &["a", "b", "c"])?;
                if side != "build" {
                    return Err(format!(
                        "row {n}: `stage` is the stage a build made, and the row is `{side}`'s"
                    ));
                }
            }
            let row = Known {
                side,
                program,
                cause,
                most,
                arch,
                cig,
                version,
                stage,
            };
            if let Some(first) = rows.iter().position(|r| {
                r.side == row.side
                    && r.program == row.program
                    && r.arch == row.arch
                    && r.cig == row.cig
            }) {
                return Err(format!(
                    "row {n} is row {} again ({})",
                    first + 1,
                    row.named()
                ));
            }
            rows.push(row);
        }
        Ok(Gaps { rows })
    }
}

/// What the gate says of one user side of one program.
#[derive(Clone, Debug, PartialEq)]
pub enum Verdict {
    /// Within the limit of the best path, by its median.
    Held,
    /// Over the limit by its median, and the samples do not say slower.
    NotSignificant,
    /// A gap a row covers, within its `most`.
    Known,
    /// A gap past its row's `most`: fails the run.
    Over,
    /// A gap no row covers: fails the run.
    Unexplained,
    /// A gap that would fail, on samples that are noisy and overlap what
    /// they are held to: said, not gated.
    Noisy,
    /// The side was not timed: fails the run.
    Absent(String),
    /// No path was timed, so there is nothing to hold the side to: fails
    /// the run.
    NoPath,
    /// Timed and set aside, with why: it is another cig's than the paths',
    /// or its runtime let it be no more than a stage `a` program.
    NotJudged(String),
}

impl Verdict {
    pub fn word(&self) -> &'static str {
        match self {
            Verdict::Held => "held",
            Verdict::NotSignificant => "not significant",
            Verdict::Known => "known",
            Verdict::Over => "OVER",
            Verdict::Unexplained => "UNEXPLAINED",
            Verdict::Noisy => "noisy, not gated",
            Verdict::Absent(_) => "ABSENT",
            Verdict::NoPath => "NO PATH",
            Verdict::NotJudged(_) => "not judged",
        }
    }

    pub fn fails(&self) -> bool {
        matches!(
            self,
            Verdict::Over | Verdict::Unexplained | Verdict::Absent(_) | Verdict::NoPath
        )
    }

    /// Was the side held to something and judged?
    fn judged(&self) -> bool {
        !matches!(
            self,
            Verdict::Absent(_) | Verdict::NoPath | Verdict::NotJudged(_)
        )
    }
}

/// One user side of one program, decided.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub program: String,
    pub side: String,
    pub ms: Option<f64>,
    /// What it is held to: the best path's name and median.
    pub best: Option<(String, f64)>,
    /// What was taken off its median for `cig run`'s later start, in
    /// milliseconds ([`Run::later`]).
    pub later: f64,
    /// Its median over the best's, that much less.
    pub ratio: Option<f64>,
    /// The Mann-Whitney p-value of "slower than the best times the limit",
    /// where the medians did not settle it and both sides have the samples.
    pub p: Option<f64>,
    /// A coefficient of variation over 5% on the side or on what it is
    /// held to.
    pub noisy: bool,
    pub verdict: Verdict,
    /// The row of the known gaps that covers it.
    pub row: Option<usize>,
}

/// What the gate found.
#[derive(Clone, Debug)]
pub struct Report {
    /// `run` and `build` of each program, then `first` of each program run
    /// once.
    pub lines: Vec<Line>,
    /// The rows this run could have used and did not, when it ran the
    /// whole set.
    pub unneeded: Vec<usize>,
    /// The rows that apply to this run and are no longer true of it, with
    /// why: each fails the run.
    pub stale: Vec<(usize, String)>,
    /// The rows whose `most` is over [`WIDE`] times the widest ratio they
    /// covered, with that ratio.
    pub wider: Vec<(usize, f64)>,
    /// How many programs have every side timed that the run timed at all,
    /// and over them the geometric mean of each such side's ratio to the
    /// best path.
    pub geomeans: Option<(usize, Vec<(&'static str, f64)>)>,
}

/// How long a side may take that is held to another: so many times as long,
/// and so many milliseconds on top ([`Run::later`]).
#[derive(Clone, Copy)]
struct Limit {
    factor: f64,
    later: f64,
}

impl Limit {
    fn of(self, ms: f64) -> f64 {
        ms * self.factor + self.later
    }
}

/// Does `side` take longer than `limit` gives it beside `base`? Its median is
/// over, and the samples say so too where both sides have enough of them; with
/// too few the medians decide alone. The p-value is given when the test ran.
fn slower(side: (f64, &[f64]), base: (f64, &[f64]), limit: Limit) -> (bool, Option<f64>) {
    if side.0 <= limit.of(base.0) {
        return (false, None);
    }
    if side.1.len() < MIN_SAMPLES || base.1.len() < MIN_SAMPLES {
        return (true, None);
    }
    let scaled: Vec<f64> = base.1.iter().map(|x| limit.of(*x)).collect();
    let p = mann_whitney_greater(side.1, &scaled);
    (p < ALPHA, Some(p))
}

/// Do the samples overlap at `limit`: is the side's fastest sample at or
/// under what the slowest of what it is held to gives it? Only then can
/// noise be what put the side over.
///
/// Where the samples are enough for the test, the one slowest of the best
/// path is left out. A single run that something else on the machine slowed
/// says nothing of the path, and it would excuse a gap of any size: one did,
/// at four times the best. The side's fastest is taken as it is, because
/// nothing makes a run faster than it can be.
fn overlap(side: &[f64], base: &[f64], limit: Limit) -> bool {
    let fastest = side.iter().copied().fold(f64::INFINITY, f64::min);
    let mut base = base.to_vec();
    base.sort_by(f64::total_cmp);
    let left_out = usize::from(base.len() >= MIN_SAMPLES);
    let slowest = base.iter().rev().nth(left_out).copied();
    slowest.is_some_and(|slowest| fastest <= limit.of(slowest))
}

/// What deciding keeps as it goes.
struct Deciding<'a> {
    run: &'a Run,
    gaps: &'a Gaps,
    used: Vec<bool>,
    stale: Vec<(usize, String)>,
}

impl Deciding<'_> {
    fn say_stale(&mut self, row: usize, why: String) {
        if !self.stale.iter().any(|(i, _)| *i == row) {
            self.stale.push((row, why));
        }
    }

    /// The row that covers a gap of `side` on `program`: the narrowest
    /// that applies and is still true, the first of two as narrow. A row
    /// that would have covered it and is no longer true is said.
    fn row_for(&mut self, side: &str, program: &Program) -> Option<usize> {
        let mut found: Option<usize> = None;
        for (i, r) in self.gaps.rows.iter().enumerate() {
            if !r.names(side, &program.name) || !r.applies(&self.run.arch, &self.run.cig) {
                continue;
            }
            if let Some(why) = r.stale(self.run, program.stage.as_deref()) {
                self.say_stale(i, why);
                continue;
            }
            if found.is_none_or(|f| r.narrowness() > self.gaps.rows[f].narrowness()) {
                found = Some(i);
            }
        }
        found
    }

    /// Hold one side of `program` to `base`, at `limit`.
    fn hold(
        &mut self,
        program: &Program,
        side: &str,
        base: Option<(&str, &Timing)>,
        limit: Limit,
    ) -> Line {
        let mut line = Line {
            program: program.name.clone(),
            side: side.to_string(),
            ms: None,
            best: None,
            later: limit.later,
            ratio: None,
            p: None,
            noisy: false,
            verdict: Verdict::Held,
            row: None,
        };
        let base = base.and_then(|(n, t)| t.timed().map(|t| (n, t)));
        if let Some((n, (median, _, _))) = base {
            line.best = Some((n.to_string(), median));
        }
        let timed = match program.side(side) {
            Some(Timing::Timed {
                median,
                cv,
                samples,
            }) => (*median, *cv, samples.as_slice()),
            Some(Timing::Absent(why)) => {
                line.verdict = Verdict::Absent(why.clone());
                return line;
            }
            None => {
                line.verdict = Verdict::Absent("it was not run".into());
                return line;
            }
        };
        line.ms = Some(timed.0);
        if let Some(why) = Program::aside(&program.not_judged, side) {
            line.verdict = Verdict::NotJudged(why.to_string());
            return line;
        }
        let Some((_, best)) = base else {
            line.verdict = Verdict::NoPath;
            return line;
        };
        line.ratio = (best.0 > 0.0).then(|| (timed.0 - limit.later) / best.0);
        line.noisy = timed.1 > NOISY_CV || best.1 > NOISY_CV;
        if timed.0 <= limit.of(best.0) {
            return line;
        }
        // Over the limit by the median: a row that applies is used, test
        // or no test.
        line.row = self.row_for(side, program);
        if let Some(i) = line.row {
            self.used[i] = true;
        }
        let (gap, p) = slower((timed.0, timed.2), (best.0, best.2), limit);
        line.p = p;
        if !gap {
            line.verdict = Verdict::NotSignificant;
            return line;
        }
        // A gap. Noise excuses a failing one only where the samples
        // overlap at the limit it fails by.
        let excused = |limit| line.noisy && overlap(timed.2, best.2, limit);
        line.verdict = match line.row {
            None if excused(limit) => Verdict::Noisy,
            None => Verdict::Unexplained,
            Some(i) => {
                let most = Limit {
                    factor: self.gaps.rows[i].most,
                    ..limit
                };
                let (over, p) = slower((timed.0, timed.2), (best.0, best.2), most);
                if !over {
                    Verdict::Known
                } else if excused(most) {
                    Verdict::Noisy
                } else {
                    line.p = p;
                    Verdict::Over
                }
            }
        };
        line
    }
}

/// Decide a run against the known gaps.
pub fn decide(run: &Run, gaps: &Gaps) -> Report {
    let mut d = Deciding {
        run,
        gaps,
        used: vec![false; gaps.rows.len()],
        stale: Vec::new(),
    };
    // A row that applies to this run and names another cig version is no
    // longer true of it, whether a gap asks for it or not; so is a
    // program's own `build` row that names another stage than was made.
    for (i, r) in gaps.rows.iter().enumerate() {
        if !r.applies(&run.arch, &run.cig) {
            continue;
        }
        let stage = run
            .programs
            .iter()
            .find(|p| p.name == r.program)
            .and_then(|p| p.stage.as_deref());
        if let Some(why) = r.stale(run, stage) {
            d.say_stale(i, why);
        }
    }
    let mut lines = Vec::new();
    for prog in &run.programs {
        let best = prog.best().and_then(|(n, _)| prog.side(n).map(|t| (n, t)));
        for side in USERS {
            // The other paths are `cig run` as well, and start as late.
            let is_later =
                *side == "run" && prog.name != START && best.is_some_and(|(n, _)| n == "compiled");
            let limit = Limit {
                factor: HELD,
                later: if is_later { run.later() } else { 0.0 },
            };
            lines.push(d.hold(prog, side, best, limit));
        }
    }
    let plain = |factor| Limit { factor, later: 0.0 };
    // The start itself, if it wasn't one of the programs anyway.
    let is_there = |start: &&Program| !run.programs.iter().any(|p| p.name == start.name);
    if let Some(start) = run.start.as_ref().filter(is_there) {
        let base = start.side("compiled").map(|t| ("compiled", t));
        lines.push(d.hold(start, "run", base, plain(HELD)));
    }
    for prog in &run.first {
        let base = prog.side(FIRST_VM).map(|t| (FIRST_VM, t));
        lines.push(d.hold(prog, FIRST, base, plain(FIRST_HELD)));
    }
    let Deciding {
        used, mut stale, ..
    } = d;
    stale.sort_by_key(|(i, _)| *i);
    let unneeded = if run.whole {
        (0..gaps.rows.len())
            .filter(|i| {
                let row = &gaps.rows[*i];
                // A `first` row is asked only of a program this run ran
                // once: which programs are the shortest is the run's.
                let asked = row.side != FIRST
                    || row.program == "*"
                    || run.first.iter().any(|p| p.name == row.program);
                !used[*i]
                    && asked
                    && row.applies(&run.arch, &run.cig)
                    && !stale.iter().any(|(s, _)| s == i)
            })
            .collect()
    } else {
        Vec::new()
    };
    let wider = (0..gaps.rows.len())
        .filter_map(|i| {
            let widest = lines
                .iter()
                .filter(|l| l.row == Some(i))
                .filter_map(|l| l.ratio)
                .fold(None, |m: Option<f64>, r| Some(m.map_or(r, |m| m.max(r))))?;
            (widest * WIDE < gaps.rows[i].most).then_some((i, widest))
        })
        .collect();
    // The geometric means, over the programs every side has. A side this
    // run counted on no program (a cig with no `cherry` command has no
    // `warmed`) is not one of them: the rest still have a mean.
    let every: Vec<&'static str> = PATHS
        .iter()
        .chain(USERS)
        .copied()
        .filter(|s| run.programs.iter().any(|p| p.counted(s).is_some()))
        .collect();
    let full: Vec<&Program> = run
        .programs
        .iter()
        .filter(|p| p.best().is_some())
        .filter(|p| {
            every
                .iter()
                .all(|s| p.counted(s).is_some_and(|ms| ms > 0.0))
        })
        .collect();
    let geomeans = (!full.is_empty()).then(|| {
        let means = every
            .iter()
            .map(|s| {
                let logs: f64 = full
                    .iter()
                    .map(|p| {
                        let best = p.best().expect("a path is timed").1;
                        (p.counted(s).expect("counted") / best).ln()
                    })
                    .sum();
                (*s, (logs / full.len() as f64).exp())
            })
            .collect();
        (full.len(), means)
    });
    Report {
        lines,
        unneeded,
        stale,
        wider,
        geomeans,
    }
}

impl Report {
    pub fn line(&self, program: &str, side: &str) -> Option<&Line> {
        self.lines
            .iter()
            .find(|l| l.program == program && l.side == side)
    }

    /// How many lines were judged, and how many of them noise excused.
    pub fn excused(&self) -> (usize, usize) {
        let judged = self.lines.iter().filter(|l| l.verdict.judged()).count();
        let noisy = self
            .lines
            .iter()
            .filter(|l| l.verdict == Verdict::Noisy)
            .count();
        (judged, noisy)
    }

    /// Did the run decide nothing: were more than half the judged lines
    /// excused by noise?
    pub fn undecided(&self) -> bool {
        let (judged, noisy) = self.excused();
        noisy * 2 > judged
    }

    /// The reasons the run fails; empty when it passes.
    pub fn failures(&self, run: &Run, gaps: &Gaps) -> Vec<String> {
        let mut out = Vec::new();
        for l in self.lines.iter().filter(|l| l.verdict.fails()) {
            let what = format!("{} ({})", l.program, l.side);
            let ratio = l.ratio.unwrap_or(0.0);
            // Both medians, and what they were before: a ratio moves when
            // either side does.
            let medians = |l: &Line| -> String {
                let Some((best, best_ms)) = &l.best else {
                    return String::new();
                };
                let one = |side: &str, ms: f64| match run.was(&l.program, side) {
                    Some(was) => format!("{side} {ms:.1} ms ({was:.1} in the run before)"),
                    None => format!("{side} {ms:.1} ms"),
                };
                let later = match l.later > 0.0 {
                    true => format!(", {:.1} of it `cig run`'s later start, taken off", l.later),
                    false => String::new(),
                };
                format!(
                    ": {}{later}, {}; the ratio moves when either side does",
                    one(&l.side, l.ms.unwrap_or(0.0)),
                    one(best, *best_ms)
                )
            };
            // `first` is held to one side, not to the best of three.
            let held_to = l
                .best
                .as_ref()
                .map(|(n, _)| match l.side == FIRST {
                    true => n.to_string(),
                    false => format!("the best path ({n})"),
                })
                .unwrap_or_default();
            out.push(match &l.verdict {
                Verdict::Over => {
                    let row = &gaps.rows[l.row.expect("over has a row")];
                    format!(
                        "{what} takes {ratio:.2} times {held_to}, past the {} its row allows{}. Its row's cause: {}",
                        row.most,
                        medians(l),
                        row.cause
                    )
                }
                Verdict::Unexplained => format!(
                    "{what} takes {ratio:.2} times {held_to}, and no row of the known gaps says why{}",
                    medians(l)
                ),
                Verdict::Absent(why) => format!("{what} was not timed: {why}"),
                _ => format!("{what} has nothing to be held to: no path was timed"),
            });
        }
        for (i, why) in &self.stale {
            out.push(format!(
                "the row for {} is no longer true of this run: {why}. Look at its cause again, then change the row or remove it",
                gaps.rows[*i].named()
            ));
        }
        out
    }

    /// The decisions, for `--json`.
    pub fn json(&self, run: &Run, gaps: &Gaps) -> serde_json::Value {
        let lines: Vec<serde_json::Value> = self
            .lines
            .iter()
            .map(|l| {
                let row = l.row.map(|i| &gaps.rows[i]);
                serde_json::json!({
                    "program": l.program, "side": l.side, "median_ms": l.ms,
                    "held_to": l.best.as_ref().map(|(n, _)| n),
                    "held_to_ms": l.best.as_ref().map(|(_, ms)| ms),
                    "later_ms": l.later, "ratio": l.ratio, "p": l.p, "noisy": l.noisy,
                    "verdict": l.verdict.word().to_lowercase(),
                    "why": match &l.verdict {
                        Verdict::Absent(w) | Verdict::NotJudged(w) => Some(w),
                        _ => None,
                    },
                    "cause": row.map(|r| &r.cause), "most": row.map(|r| r.most),
                })
            })
            .collect();
        let (judged, noisy) = self.excused();
        serde_json::json!({
            "held": HELD, "first_held": FIRST_HELD, "alpha": ALPHA, "min_samples": MIN_SAMPLES,
            "lines": lines,
            "geomeans": self.geomeans.as_ref().map(|(n, m)| serde_json::json!({
                "programs": n,
                "ratio_to_best": m.iter().map(|(s, g)| (s.to_string(), serde_json::json!(g))).collect::<serde_json::Map<_, _>>(),
            })),
            "judged": judged, "excused_by_noise": noisy, "undecided": self.undecided(),
            "no_longer_needed": self.unneeded.iter().map(|i| gaps.rows[*i].named()).collect::<Vec<_>>(),
            "no_longer_true": self.stale.iter().map(|(i, why)| serde_json::json!({"row": gaps.rows[*i].named(), "why": why})).collect::<Vec<_>>(),
            "wider_than_needed": self.wider.iter().map(|(i, r)| serde_json::json!({"row": gaps.rows[*i].named(), "most": gaps.rows[*i].most, "widest": r})).collect::<Vec<_>>(),
            "failures": self.failures(run, gaps),
        })
    }
}

/// A table as Markdown, or as text in columns.
fn table(head: &[&str], rows: &[Vec<String>], markdown: bool) -> String {
    let mut out = String::new();
    if markdown {
        out.push_str(&format!("| {} |\n", head.join(" | ")));
        let rule: Vec<&str> = (0..head.len())
            .map(|i| if i == 0 { "---" } else { "---:" })
            .collect();
        out.push_str(&format!("|{}|\n", rule.join("|")));
        for r in rows {
            out.push_str(&format!("| {} |\n", r.join(" | ")));
        }
        return out;
    }
    let width = |i: usize| {
        rows.iter()
            .map(|r| r[i].chars().count())
            .chain([head[i].chars().count()])
            .max()
            .unwrap_or(0)
    };
    let widths: Vec<usize> = (0..head.len()).map(width).collect();
    let put = |cells: Vec<&str>, out: &mut String| {
        let line: Vec<String> = cells
            .iter()
            .enumerate()
            .map(|(i, c)| {
                if i == 0 {
                    format!("{c:<w$}", w = widths[i])
                } else {
                    format!("{c:>w$}", w = widths[i])
                }
            })
            .collect();
        out.push_str(line.join("  ").trim_end());
        out.push('\n');
    };
    put(head.to_vec(), &mut out);
    for r in rows {
        put(r.iter().map(String::as_str).collect(), &mut out);
    }
    out
}

/// A side's cell: its median and, in brackets, its ratio to what the
/// program is held to, or why it does not count.
fn cell(p: &Program, side: &str, best: Option<f64>) -> String {
    let Some((ms, _, _)) = p.side(side).and_then(Timing::timed) else {
        return "absent".into();
    };
    if Program::aside(&p.no_path, side).is_some() {
        return format!("{ms:.1} (no path)");
    }
    if Program::aside(&p.not_judged, side).is_some() {
        return format!("{ms:.1} (not judged)");
    }
    match best.filter(|b| *b > 0.0) {
        Some(b) => format!("{ms:.1} ({:.2})", ms / b),
        None => format!("{ms:.1}"),
    }
}

/// Programs by the reason one of their sides has, for the lists under the
/// table.
fn by_reason(
    out: &mut String,
    title: &str,
    items: impl Iterator<Item = (String, String, String)>,
    code: &dyn Fn(&str) -> String,
) {
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    for (side, why, program) in items {
        let key = format!("{}: {why}", code(&side));
        match groups.iter_mut().find(|(k, _)| *k == key) {
            Some((_, names)) => names.push(code(&program)),
            None => groups.push((key, vec![code(&program)])),
        }
    }
    if groups.is_empty() {
        return;
    }
    out.push_str(&format!("\n{title}\n\n"));
    for (key, names) in groups {
        out.push_str(&format!("- {key} ({})\n", names.join(", ")));
    }
}

/// The report: a row a program, under it the geometric means, the causes
/// in full, what was noisy, absent, no path or not judged, what the rows
/// came to, the conditions and the verdict. Markdown is for the job's
/// summary.
pub fn render(
    run: &Run,
    report: &Report,
    gaps: &Gaps,
    conditions: &[String],
    markdown: bool,
) -> String {
    let code = |s: &str| {
        if markdown {
            format!("`{s}`")
        } else {
            s.to_string()
        }
    };
    let mut out = String::new();
    let title = format!(
        "cigcompile bench --auto, cig {} ({}), {}",
        run.version, run.cig, run.arch
    );
    out.push_str(&if markdown {
        format!("**{title}**\n\n")
    } else {
        format!("{title}\n\n")
    });
    let verdict = |program: &str, side: &str| {
        report
            .line(program, side)
            .map_or("-", |l| l.verdict.word())
            .to_string()
    };
    let rows: Vec<Vec<String>> = run
        .programs
        .iter()
        .map(|p| {
            let best = p.best();
            let ms = best.map(|b| b.1);
            vec![
                code(&p.name),
                cell(p, "bytecode", ms),
                cell(p, "warmed", ms),
                cell(p, "compiled", ms),
                best.map_or("-".to_string(), |b| b.0.to_string()),
                cell(p, "run", ms),
                verdict(&p.name, "run"),
                p.warmed
                    .as_ref()
                    .map_or("-".to_string(), |(word, _)| word.clone()),
                cell(p, "build", ms),
                p.stage.clone().unwrap_or_else(|| "-".into()),
                verdict(&p.name, "build"),
            ]
        })
        .collect();
    out.push_str(&table(
        &[
            "program",
            "bytecode ms",
            "warmed ms",
            "compiled ms",
            "best path",
            "run ms",
            "run",
            "warmed itself",
            "build ms",
            "stage",
            "build",
        ],
        &rows,
        markdown,
    ));
    out.push_str(
        "\nEach cell is the median and, in brackets, its ratio to the program's best path. `warmed itself` is whether `run` was timed with native code its own runs had compiled, as cig says. `stage` is the stage the plain build made.\n",
    );
    let start = run.start.as_ref();
    let ms = |side| start.and_then(|p| p.side(side)?.timed()).map(|t| t.0);
    if let (Some(at), Some(of)) = (ms("run"), ms("compiled")) {
        out.push_str(&format!(
            "\n`cig run` starts {:.2} ms later than a compiled program ({}: {at:.2} ms and {of:.2}, {}). That much is taken off a `run` that is held to `compiled`.\n",
            run.later(),
            code(START),
            verdict(START, "run")
        ));
    }
    if !run.first.is_empty() {
        let rows: Vec<Vec<String>> = run
            .first
            .iter()
            .map(|p| {
                let base = p.side(FIRST_VM).and_then(Timing::timed).map(|t| t.0);
                vec![
                    code(&p.name),
                    cell(p, FIRST, base),
                    cell(p, FIRST_VM, None),
                    verdict(&p.name, FIRST),
                ]
            })
            .collect();
        out.push_str("\nA script run once, in an empty home:\n\n");
        out.push_str(&table(
            &["program", "first ms", "first-vm ms", "first"],
            &rows,
            markdown,
        ));
    }
    match &report.geomeans {
        Some((n, means)) => {
            let parts: Vec<String> = means.iter().map(|(s, g)| format!("{s} {g:.2}")).collect();
            let whole = means.len() == PATHS.len() + USERS.len();
            out.push_str(&format!(
                "\nGeometric means of the ratio to the best path, over the {n} program{} every side {}has: {}.\n",
                if *n == 1 { "" } else { "s" },
                if whole { "" } else { "this run counted " },
                parts.join(", ")
            ));
        }
        None => out.push_str("\nGeometric means: no program has every side.\n"),
    }
    // The causes in full: a row of the known gaps, then what it covered.
    let covered: Vec<&Line> = report.lines.iter().filter(|l| l.row.is_some()).collect();
    if !covered.is_empty() {
        out.push_str("\nKnown gaps and their causes:\n\n");
        let mut causes: Vec<&str> = Vec::new();
        for l in &covered {
            let c = gaps.rows[l.row.expect("filtered")].cause.as_str();
            if !causes.contains(&c) {
                causes.push(c);
            }
        }
        for c in causes {
            let which: Vec<String> = covered
                .iter()
                .filter(|l| gaps.rows[l.row.expect("filtered")].cause == c)
                .map(|l| {
                    format!(
                        "{} {} {:.2} of {} ({})",
                        code(&l.side),
                        code(&l.program),
                        l.ratio.unwrap_or(0.0),
                        gaps.rows[l.row.expect("filtered")].most,
                        l.verdict.word()
                    )
                })
                .collect();
            out.push_str(&format!("- {c}: {}\n", which.join("; ")));
        }
    }
    let unsure: Vec<String> = report
        .lines
        .iter()
        .filter(|l| l.verdict == Verdict::NotSignificant)
        .map(|l| {
            format!(
                "{} {} {:.2}{}",
                code(&l.side),
                code(&l.program),
                l.ratio.unwrap_or(0.0),
                l.p.map(|p| format!(" (p {p:.3})")).unwrap_or_default()
            )
        })
        .collect();
    if !unsure.is_empty() {
        out.push_str(&format!(
            "\nNot significant (over the limit by the median, and the samples do not say slower): {}.\n",
            unsure.join(", ")
        ));
    }
    let (judged, excused) = report.excused();
    let noisy: Vec<String> = report
        .lines
        .iter()
        .filter(|l| l.verdict == Verdict::Noisy)
        .map(|l| {
            format!(
                "{} {} {:.2}",
                code(&l.side),
                code(&l.program),
                l.ratio.unwrap_or(0.0)
            )
        })
        .collect();
    if !noisy.is_empty() {
        out.push_str(&format!(
            "\nNoisy, not gated ({excused} of {judged} judged lines: a gap that would fail, a coefficient of variation over {:.0}%, and samples that overlap what they are held to): {}.\n",
            NOISY_CV * 100.0,
            noisy.join(", ")
        ));
    }
    let asides = |list: fn(&Program) -> &Vec<(String, String)>| {
        run.programs
            .iter()
            .chain(&run.first)
            .flat_map(move |p| {
                list(p)
                    .iter()
                    .map(|(side, why)| (side.clone(), why.clone(), p.name.clone()))
            })
            .collect::<Vec<_>>()
    };
    by_reason(
        &mut out,
        "What `run` was timed with, as cig says of its home:",
        run.programs.iter().filter_map(|p| {
            let (_, said) = p.warmed.as_ref()?;
            Some(("run".to_string(), said.clone(), p.name.clone()))
        }),
        &code,
    );
    by_reason(
        &mut out,
        "Timed, and no path:",
        asides(|p| &p.no_path).into_iter(),
        &code,
    );
    by_reason(
        &mut out,
        "Timed, and not judged:",
        asides(|p| &p.not_judged).into_iter(),
        &code,
    );
    let absent = run.programs.iter().chain(&run.first).flat_map(|p| {
        p.sides.iter().filter_map(|(side, t)| match t {
            Timing::Absent(why) => Some((side.clone(), why.clone(), p.name.clone())),
            Timing::Timed { .. } => None,
        })
    });
    by_reason(&mut out, "Absent, and never a zero:", absent, &code);
    for i in &report.unneeded {
        out.push_str(&format!(
            "\nno longer needed: the row for {} covered nothing in this run of the whole set\n",
            gaps.rows[*i].named()
        ));
    }
    for (i, widest) in &report.wider {
        out.push_str(&format!(
            "\nwider than needed: the row for {} allows {} and the widest it covered is {widest:.2}\n",
            gaps.rows[*i].named(),
            gaps.rows[*i].most
        ));
    }
    out.push_str("\nConditions:\n\n");
    for c in conditions {
        out.push_str(&format!("- {c}\n"));
    }
    let failures = report.failures(run, gaps);
    if !failures.is_empty() {
        out.push_str("\nthe auto gate FAILS:\n\n");
        for f in failures {
            out.push_str(&format!("- {f}\n"));
        }
    } else if report.undecided() {
        out.push_str(&format!(
            "\nthe auto gate DECIDED NOTHING: noise excused {excused} of the {judged} judged lines, more than half. Nothing failed, and nothing was held: run it again on a quieter machine\n"
        ));
    } else {
        out.push_str("\nthe auto gate passes\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Samples as a side has them: the median and the CV as `bench` takes
    /// them.
    fn timed(samples: &[f64]) -> Timing {
        let mut v = samples.to_vec();
        v.sort_by(|a, b| a.total_cmp(b));
        let mean = v.iter().sum::<f64>() / v.len() as f64;
        let var = v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / v.len() as f64;
        Timing::Timed {
            median: v[((v.len() - 1) as f64 * 0.5).round() as usize],
            cv: var.sqrt() / mean,
            samples: samples.to_vec(),
        }
    }

    /// Seven samples within 1% of `ms`.
    fn about(ms: f64) -> Timing {
        timed(&[0.99, 1.0, 1.01, 1.0, 0.99, 1.01, 1.0].map(|f| f * ms))
    }

    fn program(name: &str, sides: &[(&str, Timing)]) -> Program {
        Program {
            name: name.into(),
            sides: sides
                .iter()
                .map(|(n, t)| (n.to_string(), t.clone()))
                .collect(),
            ..Program::default()
        }
    }

    /// A program whose paths take 120, 100 and 110 ms: `warmed` is the best.
    fn with_users(name: &str, run: Timing, build: Timing) -> Program {
        program(
            name,
            &[
                ("bytecode", about(120.0)),
                ("warmed", about(100.0)),
                ("compiled", about(110.0)),
                ("run", run),
                ("build", build),
            ],
        )
    }

    fn a_run(programs: Vec<Program>) -> Run {
        Run {
            arch: "x86_64".into(),
            cig: "main".into(),
            version: "1.25.0".into(),
            programs,
            ..Run::default()
        }
    }

    fn gaps(text: &str) -> Gaps {
        Gaps::parse(text).expect("the rows parse")
    }

    fn verdict_of(run: &Run, g: &Gaps, program: &str, side: &str) -> Verdict {
        decide(run, g).line(program, side).unwrap().verdict.clone()
    }

    const RUN_ROW: &str = "[[gap]]\nside = \"run\"\nprogram = \"p\"\ncause = \"nothing warms a script by itself yet (#339)\"\nmost = 2.5\n";

    /// A program whose compiled program is the best path, at 5 ms, and whose
    /// `run` takes `run`, in a run in which `cig run` starts 0.3 ms later.
    fn short(run: Timing, warmed: f64) -> Run {
        let sides = [
            ("bytecode", about(9.0)),
            ("warmed", about(warmed)),
            ("compiled", about(5.0)),
            ("run", run),
            ("build", about(5.0)),
        ];
        Run {
            start: Some(program(
                START,
                &[("compiled", about(1.2)), ("run", about(1.5))],
            )),
            ..a_run(vec![program("p", &sides)])
        }
    }

    const START_ROW: &str = "[[gap]]\nside = \"run\"\nprogram = \"loop\"\ncause = \"it looks for the module\"\nmost = 1.4\n";

    /// Over the limit by the median (1.06), with three of seven samples
    /// under the best's times 1.05: the test does not find it slower.
    fn unconfirmed() -> Timing {
        timed(&[103.0, 103.0, 103.0, 106.0, 106.0, 106.0, 106.0])
    }

    /// A median of 1.55 times 100, a CV of 13%, and one sample (104) under
    /// 1.05 times the slowest sample of a side at about 100: a gap by the
    /// test, on samples that overlap.
    fn noisy_and_overlapping() -> Timing {
        timed(&[104.0, 160.0, 150.0, 155.0, 165.0, 170.0, 158.0])
    }

    /// As noisy, and its fastest sample is 1.5 times the best: no overlap.
    fn noisy_and_apart() -> Timing {
        timed(&[150.0, 260.0, 200.0, 210.0, 190.0, 280.0, 205.0])
    }

    /// What cig said `run` was timed with is a column of the table, and
    /// under it the programs by what was said; a program nothing was
    /// asked about has a dash and no line.
    #[test]
    fn the_report_says_what_run_was_timed_with() {
        let said = |word: &str, sentence: &str| Some((word.to_string(), sentence.to_string()));
        let mut hot = with_users("hot", about(100.0), about(100.0));
        hot.warmed = said("yes", "timed with native code of its own");
        let mut also = with_users("also", about(100.0), about(100.0));
        also.warmed = said("yes", "timed with native code of its own");
        let mut cold = with_users("cold", about(100.0), about(100.0));
        cold.warmed = said("no", "no compiler was asked: its runs kept no profile");
        let unasked = with_users("unasked", about(100.0), about(100.0));
        let run = a_run(vec![hot, also, cold, unasked]);
        let r = decide(&run, &Gaps::default());
        let text = render(&run, &r, &Gaps::default(), &[], true);
        assert!(
            text.contains("| run ms | run | warmed itself | build ms |"),
            "{text}"
        );
        assert!(text.contains("| `hot` | "), "{text}");
        let row = |name: &str| {
            text.lines()
                .find(|l| l.starts_with(&format!("| `{name}` |")))
                .unwrap_or_else(|| panic!("no row for {name}:\n{text}"))
                .to_string()
        };
        assert!(
            row("hot").contains("| held | yes | 100.0 (1.00) |"),
            "{text}"
        );
        assert!(
            row("cold").contains("| held | no | 100.0 (1.00) |"),
            "{text}"
        );
        assert!(
            row("unasked").contains("| held | - | 100.0 (1.00) |"),
            "{text}"
        );
        assert!(
            text.contains("\nWhat `run` was timed with, as cig says of its home:\n\n- `run`: timed with native code of its own (`hot`, `also`)\n- `run`: no compiler was asked: its runs kept no profile (`cold`)\n"),
            "{text}"
        );
        // Nothing asked of any program: no such list.
        let run = a_run(vec![with_users("p", about(100.0), about(100.0))]);
        let r = decide(&run, &Gaps::default());
        let text = render(&run, &r, &Gaps::default(), &[], false);
        assert!(!text.contains("What `run` was timed with"), "{text}");
    }

    #[test]
    fn a_side_within_five_percent_of_the_best_path_is_held() {
        let run = a_run(vec![with_users("p", about(104.0), about(100.0))]);
        let r = decide(&run, &Gaps::default());
        let l = r.line("p", "run").unwrap();
        assert_eq!(l.verdict, Verdict::Held);
        assert_eq!(l.best.as_ref().unwrap().0, "warmed");
        assert!((l.ratio.unwrap() - 1.04).abs() < 1e-9);
        assert_eq!(l.p, None, "the medians settled it");
        assert_eq!(r.line("p", "build").unwrap().verdict, Verdict::Held);
        assert!(r.failures(&run, &Gaps::default()).is_empty());
    }

    #[test]
    fn over_by_the_median_and_not_by_the_samples_is_not_significant_and_uses_its_row() {
        let mut run = a_run(vec![with_users("p", unconfirmed(), about(100.0))]);
        let r = decide(&run, &Gaps::default());
        let l = r.line("p", "run").unwrap();
        assert!(l.ratio.unwrap() > HELD);
        assert!(l.p.unwrap() >= ALPHA, "p {:?}", l.p);
        assert_eq!(l.verdict, Verdict::NotSignificant, "not held");
        assert!(r.failures(&run, &Gaps::default()).is_empty());
        let text = render(&run, &r, &Gaps::default(), &[], true);
        assert!(text.contains("| not significant |"), "{text}");
        assert!(
            text.contains("Not significant (over the limit by the median, and the samples do not say slower): `run` `p` 1.06 (p "),
            "{text}"
        );
        // A row that applies is used, test or no test: in a run of the
        // whole set it is not called no longer needed.
        run.whole = true;
        let g = gaps(RUN_ROW);
        let r = decide(&run, &g);
        assert_eq!(r.line("p", "run").unwrap().row, Some(0));
        assert_eq!(r.line("p", "run").unwrap().verdict, Verdict::NotSignificant);
        assert!(r.unneeded.is_empty(), "{:?}", r.unneeded);
    }

    #[test]
    fn with_too_few_samples_the_medians_decide_alone() {
        let side = timed(&[103.0, 106.0, 106.0]);
        let run = a_run(vec![with_users("p", side, about(100.0))]);
        let l = decide(&run, &Gaps::default()).line("p", "run").cloned();
        let l = l.unwrap();
        assert_eq!(l.p, None);
        assert_eq!(l.verdict, Verdict::Unexplained);
    }

    #[test]
    fn a_gap_a_row_covers_is_known_and_said_with_its_cause() {
        let run = a_run(vec![with_users("p", about(200.0), about(100.0))]);
        let g = gaps(RUN_ROW);
        let r = decide(&run, &g);
        let l = r.line("p", "run").unwrap();
        assert_eq!(l.verdict, Verdict::Known);
        assert_eq!(l.row, Some(0));
        assert!(r.failures(&run, &g).is_empty());
        let text = render(&run, &r, &g, &[], true);
        assert!(
            text.contains(
                "nothing warms a script by itself yet (#339): `run` `p` 2.00 of 2.5 (known)"
            ),
            "{text}"
        );
        assert!(text.contains("the auto gate passes"), "{text}");
    }

    #[test]
    fn a_gap_past_its_rows_most_is_over_and_fails() {
        let run = a_run(vec![with_users("p", about(300.0), about(100.0))]);
        let g = gaps(RUN_ROW);
        let r = decide(&run, &g);
        let l = r.line("p", "run").unwrap();
        assert_eq!(l.verdict, Verdict::Over);
        assert!(l.p.unwrap() < ALPHA);
        let f = r.failures(&run, &g);
        assert_eq!(f.len(), 1, "{f:?}");
        assert_eq!(
            f[0],
            "p (run) takes 3.00 times the best path (warmed), past the 2.5 its row allows: run 300.0 ms, warmed 100.0 ms; the ratio moves when either side does. Its row's cause: nothing warms a script by itself yet (#339)"
        );
        assert!(render(&run, &r, &g, &[], false).contains("the auto gate FAILS"));
    }

    #[test]
    fn a_gap_past_its_rows_most_by_the_median_alone_is_still_known() {
        // 2.55 of the best by the medians, most 2.5: three of seven samples
        // are under the best's times 2.5, so the test does not find it over.
        let side = timed(&[240.0, 241.0, 242.0, 255.0, 255.0, 256.0, 256.0]);
        let run = a_run(vec![with_users("p", side, about(100.0))]);
        let g = gaps(RUN_ROW);
        let l = decide(&run, &g).line("p", "run").cloned().unwrap();
        assert!(l.ratio.unwrap() > 2.5);
        assert_eq!(l.verdict, Verdict::Known);
    }

    /// What `cig run` starts later is no program's own: it's taken off where a
    /// `run` is held to a compiled program. Without it 5.4 ms beside 5 would be
    /// a gap, and with it 5.8 still is one.
    #[test]
    fn a_later_start_is_taken_off_beside_a_compiled_program() {
        let g = gaps(START_ROW);
        let held = short(about(5.4), 5.4);
        assert!((held.later() - 0.3).abs() < 1e-9, "{}", held.later());
        assert_eq!(verdict_of(&held, &g, "p", "run"), Verdict::Held);
        let line = decide(&held, &g).line("p", "run").unwrap().clone();
        assert!((line.ratio.unwrap() - 1.02).abs() < 1e-6, "{line:?}");
        let alone = Run {
            start: None,
            ..held
        };
        assert_eq!(verdict_of(&alone, &g, "p", "run"), Verdict::Unexplained);
        let slow = short(about(5.8), 5.8);
        assert_eq!(verdict_of(&slow, &g, "p", "run"), Verdict::Unexplained);
        let why = &decide(&slow, &g).failures(&slow, &g)[0];
        assert!(why.contains("takes 1.10 times"), "{why}");
        assert!(
            why.contains("0.3 of it `cig run`'s later start, taken off"),
            "{why}"
        );
    }

    /// The other paths are `cig run` as well: beside them nothing is taken off.
    #[test]
    fn a_later_start_is_not_taken_off_beside_a_path_that_starts_as_late() {
        let run = short(about(4.4), 4.0);
        let line = decide(&run, &gaps(START_ROW))
            .line("p", "run")
            .unwrap()
            .clone();
        assert_eq!(
            (line.later, line.verdict),
            (0.0, Verdict::Unexplained),
            "4.4 beside 4.0"
        );
    }

    /// Where the program that shows the start is one of the run's, its own line is the
    /// one that holds the start: nothing is taken off there, and there's one line of it.
    #[test]
    fn the_program_that_shows_the_start_has_nothing_taken_off() {
        let mut run = short(about(5.0), 5.0);
        let start = run.start.clone().expect("a start");
        run.programs.push(start);
        let report = decide(&run, &gaps(START_ROW));
        let of_it = |l: &&Line| (l.program.as_str(), l.side.as_str()) == (START, "run");
        let lines: Vec<&Line> = report.lines.iter().filter(of_it).collect();
        assert_eq!(lines.len(), 1);
        assert_eq!((lines[0].later, &lines[0].verdict), (0.0, &Verdict::Known));
        assert!((lines[0].ratio.unwrap() - 1.25).abs() < 1e-6);
    }

    /// The start is held on a line of its own, by a row like any other gap's: it
    /// can't grow unseen behind what is taken off for it. One that is no later
    /// takes nothing off, and gives nothing.
    #[test]
    fn the_start_itself_is_held() {
        let run = short(about(5.0), 5.0);
        assert_eq!(
            verdict_of(&run, &gaps(""), START, "run"),
            Verdict::Unexplained
        );
        assert_eq!(
            verdict_of(&run, &gaps(START_ROW), START, "run"),
            Verdict::Known
        );
        let grown = Run {
            start: Some(program(
                START,
                &[("compiled", about(1.2)), ("run", about(1.9))],
            )),
            ..run.clone()
        };
        assert_eq!(
            verdict_of(&grown, &gaps(START_ROW), START, "run"),
            Verdict::Over
        );
        let sooner = Run {
            start: Some(program(
                START,
                &[("compiled", about(1.2)), ("run", about(1.0))],
            )),
            ..run.clone()
        };
        assert_eq!(sooner.later(), 0.0);
        assert_eq!(verdict_of(&sooner, &gaps(""), START, "run"), Verdict::Held);
        let text = render(
            &run,
            &decide(&run, &gaps(START_ROW)),
            &gaps(START_ROW),
            &[],
            true,
        );
        assert!(
            text.contains("`cig run` starts 0.30 ms later than a compiled program (`loop`: 1.50 ms and 1.20, known)"),
            "{text}"
        );
    }

    #[test]
    fn a_gap_with_no_row_is_unexplained_and_fails() {
        let run = a_run(vec![with_users("p", about(100.0), about(200.0))]);
        // The row is for `run`: it does not cover `build`.
        let g = gaps(RUN_ROW);
        let r = decide(&run, &g);
        assert_eq!(r.line("p", "run").unwrap().verdict, Verdict::Held);
        assert_eq!(r.line("p", "build").unwrap().verdict, Verdict::Unexplained);
        let f = r.failures(&run, &g);
        assert_eq!(
            f,
            ["p (build) takes 2.00 times the best path (warmed), and no row of the known gaps says why: build 200.0 ms, warmed 100.0 ms; the ratio moves when either side does"]
        );
    }

    #[test]
    fn a_failing_line_says_what_both_sides_were_in_the_run_before() {
        // The side did not move; the path it is held to got faster.
        let mut run = a_run(vec![with_users("p", about(300.0), about(100.0))]);
        run.before = vec![
            Before {
                program: "p".into(),
                side: "run".into(),
                ms: 299.0,
            },
            Before {
                program: "p".into(),
                side: "warmed".into(),
                ms: 180.0,
            },
            Before {
                program: "q".into(),
                side: "run".into(),
                ms: 1.0,
            },
        ];
        let f = decide(&run, &Gaps::default()).failures(&run, &Gaps::default());
        assert!(
            f[0].ends_with(": run 300.0 ms (299.0 in the run before), warmed 100.0 ms (180.0 in the run before); the ratio moves when either side does"),
            "{f:?}"
        );
        // A side the run before did not have is given as it is.
        run.before.remove(1);
        let f = decide(&run, &Gaps::default()).failures(&run, &Gaps::default());
        assert!(
            f[0].contains("run 300.0 ms (299.0 in the run before), warmed 100.0 ms;"),
            "{f:?}"
        );
    }

    #[test]
    fn noise_excuses_a_gap_only_where_the_samples_overlap() {
        let none = Gaps::default();
        // Noisy, and every sample is at least 1.48 times the best's
        // slowest: noise cannot be what put it over. It fails.
        let run = a_run(vec![with_users("p", noisy_and_apart(), about(100.0))]);
        let r = decide(&run, &none);
        let l = r.line("p", "run").unwrap();
        assert!(l.noisy);
        assert_eq!(l.verdict, Verdict::Unexplained);
        assert_eq!(r.failures(&run, &none).len(), 1);
        // Noisy, a gap by the test, and one sample at 1.04: excused.
        let run = a_run(vec![with_users("p", noisy_and_overlapping(), about(100.0))]);
        let r = decide(&run, &none);
        let l = r.line("p", "run").unwrap();
        assert!(l.noisy && l.p.unwrap() < ALPHA, "{l:?}");
        assert_eq!(l.verdict, Verdict::Noisy);
        assert!(r.failures(&run, &none).is_empty());
        let text = render(&run, &r, &none, &[], true);
        assert!(
            text.contains("Noisy, not gated (1 of 2 judged lines"),
            "{text}"
        );
        assert!(
            text.contains("overlap what they are held to): `run` `p` 1.58."),
            "{text}"
        );
        // The same samples, quiet: a gap is a gap.
        let mut quiet = run.clone();
        if let Timing::Timed { cv, .. } = &mut quiet.programs[0].sides[3].1 {
            *cv = 0.01;
        }
        assert_eq!(verdict_of(&quiet, &none, "p", "run"), Verdict::Unexplained);
        // Past a row's `most`, the overlap is asked at `most`: 104 is under
        // 1.2 times 101, so it is excused; at 1.02 times it is not.
        let g = gaps(&RUN_ROW.replace("2.5", "1.2"));
        assert_eq!(verdict_of(&run, &g, "p", "run"), Verdict::Noisy);
        let apart = a_run(vec![with_users("p", noisy_and_apart(), about(100.0))]);
        assert_eq!(verdict_of(&apart, &g, "p", "run"), Verdict::Over);
        // A noisy best path excuses a quiet side that its slowest sample but
        // one reaches (129 times 1.05 against 133.65), and no other.
        let held_to = |best: &[f64]| {
            let mut p = with_users("p", about(135.0), about(300.0));
            p.sides[1].1 = timed(best);
            a_run(vec![p])
        };
        let run = held_to(&[70.0, 130.0, 100.0, 95.0, 105.0, 129.0, 75.0, 85.0, 90.0]);
        assert_eq!(verdict_of(&run, &none, "p", "run"), Verdict::Noisy);
        assert_eq!(verdict_of(&run, &none, "p", "build"), Verdict::Unexplained);
        // One slow run of the best path excuses nothing, however slow.
        let run = held_to(&[70.0, 1300.0, 100.0, 95.0, 105.0, 120.0, 75.0, 85.0, 90.0]);
        assert_eq!(verdict_of(&run, &none, "p", "run"), Verdict::Unexplained);
        assert_eq!(verdict_of(&run, &none, "p", "build"), Verdict::Unexplained);
    }

    #[test]
    fn a_run_that_noise_decided_says_it_decided_nothing() {
        let none = Gaps::default();
        // Both lines excused: more than half.
        let run = a_run(vec![with_users(
            "p",
            noisy_and_overlapping(),
            noisy_and_overlapping(),
        )]);
        let r = decide(&run, &none);
        assert_eq!(r.excused(), (2, 2));
        assert!(r.undecided());
        assert!(r.failures(&run, &none).is_empty());
        let text = render(&run, &r, &none, &[], false);
        assert!(
            text.contains("the auto gate DECIDED NOTHING: noise excused 2 of the 2 judged lines"),
            "{text}"
        );
        assert!(!text.contains("the auto gate passes"), "{text}");
        assert_eq!(r.json(&run, &none)["undecided"], true);
        // One of two is not more than half.
        let run = a_run(vec![with_users("p", noisy_and_overlapping(), about(100.0))]);
        let r = decide(&run, &none);
        assert_eq!(r.excused(), (2, 1));
        assert!(!r.undecided());
        assert!(render(&run, &r, &none, &[], false).contains("the auto gate passes"));
        // A failure is a failure, whatever the noise.
        let run = a_run(vec![
            with_users("p", noisy_and_overlapping(), noisy_and_overlapping()),
            with_users("q", noisy_and_overlapping(), about(300.0)),
        ]);
        let r = decide(&run, &none);
        assert!(r.undecided());
        assert!(render(&run, &r, &none, &[], false).contains("the auto gate FAILS"));
    }

    #[test]
    fn an_absent_path_is_passed_over_and_an_absent_user_side_fails() {
        // `warmed` cannot be had: the best is `compiled`, at 110 ms.
        let mut p = with_users("p", about(112.0), Timing::Absent("the build failed".into()));
        p.sides[1].1 = Timing::Absent("this cig has no `cherry` command".into());
        let run = a_run(vec![p]);
        let r = decide(&run, &Gaps::default());
        let l = r.line("p", "run").unwrap();
        assert_eq!(l.best, Some(("compiled".to_string(), 110.0)));
        assert_eq!(l.verdict, Verdict::Held);
        assert_eq!(
            r.line("p", "build").unwrap().verdict,
            Verdict::Absent("the build failed".into())
        );
        assert_eq!(
            r.failures(&run, &Gaps::default()),
            vec!["p (build) was not timed: the build failed".to_string()]
        );
        // An absent line is not a judged one.
        assert_eq!(r.excused(), (1, 0));
        // `warmed` and `build` were timed on no program: the means are over
        // the three sides the run has.
        let (n, means) = r.geomeans.clone().unwrap();
        assert_eq!(n, 1);
        let sides: Vec<&str> = means.iter().map(|m| m.0).collect();
        assert_eq!(sides, ["bytecode", "compiled", "run"]);
        let text = render(&run, &r, &Gaps::default(), &[], true);
        assert!(text.contains("| `p` | 120.0 (1.09) | absent | 110.0 (1.00) | compiled | 112.0 (1.02) | held | - | absent | - | ABSENT |"), "{text}");
        assert!(
            text.contains("- `warmed`: this cig has no `cherry` command (`p`)"),
            "{text}"
        );
        assert!(
            text.contains("over the 1 program every side this run counted has: bytecode 1.09, compiled 1.00, run 1.02."),
            "{text}"
        );
    }

    #[test]
    fn with_no_path_timed_a_user_side_fails() {
        let p = program(
            "p",
            &[
                ("bytecode", Timing::Absent("x".into())),
                ("run", about(10.0)),
                ("build", about(10.0)),
            ],
        );
        let run = a_run(vec![p]);
        let r = decide(&run, &Gaps::default());
        assert!(
            r.geomeans.is_none(),
            "there is no best path to take a ratio to"
        );
        assert_eq!(r.line("p", "run").unwrap().verdict, Verdict::NoPath);
        assert_eq!(r.failures(&run, &Gaps::default()).len(), 2);
    }

    #[test]
    fn warmed_with_nothing_to_warm_is_shown_and_is_no_path() {
        // `warmed` is the fastest of the three, and there was nothing to
        // warm: it is `cig run` again, so `run` is held to `compiled`.
        let mut p = with_users("p", about(112.0), about(111.0));
        p.sides[1].1 = about(90.0);
        p.no_path = vec![("warmed".into(), "nothing to warm".into())];
        p.stage = Some("b".into());
        let run = a_run(vec![p]);
        let r = decide(&run, &Gaps::default());
        assert_eq!(run.programs[0].best(), Some(("compiled", 110.0)));
        let l = r.line("p", "run").unwrap();
        assert_eq!(l.best, Some(("compiled".to_string(), 110.0)));
        assert_eq!(l.verdict, Verdict::Held);
        let text = render(&run, &r, &Gaps::default(), &[], true);
        assert!(text.contains("| `p` | 120.0 (1.09) | 90.0 (no path) | 110.0 (1.00) | compiled | 112.0 (1.02) | held | - | 111.0 (1.01) | b | held |"), "{text}");
        assert!(
            text.contains("Timed, and no path:\n\n- `warmed`: nothing to warm (`p`)"),
            "{text}"
        );
        // It is in no mean either.
        let sides: Vec<&str> = r.geomeans.unwrap().1.iter().map(|m| m.0).collect();
        assert_eq!(sides, ["bytecode", "compiled", "run", "build"]);
    }

    #[test]
    fn a_build_on_another_cig_is_shown_and_not_judged() {
        // Three times the best path, and on another cig: no verdict, no
        // failure, no row used.
        let mut p = with_users("p", about(100.0), about(300.0));
        p.not_judged = vec![(
            "build".into(),
            "its runtime is cig 1.25.0, sha256 423d, and the paths ran on sha256 f119".into(),
        )];
        let mut run = a_run(vec![p]);
        run.whole = true;
        let g = gaps("[[gap]]\nside = \"build\"\nprogram = \"p\"\ncause = \"c\"\nmost = 4\n");
        let r = decide(&run, &g);
        let l = r.line("p", "build").unwrap();
        assert!(matches!(l.verdict, Verdict::NotJudged(_)), "{l:?}");
        assert_eq!(l.ratio, None);
        assert_eq!(l.row, None);
        assert!(r.failures(&run, &g).is_empty());
        assert_eq!(r.excused(), (1, 0), "only `run` was judged");
        assert_eq!(r.unneeded, vec![0]);
        let text = render(&run, &r, &g, &[], true);
        assert!(
            text.contains("| 300.0 (not judged) | - | not judged |"),
            "{text}"
        );
        assert!(
            text.contains("Timed, and not judged:\n\n- `build`: its runtime is cig 1.25.0, sha256 423d, and the paths ran on sha256 f119 (`p`)"),
            "{text}"
        );
        assert_eq!(r.json(&run, &g)["lines"][1]["verdict"], "not judged");
    }

    #[test]
    fn a_row_that_covered_nothing_in_a_whole_run_is_said_and_fails_nothing() {
        let text = format!(
            "{RUN_ROW}\n[[gap]]\nside = \"build\"\nprogram = \"*\"\ncause = \"stage a\"\nmost = 3\ncig = \"release\"\n"
        );
        let g = gaps(&text);
        let mut run = a_run(vec![with_users("p", about(100.0), about(100.0))]);
        // Part of the set: nothing is said of a row.
        assert!(decide(&run, &g).unneeded.is_empty());
        // The whole set: the `run` row covered nothing; the `build` row is
        // for the released cig and this run is main's, so it is not asked.
        run.whole = true;
        let r = decide(&run, &g);
        assert_eq!(r.unneeded, vec![0]);
        assert!(r.failures(&run, &g).is_empty());
        let said = render(&run, &r, &g, &[], false);
        assert!(
            said.contains("no longer needed: the row for `run` on `p` covered nothing"),
            "{said}"
        );
        // A row that covered a gap is needed.
        run.programs = vec![with_users("p", about(200.0), about(100.0))];
        assert!(decide(&run, &g).unneeded.is_empty());
        // A `first` row is asked only of a program the run ran once: the
        // three shortest of the pull request's subset are not the three
        // shortest of the whole set.
        let first_row = "[[gap]]\nside = \"first\"\nprogram = \"p\"\ncause = \"c\"\nmost = 2\n";
        let g = gaps(first_row);
        run.first = vec![program(
            "q",
            &[(FIRST, about(100.0)), (FIRST_VM, about(100.0))],
        )];
        assert!(decide(&run, &g).unneeded.is_empty(), "p was not run once");
        run.first[0].name = "p".into();
        assert_eq!(decide(&run, &g).unneeded, vec![0], "p was, and was held");
    }

    #[test]
    fn a_row_wider_than_one_and_a_half_times_what_it_covered_is_said() {
        let run = a_run(vec![with_users("p", about(200.0), about(100.0))]);
        // 2.00 times 1.5 is 3.0: a `most` of 3.5 is wider than needed.
        let g = gaps(&RUN_ROW.replace("2.5", "3.5"));
        let r = decide(&run, &g);
        assert_eq!(r.line("p", "run").unwrap().verdict, Verdict::Known);
        assert_eq!(r.wider.len(), 1);
        assert_eq!(r.wider[0].0, 0);
        assert!((r.wider[0].1 - 2.0).abs() < 1e-9);
        assert!(r.failures(&run, &g).is_empty());
        let text = render(&run, &r, &g, &[], false);
        assert!(
            text.contains("wider than needed: the row for `run` on `p` allows 3.5 and the widest it covered is 2.00"),
            "{text}"
        );
        // 2.5 is not, and a row that covered nothing has no widest.
        assert!(decide(&run, &gaps(RUN_ROW)).wider.is_empty());
        let held = a_run(vec![with_users("p", about(100.0), about(100.0))]);
        assert!(decide(&held, &g).wider.is_empty());
    }

    #[test]
    fn a_programs_own_row_wins_over_the_row_for_every_program() {
        let g = gaps(
            "[[gap]]\nside = \"run\"\nprogram = \"*\"\ncause = \"every\"\nmost = 1.5\n\n\
             [[gap]]\nside = \"run\"\nprogram = \"p\"\ncause = \"its own\"\nmost = 4\n\n\
             [[gap]]\nside = \"run\"\nprogram = \"*\"\ncause = \"arm\"\nmost = 9\narch = \"aarch64\"\n",
        );
        let run = a_run(vec![
            with_users("p", about(300.0), about(100.0)),
            with_users("q", about(300.0), about(100.0)),
        ]);
        let r = decide(&run, &g);
        assert_eq!(r.line("p", "run").unwrap().row, Some(1));
        assert_eq!(r.line("p", "run").unwrap().verdict, Verdict::Known);
        assert_eq!(r.line("q", "run").unwrap().row, Some(0));
        assert_eq!(r.line("q", "run").unwrap().verdict, Verdict::Over);
        // On aarch64 the row that names the machine is narrower than `*`.
        let mut arm = run.clone();
        arm.arch = "aarch64".into();
        let r = decide(&arm, &g);
        assert_eq!(r.line("q", "run").unwrap().row, Some(2));
        assert_eq!(r.line("q", "run").unwrap().verdict, Verdict::Known);
    }

    #[test]
    fn a_row_that_names_another_version_or_stage_covers_nothing_and_fails() {
        let row = "[[gap]]\nside = \"build\"\nprogram = \"p\"\ncig = \"release\"\nversion = \"1.25.0\"\nstage = \"b\"\ncause = \"the release runs no stage c\"\nmost = 4\n";
        let g = gaps(row);
        let mut p = with_users("p", about(100.0), about(300.0));
        p.stage = Some("b".into());
        let mut run = a_run(vec![p]);
        run.cig = "release".into();
        // The version and the stage it names: the gap is known.
        let r = decide(&run, &g);
        assert_eq!(r.line("p", "build").unwrap().verdict, Verdict::Known);
        assert!(r.stale.is_empty());
        // The pin moves: the row covers nothing and is itself a failure.
        run.version = "1.26.0".into();
        let r = decide(&run, &g);
        assert_eq!(r.line("p", "build").unwrap().verdict, Verdict::Unexplained);
        assert_eq!(r.line("p", "build").unwrap().row, None);
        assert_eq!(r.stale.len(), 1);
        let f = r.failures(&run, &g);
        assert_eq!(f.len(), 2, "{f:?}");
        assert_eq!(
            f[1],
            "the row for `build` on `p`, cig release is no longer true of this run: it names cig 1.25.0, and this run's cig is 1.26.0. Look at its cause again, then change the row or remove it"
        );
        // With the gap gone the row is still an error, and is not called
        // no longer needed.
        run.whole = true;
        run.programs[0].sides[4].1 = about(100.0);
        let r = decide(&run, &g);
        assert_eq!(r.line("p", "build").unwrap().verdict, Verdict::Held);
        assert_eq!(r.failures(&run, &g).len(), 1);
        assert!(r.unneeded.is_empty());
        assert_eq!(
            r.json(&run, &g)["no_longer_true"][0]["row"],
            "`build` on `p`, cig release"
        );
        // The stage: the build now makes stage c of this program.
        run.version = "1.25.0".into();
        run.programs[0].stage = Some("c".into());
        run.programs[0].sides[4].1 = about(300.0);
        let r = decide(&run, &g);
        assert_eq!(r.line("p", "build").unwrap().verdict, Verdict::Unexplained);
        assert_eq!(
            r.stale,
            vec![(
                0,
                "it names stage b, and the build made a stage c program".to_string()
            )]
        );
        // A row for every program is asked its stage where a gap asks for it.
        let every = gaps(&row.replace("\"p\"", "\"*\""));
        let r = decide(&run, &every);
        assert_eq!(r.line("p", "build").unwrap().verdict, Verdict::Unexplained);
        assert_eq!(r.stale.len(), 1);
        // On main the row does not apply, and says nothing.
        run.cig = "main".into();
        run.version = "9.9.9".into();
        let r = decide(&run, &g);
        assert!(r.stale.is_empty());
        assert_eq!(r.failures(&run, &g).len(), 1, "the gap alone");
    }

    #[test]
    fn a_first_run_is_held_to_the_vms_at_three_percent() {
        let once = |first: f64| program("p", &[(FIRST, about(first)), (FIRST_VM, about(100.0))]);
        let mut run = a_run(Vec::new());
        run.first = vec![once(102.0)];
        let r = decide(&run, &Gaps::default());
        assert_eq!(r.line("p", FIRST).unwrap().verdict, Verdict::Held);
        assert_eq!(
            r.line("p", FIRST).unwrap().best.as_ref().unwrap().0,
            FIRST_VM
        );
        // 1.046 would be held at 1.05; a first run is held at 1.03.
        run.first = vec![once(104.6)];
        let r = decide(&run, &Gaps::default());
        assert_eq!(r.line("p", FIRST).unwrap().verdict, Verdict::Unexplained);
        assert_eq!(
            r.failures(&run, &Gaps::default()),
            ["p (first) takes 1.05 times first-vm, and no row of the known gaps says why: first 104.6 ms, first-vm 100.0 ms; the ratio moves when either side does"]
        );
        let g = gaps("[[gap]]\nside = \"first\"\nprogram = \"p\"\ncause = \"c\"\nmost = 1.2\n");
        assert_eq!(verdict_of(&run, &g, "p", FIRST), Verdict::Known);
    }

    #[test]
    fn the_geometric_means_are_over_the_programs_every_side_has() {
        let mut half = with_users("q", about(100.0), about(100.0));
        half.sides[2].1 = Timing::Absent("no stage c".into());
        let run = a_run(vec![
            with_users("p", about(200.0), about(400.0)),
            with_users("r", about(100.0), about(100.0)),
            half,
        ]);
        let r = decide(&run, &Gaps::default());
        let (n, means) = r.geomeans.clone().unwrap();
        assert_eq!(n, 2);
        let of = |s: &str| means.iter().find(|(n, _)| *n == s).unwrap().1;
        assert!((of("warmed") - 1.0).abs() < 1e-9);
        assert!((of("bytecode") - 1.2).abs() < 1e-9);
        assert!((of("run") - 2f64.sqrt()).abs() < 1e-9);
        assert!((of("build") - 2.0).abs() < 1e-9);
        let text = render(&run, &r, &Gaps::default(), &["settle: 3".into()], false);
        assert!(text.contains("over the 2 programs every side has: bytecode 1.20, warmed 1.00, compiled 1.10, run 1.41, build 2.00."), "{text}");
        assert!(text.contains("Conditions:\n\n- settle: 3\n"), "{text}");
        assert!(
            text.starts_with("cigcompile bench --auto, cig 1.25.0 (main), x86_64\n"),
            "{text}"
        );
    }

    #[test]
    fn the_json_carries_each_decision() {
        let run = a_run(vec![with_users("p", about(200.0), about(100.0))]);
        let g = gaps(RUN_ROW);
        let v = decide(&run, &g).json(&run, &g);
        let l = &v["lines"][0];
        assert_eq!(l["program"], "p");
        assert_eq!(l["side"], "run");
        assert_eq!(l["verdict"], "known");
        assert_eq!(l["held_to"], "warmed");
        assert_eq!(l["most"], 2.5);
        assert_eq!(v["lines"][1]["verdict"], "held");
        assert_eq!(v["judged"], 2);
        assert_eq!(v["excused_by_noise"], 0);
        assert_eq!(v["undecided"], false);
        assert_eq!(v["failures"].as_array().unwrap().len(), 0);
    }

    #[test]
    fn the_file_is_read_strictly() {
        let err = |text: &str| Gaps::parse(text).expect_err("an error");
        let row = |more: &str| format!("{RUN_ROW}{more}");
        assert_eq!(gaps("").rows.len(), 0);
        assert_eq!(gaps("# nothing is known\n").rows.len(), 0);
        let one = gaps(&row(
            "arch = \"aarch64\"\ncig = \"release\"\nversion = \"1.25.0\"\n",
        ));
        assert_eq!(one.rows[0].most, 2.5);
        assert_eq!(one.rows[0].arch.as_deref(), Some("aarch64"));
        assert_eq!(one.rows[0].cig.as_deref(), Some("release"));
        assert_eq!(one.rows[0].version.as_deref(), Some("1.25.0"));
        assert_eq!(one.rows[0].stage, None);
        // A whole number is a number.
        assert_eq!(gaps(&RUN_ROW.replace("2.5", "3")).rows[0].most, 3.0);

        assert!(err("[[gap]\n").starts_with("not TOML: "));
        assert_eq!(
            err("gaps = 1\n"),
            "unknown key `gaps` (the file holds `[[gap]]` rows)"
        );
        assert_eq!(err("gap = 1\n"), "`gap` is not a list of `[[gap]]` rows");
        assert_eq!(
            err(&row("because = \"x\"\n")),
            "row 1: unknown key `because` (a row has side, program, cause, most, arch, cig, version, stage)"
        );
        for key in ["side", "program", "cause", "most"] {
            let without: String = RUN_ROW
                .lines()
                .filter(|l| !l.starts_with(key))
                .map(|l| format!("{l}\n"))
                .collect();
            assert_eq!(err(&without), format!("row 1: no `{key}`"));
        }
        assert_eq!(
            err(&RUN_ROW.replace("\"run\"", "\"warmed\"")),
            "row 1: `side` is `warmed`, not one of run, build, first"
        );
        assert_eq!(
            err(&RUN_ROW.replace("\"p\"", "\"\"")),
            "row 1: `program` is not a string with text in it"
        );
        assert_eq!(
            err(&RUN_ROW.replace("\"p\"", "7")),
            "row 1: `program` is not a string with text in it"
        );
        assert!(
            err(&RUN_ROW.replace("2.5", "1.04")).starts_with("row 1: `most` is 1.04, under 1.05")
        );
        assert_eq!(gaps(&RUN_ROW.replace("2.5", "1.05")).rows[0].most, 1.05);
        assert_eq!(
            err(&RUN_ROW.replace("2.5", "\"2.5\"")),
            "row 1: `most` is not a number"
        );
        assert_eq!(
            err(&RUN_ROW.replace("2.5", "nan")),
            "row 1: `most` is not a number"
        );
        assert_eq!(
            err(&row("arch = \"riscv64\"\n")),
            "row 1: `arch` is `riscv64`, not one of x86_64, aarch64"
        );
        assert_eq!(
            err(&row("cig = \"1.25.0\"\n")),
            "row 1: `cig` is `1.25.0`, not one of main, release"
        );
        for not_a_version in ["1.25", "v1.25.0", "1.25.x", "release"] {
            assert_eq!(
                err(&row(&format!("version = \"{not_a_version}\"\n"))),
                format!("row 1: `version` is `{not_a_version}`, not a cig version such as 1.25.0")
            );
        }
        // A stage is one of three, and only a `build` row has one.
        let build = RUN_ROW.replace("\"run\"", "\"build\"");
        assert_eq!(
            gaps(&format!("{build}stage = \"c\"\n")).rows[0]
                .stage
                .as_deref(),
            Some("c")
        );
        assert_eq!(
            err(&format!("{build}stage = \"d\"\n")),
            "row 1: `stage` is `d`, not one of a, b, c"
        );
        assert_eq!(
            err(&row("stage = \"b\"\n")),
            "row 1: `stage` is the stage a build made, and the row is `run`'s"
        );
        // The same side, program, machine and cig twice, whatever else differs.
        assert_eq!(
            err(&format!("{RUN_ROW}\n{}", RUN_ROW.replace("2.5", "4"))),
            "row 2 is row 1 again (`run` on `p`)"
        );
        // The same program for another cig is another row.
        assert_eq!(
            gaps(&format!("{RUN_ROW}\n{}", row("cig = \"release\"\n")))
                .rows
                .len(),
            2
        );
    }
}
