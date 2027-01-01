// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Which variables live in registers, loop by loop, decided before the first
//! byte is made (decision 0011, section 4).
//!
//! A loop is a set of blocks that all reach each other, entered wherever it
//! is entered. Inside of one, without the block it is laid out from, there
//! may be others: those are the loops inside. A block belongs to the
//! innermost one it is in, and the blocks of one loop have the same
//! variables in the same registers. That is a [`Region`]. Region 0 is the
//! code in no loop.
//!
//! **Innermost first.** A loop gives its registers to the variables it uses
//! most, a use in a loop inside counting for more. One that a loop inside
//! gave a register has it here too where it can be, so that nothing is moved
//! between the two. A register nobody asked for inside carries what the loop
//! around has in it.
//!
//! **In a loop that has none inside, a use is what a register saves in a
//! turn** (decision 0052). A processor reads three words a cycle, and a loop
//! over lists does little else, so a word of the frame that is read once a
//! turn is worth a register that is left. One that says where something lies
//! is waited for by whoever reads there, and so is one that was just
//! written: those are worth more. One that only a way that hardly ever runs
//! asks for is worth nothing, since it's read there.
//!
//! **The code in no loop comes last.** It runs once each time the function is
//! entered, and from the place it is entered at. So a register has to be worth
//! its store and its load there ([`WORTH`]), and it is one that no loop has
//! for another variable.
//!
//! **What hardly ever runs is no use.** What is counted is what the warm
//! blocks do. A cold block that only one region leads to has that region's
//! registers, so that it reads a variable where it is. It may be in a loop around that
//! one: a way out of a loop that goes on in the one around.
//!
//! **What all bodies have in common has registers of its own**, if the machine has some
//! for that ([`Bodies`]): the context, the frame, the steps and the record. Whoever calls a
//! body has them there, and so does the body that is called. A loop in which none is called
//! may have those registers for its own variables, but for the steps', behind all the others
//! that a call leaves as they were.
//!
//! **Which registers there are** is each machine's to say ([`Machine`]), and
//! nothing else here is any machine's.

use std::ops::Range;

use super::known::{Known, Meets};
use super::lists::Lists;
use crate::ir::{Block, Function, Op, Step, Type, Variable, COMMON, COMMON_STEPS};

/// A register of either kind by one number, which is its back end's: the
/// general ones first, and the float ones behind them.
pub(super) type Any = u8;

/// What this pass knows of a machine: the registers its variables may have,
/// each list with the one that is taken first at its start.
#[derive(Debug)]
pub(super) struct Machine {
    /// General registers a call leaves as they were. One costs the function
    /// a store and a load.
    pub kept: &'static [Any],
    /// General registers that a call may use, and that values live in where
    /// no variable does. One costs a store and a load around each call.
    pub lost: &'static [Any],
    /// Float registers a call leaves as they were.
    pub float_kept: &'static [Any],
    /// Float registers that a call may use.
    pub float_lost: &'static [Any],
    /// How one body calls another, if that isn't by the system's convention.
    pub bodies: Option<&'static Bodies>,
}

/// Which registers bodies have for what goes from one to another
/// ([`crate::ir::Signature::of_a_body`]). This is the whole of their convention, beside that a
/// body leaves the registers of [`Machine::kept`] as they were.
#[derive(Debug)]
pub(super) struct Bodies {
    /// For what all of them have in common, in its order: some of those that a call leaves as
    /// they were. When a body comes back they are what they were when it was called, but for the
    /// steps, which are those that are left then.
    pub common: [Any; COMMON],
    /// For a body's own words, the first ones.
    pub words: &'static [Any],
}

impl Machine {
    /// The registers of what all bodies have in common, each with the variable of `f` that has it
    /// there. There are none if `f` is no body, or if the machine has none.
    pub fn common(&self, f: &Function) -> Vec<(Variable, Any)> {
        match (self.bodies, f.common()) {
            (Some(bodies), Some(all)) => all.into_iter().zip(bodies.common).collect(),
            _ => Vec::new(),
        }
    }

    /// The registers of one kind in the order a loop takes them: none that a
    /// call may use where one is made in every turn, the ones it leaves first
    /// where one is made now and then, and last where none is.
    /// Of the general ones it leaves these are free.
    fn pool(
        &self,
        free: &[Any],
        float: bool,
        (in_every_turn, now_and_then): (bool, bool),
    ) -> Vec<Any> {
        let (kept, lost) = match float {
            true => (self.float_kept, self.float_lost),
            false => (free, self.lost),
        };
        match (in_every_turn, now_and_then) {
            (true, _) => kept.to_vec(),
            (_, true) => [kept, lost].concat(),
            _ => [lost, kept].concat(),
        }
    }
}

/// [`WORTH`], or what a test says it is on this thread: with one block, most
/// functions have such registers, and as many as there are.
fn worth() -> u32 {
    #[cfg(test)]
    if let Some(blocks) = tests::WORTH_HERE.get() {
        return blocks;
    }
    WORTH
}

/// How often a loop inside is taken to turn for one turn of the one around.
const TURNS: u32 = 8;

/// In how many warm blocks in no loop a variable is used, for each place the
/// function can be entered at, where it is worth a register there: a store and
/// a load, against a load in each block that does not have it from the one
/// before.
const WORTH: u32 = 8;

/// The same for a register that a loop has the variable in: it is stored and
/// loaded already.
const WORTH_KEEPING: u32 = 2;

/// What a register for a variable saves where a loop that has none inside
/// reads it for a step that runs, where that reads or writes memory there,
/// and where the loop writes the variable.
const ASKED: u32 = 1;
const ADDRESS: u32 = 2;
const WRITTEN: u32 = 2;

#[derive(Clone, Default, Debug)]
pub(super) struct Region {
    /// The variables that have a register here.
    pub kept: Vec<(Variable, Any)>,
    /// Those of them whose home may not have what the register has.
    pub stale: Vec<Variable>,
    /// The registers that several of them have, a bit each.
    shared: u64,
}

impl Region {
    pub fn register(&self, var: Variable) -> Option<Any> {
        let found = self.kept.iter().find(|(x, _)| *x == var);
        found.map(|(_, r)| *r)
    }

    pub fn has(&self, r: Any) -> bool {
        self.kept.iter().any(|(_, x)| *x == r)
    }

    /// Whether several variables have the register here: only then is
    /// there anything for an emitter to look at ([`TOGETHER`]).
    pub fn shares(&self, r: Any) -> bool {
        self.shared >> r & 1 != 0
    }
}

pub(super) struct Regions {
    /// For each block its region.
    pub of: Vec<usize>,
    pub all: Vec<Region>,
    /// The blocks laid out first of the loops that have none inside.
    pub inner: Vec<Block>,
    /// For each variable whether it has its register together with another one in some loop.
    shares: Vec<bool>,
}

/// Variables that have one register in a loop, because never two of them are
/// asked for at one place.
struct Shared {
    all: Vec<Variable>,
    /// Whom they meet.
    meets: Meets,
    /// What they weigh together.
    weight: u32,
    float: bool,
    /// They are asked for behind a call that runs: all of them, or none.
    over_a_call: bool,
    /// The one of it shares with nobody.
    alone: bool,
}

