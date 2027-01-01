// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! A body made from a picture of its frame.
//!
//! The bytecode is walked once, forward, with a picture in hand: which value
//! each register has, and what is known of the lists and maps it met. An
//! instruction is made from the picture and changes it. So a register that is
//! written changes nothing but the picture, and what was asked once is not asked
//! again.
//!
//! **The frame gets a value late.** Its place in the frame has to have it where
//! somebody else looks there: where the body leaves, and where the runtime runs an
//! instruction. Such places are ways aside, and what they need is written there.
//!
//! **A value is counted late.** What is read out of a list or a map is lent: the
//! list or the map holds it. It is counted when its register gets its place in the
//! frame, and before the last holder of anything lets go, since that may be the
//! one who lent it.
//!
//! **Steps are taken a stretch at a time**, at the start of each block, for all
//! the instructions up to its end. Where there are not so many left the body
//! leaves at once, and the bytecode stops where it has to. A way aside gives back
//! what was taken for the instructions it did not come to.
//!
//! **Every way aside has a road of its own.** The back end knows where its values
//! are on a way that leads to one block, and forgets it where two come together,
//! unless all but one are ways aside that come back ([`super::blocks`]). So a check
//! that fails leaves by an exit of its own, and an instruction has one way aside
//! that comes back.
//!
//! **A block has a second version, for whatever comes.** What a value is expected
//! to be is not proven, and where it is something else the code goes on aside: from
//! the same instruction, in a version of the rest of the block that believes only
//! what is proven. It goes on into the second versions of other blocks, and comes
//! back where a loop begins, which has one version.

mod ahead;
mod alone;
mod arithmetic;
mod audit;
mod calls;
mod captured;
mod compare;
mod entries;
mod exits;
mod finding;
mod functions;
pub(super) use functions::captured_here;
mod holders;
mod instructions;
mod joins;
mod keyed;
mod kinds;
mod making;
pub(super) use making::made_here;
mod objects;
mod passing;
mod picture;
pub(super) use picture::kinds_in;
mod roads;
mod runtime;
mod sure;
mod told;
#[cfg(test)]
mod tried;
mod values;
mod walks;

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};

use super::called::Door;
use super::texts;
use super::*;
use crate::auditor;
use crate::few::Few;
use crate::loaded::{self, Loaded};
use crate::numbers::Number;
use crate::reach::{Kinds, Lie};
use crate::splice::Part;
use called::Tag;
use cig_native::block;
use cig_native::frames::{IN_PLACE, MAX_CALL_PC, NEW};
use cig_native::layout::{ARGUMENTS, REFUSED, RETURNED};
use cig_native::tagset::TagSet;
use picture::{
    kinds_of_type, kinds_with, like_in, makes_one, may_own, narrower, payload, same_tag,
    tag_but_null, tag_of, tag_of_type, type_of, Ahead, Asked, By, Exit, Field, Form, Head, Holds,
    Inside, Is, Item, Kept, Keyed, Keys, Known, Least, List, Map, Most, Of, Older, Over, Picture,
    ReadOut, Reg, Sum, Up, Way, What, Whose,
};
use values::{as_float, narrowed, one_more, only_if};

const COUNT: i32 = block::COUNT as i32;
const BUSY: i32 = block::BUSY as i32;
const LIST_ITEMS: i32 = block::LIST_ITEMS as i32;
const LIST_LEN: i32 = block::LIST_LEN as i32;
const LIST_ROOM: i32 = block::LIST_ROOM as i32;
const SHAPE: i32 = block::SHAPE as i32;
const SHAPE_BITS: i64 = block::SHAPE_BITS as i64;
const ELSEWHERE: i64 = block::ELSEWHERE as i64;
const MAP_ITEMS: i32 = block::MAP_ITEMS as i32;
const MAP_LEN: i32 = block::MAP_LEN as i32;
const MAP_ROOM: i32 = block::MAP_ROOM as i32;
const VALUES: i32 = block::VALUES as i32;
const TAG: i32 = value::TAG as i32;
const PAYLOAD: i32 = value::PAYLOAD as i32;
const FRAME: i64 = cig_native::layout::FRAME_SIZE as i64;
const FRAME_HOW: i32 = cig_native::layout::FRAME_HOW as i32;
const FRAME_MARKS: i32 = cig_native::layout::FRAME_MARKS as i32;
const FRAME_ENTERED: i32 = cig_native::layout::FRAME_ENTERED as i32;
const ROW: i64 = cig_native::layout::FUNCTION_SIZE as i64;
const ROW_CODE: i32 = cig_native::layout::FUNCTION_CODE as i32;
const ROW_ARITY: i32 = cig_native::layout::FUNCTION_ARITY as i32;
const ROW_CONSTS: i32 = cig_native::layout::FUNCTION_CONSTS as i32;
const CARRY: i32 = cig_native::layout::HELPERS_CARRY as i32;
const SLOTS: i32 = cig_native::layout::CONTEXT_SLOTS as i32;
const LEFT_ON_A_GUESS: i64 = cig_native::Context::LEFT_ON_A_GUESS as i64;

