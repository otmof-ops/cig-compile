// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! A function and the ones written where it calls them, as one function
//! (decision 0018).
//!
//! A small function on numbers can be begun again from its call, so machine
//! code of one is an inline form ([`crate::calls`]). A function that reads a
//! list or writes a map cannot: its machine code has to be left in the middle,
//! and the bytecode goes on there. What makes that simple is where a `callf`
//! puts its callee's registers: `R(0)` is the caller's `R(A + 1)`, in the
//! caller's own frame. So the two functions can be read as one, on one row of
//! registers, with the callee's instructions where the call was.
//!
//! This module writes that one function ([`splice`]), as bytecode. Every pass
//! of the generator reads it as it reads any other and knows nothing of calls:
//! types go from an argument to what is done with it, a list in view stays in
//! view, and a guess is the callee's record. Only two things know better, and
//! ask [`Spliced`]: which pcs the runtime is told ([`At`]), since those are the
//! functions' own, and what may be in one stretch of the interpreter's.
//!
//! ## What it changes
//!
//! - A register, a constant, an operand list and a callee are numbered anew:
//!   the callee's registers from the call's `R(A + 1)`, its pools after the
//!   caller's.
//! - A `ret R` is what a return does: the call's `R(A)` takes the value, and
//!   it goes on after the call.
//! - A call gives its function null in every register past the arguments. That
//!   is written where the function may read one before it writes it.
//! - Every jump is reckoned anew.
//! - **A call through a value** is written for each function the profile saw it
//!   call ([`MOST_TARGETS`] at most), one after the other: a question in front of
//!   each whether the register holds that one ([`Spliced::asks_for`]), and the
//!   call itself behind the last, for any other function.
//! - **An argument is lent.** A call copies each argument into a register of
//!   its own, and a value that owns memory is counted there and freed again:
//!   as much work as most of these functions do. Where the function only reads
//!   it, and nothing else than a `mov` put it there, it is read where the
//!   caller has it, and the `mov` is left out. The runtime knows nothing of
//!   that. For the one instruction it runs where the frame stands the register
//!   shows the caller's value ([`Spliced::read`]); before the interpreter runs
//!   any, and before the body stops where the bytecode would read it, it gets
//!   its copy after all ([`Spliced::due`]).
//!
//! - **A `try` of the function's is one of the whole.** What its catch reads is
//!   alive at each instruction in there, as in the function itself. An error ends
//!   the body, the runtime makes the frames of the calls, and the VM runs the
//!   catch: no way of the one function leads there.
//!
//! ## A builtin's walk
//!
//! `xs.map(f)` and `xs.filter(f)` call a function for one item after another. Where that is
//! written in the call, the whole of it is written here ([`Splicer::walk`]): the walk over the
//! list, and the function where the call of it was. It takes the instructions of a loop, and a
//! table says which of them do a part of the walk's ([`Part`]).
//!
//! The runtime knows such a call by its row, and what the walk has in which register
//! ([`cig_native::layout::WALK_LIST`]). Machine code is left inside of the function as inside
//! of any other. What the function gives goes to the builtin then, which has the rest of the
//! walk. Between two calls nobody can go on but this code: such a pc is [sealed](Spliced::is_sealed).
//!
//! The walk is over the list as it was when it began. Where the function writes to no list, by
//! the rule for loops ([`crate::walked`]), that's the list itself, and else a copy is made in
//! front of it. No value is made of the function. What it captures lies in the registers of the
//! function around, where nobody writes meanwhile, and the runtime makes the value from the
//! same registers if it goes on with the walk.
//!
//! ## A walk that a script writes itself
//!
//! `pull each(xs, f) { for x in xs { f(x) } }` has a loop and calls somebody, and what such a
//! function takes is its calls. But whoever calls it mostly says whom it will call:
//! `each(xs, pack(x) { .. })`. Then it goes in place with that function ([`Bares::given`]): its
//! call through a value is one of a function that is known, by the argument that it had it in,
//! and no question is asked. So it is where it hands the function on to another that does the
//! same ([`Bare::takes`]).
//!
//! **A function that is made for such a call alone isn't made.** Its `closure` stands right in front
//! of the call, and nobody but the calls in place would read the value. What it captured lies in the
//! registers of the function around, where it's read and written like that one's own. The call has a
//! row for it ([`Spliced::rows`]): where the bytecode goes on inside of the call, the runtime makes
//! the value first, from the same registers, for the frame that has it as an argument. Whoever
//! leaves between the `closure` and the call goes on at the `closure`.
//!
//! ## Which calls
//!
//! A frame of the function has to be its registers and nothing beside them,
//! since the runtime makes one from the bytecode alone
//! ([`cig_native::Placed`]): no `try` that the VM keeps a record of, no burn, no cell,
//! and no closure made in it that takes more than registers. What it captured is the
//! closure's, which lies where the call finds it.
//! In how many loops such a frame is the place in its code says. So a function with a
//! loop goes in as well, if it calls nobody ([`TURNING`]). The VM enters no body in the
//! middle of a call, so there is no way back into such a loop: when the body has left it,
//! the function's own body goes on.
//! It has [`MOST`] instructions at most; calls nest [`DEEP`] deep; all of them
//! together add [`SUM`] instructions to a function; and one that calls itself
//! goes in once.
//!
//! **With no profile** the program says whom a call through a value reaches, and it knows that
//! of most of them, but nobody has counted how often one comes. So the function has [`TOLD`]
//! instructions at most, or [`REPEATED`] where a loop makes the call ([`Bares::uncounted`]).
//! What one in place calls goes in as well where every run of it comes to that call, and not
//! where some do, and together these add [`NESTED`] instructions at most.
//!
//! **A call of itself that stays a call has the short way of its function in front of it**
//! ([`Short`]), if that has one: `if disks == 1 { .. }`. A question asks of the arguments what
//! the function's own test asks. Where they take the short way its instructions are there, and
//! where not the call is made, as if nobody had asked. At least half of the calls of a tree
//! end that way.

use std::collections::{BTreeMap, BTreeSet};

use cig_native::layout::{WALK_FIRST, WALK_ITEM, WALK_LIST, WALK_MADE, WALK_NEXT};
use cig_native::Placed;
use cigscript::cig_bytecode::instr::{decode_table, wide_prefix, DecodedInstr, Instr};
use cigscript::cig_bytecode::module::{
    Constant, Function as BcFunction, HandlerEntry, SpanBase, UpvalDesc, UpvalKind, RESERVED_U32,
};
use cigscript::cig_bytecode::opcode::{Fmt, Op, OperandKind};
use cigscript::cig_bytecode::{Operand, Quiet};
use cigscript::walks::Through;

use crate::flow;
use crate::live::{self, Live};
use crate::ops::{self, Answer};
use crate::plan;
use crate::types as typed;

/// The instructions a function has at most that is written where it is called: the
/// methods of an object that does something have 40 to 80 (decision 0031).
pub(crate) const MOST: u32 = 80;

/// The instructions all of them add to one function at most.
pub(crate) const SUM: u32 = 600;

/// The instructions that a function has at most to go in place of a call through a value that
/// nobody has counted. With twice as many Havlak of Are We Fast Yet has 1.5 times the machine
/// code, and of 90 programs none runs faster by a hundredth. With half as many CD takes 1.04
/// times the instructions.
const TOLD: u32 = 20;

/// The same where the call is in a loop of the function that makes it: one run of that comes to
/// it again and again.
const REPEATED: u32 = 40;

/// The instructions that such calls add behind the first one, where a function in place makes
/// them ([`Splicer::call_through`]). With no bound Havlak of Are We Fast Yet had 1.2 times the
/// machine code, and ran as fast.
const NESTED: u32 = 100;

/// The instructions that the short ways of its calls of itself ([`Short`]) add, with what they
/// call: a sum of their own, so that whatever is in place without them is there with them.
const SHORTS: u32 = 300;

/// The instructions that a function with a loop has at most to go in place. It has to call
/// nobody, too: what one with calls takes is its calls, and in place it is there once more
/// with all that it calls (decision 0018, section 9).
const TURNING: u32 = 60;

/// The instructions that functions with a loop add: a sum of their own, for the same reason
/// as [`SHORTS`].
const LOOPS: u32 = 150;

/// How deep they nest.
pub(crate) const DEEP: usize = 3;

/// So many instructions a builtin's call is as long as, if the runtime is asked for it
/// ([`crate::alone::is_asked`]). With its way out it's 210 to 380 bytes of machine code, where a
/// plain instruction is 28. Counted as one, functions that call builtins went in place all over,
/// and the largest script there is had 8% more machine code than with this.
const ASKED: u32 = 10;

/// What is said of a function with a builtin's walk in it, or with one of the script's own that
/// leaves something out, where it can't be made by its picture: it's made without.
pub(crate) const NO_WALK: &str = "a walk is in it";

/// The registers the one function has at most.
const REGISTERS: u32 = 1000;

/// The functions one call through a value is written for at most.
pub(crate) const MOST_TARGETS: usize = cig_native::profile::MAX_CALLEES;

/// The instructions of a walk beside those of its function, at most.
const WALKS: u32 = 24;

/// The instructions that a function has at most to be in the walk of a builtin. The longer it is,
/// the less of its time is the call that the walk saves, and the more machine code there is.
const HANDED: u32 = 60;

/// What an instruction of a builtin's walk is for, where it is not to be told from the
/// instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    /// A `test`: whether the register has a list, and one that can be walked here. It goes on
    /// where it has, and jumps where not. The registers from `behind` on are the walk's and its
    /// function's, and nobody else has anything in them. The builtin is `filter`, or `map`.
    Asks { behind: u32, filters: bool },
    /// A `test` of the register with the function, where that has a name: whether it's the one
    /// that is written here ([`Spliced::asks_for`]).
    Holds { filters: bool },
    /// A `newlist` with room for what comes of the walk over the list in register `of`: for as
    /// many as that has, but for no more of a `filter` than a list has in its own block. Or what
    /// comes of it `is_a_copy` of that one.
    Makes {
        of: u32,
        filters: bool,
        is_a_copy: bool,
    },
    /// The `iternext`. The item is the argument of function `func`.
    Next { func: u32 },
    /// An `appendlist` to the list that is made. There is room, but of a `filter` not always:
    /// the function returns by the bytecode then. It stands in the function that the builtin calls. So it
    /// says where the builtin itself is called, by the function that is in and the pc there. That's none
    /// for a copy.
    Gives {
        filters: bool,
        call: Option<(u32, u32)>,
    },
    /// The `mov` of the list that was made to where the call leaves it.
    Made { filters: bool },
    /// The `mov` of a copy of the list to where the walk has it. The copy lies as the list does.
    Copied,
    /// The `jmp` to what comes behind the call. Nobody reads the registers from `behind` on any
    /// more, and here a body can leave again: what they have goes.
    Ends { behind: u32 },
}

/// A function that can be written where it is called.
pub(crate) struct Bare {
    pub(crate) code: Vec<Option<DecodedInstr>>,
    /// Its instructions.
    pub(crate) size: u32,
    /// How often a call runs each ([`plan::shares`]).
    pub(crate) shares: BTreeMap<u32, u32>,
    /// The registers past its arguments that it may read before it writes
    /// them.
    nulls: Vec<u32>,
    live: Live,
    /// The pcs something jumps to.
    targets: BTreeSet<u32>,
    /// The arguments it only reads, each by its number and as one operand: an
    /// instruction can be given another register for it.
    lendable: Vec<bool>,
    /// It reads variables it captured: a frame of it holds its closure.
    captures: bool,
    /// It may call a function of the script's.
    calls: bool,
    /// One of those is a method that a map has.
    calls_a_method: bool,
    /// Where it calls one of its own arguments, or hands one on to a function that it calls, by
    /// the pcs of these calls: `None` for the function that is called, or the number that the
    /// argument has there, and the number it has here.
    takes: BTreeMap<u32, Vec<Takes>>,
    /// It has a loop.
    turns: bool,
    arity: u32,
}

/// How a function that calls itself soon ends for some arguments.
///
/// It begins with some instructions that every call runs, and a test of its arguments. On one
/// side of that it calls itself, and the other one is short.
struct Short {
    /// The function without the long side: where that begins an instruction stands that
    /// leaves to the bytecode. Nobody comes there who was asked before.
    bare: Bare,
    /// What puts a number into a register that the test reads, and the test. Beside these it
    /// reads arguments that nothing in front of it writes.
    asks: Vec<DecodedInstr>,
    test: DecodedInstr,
    /// The test jumps to the short side, and goes on to the long one.
    jumps: bool,
    /// Where the long side begins.
    long: u32,
}

/// The functions of a module, and which of them can be written where they are
/// called.
pub(crate) struct Bares<'m> {
    functions: Vec<&'m BcFunction>,
    bare: Vec<Option<Bare>>,
    /// The short way of each that has one.
    short: Vec<Option<Short>>,
    /// The functions a profile saw called through a value, by the function the
    /// call is in and its pc there: the ones that can be written there.
    targets: BTreeMap<Place, Vec<u32>>,
    /// It is a profile of runs that says it, so each of these calls came. Else the program
    /// says whom a call would reach, and nobody how often it comes.
    is_counted: bool,
    /// Whether `map` and `filter` are methods of lists alone in this program: no map in it has a
    /// function under that name.
    of_lists: [bool; 2],
    /// Whose variable each captured one of each function is: the function that
    /// has it, and its register there.
    variables: Vec<Vec<(u32, u32)>>,
    /// The calls of a list's `map` or `filter` that are given a function which is known, by the
    /// function the call is in and its pc.
    handed: BTreeMap<Place, Handed>,
    /// The `callf`s that give a function which is known to one that calls it, by the function each
    /// is in and its pc.
    given: BTreeMap<Place, Vec<Given>>,
}

/// A function's own argument that it calls, or hands on to another function.
#[derive(Clone, Copy)]
struct Takes {
    /// Which argument of the function that it calls gets it. None if it's the one that is called.
    to: Option<u32>,
    /// Which of its own it is.
    own: u32,
    /// The pc of the `mov` that puts it there.
    mov: u32,
}

/// An argument of a call that is a function which is known, where the called function calls it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Given {
    /// Which argument.
    p: u32,
    pub(crate) func: u32,
    /// The pc of its `closure`, where that is written in the call.
    made: Option<u32>,
}

/// The same in the one function, for the call that has it.
#[derive(Clone)]
struct Handing {
    p: u32,
    func: u32,
    /// Where it finds what it captured, if its `closure` is written in a call in place: in the
    /// registers of the function around.
    taken: Option<Vec<Taken>>,
    /// Which of [`Splicer::lates`] it is.
    late: Option<usize>,
    /// The pc of the `mov` that hands it on, if the call around was handed it.
    mov: Option<u32>,
}

/// A function that a call in place is handed and that isn't made, as long as nobody wants its value.
struct Unmade {
    /// Each call that has it in a register, counted from 1, and what puts it there: its `closure`,
    /// and for each other the `mov` that hands it on, or that has it called.
    rows: Vec<(u32, Placed)>,
    /// The item that is its `closure`, and that one's operand and the places of all from there up to
    /// the call, as they were.
    closure: usize,
    made: u32,
    was: Vec<At>,
    /// Somebody wants the value after all: a call of it that didn't go in place.
    is_wanted: bool,
}

impl Unmade {
    /// The `closure` that is one of `items` makes nothing, but for a null in its register. From there up
    /// to item `end`, where the call is that it's for, whoever goes on with the bytecode goes on at
    /// the `closure` and does all of it: other registers are copied there, and other functions made.
    /// What it was.
    fn leaves_out(items: &mut [Item], (closure, end): (usize, usize)) -> Option<(u32, Vec<At>)> {
        let its = items.get_mut(closure)?;
        let (made, own) = (its.b, its.at);
        (its.op, its.b) = (Op::LOADNULL, 0);
        let places = items.get_mut(closure..end)?.iter_mut().map(|item| {
            let at = At { added: true, ..own };
            std::mem::replace(&mut item.at, at)
        });
        Some((made, places.collect()))
    }

    /// As it was.
    fn puts_back(&self, items: &mut [Item]) -> Option<()> {
        let its = items.get_mut(self.closure)?;
        (its.op, its.b) = (Op::CLOSURE, self.made);
        for (item, at) in items.get_mut(self.closure..)?.iter_mut().zip(&self.was) {
            item.at = *at;
        }
        Some(())
    }
}

/// The registers that the copies among these items read of what was there before them. A variable that
/// has a cell in the bytecode is read into a register of the call's first, and that one is copied to
/// where the argument goes. So one may read what another has just put there.
fn what_copies_read(items: &[Item]) -> Vec<u32> {
    let (mut read, mut written) = (Vec::new(), BTreeSet::new());
    for item in items {
        if item.op == Op::MOV && !written.contains(&item.b) {
            read.push(item.b);
        }
        written.insert(item.a);
    }
    read
}

/// The functions in each function, by their numbers in the VM's order: a function, and then those
/// in it with what is in them.
fn children(main: Option<&&BcFunction>, functions: usize) -> Vec<Vec<u32>> {
    fn count(f: &BcFunction, at: &mut u32, out: &mut Vec<Vec<u32>>) {
        let own = *at as usize;
        *at += 1;
        out.push(Vec::new());
        for child in &f.children {
            let next = *at;
            if let Some(own) = out.get_mut(own) {
                own.push(next);
            }
            count(child, at, out);
        }
    }
    let mut children = Vec::with_capacity(functions);
    if let Some(main) = main {
        count(main, &mut 0, &mut children);
    }
    children
}

