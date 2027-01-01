// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Whether the bytecode finds every function that nobody made ([`Unmade`]), wherever it goes on.
//!
//! Machine code has null in a register where the bytecode has such a function. Where the body stops
//! the runtime puts a function into each register that the body's rows name there
//! ([`Spliced::rows`]). If they name one too few, the bytecode calls null. If they name one too many,
//! a function lies where something else was. Neither shows before a run comes by, and most of these
//! places are ones that a run seldom stops at.
//!
//! So every place is looked at when the body is made, and a body with a wrong one is refused
//! ([`Spliced::lacks`]):
//!
//! - Wherever the bytecode can go on, in the function and in each call in place, every frame has the
//!   functions that it reads from there on, and no other one.
//! - No instruction that is still there reads such a function.
//! - Between such a `closure` and the call the bytecode goes on at the `closure`. So nothing stands
//!   there but copies, and no other function is made.
//! - Nobody comes in where the bytecode has such a function by then, or one that shares a variable
//!   which has no cell here. And no function is made that shares one.
//!
//! This goes by the bytecode of the functions, and by which of their `closure`s the one function has
//! none of. It doesn't ask what the splicer went by when it wrote the rows, since that's what is looked
//! into.

use cigscript::cig_bytecode::instr::decode;

use super::*;
use std::ops::Range;

/// The functions that nobody made which a frame has in its registers, by the register.
type Has = BTreeMap<u32, u32>;

/// Two ways bring two functions to one register. No row can say that.
const ONE_OF_TWO: u32 = u32::MAX;

/// A function, as far as this reads it.
struct Code<'f> {
    f: &'f BcFunction,
    code: Vec<Option<DecodedInstr>>,
    flow: flow::Flow,
    live: Live,
}

impl Code<'_> {
    fn of(f: &BcFunction) -> Option<Code<'_>> {
        let (_, code) = decode_table(&f.instrs).ok()?;
        let flow = flow::flow(f).ok()?;
        let live = live::live(f, &flow);
        Some(Code {
            f,
            code,
            flow,
            live,
        })
    }

    fn at(&self, pc: u32) -> Option<&DecodedInstr> {
        self.code.get(pc as usize)?.as_ref()
    }

    /// The function that the `closure` at `pc` makes, by its number.
    fn made_at(&self, pc: u32, bares: &Bares<'_>) -> Option<u32> {
        let d = self.at(pc).filter(|d| d.op == Op::CLOSURE)?;
        let made = self.f.children.get(d.b_u as usize)?;
        let mut all = bares.functions.iter();
        Some(all.position(|f| std::ptr::eq(*f, made))? as u32)
    }

    /// What a frame of it has in front of each instruction that it comes to. It begins with `first`,
    /// and `left_out` are the `closure`s that make nothing, with the function that each would make.
    fn has(&self, first: Has, left_out: &BTreeMap<u32, u32>) -> BTreeMap<u32, Has> {
        let mut all = BTreeMap::from([(0, first)]);
        let mut open = vec![0];
        while let Some(pc) = open.pop() {
            let (Some(d), Some(has)) = (self.at(pc), all.get(&pc)) else {
                continue;
            };
            // An error leads from in front of it into a catch, or a `finally`, of any `try` that it's in.
            let mut ways: Vec<(u32, Has)> = Vec::new();
            for h in &self.flow.handler_entries {
                if (h.pc_start..h.pc_end).contains(&pc) {
                    let mut caught = has.clone();
                    caught.remove(&h.catch_reg);
                    ways.push((h.handler_pc, caught.clone()));
                    ways.push((h.finally_pc, caught));
                }
            }
            let copied = has.get(&d.b_u).filter(|_| d.op == Op::MOV);
            let made = left_out.get(&pc).or(copied).copied();
            let its = typed::writes(d);
            let mut now = has.clone();
            now.retain(|r, _| {
                its.regs.iter().all(|(written, _)| written != r)
                    && its.above.is_none_or(|above| *r < above)
            });
            now.extend(made.map(|func| (d.a, func)));
            let next = self.flow.succs.get(&pc).into_iter().flatten();
            ways.extend(next.map(|to| (*to, now.clone())));
            for (to, has) in ways.into_iter().filter(|(to, _)| *to != RESERVED_U32) {
                let mut is_more = !all.contains_key(&to);
                let there = all.entry(to).or_default();
                for (r, func) in has {
                    let was = there.get(&r).copied();
                    let is = match was {
                        Some(other) if other != func => ONE_OF_TWO,
                        _ => func,
                    };
                    is_more |= was != Some(is);
                    there.insert(r, is);
                }
                if is_more {
                    open.push(to);
                }
            }
        }
        all
    }
}