/// How often the steps of each block read and write each variable, or what a register for it
/// saves there.
struct Touches {
    of: Vec<Range<usize>>,
    all: Vec<(Variable, u32)>,
}

impl Touches {
    fn none(blocks: usize) -> Touches {
        Touches {
            of: vec![0..0; blocks],
            all: Vec::new(),
        }
    }

    fn of(&self, block: Block) -> &[(Variable, u32)] {
        &self.all[self.of[block.index()].clone()]
    }

    /// So much more in the block whose own begin at `from`, which is the last one so far.
    fn add(&mut self, from: usize, var: Variable, more: u32) {
        match self.all[from..].iter_mut().find(|(x, _)| *x == var) {
            Some((_, n)) => *n += more,
            None => self.all.push((var, more)),
        }
    }
}

/// What a loop wants registers for.
struct Wants {
    /// The variables, each with how much it's used, the most used first.
    wanted: Vec<(Variable, u32)>,
    /// Whether a call is made in every turn, whichever way it goes, and whether one is made
    /// now and then.
    in_every_turn: bool,
    now_and_then: bool,
    /// Whether a body is called in every turn.
    calls_a_body: bool,
}

/// A loop: the region its own blocks are.
struct Loop {
    around: usize,
    depth: u32,
    /// Its blocks, with those of the loops inside.
    blocks: Vec<Block>,
}

/// What every refusal begins with where an emitter finds that variables with
/// one register are not apart after all: a defect of [`Known::lives`], found
/// before any code of it ran.
pub(super) const TOGETHER: &str = "two variables in one register: ";

/// Such a refusal.
pub(super) fn together(what: String) -> String {
    format!("{TOGETHER}{what}")
}

/// Whether a defect is one, however much was said in front of it.
pub(super) fn is_together(defect: &str) -> bool {
    defect.contains(TOGETHER)
}

impl Regions {
    pub fn of(f: &Function, known: &Known, machine: &Machine) -> Regions {
        Regions::with(f, known, machine, true)
    }

    /// The same with a register for each variable alone: what there is to
    /// fall back on where registers that are shared were refused
    /// ([`TOGETHER`]). No such refusal can come of it.
    pub fn apart(f: &Function, known: &Known, machine: &Machine) -> Regions {
        Regions::with(f, known, machine, false)
    }

    /// Whether the variable has its register together with another one in some loop. Then its life
    /// is what [`Known::lives`] says, and nothing is in its place that isn't known there.
    pub fn shares(&self, var: Variable) -> bool {
        self.shares[var.index()]
    }

    fn with(f: &Function, known: &Known, machine: &Machine, shared: bool) -> Regions {
        let mut of = vec![0; f.blocks()];
        // Region 0 is no loop, but the loops outermost lie in it.
        let mut loops = vec![Loop {
            around: 0,
            depth: 0,
            blocks: Vec::new(),
        }];
        let mut circles = Circles::of(known);
        let mut open = vec![(known.order.clone(), 0)];
        while let Some((blocks, around)) = open.pop() {
            for one in circles.among(&blocks) {
                let region = loops.len();
                one.iter().for_each(|block| of[block.index()] = region);
                // Without the block that is laid out first none of its own
                // turns are left, and those of the loops inside are.
                let first = one.iter().min_by_key(|block| known.place[block.index()]);
                let first = *first.expect("a loop has a block");
                let inside = one.iter().copied().filter(|block| *block != first);
                open.push((inside.collect(), region));
                loops.push(Loop {
                    around,
                    depth: loops[around].depth + 1,
                    blocks: one,
                });
            }
        }
        let around: Vec<usize> = loops.iter().map(|one| one.around).collect();
        let inner = loops.iter().enumerate().skip(1);
        let inner = inner.filter(|(n, _)| !around.contains(n));
        let inner = inner.filter_map(|(_, one)| {
            let warm = one.blocks.iter().filter(|block| !f.is_cold(**block));
            warm.min_by_key(|block| known.place[block.index()]).copied()
        });
        let mut this = Regions {
            all: vec![Region::default(); loops.len()],
            of,
            inner: inner.collect(),
            shares: vec![false; f.variables().len()],
        };
        this.give_out(f, known, &loops, machine, shared);
        for region in &mut this.all {
            let mut once = 0u64;
            for (_, r) in &region.kept {
                region.shared |= once & 1 << r;
                once |= 1 << r;
            }
            for (var, _) in region.kept.iter().filter(|(_, r)| region.shares(*r)) {
                this.shares[var.index()] = true;
            }
        }
        debug_assert!(
            shared || !this.shares.contains(&true),
            "two variables have one register where each is to have its own"
        );
        if this.all.iter().any(|region| !region.kept.is_empty()) {
            this.cold_ones(f, known, &around);
            this.find_stale(f, known);
        }
        this
    }