/// A function that is given to a list's `map` or `filter`.
#[derive(Clone, Copy, Debug)]
struct Handed {
    func: u32,
    /// The pc of the `closure` that makes a value of it, where it's written in the call. One
    /// that has a name comes in a register: it's most likely this one, and is asked for.
    made: Option<u32>,
    /// The call is of `filter`.
    filters: bool,
    /// The function writes to no list that was there before ([`crate::walked`]). So the walk is
    /// over the list itself.
    spares: bool,
}

/// The functions that such calls are given ([`Bares::handed`]): those that are written there,
/// and those of a variable that has one for good. `variables` are [`Bares::variables`].
fn handed(
    functions: &[&BcFunction],
    variables: &[Vec<(u32, u32)>],
    children: &[Vec<u32>],
) -> BTreeMap<Place, Handed> {
    let filters = |f: &BcFunction, k: u32| match f.constants.get(k as usize) {
        Some(Constant::Str(name)) if name == "map" => Some(false),
        Some(Constant::Str(name)) if name == "filter" => Some(true),
        _ => None,
    };
    let has_one = |f: &BcFunction| (0..f.constants.len() as u32).any(|k| filters(f, k).is_some());
    let mut out = BTreeMap::new();
    for ((func, f), children_of) in (0u32..).zip(functions).zip(children) {
        // Most functions have none.
        let Some(code) = has_one(f).then(|| decode_table(&f.instrs).ok()).flatten() else {
            continue;
        };
        let code = code.1;
        let targets = targets(f, &code);
        for d in code.iter().flatten() {
            let is_one = d.op == Op::CALLM && d.c == 1;
            let Some(filters) = filters(f, d.b_u).filter(|_| is_one) else {
                continue;
            };
            let known = match written_in(f, &code, &targets, (d, d.a + 1)) {
                Some((made, child)) => {
                    let of = children_of.get(child as usize);
                    of.map(|of| (*of, Some(made)))
                }
                None => {
                    let captured = variables.get(func as usize).map_or(&[][..], Vec::as_slice);
                    let is = argument_of(&code, d).and_then(|it| match it.op {
                        // (A question is asked in front of it.)
                        Op::MOV => function_in(f, &code, children_of, (it.pc, it.b_u), None),
                        Op::GETUP => {
                            let (of, reg) = captured.get(it.b_u as usize).copied()?;
                            let its = children.get(of as usize)?;
                            held_for_good(functions.get(of as usize)?, its, reg)
                        }
                        _ => None,
                    });
                    is.map(|of| (of, None))
                }
            };
            if let Some((of, made)) = known {
                let of = Handed {
                    func: of,
                    made,
                    filters,
                    spares: false,
                };
                out.insert((func, d.pc), of);
            }
        }
    }
    out
}

/// Whether the function of `it` calls its argument number `p`, by itself or by a function that it
/// hands it on to: `at` finds that one.
fn calls_its<'b>(
    (bare, f): (&'b Bare, &'b BcFunction),
    p: u32,
    deep: usize,
    at: &dyn Fn(u32) -> Option<(&'b Bare, &'b BcFunction)>,
) -> bool {
    bare.takes.iter().any(|(pc, takes)| {
        takes.iter().filter(|its| its.own == p).any(|its| {
            let Some(q) = its.to else {
                return true;
            };
            let d = bare.code.get(*pc as usize).and_then(Option::as_ref);
            let called = d.and_then(|d| f.callees.get(d.c as usize));
            let called = called.filter(|_| deep > 0).and_then(|called| at(*called));
            called.is_some_and(|called| calls_its(called, q, deep - 1, at))
        })
    })
}

/// The `callf`s that give a function to one that calls it, where it's known which one that is
/// ([`Bares::given`]): the register has it on every way that leads to the call. `children` are the
/// functions in each function.
fn given(
    functions: &[&BcFunction],
    children: &[Vec<u32>],
    bare: &[Option<Bare>],
) -> BTreeMap<Place, Vec<Given>> {
    let at = |func: u32| {
        let bare = bare.get(func as usize)?.as_ref()?;
        Some((bare, *functions.get(func as usize)?))
    };
    let mut out = BTreeMap::new();
    for ((func, f), children_of) in (0u32..).zip(functions).zip(children) {
        // Who makes no function has none to give, but for one that somebody made elsewhere.
        if children_of.is_empty() {
            continue;
        }
        let of = |callee: &u32| {
            let its = at(*callee);
            let arity = its.map_or(0, |(bare, _)| bare.arity);
            let calls = |p: &u32| its.is_some_and(|its| calls_its(its, *p, DEEP, &at));
            (0..arity).filter(calls).collect::<Vec<u32>>()
        };
        let calls: Vec<Vec<u32>> = f.callees.iter().map(of).collect();
        if calls.iter().all(Vec::is_empty) {
            continue;
        }
        let Ok((_, code)) = decode_table(&f.instrs) else {
            continue;
        };
        let cells = code.iter().flatten().filter(|d| d.op == Op::CELLNEW);
        let cells: BTreeSet<u32> = cells.map(|d| d.a).collect();
        let targets = targets(f, &code);
        for d in code.iter().flatten().filter(|d| d.op == Op::CALLF) {
            let its = calls.get(d.c as usize).map_or(&[][..], Vec::as_slice);
            let known = its.iter().filter_map(|p| {
                let place = (d.pc, d.a + 1 + p);
                if let Some((made, child)) = written_in(f, &code, &targets, (d, place.1)) {
                    let func = *children_of.get(child as usize)?;
                    let made = Some(made);
                    return Some(Given { p: *p, func, made });
                }
                let func = function_in(f, &code, children_of, place, Some(&cells))?;
                let made = None;
                Some(Given { p: *p, func, made })
            });
            let known: Vec<Given> = known.collect();
            if !known.is_empty() {
                out.insert((func, d.pc), known);
            }
        }
    }
    out
}

/// The instruction that puts the argument of the method call `d` into its register, in front of
/// the call. The list may be copied behind it.
fn argument_of(code: &[Option<DecodedInstr>], d: &DecodedInstr) -> Option<DecodedInstr> {
    let before = code.get(..d.pc as usize)?.iter().rev().flatten();
    let mut before = before.skip_while(|it| it.op == Op::MOV && it.a != d.a + 1);
    before.next().filter(|it| it.a == d.a + 1).copied()
}

/// Whether the instruction `d` puts something into register `reg`, or a cell.
fn puts_into(d: &DecodedInstr, reg: u32) -> bool {
    let its = typed::writes(d);
    let is_its = its.regs.iter().any(|(r, _)| *r == reg);
    is_its || its.above.is_some_and(|above| reg >= above) || d.op == Op::CELLNEW && d.a == reg
}

/// The function that register `reg` of `f` has at `pc`, whichever way leads there: there is one
/// instruction that it's from, a `closure`, or a copy of what one made. `children` are the
/// functions in `f`, by their numbers.
///
/// With `cells`, those of `f`, that is so for certain, and nobody has to ask. In the register of a
/// cell anybody may have put another function meanwhile. An error leads into a catch from the middle
/// of its `try`, with whatever the registers had there, and none of [`flow::Flow::succs`] says so. And
/// where a `finally` goes on that is one block for all who come into it, nobody can say here.
/// Without `cells` it's the one that it most likely is, for whoever asks.
fn function_in(
    f: &BcFunction,
    code: &[Option<DecodedInstr>],
    children: &[u32],
    (pc, reg): (u32, u32),
    cells: Option<&BTreeSet<u32>>,
) -> Option<u32> {
    let flow = flow::flow(f).ok()?;
    if cells.is_some() && flow.keeps_records() {
        return None;
    }
    let mut before: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for (pc, ways) in &flow.succs {
        for to in ways {
            before.entry(*to).or_default().push(*pc);
        }
    }
    let (mut pc, mut reg) = (pc, reg);
    // One copy of another and of another again: no script needs more.
    for _ in 0..4 {
        if cells.is_some_and(|cells| cells.contains(&reg)) {
            return None;
        }
        let mut from = BTreeSet::new();
        let (mut seen, mut open) = (BTreeSet::from([pc]), vec![pc]);
        while let Some(at) = open.pop() {
            if at == 0 {
                return None;
            }
            for (raised, caught) in into_a_catch(&flow, at).filter(|_| cells.is_some()) {
                // The catch has the error itself in there.
                if caught == reg {
                    return None;
                }
                // What raises has written nothing.
                if seen.insert(raised) {
                    open.push(raised);
                }
            }
            for way in before.get(&at).into_iter().flatten() {
                let d = code.get(*way as usize)?.as_ref()?;
                if puts_into(d, reg) {
                    from.insert(d.pc);
                } else if seen.insert(*way) {
                    open.push(*way);
                }
            }
        }
        let (Some(one), 1) = (from.first(), from.len()) else {
            return None;
        };
        let d = code.get(*one as usize)?.as_ref()?;
        match d.op {
            Op::CLOSURE => return children.get(d.b_u as usize).copied(),
            Op::MOV => (pc, reg) = (d.pc, d.b_u),
            _ => return None,
        }
    }
    None
}

/// The pcs that an error leads from to `at`, if a catch begins there, or a `finally`, in a function
/// that is quiet. Each with the register that gets the error.
fn into_a_catch(flow: &flow::Flow, at: u32) -> impl Iterator<Item = (u32, u32)> + '_ {
    let quiet = flow.quiet.as_ref();
    let begins = flow.handler_entries.iter();
    let begins = begins
        .flat_map(|h| [h.handler_pc, h.finally_pc])
        .any(|pc| pc == at);
    let from = flow.pcs.iter().filter(move |_| begins);
    from.filter_map(move |pc| {
        let quiet = quiet?;
        // (An `exit` runs a `finally`, and no catch.)
        let mut takes = quiet
            .at(*pc as usize)
            .into_iter()
            .chain(quiet.after_exit(*pc as usize));
        takes.find_map(|takes| {
            let h = flow.handler_entries.get(takes.handler as usize)?;
            let lands = match takes.waits {
                true => (h.finally_pc, RESERVED_U32),
                false => (h.handler_pc, h.catch_reg),
            };
            (lands.0 == at).then_some((*pc, lands.1))
        })
    })
}

/// The function that register `reg` of `f` has whenever it has anything: it's written at one
/// place alone, and gets one function there. `children` are the functions in `f`, by their
/// numbers. (Whether it's there where somebody reads it is asked when the code runs.)
fn held_for_good(f: &BcFunction, children: &[u32], reg: u32) -> Option<u32> {
    let (_, code) = decode_table(&f.instrs).ok()?;
    let mut writes = code.iter().flatten().filter(|d| puts_into(d, reg));
    let one = writes.next().filter(|_| reg >= u32::from(f.arity))?;
    match (one.op, writes.next()) {
        (Op::CLOSURE, None) => children.get(one.b_u as usize).copied(),
        (Op::MOV, None) => function_in(f, &code, children, (one.pc, one.b_u), None),
        _ => None,
    }
}

/// The `closure` that makes the argument in register `reg` of the call `d` of `f`, by its pc, and
/// which of the functions in `f` it is of. There is one way from it to the call, on which other
/// registers are copied, and none of them to a variable that the function captures, and other
/// functions made.
fn written_in(
    f: &BcFunction,
    code: &[Option<DecodedInstr>],
    targets: &BTreeSet<u32>,
    (d, reg): (&DecodedInstr, u32),
) -> Option<(u32, u32)> {
    let mut after = d.pc;
    let mut written = BTreeSet::new();
    for it in code.get(..d.pc as usize)?.iter().rev().flatten() {
        if targets.contains(&after) {
            return None;
        }
        match it.op {
            Op::MOV | Op::CLOSURE if it.a != reg => written.insert(it.a),
            Op::CLOSURE => {
                let of = f.children.get(it.b_u as usize)?;
                let own = |up: &UpvalDesc| up.kind == UpvalKind::ParentLocal;
                let mut taken = of.upvalues.iter().filter(|up| own(up));
                let stays = !taken.any(|up| written.contains(&u32::from(up.index)));
                return stays.then_some((it.pc, it.b_u));
            }
            _ => return None,
        };
        after = it.pc;
    }
    None
}

/// The variable each captured one of each function is, in the functions' own
/// order ([`Bares::variables`]): the function around has it in a register, or
/// captured it itself.
fn variables(main: &BcFunction) -> Vec<Vec<(u32, u32)>> {
    fn walk(f: &BcFunction, around: Option<u32>, out: &mut Vec<Vec<(u32, u32)>>) {
        let func = out.len() as u32;
        let of = |up: &UpvalDesc| {
            let around = around.unwrap_or(func);
            let its = |k: u16| out.get(around as usize)?.get(k as usize).copied();
            match up.kind {
                UpvalKind::ParentLocal => (around, u32::from(up.index)),
                // No verified function names one that is not there.
                UpvalKind::ParentUpvalue => its(up.index).unwrap_or((u32::MAX, 0)),
            }
        };
        let own = f.upvalues.iter().map(of).collect();
        out.push(own);
        for child in &f.children {
            walk(child, Some(func), out);
        }
    }
    let mut out = Vec::new();
    walk(main, None, &mut out);
    out
}

impl<'m> Bares<'m> {
    /// Those of `functions`, the module's in the VM's order; `seen` are the
    /// calls through a value that a profile holds, each by the function it is
    /// in and its pc there, with the functions it saw there.
    pub(crate) fn of(
        functions: &[&'m BcFunction],
        seen: impl Iterator<Item = (Place, Vec<u32>)>,
    ) -> Bares<'m> {
        let mut targets: BTreeMap<Place, Vec<u32>> = seen.collect();
        let through = targets.values().flatten();
        let variables = functions.first().map_or(Vec::new(), |main| variables(main));
        let children = children(functions.first(), functions.len());
        let mut handed = handed(functions, &variables, &children);
        let written = handed.values().map(|of| &of.func);
        let named = functions.iter().flat_map(|f| &f.callees);
        let named: BTreeSet<u32> = named.chain(through).chain(written).copied().collect();
        let bare = (0u32..)
            .zip(functions)
            .map(|(func, f)| match named.contains(&func) {
                true => Bare::of(f),
                false => None,
            });
        let mut bare: Vec<Option<Bare>> = bare.collect();
        let given = given(functions, &children, &bare);
        for of in given.values().flatten() {
            let its = functions.get(of.func as usize);
            if let (Some(none @ None), Some(f)) = (bare.get_mut(of.func as usize), its) {
                *none = Bare::of(f);
            }
        }
        let numbered = (0u32..).zip(functions);
        let has_form = |func: u32| bare.get(func as usize).is_some_and(Option::is_some);
        let short = numbered.map(|(func, f)| match has_form(func) {
            true => Short::of(func, f),
            false => None,
        });
        let short: Vec<Option<Short>> = short.collect();
        for ((func, pc), targets) in &mut targets {
            let f = functions.get(*func as usize);
            let d = f.and_then(|f| cigscript::cig_bytecode::instr::decode(&f.instrs, *pc).ok());
            // `C` is how many registers more than one the call gives.
            let d = d.filter(|d| d.op == Op::CALL && d.c == 0);
            targets.retain(|target| {
                let bare = bare.get(*target as usize).and_then(Option::as_ref);
                bare.is_some_and(|bare| d.as_ref().is_some_and(|d| d.b_u == bare.arity))
            });
            targets.truncate(MOST_TARGETS);
        }
        targets.retain(|_, targets| !targets.is_empty());
        handed.retain(|_, of| {
            let bare = bare.get(of.func as usize).and_then(Option::as_ref);
            bare.is_some_and(|bare| bare.arity == 1 && bare.size <= HANDED)
        });
        if !handed.is_empty() {
            let these = handed.values().map(|of| of.func);
            let spares = crate::walked::sparing(functions, these);
            for of in handed.values_mut() {
                of.spares = spares.get(&of.func) == Some(&true);
            }
        }
        Bares {
            bare,
            handed,
            given,
            short,
            variables,
            functions: functions.to_vec(),
            targets,
            is_counted: true,
            of_lists: [false; 2],
        }
    }