type Made<T> = Result<T, String>;

/// What a walk has seen of a function's loops, for the next one.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Seen {
    /// The places in the frame in which a turn of a loop leaves something: by the loop's first pc
    /// and the register. A walk sees that where a turn ends ([`Walk::leaves_behind`]).
    left: BTreeSet<(u32, u32)>,
    /// The loops in which a number is taken for a float that may be an int, by their first pcs
    /// ([`Walk::takes_floats`]). Each has a second version ([`Walk::turns_again`]).
    bets: BTreeSet<u32>,
    /// The loops over lists that mostly have floats ([`Walk::may_be_whole`]). They have one too, for
    /// whoever meets a whole number there more than once.
    wholes: BTreeSet<u32>,
}

impl Seen {
    pub(super) fn is_nothing(&self) -> bool {
        self.left.is_empty() && self.bets.is_empty() && self.wholes.is_empty()
    }
}

/// What a body is made of.
pub(super) struct Given<'a> {
    /// What the walk before this one has seen: what turns leave behind, say. Each other place
    /// that has no value of its own a loop's head takes for an empty one ([`Walk::meet`]). With
    /// `None` a head takes none for empty that a turn may leave something in, and no number is
    /// taken for a float.
    pub(super) seen: Option<&'a Seen>,
    pub(super) f: &'a BcFunction,
    pub(super) flow: &'a Flow,
    pub(super) code: &'a [Option<DecodedInstr>],
    pub(super) live: &'a Live,
    pub(super) plan: &'a Plan,
    pub(super) door: Option<Door>,
    pub(super) func: u32,
    pub(super) reach: &'a crate::reach::Reach,
    /// The functions that are written where they are called, if some are.
    pub(super) one: Option<&'a Spliced>,
    /// How many variables a function captures.
    pub(super) captures: &'a dyn Fn(u32) -> u32,
    /// The function that the `closure` at a pc makes a value of, by its number among the
    /// module's. It says it by a number of its own.
    pub(super) child: &'a dyn Fn(u32, u32) -> Option<u32>,
    /// The instructions in front of a check's comparison that are left out.
    pub(super) left_out: &'a BTreeSet<u32>,
    /// What the type pass says, with what a profile or a declaration does.
    pub(super) types: &'a Types,
    /// What a profile or a declaration says of the operands of each instruction.
    pub(super) sites: &'a Sites,
    /// The same, by whoever reads a register next.
    pub(super) next: &'a Next,
    /// The constants that registers hold where each loop begins ([`Walk::loaded_before`]), and what
    /// a call in place has to find ([`Due`]): worked out by the first walk that asks.
    pub(super) loaded: &'a OnceCell<BTreeMap<u32, loaded::Known>>,
    pub(super) due: &'a OnceCell<Due>,
    /// What the picture says is looked at ([`Mode::WalkedAudited`]).
    pub(super) audits: bool,
    /// What [`Walk::was_reached_by`], [`Walk::may_hang_on`] and [`Walk::hangs_on`] say, in a build
    /// in which they don't look ([`Mode::HeldLate`], [`Mode::HeldEarly`]).
    pub(super) holds_early: Option<bool>,
    /// What bodies have in common stays in its registers over a call, so that a body which
    /// audits itself has something to ask there
    /// ([`Backend::keeps_the_common`](crate::backend::Backend::keeps_the_common)).
    pub(super) keeps_the_common: bool,
}

/// By register, where it's read by an instruction that has a record of it, with the kinds that
/// were seen there, and where it's written: each time as the code lies there. Whoever makes a
/// place where ways meet asks for every register what its next reader has seen.
pub(super) struct Next(Vec<(u32, u32, Option<Kinds>)>);

impl Next {
    pub(super) fn of(f: &BcFunction, code: &[Option<DecodedInstr>], sites: &Sites) -> Next {
        let mut all = Vec::new();
        if sites.is_empty() {
            return Next(all);
        }
        for d in code.iter().flatten() {
            let seen = seen_by(f, sites, d);
            for (i, (r, kinds)) in seen.iter().enumerate() {
                if seen[..i].iter().all(|(of, _)| of != r) {
                    all.push((*r, d.pc, Some(*kinds)));
                }
            }
            for (r, _) in typed::writes(d).regs {
                if seen.iter().all(|(of, _)| *of != r) {
                    all.push((r, d.pc, None));
                }
            }
        }
        all.sort_unstable_by_key(|(r, pc, _)| (*r, *pc));
        Next(all)
    }

