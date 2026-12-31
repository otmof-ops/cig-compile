// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! The last pass: the finished code is laid down tight (decision 0011,
//! section 5).
//!
//! Behind nearly every instruction of cig's lies a way aside that hardly ever
//! runs. It puts variables in the frame, calls the runtime, forgets what was
//! known of lists, looks at the answer and comes back or leaves. That is most
//! of a function's code, and much of it is the same code, once for each way.
//! So, where it is cold:
//!
//! - **Ways that end alike have one end.** From where on two of them do the
//!   same until they jump or return, the second one jumps to the first.
//! - **A run that is there often is there once**, and is called. It saves and
//!   restores nothing: whatever it does to registers, flags and memory it does
//!   for whoever called it. Nothing in it looks at the stack's top. Where it
//!   has a call of its own it takes a word first, so that the call finds the
//!   stack where every call does. A short run stays where it is ([`LEAST`]), and
//!   in a loop one that is a little longer too ([`IN_A_LOOP`]): cold code comes
//!   back, now and then in every turn or in every call of a function that calls
//!   itself, and a call and a return for a few instructions are what it then
//!   waits for.
//!
//! And everywhere, **a jump is as short as its way**: two bytes where the
//! place is near, five or six where it is not.

use std::collections::hash_map::Entry;
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::ops::Range;

use super::live::each_of;
use super::x64::{Asm, Cc, Reg};
use crate::backend::Call;
use crate::ir::Callee;

/// A place that is jumped to, by its number.
pub(super) type Label = usize;

/// A function's code before it is laid down.
#[derive(Default)]
pub(super) struct Loose {
    pub code: Vec<u8>,
    /// Where each label is. `usize::MAX` for one that nothing jumps to.
    pub labels: Vec<usize>,
    /// In the order they lie in: where the four bytes are that would say how
    /// far away the label is.
    pub jumps: Vec<(usize, Label)>,
    /// Where the four bytes are that say how far away a table is, and what it
    /// has: a word for each, its distance from the table.
    pub tables: Vec<(usize, Vec<Label>)>,
    /// In the order they lie in.
    pub calls: Vec<Call>,
    /// From here on the code hardly ever runs.
    pub cold: usize,
    /// There, where something begins, and what may be done with it.
    pub cuts: Vec<(usize, May)>,
    /// There, the ends of what does not go on behind itself, but for jumps.
    pub stops: Vec<usize>,
    /// The labels where a loop begins that has none inside.
    pub loops: Vec<Label>,
}

/// What may be done with a piece of cold code.
#[derive(Clone, Copy, PartialEq, PartialOrd, Debug)]
pub(super) enum May {
    /// It may be in a run that is called.
    Run,
    /// The same, and it has a call.
    Call,
    /// It stays where it is.
    Stay,
    /// It lies in a loop, and may be in a run that is long.
    Turn,
    /// The same, and it has a call.
    TurnCall,
}

/// The bytes a run has at the least, four to six instructions. The machine goes on
/// from one jump, call or return a cycle and hardly more, and code full of objects is
/// close to that: what is cold here lets go of a value that somebody else holds as
/// well, and that is what such a program does all day. Without this 37% of the taken
/// jumps of Are We Fast Yet's Towers were calls of such runs and their returns. With 16
/// its twelve programs take 0.96 of the cycles they took, List 0.83, and their code is
/// 6% longer. With 24 and more they gain nothing beyond, and the code goes on growing.
const LEAST: usize = 16;

/// The bytes a run has at the least where one of its pieces lies in a loop:
/// six to eight instructions, which is about what a call and a return take.
/// With 16, `bench/typed/records.cigar` keeps a quarter of the calls it makes
/// in every turn; with 24 none, and nothing is gained beyond. The scripts'
/// code is 3.0% longer for it under the plan's rule, 1.2% with 16, and 19%
/// where nothing in a loop is called.
const IN_A_LOOP: usize = 24;

/// How long a run is looked for, in pieces, the longest first.
const LONG: [usize; 10] = [24, 16, 12, 8, 6, 5, 4, 3, 2, 1];

/// The bytes a call takes, and what comes on top of a run's own: the way back,
/// and a word that is taken and given back.
const CALL: usize = 5;
const RETURN: usize = 1;
const WORD: usize = 2;

/// As many bytes of code the machine reads at once: a loop that begins with
/// them is read in fewer steps. With 64 Permute, Sieve and List of Are We Fast Yet
/// took 1.01 to 1.02 of their cycles: what fills the way up to a loop is run each
/// time that somebody comes to it.
pub(super) const ROUND: usize = 32;

/// A piece of cold code.
#[derive(Clone)]
struct Piece {
    at: Range<usize>,
    what: What,
    /// The same number for the same code.
    is: u32,
    may: May,
    /// Whether nothing goes on behind it.
    stops: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum What {
    Code,
    Jump(Option<Cc>, Label),
}

/// What is laid down.
#[derive(Clone, Debug)]
enum Laid {
    Code(Range<usize>),
    /// What follows begins on a round address.
    Round,
    Jump(Option<Cc>, Goal),
    /// A call of the run with that number.
    Run(usize),
    /// A run takes a word of the stack.
    Take,
    /// The end of a run, which gives it back if it took one.
    Return(bool),
}

/// What a jump leads to: a label, or a piece of cold code.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Goal {
    Label(Label),
    Piece(usize),
}