    /// Give each loop's registers out, the innermost loops first.
    fn give_out(
        &mut self,
        f: &Function,
        known: &Known,
        loops: &[Loop],
        machine: &Machine,
        shared: bool,
    ) {
        // How often each block's steps read and write each variable, and
        // whether a call in it leaves few registers as they were.
        let mut touches = Touches::none(f.blocks());
        let mut calls = vec![false; f.blocks()];
        let mut bodies = vec![false; f.blocks()];
        for block in &known.order {
            let from = touches.all.len();
            for at in f.steps_of(*block).filter(|at| !known.idle[*at]) {
                let step = f.step(at).0;
                if let Step::Read(var) | Step::Write(var, _) = step {
                    touches.add(from, *var, 1);
                } else if let Some(sig) = f.calls_by(step) {
                    calls[block.index()] |= !sig.keeps_registers;
                    bodies[block.index()] |= sig.is_a_body;
                }
            }
            touches.of[block.index()] = from..touches.all.len();
        }

        let mut has_loops = vec![false; loops.len()];
        for one in &loops[1..] {
            has_loops[one.around] = true;
        }
        let saves = self.saves(f, known, &has_loops);

        let mut order: Vec<usize> = (1..loops.len()).collect();
        order.sort_by_key(|n| std::cmp::Reverse(loops[*n].depth));
        let mut wants: Vec<Wants> = Vec::with_capacity(order.len());
        let mut marks = vec![0; f.blocks()];
        let mut asked = vec![false; f.variables().len()];
        let mut weight = vec![0u32; f.variables().len()];
        for region in &order {
            let own = &loops[*region];
            weight.fill(0);
            // One use costs a loop around others a load now and then. A register for it costs that
            // as well.
            let (uses, least) = match has_loops[*region] {
                true => (&touches, 2),
                false => (&saves, 1),
            };
            let mut now_and_then = false;
            let mut calls_a_body = false;
            for block in &own.blocks {
                let n = block.index();
                now_and_then |= calls[n];
                if f.is_cold(*block) {
                    continue;
                }
                calls_a_body |= bodies[n];
                let deeper = loops[self.of[n]].depth - own.depth;
                let turns = TURNS.pow(deeper.min(4));
                for (var, count) in uses.of(*block) {
                    weight[var.index()] += count * turns;
                }
            }
            let all = (0u32..).map(crate::ir::variable).zip(&weight);
            let mut wanted: Vec<(Variable, u32)> = all
                .map(|(var, weight)| (var, *weight))
                .filter(|(_, weight)| *weight >= least)
                .collect();
            wanted.sort_by_key(|(_, weight)| std::cmp::Reverse(*weight));
            wanted.iter().for_each(|(var, _)| asked[var.index()] = true);
            let in_every_turn = now_and_then
                && Self::calls_in_every_turn(f, known, (*region, own), &calls, &mut marks);
            wants.push(Wants {
                wanted,
                in_every_turn,
                now_and_then,
                calls_a_body,
            });
        }

        let common = machine.common(f);
        let its_own = |var: Variable| common.iter().find(|(x, _)| *x == var).map(|(_, r)| *r);
        // Whose lives meet is asked of those alone, and where a loop is.
        let lives = (loops.len() > 1).then(|| known.lives(f, |var| asked[var.index()]));
        for (region, wants) in order.into_iter().zip(wants) {
            let Wants {
                wanted,
                in_every_turn,
                now_and_then,
                calls_a_body,
            } = wants;
            // What bodies have in common stays where it is in a loop that calls one. Any other may
            // have those registers for its own variables, but for the steps': behind the rest of
            // those that a call leaves as they were, and first the ones that it has no use for.
            let is_common = |r: &Any| common.iter().any(|(_, x)| x == r);
            let mut free: Vec<Any> = machine.kept.to_vec();
            free.retain(|r| !is_common(r));
            if !calls_a_body {
                let is_wanted = |var: Variable| wanted.iter().any(|(x, _)| *x == var);
                let lent = common
                    .iter()
                    .enumerate()
                    .filter(|(n, _)| *n != COMMON_STEPS);
                let mut lent: Vec<(bool, Any)> =
                    lent.map(|(_, (var, r))| (is_wanted(*var), *r)).collect();
                lent.sort_by_key(|(is_wanted, _)| *is_wanted);
                free.extend(lent.into_iter().map(|(_, r)| r));
            }
            // Variables whose lives never meet share a register: each joins
            // the first set whose members it meets none of, the most used
            // first, and a set weighs what its members do together. One that
            // is written once and is the same everywhere is asked for
            // everywhere, and shares with none.
            let lives = lives.as_ref().expect("reckoned where a loop is");
            let mut sets: Vec<Shared> = Vec::new();
            for (var, weight) in wanted {
                let float = f.variables()[var.index()] == Type::F64;
                let over_a_call = lives.over_a_call(var);
                let alone = known.steady[var.index()];
                let fits = |set: &Shared| {
                    #[cfg(test)]
                    if shared && tests::MEET_AND_SHARE.get() {
                        return set.float == float && set.over_a_call == over_a_call;
                    }
                    shared
                        && !alone
                        && !set.alone
                        && set.float == float
                        && set.over_a_call == over_a_call
                        && !set.meets.any(lives, var)
                };
                let set = match sets.iter().position(fits) {
                    Some(set) => &mut sets[set],
                    None => {
                        sets.push(Shared {
                            all: Vec::new(),
                            meets: Meets::default(),
                            weight: 0,
                            float,
                            over_a_call,
                            alone,
                        });
                        sets.last_mut().expect("just put there")
                    }
                };
                set.all.push(var);
                set.meets.add(lives, var);
                set.weight += weight;
            }
            sets.sort_by_key(|set| std::cmp::Reverse(set.weight));

            // A register that a call leaves as it was costs the function a
            // store and a load. One that it does not costs that around the
            // call, so none where one is made in every turn: but for a
            // variable that no call that runs finds asked for, which such a
            // register costs nothing. Where the others want all of those a
            // call leaves, it takes of the rest first.
            let ints = machine.pool(&free, false, (in_every_turn, now_and_then));
            let floats = machine.pool(&free, true, (in_every_turn, now_and_then));
            let over = |float: bool| {
                let over = sets
                    .iter()
                    .filter(|set| set.float == float && set.over_a_call);
                over.count()
            };
            let short = |float: bool| {
                let (kept, lost) = match float {
                    true => (machine.float_kept, machine.float_lost),
                    false => (&free[..], machine.lost),
                };
                match over(float) >= kept.len() {
                    true => [lost, kept].concat(),
                    false => [kept, lost].concat(),
                }
            };
            let (short_ints, short_floats) = (short(false), short(true));
            let inside: Vec<usize> = (1..loops.len())
                .filter(|n| loops[*n].around == region)
                .collect();
            let mut given: Vec<(Variable, Any)> = match calls_a_body {
                true => common.clone(),
                false => Vec::new(),
            };
            let mut taken: Vec<Any> = given.iter().map(|(_, r)| *r).collect();
            for set in &sets {
                if set
                    .all
                    .iter()
                    .any(|var| given.iter().any(|(x, _)| x == var))
                {
                    continue;
                }
                let pool = match (set.float, set.over_a_call || !in_every_turn) {
                    (true, true) => &floats,
                    (false, true) => &ints,
                    (true, false) => &short_floats,
                    (false, false) => &short_ints,
                };
                let free = |r: &Any| !taken.contains(r);
                let own = set.all.iter().find_map(|var| its_own(*var).filter(free));
                let same = own.or_else(|| {
                    set.all.iter().find_map(|var| {
                        let inner = inside.iter().find_map(|n| self.all[*n].register(*var));
                        inner.filter(|r| pool.contains(r) && free(r))
                    })
                });
                // One that no loop inside has for another variable.
                let alone = |r: &Any| inside.iter().all(|n| !self.all[*n].has(*r));
                let found = same
                    .or_else(|| pool.iter().copied().find(|r| free(r) && alone(r)))
                    .or_else(|| pool.iter().copied().find(free));
                if let Some(r) = found {
                    taken.push(r);
                    given.extend(set.all.iter().map(|var| (*var, r)));
                }
            }
            self.give(region, given, loops, inside);
        }
        self.give_the_rest(f, known, loops, machine, &touches);
    }

    /// Whether no turn of a loop goes round without one of the `calls`, one for each block, by
    /// ways that run. Each of its turns goes through the block that is laid out first, but for
    /// those of the loops inside.
    /// (`marks` has a number for each block, none of which is this loop's.)
    fn calls_in_every_turn(
        f: &Function,
        known: &Known,
        (region, own): (usize, &Loop),
        calls: &[bool],
        marks: &mut [usize],
    ) -> bool {
        let first = own.blocks.iter().min_by_key(|b| known.place[b.index()]);
        let Some(first) = first.filter(|first| !calls[first.index()]) else {
            return true;
        };
        // One for a block where a turn can go on, and any other once it has.
        for block in &own.blocks {
            if !f.is_cold(*block) && !calls[block.index()] {
                marks[block.index()] = region;
            }
        }
        let (mut open, mut goes_round) = (vec![*first], false);
        while let Some(block) = open.pop() {
            known.each_way(f, block, |to| {
                goes_round |= to == *first;
                if marks[to.index()] == region {
                    marks[to.index()] = 0;
                    open.push(to);
                }
            });
        }
        !goes_round
    }