    /// What the next instruction from `pc` on that reads register `r` has seen in it. Nothing
    /// where another value is written first.
    fn reader(&self, pc: u32, r: u32) -> Kinds {
        let i = self.0.partition_point(|(of, at, _)| (*of, *at) < (r, pc));
        let next = self.0.get(i).filter(|(of, ..)| *of == r);
        next.and_then(|(.., kinds)| *kinds).unwrap_or_default()
    }
}

/// The registers that `d` reads and has a record of, each with the kinds of the values that were
/// seen there.
fn seen_by(f: &BcFunction, sites: &Sites, d: &DecodedInstr) -> Few<(u32, Kinds)> {
    if let Some((x, y)) = sites.at(d.pc) {
        let (left, right) = crate::guess::operand_registers(d);
        let left = left.map(|r| (r, kinds_in(x)));
        let right = right.map(|r| (r, kinds_in(y)));
        return left.into_iter().chain(right).collect();
    }
    let of = sites.receiver(d.pc).map(kinds_in);
    let receiver = match d.op {
        Op::CALLM => Some(d.a),
        Op::CALLM_L => {
            let list = f.lists.get(d.c as usize);
            list.and_then(|of| of.first()?.reg())
        }
        _ => None,
    };
    receiver.zip(of).into_iter().collect()
}

impl Given<'_> {
    /// Where the instruction at `pc` is from: a call in place, and its pc in that
    /// function.
    pub(super) fn at(&self, pc: u32) -> crate::splice::At {
        match self.one {
            Some(one) => one.at(pc),
            None => crate::splice::At {
                within: 0,
                pc,
                next: pc,
                added: false,
            },
        }
    }

    /// Whether `pc` lies between two calls that a builtin makes, where no body can leave.
    fn is_sealed(&self, pc: u32) -> bool {
        self.one.is_some_and(|one| one.is_sealed(pc))
    }

    /// The function that the instruction at `pc` is of.
    fn function_at(&self, pc: u32) -> u32 {
        self.one
            .map_or(self.func, |one| one.function_at(pc, self.func))
    }

    /// The registers that `d` reads and has a record of, each with the kinds of the
    /// values that were seen there.
    fn seen(&self, d: &DecodedInstr) -> Few<(u32, Kinds)> {
        seen_by(self.f, self.sites, d)
    }

    /// The kinds of what the instruction at `pc` leaves.
    fn leaves(&self, pc: u32) -> Kinds {
        match self.one.and_then(|one| one.part(pc)) {
            Some(Part::Next { func }) => return self.reach.parameter(func, 0),
            Some(Part::Makes { .. } | Part::Made { .. } | Part::Copied) => return Kinds::LIST,
            _ => {}
        }
        let to = self.code.get(pc as usize).and_then(Option::as_ref);
        if let Some(kinds) = to.and_then(|d| kinds_of_type(self.types.after(pc, d.a))) {
            return kinds;
        }
        let (at, func) = (self.at(pc), self.function_at(pc));
        match at.added {
            // It does what a return does.
            true => self.reach.result(func),
            false => self.reach.leaves(func, at.pc),
        }
    }
}

/// In the place of its byte, what a character has that takes more than one: more than any
/// byte, as in UTF-8 such a text comes behind each that is a byte.
const NO_BYTE: i64 = 256;