/// Whose a register of the one function is ([`Spliced::whose`]).
enum Whose {
    /// A frame's own, by its place among those that stand.
    Frame(usize),
    /// The same frame's, and the function that is called lies there. The runtime looks at it, or nobody
    /// does.
    Called(usize, bool),
    /// A builtin's walk goes by these. The bytecode has none of them.
    Walk,
}

/// A frame of a call in place, or the body's own.
struct Frame<'f> {
    code: std::rc::Rc<Code<'f>>,
    func: u32,
    /// Its `R(0)`, counted from the body's.
    first: u32,
    has: BTreeMap<u32, Has>,
}

impl Spliced {
    /// An error says which place is wrong and what about it: the pc of a function, and a register that
    /// the bytecode reads from there on. `left_out` are the `closure`s that the one function has none of,
    /// by the call that each is in and its pc there.
    pub(super) fn finds_what_nobody_made(
        &self,
        bares: &Bares<'_>,
        left_out: &BTreeSet<Place>,
    ) -> Result<(), String> {
        if left_out.is_empty() && self.late.is_empty() && self.alone.is_empty() {
            return Ok(());
        }
        let frames = self.all_frames(bares, left_out)?;
        self.reads_none(&frames)?;
        self.has_copies_alone_between(&frames, left_out)?;
        self.is_entered_without_them(bares, &frames, left_out)?;
        for (of, frame) in (0..).zip(&frames) {
            for pc in frame.has.keys() {
                self.finds_them_at((of, *pc), &frames)?;
            }
        }
        Ok(())
    }