    /// What a register for each variable saves in each block that runs of the loops that have none
    /// inside.
    fn saves(&self, f: &Function, known: &Known, has_loops: &[bool]) -> Touches {
        let mut saves = Touches::none(f.blocks());
        let is_own = |block: &&Block| {
            let region = self.of[block.index()];
            region != 0 && !has_loops[region] && !f.is_cold(**block)
        };
        let own: Vec<Block> = known.order.iter().filter(is_own).copied().collect();
        let steps = |block: &Block| f.steps_of(*block).filter(|at| !known.idle[*at]);
        // Who asks for each value there.
        let mut asked = vec![0; f.values()];
        for at in own.iter().flat_map(steps) {
            let step = f.step(at).0;
            step.each_use(|v| asked[v.index()] = asked[v.index()].max(ASKED));
            let places = match step {
                Step::Op(Op::LoadBy(_, at, by, _)) => [Some(*at), Some(*by)],
                Step::Op(
                    Op::Load(_, at, _)
                    | Op::Load16(at, _)
                    | Op::Load32(at, _)
                    | Op::Store(_, at, _)
                    | Op::AddTo(at, ..)
                    | Op::AddToCmp(_, at, ..),
                ) => [Some(*at), None],
                _ => [None; 2],
            };
            let places = places.into_iter().flatten();
            places.for_each(|at| asked[at.index()] = ADDRESS);
        }
        // A value that was read further up lies in a register until something else wants that. So
        // each block that asks for it is as good as one that reads the variable itself.
        let mut read: Vec<Option<(Variable, Block)>> = vec![None; f.values()];
        for block in &own {
            for at in steps(block) {
                if let (Step::Read(var), makes) = f.step(at) {
                    read[makes.start as usize] = Some((*var, *block));
                }
            }
        }
        let mut again: Vec<(Variable, u32)> = Vec::new();
        for block in own {
            let from = saves.all.len();
            again.clear();
            for at in steps(&block) {
                f.step(at).0.each_use(|v| {
                    let from_above = read[v.index()].filter(|(_, by)| *by != block);
                    if let Some((var, _)) = from_above {
                        match again.iter_mut().find(|(of, _)| *of == var) {
                            Some((_, most)) => *most = asked[v.index()].max(*most),
                            None => again.push((var, asked[v.index()])),
                        }
                    }
                });
            }
            for (var, more) in &again {
                saves.add(from, *var, *more);
            }
            for at in steps(&block) {
                let (var, more) = match f.step(at) {
                    (Step::Read(var), makes) => (*var, asked[makes.start as usize]),
                    (Step::Write(var, _), _) => (*var, WRITTEN),
                    _ => continue,
                };
                saves.add(from, var, more);
            }
            saves.of[block.index()] = from..saves.all.len();
        }
        saves
    }

    /// The registers of `region`, and of the loops `inside` it: what one of
    /// those has no use for stays where it is.
    fn give(
        &mut self,
        region: usize,
        given: Vec<(Variable, Any)>,
        loops: &[Loop],
        inside: Vec<usize>,
    ) {
        let mut open = inside;
        while let Some(n) = open.pop() {
            open.extend((1..loops.len()).filter(|inner| loops[*inner].around == n));
            // A register the loop inside has for a variable of its own stays
            // that one's. Another carries what it does here, all who share it.
            let inner = &mut self.all[n];
            let own: Vec<Any> = inner.kept.iter().map(|(_, r)| *r).collect();
            for (var, r) in &given {
                if inner.register(*var).is_none() && !own.contains(r) {
                    inner.kept.push((*var, *r));
                }
            }
        }
        self.all[region].kept = given;
    }

    /// Registers for the code in no loop, of those a call leaves as they were.
    fn give_the_rest(
        &mut self,
        f: &Function,
        known: &Known,
        loops: &[Loop],
        machine: &Machine,
        touches: &Touches,
    ) {
        let Some(first) = known.order.first() else {
            return;
        };
        let mut places = 0;
        known.each_way(f, *first, |_| places += 1);
        let places = places.max(1);
        let mut blocks = vec![0u32; f.variables().len()];
        let own = known
            .order
            .iter()
            .filter(|block| self.of[block.index()] == 0);
        for block in own.filter(|block| !f.is_cold(**block)) {
            for (var, _) in touches.of(*block) {
                blocks[var.index()] += 1;
            }
        }
        let inside: Vec<usize> = (1..loops.len()).filter(|n| loops[*n].around == 0).collect();
        let mut wanted: Vec<Variable> = (0..blocks.len() as u32)
            .map(crate::ir::variable)
            .filter(|var| blocks[var.index()] >= worth().min(WORTH_KEEPING) * places)
            .collect();
        wanted.sort_by_key(|var| std::cmp::Reverse(blocks[var.index()]));
        // What bodies have in common has its registers here whether it's used or not: a function
        // comes back from here.
        let mut given = machine.common(f);
        for var in wanted {
            if given.iter().any(|(x, _)| *x == var) {
                continue;
            }
            let pool = match f.variables()[var.index()] {
                Type::F64 => machine.float_kept,
                _ => machine.kept,
            };
            let free = |r: &Any| given.iter().all(|(_, x)| x != r);
            let same = inside.iter().find_map(|n| self.all[*n].register(var));
            let same = same.filter(|r| pool.contains(r) && free(r));
            let alone = |r: &Any| self.all.iter().all(|region| !region.has(*r));
            let worth = blocks[var.index()] >= worth() * places;
            let own = || pool.iter().copied().find(|r| free(r) && alone(r));
            if let Some(r) = same.or_else(|| worth.then(own).flatten()) {
                given.push((var, r));
            }
        }
        self.give(0, given, loops, inside);
    }

    /// A cold block in no loop, or in one that has others inside, has the registers of
    /// the only region that leads to it. So has the next one, and the one behind that: a
    /// way out of a loop can be hundreds of blocks long, so each block is looked at when
    /// the last one that leads to it has its region, and not before. `around` says of
    /// each region which one it lies in.
    fn cold_ones(&mut self, f: &Function, known: &Known, around: &[usize]) {
        /// More than one region leads there.
        const MANY: usize = usize::MAX;
        /// The one region that leads to a block, or `MANY`, and by how many ways it
        /// is entered from blocks of which nobody knows yet.
        type From = (Option<usize>, u32);
        fn is_from((from, _): &mut From, region: usize) {
            *from = match *from {
                None => Some(region),
                Some(other) if other == region => Some(region),
                Some(_) => Some(MANY),
            };
        }
        let mut from: Vec<From> = vec![(None, 0); self.of.len()];
        let has_others = |region: usize| (1..around.len()).any(|n| around[n] == region);
        let has_others: Vec<bool> = (0..around.len()).map(has_others).collect();
        let mut open = vec![false; self.of.len()];
        for block in &known.order {
            let region = self.of[block.index()];
            open[block.index()] = region == 0 || has_others[region] && f.is_cold(*block);
            known.each_way(f, *block, |to| match open[block.index()] {
                true => from[to.index()].1 += 1,
                false => is_from(&mut from[to.index()], region),
            });
        }
        let only = |from: &[From], open: &[bool], block: Block| match from[block.index()] {
            (Some(region), 0) if region != MANY && open[block.index()] => {
                f.is_cold(block).then_some(region)
            }
            _ => None,
        };
        let mut next: Vec<Block> = known.order.clone();
        while let Some(block) = next.pop() {
            let Some(region) = only(&from, &open, block) else {
                continue;
            };
            self.of[block.index()] = region;
            open[block.index()] = false;
            known.each_way(f, block, |to| {
                from[to.index()].1 -= 1;
                is_from(&mut from[to.index()], region);
                next.push(to);
            });
        }
    }