struct Walk<'a> {
    g: &'a Given<'a>,
    /// The ways from the block being made into its second version, by the pc of the
    /// instruction that each goes on with. The block's steps are taken.
    asides: BTreeMap<u32, Vec<Way>>,
    /// The ways to the second version of a block from those of others.
    seconds: BTreeMap<u32, Vec<Way>>,
    /// That version is being made. It takes whatever comes: no way leads aside from it.
    is_aside: bool,
    /// The blocks from which every way ends in an error ([`flow::lost`]).
    lost: BTreeSet<u32>,
    ctx: Variable,
    /// The record of the call that the body runs, whoever made it.
    record: Variable,
    /// The block in which the body said last in the context that this record is the innermost,
    /// with no function called there since ([`Walk::is_innermost`]).
    said_in: Option<Block>,
    frame: Variable,
    steps: Variable,
    /// Where the site cells of the function are, and the table of functions.
    cells: Variable,
    rows: Variable,
    /// The closure that the function is called through, where another body calls
    /// it; zero where the VM entered.
    closure: Variable,
    keeper: crate::ir::Func,
    finder: crate::ir::Func,
    /// Of a build that audits itself.
    auditor: Option<crate::ir::Func>,
    run_sig: Sig,
    one_sig: Sig,
    two_sig: Sig,
    push_sig: Sig,
    carry_sig: Sig,
    /// Of who makes a block: how much room it is to have, and its address.
    made_sig: Sig,
    repeated_sig: Sig,
    compares_sig: Sig,
    /// Of who calls a builtin: which one, the tags, and the words of up to three values.
    builtin_sig: Sig,
    function_sig: Sig,
    at_key_sig: Sig,
    room_sig: Sig,
    /// Of [`cig_native::Helpers::item_of`].
    item_sig: Sig,
    /// Of [`cig_native::Helpers::new_flat`] and [`cig_native::Helpers::settles`].
    flat_sig: Sig,
    settles_sig: Sig,
    append_sig: Sig,
    put_over_sig: Sig,
    /// Of [`cig_native::Helpers::made_plain`].
    plain_sig: Sig,
    /// Of who lets values go: how many, and where they lie.
    goes_sig: Sig,
    picture: Picture,
    /// The first pc of the block that is filled, and the one that is made.
    from: u32,
    here: u32,
    ways: BTreeMap<u32, Vec<Way>>,
    heads: BTreeMap<u32, Head>,
    exits: Vec<Exit>,
    /// The registers that something waits in on some way out; how the ways out end that let
    /// go of what these have; and what they come back with ([`Walk::leaves_with`]).
    waiting: BTreeSet<u32>,
    tails: BTreeMap<Vec<u32>, Block>,
    stop: Variable,
    /// The block that is filled has its end.
    filled: bool,
    /// The roads are made that leave the body.
    leaves: bool,
    /// The way that is made comes from the VM.
    unseen: bool,
    /// The constants that are made where the function begins, by their tag and payload.
    everywhere: BTreeMap<(u8, u64), Value>,
    /// The ints that are constants.
    constants: BTreeMap<usize, i64>,
    /// The bools and the floats that are, by their bits.
    others: BTreeMap<usize, u64>,
    /// The constant that each text is which is one.
    texts: BTreeMap<usize, u32>,
    /// The texts of the program that are read where the function begins, by their numbers
    /// among its constants ([`Walk::read_texts`]).
    read: BTreeMap<u32, Value>,
    /// The byte that a text of one character is, by the number of the text's value: of each
    /// that was read out of another by its place, and whether it's a byte for certain.
    /// [`NO_BYTE`] of one that takes more.
    letters: BTreeMap<usize, (Value, bool)>,
    /// Of a number that says how many items a list has, however they lie: how many it has in the form
    /// that was expected. That's all of them or none.
    lengths: BTreeMap<usize, Value>,
    /// The variable that each value was read from. It has the value for as long as
    /// anybody can name that: a variable is written at the ends of the ways to the
    /// block that begins by reading it.
    vars: BTreeMap<usize, Variable>,
    /// By its payload, each value that somebody asked for its kind: as it was before that.
    unasked: BTreeMap<usize, What>,
    /// The answers of `m.has(k)`, by their numbers: the map, the key and the place that was
    /// asked about ([`Keyed`]).
    answers: BTreeMap<usize, (Value, Value, Value)>,
    /// The blocks that this body made itself.
    made: BTreeSet<Value>,
    /// The lists of keys that maps have which were made here ([`Keys`]), each once: one of the
    /// others, or none, and a name more.
    keys_of: Vec<(Option<usize>, u32)>,
    /// The same the other way round.
    known_keys: BTreeMap<(Option<usize>, u32), usize>,
    /// Each loop: its first pc and the one behind it.
    loops: Vec<(u32, u32)>,
    /// The kinds that each register is of at some time.
    ever: Vec<Kinds>,
    /// The names of the fields that the function writes.
    written: BTreeSet<u32>,
    /// The shape of each literal whose maps the function looks into, by the function it
    /// is in and its pc.
    shapes: BTreeMap<(u32, u32), Variable>,
    /// The registers whose values a call in place was lent, and that its frame has to
    /// have where the bytecode goes on at a pc: read there, though no instruction does.
    due: &'a Due,
    /// What went wrong where nobody could say so.
    broken: Option<String>,
    /// For each register that carries a cell and is read or written here: where the cell's
    /// value lies, or 0 as long as nobody has asked ([`Walk::ask_cell`]).
    own_cells: BTreeMap<u32, Variable>,
    /// The registers with a text that a loop makes longer (`s = s + x`), each with the loop.
    growing: Vec<(u32, (u32, u32))>,
    /// What a turn leaves in places that its loop's head took for empty ones, and where numbers
    /// were taken for floats.
    seen: Seen,
    /// The heads of the second versions that loops have, by the loops' first pcs, and which of
    /// them are still to be walked through.
    again_heads: BTreeMap<u32, Head>,
    again: Vec<u32>,
    /// How often a run has met a whole number in a loop over a list of floats, by the loop's first pc:
    /// the first one is forgiven ([`Walk::comes_to`]).
    met_wholes: BTreeMap<u32, Variable>,
    /// The head that is being made is one of those.
    is_general: bool,
    /// The second version that is being walked through, from its loop's first pc to its end, and
    /// the ways to its blocks.
    turning: Option<(u32, u32)>,
    again_ways: BTreeMap<u32, Vec<Way>>,
    /// The instruction right behind the one that was made last, if that did its work as well.
    passed: Option<u32>,
    /// How many steps are ahead where each block begins, and how many it takes there.
    paid: BTreeMap<u32, (i64, i64)>,
    /// The blocks that hardly any run comes to, from where to where.
    seldom: Vec<(u32, u32)>,
}