    /// The body's own frame, and behind it one for each call in place.
    fn all_frames<'f>(
        &self,
        bares: &Bares<'f>,
        left_out: &BTreeSet<Place>,
    ) -> Result<Vec<Frame<'f>>, String> {
        let mut codes: BTreeMap<u32, std::rc::Rc<Code<'f>>> = BTreeMap::new();
        let mut frames: Vec<Frame<'f>> = Vec::new();
        let calls = self.calls.iter().map(Some);
        for (of, call) in (0..).zip([None].into_iter().chain(calls)) {
            let func = call.map_or(self.func, |call| call.placed.func);
            let code = match codes.get(&func) {
                Some(code) => code.clone(),
                None => {
                    let code = bares.function(func).and_then(Code::of);
                    let code = std::rc::Rc::new(code.ok_or(format!("fn{func} can't be read"))?);
                    codes.insert(func, code.clone());
                    code
                }
            };
            // It begins with what the call hands it.
            let given = match call {
                Some(call) if call.walk.is_none() => call.hands_over(&frames)?,
                _ => Has::new(),
            };
            let mut own = BTreeMap::new();
            for (_, pc) in left_out.range((of, 0)..=(of, u32::MAX)) {
                let made = code.made_at(*pc, bares);
                own.insert(*pc, made.ok_or("a function that isn't there")?);
            }
            let has = code.has(given, &own);
            frames.push(Frame {
                code,
                func,
                first: call.map_or(0, |call| call.first),
                has,
            });
        }
        Ok(frames)
    }

    /// No instruction that is still there reads such a function: only a `mov` does, which hands it on,
    /// and a call that is in place.
    fn reads_none(&self, frames: &[Frame<'_>]) -> Result<(), String> {
        for at in self.at.values().filter(|at| !at.added) {
            let frame = frames.get(at.within as usize).ok_or("no such call")?;
            let Some((d, has)) = frame.code.at(at.pc).zip(frame.has.get(&at.pc)) else {
                continue;
            };
            let reads = typed::reads(d, frame.code.f);
            if let Some((r, func)) = has.iter().find(|(r, _)| reads.contains(r)) {
                if d.op != Op::MOV {
                    let of = frame.func;
                    return Err(format!(
                        "fn{of} reads fn{func} in R{r} at pc {}, and nobody made it",
                        at.pc
                    ));
                }
            }
        }
        Ok(())
    }

    /// Whoever leaves between such a `closure` and its call goes on at the `closure`, and so does the
    /// interpreter where it runs an instruction there. Of a copy and a null it runs none. Another
    /// `closure` would be the first one to it, and the function that it's of would be missing.
    fn has_copies_alone_between(
        &self,
        frames: &[Frame<'_>],
        left_out: &BTreeSet<Place>,
    ) -> Result<(), String> {
        let mut behind = None;
        for (pc, at) in &self.at {
            let place = (at.within, at.pc);
            if !at.added || !left_out.contains(&place) {
                behind = None;
                continue;
            }
            let d = decode(&self.f.instrs, *pc);
            let d = d.map_err(|_| "an instruction that can't be read")?;
            // What goes on there from elsewhere lies in front of it: the end of a call.
            let frame = frames.get(at.within as usize).ok_or("no such frame")?;
            let made = frame.code.at(at.pc).map(|made| frame.first + made.a);
            if d.op == Op::LOADNULL && made == Some(d.a) {
                behind = Some(place);
            }
            if behind == Some(place) && !matches!(d.op, Op::MOV | Op::LOADNULL) {
                return Err(format!(
                    "a {:?} is between a function that nobody makes, at pc {}, and its call",
                    d.op, at.pc
                ));
            }
        }
        Ok(())
    }

    /// Where the VM comes in nobody has such a function, or one that shares a variable which the body
    /// takes for its own. And the body makes none that shares one.
    fn is_entered_without_them(
        &self,
        bares: &Bares<'_>,
        frames: &[Frame<'_>],
        left_out: &BTreeSet<Place>,
    ) -> Result<(), String> {
        let own = &frames.first().ok_or("no frame")?.code;
        let shares = |d: &DecodedInstr| {
            let child = own.f.children.get(d.b_u as usize);
            let mut taken = child.map_or(&[][..], |child| &child.upvalues).iter();
            taken.any(|up| {
                up.kind == UpvalKind::ParentLocal && self.alone.contains_key(&up.index.into())
            })
        };
        // One that is written in a builtin's walk isn't there either.
        let is_there = |d: &DecodedInstr| {
            let here = self.own.get(&d.pc).copied();
            let here = here.filter(|pc| !self.shares.contains(pc) && !self.at(*pc).added);
            let now = here.and_then(|pc| decode(&self.f.instrs, pc).ok());
            now.is_some_and(|now| now.op == Op::CLOSURE && self.at(now.pc).pc == d.pc)
        };
        let mut made = BTreeMap::new();
        for d in own.code.iter().flatten().filter(|d| d.op == Op::CLOSURE) {
            let (is_left_out, shares) = (left_out.contains(&(0, d.pc)), shares(d));
            if !is_left_out && shares && is_there(d) {
                return Err(format!(
                    "pc {} makes a function over a variable that has no cell",
                    d.pc
                ));
            }
            if is_left_out || shares {
                let func = own.made_at(d.pc, bares);
                made.insert(d.pc, func.ok_or("a function that isn't there")?);
            }
        }
        let has = own.has(Has::new(), &made);
        for pc in has.keys() {
            let way_in = self.way_in(*pc);
            let mut by_then = has.get(&way_in).into_iter().flatten();
            if let Some((r, func)) = by_then.find(|(r, _)| own.live.before(way_in, **r)) {
                return Err(format!(
                    "the VM comes in at pc {way_in}, where it has made fn{func} for R{r}"
                ));
            }
        }
        Ok(())
    }

    /// The body stops at `place`, a call in place (or 0 for none) and a pc of its function: each frame
    /// that stands there then has what the bytecode has. It goes by whose each register is then
    /// ([`Spliced::whose`]), and a function that no frame could have there is as wrong as one too few.
    fn finds_them_at(&self, place: Place, frames: &[Frame<'_>]) -> Result<(), String> {
        // The frames from the outermost in, each with the pc it stands at.
        let mut stand = vec![place];
        while let Some((of, _)) = stand.last().filter(|(of, _)| *of != 0) {
            let call = self.calls.get(*of as usize - 1).ok_or("no such call")?;
            stand.push((call.placed.within, call.placed.pc));
        }
        stand.reverse();
        let put = self.puts(&stand, frames)?;
        let mut is_seen = BTreeSet::new();
        for (of, whose) in self.whose(&stand, frames)? {
            let its = || put.range(of.clone());
            is_seen.extend(its().map(|(r, _)| *r));
            let (n, looks_at) = match whose {
                Whose::Frame(n) => (n, None),
                Whose::Called(n, r) => (n, Some(r)),
                Whose::Walk => {
                    if let Some((r, func)) = its().next() {
                        return Err(format!(
                            "the rows put fn{func} into R{r}, where a builtin's walk is"
                        ));
                    }
                    continue;
                }
            };
            let (of_it, pc) = stand.get(n).copied().ok_or("no such frame")?;
            let frame = frames.get(of_it as usize).ok_or("no such frame")?;
            let none = Has::new();
            let has = frame.has.get(&pc).unwrap_or(&none);
            let first = frame.first;
            let has_there = has.range(of.start - first..of.end - first);
            let all: BTreeSet<u32> = has_there
                .map(|(r, _)| *r)
                .chain(its().map(|(r, _)| r - first))
                .collect();
            let is_read = |r: &u32| match looks_at {
                Some(looks_at) => looks_at,
                None => frame.code.live.before(pc, *r),
            };
            for r in all.iter().filter(|r| is_read(r)) {
                let (has, its) = (has.get(r), put.get(&(first + r)));
                if has != its {
                    let name = |func: Option<&u32>| match func {
                        None => "none".to_string(),
                        Some(&ONE_OF_TWO) => "one of two".to_string(),
                        Some(func) => format!("fn{func}"),
                    };
                    return Err(format!(
                        "fn{} has {} in R{r} at pc {pc}, where nobody made it, and the rows say {}",
                        frame.func,
                        name(has),
                        name(its),
                    ));
                }
            }
        }
        match put.iter().find(|(r, _)| !is_seen.contains(r)) {
            Some((r, func)) => Err(format!("the rows put fn{func} into R{r}, which nobody has")),
            None => Ok(()),
        }
    }

    /// Whose each register of the one function is while these frames stand, which are in one another from
    /// the outermost in: where a frame has its own up to, and what lies between those and the ones of the
    /// function that it has called. The bytecode knows nothing of that, or of whom it's for.
    fn whose(
        &self,
        stand: &[Place],
        frames: &[Frame<'_>],
    ) -> Result<Vec<(Range<u32>, Whose)>, String> {
        let mut all = Vec::new();
        for (n, (of, _)) in stand.iter().enumerate() {
            let frame = frames.get(*of as usize).ok_or("no such frame")?;
            let behind = frame.first + frame.code.f.reg_count;
            let inner = stand.get(n + 1).map(|(of, _)| *of as usize);
            let Some((call, called)) =
                inner.and_then(|of| self.calls.get(of - 1).zip(frames.get(of)))
            else {
                all.push((frame.first..behind, Whose::Frame(n)));
                continue;
            };
            let (up_to, between) = match call.by() {
                // Its registers begin behind the one that its result goes to, and the function that it's made
                // in reads none of them any more. Until it's over that one has the function that is called, if
                // it's called through a value, and the runtime looks there for what it has captured.
                By::Itself => {
                    let looks_at = !call.by_index && !called.code.f.upvalues.is_empty();
                    (called.first - 1, Whose::Called(n, looks_at))
                }
                // The walk has its registers behind all of the function's own, and then comes the function
                // that it calls.
                By::ABuiltin(walk) if walk.behind == behind => (behind, Whose::Walk),
                By::ABuiltin(_) => {
                    return Err("a walk in the middle of a function's registers".to_string())
                }
            };
            all.push((frame.first..up_to, Whose::Frame(n)));
            all.push((up_to..called.first, between));
        }
        Ok(all)
    }

    /// The functions that the runtime puts into registers where these frames stand, by the register,
    /// counted from the body's `R(0)`. It does a frame's before it makes the next one, and one row after
    /// the other: a function that is handed on is copied from where it lies by then.
    fn puts(&self, stand: &[Place], frames: &[Frame<'_>]) -> Result<Has, String> {
        let mut put = Has::new();
        for (of, pc) in stand {
            let frame = frames.get(*of as usize).ok_or("no such frame")?;
            for (call, row) in &self.late {
                let call = self.calls.get((*call as usize).wrapping_sub(1));
                let placed = call.ok_or("a row of no call")?.placed;
                // From behind the instruction that puts it there up to the call.
                if placed.within != *of || *pc <= row.pc || *pc > placed.pc {
                    continue;
                }
                let d = frame.code.at(row.pc).ok_or("a row of no instruction")?;
                let func = match d.op {
                    Op::MOV => put.get(&(frame.first + d.b_u)).copied(),
                    _ => Some(row.func),
                };
                put.extend(func.map(|func| (frame.first + d.a, func)));
            }
        }
        Ok(put)
    }
}

impl Call {
    /// The arguments of this call that are functions which nobody made, by their numbers.
    fn hands_over(&self, frames: &[Frame<'_>]) -> Result<Has, String> {
        let caller = frames.get(self.placed.within as usize);
        let caller = caller.ok_or("a call in front of the one that it's in")?;
        let d = caller
            .code
            .at(self.placed.pc)
            .ok_or("a call at no instruction")?;
        let has = caller.has.get(&self.placed.pc);
        let given = has.map(|has| has.range(d.a + 1..d.a + 1 + d.b_u));
        let given = given.into_iter().flatten();
        Ok(given.map(|(r, func)| (r - d.a - 1, *func)).collect())
    }
}