    /// With what is known of the builtins that walk a list: `of_lists` says of each name whether nothing but a
    /// list has a method under it in this program.
    pub(crate) fn whose_walks(mut self, of_lists: impl Fn(&str) -> bool) -> Bares<'m> {
        self.of_lists = ["map", "filter"].map(of_lists);
        self
    }

    /// Whether nothing but a list has a `filter`, or a `map` ([`Bares::whose_walks`]).
    fn only_lists_walk(&self, filters: bool) -> bool {
        self.of_lists[usize::from(filters)]
    }

    /// The same where no run was counted: it's the program that says whom a call reaches.
    pub(crate) fn uncounted(mut self) -> Bares<'m> {
        self.is_counted = false;
        let mut targets = std::mem::take(&mut self.targets);
        let mut loops: BTreeMap<u32, Vec<(u32, u32)>> = BTreeMap::new();
        for ((caller, pc), to) in &mut targets {
            let loops = loops.entry(*caller).or_insert_with(|| {
                let code = self.function(*caller).map(|f| decode_table(&f.instrs));
                code.and_then(Result::ok)
                    .map_or(Vec::new(), |(_, code)| plan::loop_spans(&code))
            });
            let is_repeated = loops.iter().any(|(from, to)| (*from..*to).contains(pc));
            let most = if is_repeated { REPEATED } else { TOLD };
            to.retain(|func| self.at(*func).is_some_and(|bare| bare.size <= most));
        }
        targets.retain(|_, to| !to.is_empty());
        self.targets = targets;
        self
    }

    /// The functions the call through a value at `pc` of function `func` is
    /// written for.
    pub(crate) fn targets(&self, func: u32, pc: u32) -> &[u32] {
        self.targets.get(&(func, pc)).map_or(&[], Vec::as_slice)
    }

    /// The walks of builtins in function `func` that can be written there, by the pcs of the
    /// calls, each with the function that it calls.
    pub(crate) fn walks(&self, func: u32) -> impl Iterator<Item = (u32, u32)> + '_ {
        let each = self.handed.range((func, 0)..=(func, u32::MAX));
        each.map(|((_, pc), of)| (*pc, of.func))
    }

    /// The calls of function `func` that give a function to one that calls it, by their pcs: each
    /// with the function that is called, and those that it's given. Those alone that can go in
    /// place with what they are given.
    pub(crate) fn walks_of_its_own(&self, func: u32) -> impl Iterator<Item = (u32, u32, &[Given])> {
        let each = self.given.range((func, 0)..=(func, u32::MAX));
        each.filter_map(move |((_, pc), given)| {
            let f = self.function(func)?;
            let d = cigscript::cig_bytecode::instr::decode(&f.instrs, *pc).ok()?;
            let called = *f.callees.get(d.c as usize)?;
            let can_be = called != func && self.calls_those_alone(called, given, DEEP);
            can_be.then_some((*pc, called, given.as_slice()))
        })
    }

    /// The registers of the loop that the `iterprep` at `pc` of `func` begins, if it may walk its
    /// list itself where these registers hold these functions ([`crate::walked::with`]).
    pub(crate) fn begins_with(&self, at: Place, hold: &BTreeMap<u32, u32>) -> Option<Vec<Through>> {
        crate::walked::with(&self.functions, at, hold)
    }

    /// Whether function `func` does nothing with its argument number `p` but to call it, or to hand
    /// it on to a function that does nothing else with it. So nobody needs a value of it.
    fn only_calls_it(&self, func: u32, p: u32, deep: usize) -> bool {
        let Some((bare, f)) = self.at(func).zip(self.function(func)) else {
            return false;
        };
        let takes = bare.takes.iter().flat_map(|(pc, takes)| {
            let of_it = takes.iter().filter(|it| it.own == p);
            of_it.map(move |it| (*pc, it.to))
        });
        let takes: Vec<(u32, Option<u32>)> = takes.collect();
        let reads = bare.code.iter().flatten();
        let reads = reads.filter(|d| typed::reads(d, f).contains(&p));
        // Each `mov` of it is in front of one of those calls.
        let is_theirs = reads.clone().all(|d| d.op == Op::MOV) && reads.count() == takes.len();
        is_theirs
            && takes.iter().all(|(pc, q)| {
                let Some(q) = *q else {
                    return true;
                };
                let d = bare.code.get(*pc as usize).and_then(Option::as_ref);
                let called = d.and_then(|d| f.callees.get(d.c as usize));
                called.is_some_and(|called| deep > 0 && self.only_calls_it(*called, q, deep - 1))
            })
    }

    /// Whether every call that function `func` makes, where it's `given` these, is of one of them,
    /// or of a function that calls nobody or does the same with what it's handed on. Each can go
    /// in place, and is called with as many arguments as it takes.
    fn calls_those_alone(&self, func: u32, given: &[Given], deep: usize) -> bool {
        let Some((bare, f)) = self.at(func).zip(self.function(func)) else {
            return false;
        };
        if !bare.calls {
            return true;
        }
        if bare.calls_a_method || deep == 0 {
            return false;
        }
        let of = |p: u32| given.iter().find(|of| of.p == p);
        let calls = bare.code.iter().flatten();
        let mut calls = calls.filter(|d| matches!(d.op, Op::CALL | Op::CALLF));
        calls.all(|d| {
            let takes = bare.takes.get(&d.pc).map_or(&[][..], Vec::as_slice);
            if d.op == Op::CALL {
                let its = takes.iter().find_map(|its| of(its.own));
                let its = its.and_then(|of| self.at(of.func)).filter(|_| d.c == 0);
                // (One with a loop that calls others would stay a call in there, and then
                // nothing is gained by the walk around it.)
                return its.is_some_and(|its| its.arity == d.b_u && !(its.turns && its.calls));
            }
            let handed_on = takes.iter().filter_map(|its| {
                let func = of(its.own)?.func;
                let made = None;
                Some(Given {
                    p: its.to?,
                    func,
                    made,
                })
            });
            let handed_on: Vec<Given> = handed_on.collect();
            let called = f.callees.get(d.c as usize);
            called.is_some_and(|called| {
                *called != func && self.calls_those_alone(*called, &handed_on, deep - 1)
            })
        })
    }

    /// The calls through a value of function `func` that are written for some
    /// function, by their pcs, each with the functions.
    pub(crate) fn through(&self, func: u32) -> impl Iterator<Item = (u32, &[u32])> + '_ {
        let each = self.targets.range((func, 0)..=(func, u32::MAX));
        each.map(|((_, pc), targets)| (*pc, targets.as_slice()))
    }

    /// The variables function `func` captured ([`Self::variables`]).
    fn captured(&self, func: u32) -> &[(u32, u32)] {
        self.variables.get(func as usize).map_or(&[], Vec::as_slice)
    }

    /// What function `func` leaves to the interpreter, whatever its operands
    /// are: `left` says it of an instruction. An argument that two of those
    /// read is not lent. Each of them is given a copy, and with two of them the
    /// call's own would have been one.
    pub(crate) fn is_known_to_leave(&mut self, func: u32, left: impl Fn(&DecodedInstr) -> bool) {
        let (Some(Some(bare)), Some(f)) = (
            self.bare.get_mut(func as usize),
            self.functions.get(func as usize),
        ) else {
            return;
        };
        for (p, lendable) in (0u32..).zip(&mut bare.lendable) {
            let instrs = bare.code.iter().flatten();
            let given = instrs.filter(|d| left(d) && typed::reads(d, f).contains(&p));
            *lendable &= given.count() <= 1;
        }
    }

    /// Whether a function may be called from inside of `func` where that is in place: by an
    /// instruction of its own, or by the function that a builtin's walk in it has in place. The
    /// runtime makes frames of all calls around the one that is made, and that one may be `deep`.
    fn may_call(&self, func: u32, deep: usize) -> bool {
        let mut walks = self.handed.range((func, 0)..=(func, u32::MAX));
        self.at(func).is_none_or(|bare| bare.calls)
            || walks.any(|(_, of)| deep == 0 || self.may_call(of.func, deep - 1))
    }

    /// Function `func` calls one that a map has, under a name of the runtime's.
    pub(crate) fn is_known_to_call(&mut self, func: u32) {
        if let Some(Some(bare)) = self.bare.get_mut(func as usize) {
            bare.calls = true;
        }
    }

    /// Function `func`, where it can be written in place.
    pub(crate) fn at(&self, func: u32) -> Option<&Bare> {
        self.bare.get(func as usize)?.as_ref()
    }

    fn function(&self, func: u32) -> Option<&'m BcFunction> {
        self.functions.get(func as usize).copied()
    }

    /// Whether the instruction `d` of function `func` calls that function.
    pub(crate) fn is_of_itself(&self, func: u32, d: &DecodedInstr) -> bool {
        let callees = self.function(func).map_or(&[][..], |f| &f.callees);
        d.op == Op::CALLF && callees.get(d.c as usize) == Some(&func)
    }

    /// Whether function `func` has a short way.
    pub(crate) fn has_a_short_way(&self, func: u32) -> bool {
        self.short(func).is_some()
    }

    /// The short way of function `func`, if it has one.
    fn short(&self, func: u32) -> Option<&Short> {
        self.short.get(func as usize)?.as_ref()
    }

    /// What there is of `func` where a call of it is written: its short way alone, or all.
    fn written(&self, func: u32, is_short: bool) -> Option<&Bare> {
        match is_short {
            true => self.short(func).map(|short| &short.bare),
            false => self.at(func),
        }
    }
}

impl Bare {
    /// Whether register `r` of the function is read from `pc` on, before anything else is put into it.
    pub(crate) fn reads_from(&self, pc: u32, r: u32) -> bool {
        self.live.before(pc, r)
    }

    fn of(f: &BcFunction) -> Option<Bare> {
        // A `wide` takes a word more.
        if f.instrs.len() as u32 > 2 * MOST {
            return None;
        }
        let (_, code) = decode_table(&f.instrs).ok()?;
        Bare::with(f, code)
    }

    /// The same of `f` where these are the instructions of it that count.
    fn with(f: &BcFunction, code: Vec<Option<DecodedInstr>>) -> Option<Bare> {
        let holds_registers_alone = f.regions.is_empty()
            && f.region_rows.is_empty()
            && f.children.iter().all(captures_registers)
            && !f.requires_burn;
        if !holds_registers_alone {
            return None;
        }
        let flow = flow::flow(f).ok()?;
        if flow.keeps_records() {
            return None;
        }
        let known = |d: &DecodedInstr| {
            !matches!(ops::answer(d.op), Answer::Declined | Answer::Prefix) && d.op != Op::TAILCALL
        };
        let long = |d: &DecodedInstr| match crate::alone::is_asked(f, d) {
            true => ASKED,
            false => 1,
        };
        let size = code.iter().flatten().map(long).sum();
        let turns = !flow.loop_heads.is_empty() || flow::has_loops(&code);
        let fits = size <= MOST && flow.cells.is_empty();
        if !fits || !code.iter().flatten().all(known) {
            return None;
        }
        let live = live::live(f, &flow);
        let past = u32::from(f.arity)..f.reg_count;
        let nulls = past.filter(|r| live.before(0, *r)).collect();
        let method = |d: &DecodedInstr| flow.method(f, d).is_some();
        let lendable = (0..u32::from(f.arity)).map(|p| is_lendable(f, &code, p));
        Some(Bare {
            size,
            nulls,
            live,
            targets: targets(f, &code),
            shares: plan::shares(&flow, &code),
            lendable: lendable.collect(),
            captures: !f.upvalues.is_empty(),
            calls: code.iter().flatten().any(|d| calls_another(f, &flow, d)),
            calls_a_method: code.iter().flatten().any(method),
            takes: takes(f, &code),
            turns,
            arity: u32::from(f.arity),
            code,
        })
    }
}

impl Short {
    /// How many instructions it has at most, with those that every call runs.
    const MOST: usize = 24;

    /// The short way of `f`, which is function `func`.
    fn of(func: u32, f: &BcFunction) -> Option<Short> {
        let is_itself = |d: &DecodedInstr| {
            d.op == Op::CALLF
                && f.callees
                    .get(d.c as usize)
                    .is_some_and(|callee| *callee == func)
        };
        // An error on the short way would be for a `try` whose catch isn't there.
        if !f.handlers.is_empty() {
            return None;
        }
        let (_, code) = decode_table(&f.instrs).ok()?;
        // One that calls itself once goes down a list, and has one such end.
        if code.iter().flatten().filter(|d| is_itself(d)).count() < 2 {
            return None;
        }
        // Every call runs these, up to the first instruction that jumps.
        let targets = targets(f, &code);
        let mut first = Vec::new();
        let mut test = None;
        for d in code.iter().flatten() {
            if d.pc != 0 && targets.contains(&d.pc) {
                return None;
            }
            if flow::target_of(d).is_some() {
                test = Some(*d);
                break;
            }
            first.push(*d);
        }
        let asks_two = |d: &DecodedInstr| {
            let ops = [Op::EQJ, Op::NEJ, Op::LTJ, Op::LEJ, Op::TEST, Op::TESTN];
            ops.contains(&d.op)
        };
        let test = test.filter(asks_two)?;
        let writes = |d: &DecodedInstr, r: u32| {
            let its = typed::writes(d);
            its.regs.iter().any(|(q, _)| *q == r) || its.above.is_some_and(|above| r >= above)
        };
        let is_kept = |p: u32| p < u32::from(f.arity) && !first.iter().any(|d| writes(d, p));
        let mut asks: Vec<DecodedInstr> = Vec::new();
        for r in typed::reads(&test, f) {
            if is_kept(r) || asks.iter().any(|d| d.a == r) {
                continue;
            }
            // The last one of them is what the test finds.
            let d = first.iter().rfind(|d| writes(d, r))?;
            let is_plain = match d.op {
                Op::LOADINT | Op::LOADK | Op::LOADBOOL | Op::LOADNULL => true,
                Op::MOV => is_kept(d.b_u),
                _ => false,
            };
            if !is_plain {
                return None;
            }
            asks.push(*d);
        }
        // The side on which it calls itself is the long one.
        let flow = flow::flow(f).ok()?;
        let from = |pc: u32| {
            let (mut seen, mut open) = (BTreeSet::from([pc]), vec![pc]);
            while let Some(pc) = open.pop() {
                let next = flow.succs.get(&pc).into_iter().flatten();
                open.extend(next.filter(|pc| seen.insert(**pc)));
            }
            seen
        };
        let at = |pc: u32| code.get(pc as usize).copied().flatten();
        let has = |side: &BTreeSet<u32>, is: &dyn Fn(&DecodedInstr) -> bool| {
            side.iter().filter_map(|pc| at(*pc)).any(|d| is(&d))
        };
        let (on, off) = (test.pc + test.width, flow::target_of(&test)?);
        let sides = (from(on), from(off));
        let jumps = match (has(&sides.0, &is_itself), has(&sides.1, &is_itself)) {
            (true, false) => true,
            (false, true) => false,
            _ => return None,
        };
        let (short, long) = match jumps {
            true => (sides.1, on),
            false => (sides.0, off),
        };
        let turns = |d: &DecodedInstr| flow::target_of(d).is_some_and(|to| to <= d.pc);
        let mut kept: BTreeSet<u32> = first.iter().map(|d| d.pc).collect();
        kept.insert(test.pc);
        let is_apart = short.is_disjoint(&kept) && !short.contains(&long);
        kept.extend(short);
        if !is_apart || has(&kept, &turns) || kept.len() > Self::MOST {
            return None;
        }
        // Whatever else there was does nothing, and nobody comes to it.
        let leaves = Instr::abc(Op::THROW, 0, 0, 0);
        let mut instrs = vec![Instr::abc(Op::NOP, 0, 0, 0); f.instrs.len()];
        for d in kept.iter().filter_map(|pc| at(*pc)) {
            let its = d.pc as usize..(d.pc + d.width) as usize;
            instrs
                .get_mut(its.clone())?
                .copy_from_slice(f.instrs.get(its)?);
        }
        *instrs.get_mut(long as usize)? = leaves;
        let last = code.iter().flatten().last()?.pc;
        if !kept.contains(&last) {
            *instrs.last_mut()? = leaves;
        }
        let trimmed = BcFunction {
            instrs,
            ..f.clone()
        };
        let (_, mut code) = decode_table(&trimmed.instrs).ok()?;
        for (pc, d) in (0u32..).zip(&mut code) {
            if !kept.contains(&pc) && pc != long {
                *d = None;
            }
        }
        Some(Short {
            bare: Bare::with(&trimmed, code)?,
            asks,
            test,
            jumps,
            long,
        })
    }
}

/// Whether `d` calls a function that it names, one in a register, or one that a map has.
fn calls_another(f: &BcFunction, flow: &flow::Flow, d: &DecodedInstr) -> bool {
    matches!(d.op, Op::CALLF | Op::CALL) || flow.method(f, d).is_some()
}

/// Where `f` calls one of its arguments, or hands one on ([`Bare::takes`]). An argument that it
/// writes over is none of them, and the register of the call has it from a `mov` in front of that,
/// with one way from there to the call.
fn takes(f: &BcFunction, code: &[Option<DecodedInstr>]) -> BTreeMap<u32, Vec<Takes>> {
    let is_call = |d: &&DecodedInstr| matches!(d.op, Op::CALL | Op::CALLF);
    if f.arity == 0 || !code.iter().flatten().any(|d| is_call(&d)) {
        return BTreeMap::new();
    }
    let targets = targets(f, code);
    let is_caught_in = |p: u32| f.handlers.iter().any(|h| h.catch_reg == p);
    let is_kept = |p: u32| !is_caught_in(p) && !code.iter().flatten().any(|d| puts_into(d, p));
    let from = |d: &DecodedInstr, reg: u32| {
        let mut after = d.pc;
        for it in code.get(..d.pc as usize)?.iter().rev().flatten() {
            if targets.contains(&after) {
                return None;
            }
            if puts_into(it, reg) {
                let is_one = it.op == Op::MOV && it.b_u < u32::from(f.arity);
                return (is_one && is_kept(it.b_u)).then_some((it.b_u, it.pc));
            }
            after = it.pc;
        }
        None
    };
    let of = |d: &DecodedInstr| -> Vec<Takes> {
        let one = |to: Option<u32>| {
            let (own, mov) = from(d, to.map_or(d.a, |q| d.a + 1 + q))?;
            Some(Takes { to, own, mov })
        };
        match d.op {
            Op::CALL => one(None).into_iter().collect(),
            _ => (0..d.b_u).filter_map(|q| one(Some(q))).collect(),
        }
    };
    let calls = code.iter().flatten().filter(is_call);
    let each = calls.map(|d| (d.pc, of(d)));
    each.filter(|(_, of)| !of.is_empty()).collect()
}

