// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2
//! The benchmark gates (#30): what `cigcompile bench --against` and
//! `bench --trend` decide, apart from running anything.
//!
//! - **Regression** (a pull request against `main`): a benchmark fails when
//!   its median is more than 5% slower and the difference is real, and the
//!   set fails when the geometric mean of the ratios is more than 2% slower
//!   and real. "Real" is a one-sided Mann-Whitney test at 5% over the raw
//!   samples of both sides; the CI job interleaves `main`'s and the pull
//!   request's runs round by round and pools them, so a machine that drifts
//!   drifts under both. A benchmark that is noisy on either side (CV over
//!   5%) is reported and never gated: a gate that trips on noise is
//!   ignored.
//!   **A row that does no more work is not slower.** Where both sides have
//!   counted what a program executes (`bench --count`), one over the limit
//!   that executes no more is said and not gated, up to twice the limit. A
//!   change anywhere in a binary moves the code behind it, and the same
//!   instructions then take up to 6% more or less time by where they lie:
//!   `closures`, `words`, `csv` and a script of one line each failed a pull
//!   request that changed nothing they run (#161).
//! - **Memory:** what a benchmark held of its own (its peak with
//!   transparent huge pages off, less the pages of files it had mapped,
//!   where both sides have that reading; what it touched, files' pages
//!   and all, where one does not; its peak resident set where one has
//!   neither), and what it asked of the allocator where both sides counted
//!   that (`bench --alloc`): how many allocations, and the most bytes it
//!   had at one time. Each more than 10% over `main`'s. A resident set
//!   read under 2 MiB pages moves by whole pages with where a program's
//!   blocks happen to land, so it is shown and not held to: on one
//!   runtime the same script read 13.7 MB interpreted and 18.2 MB
//!   compiled, and touched 6.8 and 6.6. What a program touched is shown
//!   and not held to either, where its own memory can be read: most of a
//!   small program's peak is pages of its own file, and the kernel maps
//!   them by how the file lies in the page cache, so the same compiled
//!   hello peaked at 12.8 MB as it was built and at 6.0 MB written again
//!   4 KiB at a time, with 0.5 MB of its own both times; a runtime with
//!   0.6 MB more code read 1.7 MB more on every row and held nothing
//!   more. **A difference has to show in
//!   every round:** where several result files are pooled for a side,
//!   the pull request's lowest reading is held against `main`'s highest.
//!   On the hosted runner a reading can move by 4 MB between two runs of
//!   one binary on one script (13.6 and 17.6 MB, where thirty runs on the
//!   test machine stay within 0.5 MB): with each side's highest reading
//!   compared, one such run failed a row whose two sides were the same
//!   runtime and the same script. The rounds should lie in folders whose
//!   names differ in length, for both sides alike: a program's own path is
//!   among its first blocks, and where the later ones come to lie hangs on
//!   that. `json` held 12.9 MiB at six lengths of eight and 14.7 at the
//!   others, and nine allocations fewer at its start turned that around.
//!   What a program asked for moves with none of this, so that is what
//!   finds a program that keeps more.
//! - **Trend** (nightly): the set's geometric mean slower than the night
//!   before, by more than 0.5%, five nights in a row.
//!
//! Both sides are `bench --json` files. Nothing here runs a program.

use std::path::{Path, PathBuf};

/// A row slower than this fraction of its baseline is a regression.
pub const ROW_LIMIT: f64 = 0.05;
/// A row that executes no more instructions than this fraction over its
/// baseline's does the same work. Two counts of one program differ by 1%:
/// where its hash maps put things is drawn at each start.
pub const WORK_LIMIT: f64 = 0.02;
/// How much slower a row may be by no more work, in times [`ROW_LIMIT`].
pub const SAME_WORK_LIMITS: f64 = 2.0;
/// The set's geometric mean slower than this is a regression.
pub const GEOMEAN_LIMIT: f64 = 0.02;
/// Peak memory or allocations over this fraction is a regression.
pub const MEMORY_LIMIT: f64 = 0.10;
/// A peak-memory difference under this many bytes is not a leak.
pub const MEMORY_FLOOR_BYTES: u64 = 1 << 20;
/// An allocation-count difference under this is not a leak.
pub const ALLOC_FLOOR: u64 = 1000;
/// A difference in the most bytes a program asked for under this is not a leak.
/// That is an exact count, so it is small.
pub const MOST_FLOOR_BYTES: u64 = 64 << 10;
/// The significance of the Mann-Whitney test (one-sided).
pub const ALPHA: f64 = 0.05;
/// Fewer samples than this on a side and the test is not run: the medians
/// decide alone, and the report says so.
pub const MIN_SAMPLES: usize = 5;
/// A coefficient of variation over this is noisy, and not gated.
pub const NOISY_CV: f64 = 0.05;
/// Nights in a row, each slower, that fail the trend.
pub const TREND_NIGHTS: usize = 5;
/// A night is slower than the one before when its geometric mean is over
/// this fraction up: under it is the same night.
pub const TREND_STEP: f64 = 0.005;

/// A memory reading of one side over the result files pooled for it:
/// the lowest and the highest. One file gives both the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Readings {
    pub lowest: u64,
    pub highest: u64,
}

impl Readings {
    pub fn one(bytes: u64) -> Readings {
        Readings {
            lowest: bytes,
            highest: bytes,
        }
    }

    /// The readings of two files of one side; a file without the reading
    /// leaves the other's as they are.
    fn join(a: Option<Readings>, b: Option<Readings>) -> Option<Readings> {
        match (a, b) {
            (Some(a), Some(b)) => Some(Readings {
                lowest: a.lowest.min(b.lowest),
                highest: a.highest.max(b.highest),
            }),
            (x, None) | (None, x) => x,
        }
    }

    /// The two figures the memory gate compares: the baseline's highest
    /// reading and the current side's lowest, so a difference counts only
    /// when it shows in every round.
    fn held(base: Option<Readings>, cur: Option<Readings>) -> Option<(u64, u64)> {
        base.zip(cur).map(|(b, c)| (b.highest, c.lowest))
    }
}