    /// Whose home does not have what the register has: a variable written
    /// here, or one that came here in its register from where it is so. What all
    /// bodies have in common came to the function in its registers.
    fn find_stale(&mut self, f: &Function, known: &Known) {
        let first = &mut self.all[self.of[known.order[0].index()]];
        let common = f.common().into_iter().flatten();
        let common: Vec<Variable> = common.filter(|v| first.register(*v).is_some()).collect();
        first.stale.extend(common);
        let mut ways = Vec::new();
        for block in &known.order {
            let region = self.of[block.index()];
            known.each_way(f, *block, |to| {
                let to = self.of[to.index()];
                if to != region && !ways.contains(&(region, to)) {
                    ways.push((region, to));
                }
            });
            for at in f.steps_of(*block).filter(|at| !known.idle[*at]) {
                if let Step::Write(var, _) = f.step(at).0 {
                    let own = &mut self.all[region];
                    if own.register(*var).is_some() && !own.stale.contains(var) {
                        own.stale.push(*var);
                    }
                }
            }
        }
        loop {
            let mut changed = false;
            for (from, to) in &ways {
                for var in self.all[*from].stale.clone() {
                    let own = &mut self.all[*to];
                    if own.register(var).is_some() && !own.stale.contains(&var) {
                        own.stale.push(var);
                        changed = true;
                    }
                }
            }
            if !changed {
                return;
            }
        }
    }
}

/// Finds the sets of blocks that all reach each other by ways among them, one block alone only
/// where it goes on in itself (Tarjan).
struct Circles<'a> {
    /// Where each block goes on.
    ways: &'a Lists<Block>,
    /// For each block in which order it was come to, or `NEW`, and the least of those that it leads
    /// back to.
    number: Vec<u32>,
    low: Vec<u32>,
    /// Whether it's one of the blocks that are asked about, and whether its set isn't whole yet.
    inside: Vec<bool>,
    waits: Vec<bool>,
}