/// A body of more steps than this is made the other way. Every way out writes what is
/// alive there to the frame, so a long function with many variables takes far more code
/// than what it does: with 48 variables and 900 statements 635,000 steps, seconds to
/// make, and in the end more room than a body has on the machine's stack. The longest
/// function in the programs of the field takes 92,000. A build that audits itself has
/// twice the room, for what it asks on the way.
const MOST: usize = 250_000;

/// What the walk says of such a one.
pub(super) const TOO_LONG: &str = "it takes too many steps";

/// Why the first walk of a function made nothing: it saw what the next one has to know ([`Seen`]).
const ANOTHER_WALK: &str = "it saw what another walk has to know";

/// Why there is no body: a turn of a loop left what the next one reads, or something from inside
/// of it, in a place that was taken for an empty one. The next walk knows that.
const LEFT_BEHIND: &str = "a turn left what the next one reads";

/// The body of a function in `b`, whose entry block takes `params`. What the walk has `seen` for
/// another one goes there, whether it made a body or not.
pub(super) fn body(b: &mut Builder, params: &[Value], g: &Given<'_>, seen: &mut Seen) -> Made<()> {
    let keeper = keeper::import(b);
    let finder = crate::finder::import(b);
    let auditor = g.audits.then(|| auditor::import(b));
    let kept = |b: &mut Builder, v: Value| {
        let var = b.declare_var(ADDRESS);
        b.def_var(var, v);
        var
    };
    let [ctx, frame, steps, record] = called::in_common(b, params);
    let functions = cig_native::layout::CONTEXT_FUNCTIONS as i32;
    let rows = b.ins().load(ADDRESS, params[0], functions);
    let at = called::row(g.func, cig_native::layout::FUNCTION_SITES as i32);
    let at = at.ok_or(called::TOO_HIGH)?;
    let cells = b.ins().load(ADDRESS, rows, at);
    let cells = kept(b, cells);
    let rows_of = kept(b, rows);
    let mut sig = |takes: &[Type], gives: Type| b.import_signature(Signature::new(takes, &[gives]));
    let run_sig = sig(&[ADDRESS, types::I32, types::I32], types::I64);
    let one_sig = sig(&[ADDRESS, types::I32], types::I32);
    let two_sig = sig(&[ADDRESS, types::I32, types::I32], types::I32);
    let push_sig = sig(&[ADDRESS, types::I32, types::I32, types::I32], types::I32);
    let carry_sig = sig(&[ADDRESS, types::I64], types::I64);
    let made_sig = sig(&[ADDRESS, types::I32], types::I64);
    let flat_sig = sig(&[ADDRESS, types::I32, types::I32], ADDRESS);
    let repeated_sig = sig(&[ADDRESS, types::I64, ADDRESS], types::I64);
    let (tag, bits) = (types::I32, types::I64);
    let compares_sig = sig(&[ADDRESS, types::I32, tag, bits, tag, bits], types::I32);
    let at_key_sig = sig(&[ADDRESS, types::I32, ADDRESS, ADDRESS], ADDRESS);
    let room_sig = sig(&[ADDRESS, ADDRESS], ADDRESS);
    let put_over_sig = sig(&[ADDRESS, ADDRESS, types::I64, tag, bits], types::I64);
    let takes = [ADDRESS, types::I32, types::I32, bits, bits, bits];
    let builtin_sig = b.import_signature(Signature::new(&takes, &[types::I64, types::I64]));
    let takes = [ADDRESS, ADDRESS, types::I64];
    let item_sig = b.import_signature(Signature::new(&takes, &[types::I64, types::I64]));
    let takes = [ADDRESS, types::I32, types::I32, ADDRESS];
    let function_sig = b.import_signature(Signature::new(&takes, &[ADDRESS]));
    let goes_sig = Signature::new(&[ADDRESS, types::I32, ADDRESS], &[]);
    let goes_sig = b.import_signature(goes_sig);
    let plain_sig = Signature::new(&[ADDRESS, ADDRESS, types::I32], &[ADDRESS]);
    let plain_sig = b.import_signature(plain_sig);
    let settles_sig = b.import_signature(Signature::new(&[ADDRESS, ADDRESS], &[]));
    let append_sig = Signature::new(&[ADDRESS, ADDRESS, types::I32, bits], &[]);
    let append_sig = b.import_signature(append_sig);
    let closure = b.declare_var(ADDRESS);
    // A method lies above the function's own registers, with what it is given.
    let methods = g
        .code
        .iter()
        .flatten()
        .filter_map(|d| g.flow.method(g.f, d));
    let above = methods.map(|(_, args)| args.len() + 1).max().unwrap_or(0);
    let count = g.flow.reg_count as usize + above;
    let mut ever = vec![Kinds::default(); count];
    for (n, kinds) in ever.iter_mut().enumerate().take(usize::from(g.f.arity)) {
        *kinds = g.reach.parameter(g.func, n as u32);
    }
    for d in g.code.iter().flatten() {
        for (r, _) in typed::writes(d).regs {
            if let Some(all) = ever.get_mut(r as usize) {
                *all = all.or(written_by(g, d, r));
            }
        }
    }
    // What is caught is put into its register by nobody's instruction.
    for h in &g.flow.handler_entries {
        if let Some(all) = ever.get_mut(h.catch_reg as usize) {
            *all = Kinds::ANY;
        }
    }
    let loops = plan::loop_spans(g.code);
    let mut w = Walk {
        g,
        ctx,
        record,
        said_in: None,
        frame,
        steps,
        cells,
        rows: rows_of,
        closure,
        keeper,
        finder,
        auditor,
        run_sig,
        one_sig,
        two_sig,
        push_sig,
        carry_sig,
        made_sig,
        repeated_sig,
        compares_sig,
        builtin_sig,
        function_sig,
        at_key_sig,
        room_sig,
        item_sig,
        flat_sig,
        settles_sig,
        append_sig,
        put_over_sig,
        plain_sig,
        goes_sig,
        picture: Picture {
            regs: vec![Reg::DEAD; count],
            maps: Vec::new(),
            lists: Vec::new(),
            plain: Vec::new(),
            walks: Vec::new(),
            items: Vec::new(),
            fields: Vec::new(),
            keys: Vec::new(),
            ups: Vec::new(),
            read_out: Vec::new(),
            numbers: Vec::new(),
            sums: Vec::new(),
            unheld: Vec::new(),
            unwritten: Vec::new(),
            truths: Vec::new(),
            bytes: Vec::new(),
            inside: Vec::new(),
            most: None,
            ahead: 0,
            is_over: false,
            innermost: false,
        },
        from: 0,
        here: 0,
        ways: BTreeMap::new(),
        heads: BTreeMap::new(),
        exits: Vec::new(),
        waiting: BTreeSet::new(),
        tails: BTreeMap::new(),
        stop: b.declare_var(types::I64),
        filled: false,
        leaves: false,
        unseen: false,
        asides: BTreeMap::new(),
        seconds: BTreeMap::new(),
        is_aside: false,
        lost: flow::lost(g.code, &g.plan.leaders, g.flow),
        everywhere: BTreeMap::new(),
        constants: BTreeMap::new(),
        others: BTreeMap::new(),
        texts: BTreeMap::new(),
        read: BTreeMap::new(),
        letters: BTreeMap::new(),
        lengths: BTreeMap::new(),
        vars: BTreeMap::new(),
        unasked: BTreeMap::new(),
        answers: BTreeMap::new(),
        made: BTreeSet::new(),
        keys_of: Vec::new(),
        known_keys: BTreeMap::new(),
        ever,
        written: BTreeSet::new(),
        shapes: BTreeMap::new(),
        due: g.due.get_or_init(|| due(g)),
        broken: None,
        own_cells: BTreeMap::new(),
        growing: growing(g, &loops),
        passed: None,
        loops,
        seen: Seen::default(),
        again_heads: BTreeMap::new(),
        again: Vec::new(),
        met_wholes: BTreeMap::new(),
        is_general: false,
        turning: None,
        again_ways: BTreeMap::new(),
        paid: BTreeMap::new(),
        seldom: Vec::new(),
    };
    let writes = g.code.iter().flatten().filter(|d| d.op == Op::SETFIELD);
    let written: BTreeSet<u32> = writes.map(|d| w.name(d.b_u)).collect();
    w.written = written;
    let made = w.whole_body(b, params, rows);
    seen.left.append(&mut w.seen.left);
    seen.bets.append(&mut w.seen.bets);
    seen.wholes.append(&mut w.seen.wholes);
    made
}