/// Whether a closure of `child` takes what it captures from the registers of
/// the function that makes it: the runtime can make it in a call's place then,
/// where that function's own closure is nobody's to name.
fn captures_registers(child: &BcFunction) -> bool {
    child
        .upvalues
        .iter()
        .all(|up| up.kind == UpvalKind::ParentLocal)
}

/// The pcs a function's instructions jump to, and those where an error goes on, from
/// anywhere in a `try`.
fn targets(f: &BcFunction, code: &[Option<DecodedInstr>]) -> BTreeSet<u32> {
    let caught = f.handlers.iter().flat_map(|h| [h.handler_pc, h.finally_pc]);
    let jumps = code.iter().flatten().filter_map(flow::target_of);
    jumps.chain(caught).collect()
}

/// Whether `f` only reads its argument number `p`, and each instruction that
/// does names it as an operand. A range of registers cannot have one of them
/// elsewhere.
fn is_lendable(f: &BcFunction, code: &[Option<DecodedInstr>], p: u32) -> bool {
    for d in code.iter().flatten() {
        let written = typed::writes(d);
        if written.regs.iter().any(|(r, _)| *r == p) {
            return false;
        }
        if !typed::reads(d, f).contains(&p) {
            continue;
        }
        let info = d.op.info();
        let named = [(info.a, d.a), (info.b, d.b_u), (info.c, d.c)];
        let as_operand = named.contains(&(OperandKind::Reg, p));
        let in_a_list = typed::operands(d, f)
            .iter()
            .any(|operand| operand.reg() == Some(p));
        let in_a_range = named
            .iter()
            .any(|(kind, first)| *kind == OperandKind::RegRange && *first <= p);
        if in_a_range || !(as_operand || in_a_list) {
            return false;
        }
    }
    true
}

/// An argument that is read where the caller has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Lent {
    /// The register the call would have it in.
    pub(crate) to: u32,
    /// The register it is read in.
    pub(crate) from: u32,
}

/// Where an instruction of the one function is from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct At {
    /// The call in place it is in, by its place in [`Spliced::calls`] counted
    /// from 1; 0 where it is the function's own.
    pub(crate) within: u32,
    /// Its pc in the function that call is of: where that function's bytecode
    /// goes on when machine code stops in front of it.
    pub(crate) pc: u32,
    /// The pc there after it.
    pub(crate) next: u32,
    /// It does a part of what a call or a return does, and is no instruction
    /// of either function. The runtime cannot run it alone.
    pub(crate) added: bool,
}

/// One call written in place.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Call {
    /// Its row of the body's tables.
    pub(crate) placed: Placed,
    /// Its function's `R(0)`, in the function's registers.
    first: u32,
    /// How many registers its function has.
    regs: u32,
    /// It is a `callf`, which names its function.
    by_index: bool,
    /// The runtime reads the function of a frame of it from the register below its first:
    /// it's called through a value, and captured something or calls others ([`Bares::may_call`]).
    is_read: bool,
    /// Only the short way of its function is there ([`Short`]), and the call behind it.
    pub(crate) is_short: bool,
    /// A builtin makes it for each item of a list, and its walk is in place too. The runtime
    /// makes the function's value itself where it wants one.
    walk: Option<Walked>,
    /// Its function has a loop.
    turns: bool,
    /// Where the lists of its function begin among those of the whole.
    lists: u32,
    /// And where the functions in it begin among those in the whole.
    children: u32,
}

/// Who makes a call in place. That says which registers of the one function lie between those of the
/// function around and those of the one that is called, and whose they are.
enum By {
    /// The `callf`, or the `call`.
    Itself,
    /// A builtin, for each item of the list that it walks.
    ABuiltin(Walked),
}

impl Call {
    fn by(&self) -> By {
        self.walk.map_or(By::Itself, By::ABuiltin)
    }
}

/// The walk of a builtin that is in place.
#[derive(Clone, Copy, Debug)]
struct Walked {
    /// What its registers are counted from: the first one behind those of the function that
    /// the builtin is called in.
    behind: u32,
    /// The register that has the function, where it has a name.
    holds: Option<u32>,
    /// Where it goes on to the next item.
    next: Place,
    /// It is `filter`, and else `map`.
    filters: bool,
    /// Where it's called ([`Part::Gives`]).
    call: (u32, u32),
}

/// A function with the calls in it written in place: the bytecode of all of
/// them as one function.
#[derive(Debug)]
pub(crate) struct Spliced {
    pub(crate) f: BcFunction,
    /// How many registers the function itself has. `f` has those of its calls as
    /// well.
    regs: u32,
    /// The calls in place, each after the one it is inside of.
    pub(crate) calls: Vec<Call>,
    /// The functions that they are handed, or are of, and that aren't made: by the call that has one
    /// in a register, and the instruction that puts it there ([`Unmade::rows`]).
    late: Vec<(u32, Placed)>,
    /// The function's own variables that have a cell in the bytecode for the sake of such functions
    /// alone: each has none here, and lies in its register by itself. By the register, the pc of the
    /// first instruction that gives it one ([`Splicer::alone`]).
    alone: BTreeMap<u32, u32>,
    /// Where nobody comes in ([`Splicer::half_way`]).
    half_way: BTreeMap<u32, u32>,
    /// The function itself, by its number.
    func: u32,
    /// The pcs of the `closure`s that would share such a variable. They're for a call of whatever a map has
    /// under a builtin's name, and the bytecode makes both.
    shares: BTreeSet<u32>,
    /// The functions that calls in place are handed, by the call and which argument of it.
    handed: BTreeMap<(u32, u32), u32>,
    /// Where each instruction is from, by its pc in `f`.
    at: BTreeMap<u32, At>,
    /// Where the function's own instructions are in `f`, by their pcs.
    own: BTreeMap<u32, u32>,
    /// For a call and a pc of `f`: the first pc of that call's function that
    /// is there. What is left out is where the next one is.
    stands: BTreeMap<Place, u32>,
    due: BTreeMap<u32, Vec<Lent>>,
    read: BTreeMap<u32, Vec<Lent>>,
    framed: BTreeMap<u32, Vec<Lent>>,
    /// The questions in front of the functions a call through a value is
    /// written for, by their pcs in `f`.
    asks: BTreeMap<u32, u32>,
    /// The pcs that are reached when no question holds.
    seldom: BTreeSet<u32>,
    /// Where the short way of a call goes on behind that call ([`Short`]).
    backs: BTreeSet<u32>,
    /// The parts of builtins' walks, by their pcs, with the pc that the builtin's call has in the
    /// function it's in.
    parts: BTreeMap<u32, (Part, u32)>,
    /// The registers that the runtime reads if it goes on at a pc, beside those that are read
    /// from there on.
    wants: BTreeMap<u32, Vec<u32>>,
    /// The pcs between two calls of a builtin's.
    sealed: BTreeSet<u32>,
    /// The captured variables `f` names, by their numbers in it.
    captured: Vec<Captured>,
    /// Whose constants begin where in the ones of `f`, ascending: the function's
    /// own and then those of each that is in place.
    constants: Vec<(u32, u32)>,
    /// What the bytecode would miss somewhere ([`Spliced::finds_what_nobody_made`]).
    lacks: Option<String>,
}

impl Spliced {
    /// The rows of the calls in place, as the runtime has them, and behind them one for each
    /// register of theirs that has a function which isn't made, and for each variable that has no
    /// cell for that ([`Placed::LATE`]).
    pub(crate) fn rows(&self) -> Vec<Placed> {
        let calls = self.calls.iter().map(|call| call.placed);
        let late = self.late.iter().map(|(call, row)| Placed {
            within: Placed::LATE | call,
            ..*row
        });
        let alone = self.alone.values().map(|pc| Placed {
            within: Placed::LATE,
            pc: *pc,
            func: self.func,
        });
        calls.chain(late).chain(alone).collect()
    }

    /// Whether the instruction `d` of the function's own gives such a variable its cell: none of the
    /// one function does.
    pub(crate) fn has_no(&self, d: &DecodedInstr) -> bool {
        d.op == Op::CELLNEW && self.alone.contains_key(&d.a)
    }

    /// Where the body is entered for the VM that would come in at `pc` of the function's own: there,
    /// but where the bytecode has a function by then that nobody makes here. The variables that such a
    /// one shares lie in their cells for it, and the body has none of them. So the VM comes in in
    /// front of its `closure`.
    pub(crate) fn way_in(&self, pc: u32) -> u32 {
        self.half_way.get(&pc).copied().unwrap_or(pc)
    }

    /// Why there can be no body: the bytecode would go on somewhere without a function that it has
    /// there. That's a defect of this compiler.
    pub(crate) fn lacks(&self) -> Option<&str> {
        self.lacks.as_deref()
    }

    /// Whether some function isn't made, or some variable has no cell: that's for the walk alone
    /// ([`NO_WALK`]).
    pub(crate) fn leaves_some_out(&self) -> bool {
        !(self.late.is_empty() && self.alone.is_empty())
    }

    /// Whether the instruction `d` of the one function names a variable that has a cell in the
    /// bytecode, and none here.
    pub(crate) fn names_one_alone(&self, d: &DecodedInstr) -> bool {
        let is_one = |r: u32| self.alone.contains_key(&r);
        !self.alone.is_empty() && cigscript::cig_bytecode::names_register(d, &self.f.lists, is_one)
    }

    /// Whether the instruction at `pc` makes a function that shares such a variable: the body
    /// leaves in front of it.
    pub(crate) fn shares_one(&self, pc: u32) -> bool {
        self.shares.contains(&pc)
    }

    /// The functions that call `call` is handed, by the registers of its function that hold them:
    /// arguments that nobody writes over.
    pub(crate) fn handed(&self, call: u32) -> BTreeMap<u32, u32> {
        let its = self.handed.range((call, 0)..=(call, u32::MAX));
        its.map(|((_, p), func)| (*p, *func)).collect()
    }

    /// Whose constant number `k` of the one function's is, and its number there.
    pub(crate) fn constant(&self, k: u32) -> (u32, u32) {
        let after = self.constants.partition_point(|(first, _)| *first <= k);
        let of = after.checked_sub(1).and_then(|at| self.constants.get(at));
        of.map_or((0, k), |(first, func)| (*func, k - first))
    }

    /// Where the instruction at `pc` of the one function is from.
    ///
    /// Past the last instruction it is the end of the function that one is of.
    pub(crate) fn at(&self, pc: u32) -> At {
        if let Some(at) = self.at.get(&pc) {
            return *at;
        }
        let last = self.at.range(..pc).next_back();
        let end = last.map_or(pc, |(_, at)| at.next);
        At {
            within: 0,
            pc: end,
            next: end,
            added: true,
        }
    }

    /// How many registers of the one function there are up to the last one of the
    /// function that the instruction at `pc` is of.
    /// How many registers the function itself has.
    pub(crate) fn own_registers(&self) -> u32 {
        self.regs
    }

    pub(crate) fn registers_at(&self, pc: u32) -> Option<u32> {
        match self.at(pc).within.checked_sub(1) {
            None => Some(self.regs),
            Some(call) => {
                let call = self.calls.get(call as usize)?;
                Some(call.first + call.regs)
            }
        }
    }

    /// Where a function with a loop begins in the place of its call: the register that the
    /// result goes to. (That of one that a builtin calls goes to no register of its own.)
    pub(crate) fn begins_to_turn(&self, pc: u32) -> Option<u32> {
        let at = self.at(pc);
        let call = self.calls.get(at.within.checked_sub(1)? as usize)?;
        let begins = at.pc == 0 && !at.added && call.turns && call.walk.is_none();
        call.first.checked_sub(1).filter(|_| begins)
    }

    /// Where the registers of call number `call` start, counted from 0.
    pub(crate) fn first(&self, call: usize) -> Option<u32> {
        self.calls.get(call).map(|call| call.first)
    }

    /// The arguments that have to be in the registers the calls have them in
    /// if the bytecode goes on at `pc`: the ones somebody still reads there.
    pub(crate) fn due(&self, pc: u32) -> &[Lent] {
        self.due.get(&pc).map_or(&[], Vec::as_slice)
    }

    /// The ones the instruction at `pc` reads, when the runtime runs it.
    pub(crate) fn read(&self, pc: u32) -> &[Lent] {
        self.read.get(&pc).map_or(&[], Vec::as_slice)
    }

    /// The lent closures that have to be where the calls have them for a frame
    /// of each call the instruction at `pc` is in.
    pub(crate) fn framed(&self, pc: u32) -> &[Lent] {
        self.framed.get(&pc).map_or(&[], Vec::as_slice)
    }

    /// The function the instruction at `pc` asks for, where it is a question in
    /// front of one: whether the register it names holds that function. It goes
    /// on where it does, and jumps where not.
    pub(crate) fn asks_for(&self, pc: u32) -> Option<u32> {
        self.asks.get(&pc).copied()
    }

    /// The registers the questions are about, each once.
    pub(crate) fn asked(&self) -> BTreeSet<u32> {
        let at = |pc: &u32| cigscript::cig_bytecode::instr::decode(&self.f.instrs, *pc).ok();
        self.asks.keys().filter_map(at).map(|d| d.a).collect()
    }

    /// Whether the short way of a call ends at `pc`, and goes on behind the call.
    pub(crate) fn is_back_from_a_short_way(&self, pc: u32) -> bool {
        self.backs.contains(&pc)
    }

    /// What the instruction at `pc` does of a builtin's walk.
    pub(crate) fn part(&self, pc: u32) -> Option<Part> {
        self.parts.get(&pc).map(|(part, _)| *part)
    }

    /// Where the call is whose walk the instruction at `pc` is a part of, in the function that call
    /// is in. (Whoever goes on there may have something to do in front of it: [`At::pc`].)
    pub(crate) fn walks_for(&self, pc: u32) -> Option<u32> {
        self.parts.get(&pc).map(|(_, call)| *call)
    }

    /// The registers that the runtime reads if it goes on at `pc`, though nothing here does:
    /// what the builtin whose walk that is in needs for the rest of it, and in front of a walk
    /// what the bytecode copies for the call once more.
    pub(crate) fn wants(&self, pc: u32) -> &[u32] {
        self.wants.get(&pc).map_or(&[], Vec::as_slice)
    }

    /// Whether nobody can go on at `pc` but this code: it lies between two calls that a
    /// builtin makes.
    pub(crate) fn is_sealed(&self, pc: u32) -> bool {
        self.sealed.contains(&pc)
    }

    /// The builtins' walks that are in place.
    pub(crate) fn has_walks(&self) -> bool {
        self.calls.iter().any(|call| call.walk.is_some())
    }

    /// Whether a run seldom comes to `pc`: a call through a value that the
    /// profile saw go to none but the functions in front of it.
    pub(crate) fn is_seldom(&self, pc: u32) -> bool {
        self.seldom.contains(&pc)
    }

    /// The captured variables the function names, by their numbers in it.
    pub(crate) fn captured(&self) -> &[Captured] {
        &self.captured
    }

    /// The instructions that are one of the functions', by their pcs in the
    /// one, and where each is from.
    pub(crate) fn instructions(&self) -> impl Iterator<Item = (u32, At)> + '_ {
        let each = self.at.iter().map(|(pc, at)| (*pc, *at));
        each.filter(|(_, at)| !at.added)
    }

    /// The pc of the one function at which the function's own instruction at
    /// `pc` starts, or what the call that was there became.
    pub(crate) fn of_own(&self, pc: u32) -> Option<u32> {
        self.own.get(&pc).copied()
    }

    /// The instruction at `pc` is one of the function's own.
    pub(crate) fn is_own(&self, pc: u32) -> bool {
        let at = self.at(pc);
        at.within == 0 && !at.added
    }

    /// The calls the instruction at `pc` is inside of, the innermost first.
    fn inside_of(&self, pc: u32) -> impl Iterator<Item = &Call> + '_ {
        let call = |within: u32| self.calls.get(within.checked_sub(1)? as usize);
        let first = call(self.at(pc).within);
        std::iter::successors(first, move |of| call(of.placed.within))
    }

    /// The calls the instruction at `pc` is inside of, the outermost first: the
    /// pc of each, in the function it is made in.
    pub(crate) fn around(&self, pc: u32) -> Vec<u32> {
        let mut around: Vec<u32> = self.inside_of(pc).map(|call| call.placed.pc).collect();
        around.reverse();
        around
    }

    /// Whether one of them is of a value. The runtime makes a frame of that with the
    /// function that the call's register has ([`Self::functions_around`]).
    pub(crate) fn is_in_one_of_a_value(&self, pc: u32) -> bool {
        self.inside_of(pc).any(|call| !call.by_index)
    }

    /// The registers with the functions of the calls that the instruction at `pc` is inside
    /// of, where the runtime reads them for a frame.
    pub(crate) fn functions_around(&self, pc: u32) -> impl Iterator<Item = u32> + '_ {
        self.inside_of(pc).filter_map(|call| match call.walk {
            Some(walk) => walk.holds,
            None => call.first.checked_sub(1).filter(|_| call.is_read),
        })
    }

    /// Whether a function that is called through a value has a call of its own in there.
    /// `flow` is the one function's.
    pub(crate) fn has_calls_in_one_of_a_value(&self, flow: &flow::Flow) -> bool {
        let is_a_call = |pc: u32| {
            let d = cigscript::cig_bytecode::instr::decode(&self.f.instrs, pc);
            d.is_ok_and(|d| calls_another(&self.f, flow, &d))
        };
        let mut all = self.instructions().map(|(pc, _)| pc);
        all.any(|pc| is_a_call(pc) && self.is_in_one_of_a_value(pc))
    }

    /// Where the runtime stands, in the function the instruction at `from` is
    /// in, when it has run that and the one function goes on at `to`: at `to`'s
    /// own pc, or at the call that `to` starts.
    pub(crate) fn stands_at(&self, from: u32, to: u32) -> u32 {
        self.seen_from(self.at(from).within, to)
    }

    /// The pc of the function's own at which its bytecode goes on when it goes
    /// on at `pc`.
    pub(crate) fn own_at(&self, pc: u32) -> u32 {
        self.seen_from(0, pc)
    }

    fn seen_from(&self, within: u32, pc: u32) -> u32 {
        if let Some(stands) = self.stands.get(&(within, pc)) {
            return *stands;
        }
        let mut at = self.at(pc);
        while at.within > within {
            let Some(call) = self.calls.get(at.within as usize - 1) else {
                break;
            };
            at.pc = call.placed.pc;
            at.within = call.placed.within;
        }
        at.pc
    }

    /// The function an instruction at `pc` is in: the one called there, or
    /// `own`.
    pub(crate) fn function_at(&self, pc: u32, own: u32) -> u32 {
        match self.at(pc).within.checked_sub(1) {
            Some(call) => (self.calls.get(call as usize)).map_or(own, |call| call.placed.func),
            None => own,
        }
    }

    /// The number that the list `list`, which the instruction at `pc` names, has in the
    /// function that is of.
    pub(crate) fn own_list(&self, pc: u32, list: u32) -> u32 {
        let call = self.at(pc).within.checked_sub(1);
        let call = call.and_then(|call| self.calls.get(call as usize));
        list - call.map_or(0, |call| call.lists)
    }

    /// The number that the child `child`, which the `closure` at `pc` names, has in the function
    /// that is of.
    pub(crate) fn own_child(&self, pc: u32, child: u32) -> u32 {
        let call = self.at(pc).within.checked_sub(1);
        let call = call.and_then(|call| self.calls.get(call as usize));
        child - call.map_or(0, |call| call.children)
    }

    /// Whether what is at `pc` is in another function than what is before it,
    /// or no instruction of either: no stretch of the interpreter's runs over
    /// such a pc.
    ///
    /// Nor one over what is left out: the interpreter would do it.
    pub(crate) fn cuts(&self, before: u32, pc: u32) -> bool {
        let (last, at) = (self.at(before), self.at(pc));
        let whole = last.within == at.within && last.next == at.pc;
        !whole || last.added || at.added
    }
}