/// What is left of the cold code: a piece, or a way to where the rest is.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Left {
    Piece(usize),
    Goto(usize),
}

/// Quick, and for no one's harm: what is hashed is this compiler's own.
#[derive(Default)]
struct Quick(u64);

impl Hasher for Quick {
    fn finish(&self) -> u64 {
        self.0 ^ self.0 >> 29
    }
    fn write(&mut self, bytes: &[u8]) {
        for word in bytes.chunks(8) {
            let mut all = [0; 8];
            all[..word.len()].copy_from_slice(word);
            self.write_u64(u64::from_le_bytes(all) ^ (word.len() as u64) << 60);
        }
    }
    fn write_u32(&mut self, n: u32) {
        self.write_u64(u64::from(n));
    }
    fn write_u64(&mut self, n: u64) {
        self.0 = (self.0.rotate_left(5) ^ n).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
    fn write_usize(&mut self, n: usize) {
        self.write_u64(n as u64);
    }
}

type Map<K, V> = HashMap<K, V, BuildHasherDefault<Quick>>;

/// The code, its calls where they are now, and how many bytes the runs that
/// are called take below the frame.
pub(super) fn laid(loose: &Loose) -> Result<(Vec<u8>, Vec<Call>, usize), String> {
    let marks = Marks::of(loose);
    let pieces = pieces(loose, &marks);
    let labels = labels(loose, &marks);
    let shared = shared(&pieces);
    let left = left(&pieces, &shared);
    let runs = runs(&pieces, &labels, &shared, &left);
    let mut tight = Tight {
        loose,
        laid: Vec::new(),
        labels: vec![usize::MAX; loose.labels.len()],
        cold: vec![usize::MAX; pieces.len()],
        runs: Vec::new(),
    };
    tight.warm();
    tight.cold(&pieces, &left, &runs);
    for (label, n) in labels {
        tight.labels[label] = tight.cold[shared[n]];
    }
    let (code, calls) = tight.write()?;
    let below = runs.iter().map(|run| if run.calls { 16 } else { 8 });
    Ok((code, calls, below.max().unwrap_or(0)))
}

/// Where a piece of the cold code begins or ends.
struct Marks {
    /// The first byte of that code, and the one behind it.
    cold: usize,
    end: usize,
    /// A bit for each byte from the first one on, up to the one behind.
    bits: Vec<u64>,
    /// For each word of those how many are in front of it.
    before: Vec<u32>,
}

impl Marks {
    fn of(loose: &Loose) -> Marks {
        let (cold, end) = (loose.cold, loose.code.len());
        let mut bits = vec![0u64; (end - cold) / 64 + 1];
        let mut mark = |at: usize| {
            if (cold..=end).contains(&at) {
                bits[(at - cold) / 64] |= 1 << ((at - cold) % 64);
            }
        };
        [cold, end].into_iter().for_each(&mut mark);
        loose.labels.iter().copied().for_each(&mut mark);
        loose.cuts.iter().for_each(|(at, _)| mark(*at));
        loose.stops.iter().copied().for_each(&mut mark);
        let from = loose.jumps.partition_point(|(at, _)| *at < cold);
        for (at, _) in &loose.jumps[from..] {
            mark(jump(&loose.code, *at).0);
            mark(at + 4);
        }
        let mut sum = 0;
        let before = bits.iter().map(|word| {
            sum += word.count_ones();
            sum - word.count_ones()
        });
        let before = before.collect();
        Marks {
            cold,
            end,
            bits,
            before,
        }
    }

    /// Those places, from the first one on.
    fn each(&self) -> impl Iterator<Item = usize> + '_ {
        each_of(&self.bits).map(|at| self.cold + at)
    }

    /// How many of them are in front of `at`, which is one: the number of the piece that begins
    /// there.
    fn piece(&self, at: usize) -> usize {
        let (word, bit) = ((at - self.cold) / 64, (at - self.cold) % 64);
        let own = self.bits[word] & ((1 << bit) - 1);
        self.before[word] as usize + own.count_ones() as usize
    }
}

/// The labels in the cold code, each with the piece it is before.
fn labels(loose: &Loose, marks: &Marks) -> Vec<(Label, usize)> {
    let all = loose.labels.iter().enumerate();
    all.filter(|(_, at)| (marks.cold..marks.end).contains(*at))
        .map(|(label, at)| (label, marks.piece(*at)))
        .collect()
}

/// The jump whose distance lies at `at`: where it begins, and its condition.
fn jump(code: &[u8], at: usize) -> (usize, Option<Cc>) {
    match code[at - 1] {
        0xe9 => (at - 1, None),
        cc => (at - 2, Some(Cc::of(cc & 15))),
    }
}