impl Walk<'_> {
    fn whole_body(&mut self, b: &mut Builder, params: &[Value], rows: Value) -> Made<()> {
        self.make_constants(b);
        self.begin_with_no_cell(b);
        self.begin_with_no_whole_one(b);
        self.read_shapes(b)?;
        self.read_texts(b)?;
        // Whoever comes in may go past a question at once, to a block that wants steps brought.
        let leaders = self.leaders();
        self.pays(&leaders);
        self.enter(b, params, rows)?;
        self.blocks(b, &leaders)?;
        // The first walk has seen something, so there's another one. Nobody needs the ways out
        // of this one then.
        let is_first = self.g.seen.is_some_and(Seen::is_nothing);
        if is_first && !self.seen.is_nothing() {
            return Err(ANOTHER_WALK.to_string());
        }
        self.leave_at_last(b);
        self.broken.take().map_or(Ok(()), Err)
    }
}

/// The register with the function that is about to run in the place of its call, where `d` only
/// makes a register null for it. A way out from there leads back to the call, and the bytecode
/// finds the function in that register. Nobody in place needs it any more: the question in front
/// was the last to read it.
fn about_to_be_called(g: &Given<'_>, one: &Spliced, d: &DecodedInstr) -> Option<u32> {
    let makes_null = |d: &&DecodedInstr| d.op == Op::LOADNULL && one.at(d.pc).added;
    let before = g.code.get(..d.pc as usize).filter(|_| makes_null(&d))?;
    let asks = before.iter().rev().flatten().find(|d| !makes_null(d))?;
    one.asks_for(asks.pc).map(|_| asks.a)
}