/// A captured variable an instruction names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Captured {
    /// The register its closure lies in: `None` for one that the function the
    /// body is of captured itself.
    pub(crate) closure: Option<u32>,
    /// Its number in that closure.
    pub(crate) up: u32,
    /// The first of the function's captured variables that may be the same one:
    /// writing one of them writes the others.
    pub(crate) same: u32,
}

/// How the numbers in one function's instructions are read in the one that
/// holds them.
#[derive(Clone, Default)]
struct Shift {
    registers: u32,
    constants: u32,
    lists: u32,
    callees: u32,
    children: u32,
    handlers: u32,
    /// What its captured variables are numbered from.
    captured: u32,
    /// Where its lent arguments are, by their numbers.
    lent: BTreeMap<u32, u32>,
    /// Where its captured variables are, by their numbers, if no value is made of it: in the
    /// registers of the function around, or among the variables that one captured.
    taken: Option<Vec<Taken>>,
}

/// No verified function captures one that is not there.
const LOST: Taken = Taken::Captured(u32::MAX);

/// Where a function that is written in a builtin's call finds a variable that it captures.
#[derive(Clone, Copy)]
enum Taken {
    Register(u32),
    Captured(u32),
}

impl Shift {
    fn register(&self, r: u32) -> u32 {
        let lent = self.lent.get(&r).copied();
        lent.unwrap_or(self.registers + r)
    }

    fn of(&self, kind: OperandKind, operand: u32) -> u32 {
        match kind {
            OperandKind::Reg => self.register(operand),
            OperandKind::RegRange => operand + self.registers,
            OperandKind::Const | OperandKind::StrConst => operand + self.constants,
            OperandKind::List => operand + self.lists,
            OperandKind::Callee => operand + self.callees,
            OperandKind::Func => operand + self.children,
            OperandKind::Handler => operand + self.handlers,
            OperandKind::Upvalue => operand + self.captured,
            _ => operand,
        }
    }
}

/// A place in one of the functions: the call it is in, or the function, and
/// the pc.
pub(crate) type Place = (u32, u32);

/// The calls of the places between the functions one call is written for:
/// those are numbered, and lie in none of them.
const BETWEEN: u32 = u32::MAX;

/// One instruction on its way into the one function.
struct Item {
    at: At,
    op: Op,
    a: u32,
    /// `B`, `Bx` or `sBx`, a signed one by its bits.
    b: u32,
    c: u32,
    /// Where it jumps.
    to: Option<Place>,
    /// It is left out: what it copied is lent.
    dropped: bool,
}

/// A lent argument of a call, while the function is written.
#[derive(Clone, Copy)]
struct Loan {
    /// The argument's number; `None` is the function itself, in the register
    /// below them.
    p: Option<u32>,
    lent: Lent,
    /// The item that is left out for it.
    since: usize,
}

/// Where one of the functions a call goes to is written.
struct There {
    placed: Placed,
    /// Its `R(0)`.
    first: u32,
    /// What the call has lent, by its place in [`Splicer::loans`].
    site: usize,
    /// The register its closure is read in, where it captured variables.
    closure: Option<u32>,
    /// What follows the call follows the function here.
    falls: bool,
    /// It's its short way alone.
    is_short: bool,
    /// It's the walk's of a builtin that is in place.
    walk: Option<Walked>,
}

/// What one call has lent, whichever functions it is written for.
struct Loans {
    each: Vec<Loan>,
    /// The first item in the call's place.
    starts: usize,
    /// The items there that are in none of the functions: the bytecode goes on
    /// at the call when it goes on at one.
    spots: BTreeSet<usize>,
    /// The call is through a value: when it goes on there, any function may be
    /// called.
    of_a_value: bool,
}

struct Splicer<'a, 'm> {
    bares: &'a Bares<'m>,
    /// The function calls are written into.
    func: u32,
    /// The function's own calls that are written in place.
    chosen: &'a BTreeSet<u32>,
    /// Its calls of itself that get its short way.
    itself: &'a BTreeSet<u32>,
    f: BcFunction,
    /// The function's own registers that carry a cell: what lies in the place of one is
    /// older than its value. A function in place has none.
    cells: BTreeSet<u32>,
    items: Vec<Item>,
    calls: Vec<Call>,
    /// The item each place starts.
    starts: BTreeMap<Place, usize>,
    /// Where each function's constants and callees are in the one's.
    pools: BTreeMap<u32, (u32, u32)>,
    /// The instructions the calls have added so far, the short ways, and the functions with
    /// a loop.
    added: u32,
    added_by_shorts: u32,
    added_by_loops: u32,
    /// What each call that is written in place has lent; and which of them each
    /// of `calls` is.
    loans: Vec<Loans>,
    sites: Vec<usize>,
    /// The questions in front of functions, by their items.
    asks: BTreeMap<usize, u32>,
    /// The items a run comes to when none holds.
    seldom: Vec<usize>,
    /// The items that end a short way.
    backs: Vec<usize>,
    /// The captured variables named so far, and the variable each is; by the
    /// register and the function of a closure, where its own begin.
    captured: Vec<Captured>,
    variables: Vec<(u32, u32)>,
    closures: BTreeMap<(u32, u32), u32>,
    /// The places [`BETWEEN`] so far.
    between: u32,
    /// How many of the calls around are short ways: these take no part of [`DEEP`].
    shorts: usize,
    /// Where an instruction stands in one that leaves in place of the long side.
    left_out: BTreeSet<Place>,
    /// The function keeps records of its tries, so a `try` of a function in place would be
    /// one the interpreter has to run.
    keeps_records: bool,
    /// How often one run of a call that is chosen comes to what is being written, of
    /// [`plan::WHOLE`].
    comes: u32,
    /// The instructions that calls behind the first one have added ([`NESTED`]).
    nested: u32,
    /// The handlers of the functions in place, by their numbers in `f`: the call each is
    /// of, and the item behind that function's last.
    caught: BTreeMap<usize, (u32, usize)>,
    /// The parts of walks, by their items; the items nobody else can go on at; the registers
    /// that a `ret` reads which is no instruction any more; and the first instruction of a
    /// function that has its argument from another register, with the two.
    parts: BTreeMap<usize, (Part, u32)>,
    /// Where the call is whose walk is being written.
    walks_for: u32,
    sealed: BTreeSet<usize>,
    returns: BTreeMap<usize, u32>,
    begins: BTreeMap<usize, Lent>,
    /// Where the function that is about to be written in a walk finds what it captures.
    taken: Option<Vec<Taken>>,
    /// The functions that calls in place were given for an argument, by the call and the
    /// argument's number; and those of the call that is about to be written.
    given: BTreeMap<(u32, u32), Handing>,
    gives: Vec<Handing>,
    /// The functions that calls in place are handed and that aren't made.
    lates: Vec<Unmade>,
    /// The `closure`s behind the walks of builtins, where only a list has a method of the name: no
    /// run comes there but with an error.
    behind: BTreeSet<usize>,
    /// By the items in front of a walk, the registers that the bytecode copies for the call behind
    /// the function's `closure`: whoever goes on at one of these items copies them again.
    copied: BTreeMap<usize, Vec<u32>>,
}

/// Function `func` with its calls at `chosen` written in place, and in those
/// the calls that can be. `None` where there is nothing to write, or none can be
/// ([`takes_calls`]).
///
/// `itself` are the calls of the function by itself that its machine code makes: they get
/// its short way in front of them ([`Short`]), and so do those in the calls in place.
pub(crate) fn splice(
    bares: &Bares<'_>,
    func: u32,
    chosen: &BTreeSet<u32>,
    itself: &BTreeSet<u32>,
) -> Option<Spliced> {
    let f = bares.function(func)?;
    let (_, code) = decode_table(&f.instrs).ok()?;
    if chosen.is_empty() && itself.is_empty() || !takes_calls(f, &code) {
        return None;
    }
    let cells = code.iter().flatten().filter(|d| d.op == Op::CELLNEW);
    let mut splicer = Splicer {
        cells: cells.map(|d| d.a).collect(),
        bares,
        func,
        chosen,
        itself,
        f: f.clone(),
        items: Vec::with_capacity(2 * code.len()),
        calls: Vec::new(),
        starts: BTreeMap::new(),
        pools: BTreeMap::new(),
        added: 0,
        added_by_shorts: 0,
        added_by_loops: 0,
        loans: Vec::new(),
        sites: Vec::new(),
        asks: BTreeMap::new(),
        seldom: Vec::new(),
        backs: Vec::new(),
        captured: Vec::new(),
        variables: Vec::new(),
        closures: BTreeMap::new(),
        between: 0,
        shorts: 0,
        left_out: BTreeSet::new(),
        keeps_records: !f.handlers.is_empty() && Quiet::of(f, &code).is_none(),
        comes: plan::WHOLE,
        nested: 0,
        caught: BTreeMap::new(),
        parts: BTreeMap::new(),
        walks_for: 0,
        sealed: BTreeSet::new(),
        returns: BTreeMap::new(),
        begins: BTreeMap::new(),
        taken: None,
        given: BTreeMap::new(),
        gives: Vec::new(),
        lates: Vec::new(),
        behind: BTreeSet::new(),
        copied: BTreeMap::new(),
    };
    let targets = targets(f, &code);
    splicer.captured_of(None, func);
    splicer.function(&code, &targets, &Shift::default(), 0, &mut Vec::new(), true)?;
    (!splicer.calls.is_empty()).then_some(())?;
    splicer.laid_out()
}

/// Whether calls of `f`, whose instructions are `code`, can be written in
/// place in it: a frame of it holds no burn, and none of its calls ends a
/// cell of it, which one in place would not.
pub(crate) fn takes_calls(f: &BcFunction, code: &[Option<DecodedInstr>]) -> bool {
    f.regions.is_empty() && f.region_rows.is_empty() && !flow::ends_a_cell(code)
}

impl Splicer<'_, '_> {
    /// Write the instructions `code` of the function that call `within` is of
    /// (the function's own where it is 0), with their numbers read as `shift`
    /// says; `targets` are the pcs something in it jumps to. `around` are the
    /// functions of the calls it is in. What follows its last instruction is
    /// what follows the call where it `falls` through to that.
    fn function(
        &mut self,
        code: &[Option<DecodedInstr>],
        targets: &BTreeSet<u32>,
        shift: &Shift,
        within: u32,
        around: &mut Vec<u32>,
        falls: bool,
    ) -> Option<()> {
        let last = code.iter().flatten().last()?.pc;
        for d in code.iter().flatten() {
            let start = self.items.len();
            self.starts.insert((within, d.pc), start);
            let at = At {
                within,
                pc: d.pc,
                next: d.pc + d.width,
                added: self.left_out.contains(&(within, d.pc)),
            };
            let written = match d.op {
                Op::CALLF => self.call(d, targets, shift, within, around)?,
                Op::CALL => self.call_through(d, targets, shift, within, around)?,
                Op::CALLM => self.walk(d, shift, within, around)?,
                _ => false,
            };
            if written {
                continue;
            }
            if let (Op::GETUP, Some(taken)) = (d.op, &shift.taken) {
                let (op, b) = match *taken.get(d.b_u as usize)? {
                    Taken::Register(r) => (Op::MOV, r),
                    Taken::Captured(up) => (Op::GETUP, up),
                };
                self.adds(at, op, (shift.register(d.a), b), None, None);
                continue;
            }
            if let (Op::SETUP, Some(taken)) = (d.op, &shift.taken) {
                let (op, a) = match *taken.get(d.a as usize)? {
                    Taken::Register(r) => (Op::MOV, r),
                    Taken::Captured(up) => (Op::SETUP, up),
                };
                self.adds(at, op, (a, shift.register(d.b_u)), None, None);
                continue;
            }
            if d.op == Op::RET && within != 0 {
                match self.calls.get(within as usize - 1)?.walk {
                    Some(walk) => self.gives(d, shift, within, walk),
                    None => self.ret(d, shift, within, d.pc == last && falls)?,
                }
                continue;
            }
            let info = d.op.info();
            let b = match info.fmt {
                Fmt::AsBx => d.b_s as u32,
                Fmt::ABC | Fmt::ABx => d.b_u,
            };
            self.items.push(Item {
                at,
                op: d.op,
                a: shift.of(info.a, d.a),
                b: shift.of(info.b, b),
                c: shift.of(info.c, d.c),
                to: flow::target_of(d).map(|pc| (within, pc)),
                dropped: false,
            });
        }
        Some(())
    }

    /// How often one run of the chosen call that `within` is, or is in, comes to the
    /// instruction at `pc` of its function, of [`plan::WHOLE`].
    fn comes_to(&self, within: u32, pc: u32) -> u32 {
        let Some(call) = within.checked_sub(1) else {
            return plan::WHOLE;
        };
        let call = self.calls.get(call as usize);
        let own = call.and_then(|call| self.bares.at(call.placed.func)?.shares.get(&pc));
        self.comes * own.copied().unwrap_or(plan::WHOLE) / plan::WHOLE
    }

    /// The functions that the `callf` `d` of the function that call `within` is of gives to one
    /// that calls them: those that are known there, and those that this one was given itself.
    fn given_at(&self, d: &DecodedInstr, within: u32) -> Option<Vec<(Given, Option<Handing>)>> {
        let caller = match within.checked_sub(1) {
            None => self.func,
            Some(call) => self.calls.get(call as usize)?.placed.func,
        };
        let known = self.bares.given.get(&(caller, d.pc)).into_iter().flatten();
        let mut all: Vec<_> = known.map(|of| (*of, None)).collect();
        let takes = self.bares.at(caller).filter(|_| within != 0);
        let takes = takes.and_then(|bare| bare.takes.get(&d.pc));
        for its in takes.into_iter().flatten() {
            if let (Some(p), Some(of)) = (its.to, self.given.get(&(within, its.own))) {
                let of = Handing {
                    p,
                    mov: Some(its.mov),
                    ..of.clone()
                };
                let (func, made) = (of.func, None);
                all.push((Given { p, func, made }, Some(of)));
            }
        }
        Some(all)
    }

    /// Whether a call of function `func`, with that one's `R(0)` at `first`, can
    /// be written where the functions `around` are, `more` instructions behind
    /// what there is. It's `given` these functions.
    fn fits(&self, func: u32, first: u32, around: &[u32], more: u32, given: &[Given]) -> bool {
        let Some((bare, f)) = self.bares.at(func).zip(self.bares.function(func)) else {
            return false;
        };
        let has_room = match self.shorts {
            0 if bare.turns => self.added_by_loops + more + bare.size <= LOOPS,
            0 => self.added + more + bare.size <= SUM,
            _ => self.added_by_shorts + more + bare.size <= SHORTS,
        };
        let calls_no_other = || match given {
            [] => !bare.calls,
            given => self.bares.calls_those_alone(func, given, DEEP),
        };
        let is_alone = self.shorts == 0 && bare.size <= TURNING;
        if bare.turns && !(is_alone && calls_no_other()) {
            return false;
        }
        around.len() - self.shorts < DEEP
            && !around.contains(&func)
            && (f.handlers.is_empty() || !self.keeps_records)
            && has_room
            && first + f.reg_count <= REGISTERS
    }