impl Circles<'_> {
    const NEW: u32 = u32::MAX;

    fn of(known: &Known) -> Circles<'_> {
        let blocks = known.ways.len();
        Circles {
            ways: &known.ways,
            number: vec![0; blocks],
            low: vec![0; blocks],
            inside: vec![false; blocks],
            waits: vec![false; blocks],
        }
    }

    /// Those among these blocks.
    fn among(&mut self, blocks: &[Block]) -> Vec<Vec<Block>> {
        let Circles {
            ways,
            number,
            low,
            inside,
            waits,
        } = self;
        for block in blocks {
            number[block.index()] = Self::NEW;
            inside[block.index()] = true;
        }
        let (mut next, mut found, mut stack) = (0, Vec::new(), Vec::new());
        // Each with the ways of it that nobody went yet: the last one is the next.
        let mut open: Vec<(Block, usize)> = Vec::new();
        for start in blocks {
            if number[start.index()] != Self::NEW {
                continue;
            }
            let mut enter = Some(*start);
            loop {
                if let Some(block) = enter.take() {
                    number[block.index()] = next;
                    low[block.index()] = next;
                    next += 1;
                    stack.push(block);
                    waits[block.index()] = true;
                    open.push((block, ways[block.index()].len()));
                }
                let Some((block, left)) = open.last_mut() else {
                    break;
                };
                let n = block.index();
                if *left > 0 {
                    *left -= 1;
                    let to = ways[n][*left];
                    let t = to.index();
                    if !inside[t] {
                        continue;
                    }
                    if number[t] == Self::NEW {
                        enter = Some(to);
                    } else if waits[t] {
                        low[n] = low[n].min(number[t]);
                    }
                    continue;
                }
                let block = *block;
                open.pop();
                if let Some((around, _)) = open.last() {
                    low[around.index()] = low[around.index()].min(low[n]);
                }
                if low[n] == number[n] {
                    let from = stack.iter().rposition(|b| *b == block).expect("it waits");
                    let one = &stack[from..];
                    one.iter().for_each(|b: &Block| waits[b.index()] = false);
                    if one.len() > 1 || ways[n].contains(&block) {
                        found.push(one.to_vec());
                    }
                    stack.truncate(from);
                }
            }
        }
        for block in blocks {
            inside[block.index()] = false;
        }
        found
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::ir::{types, Builder, Callee, IntCC, Signature};
    use std::cell::Cell;

    thread_local! {
        /// What [`worth`] says on this thread, where a test says it.
        pub static WORTH_HERE: Cell<Option<u32>> = const { Cell::new(None) };
        /// A defect, planted on this thread: where registers are shared,
        /// variables have one whether their lives meet or not.
        pub static MEET_AND_SHARE: Cell<bool> = const { Cell::new(false) };
    }

    /// Random functions have loops whose variables are kept, in one another
    /// too, and calls in them: what [`crate::ir`]'s tests of a back end run
    /// is what this module is for.
    /// Each machine's registers, and the number its float ones begin at.
    const MACHINES: [(&Machine, Any); 2] = [
        (&crate::flint::emit::MACHINE, 16),
        (&crate::flint::a64::emit::MACHINE, 32),
    ];

    #[test]
    fn random_functions_have_loops_that_keep_their_variables() {
        for (machine, first_float) in MACHINES {
            let (mut kept, mut inside, mut floats, mut stale) = (0, 0, 0, 0);
            let mut straight = 0;
            for seed in 0..400 {
                for f in crate::ir::random::unit(seed) {
                    let known = known(&f);
                    let regions = Regions::of(&f, &known, machine);
                    let with = regions.all.iter().filter(|region| !region.kept.is_empty());
                    let float = |r: &Region| r.kept.iter().any(|(_, r)| *r >= first_float);
                    kept += usize::from(with.clone().count() > 0);
                    inside += usize::from(with.clone().count() > 1);
                    floats += usize::from(with.clone().any(float));
                    stale += usize::from(with.clone().any(|region| !region.stale.is_empty()));
                    straight += usize::from(!regions.all[0].kept.is_empty());
                    // A variable has a register of its kind, and of this
                    // machine's.
                    for (var, r) in regions.all.iter().flat_map(|region| &region.kept) {
                        let float = f.variables()[var.index()] == Type::F64;
                        let own = match float {
                            true => [machine.float_kept, machine.float_lost],
                            false => [machine.kept, machine.lost],
                        };
                        assert!(own.concat().contains(r), "{var:?} in {r}");
                    }
                }
            }
            println!("{kept} keep variables, {inside} in more than one loop, {floats} floats, {stale} write them, {straight} in no loop");
            let (mut rejoined, mut with) = (0, 0);
            for seed in 0..4000 {
                for f in crate::ir::random::unit(seed) {
                    let mut known = known(&f);
                    let regions = Regions::of(&f, &known, machine);
                    known.connect(&f, |a, b| regions.of[a.index()] == regions.of[b.index()]);
                    for block in known.order.clone() {
                        rejoined += usize::from(known.rejoined[block.index()]);
                        with += usize::from(
                            known.rejoined[block.index()] && !known.needs[block.index()].is_empty(),
                        );
                    }
                }
            }
            println!("{rejoined} blocks rejoined, {with} with values");
            assert!(kept > 150 && inside > 40 && floats > 40 && stale > 100);
            assert!(straight > 40, "{straight}");
        }
    }

    /// Random functions, as the passes leave them, have variables whose
    /// lives never meet and that share a register for it, and variables in a
    /// loop with a call in every turn that have a register the call may use.
    /// And wherever two share one, their lives do not meet.
    #[test]
    fn random_functions_have_variables_that_share_a_register() {
        for (machine, first_float) in MACHINES {
            let (mut all, mut shared, mut sets, mut most, mut lost) = (0, 0, 0, 0, 0);
            for seed in 0..500 {
                for f in crate::ir::random::unit(seed) {
                    let f = crate::flint::fold::folded(&f).f;
                    let known = known(&f);
                    let regions = Regions::of(&f, &known, machine);
                    let lives = known.lives(&f, |_| true);
                    all += 1;
                    let mut any = false;
                    for region in regions.all.iter().skip(1) {
                        let mut registers: Vec<Any> = region.kept.iter().map(|(_, r)| *r).collect();
                        registers.sort_unstable();
                        registers.dedup();
                        for r in registers {
                            let own = region.kept.iter().filter(|(_, x)| *x == r);
                            let own: Vec<Variable> = own.map(|(var, _)| *var).collect();
                            most = most.max(own.len());
                            if own.len() < 2 {
                                continue;
                            }
                            (any, sets) = (true, sets + 1);
                            for (n, var) in own.iter().enumerate() {
                                assert!(
                                    !known.steady[var.index()],
                                    "{var:?} is in {r} with others"
                                );
                                let float = f.variables()[var.index()] == Type::F64;
                                assert_eq!(float, r >= first_float, "{var:?} in {r}");
                                for other in &own[..n] {
                                    assert!(!lives.meet(*var, *other), "{var:?}, {other:?} in {r}");
                                }
                            }
                        }
                        let may_use =
                            |r: &Any| machine.lost.contains(r) || machine.float_lost.contains(r);
                        lost += usize::from(region.kept.iter().any(|(_, r)| may_use(r)));
                    }
                    shared += usize::from(any);
                }
            }
            println!("of {all} functions {shared} have variables that share a register: {sets} registers, {most} variables in one at the most; {lost} loops have one a call may use");
            assert!(
                shared > 35 && sets > 70 && most > 3,
                "{shared}, {sets}, {most}"
            );
            assert!(lost > 250, "{lost}");
        }
    }

    /// Two variables whose lives never meet have one register in a loop, and
    /// two whose lives meet have two; one that is asked for behind a call
    /// that runs has none that the call may use, and one that is not has.
    #[test]
    fn a_loop_gives_one_register_to_variables_whose_lives_never_meet() {
        use crate::ir::types::I64;
        let mut b = Builder::new(Signature::new(&[I64], &[I64]));
        let helper = b.import_signature(Signature::new(&[I64], &[I64]));
        let first = b.create_block();
        let n = b.take_params(first)[0];
        // `count` and `sum` live around the loop; `a` and `b` each for a few
        // steps, one after the other; `over` is written before the call and
        // read behind it.
        let [count, sum, a, c, over] = [(); 5].map(|()| b.declare_var(I64));
        let (turn, done) = (b.create_block(), b.create_block());
        b.switch_to_block(first);
        b.def_var(count, n);
        b.def_var(sum, n);
        b.ins().jump(turn, &[]);
        b.switch_to_block(turn);
        let x = b.use_var(count);
        let y = b.ins().iadd_imm_s(x, 3);
        b.def_var(a, y);
        let y = b.use_var(a);
        let y = b.ins().iadd_imm_s(y, 5);
        b.def_var(over, y);
        let y = b.use_var(a);
        b.def_var(c, y);
        let z = b.use_var(c);
        let z = b.ins().call_indirect(helper, n, &[z])[0];
        let w = b.use_var(over);
        let z = b.ins().iadd(z, w);
        let s = b.use_var(sum);
        let s = b.ins().iadd(s, z);
        b.def_var(sum, s);
        let x = b.ins().iadd_imm_s(x, -1);
        b.def_var(count, x);
        b.ins().brif(x, turn, done);
        b.switch_to_block(done);
        let s = b.use_var(sum);
        b.ins().return_(&[s]);
        let f = b.finish();
        assert_eq!(f.check(), Ok(()));
        let known = known(&f);
        let lives = known.lives(&f, |_| true);
        assert!(
            !lives.meet(a, c),
            "one is read for the last time where the other is written"
        );
        assert!(lives.meet(a, over) && lives.meet(count, sum) && lives.meet(a, count));
        assert!(lives.over_a_call(over) && lives.over_a_call(count) && lives.over_a_call(sum));
        assert!(!lives.over_a_call(a) && !lives.over_a_call(c));
        for (machine, _) in MACHINES {
            let regions = Regions::of(&f, &known, machine);
            let own = &regions.all[regions.of[turn.index()]];
            let at = |var: Variable| own.register(var);
            assert!(at(a).is_some() && at(a) == at(c), "{own:?}");
            assert!(
                at(a) != at(over) && at(a) != at(count) && at(count) != at(sum),
                "{own:?}"
            );
            // A call is made in every turn: who is asked for behind it has
            // a register it leaves, and who is not may have one it uses.
            for var in [count, sum, over] {
                assert!(
                    at(var).is_some_and(|r| machine.kept.contains(&r)),
                    "{var:?}: {own:?}"
                );
            }
        }
    }

    /// In a loop that has none inside, a word that is written every turn has a register first, then
    /// one that says where something lies, by itself or as an index, and then one that is read once
    /// a turn. One that only a cold block asks for wants none.
    #[test]
    fn a_register_goes_where_it_saves_most() {
        use crate::ir::types::I64;
        let mut b = Builder::new(Signature::new(&[I64, I64], &[I64]));
        let first = b.create_block();
        let [at, n] = b.take_params(first)[..] else {
            panic!("two of them");
        };
        let vars = [(); 4].map(|()| b.declare_var(I64));
        let [seldom, limit, place, count] = vars;
        let [turn, on, cold, done] = [(); 4].map(|()| b.create_block());
        b.set_cold_block(cold);
        b.switch_to_block(first);
        for (var, v) in vars.into_iter().zip([n, n, at, n]) {
            b.def_var(var, v);
        }
        b.ins().jump(turn, &[]);
        b.switch_to_block(turn);
        let left = b.use_var(seldom);
        let [i, at] = [count, place].map(|var| b.use_var(var));
        let word = b.ins().load(I64, at, 8);
        let i = b.ins().isub(i, word);
        b.def_var(count, i);
        let most = b.use_var(limit);
        let is_less = b.ins().icmp(IntCC::SignedLessThan, i, most);
        b.ins().brif(is_less, on, cold);
        b.switch_to_block(on);
        b.ins().brif(i, turn, done);
        b.switch_to_block(cold);
        b.ins().return_(&[left]);
        b.switch_to_block(done);
        b.ins().return_(&[i]);
        let f = b.finish();
        let is_read = |at: &usize| matches!(f.step(*at).0, Step::Op(Op::Load(..)));
        let read = (0..f.len()).find(is_read).expect("a step reads");
        let mut by_index = f.clone();
        by_index.put_step(read, Step::Op(Op::LoadBy(I64, n, at, 8)));
        for f in [f, by_index] {
            assert_eq!(f.check(), Ok(()));
            let known = known(&f);
            let have = |kept: &'static [Any]| {
                let machine = Machine {
                    kept,
                    lost: &[],
                    float_kept: &[],
                    float_lost: &[],
                    bodies: None,
                };
                let regions = Regions::of(&f, &known, &machine);
                let own = &regions.all[regions.of[turn.index()]];
                vars.map(|var| own.register(var).is_some())
            };
            assert_eq!(have(&[1]), [false, false, false, true]);
            assert_eq!(have(&[1, 2]), [false, false, true, true]);
            assert_eq!(have(&[1, 2, 3]), [false, true, true, true]);
            assert_eq!(have(&[1, 2, 3, 4]), [false, true, true, true]);
        }
    }

    #[test]
    fn a_loop_takes_the_registers_a_call_in_it_leaves() {
        let machine = Machine {
            kept: &[1, 2],
            lost: &[3],
            float_kept: &[],
            float_lost: &[9, 8],
            bodies: None,
        };
        let pool = |float, in_every_turn, now_and_then| {
            machine.pool(machine.kept, float, (in_every_turn, now_and_then))
        };
        assert_eq!(pool(false, true, true), [1, 2]);
        assert_eq!(pool(false, false, true), [1, 2, 3]);
        assert_eq!(pool(false, false, false), [3, 1, 2]);
        assert_eq!(pool(true, true, true), [0; 0]);
        assert_eq!(pool(true, false, true), [9, 8]);
        assert_eq!(pool(true, false, false), [9, 8]);
        // Where some of them are taken the others are left.
        assert_eq!(machine.pool(&[2], false, (true, true)), [2]);
    }

    /// A body with a loop that adds up `sums` numbers in as many variables, and calls a body in
    /// each turn, or not. The registers that each variable of the loop has: first those that all
    /// bodies have in common, then the sums.
    fn a_loop_of_a_body(sums: usize, calls: bool) -> (Vec<Option<Any>>, Vec<Option<Any>>) {
        const MACHINE: Machine = Machine {
            kept: &[1, 2, 3, 4, 5],
            lost: &[6],
            float_kept: &[],
            float_lost: &[],
            bodies: Some(&Bodies {
                common: [2, 3, 4, 5],
                words: &[7, 8],
            }),
        };
        let mut b = Builder::new(Signature::of_a_body(1));
        let own = b.import_signature(Signature::of_a_body(0));
        let own = b.import_function(Callee::Unit(1), own);
        let (entry, turn, out) = (b.create_block(), b.create_block(), b.create_block());
        let params = b.take_params(entry);
        b.switch_to_block(entry);
        let common = [0, 1, 2, 3].map(|n: usize| {
            let ty = b.type_of(params[n]);
            let var = b.declare_var(ty);
            b.def_var(var, params[n]);
            var
        });
        b.have_in_common(common);
        let all: Vec<Variable> = (0..sums).map(|_| b.declare_var(types::I64)).collect();
        all.iter().for_each(|var| b.def_var(*var, params[COMMON]));
        b.ins().jump(turn, &[]);
        b.switch_to_block(turn);
        let left = b.use_var(common[COMMON_STEPS]);
        let left = b.ins().iadd_imm_s(left, -1);
        b.def_var(common[COMMON_STEPS], left);
        for (n, var) in all.iter().enumerate() {
            let v = b.use_var(*var);
            let v = b.ins().iadd(v, left);
            b.def_var(*var, v);
            // The first ones are used most.
            for _ in n..sums {
                let v = b.use_var(*var);
                let v = b.ins().iadd_imm_s(v, 1);
                b.def_var(*var, v);
            }
        }
        if calls {
            let with = common.map(|var| b.use_var(var));
            let gave = b.ins().call(own, &with);
            b.def_var(common[COMMON_STEPS], gave[2 + COMMON_STEPS]);
        }
        let left = b.use_var(common[COMMON_STEPS]);
        let more = b.ins().icmp_imm_s(IntCC::SignedGreaterThan, left, 0);
        b.ins().brif(more, turn, out);
        b.switch_to_block(out);
        let sum = all.iter().map(|var| b.use_var(*var)).collect::<Vec<_>>();
        let sum = sum.into_iter().reduce(|x, y| b.ins().iadd(x, y)).unwrap();
        b.ins().return_(&[sum, sum]);
        let f = b.finish();
        assert_eq!(f.check(), Ok(()));
        let regions = Regions::of(&f, &known(&f), &MACHINE);
        let (loops, straight) = (regions.of[turn.index()], regions.of[out.index()]);
        assert_eq!(straight, 0);
        // Where the function begins and where it comes back they are where they always are.
        let its = |region: usize, vars: &[Variable]| -> Vec<Option<Any>> {
            let own = &regions.all[region];
            vars.iter().map(|var| own.register(*var)).collect()
        };
        assert_eq!(its(0, &common), [2, 3, 4, 5].map(Some));
        (its(loops, &common), its(loops, &all))
    }

    #[test]
    fn what_bodies_have_in_common_has_its_registers_but_in_a_loop_that_calls_none() {
        let common = [2, 3, 4, 5].map(Some).to_vec();
        // Few variables take none of them away: there is one that a call leaves, and one that
        // it doesn't.
        for (calls, r) in [(false, 6), (true, 1)] {
            let (has, sums) = a_loop_of_a_body(1, calls);
            assert_eq!((has, sums), (common.clone(), vec![Some(r)]), "{calls}");
        }
        // Many do, all but the steps', if no body is called there.
        let (has, sums) = a_loop_of_a_body(6, false);
        assert_eq!(has, [None, None, Some(4), None]);
        let mut have: Vec<Any> = sums.iter().flatten().copied().collect();
        have.sort_unstable();
        assert_eq!((sums[5], have), (None, vec![1, 2, 3, 5, 6]));
        // And none where one is.
        let (has, sums) = a_loop_of_a_body(6, true);
        assert_eq!(has, common);
        assert_eq!(sums, [Some(1), None, None, None, None, None]);
    }

    /// What a body is given lies in the place of the variable that all of them have for it, from the
    /// first step on and for as long as it's used: also where the variable has another word by
    /// then that nobody has asked for yet. So no variable that is written meanwhile has its
    /// register.
    #[test]
    fn what_a_body_is_given_is_in_its_variables_place() {
        let mut b = Builder::new(Signature::of_a_body(0));
        let [entry, turn, on, out] = [(); 4].map(|()| b.create_block());
        let params = b.take_params(entry);
        b.switch_to_block(entry);
        let common = [0, 1, 2, 3].map(|n: usize| {
            let ty = b.type_of(params[n]);
            let var = b.declare_var(ty);
            b.def_var(var, params[n]);
            var
        });
        b.have_in_common(common);
        let steps = common[COMMON_STEPS];
        let [count, sum, other] = [(); 3].map(|()| b.declare_var(types::I64));
        let nine = b.ins().iconst(types::I64, 9);
        b.def_var(count, nine);
        b.def_var(sum, nine);
        b.ins().jump(turn, &[]);
        b.switch_to_block(turn);
        let k = b.use_var(count);
        let v = b.ins().imul_imm_s(k, 31);
        b.def_var(other, v);
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
        // Here somebody asks for what the steps were when the function began, and nobody for what
        // they are: they get that behind it.
        let v = b.use_var(other);
        let v = b.ins().iadd(v, params[COMMON_STEPS]);
        let so_far = b.use_var(sum);
        let v = b.ins().iadd(so_far, v);
        b.def_var(sum, v);
        b.def_var(steps, v);
        let less = b.ins().iadd_imm_s(k, -1);
        b.def_var(count, less);
        b.ins().brif(less, turn, out);
        b.switch_to_block(out);
        let v = b.use_var(steps);
        b.ins().return_(&[v, v]);
        let f = b.finish();
        assert_eq!(f.check(), Ok(()));
        let known = known(&f);
        assert!(known.lives(&f, |_| true).meet(steps, other));
        let regions = Regions::of(&f, &known, &crate::flint::emit::MACHINE);
        let own = &regions.all[regions.of[turn.index()]];
        assert!(own.register(other).is_some(), "{own:?}");
        assert_ne!(own.register(other), own.register(steps), "{own:?}");
    }

    /// What is known of a function as it is.
    fn known(f: &Function) -> Known {
        Known::of(f, &vec![None; f.values()]).unwrap()
    }

    /// Three loops: one in one in one, and what each block's region is.
    #[test]
    fn a_loop_in_a_loop_is_found_and_the_innermost_has_what_it_uses() {
        let mut b = Builder::new(Signature::new(&[types::I64], &[types::I64]));
        let first = b.create_block();
        let n = b.take_params(first)[0];
        let vars: Vec<Variable> = (0..12).map(|_| b.declare_var(types::I64)).collect();
        let (outer, inner, after, done) = (
            b.create_block(),
            b.create_block(),
            b.create_block(),
            b.create_block(),
        );
        b.switch_to_block(first);
        vars.iter().for_each(|var| b.def_var(*var, n));
        b.ins().jump(outer, &[]);
        b.switch_to_block(outer);
        let v = b.use_var(vars[11]);
        b.def_var(vars[10], v);
        b.ins().jump(inner, &[]);
        b.switch_to_block(inner);
        // Six variables are used in every turn of the inner one.
        for var in &vars[..6] {
            let v = b.use_var(*var);
            let v = b.ins().iadd_imm_s(v, -1);
            b.def_var(*var, v);
        }
        let i = b.use_var(vars[0]);
        let more = b.ins().icmp_imm_s(IntCC::SignedGreaterThan, i, 0);
        b.ins().brif(more, inner, after);
        b.switch_to_block(after);
        let j = b.use_var(vars[10]);
        let j = b.ins().iadd_imm_s(j, -1);
        b.def_var(vars[11], j);
        b.ins().brif(j, outer, done);
        b.switch_to_block(done);
        let v = b.use_var(vars[3]);
        b.ins().return_(&[v]);
        let f = b.finish();
        assert_eq!(f.check(), Ok(()));
        let known = known(&f);
        for (machine, _) in MACHINES {
            three_loops(
                &f,
                &known,
                machine,
                &vars,
                [first, outer, inner, after, done],
            );
        }
    }

    /// `blocks` blocks one after the other that read a variable and may leave,
    /// in a function that is entered at `places` places.
    fn straight(blocks: usize, places: usize) -> (Function, [Variable; 2]) {
        let mut b = Builder::new(Signature::new(&[types::I32, types::I64], &[types::I64]));
        let first = b.create_block();
        let [at, n] = b.take_params(first)[..] else {
            panic!("two of them");
        };
        let vars = [b.declare_var(types::I64), b.declare_var(types::I64)];
        let chain: Vec<Block> = (0..=blocks).map(|_| b.create_block()).collect();
        let out = b.create_block();
        b.set_cold_block(out);
        b.switch_to_block(first);
        b.def_var(vars[0], n);
        b.def_var(vars[1], n);
        match places {
            1 => {
                b.ins().jump(chain[0], &[]);
            }
            n => b.ins().br_table(at, out, &chain[..n]),
        }
        for (block, next) in chain.iter().zip(&chain[1..]) {
            b.switch_to_block(*block);
            let v = b.use_var(vars[0]);
            b.ins().brif(v, *next, out);
        }
        b.switch_to_block(chain[blocks]);
        let v = b.use_var(vars[1]);
        b.ins().return_(&[v]);
        b.switch_to_block(out);
        let v = b.use_var(vars[0]);
        b.ins().return_(&[v]);
        let f = b.finish();
        assert_eq!(f.check(), Ok(()));
        (f, vars)
    }

    /// A variable that many blocks in no loop read has a register there, one
    /// that a call leaves as it was, and none where the function is entered at
    /// so many places that each comes to few of them.
    #[test]
    fn code_in_no_loop_keeps_what_is_worth_a_store_and_a_load() {
        for (machine, _) in MACHINES {
            let has = |blocks: usize, places: usize| {
                let (f, [read, once]) = straight(blocks, places);
                let regions = Regions::of(&f, &known(&f), machine);
                assert_eq!(regions.all.len(), 1, "there is no loop");
                assert_eq!(regions.all[0].register(once), None);
                let r = regions.all[0].register(read);
                assert!(r.is_none_or(|r| machine.kept.contains(&r)), "{r:?}");
                r.is_some()
            };
            let worth = WORTH as usize;
            // The block that writes it is one of them.
            assert!(has(worth - 1, 1));
            assert!(!has(worth - 2, 1));
            // Three places, and the way out where it is none of them: four.
            assert!(!has(worth + 1, 3));
            assert!(has(4 * worth, 3));
        }
    }

    fn three_loops(
        f: &Function,
        known: &Known,
        machine: &Machine,
        vars: &[Variable],
        [first, outer, inner, after, done]: [Block; 5],
    ) {
        let regions = Regions::of(f, known, machine);
        let of = |block: Block| regions.of[block.index()];
        assert_eq!((of(first), of(done)), (0, 0));
        assert_eq!(of(outer), of(after));
        assert!(of(inner) != of(outer) && of(outer) != 0);
        let (within, around) = (&regions.all[of(inner)], &regions.all[of(outer)]);
        for var in &vars[..6] {
            let r = within.register(*var);
            assert!(r.is_some(), "{var:?}");
            // Nothing is moved between the two.
            assert_eq!(around.register(*var), r, "{var:?}");
            assert!(within.stale.contains(var) && around.stale.contains(var));
        }
        // What the outer one uses it has too, and the inner one carries it.
        for var in &vars[10..] {
            let r = around.register(*var);
            assert!(r.is_some(), "{var:?}");
            assert_eq!(within.register(*var), r, "{var:?}");
        }
        // Each register once, but for variables whose lives never meet: the
        // outer loop's two are such, one is read for the last time where the
        // other is written.
        let lives = known.lives(f, |_| true);
        for (n, (var, r)) in within.kept.iter().enumerate() {
            for (other, s) in &within.kept[..n] {
                assert!(
                    r != s || !lives.meet(*var, *other),
                    "{var:?}, {other:?} in {r}"
                );
            }
        }
        assert_eq!(around.register(vars[10]), around.register(vars[11]));
    }
}