/// The registers that a frame of a call in place wants something of, though no
/// instruction reads it, each with the pcs where that is: what the call was lent, and
/// the function itself that is called, in the register below its first.
#[derive(Default)]
pub(super) struct Due {
    /// How many words a pc has: a bit for each register.
    words: usize,
    bits: Vec<u64>,
}

impl Due {
    fn at(&self, pc: u32, r: u32) -> usize {
        pc as usize * self.words + r as usize / 64
    }

    fn has(&self, pc: u32, r: u32) -> bool {
        let word = self.bits.get(self.at(pc, r));
        (r as usize) < self.words * 64 && word.is_some_and(|word| word >> (r % 64) & 1 != 0)
    }

    /// Whether it wasn't there.
    fn put(&mut self, pc: u32, r: u32) -> bool {
        let is_new = !self.has(pc, r);
        let at = self.at(pc, r);
        self.bits[at] |= 1 << (r % 64);
        is_new
    }
}

/// What is due in the function that is walked.
fn due(g: &Given<'_>) -> Due {
    let Some(one) = g.one else {
        return Due::default();
    };
    let mut open: Vec<(u32, u32)> = Vec::new();
    for d in g.code.iter().flatten() {
        let lent = || one.due(d.pc).iter().chain(one.framed(d.pc));
        open.extend(lent().map(|lent| (d.pc, lent.from)));
        // What a builtin reads that has the rest of a walk.
        open.extend(one.wants(d.pc).iter().map(|r| (d.pc, *r)));
        // Whoever runs the instruction instead reads them.
        open.extend(one.read(d.pc).iter().map(|lent| (d.pc, lent.from)));
        let functions = one.functions_around(d.pc);
        let functions = functions.chain(about_to_be_called(g, one, d));
        let there = functions.filter(|r| lent().all(|lent| lent.to != *r));
        open.extend(there.map(|r| (d.pc, r)));
    }
    let most = open.iter().map(|(_, r)| *r).max().unwrap_or(0);
    let words = most as usize / 64 + 1;
    let mut all = Due {
        words,
        bits: vec![0; words * g.code.len()],
    };
    open.retain(|(pc, r)| all.put(*pc, *r));
    // Each has to be there from where it is written on.
    let mut from: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for (pc, ways) in &g.flow.succs {
        for to in ways {
            from.entry(*to).or_default().push(*pc);
        }
    }
    while let Some((pc, r)) = open.pop() {
        for before in from.get(&pc).into_iter().flatten() {
            let Some(d) = g.code.get(*before as usize).and_then(Option::as_ref) else {
                continue;
            };
            let its = typed::writes(d);
            let is_written =
                its.regs.iter().any(|(w, _)| *w == r) || its.above.is_some_and(|above| r >= above);
            if !is_written && !g.live.before(*before, r) && all.put(*before, r) {
                open.push((*before, r));
            }
        }
    }
    all
}