    /// The `callf` `d` of the function that call `within` is of, written in
    /// place: `false` where it stays a call.
    fn call(
        &mut self,
        d: &DecodedInstr,
        targets: &BTreeSet<u32>,
        shift: &Shift,
        within: u32,
        around: &mut Vec<u32>,
    ) -> Option<bool> {
        let func = *self.f.callees.get((shift.callees + d.c) as usize)?;
        let wanted = within != 0 || self.chosen.contains(&d.pc);
        let first = shift.registers + d.a + 1;
        let known = self.given_at(d, within)?;
        let given: Vec<Given> = known.iter().map(|(of, _)| *of).collect();
        if !wanted || !self.fits(func, first, around, 0, &given) {
            for of in known.iter().filter_map(|(_, of)| of.as_ref()?.late) {
                self.lates.get_mut(of)?.is_wanted = true;
            }
            return self.call_in_short(d, func, shift, within, around);
        }
        let lendable = (0u32..).zip(&self.bares.at(func)?.lendable);
        let lendable = lendable.filter(|(_, lendable)| **lendable);
        let lendable: Vec<Option<u32>> = lendable.map(|(p, _)| Some(p)).collect();
        // A way that comes to the call from elsewhere has its arguments where
        // a call has them.
        let each = match targets.contains(&d.pc) {
            true => Vec::new(),
            false => self.lend(&lendable, first, targets, within),
        };
        let there = There {
            placed: Placed {
                within,
                pc: d.pc,
                func,
            },
            first,
            site: self.loans.len(),
            closure: None,
            falls: true,
            is_short: false,
            walk: None,
        };
        self.loans.push(Loans {
            each,
            starts: self.items.len(),
            spots: BTreeSet::new(),
            of_a_value: false,
        });
        for (given, handing) in known {
            let handing = match handing {
                Some(handing) => handing,
                None => self.hands((func, first), given, shift, within)?,
            };
            self.gives.push(handing);
        }
        self.write_in(d, &there, around)?;
        Some(true)
    }

    /// Call `call`, which the function of call `within` makes, has `of` in a register. Where nobody
    /// has made that one, the runtime is told what puts it there.
    fn has_late(&mut self, call: u32, within: u32, of: &Handing) {
        let late = of.late.and_then(|late| self.lates.get_mut(late));
        if let Some((late, pc)) = late.zip(of.mov) {
            let func = of.func;
            late.rows.push((call, Placed { within, pc, func }));
        }
    }

    /// What a call of function `func`, whose `R(0)` is `first`, hands over as argument `given`, in
    /// the function that call `within` is of. If that function's `closure` is written
    /// in the call, and `func` only calls it, no value is made: a null goes where it would be.
    fn hands(
        &mut self,
        (func, first): (u32, u32),
        given: Given,
        shift: &Shift,
        within: u32,
    ) -> Option<Handing> {
        let mut handing = Handing {
            p: given.p,
            func: given.func,
            taken: None,
            late: None,
            mov: None,
        };
        let Some(made) = given.made else {
            return Some(handing);
        };
        let start = *self.starts.get(&(within, made))?;
        let register = first + given.p;
        let is_it = |item: &Item| item.op == Op::CLOSURE && item.a == register;
        if !self.items.get(start).is_some_and(is_it) {
            return Some(handing);
        }
        let upvalues = &self.bares.function(given.func)?.upvalues;
        let taken = upvalues.iter().map(|up| match up.kind {
            UpvalKind::ParentLocal => Taken::Register(shift.register(up.index.into())),
            UpvalKind::ParentUpvalue => match &shift.taken {
                Some(taken) => taken.get(usize::from(up.index)).copied().unwrap_or(LOST),
                None => Taken::Captured(shift.captured + u32::from(up.index)),
            },
        });
        let taken: Vec<Taken> = taken.collect();
        handing.taken = Some(taken);
        // The runtime makes the value from the function's own registers, and an argument that is
        // lent isn't there.
        let is_lent = |up: &UpvalDesc| shift.lent.contains_key(&u32::from(up.index));
        let is_lent = upvalues.iter().any(is_lent);
        if is_lent || !self.bares.only_calls_it(func, given.p, DEEP) {
            return Some(handing);
        }
        // Whoever goes on in front of the call copies the other arguments again.
        let end = self.items.len();
        let copied = what_copies_read(self.items.get(start..end)?);
        for n in start..end {
            self.copied.entry(n).or_default().extend(&copied);
        }
        let (its, was) = Unmade::leaves_out(&mut self.items, (start, end))?;
        handing.late = Some(self.lates.len());
        handing.mov = Some(made);
        self.lates.push(Unmade {
            rows: Vec::new(),
            closure: start,
            made: its,
            was,
            is_wanted: false,
        });
        Some(handing)
    }

    /// The `callf` `d` of function `func` by itself, in the function that call `within` is
    /// of: its short way in place, a question in front of it whether the arguments take that,
    /// and the call itself behind it. `false` where it is another function's call, or has no
    /// such way, or there is no room.
    fn call_in_short(
        &mut self,
        d: &DecodedInstr,
        func: u32,
        shift: &Shift,
        within: u32,
        around: &mut Vec<u32>,
    ) -> Option<bool> {
        let bares = self.bares;
        // Whoever calls it from outside does so with a tree in front of it, and not with a
        // leaf: only its own body has it.
        let is_its_own = match within {
            0 => self.itself.contains(&d.pc),
            _ => func == self.func,
        };
        let short = bares.short(func).filter(|_| is_its_own);
        let Some((short, f)) = short.zip(bares.function(func)) else {
            return Some(false);
        };
        let first = shift.registers + d.a + 1;
        let size = short.bare.size + short.asks.len() as u32 + 2;
        let has_room = self.added_by_shorts + size <= SHORTS && first + f.reg_count <= REGISTERS;
        if !has_room || around.len() - self.shorts > DEEP {
            return Some(false);
        }
        let own = At {
            within,
            pc: d.pc,
            next: d.pc + d.width,
            added: false,
        };
        let (constants, callees) = self.pool(func, f);
        let its = Shift {
            registers: first,
            constants,
            callees,
            ..Shift::default()
        };
        // The questions stand in front of the call: whoever leaves there makes it.
        let mut asks = |of: &DecodedInstr, to: Option<Place>| {
            let info = of.op.info();
            let b = match info.fmt {
                Fmt::AsBx => of.b_s as u32,
                Fmt::ABC | Fmt::ABx => of.b_u,
            };
            self.items.push(Item {
                at: At { added: true, ..own },
                op: of.op,
                a: its.of(info.a, of.a),
                b: its.of(info.b, b),
                c: its.of(info.c, of.c),
                to,
                dropped: false,
            });
        };
        short.asks.iter().for_each(|of| asks(of, None));
        self.between += 2;
        let (here, call) = ((BETWEEN, self.between - 1), (BETWEEN, self.between));
        asks(&short.test, Some(if short.jumps { here } else { call }));
        if short.jumps {
            self.items.push(Item {
                at: At { added: true, ..own },
                op: Op::JMP,
                a: 0,
                b: 0,
                c: 0,
                to: Some(call),
                dropped: false,
            });
            self.starts.insert(here, self.items.len());
        }
        let there = There {
            placed: Placed {
                within,
                pc: d.pc,
                func,
            },
            first,
            site: self.loans.len(),
            closure: None,
            falls: false,
            is_short: true,
            walk: None,
        };
        self.loans.push(Loans {
            each: Vec::new(),
            starts: self.items.len(),
            spots: BTreeSet::new(),
            of_a_value: false,
        });
        self.shorts += 1;
        self.write_in(d, &there, around)?;
        self.shorts -= 1;
        self.starts.insert(call, self.items.len());
        let info = d.op.info();
        self.items.push(Item {
            at: own,
            op: d.op,
            a: shift.of(info.a, d.a),
            b: shift.of(info.b, d.b_u),
            c: shift.of(info.c, d.c),
            to: None,
            dropped: false,
        });
        Some(true)
    }

    /// The `call` `d` of the function that call `within` is of, written in place
    /// for each function a profile saw it call, a question in front of each and
    /// the call itself behind them: `false` where none can be.
    ///
    /// With no profile a call of the function's own goes in place where the plan has chosen it,
    /// and one that a function in place makes only where that one makes it in every run
    /// ([`NESTED`]).
    fn call_through(
        &mut self,
        d: &DecodedInstr,
        targets: &BTreeSet<u32>,
        shift: &Shift,
        within: u32,
        around: &mut Vec<u32>,
    ) -> Option<bool> {
        let caller = match within.checked_sub(1) {
            None => self.func,
            Some(call) => self.calls.get(call as usize)?.placed.func,
        };
        let bares = self.bares;
        // An argument that the call around was given: then it's that function and no other.
        let takes = bares.at(caller).filter(|_| within != 0);
        let takes = takes.and_then(|bare| bare.takes.get(&d.pc));
        let its = takes.into_iter().flatten().find(|its| its.to.is_none());
        let known = its.and_then(|its| {
            let of = self.given.get(&(within, its.own))?.clone();
            let mov = Some(its.mov);
            Some(Handing { mov, ..of })
        });
        let late = known.as_ref().and_then(|of| of.late);
        let is_its = |of: &Handing| bares.at(of.func).is_some_and(|bare| bare.arity == d.b_u);
        let known = known.filter(is_its);
        let is_known = known.is_some();
        let is_nested = within != 0 && !bares.is_counted && !is_known;
        let wanted = match within {
            0 => self.chosen.contains(&d.pc),
            _ => !is_nested || self.comes_to(within, d.pc) == plan::WHOLE,
        };
        let first = shift.registers + d.a + 1;
        let (mut funcs, mut size) = (Vec::new(), 0);
        let targets_of_it = match &known {
            Some(of) => std::slice::from_ref(&of.func),
            None => bares.targets(caller, d.pc),
        };
        for func in targets_of_it {
            if !wanted || !self.fits(*func, first, around, size, &[]) {
                continue;
            }
            let more = size + bares.at(*func)?.size;
            if !is_nested || self.nested + more <= NESTED {
                size = more;
                funcs.push(*func);
            }
        }
        // Whoever calls what the register has, or asks which one that is, wants a value there.
        if let Some(late) = late.filter(|_| !is_known || funcs.is_empty()) {
            self.lates.get_mut(late)?.is_wanted = true;
        }
        if funcs.is_empty() {
            return Some(false);
        }
        if is_nested {
            self.nested += size;
        }
        // One that captured nothing, or that finds it elsewhere, needs no value to run.
        let taken = known.as_ref().and_then(|of| of.taken.clone());
        // An argument is lent where each of them only reads it; and so is the
        // function, which nobody but the questions and the call reads. But where one of
        // them calls others, a frame of it has the function in the call's own register. And
        // where it's known nobody asks: then nothing here would read the register that it is
        // lent from, and the bytecode that goes on in front of the next call of it does.
        let each = || funcs.iter().filter_map(|func| bares.at(*func));
        let reads = |p: u32| each().all(|bare| bare.lendable.get(p as usize) == Some(&true));
        let lendable = (0..d.b_u).filter(|p| reads(*p)).map(Some);
        let is_read = funcs.iter().any(|func| bares.may_call(*func, DEEP));
        let function = (!is_read && !is_known).then_some(None);
        let lendable: Vec<Option<u32>> = function.into_iter().chain(lendable).collect();
        let each = match targets.contains(&d.pc) {
            true => Vec::new(),
            false => self.lend(&lendable, first, targets, within),
        };
        let of_the_function = each.iter().find(|loan| loan.p.is_none());
        let holds = of_the_function.map_or(first - 1, |loan| loan.lent.from);
        let lent: Vec<Lent> = each.iter().map(|loan| loan.lent).collect();
        let site = self.loans.len();
        self.loans.push(Loans {
            each,
            starts: self.items.len(),
            spots: BTreeSet::new(),
            of_a_value: true,
        });
        let own = At {
            within,
            pc: d.pc,
            next: d.pc + d.width,
            added: false,
        };
        for func in funcs {
            self.between += 1;
            let next = (BETWEEN, self.between);
            if !is_known {
                self.asks.insert(self.items.len(), func);
                self.loans.get_mut(site)?.spots.insert(self.items.len());
                self.items.push(Item {
                    at: At { added: true, ..own },
                    op: Op::TEST,
                    a: holds,
                    b: 0,
                    c: 0,
                    to: Some(next),
                    dropped: false,
                });
            }
            let there = There {
                placed: Placed {
                    within,
                    pc: d.pc,
                    func,
                },
                first,
                site,
                closure: (bares.at(func)?.captures && taken.is_none()).then_some(holds),
                falls: is_known,
                is_short: false,
                walk: None,
            };
            self.taken = taken.clone();
            if let Some(known) = &known {
                self.has_late(self.calls.len() as u32 + 1, within, known);
            }
            self.write_in(d, &there, around)?;
            self.starts.insert(next, self.items.len());
        }
        if is_known {
            return Some(true);
        }
        self.seldom.push(self.items.len());
        // The call has its arguments where a call has them: what was left out
        // for the functions in front of it is done here.
        for lent in &lent {
            self.loans.get_mut(site)?.spots.insert(self.items.len());
            self.items.push(Item {
                at: At { added: true, ..own },
                op: Op::MOV,
                a: lent.to,
                b: lent.from,
                c: 0,
                to: None,
                dropped: false,
            });
        }
        let info = d.op.info();
        self.items.push(Item {
            at: own,
            op: d.op,
            a: shift.of(info.a, d.a),
            b: shift.of(info.b, d.b_u),
            c: shift.of(info.c, d.c),
            to: None,
            dropped: false,
        });
        Some(true)
    }

    /// One more item at `at`, which is `part` of a walk.
    fn adds(&mut self, at: At, op: Op, (a, b): (u32, u32), to: Option<Place>, part: Option<Part>) {
        if let Some(part) = part {
            self.parts.insert(self.items.len(), (part, self.walks_for));
        }
        self.items.push(Item {
            at,
            op,
            a,
            b,
            c: 0,
            to,
            dropped: false,
        });
    }

    /// The `callm` `d` of the function that call `within` is of, where it is a list's `map` or
    /// `filter` with a function that is written there: the walk over the list, and in it the
    /// function. The call itself lies behind that, for whatever else the register has.
    /// `false` where it stays a call.
    fn walk(
        &mut self,
        d: &DecodedInstr,
        shift: &Shift,
        within: u32,
        around: &mut Vec<u32>,
    ) -> Option<bool> {
        let caller = match within.checked_sub(1) {
            None => self.func,
            Some(call) => self.calls.get(call as usize)?.placed.func,
        };
        let bares = self.bares;
        let Some(handed) = bares.handed.get(&(caller, d.pc)).copied() else {
            return Some(false);
        };
        let Handed {
            func,
            made,
            filters,
            spares,
        } = handed;
        let wanted = within != 0 || self.chosen.contains(&d.pc);
        let call = shift.registers + d.a;
        let behind = shift.registers + bares.function(caller)?.reg_count;
        let first = behind + WALK_FIRST;
        if !wanted || !self.fits(func, first, around, WALKS, &[]) {
            return Some(false);
        }
        let bare = bares.at(func)?;
        let after = d.pc + d.width;
        let mut own = At {
            within,
            pc: d.pc,
            next: after,
            added: false,
        };
        // Of a function that is written there no value is made. Nothing is done yet where the
        // questions are asked, and whoever goes on there makes one first, and then the call.
        let mut again = None;
        let mut copied = Vec::new();
        let mut value = self.items.len();
        if let Some(made) = made {
            value = *self.starts.get(&(within, made))?;
            let item = self.items.get(value);
            let item = item.filter(|item| item.op == Op::CLOSURE)?;
            own = item.at;
            again = Some((item.a, item.b));
            copied = what_copies_read(self.items.get(value..)?);
            for (n, item) in self.items.iter_mut().enumerate().skip(value) {
                if n == value {
                    item.dropped = true;
                }
                item.at = At { added: true, ..own };
            }
        }
        let at = At { added: true, ..own };
        // What it captures is read where it lies. One that has a name has it itself.
        let taken = again.is_some().then(|| {
            let up = |up: &UpvalDesc| match up.kind {
                UpvalKind::ParentLocal => Taken::Register(shift.register(up.index.into())),
                UpvalKind::ParentUpvalue => match &shift.taken {
                    Some(taken) => taken.get(usize::from(up.index)).copied().unwrap_or(LOST),
                    None => Taken::Captured(shift.captured + u32::from(up.index)),
                },
            };
            let f = bares.function(func);
            f.map_or(Vec::new(), |f| f.upvalues.iter().map(up).collect())
        });
        let holds = again.is_none().then_some(call + 1);
        let [next, end, other] = [(); 3].map(|()| {
            self.between += 1;
            (BETWEEN, self.between)
        });
        let (list, item) = (behind + WALK_MADE, behind + WALK_ITEM);
        self.walks_for = d.pc;
        self.adds(
            at,
            Op::TEST,
            (call, 0),
            Some(other),
            Some(Part::Asks { behind, filters }),
        );
        if let Some(holds) = holds {
            self.asks.insert(self.items.len(), func);
            let part = Part::Holds { filters };
            self.adds(at, Op::TEST, (holds, 0), Some(other), Some(part));
        }
        let from = self.items.len();
        self.copied
            .extend((value..from).map(|n| (n, copied.clone())));
        let named = behind + WALK_LIST - 1;
        let walked = behind + WALK_LIST;
        match spares {
            true => self.adds(at, Op::MOV, (walked, call), None, None),
            false => self.copies_the_list(at, (func, call), named),
        }
        // Whoever has it asks the list that is walked, which is read behind this.
        let makes = Part::Makes {
            of: walked,
            filters,
            is_a_copy: false,
        };
        self.adds(at, Op::NEWLIST, (list, 0), None, Some(makes));
        self.adds(at, Op::LOADINT, (behind + WALK_NEXT, 0), None, None);
        self.starts.insert(next, self.items.len());
        // The function has null in each of these. A body that leaves at its first instruction
        // leaves behind them.
        for r in &bare.nulls {
            self.adds(at, Op::LOADNULL, (first + r, 0), None, None);
        }
        self.adds(
            at,
            Op::ITERNEXT,
            (named, 0),
            Some(end),
            Some(Part::Next { func }),
        );
        self.sealed.extend(from..self.items.len());
        let begins = self.items.len();
        let its = Lent {
            to: first,
            from: item,
        };
        let is_lent = bare.lendable.first() == Some(&true);
        let site = self.loans.len();
        let loan = Loan {
            p: Some(0),
            lent: its,
            since: begins,
        };
        self.loans.push(Loans {
            each: is_lent.then_some(loan).into_iter().collect(),
            starts: begins,
            spots: BTreeSet::new(),
            of_a_value: false,
        });
        if !is_lent {
            // The call has begun, and the function has its argument from here on.
            self.begins.insert(begins, its);
            let at = At {
                within: self.calls.len() as u32 + 1,
                pc: 0,
                next: 0,
                added: true,
            };
            self.adds(at, Op::MOV, (first, item), None, None);
        }
        let there = There {
            placed: Placed {
                within,
                pc: d.pc,
                func,
            },
            first,
            site,
            closure: holds.filter(|_| bare.captures),
            falls: false,
            is_short: false,
            walk: Some(Walked {
                behind,
                holds,
                next,
                filters,
                call: (caller, d.pc),
            }),
        };
        self.taken = taken;
        self.write_in(d, &there, around)?;
        self.walks_for = d.pc;
        self.starts.insert(end, self.items.len());
        self.sealed.insert(self.items.len());
        let made = Part::Made { filters };
        self.adds(at, Op::MOV, (call, list), None, Some(made));
        let done = At {
            within,
            pc: after,
            next: after,
            added: true,
        };
        let ends = Some(Part::Ends { behind });
        self.adds(done, Op::JMP, (0, 0), Some((within, after)), ends);
        self.starts.insert(other, self.items.len());
        self.seldom.push(self.items.len());
        if let Some(made) = again {
            self.copied.insert(self.items.len(), copied);
            if bares.only_lists_walk(filters) {
                self.behind.insert(self.items.len());
            }
            self.adds(own, Op::CLOSURE, made, None, None);
        }
        let info = d.op.info();
        self.items.push(Item {
            at: At {
                within,
                pc: d.pc,
                next: after,
                added: false,
            },
            op: d.op,
            a: shift.of(info.a, d.a),
            b: shift.of(info.b, d.b_u),
            c: shift.of(info.c, d.c),
            to: None,
            dropped: false,
        });
        Some(true)
    }