/// One side of one benchmark, as a `bench --json` file has it.
#[derive(Clone, Debug, Default)]
pub struct Point {
    pub median: f64,
    pub cv: f64,
    pub samples: Vec<f64>,
    pub rss: Option<Readings>,
    /// The peak with transparent huge pages off: what it touched.
    pub touched: Option<Readings>,
    /// That peak less the pages of files it had mapped: what it held of
    /// its own.
    pub own: Option<Readings>,
    pub allocs: Option<u64>,
    /// The most bytes it had from the allocator at one time (`bench --alloc`).
    pub most: Option<u64>,
    /// The instructions it executes (`bench --count`).
    pub work: Option<u64>,
}

impl Point {
    pub fn noisy(&self) -> bool {
        self.cv > NOISY_CV
    }
}

/// Every timed side in one or more result files, keyed `name (side)`.
/// Files that name the same side are pooled: the samples join, the median
/// and CV are those of the pool.
#[derive(Clone, Debug, Default)]
pub struct Results {
    pub points: Vec<(String, Point)>,
}

impl Results {
    pub fn get(&self, key: &str) -> Option<&Point> {
        self.points.iter().find(|(k, _)| k == key).map(|(_, p)| p)
    }

    /// Read result files and pool them.
    pub fn load(paths: &[PathBuf]) -> Result<Results, String> {
        let mut all = Results::default();
        for p in paths {
            let text = std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))?;
            let v: serde_json::Value = serde_json::from_str(text.trim())
                .map_err(|e| format!("{}: not bench --json output: {e}", p.display()))?;
            all.add(&v).map_err(|e| format!("{}: {e}", p.display()))?;
        }
        if all.points.is_empty() {
            return Err("no timed benchmark in the results".into());
        }
        Ok(all)
    }

    pub fn add(&mut self, v: &serde_json::Value) -> Result<(), String> {
        let programs = v["programs"]
            .as_array()
            .ok_or("no \"programs\" array: not bench --json output")?;
        for prog in programs {
            let name = prog["name"].as_str().unwrap_or_default();
            for side in ["interpreted", "compiled"] {
                let s = &prog[side];
                // A file of before both sides were counted has the interpreted one's beside them.
                let asked = match (&s["allocs"], side) {
                    (serde_json::Value::Null, "interpreted") => &prog["allocs"],
                    (asked, _) => asked,
                };
                let Some(median) = s["median_ms"].as_f64() else {
                    continue; // WRONG or absent: no time, never a row
                };
                let samples: Vec<f64> = s["samples_ms"]
                    .as_array()
                    .map(|a| a.iter().filter_map(|x| x.as_f64()).collect())
                    .unwrap_or_default();
                let point = Point {
                    median,
                    cv: s["cv"].as_f64().unwrap_or(0.0),
                    samples,
                    rss: s["rss_bytes"].as_u64().map(Readings::one),
                    touched: s["touched_bytes"].as_u64().map(Readings::one),
                    own: s["own_bytes"].as_u64().map(Readings::one),
                    allocs: asked["count"].as_u64(),
                    most: asked["most"].as_u64(),
                    work: s["instructions"].as_u64(),
                };
                let key = format!("{name} ({side})");
                match self.points.iter_mut().find(|(k, _)| *k == key) {
                    None => self.points.push((key, point)),
                    Some((_, old)) => pool(old, point),
                }
            }
        }
        Ok(())
    }
}

/// Add a second file's side to a first's.
fn pool(old: &mut Point, new: Point) {
    if old.samples.is_empty() || new.samples.is_empty() {
        // No raw samples to pool: keep the slower median, the safer side.
        let rss = Readings::join(old.rss, new.rss);
        let touched = Readings::join(old.touched, new.touched);
        let own = Readings::join(old.own, new.own);
        if new.median > old.median {
            *old = new;
        }
        old.rss = rss;
        old.touched = touched;
        old.own = own;
        return;
    }
    old.samples.extend(new.samples);
    let n = old.samples.len() as f64;
    let mean = old.samples.iter().sum::<f64>() / n;
    let var = old.samples.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / n;
    let mut v = old.samples.clone();
    v.sort_by(|a, b| a.total_cmp(b));
    old.median = v[((v.len() - 1) as f64 * 0.5).round() as usize];
    old.cv = if mean > 0.0 { var.sqrt() / mean } else { 0.0 };
    old.rss = Readings::join(old.rss, new.rss);
    old.touched = Readings::join(old.touched, new.touched);
    old.own = Readings::join(old.own, new.own);
    old.allocs = old.allocs.or(new.allocs);
    old.most = old.most.or(new.most);
    old.work = old.work.or(new.work);
}

/// What the gate says of one row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Verdict {
    Ok,
    /// Over the limit, and real: fails the run.
    Slower,
    /// Over the limit but noisy on a side, or not significant: said, not gated.
    NotGated,
    /// Over the limit, and real, and by no more work ([`WORK_LIMIT`]): where
    /// its code or its heap lies. Said, not gated.
    SameWork,
}

#[derive(Clone, Debug)]
pub struct Line {
    pub key: String,
    pub base_ms: f64,
    pub cur_ms: f64,
    /// `cur / base - 1`.
    pub change: f64,
    pub noisy: bool,
    /// The Mann-Whitney p-value; `None` when a side has too few samples.
    pub p: Option<f64>,
    pub verdict: Verdict,
    /// Peak resident set, the base's highest reading then the current
    /// side's lowest (`Readings::held`): shown, and held to only where a
    /// side has neither `own` nor `touched`.
    pub rss: Option<(u64, u64)>,
    /// What it touched (the peak with transparent huge pages off), the
    /// base's highest reading then the current side's lowest, where both
    /// sides have the reading: shown, and held to only where a side has
    /// no `own`.
    pub touched: Option<(u64, u64)>,
    /// What it held of its own (that peak less the pages of files), the
    /// same two readings, where both sides have it.
    pub own: Option<(u64, u64)>,
    pub allocs: Option<(u64, u64)>,
    /// The most bytes it had from the allocator at one time, where both sides
    /// counted that.
    pub most: Option<(u64, u64)>,
    /// The instructions it executes, where both sides counted them.
    pub work: Option<(u64, u64)>,
    /// Its memory (`own`, else `touched`, else `rss`), its allocations or the
    /// most it asked for are over.
    pub memory_slower: bool,
}

impl Line {
    /// The memory figures the gate holds this row to, and what they are.
    fn held(&self) -> Option<((u64, u64), &'static str)> {
        self.own
            .map(|m| (m, "its own"))
            .or(self.touched.map(|m| (m, "touched")))
            .or(self.rss.map(|m| (m, "peak resident set")))
    }
}