/// The registers that something is added to in a loop, by an instruction that a text would be
/// made longer by, each with every loop that has one.
fn growing(g: &Given<'_>, loops: &[(u32, u32)]) -> Vec<(u32, (u32, u32))> {
    let is = |d: &&DecodedInstr| matches!(d.op, Op::ADD | Op::ADDK) && d.a == d.b_u;
    let sums = || g.code.iter().flatten().filter(is);
    let mut all = Vec::new();
    for (start, end) in loops {
        for sum in sums().filter(|d| (*start..*end).contains(&d.pc)) {
            let one = (sum.a, (*start, *end));
            if !all.contains(&one) {
                all.push(one);
            }
        }
    }
    all
}

/// The kinds of what the instruction `d` leaves in register `r`.
fn written_by(g: &Given<'_>, d: &DecodedInstr, r: u32) -> Kinds {
    match d.op {
        Op::FORPREP | Op::FORLOOP => Kinds::INT,
        // What a builtin hands its function is taken as it comes.
        Op::ITERNEXT if r == d.a + 3 && g.is_sealed(d.pc) => Kinds::ANY,
        Op::ITERNEXT if r == d.a + 3 => g.leaves(d.pc),
        Op::ITERPREP if r == d.a + 1 => Kinds::LIST,
        Op::ITERPREP | Op::ITERNEXT if r == d.a + 2 => Kinds::INT,
        Op::ITERNEXT | Op::ITERPREP => Kinds::ANY,
        _ if r == d.a => g.leaves(d.pc),
        _ => Kinds::ANY,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cig_native::profile::{Bucket, Function, Profile, Seen, Site};
    use cig_native::tagset::Lists;

    /// Whoever reads a register next is looked up. It's the one that a look through the code
    /// finds, from each instruction on and for each register.
    #[test]
    fn who_reads_a_register_next_is_who_the_code_has_next() {
        let script = "stick xs = [3, 1.5, 2]\nroll text = \"\"\nroll sum = 0\nfor i in 0..xs.len() {\n  stick x = xs[i]\n  if x > 2 { sum = sum + x * x } else { text = text + \"${x}\" }\n  xs.push(sum - i)\n  roll n = i\n  while n > 0 { n = n - 1 }\n}\nexhale sum, text, xs.pop()\n";
        let program = cigscript::syntax::parse(script).expect("parses");
        let bytes = cigscript::lower::module_bytes(&program, "t.cig").expect("lowers");
        let module = cigscript::cig_bytecode::parse_module(&bytes).expect("a module");
        let f = &module.main;
        let (_, code) = decode_table(&f.instrs).expect("decodes");
        // Each operation and each method has a record, with other kinds from one to the next.
        let kinds = [TagSet::INT, TagSet::FLOAT, TagSet::STR, TagSet::LIST];
        let kind = |n: u32| kinds[n as usize % kinds.len()];
        let sites = code.iter().flatten().filter_map(|d| {
            let seen = match crate::guess::operand_registers(d) {
                (None, None) if matches!(d.op, Op::CALLM | Op::CALLM_L) => Seen::Method {
                    receiver: kind(d.pc),
                    lists: Lists::NONE,
                },
                (None, None) => return None,
                _ => Seen::Operands {
                    left: kind(d.pc),
                    right: kind(d.pc / 2),
                    lists: Lists::NONE,
                },
            };
            Some(Site { pc: d.pc, seen })
        });
        let profile = Profile {
            functions: vec![Function {
                sites: sites.collect(),
                ..Function::new(0, Bucket::Reached)
            }],
            ..Profile::new([0; 32], 0, 0, 0)
        };
        let sites = crate::guess::Records::of(Some(&profile)).sites(0);
        let next = Next::of(f, &code, &sites);
        let by_the_code = |pc: u32, r: u32| {
            for d in code.iter().skip(pc as usize).flatten() {
                let seen = seen_by(f, &sites, d);
                if let Some((_, kinds)) = seen.iter().find(|(of, _)| *of == r) {
                    return *kinds;
                }
                if typed::writes(d).regs.iter().any(|(of, _)| *of == r) {
                    break;
                }
            }
            Kinds::default()
        };
        let (mut read, mut unread) = (0, 0);
        for pc in 0..code.len() as u32 {
            for r in 0..f.reg_count {
                let kinds = by_the_code(pc, r);
                assert_eq!(next.reader(pc, r), kinds, "R{r} from {pc}");
                match kinds == Kinds::default() {
                    true => unread += 1,
                    false => read += 1,
                }
            }
        }
        assert!(read > 100 && unread > 100, "{read} and {unread}");
    }
}