    /// The list in register `call` goes item by item to a new one, and that is the one that the
    /// walk is over, whose registers are the ones behind `named`, as an `iternext` has them. It's
    /// made where the argument of `func` comes later.
    fn copies_the_list(&mut self, at: At, (func, call): (u32, u32), named: u32) {
        let [again, end] = [(); 2].map(|()| {
            self.between += 1;
            (BETWEEN, self.between)
        });
        let of = |n: u32| named + 1 - WALK_LIST + n;
        let copy = of(WALK_FIRST);
        let makes = Part::Makes {
            of: call,
            filters: false,
            is_a_copy: true,
        };
        self.adds(at, Op::NEWLIST, (copy, 0), None, Some(makes));
        self.adds(at, Op::MOV, (of(WALK_LIST), call), None, None);
        self.adds(at, Op::LOADINT, (of(WALK_NEXT), 0), None, None);
        self.starts.insert(again, self.items.len());
        self.adds(
            at,
            Op::ITERNEXT,
            (named, 0),
            Some(end),
            Some(Part::Next { func }),
        );
        let gives = Part::Gives {
            filters: false,
            call: None,
        };
        self.adds(at, Op::APPENDLIST, (copy, of(WALK_ITEM)), None, Some(gives));
        self.adds(at, Op::JMP, (0, 0), Some(again), None);
        self.starts.insert(end, self.items.len());
        self.adds(at, Op::MOV, (of(WALK_LIST), copy), None, Some(Part::Copied));
    }

    /// The `ret` `d` of call `within`, which a builtin makes in its `walk`: what it gives goes
    /// to the list that is made, or the item does where it is true, and it goes on to the next
    /// one. Whoever goes on at any of this returns from the function, and so does all of it.
    fn gives(&mut self, d: &DecodedInstr, shift: &Shift, within: u32, walk: Walked) {
        let at = At {
            within,
            pc: d.pc,
            next: d.pc + d.width,
            added: true,
        };
        let (r, from) = (shift.register(d.a), self.items.len());
        let filters = walk.filters;
        let value = match filters {
            true => {
                self.adds(at, Op::TESTN, (r, 0), Some(walk.next), None);
                walk.behind + WALK_ITEM
            }
            false => r,
        };
        let made = walk.behind + WALK_MADE;
        self.adds(
            at,
            Op::APPENDLIST,
            (made, value),
            None,
            Some(Part::Gives {
                filters,
                call: Some(walk.call),
            }),
        );
        self.returns
            .extend((from..self.items.len()).map(|i| (i, r)));
        self.sealed.insert(self.items.len());
        self.adds(at, Op::JMP, (0, 0), Some(walk.next), None);
    }

    /// Write a function that the call `d` calls where that is, as `there` says.
    fn write_in(&mut self, d: &DecodedInstr, there: &There, around: &mut Vec<u32>) -> Option<()> {
        let There {
            placed,
            first,
            site,
            closure,
            falls,
            is_short,
            walk,
        } = *there;
        let bare = self.bares.written(placed.func, is_short)?;
        let f = self.bares.function(placed.func)?;
        match self.shorts {
            0 if bare.turns => self.added_by_loops += bare.size,
            0 => self.added += bare.size,
            _ => self.added_by_shorts += bare.size,
        }
        self.f.reg_count = self.f.reg_count.max(first + f.reg_count);
        let lent = self.loans.get(site)?.each.iter();
        let lent = lent.filter_map(|loan| Some((loan.p?, loan.lent.from)));
        let lent = lent.collect();
        let (constants, callees) = self.pool(placed.func, f);
        let captured = match closure {
            Some(reg) => self.captured_of(Some(reg), placed.func),
            None => 0,
        };
        let inner = Shift {
            registers: first,
            constants,
            callees,
            captured,
            // A list names registers, and so does what a closure captures:
            // each call has its own.
            lists: self.f.lists.len() as u32,
            children: self.f.children.len() as u32,
            handlers: self.f.handlers.len() as u32,
            lent,
            taken: self.taken.take(),
        };
        for child in &f.children {
            let taken = child.upvalues.iter().map(|up| {
                let index = half(inner.register(u32::from(up.index)))?;
                Some(UpvalDesc { index, ..*up })
            });
            self.f.children.push(BcFunction {
                upvalues: taken.collect::<Option<_>>()?,
                ..child.clone()
            });
        }
        for list in &f.lists {
            let operands = list.iter().map(|operand| match operand {
                Operand::Reg(r) => half(inner.register(u32::from(*r))).map(Operand::Reg),
                Operand::Const(k) => half(u32::from(*k) + inner.constants).map(Operand::Const),
            });
            self.f.lists.push(operands.collect::<Option<_>>()?);
        }
        let by_index = d.op == Op::CALLF;
        self.calls.push(Call {
            placed,
            first,
            regs: f.reg_count,
            by_index,
            is_read: !by_index
                && walk.is_none()
                && (bare.captures || self.bares.may_call(placed.func, DEEP)),
            is_short,
            walk,
            turns: bare.turns,
            lists: inner.lists,
            children: inner.children,
        });
        self.sites.push(site);
        let call = self.calls.len() as u32;
        for of in std::mem::take(&mut self.gives) {
            self.has_late(call, placed.within, &of);
            self.given.insert((call, of.p), of);
        }
        if let Some(short) = self.bares.short(placed.func).filter(|_| is_short) {
            self.left_out.insert((call, short.long));
        }
        // In front of these the call has not begun.
        let at = At {
            within: placed.within,
            pc: d.pc,
            next: d.pc + d.width,
            added: true,
        };
        // (A walk has written these.)
        for r in bare.nulls.iter().filter(|_| walk.is_none()) {
            self.loans.get_mut(site)?.spots.insert(self.items.len());
            self.items.push(Item {
                at,
                op: Op::LOADNULL,
                a: first + r,
                b: 0,
                c: 0,
                to: None,
                dropped: false,
            });
        }
        around.push(placed.func);
        // Its tries have their numbers from here on, and their places when all is written
        // ([`Splicer::laid_out`]).
        let handlers = self.f.handlers.len();
        self.f
            .handlers
            .extend(f.handlers.iter().map(|h| HandlerEntry {
                catch_reg: match h.catch_reg {
                    RESERVED_U32 => RESERVED_U32,
                    r => first + r,
                },
                ..*h
            }));
        let comes = self.comes_to(placed.within, d.pc);
        let around_it = std::mem::replace(&mut self.comes, comes);
        self.function(&bare.code, &bare.targets, &inner, call, around, falls)?;
        self.comes = around_it;
        let behind = self.items.len();
        let its = handlers..handlers + f.handlers.len();
        self.caught.extend(its.map(|h| (h, (call, behind))));
        around.pop();
        Some(())
    }

    /// The arguments that are lent of `lendable`, by their numbers (`None` is
    /// the function itself), in the function that call `within` is of: what the
    /// instructions in front of the call put in its registers, from `first` on,
    /// is a copy of one of the caller's own that keeps its value until the call
    /// is over. The copies are left out.
    ///
    /// A register that carries a cell lends nothing. Machine code and the runtime read
    /// what is lent in its register's place, and there lies something older.
    fn lend(
        &mut self,
        lendable: &[Option<u32>],
        first: u32,
        targets: &BTreeSet<u32>,
        within: u32,
    ) -> Vec<Loan> {
        let mut loans = Vec::new();
        for p in lendable {
            let to = p.map_or(first - 1, |p| first + p);
            let Some((since, from)) = self.copied(to, targets, within) else {
                continue;
            };
            // Below the call's registers: the function writes none of those.
            if from + 1 >= first || self.cells.contains(&from) {
                continue;
            }
            self.items[since].dropped = true;
            loans.push(Loan {
                p: *p,
                lent: Lent { to, from },
                since,
            });
        }
        loans
    }

    /// The item that copied a register to register `to`, ahead of the one that
    /// comes next, and which: nothing after it wrote either, or read `to`, and
    /// there is one way from it to here.
    fn copied(&self, to: u32, targets: &BTreeSet<u32>, within: u32) -> Option<(usize, u32)> {
        let mut written = BTreeSet::new();
        for (i, item) in self.items.iter().enumerate().rev() {
            if item.dropped {
                // It wrote another argument's register, and does no more.
                if targets.contains(&item.at.pc) {
                    return None;
                }
                continue;
            }
            if item.at.within != within || item.at.added || item.to.is_some() {
                return None;
            }
            let d = item.decoded();
            let writes = typed::writes(&d);
            if writes.regs.iter().any(|(r, _)| *r == to) {
                let copies = d.op == Op::MOV && !written.contains(&d.b_u);
                return copies.then_some((i, d.b_u));
            }
            let lost = writes.above.is_some_and(|above| above <= to);
            if lost || typed::reads(&d, &self.f).contains(&to) || targets.contains(&item.at.pc) {
                return None;
            }
            written.extend(writes.regs.iter().map(|(r, _)| *r));
        }
        None
    }

    /// Where the constants and the callees of `func` are in the one function's
    /// pools: added the first time it is called.
    fn pool(&mut self, func: u32, f: &BcFunction) -> (u32, u32) {
        if let Some(at) = self.pools.get(&func) {
            return *at;
        }
        let at = (self.f.constants.len() as u32, self.f.callees.len() as u32);
        self.f.constants.extend(f.constants.iter().cloned());
        self.f.callees.extend(&f.callees);
        self.pools.insert(func, at);
        at
    }

    /// Where the variables that function `func` captured begin among the ones
    /// the function names, with its closure in register `closure` (`None` for
    /// the function itself).
    fn captured_of(&mut self, closure: Option<u32>, func: u32) -> u32 {
        let next = self.captured.len() as u32;
        if let Some(reg) = closure {
            if let Some(at) = self.closures.get(&(reg, func)) {
                return *at;
            }
            self.closures.insert((reg, func), next);
        }
        let bares = self.bares;
        for (up, variable) in (0u32..).zip(bares.captured(func)) {
            let first = self.variables.iter().position(|v| v == variable);
            self.variables.push(*variable);
            self.captured.push(Captured {
                closure,
                up,
                same: first.map_or(next + up, |first| first as u32),
            });
        }
        next
    }

    /// The `ret` `d` of call `within`: the register the call's result goes to
    /// takes the value, and it goes on after the call. Nothing jumps where
    /// that follows, after the function's `last` instruction.
    fn ret(&mut self, d: &DecodedInstr, shift: &Shift, within: u32, last: bool) -> Option<()> {
        let placed = self.calls.get(within as usize - 1)?.placed;
        // The call's `R(A)` is the register below the function's first.
        let to = shift.registers.checked_sub(1)?;
        self.items.push(Item {
            at: At {
                within,
                pc: d.pc,
                next: d.pc + d.width,
                added: true,
            },
            op: Op::MOV,
            a: to,
            b: shift.register(d.a),
            c: 0,
            to: None,
            dropped: false,
        });
        if !last {
            if self.calls.get(within as usize - 1)?.is_short {
                self.backs.push(self.items.len());
            }
            // A `callf` is one word, or two; what follows it is the place its
            // caller goes on at.
            let after = self.after(placed)?;
            self.items.push(Item {
                at: At {
                    within: placed.within,
                    pc: after,
                    next: after,
                    added: true,
                },
                op: Op::JMP,
                a: 0,
                b: 0,
                c: 0,
                to: Some((placed.within, after)),
                dropped: false,
            });
        }
        Some(())
    }

    /// The pc after the `callf` of `placed`, in the function it is in.
    fn after(&self, placed: Placed) -> Option<u32> {
        let func = match placed.within.checked_sub(1) {
            None => return next_of(&self.f.instrs, placed.pc),
            Some(call) => self.calls.get(call as usize)?.placed.func,
        };
        next_of(&self.bares.function(func)?.instrs, placed.pc)
    }

    /// Another function may be made between the `closure` of one that nobody makes and the call. The
    /// bytecode goes on at the first one there ([`Unmade::leaves_out`]), and so does the interpreter,
    /// which makes a function where machine code can't. It would make the first one and not the other.
    /// So the first is made as well. All items are as they were.
    fn makes_what_is_in_the_way(&mut self) {
        loop {
            let unmade = self.lates.iter().filter(|late| !late.is_wanted);
            let unmade: BTreeSet<usize> = unmade.map(|late| late.closure).collect();
            let is_made = |n: usize| {
                let item = self.items.get(n);
                item.is_some_and(|item| item.op == Op::CLOSURE && !item.dropped)
                    && !unmade.contains(&n)
            };
            let is_in_the_way = |late: &&mut Unmade| {
                let mut behind = late.closure + 1..late.closure + late.was.len();
                !late.is_wanted && behind.any(is_made)
            };
            match self.lates.iter_mut().find(is_in_the_way) {
                Some(late) => late.is_wanted = true,
                None => return,
            }
        }
    }

    /// The pcs of the function's own where the bytecode has made a function already that isn't made
    /// here, or that shares a variable which has no cell here (`alone`): from behind its `closure` up to
    /// the call that it's for. Each with the pc of the first such `closure`, which is where the body is
    /// entered instead ([`Spliced::way_in`]).
    fn half_way(&self, alone: &BTreeMap<u32, u32>) -> Option<BTreeMap<u32, u32>> {
        let f = self.bares.function(self.func)?;
        let own = self.lates.iter().filter_map(|late| late.was.first());
        let own = own.filter(|at| at.within == 0).map(|at| at.pc);
        let unmade: BTreeSet<u32> = own.collect();
        let mut all = BTreeMap::new();
        if unmade.is_empty() && alone.is_empty() {
            return Some(all);
        }
        let (_, code) = decode_table(&f.instrs).ok()?;
        let shares = |d: &DecodedInstr| {
            let child = f.children.get(d.b_u as usize);
            let mut taken = child.map_or(&[][..], |child| &child.upvalues).iter();
            taken.any(|up| {
                up.kind == UpvalKind::ParentLocal && alone.contains_key(&u32::from(up.index))
            })
        };
        let made = code.iter().flatten();
        let made = made.filter(|d| d.op == Op::CLOSURE && (unmade.contains(&d.pc) || shares(d)));
        for d in made {
            let behind = code.get((d.pc + d.width) as usize..)?;
            for next in behind.iter().flatten() {
                all.entry(next.pc).or_insert(d.pc);
                if typed::reads(next, f).contains(&d.a) || puts_into(next, d.a) {
                    break;
                }
            }
        }
        Some(all)
    }