/// Is `c` over `a` by more than the limit, and by more than `floor`?
fn over(a: u64, c: u64, floor: u64) -> bool {
    c > a && (c - a) > floor && (c as f64) > (a as f64) * (1.0 + MEMORY_LIMIT)
}

#[derive(Debug)]
pub struct Report {
    pub lines: Vec<Line>,
    /// The geometric mean of the ratios over the non-noisy rows, minus one.
    pub geomean_change: Option<f64>,
    pub geomean_rows: usize,
    pub geomean_p: Option<f64>,
    pub geomean_slower: bool,
    /// Rows only one side has: said, never compared.
    pub unmatched: Vec<String>,
}

impl Report {
    /// The reasons the run fails; empty when it passes.
    pub fn failures(&self) -> Vec<String> {
        let mut out = Vec::new();
        for l in &self.lines {
            if l.verdict == Verdict::Slower {
                out.push(format!(
                    "{} is {:.1}% slower than main (limit {:.0}%)",
                    l.key,
                    l.change * 100.0,
                    ROW_LIMIT * 100.0
                ));
            }
            if let Some(((a, c), what)) = l
                .held()
                .filter(|((a, c), _)| over(*a, *c, MEMORY_FLOOR_BYTES))
            {
                out.push(format!(
                    "{} uses more than {:.0}% over main's memory ({what}: {:.1} to {:.1} MB)",
                    l.key,
                    MEMORY_LIMIT * 100.0,
                    a as f64 / 1e6,
                    c as f64 / 1e6
                ));
            }
            if let Some((a, c)) = l.allocs.filter(|(a, c)| over(*a, *c, ALLOC_FLOOR)) {
                out.push(format!(
                    "{} makes more than {:.0}% over main's allocations ({a} to {c})",
                    l.key,
                    MEMORY_LIMIT * 100.0
                ));
            }
            if let Some((a, c)) = l.most.filter(|(a, c)| over(*a, *c, MOST_FLOOR_BYTES)) {
                out.push(format!(
                    "{} asks for more than {:.0}% over main's bytes at one time ({:.2} to {:.2} MB)",
                    l.key,
                    MEMORY_LIMIT * 100.0,
                    a as f64 / 1e6,
                    c as f64 / 1e6
                ));
            }
        }
        if self.geomean_slower {
            out.push(format!(
                "the set's geometric mean is {:.1}% slower than main (limit {:.0}%)",
                self.geomean_change.unwrap_or(0.0) * 100.0,
                GEOMEAN_LIMIT * 100.0
            ));
        }
        out
    }
}

/// Compare a pull request's results with `main`'s.
pub fn compare(base: &Results, cur: &Results) -> Report {
    let mut lines = Vec::new();
    let mut unmatched = Vec::new();
    let (mut logs, mut norm_base, mut norm_cur) = (Vec::new(), Vec::new(), Vec::new());
    let mut every_row_has_samples = true;
    for (key, b) in &base.points {
        let Some(c) = cur.get(key) else {
            unmatched.push(format!("{key}: not in the pull request's results"));
            continue;
        };
        let change = if b.median > 0.0 {
            c.median / b.median - 1.0
        } else {
            0.0
        };
        let noisy = b.noisy() || c.noisy();
        let p = (b.samples.len() >= MIN_SAMPLES && c.samples.len() >= MIN_SAMPLES)
            .then(|| mann_whitney_greater(&c.samples, &b.samples));
        let real = p.is_none_or(|p| p < ALPHA);
        let work = b.work.zip(c.work);
        let same_work = work.is_some_and(|(a, c)| c as f64 <= a as f64 * (1.0 + WORK_LIMIT));
        let verdict = if change <= ROW_LIMIT {
            Verdict::Ok
        } else if noisy || !real {
            Verdict::NotGated
        } else if same_work && change <= ROW_LIMIT * SAME_WORK_LIMITS {
            Verdict::SameWork
        } else {
            Verdict::Slower
        };
        if !noisy && b.median > 0.0 && c.median > 0.0 {
            logs.push((c.median / b.median).ln());
            if p.is_some() {
                norm_base.extend(b.samples.iter().map(|x| x / b.median));
                norm_cur.extend(c.samples.iter().map(|x| x / b.median));
            } else {
                every_row_has_samples = false;
            }
        }
        let rss = Readings::held(b.rss, c.rss);
        // What both sides held of their own, when both were read that
        // way; what they touched where one was not, and the resident set
        // only where one has neither.
        let touched = Readings::held(b.touched, c.touched);
        let own = Readings::held(b.own, c.own);
        let allocs = b.allocs.zip(c.allocs);
        let most = b.most.zip(c.most);
        let memory_slower = own
            .or(touched)
            .or(rss)
            .is_some_and(|(a, c)| over(a, c, MEMORY_FLOOR_BYTES))
            || allocs.is_some_and(|(a, c)| over(a, c, ALLOC_FLOOR))
            || most.is_some_and(|(a, c)| over(a, c, MOST_FLOOR_BYTES));
        lines.push(Line {
            key: key.clone(),
            base_ms: b.median,
            cur_ms: c.median,
            change,
            noisy,
            p,
            verdict,
            rss,
            touched,
            own,
            allocs,
            most,
            work,
            memory_slower,
        });
    }
    for (key, _) in &cur.points {
        if base.get(key).is_none() {
            unmatched.push(format!("{key}: not in main's results"));
        }
    }
    let geomean_change =
        (!logs.is_empty()).then(|| (logs.iter().sum::<f64>() / logs.len() as f64).exp() - 1.0);
    let geomean_p = (every_row_has_samples && !norm_base.is_empty())
        .then(|| mann_whitney_greater(&norm_cur, &norm_base));
    let geomean_slower =
        geomean_change.is_some_and(|g| g > GEOMEAN_LIMIT) && geomean_p.is_none_or(|p| p < ALPHA);
    Report {
        lines,
        geomean_change,
        geomean_rows: logs.len(),
        geomean_p,
        geomean_slower,
        unmatched,
    }
}