/// The cold code in pieces, from one place where something begins to the next.
fn pieces(loose: &Loose, marks: &Marks) -> Vec<Piece> {
    let from = loose.jumps.partition_point(|(at, _)| *at < loose.cold);
    let jumps = loose.jumps[from..].iter().map(|(at, to)| {
        let (start, cc) = jump(&loose.code, *at);
        (start, cc, *to)
    });
    let mut jumps = jumps.peekable();
    let mut same: Map<(&[u8], Option<Callee>), u32> = Map::default();
    let mut ways: Map<(Option<u8>, Label), u32> = Map::default();
    let mut next = 0;
    let mut new = || {
        next += 1;
        next - 1
    };
    let mut calls = loose.calls.iter().peekable();
    let mut tables = loose.tables.iter().peekable();
    let mut cuts = loose.cuts.iter().peekable();
    let mut stops = loose.stops.iter().peekable();
    let mut may = May::Stay;
    let marks: Vec<usize> = marks.each().collect();
    let mut all = Vec::with_capacity(marks.len());
    for pair in marks.windows(2) {
        let at = pair[0]..pair[1];
        while let Some((_, is)) = cuts.next_if(|(cut, _)| *cut <= at.start) {
            may = *is;
        }
        if let Some((_, cc, to)) = jumps.next_if(|(start, ..)| *start == at.start) {
            let is = *ways
                .entry((cc.map(|cc| cc as u8), to))
                .or_insert_with(&mut new);
            all.push(Piece {
                at,
                what: What::Jump(cc, to),
                is,
                may: May::Stay,
                stops: cc.is_none(),
            });
            continue;
        }
        while calls
            .next_if(|call| (call.offset as usize) < at.start)
            .is_some()
        {}
        let called = calls.next_if(|call| at.contains(&(call.offset as usize)));
        while tables.next_if(|(field, _)| *field < at.start).is_some() {}
        let table = tables.next_if(|(field, _)| at.contains(field));
        let key = (&loose.code[at.clone()], called.map(|call| call.to));
        let is = match table {
            // Each has its own.
            Some(_) => new(),
            None => *same.entry(key).or_insert_with(&mut new),
        };
        while stops.next_if(|stop| **stop < at.end).is_some() {}
        let ends = stops.next_if(|stop| **stop == at.end).is_some();
        all.push(Piece {
            at,
            what: What::Code,
            is,
            may: match (table, called) {
                _ if ends => May::Stay,
                (Some(_), _) => May::Stay,
                (_, Some(_)) if may == May::Run => May::Call,
                (_, Some(_)) if may == May::Turn => May::TurnCall,
                _ => may,
            },
            stops: ends,
        });
    }
    all
}

/// For each piece the first one from which on the same is done until it ends:
/// mostly itself.
fn shared(pieces: &[Piece]) -> Vec<usize> {
    let mut from: Map<(u32, u32), u32> = Map::default();
    let mut nodes = vec![0u32; pieces.len()];
    let mut behind = u32::MAX;
    for (n, piece) in pieces.iter().enumerate().rev() {
        if piece.stops {
            behind = u32::MAX;
        }
        let new = from.len() as u32;
        behind = *from.entry((piece.is, behind)).or_insert(new);
        nodes[n] = behind;
    }
    let mut first = vec![usize::MAX; from.len()];
    nodes
        .iter()
        .enumerate()
        .map(|(n, node)| {
            let first = &mut first[*node as usize];
            *first = (*first).min(n);
            *first
        })
        .collect()
}

/// The cold code without what is there already.
fn left(pieces: &[Piece], shared: &[usize]) -> Vec<Left> {
    let mut left = Vec::with_capacity(pieces.len());
    let mut n = 0;
    while n < pieces.len() {
        if shared[n] == n {
            left.push(Left::Piece(n));
            n += 1;
            continue;
        }
        // From here on it is all there, up to where it ends.
        let long = pieces[n..].iter().position(|piece| piece.stops);
        let end = long.map_or(pieces.len(), |long| n + long + 1);
        // Whoever comes by the piece before goes there. To jump to a jump is
        // no gain, and neither is it to jump past two bytes.
        let comes_by = n > 0 && !pieces[n - 1].stops;
        if comes_by {
            let bytes = pieces[end - 1].at.end - pieces[n].at.start;
            match matches!(pieces[n].what, What::Jump(None, _)) || bytes <= 2 {
                true => left.extend((n..end).map(Left::Piece)),
                false => left.push(Left::Goto(shared[n])),
            }
        }
        n = end;
    }
    left
}

/// A run: how many pieces it has, and where in what is left it is.
struct Run {
    long: usize,
    calls: bool,
    at: Vec<usize>,
}

/// How many pieces from each one on may be in a run that is there again: as far as each piece and
/// the next one are side by side somewhere else too. Most aren't, and need no other look.
fn twice(is: &[u32], free: &[usize]) -> Vec<usize> {
    let pairs = || is.windows(2).zip(free).filter(|(_, free)| **free > 1);
    let mut times: Map<u64, u32> = Map::default();
    let one = |pair: &[u32]| u64::from(pair[0]) << 32 | u64::from(pair[1]);
    for (pair, _) in pairs() {
        *times.entry(one(pair)).or_default() += 1;
    }
    let mut twice = vec![1; is.len()];
    for at in (0..is.len().saturating_sub(1)).rev() {
        if free[at] > 1 && times[&one(&is[at..at + 2])] > 1 {
            twice[at] = 1 + twice[at + 1];
        }
    }
    twice
}