    /// The items as a function's words.
    fn laid_out(mut self) -> Option<Spliced> {
        // Those that somebody wants are made where their `closure` stands. One call can be handed
        // several, whose items lie in one another's: so all are as they were first, and then the
        // others left out again.
        for late in self.lates.iter().rev() {
            late.puts_back(&mut self.items)?;
        }
        self.makes_what_is_in_the_way();
        self.lates.retain(|late| !late.is_wanted);
        let closures = self.lates.iter().map(|late| self.items.get(late.closure));
        let left_out = closures.map(|item| item.map(|item| (item.at.within, item.at.pc)));
        let left_out = left_out.collect::<Option<BTreeSet<Place>>>()?;
        for late in &self.lates {
            let its = (late.closure, late.closure + late.was.len());
            Unmade::leaves_out(&mut self.items, its)?;
        }
        let (alone, shares) = self.alone();
        let half_way = self.half_way(&alone)?;
        let gives_one = |item: &&mut Item| item.op == Op::CELLNEW && alone.contains_key(&item.a);
        let given = self.items.iter_mut().filter(gives_one);
        given.for_each(|item| item.dropped = true);
        // A jump's reach depends on where everything lies, and where that is
        // on which instructions take two words. An instruction only ever
        // grows.
        let mut wide = vec![false; self.items.len()];
        let pcs = loop {
            let mut pcs = Vec::with_capacity(self.items.len());
            let mut pc = 0;
            for (item, wide) in self.items.iter().zip(&wide) {
                pcs.push(pc);
                if !item.dropped {
                    pc += 1 + u32::from(*wide);
                }
            }
            let mut grew = false;
            for (i, item) in self.items.iter().enumerate() {
                if !item.dropped && !wide[i] && !item.is_narrow(self.reach(i, &pcs)?) {
                    wide[i] = true;
                    grew = true;
                }
            }
            if !grew {
                break pcs;
            }
        };
        let mut instrs = Vec::with_capacity(self.items.len());
        for (i, item) in self.items.iter().enumerate() {
            if !item.dropped {
                item.write(self.reach(i, &pcs)?, wide[i], &mut instrs)?;
            }
        }
        let (mut due, mut read) = (BTreeMap::new(), BTreeMap::new());
        let mut framed = BTreeMap::new();
        for (i, _) in self.items.iter().enumerate().filter(|(_, i)| !i.dropped) {
            due.insert(pcs[i], self.due(i)?);
            read.insert(pcs[i], self.read(i)?);
            framed.insert(pcs[i], self.framed(i)?);
        }
        for lent in [&mut due, &mut read, &mut framed] {
            lent.retain(|_, lent| !lent.is_empty());
        }
        let mut wants = BTreeMap::new();
        for (i, _) in self.items.iter().enumerate().filter(|(_, i)| !i.dropped) {
            let all = self.wants(i)?;
            if !all.is_empty() {
                wants.insert(pcs[i], all);
            }
        }
        let parts = self.parts.iter();
        let parts = parts.map(|(item, part)| Some((*pcs.get(*item)?, *part)));
        let parts = parts.collect::<Option<_>>()?;
        let sealed = self.sealed.iter().map(|item| pcs.get(*item).copied());
        let sealed = sealed.collect::<Option<_>>()?;
        let seldom = self.seldom.iter().map(|item| pcs.get(*item).copied());
        let seldom = seldom.collect::<Option<_>>()?;
        let backs = self.backs.iter().map(|item| pcs.get(*item).copied());
        let backs = backs.collect::<Option<_>>()?;
        let asks = self.asks.iter();
        let asks = asks.map(|(item, func)| Some((*pcs.get(*item)?, *func)));
        let asks = asks.collect::<Option<_>>()?;
        let kept = pcs
            .iter()
            .zip(&self.items)
            .filter(|(_, item)| !item.dropped);
        let at = kept.map(|(pc, item)| (*pc, item.at));
        let own = self.starts.iter().filter(|((within, _), _)| *within == 0);
        let own = own.map(|((_, pc), item)| Some((*pc, *pcs.get(*item)?)));
        let own = own.collect::<Option<BTreeMap<u32, u32>>>()?;
        let at = at.collect();
        // A `try` holds the calls between its instructions too.
        let (end, now) = (self.f.instrs.len() as u32, instrs.len() as u32);
        let moved = |pc: u32| match pc {
            RESERVED_U32 => Some(pc),
            pc if pc == end => Some(now),
            pc => own.get(&pc).copied(),
        };
        for (n, h) in self.f.handlers.iter_mut().enumerate() {
            // One of a function in place: its last instruction ends where the call does.
            let there = self.caught.get(&n).copied();
            let moved = |pc: u32| match there {
                Some((call, behind)) if pc != RESERVED_U32 => {
                    let item = self.starts.get(&(call, pc)).copied();
                    pcs.get(item.unwrap_or(behind)).copied().or(Some(now))
                }
                _ => moved(pc),
            };
            h.pc_start = moved(h.pc_start)?;
            h.pc_end = moved(h.pc_end)?;
            h.handler_pc = moved(h.handler_pc)?;
            h.finally_pc = moved(h.finally_pc)?;
        }
        let regs = self.bares.function(self.func)?.reg_count;
        let mut stands = BTreeMap::new();
        // Ascending, so that the first pc of each place stays.
        for ((within, pc), item) in self.starts.iter().filter(|((w, _), _)| *w != BETWEEN) {
            stands.entry((*within, *pcs.get(*item)?)).or_insert(*pc);
        }
        self.f.instrs = instrs;
        // Positions are the functions' own, by the pcs of theirs.
        self.f.lines = Vec::new();
        self.f.span_base = SpanBase {
            byte_offset: 0,
            line: 0,
            col: 0,
        };
        // One with none begins where the next one does, and goes in front of it.
        let of = |func: u32| self.bares.function(func).map_or(0, |f| f.constants.len());
        let pools = self.pools.iter();
        let mut constants: Vec<(u32, u32)> = pools.map(|(func, at)| (at.0, *func)).collect();
        constants.push((0, self.func));
        constants.sort_by_key(|(first, func)| (*first, of(*func)));
        let late = self.lates.iter().flat_map(|late| late.rows.clone());
        let mut spliced = Spliced {
            f: self.f,
            regs,
            late: late.collect(),
            alone,
            half_way,
            func: self.func,
            shares: shares.iter().map(|item| pcs[*item]).collect(),
            handed: self.given.iter().map(|(p, of)| (*p, of.func)).collect(),
            calls: self.calls,
            constants,
            at,
            own,
            stands,
            due,
            read,
            framed,
            asks,
            seldom,
            backs,
            parts,
            wants,
            sealed,
            captured: self.captured,
            lacks: None,
        };
        #[cfg(all(test, target_os = "linux"))]
        if FORGETS_A_ROW.get() {
            spliced.late.pop();
        }
        let looked = spliced.finds_what_nobody_made(self.bares, &left_out);
        spliced.lacks = looked.err();
        Some(spliced)
    }

    /// The function's own variables that nobody shares here, each by its register, with the pc of the
    /// first instruction that gives it a cell. In the bytecode a variable has one if a function that
    /// captures it may see it change, or change it. Where no value is made of any such function, each
    /// has it in the register, as the function itself has.
    ///
    /// And the items that would make a function which shares one after all: the body leaves there
    /// ([`Splicer::behind`]).
    fn alone(&self) -> (BTreeMap<u32, u32>, BTreeSet<usize>) {
        let captures = |child: u32| {
            let of = self.f.children.get(child as usize);
            let own = of.map_or(&[][..], |of| &of.upvalues).iter();
            let own = own.filter(|up| up.kind == UpvalKind::ParentLocal);
            own.map(|up| u32::from(up.index))
        };
        let at = |n: &usize| self.items.get(*n).map(|item| item.b);
        // Those that a function shares which nobody makes, and none that is made.
        let unmade = self.lates.iter().map(|late| late.made);
        let unmade = unmade.chain(self.behind.iter().filter_map(at));
        let mut shared: BTreeSet<u32> = unmade.flat_map(captures).collect();
        for (n, item) in self.items.iter().enumerate() {
            if item.op == Op::CLOSURE && !item.dropped && !self.behind.contains(&n) {
                captures(item.b).for_each(|r| _ = shared.remove(&r));
            }
        }
        let mut alone = BTreeMap::new();
        let given = self.items.iter().filter(|item| item.op == Op::CELLNEW);
        for item in given.filter(|item| shared.contains(&item.a)) {
            alone.entry(item.a).or_insert(item.at.pc);
        }
        let shares =
            |n: &&usize| at(n).is_some_and(|of| captures(of).any(|r| alone.contains_key(&r)));
        let shares = self.behind.iter().filter(shares).copied().collect();
        (alone, shares)
    }

    /// The function call `call` is of, and what the call has lent.
    fn called(&self, call: u32) -> Option<(&Bare, &Loans)> {
        let call = (call as usize).checked_sub(1)?;
        let of = self.calls.get(call)?;
        let bare = self.bares.written(of.placed.func, of.is_short)?;
        Some((bare, self.loans.get(*self.sites.get(call)?)?))
    }

    /// The calls item `i` is in, from the innermost out, each with the pc its
    /// function goes on at when the bytecode goes on at the item.
    fn around(&self, i: usize) -> Option<Vec<(u32, u32)>> {
        let mut around = Vec::new();
        let (mut within, mut pc) = (self.items[i].at.within, self.items[i].at.pc);
        while within != 0 {
            around.push((within, pc));
            let placed = self.calls.get(within as usize - 1)?.placed;
            (within, pc) = (placed.within, self.after(placed)?);
        }
        Some(around)
    }

    /// The registers that the runtime reads when it goes on at item `i`, though no item does:
    /// those of each walk that is in, for the rest of that, and what a `ret` gives.
    fn wants(&self, i: usize) -> Option<Vec<u32>> {
        let mut all: Vec<u32> = self.returns.get(&i).copied().into_iter().collect();
        all.extend(self.copied.get(&i).into_iter().flatten());
        for (call, _) in self.around(i)? {
            let Some(walk) = self.calls.get(call as usize - 1)?.walk else {
                continue;
            };
            let own = [WALK_LIST, WALK_NEXT, WALK_MADE].map(|n| walk.behind + n);
            all.extend(own);
            all.extend(walk.filters.then_some(walk.behind + WALK_ITEM));
        }
        Some(all)
    }

    /// The lent arguments somebody reads again when the bytecode goes on at
    /// item `i`: in the function it is in, in the ones around that when their
    /// calls have returned, and in one that is about to be called.
    fn due(&self, i: usize) -> Option<Vec<Lent>> {
        let mut due = Vec::new();
        for (site, loans) in self.loans.iter().enumerate() {
            let ahead =
                |loan: &&Loan| (loan.since..loans.starts).contains(&i) || loans.spots.contains(&i);
            // Whichever function it is of: they are lent alike.
            let call = self.sites.iter().position(|of| *of == site)?;
            let (bare, _) = self.called(call as u32 + 1)?;
            let read =
                |loan: &&Loan| loans.of_a_value || loan.p.is_some_and(|p| bare.live.before(0, p));
            let due_there = loans.each.iter().filter(ahead).filter(read);
            due.extend(due_there.map(|loan| loan.lent));
        }
        for (call, pc) in self.around(i)? {
            let (bare, loans) = self.called(call)?;
            let read = |loan: &&Loan| match loan.p {
                Some(p) => bare.live.before(pc, p),
                None => bare.captures,
            };
            due.extend(loans.each.iter().filter(read).map(|loan| loan.lent));
        }
        due.extend(self.begins.get(&i));
        Some(due)
    }

    /// The lent closures the frames of the calls item `i` is in are made with.
    fn framed(&self, i: usize) -> Option<Vec<Lent>> {
        let mut framed = Vec::new();
        for (call, _) in self.around(i)? {
            let (bare, loans) = self.called(call)?;
            let of_the_function = |loan: &&Loan| loan.p.is_none() && bare.captures;
            framed.extend((loans.each.iter().filter(of_the_function)).map(|loan| loan.lent));
        }
        Some(framed)
    }

    /// The lent arguments item `i` reads: of the function it is of. Where the VM may make a
    /// sum in the place into which the next instruction puts it, it reads that one's, too. And
    /// where it begins a loop it looks for the list in what that writes to ([`crate::walked`]).
    fn read(&self, i: usize) -> Option<Vec<Lent>> {
        let at = self.items[i].at;
        if at.within == 0 || at.added {
            return Some(Vec::new());
        }
        let (bare, loans) = self.called(at.within)?;
        let func = self.calls.get(at.within as usize - 1)?.placed.func;
        let d = bare.code.get(at.pc as usize)?.as_ref()?;
        let f = self.bares.function(func)?;
        let mut reads = typed::reads(d, f);
        let next = bare
            .code
            .get((at.pc + d.width) as usize)
            .and_then(Option::as_ref);
        if let Some(next) = next.filter(|next| typed::grows_where_it_goes(d, next, f)) {
            reads.extend(typed::reads(next, f));
        }
        let looks = |p: u32| d.op == Op::ITERPREP && bare.live.before(at.pc, p);
        let of_it = |loan: &&Loan| loan.p.is_some_and(|p| reads.contains(&p) || looks(p));
        let of_it = loans.each.iter().filter(of_it);
        Some(of_it.map(|loan| loan.lent).collect())
    }

    /// How far item `i` jumps: from the word after its first.
    fn reach(&self, i: usize, pcs: &[u32]) -> Option<i32> {
        let Some(to) = self.items.get(i)?.to else {
            return Some(0);
        };
        let to = *pcs.get(*self.starts.get(&to)?)?;
        i32::try_from(i64::from(to) - i64::from(pcs.get(i)? + 1)).ok()
    }
}

/// A number as an operand list has it.
fn half(number: u32) -> Option<u16> {
    u16::try_from(number).ok()
}

/// The pc after the instruction at `pc`.
fn next_of(instrs: &[Instr], pc: u32) -> Option<u32> {
    let d = cigscript::cig_bytecode::instr::decode(instrs, pc).ok()?;
    Some(pc + d.width)
}

impl Item {
    /// The instruction as the passes read one. It is at no pc yet, and one
    /// that jumps goes nowhere.
    fn decoded(&self) -> DecodedInstr {
        DecodedInstr {
            pc: 0,
            width: 1,
            op: self.op,
            fmt: self.op.info().fmt,
            a: self.a,
            b_u: self.b,
            b_s: self.b as i32,
            c: self.c,
            c_s: self.c as i32,
            wide: false,
        }
    }

    /// The operands as the words have them, for one that jumps `reach` words.
    fn operands(&self, reach: i32) -> (u32, u32, u32) {
        match (self.to, self.op.info().fmt) {
            (None, _) => (self.a, self.b, self.c),
            (Some(_), Fmt::ABC) => (self.a, self.b, reach as u32),
            (Some(_), Fmt::ABx | Fmt::AsBx) => (self.a, reach as u32, self.c),
        }
    }

    /// One word holds it.
    fn is_narrow(&self, reach: i32) -> bool {
        let byte = |v: u32| v <= 0xFF;
        let (a, b, c) = self.operands(reach);
        byte(a)
            && match self.op.info().fmt {
                Fmt::ABC if self.to.is_some() => byte(b) && i8::try_from(reach).is_ok(),
                Fmt::ABC => byte(b) && byte(c),
                Fmt::ABx => b <= 0xFFFF,
                Fmt::AsBx => i16::try_from(b as i32).is_ok(),
            }
    }

    /// Its words, two where it is `wide`; `None` where two do not hold it.
    fn write(&self, reach: i32, wide: bool, out: &mut Vec<Instr>) -> Option<()> {
        let fits = |v: u32| half(v).is_some();
        let (a, b, c) = self.operands(reach);
        let fmt = self.op.info().fmt;
        if wide {
            let holds = match fmt {
                Fmt::ABC if self.to.is_some() => fits(b) && i16::try_from(reach).is_ok(),
                Fmt::ABC => fits(b) && fits(c),
                Fmt::ABx | Fmt::AsBx => true,
            };
            if !fits(a) || !holds {
                return None;
            }
            let high = match fmt {
                Fmt::ABC => (c & 0xFF00) | (b >> 8 & 0xFF),
                Fmt::ABx | Fmt::AsBx => b >> 16,
            };
            out.push(wide_prefix((a >> 8) as u8, high as u16));
        }
        out.push(match fmt {
            Fmt::ABC => Instr::abc(self.op, a as u8, b as u8, c as u8),
            Fmt::ABx => Instr::abx(self.op, a as u8, b as u16),
            Fmt::AsBx => Instr::asbx(self.op, a as u8, b as u16 as i16),
        });
        Some(())
    }
}

mod nobodys;
#[cfg(test)]
mod tests;

#[cfg(all(test, target_os = "linux"))]
thread_local! {
    /// What this thread writes has a row too few ([`Spliced::rows`]): one that is for a function
    /// which nobody made.
    static FORGETS_A_ROW: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// `f` with a defect in every function that is put together.
#[cfg(all(test, target_os = "linux"))]
pub(crate) fn with_a_row_forgotten<T>(f: impl FnOnce() -> T) -> T {
    FORGETS_A_ROW.set(true);
    let out = f();
    FORGETS_A_ROW.set(false);
    out
}