/// The p-value of "`a` is stochastically greater than `b`": the
/// Mann-Whitney U test, normal approximation with the tie correction and
/// a continuity correction, one-sided.
pub fn mann_whitney_greater(a: &[f64], b: &[f64]) -> f64 {
    let (n1, n2) = (a.len() as f64, b.len() as f64);
    let mut all: Vec<(f64, bool)> = a
        .iter()
        .map(|&x| (x, true))
        .chain(b.iter().map(|&x| (x, false)))
        .collect();
    all.sort_by(|x, y| x.0.total_cmp(&y.0));
    let n = all.len();
    let (mut rank_sum_a, mut tie_term) = (0.0, 0.0);
    let mut i = 0;
    while i < n {
        let mut j = i;
        while j < n && all[j].0 == all[i].0 {
            j += 1;
        }
        let rank = (i + j + 1) as f64 / 2.0; // mean of ranks i+1 ..= j
        let t = (j - i) as f64;
        tie_term += t * t * t - t;
        rank_sum_a += all[i..j].iter().filter(|x| x.1).count() as f64 * rank;
        i = j;
    }
    let u = rank_sum_a - n1 * (n1 + 1.0) / 2.0;
    let mean = n1 * n2 / 2.0;
    let nn = n1 + n2;
    let var = n1 * n2 / 12.0 * ((nn + 1.0) - tie_term / (nn * (nn - 1.0)));
    if var <= 0.0 {
        return 1.0;
    }
    let z = (u - mean - 0.5) / var.sqrt();
    0.5 * erfc(z / std::f64::consts::SQRT_2)
}

/// The complementary error function (Abramowitz and Stegun 7.1.26, to
/// 1.5e-7: a p-value is not read past its third digit).
fn erfc(x: f64) -> f64 {
    let z = x.abs();
    let t = 1.0 / (1.0 + 0.327_591_1 * z);
    let poly = t
        * (0.254_829_592
            + t * (-0.284_496_736
                + t * (1.421_413_741 + t * (-1.453_152_027 + t * 1.061_405_429))));
    let r = poly * (-z * z).exp();
    if x >= 0.0 {
        r
    } else {
        2.0 - r
    }
}

fn verdict_word(l: &Line) -> &'static str {
    match (l.verdict, l.memory_slower) {
        (Verdict::Slower, _) => "SLOWER",
        (_, true) => "MORE MEMORY",
        (Verdict::NotGated, _) if l.noisy => "noisy, not gated",
        (Verdict::NotGated, _) => "not significant",
        (Verdict::SameWork, _) => "the same work, not gated",
        _ => "ok",
    }
}

fn pct(x: f64) -> String {
    format!("{:+.1}%", x * 100.0)
}

fn mem_cell(m: Option<(u64, u64)>, mb: bool) -> String {
    match m {
        None => "-".into(),
        Some((a, c)) if mb => format!("{:.1} to {:.1} MB", a as f64 / 1e6, c as f64 / 1e6),
        Some((a, c)) => format!("{a} to {c}"),
    }
}

/// `142.1 M, +0.3%`: what this side executes, and how much more that is.
fn work_cell(work: Option<(u64, u64)>) -> String {
    match work {
        Some((a, c)) if a > 0 => {
            format!(
                "{:.1} M, {}",
                c as f64 / 1e6,
                pct(c as f64 / a as f64 - 1.0)
            )
        }
        _ => "-".into(),
    }
}

/// The most bytes asked for at one time, in MB, or a dash where a side has no count.
fn most_cell(most: Option<(u64, u64)>) -> String {
    most.map_or_else(
        || "-".into(),
        |(a, c)| format!("{:.2} to {:.2} MB", a as f64 / 1e6, c as f64 / 1e6),
    )
}

/// The report as text, or as a Markdown table for a pull request comment.
pub fn render(r: &Report, markdown: bool) -> String {
    let mut out = String::new();
    let p = |p: Option<f64>| p.map_or("-".to_string(), |p| format!("{p:.3}"));
    if markdown {
        out.push_str("**cigcompile bench against main**\n\n");
        out.push_str("| benchmark | main ms | this ms | change | p | instructions | its own | touched | peak RSS | allocations | most asked for | verdict |\n|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|\n");
        for l in &r.lines {
            out.push_str(&format!(
                "| `{}` | {:.1} | {:.1} | {} | {} | {} | {} | {} | {} | {} | {} | {} |\n",
                l.key,
                l.base_ms,
                l.cur_ms,
                pct(l.change),
                p(l.p),
                work_cell(l.work),
                mem_cell(l.own, true),
                mem_cell(l.touched, true),
                mem_cell(l.rss, true),
                mem_cell(l.allocs, false),
                most_cell(l.most),
                verdict_word(l)
            ));
        }
    } else {
        out.push_str(&format!(
            "{:<34} {:>9} {:>9} {:>8} {:>6}  {}\n",
            "benchmark", "main ms", "this ms", "change", "p", "verdict"
        ));
        for l in &r.lines {
            out.push_str(&format!(
                "{:<34} {:>9.1} {:>9.1} {:>8} {:>6}  {}\n",
                l.key,
                l.base_ms,
                l.cur_ms,
                pct(l.change),
                p(l.p),
                verdict_word(l)
            ));
        }
    }
    let geo = match r.geomean_change {
        Some(g) => format!(
            "geometric mean over {} non-noisy rows: {} (limit +{:.0}%), p {}: {}",
            r.geomean_rows,
            pct(g),
            GEOMEAN_LIMIT * 100.0,
            p(r.geomean_p),
            if r.geomean_slower { "SLOWER" } else { "ok" }
        ),
        None => "geometric mean: no non-noisy row to measure".to_string(),
    };
    out.push_str(&format!("\n{}{geo}\n", if markdown { "\n" } else { "" }));
    if markdown {
        let held_to_less = r
            .lines
            .iter()
            .any(|l| l.own.is_none() && (l.touched.is_some() || l.rss.is_some()));
        out.push_str(&format!(
            "\nmemory: held to `its own`, what the program held of its own at its peak with transparent huge pages off; `touched` adds the pages of files it had mapped, its own program's among them, and moves with how that file lies in the page cache; `peak RSS` moves by whole 2 MiB pages. Both are shown{}. Each cell is main's highest reading and this side's lowest over the rounds: a difference has to show in every round. `most asked for` is the most bytes that the program had from the allocator at one time, which no layout moves\n",
            if held_to_less {
                " (a row with no `its own` on a side is held to `touched`, and one with neither to `peak RSS`)"
            } else {
                ""
            }
        ));
    }
    for u in &r.unmatched {
        out.push_str(&format!("not compared: {u}\n"));
    }
    out
}