/// The hash of any run of pieces, by the hashes of all there is before each of them.
struct Hashes(Vec<u64>);

impl Hashes {
    const BASE: u64 = 0x517c_c1b7_2722_0a95;

    fn of(is: &[u32]) -> Hashes {
        let mut hash = 0u64;
        let next = is.iter().map(|is| {
            hash = hash
                .wrapping_mul(Self::BASE)
                .wrapping_add(u64::from(*is) + 1);
            hash
        });
        Hashes(std::iter::once(0).chain(next).collect())
    }

    fn power(long: usize) -> u64 {
        (0..long).fold(1, |power, _| power.wrapping_mul(Self::BASE))
    }

    /// Of `long` pieces from `at` on, with [`Hashes::power`] of `long`.
    fn run(&self, at: usize, long: usize, power: u64) -> u64 {
        self.0[at + long].wrapping_sub(self.0[at].wrapping_mul(power))
    }
}

/// The runs of one length that are there again and again ([`again`]).
#[derive(Default)]
struct Again {
    /// For each run which one of `runs` it is, by its hash.
    found: Map<u64, u32>,
    /// Each with its first place, its last one, and how many it has, in the order of the first
    /// ones. Some have only one.
    runs: Vec<(usize, usize, u32)>,
    /// For each place but a run's last one the next one of that run.
    next: Vec<usize>,
}

impl Again {
    /// The places of each run that has more than one.
    fn each(&self) -> impl Iterator<Item = impl Iterator<Item = usize> + '_> + '_ {
        let many = self.runs.iter().filter(|(.., times)| *times > 1);
        many.map(|(first, _, times)| {
            let next = |at: &usize| Some(self.next[*at]);
            std::iter::successors(Some(*first), next).take(*times as usize)
        })
    }
}

/// The runs of `long` pieces that are there more than once, of those that `may` be one from a
/// place on. No two places of a run lie over each other. What `all` had goes.
fn again(
    is: &[u32],
    free: &[usize],
    twice: &[usize],
    hashes: &Hashes,
    long: usize,
    may: impl Fn(usize) -> bool,
    all: &mut Again,
) {
    all.found.clear();
    all.runs.clear();
    all.next.resize(is.len(), 0);
    let power = Hashes::power(long);
    let one = |at: &usize| free[*at] >= long && twice[*at] >= long && may(*at);
    for at in (0..is.len()).filter(one) {
        let own = match all.found.entry(hashes.run(at, long, power)) {
            Entry::Vacant(new) => {
                new.insert(all.runs.len() as u32);
                all.runs.push((at, at, 1));
                continue;
            }
            Entry::Occupied(old) => *old.get() as usize,
        };
        let (first, last, times) = &mut all.runs[own];
        if at < *last + long || is[*first..*first + long] != is[at..at + long] {
            continue;
        }
        all.next[*last] = at;
        *last = at;
        *times += 1;
    }
}

/// The runs that are there more than once, for as long as it pays to have
/// them once.
fn runs(pieces: &[Piece], labels: &[(Label, usize)], shared: &[usize], left: &[Left]) -> Vec<Run> {
    // What is jumped to may begin a run and not lie in one.
    let mut goal = vec![false; pieces.len()];
    for (_, n) in labels {
        goal[shared[*n]] = true;
    }
    for one in left {
        if let Left::Goto(n) = one {
            goal[*n] = true;
        }
    }
    // What is there once is in no run that is there more often.
    let mut times: Vec<u32> = Vec::new();
    for one in left {
        if let Left::Piece(n) = one {
            let is = pieces[*n].is as usize;
            times.resize(times.len().max(is + 1), 0);
            times[is] += 1;
        }
    }
    let may = |piece: &&Piece| piece.may != May::Stay && times[piece.is as usize] > 1;
    let piece = |at: usize| match left[at] {
        Left::Piece(n) => Some(&pieces[n]).filter(may),
        Left::Goto(_) => None,
    };
    // How many pieces from each on may be in one run with it.
    let mut free: Vec<usize> = vec![0; left.len() + 1];
    for at in (0..left.len()).rev() {
        if piece(at).is_some() {
            let next = left.get(at + 1);
            let on = !next.is_some_and(|next| matches!(next, Left::Piece(n) if goal[*n]));
            free[at] = 1 + if on { free[at + 1] } else { 0 };
        }
    }
    let is = (0..left.len()).map(|at| piece(at).map_or(u32::MAX, |piece| piece.is));
    let is: Vec<u32> = is.collect();
    let twice = twice(&is, &free);
    let hashes = Hashes::of(&is);
    // How many bytes there are in front of each: a run that is too short pays nowhere.
    let mut bytes = vec![0u32; left.len() + 1];
    for at in 0..left.len() {
        bytes[at + 1] = bytes[at] + piece(at).map_or(0, |piece| piece.at.len() as u32);
    }
    let mut all = Vec::new();
    let mut there = Again::default();
    let mut own: Vec<usize> = Vec::new();
    for long in LONG {
        let may = |at: usize| (bytes[at + long] - bytes[at]) as usize >= LEAST;
        again(&is, &free, &twice, &hashes, long, may, &mut there);
        for places in there.each() {
            // Another one of this length may have taken some of it.
            own.clear();
            own.extend(places.filter(|at| free[*at] >= long));
            let Some(first) = own.first() else {
                continue;
            };
            let all_of = || (0..long).filter_map(|n| piece(first + n));
            let bytes: usize = all_of().map(|piece| piece.at.len()).sum();
            let calls = all_of().any(|piece| matches!(piece.may, May::Call | May::TurnCall));
            let turns = all_of().any(|piece| matches!(piece.may, May::Turn | May::TurnCall));
            if bytes < if turns { IN_A_LOOP } else { LEAST } {
                continue;
            }
            let more = if calls { RETURN + WORD } else { RETURN };
            if (own.len() - 1) * bytes <= own.len() * CALL + more {
                continue;
            }
            for at in &own {
                free[*at..*at + long].fill(0);
                // What lies before it ends there now.
                for before in (0..*at).rev() {
                    let to = at - before;
                    if free[before] <= to {
                        break;
                    }
                    free[before] = to;
                }
            }
            all.push(Run {
                long,
                calls,
                at: own.clone(),
            });
        }
    }
    all
}