/// What the nightly trend says.
#[derive(Debug)]
pub struct Trend {
    /// The night's file name and the set's geometric mean change from the
    /// night before (`None` for the first night).
    pub nights: Vec<(String, Option<f64>)>,
    /// How many of the latest nights, in a row, were each slower.
    pub streak: usize,
}

impl Trend {
    pub fn failed(&self) -> bool {
        self.streak >= TREND_NIGHTS
    }
}

/// The geometric mean change of `cur` over `prev`, on the rows neither
/// calls noisy.
fn night_change(prev: &Results, cur: &Results) -> Option<f64> {
    let logs: Vec<f64> = prev
        .points
        .iter()
        .filter(|(_, b)| !b.noisy() && b.median > 0.0)
        .filter_map(|(k, b)| {
            let c = cur.get(k)?;
            (!c.noisy() && c.median > 0.0).then(|| (c.median / b.median).ln())
        })
        .collect();
    (!logs.is_empty()).then(|| (logs.iter().sum::<f64>() / logs.len() as f64).exp() - 1.0)
}

/// Read the nights in a folder (`*.json`, in name order: name them by
/// date) and say how long the set has been getting slower.
pub fn trend(dir: &Path) -> Result<Trend, String> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    files.sort();
    if files.is_empty() {
        return Err(format!("{}: no night's results (*.json)", dir.display()));
    }
    let mut nights = Vec::new();
    let mut prev: Option<Results> = None;
    for f in &files {
        let cur = Results::load(std::slice::from_ref(f))?;
        let change = prev.as_ref().and_then(|p| night_change(p, &cur));
        let name = f
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        nights.push((name, change));
        prev = Some(cur);
    }
    let streak = nights
        .iter()
        .rev()
        .take_while(|(_, c)| c.is_some_and(|c| c > TREND_STEP))
        .count();
    Ok(Trend { nights, streak })
}