struct Tight<'a> {
    loose: &'a Loose,
    laid: Vec<Laid>,
    /// For each label, each piece of cold code that is left and each run the
    /// one of `laid` it is before.
    labels: Vec<usize>,
    cold: Vec<usize>,
    runs: Vec<usize>,
}

impl Tight<'_> {
    /// Where the code runs all of it stays, but for the jumps' lengths.
    fn warm(&mut self) {
        let loose = self.loose;
        let own = loose.labels.iter().enumerate();
        let own = own.filter(|(_, at)| **at < loose.cold);
        let mut labels: Vec<(usize, Label)> = own.map(|(label, at)| (*at, label)).collect();
        labels.sort_unstable();
        let mut labels = labels.into_iter().peekable();
        let jumps = loose.jumps.iter().copied();
        let mut jumps = jumps.take_while(|(at, _)| *at < loose.cold).peekable();
        let mut at = 0;
        while at < loose.cold {
            while let Some((_, label)) = labels.next_if(|(place, _)| *place == at) {
                if loose.loops.contains(&label) {
                    self.laid.push(Laid::Round);
                }
                self.labels[label] = self.laid.len();
            }
            if let Some((field, to)) = jumps.next_if(|(field, _)| jump(&loose.code, *field).0 == at)
            {
                let cc = jump(&loose.code, field).1;
                self.laid.push(Laid::Jump(cc, Goal::Label(to)));
                at = field + 4;
                continue;
            }
            let next = jumps.peek().map(|(field, _)| jump(&loose.code, *field).0);
            let label = labels.peek().map(|(place, _)| *place);
            let to = [next, label]
                .into_iter()
                .flatten()
                .fold(loose.cold, usize::min);
            self.laid.push(Laid::Code(at..to));
            at = to;
        }
    }

    fn cold(&mut self, pieces: &[Piece], left: &[Left], runs: &[Run]) {
        let mut begins: Map<usize, usize> = Map::default();
        for (run, own) in runs.iter().enumerate() {
            own.at.iter().for_each(|at| {
                begins.insert(*at, run);
            });
        }
        let mut at = 0;
        while at < left.len() {
            let n = match left[at] {
                Left::Goto(n) => {
                    self.laid.push(Laid::Jump(None, Goal::Piece(n)));
                    at += 1;
                    continue;
                }
                Left::Piece(n) => n,
            };
            self.cold[n] = self.laid.len();
            if let Some(run) = begins.get(&at) {
                self.laid.push(Laid::Run(*run));
                at += runs[*run].long;
                continue;
            }
            self.laid.push(match pieces[n].what {
                What::Code => Laid::Code(pieces[n].at.clone()),
                What::Jump(cc, to) => Laid::Jump(cc, Goal::Label(to)),
            });
            at += 1;
        }
        for run in runs {
            self.runs.push(self.laid.len());
            if run.calls {
                self.laid.push(Laid::Take);
            }
            for one in &left[run.at[0]..run.at[0] + run.long] {
                if let Left::Piece(n) = one {
                    self.laid.push(Laid::Code(pieces[*n].at.clone()));
                }
            }
            self.laid.push(Laid::Return(run.calls));
        }
    }

    /// The one of `laid` a jump to `goal` ends in: a jump to a jump goes where
    /// that one does.
    fn place(&self, goal: Goal) -> Result<usize, String> {
        let mut goal = goal;
        let mut at = usize::MAX;
        for _ in 0..8 {
            at = match goal {
                Goal::Label(label) => self.labels[label],
                Goal::Piece(n) => self.cold[n],
            };
            match self.laid.get(at) {
                None => return Err(format!("a way to a place that was not made: {goal:?}")),
                Some(Laid::Jump(None, on)) => goal = *on,
                Some(_) => break,
            }
        }
        Ok(at)
    }

    fn write(&self) -> Result<(Vec<u8>, Vec<Call>), String> {
        let goals: Vec<usize> = self
            .laid
            .iter()
            .enumerate()
            .map(|(n, one)| match one {
                Laid::Jump(_, goal) => self.place(*goal),
                Laid::Run(run) => Ok(self.runs[*run]),
                _ => Ok(n),
            })
            .collect::<Result<_, _>>()?;
        // Every jump is short until it cannot be. A jump to what comes next
        // is none.
        let mut far = vec![false; self.laid.len()];
        let mut starts = vec![0; self.laid.len() + 1];
        let size = |n: usize, far: &[bool], at: usize| match &self.laid[n] {
            Laid::Round => at.next_multiple_of(ROUND) - at,
            Laid::Code(at) => at.len(),
            Laid::Jump(..) if goals[n] == n + 1 => 0,
            Laid::Jump(None, _) if far[n] => 5,
            Laid::Jump(Some(_), _) if far[n] => 6,
            Laid::Jump(..) => 2,
            Laid::Run(_) => CALL,
            Laid::Take => 1,
            Laid::Return(false) => RETURN,
            Laid::Return(true) => RETURN + 1,
        };
        loop {
            for n in 0..self.laid.len() {
                starts[n + 1] = starts[n] + size(n, &far, starts[n]);
            }
            let mut grew = false;
            for (n, one) in self.laid.iter().enumerate() {
                if matches!(one, Laid::Jump(..)) && !far[n] {
                    let away = starts[goals[n]] as i64 - starts[n + 1] as i64;
                    far[n] = i8::try_from(away).is_err();
                    grew |= far[n];
                }
            }
            if !grew {
                break;
            }
        }
        let mut asm = Asm::default();
        let mut calls = Vec::with_capacity(self.loose.calls.len());
        let mut tables = Vec::new();
        for (n, one) in self.laid.iter().enumerate() {
            let away = starts[goals[n]] as i64 - starts[n + 1] as i64;
            let away = i32::try_from(away).map_err(|_| "a place is too far away")?;
            match one {
                Laid::Round => asm.nop(starts[n + 1] - starts[n]),
                Laid::Code(at) => {
                    let now = |field: usize| starts[n] + (field - at.start);
                    let all = &self.loose.calls;
                    let from = all.partition_point(|call| (call.offset as usize) < at.start);
                    for call in &all[from..] {
                        if call.offset as usize >= at.end {
                            break;
                        }
                        let offset = now(call.offset as usize) as u32;
                        calls.push(Call {
                            offset,
                            to: call.to,
                        });
                    }
                    for (field, to) in &self.loose.tables {
                        if at.contains(field) {
                            tables.push((now(*field), to));
                        }
                    }
                    asm.code.extend_from_slice(&self.loose.code[at.clone()]);
                }
                Laid::Jump(..) if goals[n] == n + 1 => {}
                Laid::Jump(cc, _) => {
                    match (cc, far[n]) {
                        (None, true) => asm.jmp(away),
                        (None, false) => asm.jmp_near(away as i8),
                        (Some(cc), true) => asm.jcc(*cc, away),
                        (Some(cc), false) => asm.jcc_near(*cc, away as i8),
                    };
                }
                Laid::Run(_) => {
                    asm.call(away);
                }
                // Which register is as good as any: it is put back as it was.
                Laid::Take => asm.push(Reg::RBP),
                Laid::Return(gives) => {
                    if *gives {
                        asm.pop(Reg::RBP);
                    }
                    asm.ret();
                }
            }
        }
        for (field, to) in tables {
            while !asm.code.len().is_multiple_of(4) {
                asm.trap_byte();
            }
            let table = asm.code.len();
            let away = i32::try_from(table as i64 - (field + 4) as i64);
            let away = away.map_err(|_| "a table is too far away")?;
            asm.code[field..field + 4].copy_from_slice(&away.to_le_bytes());
            for label in to {
                let place = starts[self.place(Goal::Label(*label))?];
                let away = i32::try_from(place as i64 - table as i64);
                let away = away.map_err(|_| "a table's place is too far away")?;
                asm.code.extend(away.to_le_bytes());
            }
        }
        Ok((asm.code, calls))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::random::Random;

    /// [`again`] finds what a look at each run and each one before it finds.
    #[test]
    fn what_is_there_again_is_found_as_by_looking_at_everything() {
        let (mut some, mut none) = (0, 0);
        for seed in 0..600 {
            let mut random = Random::new(seed);
            let kinds = 1 + random.below(9) as u32;
            let mut is: Vec<u32> = (0..random.below(120))
                .map(|_| random.below(kinds as usize) as u32)
                .collect();
            // Here and there what may lie in no run, and a run that ends before the next piece.
            let mut free = vec![0; is.len() + 1];
            for at in (0..is.len()).rev() {
                if random.percent(8) {
                    is[at] = u32::MAX;
                } else {
                    free[at] = 1 + if random.percent(6) { 0 } else { free[at + 1] };
                }
            }
            let (twice, hashes, mut all) = (twice(&is, &free), Hashes::of(&is), Again::default());
            for long in LONG {
                let mut plain: Vec<Vec<usize>> = Vec::new();
                for at in (0..is.len()).filter(|at| free[*at] >= long) {
                    let same =
                        |own: &&mut Vec<usize>| is[own[0]..own[0] + long] == is[at..at + long];
                    match plain.iter_mut().find(same) {
                        Some(own) if at >= own[own.len() - 1] + long => own.push(at),
                        Some(_) => {}
                        None => plain.push(vec![at]),
                    }
                }
                plain.retain(|own| own.len() > 1);
                again(&is, &free, &twice, &hashes, long, |_| true, &mut all);
                let quick: Vec<Vec<usize>> = all.each().map(Iterator::collect).collect();
                assert_eq!(quick, plain, "{long} of {is:?}, {free:?}");
                some += plain.len();
                none += usize::from(plain.is_empty());
            }
        }
        assert!(some > 5_000 && none > 500, "{some} {none}");
    }

    /// Code that means nothing: its pieces are of bytes no jump begins with,
    /// and so are the blocks between them.
    struct Made {
        loose: Loose,
        blocks: usize,
    }

    fn made(random: &mut Random) -> Made {
        let blocks = 2 + random.below(12);
        let cold = 1 + random.below(blocks);
        let mut loose = Loose {
            labels: vec![usize::MAX; blocks],
            cold: usize::MAX,
            ..Loose::default()
        };
        // Of a few kinds of pieces, so that some are there often.
        let kinds: Vec<Vec<u8>> = (0..6)
            .map(|kind| vec![0x40 + kind; 1 + random.below(14)])
            .collect();
        for block in 0..blocks {
            let at = loose.code.len();
            loose.labels[block] = at;
            if block >= cold {
                loose.cold = loose.cold.min(at);
            }
            // Now and then the way past a block is a long one.
            let long = if random.percent(15) { 110 } else { 0 };
            for _ in 0..random.below(8) {
                let turns = random.percent(30);
                let may = if turns { May::Turn } else { May::Run };
                loose.cuts.push((loose.code.len(), may));
                if random.percent(10) {
                    let may = if turns { May::TurnCall } else { May::Call };
                    *loose.cuts.last_mut().expect("it was put there") = (loose.code.len(), may);
                    let offset = loose.code.len() as u32 + 1;
                    loose.code.extend([0xe8, 0, 0, 0, 0]);
                    let to = Callee::Unit(random.below(2) as u32);
                    loose.calls.push(Call { offset, to });
                } else {
                    loose.code.extend(&kinds[random.below(kinds.len())]);
                }
            }
            loose.cuts.push((loose.code.len(), May::Stay));
            loose.code.extend(vec![0x46; long + random.below(20)]);
            for _ in 0..random.below(3) {
                let to = random.below(blocks);
                loose
                    .code
                    .extend([0x0f, 0x80 | random.below(16) as u8, 0, 0, 0, 0]);
                loose.jumps.push((loose.code.len() - 4, to));
            }
            // It goes on in the next one, or somewhere else, or ends.
            match random.below(4) {
                0 if block + 1 < blocks => {}
                0 | 1 => {
                    loose.code.push(0xc3);
                    loose.stops.push(loose.code.len());
                }
                _ => {
                    let to = random.below(blocks);
                    loose.code.extend([0xe9, 0, 0, 0, 0]);
                    loose.jumps.push((loose.code.len() - 4, to));
                }
            }
        }
        loose.cold = loose.cold.min(loose.code.len());
        loose.cuts.retain(|(at, _)| *at >= loose.cold);
        loose.stops.retain(|at| *at > loose.cold);
        Made { loose, blocks }
    }

    /// What is passed from a place on, one byte after another, until the code
    /// returns or for so long. Whether a jump that asks is taken goes by what
    /// it asks and by what was passed so far, as flags do, and by `flags`.
    fn walked(
        code: &[u8],
        calls: &[Call],
        from: usize,
        goes: &dyn Fn(usize) -> Option<usize>,
        flags: u64,
    ) -> Vec<u8> {
        let holds = |cc: u8, passed: &[u8]| {
            let mut all = Quick(flags);
            all.write_usize(passed.len());
            all.write_u32(u32::from(cc >> 1));
            (all.finish() >> 20 & 1 != 0) != (cc & 1 != 0)
        };
        let four = |at: usize| i32::from_le_bytes(code[at..at + 4].try_into().expect("four"));
        let on = |at: usize, away: i64| (at as i64 + away) as usize;
        let (mut at, mut back, mut passed) = (from, Vec::new(), Vec::new());
        // A way that goes round for ever is passed for so long, and one that
        // passes nothing on its way round for so many steps.
        for _ in 0..50_000 {
            if passed.len() > 500 {
                break;
            }
            match code[at] {
                0x0f if code[at + 1] >> 4 == 8 => {
                    let taken = holds(code[at + 1] & 15, &passed);
                    let to = goes(at + 2).unwrap_or_else(|| on(at + 6, four(at + 2).into()));
                    at = if taken { to } else { at + 6 };
                }
                byte if byte >> 4 == 7 => {
                    let taken = holds(byte & 15, &passed);
                    let to = on(at + 2, (code[at + 1] as i8).into());
                    at = if taken { to } else { at + 2 };
                }
                0xe9 => at = goes(at + 1).unwrap_or_else(|| on(at + 5, four(at + 1).into())),
                0xeb => at = on(at + 2, (code[at + 1] as i8).into()),
                0xe8 => match calls.iter().find(|call| call.offset as usize == at + 1) {
                    // One of its own, by the name of what it calls.
                    Some(call) => {
                        let Callee::Unit(n) = call.to else {
                            unreachable!()
                        };
                        // The stack is where every call finds it.
                        assert_eq!(back.len() % 2, 0, "a call from within a run");
                        passed.push(0x80 + n as u8);
                        at += 5;
                    }
                    None => {
                        back.push(at + 5);
                        at = on(at + 5, four(at + 1).into());
                    }
                },
                // A run that calls takes a word first, and gives it back.
                0x55 => {
                    back.push(usize::MAX);
                    at += 1;
                }
                0x5d => {
                    assert_eq!(back.pop(), Some(usize::MAX));
                    at += 1;
                }
                0xc3 => match back.pop() {
                    Some(to) => at = to,
                    None => {
                        passed.push(0xc3);
                        return passed;
                    }
                },
                byte => {
                    passed.push(byte);
                    at += 1;
                }
            }
        }
        passed.truncate(500);
        passed
    }

    /// A run with a call in it takes a word of the stack first, so that the
    /// call finds the stack where every call does: in a loop as outside of
    /// one. Three times the same thirty bytes with a call, cold, are one run.
    #[test]
    fn a_run_with_a_call_takes_a_word_wherever_it_lies() {
        for may in [May::Call, May::TurnCall] {
            let mut loose = Loose {
                code: vec![0xc3],
                labels: vec![0],
                cold: 1,
                stops: vec![1],
                ..Loose::default()
            };
            for n in 0..3u8 {
                loose.cuts.push((loose.code.len(), may));
                loose.code.extend([0x48; 26]);
                let offset = loose.code.len() as u32 + 1;
                loose.code.extend([0xe8, 0, 0, 0, 0]);
                loose.calls.push(Call {
                    offset,
                    to: Callee::Unit(0),
                });
                // And something of its own behind each, that stays.
                loose.cuts.push((loose.code.len(), May::Stay));
                loose.code.extend([0x50 + n; 3]);
            }
            loose.code.push(0xc3);
            loose.stops.push(loose.code.len());
            let (code, calls, below) = laid(&loose).expect("laid");
            assert_eq!(calls.len(), 1, "{may:?}: one run, called three times");
            assert_eq!(below, 16, "{may:?}: the way back and a word");
            assert!(code.len() < loose.code.len(), "{may:?}");
        }
    }

    /// Four times the same bytes, cold, are there once and called if they are so
    /// many, and stay where they are if there is one byte less.
    #[test]
    fn a_run_is_called_from_so_many_bytes_on() {
        for (may, least) in [(May::Run, LEAST), (May::Turn, IN_A_LOOP)] {
            for (bytes, is_called) in [(least - 1, false), (least, true)] {
                let mut loose = Loose {
                    code: vec![0xc3],
                    labels: vec![0],
                    cold: 1,
                    stops: vec![1],
                    ..Loose::default()
                };
                for n in 0..4u8 {
                    loose.cuts.push((loose.code.len(), may));
                    loose.code.extend(vec![0x48; bytes]);
                    // And something of its own behind each, that stays.
                    loose.cuts.push((loose.code.len(), May::Stay));
                    loose.code.extend([0x50 + n; 3]);
                }
                loose.code.push(0xc3);
                loose.stops.push(loose.code.len());
                let (_, _, below) = laid(&loose).expect("laid");
                assert_eq!(below > 0, is_called, "{bytes} bytes, {may:?}");
            }
        }
    }

    #[test]
    fn code_that_is_laid_down_does_what_it_did() {
        let (mut before, mut after, mut runs) = (0, 0, 0);
        for seed in 0..3000 {
            let mut random = Random::new(seed);
            let Made { loose, blocks } = made(&mut random);
            // The blocks are told apart by a table, which every one is in.
            let mut with_table = loose;
            let at = with_table.code.len();
            with_table.code.extend([0x46, 0, 0, 0, 0, 0xc3]);
            with_table.cuts.push((at, May::Stay));
            with_table.stops.push(with_table.code.len());
            with_table.tables.push((at + 1, (0..blocks).collect()));
            let (code, calls, below) = laid(&with_table).expect("laid down");
            let field = code.len() - 4 * blocks;
            let place = |block: usize| {
                let word = &code[field + 4 * block..][..4];
                (field as i64 + i64::from(i32::from_le_bytes(word.try_into().expect("four"))))
                    as usize
            };
            let goes = |at: usize| {
                let jump = with_table.jumps.iter().find(|(field, _)| *field == at);
                jump.map(|(_, to)| with_table.labels[*to])
            };
            for block in 0..blocks {
                for _ in 0..4 {
                    let flags = random.word();
                    let from = with_table.labels[block];
                    let was = walked(&with_table.code, &with_table.calls, from, &goes, flags);
                    let is = walked(&code, &calls, place(block), &|_| None, flags);
                    assert_eq!(was, is, "seed {seed}, block {block}, {flags:x}");
                }
            }
            before += with_table.code.len();
            after += field;
            runs += usize::from(below > 0);
        }
        println!("{before} bytes are {after}, {runs} with runs");
        assert!(after < before, "{after} of {before}");
        assert!(runs > 300, "{runs}");
    }
}