pub fn render_trend(t: &Trend) -> String {
    let mut out = String::from("night                      change of the geometric mean\n");
    for (name, c) in &t.nights {
        out.push_str(&format!(
            "{name:<26} {}\n",
            c.map_or("first night".to_string(), pct)
        ));
    }
    out.push_str(&format!(
        "\n{} night(s) in a row slower by more than {:.1}% (fails at {TREND_NIGHTS}): {}\n",
        t.streak,
        TREND_STEP * 100.0,
        if t.failed() { "SLOWER" } else { "ok" }
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tiny deterministic generator: a test with noise must repeat.
    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self) -> f64 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((self.0 >> 33) as f64) / ((1u64 << 31) as f64)
        }
    }

    /// `n` samples about `center`, spread by `spread` (a fraction).
    fn samples(g: &mut Lcg, center: f64, spread: f64, n: usize) -> Vec<f64> {
        (0..n)
            .map(|_| center * (1.0 + spread * (g.next() - 0.5)))
            .collect()
    }

    fn point(s: Vec<f64>) -> Point {
        let st = crate::bench::Stats::of(&s, Some(10_000_000));
        Point {
            median: st.median,
            cv: st.cv,
            samples: s,
            rss: st.rss.map(Readings::one),
            touched: None,
            own: None,
            allocs: Some(100_000),
            most: None,
            work: None,
        }
    }

    fn set(rows: Vec<(&str, Point)>) -> Results {
        Results {
            points: rows
                .into_iter()
                .map(|(k, p)| (format!("{k} (interpreted)"), p))
                .collect(),
        }
    }

    /// 19 quiet benchmarks, `slow` times slower in the one named `victim`.
    fn nineteen(g: &mut Lcg, victim: &str, slow: f64) -> Results {
        let names: Vec<String> = (0..19).map(|i| format!("b{i}")).collect();
        Results {
            points: names
                .iter()
                .map(|n| {
                    let f = if n == victim { slow } else { 1.0 };
                    (
                        format!("{n} (interpreted)"),
                        point(samples(g, 100.0 * f, 0.02, 10)),
                    )
                })
                .collect(),
        }
    }

    #[test]
    fn the_regression_gate_trips_at_five_percent() {
        let mut g = Lcg(7);
        let base = nineteen(&mut g, "none", 1.0);
        let slow = nineteen(&mut g, "b3", 1.08);
        let r = compare(&base, &slow);
        let hit = r.lines.iter().find(|l| l.key.starts_with("b3 ")).unwrap();
        assert_eq!(hit.verdict, Verdict::Slower, "{hit:?}");
        assert!(r.failures().iter().any(|f| f.contains("b3 (interpreted)")));
        // Just under the limit is not a failure, and nothing else tripped.
        let near = nineteen(&mut g, "b3", 1.03);
        let r = compare(&base, &near);
        assert!(r.failures().is_empty(), "{:?}", r.failures());
    }

    #[test]
    fn a_row_that_does_no_more_work_is_said_and_not_gated() {
        // `slow` is how much longer the row takes, `more` how much more it
        // executes.
        let gate = |slow: f64, more: Option<f64>| {
            let mut g = Lcg(7);
            let counted = |mut r: Results, work: Option<f64>| {
                for (_, point) in &mut r.points {
                    point.work = work.map(|work| (work * 1e8) as u64);
                }
                r
            };
            let base = counted(nineteen(&mut g, "none", 1.0), Some(1.0));
            let cur = counted(nineteen(&mut g, "b3", slow), more.map(|m| 1.0 + m));
            let r = compare(&base, &cur);
            let line = r.lines.iter().find(|l| l.key.starts_with("b3 ")).unwrap();
            (line.verdict, r.failures().len(), render(&r, true))
        };
        // The same instructions, 6% longer: it lies elsewhere.
        let (verdict, failures, said) = gate(1.06, Some(0.0));
        assert_eq!((verdict, failures), (Verdict::SameWork, 0));
        assert!(said.contains("| 100.0 M, +0.0% |"), "{said}");
        assert!(said.contains("the same work, not gated"), "{said}");
        // Two counts of one program differ by a little.
        assert_eq!(gate(1.06, Some(0.015)).0, Verdict::SameWork);
        assert_eq!(gate(1.06, Some(-0.2)).0, Verdict::SameWork);
        // It does more: that is why it takes longer.
        assert_eq!(gate(1.06, Some(0.03)).0, Verdict::Slower);
        // Nowhere does code lie so badly.
        assert_eq!(gate(1.12, Some(0.0)).0, Verdict::Slower);
        // Nobody counted.
        assert_eq!(gate(1.06, None).0, Verdict::Slower);
    }

    #[test]
    fn the_geomean_gate_trips_at_two_percent() {
        let mut g = Lcg(11);
        let base = nineteen(&mut g, "none", 1.0);
        // Every benchmark 3% slower: none over 5%, the set over 2%.
        let cur = Results {
            points: base
                .points
                .iter()
                .map(|(k, _)| (k.clone(), point(samples(&mut g, 103.0, 0.02, 10))))
                .collect(),
        };
        let r = compare(&base, &cur);
        assert!(r.lines.iter().all(|l| l.verdict == Verdict::Ok));
        assert!(r.geomean_slower, "{:?}", r.geomean_change);
        // 1% slower everywhere is inside the limit.
        let cur = Results {
            points: base
                .points
                .iter()
                .map(|(k, _)| (k.clone(), point(samples(&mut g, 101.0, 0.02, 10))))
                .collect(),
        };
        assert!(compare(&base, &cur).failures().is_empty());
    }

    #[test]
    fn the_regression_gate_stays_quiet_on_noise() {
        // The same program measured twice, many times, with real jitter:
        // the gate must never trip on it.
        for seed in 1..=200u64 {
            let mut g = Lcg(seed);
            let base = nineteen(&mut g, "none", 1.0);
            let cur = nineteen(&mut g, "none", 1.0);
            let r = compare(&base, &cur);
            assert!(r.failures().is_empty(), "seed {seed}: {:?}", r.failures());
        }
    }

    #[test]
    fn a_noisy_benchmark_is_not_gated() {
        let mut g = Lcg(3);
        let quiet = point(samples(&mut g, 100.0, 0.02, 10));
        // 40% jitter: a CV well over 5%; 25% slower in the median.
        let noisy_base = point(samples(&mut g, 100.0, 0.4, 10));
        let noisy_cur = point(samples(&mut g, 125.0, 0.4, 10));
        assert!(noisy_base.noisy() && noisy_cur.noisy());
        let base = set(vec![("quiet", quiet.clone()), ("noisy", noisy_base)]);
        let cur = set(vec![("quiet", quiet), ("noisy", noisy_cur)]);
        let r = compare(&base, &cur);
        let n = r.lines.iter().find(|l| l.key.starts_with("noisy")).unwrap();
        assert!(n.change > ROW_LIMIT, "the planted slowdown is there: {n:?}");
        assert_eq!(n.verdict, Verdict::NotGated, "{n:?}");
        assert!(r.failures().is_empty(), "{:?}", r.failures());
        assert_eq!(
            r.geomean_rows, 1,
            "a noisy row is not in the geometric mean"
        );
    }

    #[test]
    fn a_slowdown_that_is_not_significant_is_not_gated() {
        // Medians 6% apart, but the samples overlap completely.
        let base = set(vec![(
            "x",
            point(vec![100.0, 104.0, 96.0, 100.0, 102.0, 98.0]),
        )]);
        let mut cur = point(vec![106.0, 102.0, 99.0, 104.0, 100.0, 108.0]);
        cur.median = 106.0;
        cur.cv = 0.03;
        let r = compare(&base, &set(vec![("x", cur)]));
        assert_eq!(r.lines[0].verdict, Verdict::NotGated, "{:?}", r.lines[0]);
    }

    #[test]
    fn the_memory_gate_trips_over_ten_percent() {
        let mut g = Lcg(5);
        let mk = |rss: u64, allocs: u64, g: &mut Lcg| {
            let mut p = point(samples(g, 100.0, 0.02, 10));
            p.rss = Some(Readings::one(rss));
            p.allocs = Some(allocs);
            p
        };
        let base = set(vec![("m", mk(50_000_000, 200_000, &mut g))]);
        let fine = set(vec![("m", mk(54_000_000, 215_000, &mut g))]);
        assert!(compare(&base, &fine).failures().is_empty());
        let fat = set(vec![("m", mk(56_000_000, 200_000, &mut g))]);
        assert!(compare(&base, &fat).lines[0].memory_slower);
        let busy = set(vec![("m", mk(50_000_000, 230_000, &mut g))]);
        assert!(compare(&base, &busy).lines[0].memory_slower);
        // A few KB on a tiny program is not a leak.
        let tiny = set(vec![("m", mk(1_000_000, 1_000, &mut g))]);
        let tinier = set(vec![("m", mk(1_300_000, 1_500, &mut g))]);
        assert!(compare(&tiny, &tinier).failures().is_empty());
    }

    /// What a program asked for at one time is an exact count. It fails a row whose
    /// blocks happen to lie so that its own memory is level, and one whose own memory
    /// is small.
    #[test]
    fn the_memory_gate_holds_to_the_most_a_program_asked_for() {
        let mut g = Lcg(21);
        let mk = |own: u64, most: Option<u64>, g: &mut Lcg| {
            let mut p = point(samples(g, 100.0, 0.02, 10));
            p.own = Some(Readings::one(own));
            p.most = most;
            p
        };
        let base = set(vec![("json", mk(13_600_000, Some(11_900_000), &mut g))]);
        let same = set(vec![("json", mk(14_900_000, Some(11_950_000), &mut g))]);
        let r = compare(&base, &same);
        assert!(!r.lines[0].memory_slower, "{:?}", r.failures());
        let keeps = set(vec![("json", mk(13_600_000, Some(13_200_000), &mut g))]);
        let r = compare(&base, &keeps);
        assert!(r.lines[0].memory_slower);
        assert!(
            r.failures()[0].contains("bytes at one time (11.90 to 13.20 MB)"),
            "{:?}",
            r.failures()
        );
        let small = set(vec![("s", mk(500_000, Some(200_000), &mut g))]);
        let over = set(vec![("s", mk(500_000, Some(290_000), &mut g))]);
        assert!(compare(&small, &over).lines[0].memory_slower);
        let within = set(vec![("s", mk(500_000, Some(260_000), &mut g))]);
        assert!(!compare(&small, &within).lines[0].memory_slower);
        // A side without the count leaves its own memory to decide.
        let old = set(vec![("json", mk(13_600_000, None, &mut g))]);
        let r = compare(&old, &keeps);
        assert!(!r.lines[0].memory_slower);
        assert!(
            render(&r, true).contains("| - | ok |"),
            "{}",
            render(&r, true)
        );
    }

    /// Both sides of a program have their own counts, and a file of before that
    /// has the interpreted one's beside them.
    #[test]
    fn the_counts_are_read_from_either_place() {
        let side = |allocs: serde_json::Value| serde_json::json!({"median_ms": 1.0, "cv": 0.0, "samples_ms": [1.0], "allocs": allocs});
        let new = serde_json::json!({"programs": [{"name": "x", "allocs": {"count": 7, "bytes": 70, "most": 30},
            "interpreted": side(serde_json::json!({"count": 7, "bytes": 70, "most": 30})),
            "compiled": side(serde_json::json!({"count": 5, "bytes": 50, "most": 20}))}]});
        let mut r = Results::default();
        r.add(&new).unwrap();
        let of = |r: &Results, key: &str| r.get(key).map(|p| (p.allocs, p.most)).unwrap();
        assert_eq!(of(&r, "x (interpreted)"), (Some(7), Some(30)));
        assert_eq!(of(&r, "x (compiled)"), (Some(5), Some(20)));
        let null = serde_json::Value::Null;
        let old = serde_json::json!({"programs": [{"name": "x", "allocs": {"count": 7, "bytes": 70},
            "interpreted": side(null.clone()), "compiled": side(null)}]});
        let mut r = Results::default();
        r.add(&old).unwrap();
        assert_eq!(of(&r, "x (interpreted)"), (Some(7), None));
        assert_eq!(of(&r, "x (compiled)"), (None, None));
    }

    /// What a program touched decides, where both sides have that reading:
    /// a resident set that moved by whole pages does not fail a row whose
    /// touched memory did not, and touched memory over the limit fails a
    /// row whose resident set happened to land level. A side read the old
    /// way leaves the resident set to decide.
    #[test]
    fn the_memory_gate_holds_to_what_was_touched_where_both_sides_have_it() {
        let mut g = Lcg(9);
        let mk = |rss: u64, touched: Option<u64>, g: &mut Lcg| {
            let mut p = point(samples(g, 100.0, 0.02, 10));
            p.rss = Some(Readings::one(rss));
            p.touched = touched.map(Readings::one);
            p.allocs = None;
            p
        };
        // The row this was written for: 25.4 to 29.3 MB resident, 18.3 to
        // 17.7 MB touched.
        let base = set(vec![("s", mk(25_400_000, Some(18_300_000), &mut g))]);
        let cur = set(vec![("s", mk(29_300_000, Some(17_700_000), &mut g))]);
        let r = compare(&base, &cur);
        assert!(!r.lines[0].memory_slower, "{:?}", r.lines[0]);
        assert!(r.failures().is_empty(), "{:?}", r.failures());
        assert_eq!(r.lines[0].touched, Some((18_300_000, 17_700_000)));
        // Touched memory over the limit fails, though the resident set is level.
        let leak = set(vec![("s", mk(25_400_000, Some(21_000_000), &mut g))]);
        let r = compare(&base, &leak);
        assert!(r.lines[0].memory_slower);
        assert!(
            r.failures()[0].contains("touched: 18.3 to 21.0 MB"),
            "{:?}",
            r.failures()
        );
        // main read the old way: the resident set decides, as before.
        let old_base = set(vec![("s", mk(25_400_000, None, &mut g))]);
        let r = compare(&old_base, &cur);
        assert!(r.lines[0].memory_slower);
        assert_eq!(r.lines[0].touched, None);
        assert!(
            r.failures()[0].contains("peak resident set: 25.4 to 29.3 MB"),
            "{:?}",
            r.failures()
        );
        // Pooled rounds keep the lowest and the highest reading of each
        // kind; a round without one leaves the others' as they are.
        let mut both = Results::default();
        both.points
            .push(("s (interpreted)".into(), mk(1, Some(5), &mut g)));
        pool(&mut both.points[0].1, mk(3, Some(4), &mut g));
        pool(&mut both.points[0].1, mk(2, None, &mut g));
        let at = |lowest, highest| Some(Readings { lowest, highest });
        assert_eq!(
            (both.points[0].1.rss, both.points[0].1.touched),
            (at(1, 3), at(4, 5))
        );
        // The table has both columns, and says which one is held to.
        let text = render(&compare(&base, &cur), true);
        assert!(text.contains("| touched | peak RSS |"), "{text}");
        assert!(
            text.contains("| 18.3 to 17.7 MB | 25.4 to 29.3 MB |"),
            "{text}"
        );
        assert!(
            text.contains("a row with no `its own` on a side is held to `touched`"),
            "{text}"
        );
    }

    /// What a program held of its own decides, where both sides have that
    /// reading. The rows this was written for: every compiled program of
    /// the fast set touched 1.5 to 2.0 MB more on a runtime whose code was
    /// 0.6 MB larger (a hello 11.6 to 13.1 MB), all of it pages of the
    /// program's own file, and held 0.5 MB of its own on both. That is not
    /// a row that fails; its own memory over the limit is, though what it
    /// touched is level.
    #[test]
    fn the_memory_gate_holds_to_a_programs_own_memory_where_both_sides_have_it() {
        let mut g = Lcg(13);
        let mk = |touched: u64, own: Option<u64>, g: &mut Lcg| {
            let mut p = point(samples(g, 100.0, 0.02, 10));
            p.rss = Some(Readings::one(touched));
            p.touched = Some(Readings::one(touched));
            p.own = own.map(Readings::one);
            p.allocs = None;
            p
        };
        let base = set(vec![("hello", mk(11_600_000, Some(544_000), &mut g))]);
        let cur = set(vec![("hello", mk(13_100_000, Some(536_000), &mut g))]);
        let r = compare(&base, &cur);
        assert!(!r.lines[0].memory_slower, "{:?}", r.lines[0]);
        assert!(r.failures().is_empty(), "{:?}", r.failures());
        assert_eq!(r.lines[0].own, Some((544_000, 536_000)));
        assert_eq!(r.lines[0].touched, Some((11_600_000, 13_100_000)));
        // Its own memory over the limit fails, with what it touched level.
        let base = set(vec![("json", mk(40_000_000, Some(20_000_000), &mut g))]);
        let leak = set(vec![("json", mk(40_000_000, Some(23_000_000), &mut g))]);
        let r = compare(&base, &leak);
        assert!(r.lines[0].memory_slower);
        assert!(
            r.failures()[0].contains("its own: 20.0 to 23.0 MB"),
            "{:?}",
            r.failures()
        );
        // A side read before the figure was kept: what both touched decides,
        // as it did.
        let old_base = set(vec![("hello", mk(11_600_000, None, &mut g))]);
        let r = compare(&old_base, &cur);
        assert_eq!(r.lines[0].own, None);
        assert!(r.lines[0].memory_slower);
        assert!(
            r.failures()[0].contains("touched: 11.6 to 13.1 MB"),
            "{:?}",
            r.failures()
        );
        // Pooled rounds keep the lowest and the highest of this reading too.
        let mut both = Results::default();
        both.points
            .push(("s (compiled)".into(), mk(9, Some(5), &mut g)));
        pool(&mut both.points[0].1, mk(9, Some(4), &mut g));
        pool(&mut both.points[0].1, mk(9, None, &mut g));
        assert_eq!(
            both.points[0].1.own,
            Some(Readings {
                lowest: 4,
                highest: 5
            })
        );
        // The table has the column, first, and says it is the one held to.
        let base = set(vec![("hello", mk(11_600_000, Some(544_000), &mut g))]);
        let text = render(&compare(&base, &cur), true);
        assert!(text.contains("| its own | touched | peak RSS |"), "{text}");
        assert!(
            text.contains("| 0.5 to 0.5 MB | 11.6 to 13.1 MB |"),
            "{text}"
        );
        assert!(text.contains("memory: held to `its own`"), "{text}");
        assert!(!text.contains("a row with no `its own`"), "{text}");
    }

    /// A difference in memory has to show in every round. The row this was
    /// written for ran the same runtime on the same script on both sides,
    /// three rounds each: 13.6 MB every time on `main`, and 17.6 at least
    /// once on the pull request. One reading does not fail a row; the same
    /// reading in every round does, unless `main` reached it too.
    #[test]
    fn a_memory_difference_has_to_show_in_every_round() {
        let mut g = Lcg(11);
        let side = |rounds: &[u64], g: &mut Lcg| {
            let mut all = Results::default();
            for touched in rounds {
                let mut p = point(samples(g, 100.0, 0.02, 10));
                p.rss = None;
                p.touched = Some(Readings::one(*touched));
                p.allocs = None;
                match all.points.first_mut() {
                    None => all.points.push(("strings (interpreted)".into(), p)),
                    Some((_, old)) => pool(old, p),
                }
            }
            all
        };
        let (low, high) = (13_600_000, 17_600_000);
        let main = side(&[low, low, low], &mut g);
        // One high reading of three: not a difference.
        let once = compare(&main, &side(&[low, high, low], &mut g));
        assert!(!once.lines[0].memory_slower, "{:?}", once.lines[0]);
        assert!(once.failures().is_empty(), "{:?}", once.failures());
        assert_eq!(once.lines[0].touched, Some((low, low)));
        // High in every round: the row fails, and names the two figures.
        let every = compare(&main, &side(&[high, high, high], &mut g));
        assert!(every.lines[0].memory_slower);
        assert!(
            every.failures()[0].contains("touched: 13.6 to 17.6 MB"),
            "{:?}",
            every.failures()
        );
        // `main` read that high once too: not a difference.
        let both = compare(
            &side(&[low, high, low], &mut g),
            &side(&[high, high, high], &mut g),
        );
        assert!(!both.lines[0].memory_slower, "{:?}", both.lines[0]);
        // The table says what its cells are.
        let text = render(&once, true);
        assert!(
            text.contains("a difference has to show in every round"),
            "{text}"
        );
    }

    #[test]
    fn mann_whitney_separates_shifted_samples_and_not_equal_ones() {
        let a: Vec<f64> = (0..10).map(|i| 10.0 + i as f64 * 0.1).collect();
        let b: Vec<f64> = (0..10).map(|i| 20.0 + i as f64 * 0.1).collect();
        assert!(mann_whitney_greater(&b, &a) < 0.001);
        assert!(mann_whitney_greater(&a, &b) > 0.999);
        let p = mann_whitney_greater(&a, &a);
        assert!((0.4..0.6).contains(&p), "{p}");
        assert_eq!(mann_whitney_greater(&[1.0; 6], &[1.0; 6]), 1.0);
    }

    fn night(dir: &Path, name: &str, ms: f64) {
        let v = serde_json::json!({"programs": [
            {"name": "a", "interpreted": {"median_ms": ms, "cv": 0.01}},
            {"name": "b", "interpreted": {"median_ms": ms * 2.0, "cv": 0.01}}]});
        std::fs::write(dir.join(name), v.to_string()).unwrap();
    }

    #[test]
    fn the_trend_fails_after_five_slower_nights_in_a_row() {
        let d = tempfile::tempdir().unwrap();
        for (i, ms) in [100.0, 101.0, 102.5, 104.0, 105.5, 107.0]
            .iter()
            .enumerate()
        {
            night(d.path(), &format!("2026-11-0{}.json", i + 1), *ms);
        }
        let t = trend(d.path()).unwrap();
        assert_eq!(t.streak, 5, "{t:?}");
        assert!(t.failed());
        // A night that was faster ends the run.
        night(d.path(), "2026-11-07.json", 100.0);
        let t = trend(d.path()).unwrap();
        assert_eq!(t.streak, 0);
        assert!(!t.failed());
        // Four slower nights are not five.
        let d = tempfile::tempdir().unwrap();
        for (i, ms) in [100.0, 102.0, 104.0, 106.0, 108.0].iter().enumerate() {
            night(d.path(), &format!("2026-11-0{}.json", i + 1), *ms);
        }
        assert_eq!(trend(d.path()).unwrap().streak, 4);
        assert!(!trend(d.path()).unwrap().failed());
    }

    #[test]
    fn nights_that_differ_by_less_than_the_step_are_the_same_night() {
        let d = tempfile::tempdir().unwrap();
        for i in 0..8 {
            night(
                d.path(),
                &format!("2026-11-0{}.json", i + 1),
                100.0 + i as f64 * 0.1,
            );
        }
        assert_eq!(trend(d.path()).unwrap().streak, 0);
    }
}
