// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Where a function's machine code runs, and where the interpreter does
//! (decision 0008).
//!
//! Any instruction can be the interpreter's: a body is always right. So
//! what is machine code is a question of time alone, and this module
//! answers it before anything is emitted. Each instruction gets one of
//! three answers ([`How`]):
//!
//! - **native:** its inline form runs;
//! - **a stretch:** machine code calls the interpreter for a run of
//!   instructions and goes on after it;
//! - **a leave:** the body returns, and the VM's own loop runs the
//!   bytecode from there until it reaches a resume point.
//!
//! ## What is weighed
//!
//! Machine code is faster than the interpreter for one instruction by a
//! couple of nanoseconds. Going from one to the other costs several
//! times that: a stretch is a call into the runtime, and leaving a body
//! and entering it again is two trips through the VM's loop. So a loop
//! that reads a list, calls a function and adds two numbers is faster
//! left to the interpreter whole, and a loop of arithmetic is faster
//! native whole. [`COSTS`] has the figures; they are measurements of
//! one machine rounded to what matters, and only their proportions
//! decide anything.
//!
//! An inline form whose operands' types are proven ([`Class::Sure`])
//! is always taken. One that tests its operands when it runs
//! ([`Class::Guess`]) is taken as often as the estimate beside it says,
//! and each time it is not, the interpreter runs the instruction through
//! a call. A guess next to instructions the interpreter runs anyway
//! joins their stretch, where a failure costs nothing.
//!
//! In a body compiled from a profile a register can be **held on a
//! guess** (decision 0010): its type is the one every site that reads
//! it saw, compared once where its value comes from. The plan weighs
//! such a body as it will run. An instruction on held registers is
//! classed from the guessed types, so it is the proven form at the
//! proven form's figure; each result held on a guess from the next pc
//! on costs its guard, and a leave as often as a held guess is taken
//! to fail ([`guarded_cost`]). A site whose record has more than one
//! tag holds nothing and is weighed as with no profile. So a profile
//! can change which loops are machine code, and with no profile, or
//! with [`Rule::Every`], nothing here changes. One kind of nest a
//! profile does not move: one that holds a loop left to the
//! interpreter ([`loops`]).
//!
//! A profile also says where an estimate is wrong for certain. A site
//! whose record names operands its inline form never covers (two
//! strings at a comparison or a `+`, two lists at a `+`, a map by a
//! string, a map's method) is **told** ([`Told`]): it is weighed at
//! what such a site measures, left to the VM and as machine code that
//! asks the runtime at every turn, and a loop that would run slower
//! than its bytecode is left. The site's code is what it is with no
//! profile; only who runs it can change.
//!
//! The estimates lean towards the guess holding, because the runtime
//! bounds what it costs when it does not: a body whose guesses keep
//! failing is no longer entered there, and the bytecode has the loop
//! back within microseconds. So a loop is planned for the values its
//! instructions usually see, and a loop that sees others runs as it
//! would have with no body.
//!
//! ## How it is decided
//!
//! Loop by loop, innermost first ([`Rule::Loops`]). A loop's own
//! instructions, in the order they are written, are a ring: each takes
//! one of the three answers, and the answers that cost least a turn are
//! found exactly (three states an instruction, the loop closed on
//! itself). A loop inside it is one item of the ring: native when its
//! own answer starts native, otherwise the interpreter's. "Everything
//! is the interpreter's" is always one of the candidates, and it costs
//! what the bytecode costs: a loop's plan is never worse than that by
//! its own figures. It has to be better to be taken: a plan that only
//! costs the same leaves everything to the interpreter (see
//! [`cheapest`]).
//!
//! Then the function's own code, outside every loop, in the same way:
//! a line of items from the call to the return, with the loops as
//! items, entered from the interpreter and left to it. A function is
//! called any number of times, so its straight code is weighed as a
//! loop's is; the top level runs once, and only its loops are.
//!
//! ## What the interpreter does not run
//!
//! "What the bytecode costs" is what the VM's fast loop does with it,
//! and that is not one instruction a word. **The `nop`s after an index
//! instruction** carry its parts' positions: the interpreter goes on
//! past them and machine code emits nothing for them. They are no item
//! of a ring or a line, and whoever runs the instruction has them.
//! Counted as work (an interpreter's instruction each) they tipped a
//! loop that writes a map by a string towards machine code, and it ran
//! slower than its bytecode (cig-compile#117).
//!
//! **The second of two `steps` in a row** is the other. The VM's fast
//! loop counts such a pair in one instruction (a loop's first statement
//! makes one every turn), but only where the function has no body: a
//! function that keeps one is read an instruction at a time between
//! its resume points. So a function is weighed as the VM will run it,
//! twice at most ([`loops`]). First as the function with no body: the
//! second of a pair ([`second_steps`]) weighs nothing left to the VM
//! and an instruction as machine code. If nothing comes out native,
//! that is the plan, and the function has no body. If anything does,
//! the function keeps a body, and it is weighed again with every
//! `steps` an instruction, which is what the loops left beside the
//! body then cost.
//!
//! **A function that makes a cell for a captured variable** (it has a
//! `cellnew`) runs on the fast loop too, pairs and all. The loop stops at
//! each instruction that names a register with a cell, and the VM's
//! general path runs that one at a few times the price. The bytecode's
//! side is weighed without the difference, so what it costs is a loop
//! that would only just have paid and is left to the VM: machine code
//! not made, never machine code that loses to its bytecode.
//!
//! The pair was weighed as two everywhere until the figures were fit
//! again (cig-compile#117). Weighed as one with the figures as they
//! were, small loops of inline forms (one add on a value of unknown
//! type, one list read) lost their machine code and ran 1.9 to 2.9
//! times the instructions: a loop's machine code was charged a tenth
//! of an entry and a leave every turn, and the pair weighed twice had
//! been offsetting that. So the pair, [`Costs::turns`], `quick` and
//! `quick_call` moved together; [`COSTS`] says what holds each where
//! it is.
//!
//! ## Calls
//!
//! A `call` is the VM's instruction: it makes the frame. It is either
//! left to the VM's own loop (the body returns at it, and is entered
//! again after it), or **carried**: it is part of a stretch, and the
//! runtime's `run` makes the call and runs the callee to its return
//! under the body, entering the callee's own body where it has one.
//! Carrying costs the stretch and a little more; leaving costs the
//! body's way out and its way in again.
//!
//! A `callf` (a call of a function the instruction names by its index)
//! is left or carried the same way. Carried, it measures no more than
//! the stretch it is in ([`Costs::carry_index`]).
//!
//! A `callf` of a small function can be written in the call's place
//! ([`crate::calls`], [`crate::splice`]): it is machine code as any inline form
//! is, at the price of the instructions it runs there, and what the VM pays for
//! making the call ([`Costs::call`]) is saved.
//!
//! **A body enters another one by itself** ([`Class::Called`], decision 0026),
//! for a third of what the call costs the VM, whose own way into a body and out
//! of it is dearer than either ([`Costs::inside`]). So whether a function is
//! worth machine code rests on who calls it, and whether a call is on whether
//! the function called has any. [`crate::together`] settles the two for a whole
//! module, and tells a plan which of its calls go to machine code and how many
//! of its own calls the VM makes ([`Asked::by_vm`]).
//!
//! **A loop that a stretch holds** runs all of its turns there, where an
//! instruction is slower than in the VM's own loop and a call much slower
//! ([`held`]). It is most often left, and the body with it.
//!
//! **What only an error leads to** is in no ring. A handler runs in none of the
//! turns that raise nothing, and in the others the interpreter unwinds to it: machine
//! code there begins with a way in and ends with one out. So it is weighed by
//! itself ([`settle_aside`]), and a handler that does little is the interpreter's. A
//! loop inside a handler has a ring as any other does.
//!
//! **A loop that only an error leads round** is the interpreter's ([`settle`]). Each
//! turn ends in a `throw`, or in a call of a function that only raises, and the next
//! one begins behind a handler. As machine code it would be left and entered in each
//! turn, which costs more than any form saves. (That a turn raises each time shows in
//! the code only there. An index that is always past the end does so as well, and only
//! a run can tell.)
//!
//! With [`Rule::Every`] nothing is weighed: every instruction that has
//! an inline form is native, the rest are stretches, and every resume
//! point the bytecode has is one. It is the rule the tests build with,
//! so that every form and every way in runs.
//!
//! ## Typed entries
//!
//! A typed entry ([`crate::qualify`]) is weighed here too, by two
//! figures ([`entry_pays`]): what the VM's side of a call into one
//! costs beyond the call interpreted, and what the entry saves for
//! each instruction the call runs ([`run_of`]). A function too short
//! to pay, that nothing compiled calls, gets none; and a function
//! whose every call goes to its entry gets no body.
//!
//! ## Resume points
//!
//! Where the VM enters the body: each native instruction the
//! interpreter can arrive at. That is one that follows an instruction
//! which is not native (the instruction after a call among them), a
//! handler's entry, and pc 0.

use std::collections::{BTreeMap, BTreeSet};

use cig_native::Rule;
use cigscript::cig_bytecode::instr::DecodedInstr;
use cigscript::cig_bytecode::module::RESERVED_U32;
use cigscript::cig_bytecode::opcode::Op;

use crate::flow::{self, Flow};

/// What machine code can do with one instruction.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Class {
    /// An inline form the instruction's proven types cover.
    Sure,
    /// An inline form that tests its operands when it runs. The number
    /// is how often it is taken to cover them, in a hundred: an
    /// estimate.
    Guess(u8),
    /// An inline read or write of a list's element. It tests its
    /// operands as a guess does (the number is how often it is taken to
    /// cover them), and it needs the list's elements in view: the
    /// runtime says where they lie, and that holds until machine code
    /// next calls the runtime.
    Index(u8),
    /// `xs.push(v)`: machine code asks the runtime's own function for
    /// it, which costs less than the interpreter's method call. The
    /// list may move, so no list is in view after it.
    Push,
    /// A builtin or a method that machine code has the answer to: a length
    /// ([`crate::body::length_of`]), or what one does with numbers
    /// ([`crate::numbers`]). It moves nothing. The runtime is asked where the
    /// value is another one, and that is no guess that failed.
    Answer,
    /// A builtin or a method that is given its arguments and nothing else ([`crate::alone`]):
    /// machine code calls it with no frame. `moves` where it may add to the list or the map that
    /// it's called on, or take from it.
    Alone { moves: bool },
    /// An inline read or write of a map's field. It tests what it finds
    /// as a guess does (the number is how often it is taken to find a
    /// number in a map of the shape the site last saw), and it needs
    /// the map's values in view, as an index form needs a list's.
    Field(u8),
    /// No inline form, but one instruction the runtime runs where the
    /// frame stands, without its loop (`quick`): an upvalue read, a
    /// string loaded or built, a builtin called. `direct` when the
    /// runtime has a path of its own for the kind (an upvalue, a
    /// constant), which costs little more than the instruction;
    /// `moves` when it may add to a list or a map or take from one, so
    /// nothing is in view after it.
    Quick { moves: bool, direct: bool },
    /// A list or a map that machine code makes by itself out of so many values: the
    /// runtime gives an empty block, and they are put where they lie. It moves nothing.
    Made(u8),
    /// `[x].repeat(n)`: the runtime makes the list of one longer where it lies, and the
    /// interpreter makes a second one.
    Repeated,
    /// No inline form: the interpreter's.
    Interp,
    /// No instruction at all, whoever has the frame there: a `try` is opened or
    /// closed that nobody keeps a record of ([`Flow::is_nothing`]).
    Nothing,
    /// `call`: the VM's own instruction makes the frame, in the VM's
    /// loop with the body left, or under the body in a stretch.
    Call,
    /// `callf`: a call as [`Class::Call`] is, of the function the
    /// instruction names by its index. Carried, the runtime makes it
    /// from the instruction alone, with no function value to read and
    /// take apart: it has a figure of its own ([`Costs::carry_index`]).
    CallIndex,
    /// A call of a function that begins in its own machine code, which this
    /// enters by itself ([`crate::body::Entered`]). Left to the VM or carried,
    /// the VM makes its way into that body.
    Called(By),
    /// `call` of a function that nobody knows to begin in machine code. This
    /// makes the call by itself all the same: it looks whether there is any to
    /// enter, and has the runtime make the call where there is none.
    Tried,
    /// `callf` of a function with a typed entry that takes just what the
    /// arguments are ([`crate::entries`]): machine code calls that. Left to the
    /// VM or carried, the VM does.
    Entry,
    /// `callf` of a small function, written in the call's place
    /// ([`crate::calls`]): the instructions it runs there. Left to the VM or
    /// carried, it is the call it was.
    Small(u32),
    /// `callf` of any other function that can be written in the call's place
    /// ([`crate::splice`]): what its instructions weigh there. Left to the VM
    /// or carried, it is the call it was.
    Placed(Weight),
    /// `ret`, `tailcall` and `throw`: the frame ends.
    Exit,
    /// An instruction with an inline form, at a site where a profile
    /// says the operands are ones that form does not cover ([`Told`]):
    /// machine code would test them, fail, and call the runtime at
    /// every turn. It has the figures of what it is told to be
    /// ([`Costs::told`]), not an estimate.
    Told(Told),
}

/// What a call has its function from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum By {
    /// The instruction names it (`callf`).
    Index,
    /// A register holds it (`call`).
    Value,
    /// A map has it under a name ([`crate::methods`]).
    Method,
}

impl Class {
    /// A call of a function that turned out to have no machine code to begin
    /// in, or none that anybody knows of. Whatever is no such call is what it
    /// was.
    pub(crate) fn shut(self) -> Class {
        match self {
            Class::Called(By::Value) => Class::Tried,
            // The runtime finds the function as well, and makes no shorter work of
            // it for having been asked by machine code.
            Class::Called(By::Method) => Class::Call,
            other => other.made_by_the_vm(),
        }
    }

    /// A call as the VM's own, as any other. Whatever is no call that machine
    /// code would make is what it was.
    pub(crate) fn made_by_the_vm(self) -> Class {
        match self {
            Class::Called(By::Index) => Class::CallIndex,
            Class::Called(By::Value | By::Method) => Class::Call,
            other => other,
        }
    }

    /// The interpreter runs the instruction whatever its operands are, called
    /// from machine code or with the body left.
    pub(crate) fn is_left(&self) -> bool {
        let told = matches!(self, Class::Told(Told::ListAdd));
        told || matches!(self, Class::Interp | Class::Call | Class::CallIndex)
    }
}

/// What a call of a function costs, its instructions written in its place and
/// on the interpreter.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Weight {
    native: u32,
    interp: u32,
    /// Nothing in it moves a list or a map, or is the interpreter's: what is
    /// in view before it is in view after it.
    quiet: bool,
}

impl Weight {
    /// Of a function whose instructions are of `classes`, one after the other,
    /// each with how often a call runs it ([`shares`]). As machine code each is
    /// what it is in a body, one the interpreter runs a stretch of its own, and
    /// what it indexes comes into view once until something moves it.
    pub(crate) fn of(classes: impl Iterator<Item = (Class, u32)>) -> Weight {
        let c = &COSTS;
        // In [`WHOLE`]ths until all of it is summed.
        let mut all = Weight {
            native: 0,
            interp: c.call * WHOLE,
            quiet: true,
        };
        let mut viewed = false;
        for (class, share) in classes {
            let item = Item::Own(0, class);
            // A return moves the result.
            if class == Class::Exit {
                all.native = all.native.saturating_add(c.native * share);
                continue;
            }
            all.interp = all
                .interp
                .saturating_add(item_cost(&item, LEAVE, c).saturating_mul(share));
            let in_view = item_cost(&item, VIEWED, c);
            let cost = match (takes_view(&item), viewed) {
                (true, false) => c.view.saturating_add(in_view),
                (true, true) => in_view,
                (false, _) => item_cost(&item, NATIVE, c).min(in_view),
            };
            viewed = (viewed || takes_view(&item)) && in_view < NEVER;
            all.quiet &= in_view < NEVER;
            let cost = match cost < NEVER {
                true => cost,
                false => c.stretch + item_cost(&item, STRETCH, c),
            };
            all.native = all.native.saturating_add(cost.saturating_mul(share));
        }
        all.native /= WHOLE;
        all.interp /= WHOLE;
        all
    }

    /// Of a builtin that calls a function of this weight for one item of a list after another.
    /// Nobody knows how long the list is, and most are short: it's taken for one of four items.
    /// The runtime takes some 500 for it before the first call and behind the last, and 25 for
    /// each beside the function's own instructions; and here the list that is made takes most.
    pub(crate) fn walked(self) -> Weight {
        const ITEMS: u32 = 4;
        let c = &COSTS;
        let own = self.interp.saturating_sub(c.call);
        Weight {
            native: 150 + ITEMS * self.native.saturating_add(8),
            interp: 500 + ITEMS * own.saturating_add(25),
            quiet: false,
        }
    }

    /// Of a function of the script's that calls one of the weight `its`, which it's handed, for
    /// each turn of a loop: that's as many as a builtin's walk is taken for.
    pub(crate) fn handed(self, its: Weight) -> Weight {
        const ITEMS: u32 = 4;
        let of = |own: u32, its: u32| own.saturating_add(ITEMS.saturating_mul(its));
        Weight {
            native: of(self.native, its.native),
            interp: of(self.interp, its.interp),
            quiet: false,
        }
    }

    /// Of a call that goes to one of several functions, `of` each: the mean,
    /// since nobody counted how often each is called, and a question in front
    /// of each. `None` of none.
    pub(crate) fn of_one_of<'a>(of: impl Iterator<Item = &'a Weight>) -> Option<Weight> {
        let of: Vec<Weight> = of.copied().collect();
        let n = u32::try_from(of.len()).ok().filter(|n| *n > 0)?;
        let mean = |cost: fn(&Weight) -> u32| {
            let sum = of.iter().fold(0u32, |sum, w| sum.saturating_add(cost(w)));
            sum / n
        };
        Some(Weight {
            native: mean(|w| w.native).saturating_add(n * COSTS.native),
            interp: mean(|w| w.interp),
            quiet: of.iter().all(|w| w.quiet),
        })
    }
}

/// What a profile says a site's operands are, where the instruction's
/// inline form covers none of them: the record's sets hold exactly
/// one tag each, and it is this one. Each is a form of its own in
/// [`Costs::told`]. With no profile no site is told anything, and a
/// record of two tags tells nothing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Told {
    /// `==` or `!=` on two strings: the inline form's test fails and
    /// the interpreter runs the instruction through `again`.
    StrEq,
    /// `<` or `<=` on two strings: one question to the runtime (`compares`),
    /// which runs no instruction, so nothing is written home for it.
    StrOrd,
    /// The same beside a string of a single byte that stands in the program:
    /// a comparison of two numbers, which nobody is asked.
    StrByte,
    /// `+` on two strings: the runtime runs it where the frame stands
    /// (`quick`).
    StrAdd,
    /// `s = s + "text"`, a short one of the program's: a string is made longer where it
    /// lies, but for the few times that its block has no room. Of any other sum nobody
    /// knows how long it gets.
    StrGrow,
    /// `+` on two lists: `quick` declines it, then `again`.
    ListAdd,
    /// A map read by a string, `m[k]`: the index form meets no list,
    /// then `quick`.
    KeyGet,
    /// A map written by a string, `m[k] = v`: the same.
    KeySet,
    /// A method of a map: `quick`, on its second tier.
    MapMethod,
}

impl Told {
    /// Every form, in the order of [`Costs::told`].
    #[cfg(test)]
    pub(crate) const ALL: [Told; 9] = [
        Told::StrEq,
        Told::StrOrd,
        Told::StrByte,
        Told::StrAdd,
        Told::StrGrow,
        Told::ListAdd,
        Told::KeyGet,
        Told::KeySet,
        Told::MapMethod,
    ];

    /// What the sum `d` of a string and `text` is, which stands in the program.
    pub(crate) fn sum(d: &DecodedInstr, text: &str) -> Told {
        match d.a == d.b_u && text.len() < 16 {
            true => Told::StrGrow,
            false => Told::StrAdd,
        }
    }

    /// What `<` and `<=` are beside `text`, which stands in the program.
    pub(crate) fn order(text: &str) -> Told {
        match text.len() {
            1 => Told::StrByte,
            _ => Told::StrOrd,
        }
    }

    /// The runtime may add to a list or a map or take from one when it
    /// runs the instruction, so nothing is in view after it.
    fn moves(self) -> bool {
        matches!(self, Told::KeySet | Told::MapMethod)
    }
}

/// One told form's figures ([`Costs::told`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Site {
    /// The instruction left to the VM: the interpreter's own work.
    pub left: u32,
    /// The instruction as machine code: the inline test that fails,
    /// the call of the runtime (`quick`, or `again` where `quick` has
    /// no answer), and the interpreter's work under it.
    pub native: u32,
}

/// What it costs to make a list or a map ([`Costs::made`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Making {
    /// One with nothing in it.
    pub empty: u32,
    /// One with something in it, beside what is in it.
    pub one: u32,
    /// Each value in it.
    pub value: u32,
}

impl Making {
    /// One with `values` in it.
    fn of(self, values: u8) -> u32 {
        match values {
            0 => self.empty,
            n => self.one + self.value * u32::from(n),
        }
    }
}

/// Who runs an instruction.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum How {
    /// Machine code.
    Native,
    /// The interpreter, called from machine code that goes on after it.
    Stretch,
    /// The interpreter, with the body left.
    Leave,
}

/// What the plan weighs, in tenths of a nanosecond.
pub(crate) struct Costs {
    /// One instruction as machine code.
    pub native: u32,
    /// One instruction in the interpreter.
    pub interp: u32,
    /// Machine code calls the interpreter and goes on after it.
    pub stretch: u32,
    /// Machine code leaves its body.
    pub out: u32,
    /// The same at the function's return.
    pub end: u32,
    /// The VM enters a body.
    pub enter: u32,
    /// Machine code asks the runtime where a list's elements lie.
    pub view: u32,
    /// A list's element read or written as machine code, and by the
    /// interpreter: it borrows the list, checks the index and copies
    /// the value, which is more than its plain instructions do.
    pub index_native: u32,
    pub index_interp: u32,
    /// A `push` through the runtime's own function, and as the
    /// interpreter's method call.
    pub push_native: u32,
    pub push_interp: u32,
    /// The answer of a builtin or a method in machine code, and by the
    /// interpreter's call of it.
    pub answer_native: u32,
    pub answer_interp: u32,
    /// A builtin called with no frame, beyond what it does itself, and by the interpreter
    /// ([`Class::Alone`]).
    pub alone: u32,
    pub alone_interp: u32,
    /// A map's field read or written as machine code (the shape
    /// compared, the value copied), and by the interpreter.
    pub field_native: u32,
    pub field_interp: u32,
    /// One instruction run by the runtime where the frame stands,
    /// beyond what the interpreter takes to run it: what machine code
    /// holds is written to the frame, and the runtime is called. Less
    /// for a kind the runtime has a path of its own for than for one
    /// that goes through its fast path's function.
    pub quick: u32,
    pub quick_call: u32,
    /// A list or a map made by machine code, and by the interpreter ([`Class::Made`]):
    /// what an empty one costs, what one with something in it costs beside its values,
    /// and each value.
    pub made: Making,
    pub made_interp: Making,
    /// `[x].repeat(n)` in machine code, and by the interpreter's call of the method.
    pub repeated: u32,
    pub repeated_interp: u32,
    /// The VM enters a body at its function's first instruction, on
    /// the frame a call has just made: nothing is held in a machine
    /// register there, so nothing is read back from the frame.
    pub begin: u32,
    /// The function does not begin in machine code, and machine code calls it: what
    /// the runtime's call costs more than one of a body, a call of the function.
    /// Of a line only ([`line`]).
    pub stays: u32,
    /// A call carried through in a stretch, beyond the stretch itself:
    /// the runtime's loop is started once more under the body.
    pub carry: u32,
    /// The same for a `callf`, which names its callee by its index.
    pub carry_index: u32,
    /// A call by index and its return in the interpreter: what one costs
    /// beyond the callee's other instructions.
    pub call: u32,
    /// The same of one that machine code makes by itself.
    pub called: u32,
    /// The same of a typed entry that machine code calls.
    pub typed: u32,
    /// What a call costs that machine code makes of a function on the
    /// bytecode, beyond the same call made by the VM.
    pub tried: u32,
    /// A call of a function that has a body and does not begin in it, beyond
    /// a call of one with none: its frame is the loop's that enters bodies.
    pub beside: u32,
    /// A call of a function that begins in its body, made by the VM's loop with no
    /// frame ([`Asked::bare`]), beyond one of a function on the bytecode.
    pub inside: u32,
    /// How much of a failed guess's call is counted, in a hundred. A
    /// guess that fails at the rate beside it costs that share of a
    /// stretch each time; one that keeps failing is given up by the
    /// runtime and costs nothing more, so over a run a guess costs less
    /// than its rate says.
    pub guess: u32,
    /// How much more an instruction costs the interpreter in a loop that a
    /// stretch holds than in the VM's own, in a hundred ([`held`]).
    pub slower: u32,
    /// What a call costs more there, with what the function does.
    pub held_call: u32,
    /// How many turns a loop is taken to make each time it is reached:
    /// what entering and leaving it are spread over.
    pub turns: u32,
    /// The guard of a result held on a guess from a profile (decision
    /// 0010): its tag compared where the instruction left it in the
    /// frame, and the value loaded into its machine register.
    pub guard: u32,
    /// A guess's leave: the body is left at the guard that failed, the
    /// interpreter runs the rest of the loop's turn, and the body is
    /// entered again at the loop's first pc.
    pub leave: u32,
    /// How often a register held on a guess from a profile is taken to
    /// be of its type where it is guarded, in ten thousand. Not a
    /// measurement of guards: [`COSTS`] says where the figure is from.
    pub held: u32,
    /// What a site costs where a profile says its operands are ones no
    /// inline form covers, by [`Told`]'s order: left to the VM, and as
    /// machine code that asks the runtime at every turn.
    pub told: [Site; 9],
    /// A call from the VM's loop into a typed entry, beyond what the
    /// call costs interpreted: the VM finds the entry's row, reads the
    /// arguments and writes the result ([`entry_pays`]).
    pub entry: u32,
    /// What a typed entry saves for each bytecode instruction of its
    /// function that one call runs.
    pub entry_instr: u32,
}

impl Costs {
    /// The figures of the told form `t`.
    pub(crate) fn site(&self, t: Told) -> Site {
        self.told[t as usize]
    }
}

/// The figures of one x86-64 laptop, rounded, as the runtime is since machine
/// code makes its own calls (decision 0026).
///
/// What each stands for is measured a statement at a time by the kit in
/// `docs/research/data/plan-costs` (its README, "Measured on 2026-12-27"). A
/// unit is a fifteenth of what the interpreter takes for a plain instruction,
/// which is 2.6 machine instructions. Some need more than a statement:
///
/// - **The ways in and out** are from a loop that calls one function, built with
///   a body for the loop, for the function, for both and for neither. Where a
///   frame of the function is its registers alone, the VM has its body run the
///   call for 25 more than a call on the bytecode costs (`inside`). Any other body
///   it goes into on a frame, and comes out of, for 310 (`begin`, `end`). One left
///   at an instruction and entered again after it takes 523 (`out`, `enter`).
/// - **A call by machine code** takes 64 where the function has a body
///   (`called`), 21 where it is a typed entry (`typed`), and 150 more than the
///   VM's own call where the function is on the bytecode (`tried`).
/// - **`turns` is 20:** what a loop is taken to turn when nobody knows. Going in
///   and coming out are spread over them, and [`crate::often`] goes by the same
///   number for how often a function in a loop is called.
/// - **`slower` and `held_call`** are of a loop left to the interpreter inside a
///   native one. Such a loop ran a fifth slower than in the VM's own, and each
///   call in it took 100 more.
/// - **`quick_call` is 30.** It stands for a text built (43) and a method of a map
///   (18). **`quick` is 12:** nothing the plan meets often is one any more.
/// - **`made` and `repeated`** are of lists and maps of 0 to 32 values in a loop, each
///   gone at the end of its turn (the README, "Measured on 2026-12-29"). A map takes some
///   10 more than a list as machine code and 8 more on the bytecode. `repeated` is of
///   eight times.
/// - **`told`** is of 2026-12-31 (the README, "What a profile tells of a site"), since machine
///   code compares texts and looks for keys by itself. A unit is 2.5 machine instructions there.
/// - **`guard` is 1, `leave` is 330 and `held` is 9,860 in 10,000:** a register
///   held on a guess from a profile (decision 0010). The compare and the load are
///   three machine instructions. A leave is the way out, the rest of the turn in
///   the interpreter, and the way in. `held` is not measured here: it is the share
///   of comparison sites that saw one type in the measurement the caps were set
///   from (cig-script's decision 0003). With it a guard weighs 2, and would with
///   any `held` from 9,822 to 9,910.
/// - **`carry_index` is 0:** a `callf` carried in a stretch of its own costs what a
///   stretch of any one instruction does. The same call through a value costs 40
///   more (`carry`).
/// - **`beside` is 130:** a call of a function whose body it never comes to, whose
///   frame is made and ended by the loop that enters bodies.
pub(crate) const COSTS: Costs = Costs {
    native: 2,
    interp: 15,
    stretch: 123,
    out: 166,
    end: 100,
    enter: 357,
    view: 7,
    index_native: 8,
    index_interp: 27,
    push_native: 11,
    push_interp: 117,
    answer_native: 5,
    answer_interp: 81,
    alone: 25,
    alone_interp: 75,
    field_native: 7,
    field_interp: 18,
    quick: 12,
    quick_call: 30,
    made: Making {
        empty: 90,
        one: 115,
        value: 7,
    },
    made_interp: Making {
        empty: 102,
        one: 152,
        value: 16,
    },
    repeated: 128,
    repeated_interp: 405,
    begin: 210,
    stays: 0,
    carry: 40,
    carry_index: CARRY_INDEX,
    call: 175,
    called: 64,
    typed: 21,
    tried: 150,
    beside: 130,
    inside: 25,
    guess: 40,
    slower: 40,
    held_call: 100,
    turns: 20,
    guard: 1,
    leave: 330,
    held: 9_860,
    told: [
        // StrEq, StrOrd, StrByte, StrAdd, StrGrow, ListAdd, KeyGet, KeySet, MapMethod.
        Site {
            left: 32,
            native: 2,
        },
        Site {
            left: 26,
            native: 2,
        },
        Site {
            left: 37,
            native: 4,
        },
        Site {
            left: 117,
            native: 221,
        },
        Site {
            left: 86,
            native: 20,
        },
        Site {
            left: 231,
            native: 340,
        },
        Site {
            left: 55,
            native: 51,
        },
        Site {
            left: 142,
            native: 53,
        },
        Site {
            left: 110,
            native: 90,
        },
    ],
    entry: 80,
    entry_instr: 13,
};

/// Whether a typed entry pays for a function nothing compiled calls,
/// by the instructions one call of it runs (`run`: a straight
/// function's length, a loop's instructions as many times as a loop is
/// taken to turn, [`Costs::turns`]). The VM's side of a call into an
/// entry costs [`Costs::entry`] more than the call interpreted, and
/// the entry saves [`Costs::entry_instr`] an instruction: measured on
/// 2026-12-22, 309.5 machine instructions less 36.8 an instruction,
/// level at 8.4 instructions. At the line or under it the function is
/// left to its bytecode.
pub(crate) fn entry_pays(run: u32) -> bool {
    COSTS.entry_instr.saturating_mul(run) > COSTS.entry
}

/// The fewest instructions a call has to run for a typed entry to pay
/// ([`entry_pays`]): what a reason names.
pub(crate) fn entry_line() -> u32 {
    COSTS.entry / COSTS.entry_instr.max(1) + 1
}

/// For each instruction whose results are held on a guess from a profile
/// (decision 0010) from the next pc on, how many of them: each is guarded where
/// the instruction is machine code ([`guarded_cost`]).
pub(crate) type Guards = BTreeMap<u32, u32>;

/// [`Costs::carry_index`], named so that the trial builds of the notes
/// can set it alone.
const CARRY_INDEX: u32 = 0;

/// No instruction has a guard.
#[cfg(test)]
static NO_GUARDS: Guards = BTreeMap::new();

/// What a plan is asked for beyond its rule.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Asked {
    /// The function's own code outside its loops is weighed too: for
    /// every function that is called over and over, as far as anybody knows.
    /// The top level runs once. And a large program has hundreds of functions
    /// that do, whose machine code would be read at every start.
    pub straight: bool,
    /// With [`Rule::Every`]: a call is carried in a stretch. Otherwise
    /// every call is left to the VM's own loop, so that both ways of
    /// making a call run in the tests' builds.
    pub carry: bool,
    /// Of [`WHOLE`] calls of the function, how many the VM makes: each of those
    /// goes into its body and comes out of it. Another body does neither
    /// ([`crate::together`]).
    pub by_vm: u32,
    /// A frame of it is its registers alone. So the VM has its body run a call as
    /// another body does, with no frame at all (cig-script's decision 0030).
    pub bare: bool,
}

/// A function's plan.
#[derive(Debug, Clone)]
pub(crate) struct Plan {
    how: BTreeMap<u32, How>,
    /// Where the VM enters the body, ascending. Empty when nothing of
    /// the function is worth machine code.
    pub(crate) resumes: Vec<u32>,
    /// Where the body's blocks start, ascending: the bytecode's own
    /// block starts, every resume point, and every pc whose answer is
    /// not the one before it.
    pub(crate) leaders: Vec<u32>,
    /// The pcs no stretch runs over: where another function's instructions
    /// start ([`crate::splice`]).
    cuts: BTreeSet<u32>,
    end: u32,
    /// What the search weighed, a ring and a line each ([`Ring`]): what
    /// a saving is set against a run's volume from ([`crate::pays`]).
    /// None under a rule that weighs nothing.
    pub(crate) rings: Vec<Ring>,
}

/// One loop's ring, or a function's line, as the search settled it:
/// where it lies and its totals a turn ([`Weighed`]). A line turns
/// once a call.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Ring {
    /// Its first pc, and the pc after its last. A line: 0 and the
    /// function's end.
    pub start: u32,
    pub end: u32,
    /// A function's own code outside its loops.
    pub line: bool,
    /// A loop no other loop is around.
    pub outer: bool,
    /// Its answer starts native: the machine code around it runs into
    /// it, so it has no way in of its own.
    pub runs_in: bool,
    /// What the search weighed of it, a turn.
    pub weighed: Weighed,
}

#[cfg(test)]
impl Plan {
    /// This plan with the instruction at `pc` in a stretch, whatever it was
    /// weighed as: for a test of what reads a plan an instruction at a time.
    pub(crate) fn with_a_stretch_at(mut self, pc: u32) -> Plan {
        self.how.insert(pc, How::Stretch);
        self
    }
}

impl Plan {
    /// Who runs the instruction at `pc`.
    pub(crate) fn how(&self, pc: u32) -> How {
        self.how.get(&pc).copied().unwrap_or(How::Leave)
    }

    /// In a body that holds a guess, the first pc of every loop is a
    /// resume point where that pc is native (decision 0010, section 3):
    /// after a guess's leave the VM runs the bytecode to the next
    /// resume point it reaches, and a loop that is native whole has
    /// none of its own. With it a leave inside a loop hands the
    /// interpreter the rest of the turn it left in, and the body is
    /// entered again at the loop's first pc: its landing compares
    /// every register held there that is read again, so machine code
    /// has the first turn that starts with each of those of its type
    /// (where the value that failed is still in one, the landing
    /// leaves once more). Where a
    /// loop's first pc is not
    /// native, the first native instruction after it already is a
    /// resume point.
    ///
    /// The plan's answers are not weighed again: a turn that stays
    /// native does not pass through the landing.
    ///
    /// Of the loops that are the function's `own`: the VM enters nobody in the middle of
    /// a call in place.
    pub(crate) fn with_loop_resumes(mut self, flow: &Flow, own: impl Fn(u32) -> bool) -> Plan {
        let mut resumes: BTreeSet<u32> = self.resumes.iter().copied().collect();
        let mut leaders: BTreeSet<u32> = self.leaders.iter().copied().collect();
        for head in flow.loop_heads.iter().filter(|head| own(**head)) {
            if self.how(*head) == How::Native {
                resumes.insert(*head);
                leaders.insert(*head);
            }
        }
        self.resumes = resumes.into_iter().collect();
        self.leaders = leaders.into_iter().collect();
        self
    }

    /// The plan with no resume point at a pc `barred` says: where a
    /// profile's mark makes a region the interpreter's
    /// ([`crate::marks`]), the VM enters no body there. Under
    /// [`Rule::Loops`] none is there to take, since a resume point is
    /// a native instruction and such a region has none; under
    /// [`Rule::Every`] the bytecode's own ways in are the resume
    /// points, whoever runs them.
    pub(crate) fn without_resumes(mut self, barred: impl Fn(u32) -> bool) -> Plan {
        self.resumes.retain(|pc| !barred(*pc));
        self
    }

    /// The end of the stretch `pc` is in: the first pc after it whose
    /// answer is not a stretch, or the function's end.
    pub(crate) fn stretch_end(&self, pc: u32) -> u32 {
        let cut = self.cuts.range(pc + 1..).next();
        self.how
            .range(pc..)
            .find(|(_, how)| **how != How::Stretch)
            .map_or(self.end, |(at, _)| *at)
            .min(cut.copied().unwrap_or(self.end))
    }

    /// This plan with the instructions at `pcs` the interpreter's, one stretch or a part of
    /// one each. The body is entered where it was.
    pub(crate) fn less(
        &self,
        flow: &Flow,
        code: &[Option<DecodedInstr>],
        pcs: &BTreeSet<u32>,
    ) -> Plan {
        let mut how = self.how.clone();
        let native = how.iter_mut().filter(|(_, how)| **how == How::Native);
        for (_, how) in native.filter(|(pc, _)| pcs.contains(pc)) {
            *how = How::Stretch;
        }
        let (resumes, cuts) = (self.resumes.clone(), self.cuts.clone());
        let mut plan = Plan::of(flow, code, how, resumes, cuts, self.end);
        plan.rings.clone_from(&self.rings);
        plan
    }

    /// The plan of a function whose instructions are of `how`, which the
    /// caller decided, with resume points `resumes`: `flow` and `code` are the
    /// function's, `end` its length, and `cuts` where no stretch runs over.
    pub(crate) fn of(
        flow: &Flow,
        code: &[Option<DecodedInstr>],
        mut how: BTreeMap<u32, How>,
        resumes: Vec<u32>,
        cuts: BTreeSet<u32>,
        end: u32,
    ) -> Plan {
        let mut leaders: BTreeSet<u32> = flow.leaders.iter().copied().collect();
        // The interpreter goes on past the `nop`s that follow an index
        // instruction (they carry its parts' positions), so they are run by
        // whoever runs it, and the pc after them starts a block: it is
        // where the bytecode stands when the interpreter ran the
        // instruction for an inline form that did not cover its operands.
        for d in code.iter().flatten() {
            let Some(past) = past_nops(code, d) else {
                continue;
            };
            let answer = how.get(&d.pc).copied().unwrap_or(How::Leave);
            for (_, h) in how.range_mut(d.pc + d.width..past) {
                *h = answer;
            }
            if past < end {
                leaders.insert(past);
            }
        }
        leaders.extend(resumes.iter().chain(&cuts).copied());
        let mut last = None;
        for (pc, h) in &how {
            if last.is_some_and(|l| l != *h) {
                leaders.insert(*pc);
            }
            last = Some(*h);
        }
        Plan {
            how,
            resumes,
            leaders: leaders.into_iter().collect(),
            cuts,
            end,
            rings: Vec::new(),
        }
    }
}

/// The plan of one function: `class(pc)` is what machine code can do
/// with the instruction at each first-word pc, `guards` what it holds on
/// guesses, `code` the decoded instructions by pc and `end` the function's
/// length in words.
pub(crate) fn plan(
    rule: Rule,
    flow: &Flow,
    code: &[Option<DecodedInstr>],
    class: &BTreeMap<u32, Class>,
    guards: &Guards,
    end: u32,
    asked: Asked,
) -> Plan {
    let (how, rings) = match rule {
        Rule::None => (
            flow.pcs.iter().map(|pc| (*pc, How::Leave)).collect(),
            Vec::new(),
        ),
        Rule::Every => (every(flow, class, asked.carry), Vec::new()),
        Rule::Loops => loops(flow, code, class, guards, asked),
    };
    let mut rings = rings;
    for line in rings.iter_mut().filter(|ring| ring.line) {
        line.end = end;
    }
    let mut plan = Plan::of(flow, code, how, Vec::new(), BTreeSet::new(), end);
    plan.rings = rings;
    let resumes = match rule {
        Rule::None => Vec::new(),
        // Every way in the bytecode has.
        Rule::Every => flow.resumes.clone(),
        Rule::Loops => resumes(flow, &plan.how),
    };
    let leaders = plan.leaders.iter().chain(&resumes).copied();
    plan.leaders = leaders.collect::<BTreeSet<u32>>().into_iter().collect();
    plan.resumes = resumes;
    plan
}

/// For an index instruction (`getindex`, `setindex`): the pc the
/// interpreter goes on at when it has run it, past the `nop`s after it
/// that carry its parts' positions (at most one for a read, two for a
/// write). `None` for any other instruction.
pub(crate) fn past_nops(code: &[Option<DecodedInstr>], d: &DecodedInstr) -> Option<u32> {
    let most = match d.op {
        Op::GETINDEX => 1,
        Op::SETINDEX => 2,
        _ => return None,
    };
    let next = d.pc + d.width;
    let mut pc = next;
    while pc < next + most && matches!(code.get(pc as usize), Some(Some(n)) if n.op == Op::NOP) {
        pc += 1;
    }
    Some(pc)
}

/// [`Rule::Every`]: whatever has an inline form is native, and a call
/// is carried in a stretch when `carry` says so.
fn every(flow: &Flow, class: &BTreeMap<u32, Class>, carry: bool) -> BTreeMap<u32, How> {
    flow.pcs
        .iter()
        .map(|pc| {
            let how = match class.get(pc).copied().unwrap_or(Class::Interp) {
                Class::Sure
                | Class::Nothing
                | Class::Guess(_)
                | Class::Index(_)
                | Class::Push
                | Class::Answer
                | Class::Alone { .. }
                | Class::Field(_)
                | Class::Told(_)
                | Class::Small(_)
                | Class::Placed(_)
                | Class::Called(_)
                | Class::Tried
                | Class::Entry
                | Class::Made(_)
                | Class::Repeated
                | Class::Quick { .. } => How::Native,
                Class::Interp => How::Stretch,
                Class::Call | Class::CallIndex if carry => How::Stretch,
                Class::Call | Class::CallIndex | Class::Exit => How::Leave,
            };
            (*pc, how)
        })
        .collect()
}

/// The native instructions the interpreter can arrive at.
fn resumes(flow: &Flow, how: &BTreeMap<u32, How>) -> Vec<u32> {
    let native = |pc: u32| how.get(&pc) == Some(&How::Native);
    let mut out = BTreeSet::new();
    if native(0) {
        out.insert(0);
    }
    for (from, to) in &flow.succs {
        if native(*from) {
            continue;
        }
        out.extend(to.iter().copied().filter(|pc| native(*pc)));
    }
    for h in &flow.handler_entries {
        for pc in [h.handler_pc, h.finally_pc] {
            if pc != RESERVED_U32 && native(pc) {
                out.insert(pc);
            }
        }
    }
    out.into_iter().collect()
}

/// One loop: the instructions from the target of a backward jump to the
/// jump, and the loops inside it.
#[derive(Debug)]
struct Loop {
    start: u32,
    end: u32,
    inside: Vec<Loop>,
}

/// The function's loops, outermost first, each with the loops inside
/// it. Two loops that overlap without one holding the other (no
/// structured program has them) are taken as one.
fn loops_of(code: &[Option<DecodedInstr>]) -> Vec<Loop> {
    let mut ranges: BTreeMap<u32, u32> = BTreeMap::new();
    for d in code.iter().flatten() {
        let Some(t) = flow::target_of(d) else {
            continue;
        };
        if t <= d.pc {
            let end = d.pc + d.width;
            let e = ranges.entry(t).or_insert(end);
            *e = (*e).max(end);
        }
    }
    let mut flat: Vec<(u32, u32)> = ranges.into_iter().collect();
    // Widen until no two cross.
    loop {
        let mut changed = false;
        for i in 0..flat.len() {
            for j in i + 1..flat.len() {
                let (a, b) = (flat[i], flat[j]);
                if b.0 < a.1 && b.1 > a.1 {
                    flat[i].1 = b.1;
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    // Outer loops first: by start, then the wider first.
    flat.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));
    flat.dedup();
    fn nest(flat: &[(u32, u32)], at: &mut usize, within: u32) -> Vec<Loop> {
        let mut out = Vec::new();
        while let Some((start, end)) = flat.get(*at).copied() {
            if start >= within {
                break;
            }
            *at += 1;
            let inside = nest(flat, at, end);
            out.push(Loop { start, end, inside });
        }
        out
    }
    let mut at = 0;
    nest(&flat, &mut at, u32::MAX)
}

/// Every loop of the function as the pcs it runs from and to, an outer
/// loop before the loops inside it.
pub(crate) fn loop_spans(code: &[Option<DecodedInstr>]) -> Vec<(u32, u32)> {
    fn flat(loops: &[Loop], out: &mut Vec<(u32, u32)>) {
        for l in loops {
            out.push((l.start, l.end));
            flat(&l.inside, out);
        }
    }
    let mut out = Vec::new();
    flat(&loops_of(code), &mut out);
    out
}

/// The instructions one call of a function runs, as [`entry_pays`]
/// counts them: each instruction once, and one in a loop as many times
/// as a loop is taken to turn ([`Costs::turns`]) for each loop around
/// it. The `nop`s an index instruction carries are none.
pub(crate) fn run_of(code: &[Option<DecodedInstr>]) -> u32 {
    let spans = loop_spans(code);
    let carried = carried_nops(code);
    let mut run = 0u32;
    for d in code.iter().flatten() {
        if carried.contains(&d.pc) {
            continue;
        }
        let depth = spans
            .iter()
            .filter(|(from, to)| (*from..*to).contains(&d.pc))
            .count();
        run = run.saturating_add(COSTS.turns.saturating_pow(depth as u32));
    }
    run
}

/// [`Rule::Loops`]: each loop's cheapest answers, innermost first; then,
/// with `straight`, the function's own code around its loops. The rest
/// is the interpreter's.
fn loops(
    flow: &Flow,
    code: &[Option<DecodedInstr>],
    class: &BTreeMap<u32, Class>,
    guards: &Guards,
    asked: Asked,
) -> (BTreeMap<u32, How>, Vec<Ring>) {
    let outer = loops_of(code);
    let carried = carried_nops(code);
    let calls = code.iter().flatten().filter(|d| flow.never_returns(d));
    let ends: BTreeSet<u32> = calls.map(|d| d.pc).collect();
    let aside = by_an_error(flow, &ends, 0);
    let settled = |seconds: &BTreeSet<u32>| {
        let mut how: BTreeMap<u32, How> = flow.pcs.iter().map(|pc| (*pc, How::Leave)).collect();
        let seen = Seen {
            flow,
            class,
            guards,
            carried: &carried,
            seconds,
            aside: &aside,
            ends: &ends,
        };
        let mut rings = Vec::new();
        let nests = outer.iter();
        let kinds = nests.map(|nest| settle(nest, &seen, &mut how, &mut rings, true).kind);
        let kinds: Vec<Inner> = kinds.collect();
        if asked.straight {
            let line = (&shares(flow, code), (asked.by_vm, asked.bare));
            rings.push(settle_line(&outer, &kinds, &seen, line, &mut how));
        }
        settle_aside(&seen, code, &mut how);
        (how, rings)
    };
    // First as the function with no body, whose bytecode the VM reads
    // with each pair of `steps` counted in one. Where nothing is worth
    // machine code against that, the function has no body and that is
    // its plan.
    let seconds = second_steps(flow, code);
    let (how, rings) = settled(&seconds);
    if seconds.is_empty() || how.values().all(|h| *h != How::Native) {
        return (how, rings);
    }
    // It keeps a body, and then the VM reads what is left to it one
    // instruction at a time: weighed again with every `steps` an
    // instruction.
    settled(&BTreeSet::new())
}

/// What the search reads of a function.
struct Seen<'a> {
    flow: &'a Flow,
    class: &'a BTreeMap<u32, Class>,
    /// For each instruction whose results are held on a guess from the
    /// next pc on, how many of them: each is guarded where the
    /// instruction is machine code ([`guarded_cost`]).
    guards: &'a BTreeMap<u32, u32>,
    /// The `nop`s an index instruction carries: no items
    /// ("What the interpreter does not run").
    carried: &'a BTreeSet<u32>,
    /// The second of each pair of `steps` the VM counts in one
    /// ([`second_steps`]) while the function is weighed as one with no
    /// body; none while it is weighed as one that keeps a body.
    seconds: &'a BTreeSet<u32>,
    /// What only an error leads to ([`by_an_error`]): in no ring and no line, and
    /// weighed by itself ([`settle_aside`]).
    aside: &'a BTreeSet<u32>,
    /// The calls that nothing comes back from ([`Flow::never_returns`]).
    ends: &'a BTreeSet<u32>,
}

/// The pcs that only an error leads to from `start` on: a `try`'s handler, and what
/// follows it alone. The calls `ends` lead to nothing else either.
fn by_an_error(flow: &Flow, ends: &BTreeSet<u32>, start: u32) -> BTreeSet<u32> {
    let mut aside: BTreeSet<u32> = flow.pcs.iter().copied().collect();
    let mut next = vec![start];
    while let Some(pc) = next.pop() {
        if aside.remove(&pc) && !ends.contains(&pc) {
            next.extend(flow.succs.get(&pc).into_iter().flatten());
        }
    }
    aside
}

/// Settle what only an error leads to. The interpreter unwinds to it whatever ran before,
/// so machine code there begins with a way into the body. Where the interpreter goes on
/// behind it, it also ends with one out of the body, and a handler that does little isn't
/// worth both, however little machine code takes for it. Where machine code goes on
/// behind it, the body is entered in any case: here or there.
///
/// Between the two halves of a stretch it belongs to that stretch. Whatever else it were
/// would cut the stretch in two: one more run of the interpreter, in the turns that raise
/// nothing.
///
/// Its loops are settled already, and stay as they are.
fn settle_aside(seen: &Seen, code: &[Option<DecodedInstr>], how: &mut BTreeMap<u32, How>) {
    let loops = loop_spans(code);
    let in_a_loop_of_its_own = |pc: u32| {
        let mut around = loops.iter().filter(|(from, to)| (*from..*to).contains(&pc));
        around.any(|(from, _)| seen.aside.contains(from))
    };
    let own = |pc: &u32| !seen.carried.contains(pc) && !in_a_loop_of_its_own(*pc);
    for part in seen.flow.pcs.split(|pc| !seen.aside.contains(pc)) {
        let mut items = vec![Item::Own(ENDS, Class::Exit)];
        items.extend(
            part.iter()
                .copied()
                .filter(own)
                .filter_map(|pc| seen.item(pc)),
        );
        if items.len() < 2 {
            continue;
        }
        let is_in_one = |(pc, h): (&u32, &How)| {
            let counts = !seen.carried.contains(pc);
            counts.then_some(*h == How::Stretch)
        };
        let before = how.range(..part[0]).rev().find_map(is_in_one);
        let after = how.range(part[part.len() - 1] + 1..).find_map(is_in_one);
        let left = part.iter().all(|pc| how.get(pc) != Some(&How::Native));
        if left && before == Some(true) && after == Some(true) {
            for pc in part.iter().filter(|pc| seen.item(**pc).is_some()) {
                how.insert(*pc, How::Stretch);
            }
            continue;
        }
        let behind = part.iter().filter_map(|pc| seen.flow.succs.get(pc));
        let mut behind = behind.flatten().filter(|pc| !seen.aside.contains(pc));
        let goes_on = behind.any(|pc| how.get(pc) == Some(&How::Native));
        if goes_on {
            items.push(Item::Loop(ENDS, ENDS, Inner::Native { whole: false }));
        }
        let costs = Costs {
            turns: u32::MAX,
            begin: COSTS.enter,
            end: if goes_on { 0 } else { COSTS.out },
            stays: 0,
            beside: 0,
            ..COSTS
        };
        let (states, _) = cheapest_guarded(&items, &costs, seen.guards, &[]);
        answer(&items, &states, how);
    }
}

impl Seen<'_> {
    /// The instruction at `pc` as an item, or `None` for a return: it
    /// ends the frame, weighs nothing and holds its neighbors to
    /// nothing. So does a call that nothing comes back from. The body is
    /// left there, as it is at a `throw`.
    fn item(&self, pc: u32) -> Option<Item> {
        match self.class.get(&pc).copied().unwrap_or(Class::Interp) {
            Class::Exit => None,
            _ if self.ends.contains(&pc) => None,
            _ if self.seconds.contains(&pc) => Some(Item::Second(pc)),
            c => Some(Item::Own(pc, c)),
        }
    }
}

/// The `nop`s after an index instruction that carry its parts'
/// positions ([`past_nops`]): the interpreter goes on past them, and
/// machine code emits nothing for them.
pub(crate) fn carried_nops(code: &[Option<DecodedInstr>]) -> BTreeSet<u32> {
    let mut out = BTreeSet::new();
    for d in code.iter().flatten() {
        if let Some(past) = past_nops(code, d) {
            out.extend(d.pc + d.width..past);
        }
    }
    out
}

/// The second of each two `steps` in a row that the VM's fast loop
/// counts in one where the function has no body (cig-script's
/// `Word::paired`): two one-word `steps` of the same loop nesting, a
/// word apart, that count a step between them. Of three in a row the
/// first two are a pair and the third stands alone. A second that
/// starts a block is none here: what jumps to it runs it alone, and at
/// a loop's head it is every turn's one `steps`. The VM still counts
/// such a pair in one when it comes to the first and goes on into the
/// second; the ring weighs two there, as it always has.
fn second_steps(flow: &Flow, code: &[Option<DecodedInstr>]) -> BTreeSet<u32> {
    let one_word = |d: &DecodedInstr| d.op == Op::STEPS && d.width == 1;
    let mut out = BTreeSet::new();
    for pair in code.windows(2) {
        let [Some(first), Some(second)] = pair else {
            continue;
        };
        if !one_word(first) || !one_word(second) || first.a != second.a {
            continue;
        }
        let both = first.b_u + second.b_u;
        if both == 0 || both > u32::from(u16::MAX) {
            continue;
        }
        if out.contains(&first.pc) || flow.leaders.binary_search(&second.pc).is_ok() {
            continue;
        }
        out.insert(second.pc);
    }
    out
}

/// What a [`shares`] share is counted in: an instruction every call runs has
/// all of them.
pub(crate) const WHOLE: u32 = 64;

/// How often each instruction of a function's own code runs when the function
/// is called, as far as its shape says: where it can go on at two places, at
/// one as often as at the other. The instructions of a loop have what comes to
/// the loop, and what leaves it has as much. A place from which every way ends
/// in a `throw` is taken to be hardly ever come to.
pub(crate) fn shares(flow: &Flow, code: &[Option<DecodedInstr>]) -> BTreeMap<u32, u32> {
    let mut loops = loops_of(code).into_iter().peekable();
    let mut comes: BTreeMap<u32, u32> = BTreeMap::from([(0, WHOLE)]);
    let mut out = BTreeMap::new();
    let throws = ends_in_a_throw(flow, code);
    let mut last: Option<Loop> = None;
    for pc in flow.pcs.iter().copied() {
        if let Some(l) = loops.next_if(|l| l.start == pc) {
            // Every way out of it is taken in its turn.
            let inside = flow.succs.range(l.start..l.end);
            let outside = |to: &u32| !(l.start..l.end).contains(to);
            let ways: BTreeSet<u32> = inside.flat_map(|(_, to)| to).copied().collect();
            let ways: Vec<u32> = ways.into_iter().filter(outside).collect();
            let share = comes.get(&pc).copied().unwrap_or(0).clamp(1, WHOLE);
            for to in &ways {
                *comes.entry(*to).or_insert(0) += share.div_ceil(ways.len() as u32);
            }
            comes.insert(pc, share);
            last = Some(l);
        }
        if let Some(l) = last.as_ref().filter(|l| pc < l.end) {
            let share = comes.get(&l.start).copied().unwrap_or(1);
            out.insert(pc, share);
            continue;
        }
        let share = comes.get(&pc).copied().unwrap_or(0).clamp(1, WHOLE);
        out.insert(pc, share);
        let Some(to) = flow.succs.get(&pc) else {
            continue;
        };
        // A loop that starts there is taken to run: the way past it is a way
        // out of it.
        let starts = |to: &&u32| loops.peek().is_some_and(|l| l.start == **to);
        let to = to.iter().find(starts).map_or(to.clone(), |to| vec![*to]);
        let goes_on = |to: &u32| !throws.contains(to);
        let to = match to.iter().any(goes_on) {
            true => to.into_iter().filter(goes_on).collect(),
            false => to,
        };
        for next in &to {
            *comes.entry(*next).or_insert(0) += share.div_ceil(to.len() as u32);
        }
    }
    out
}

/// The pcs from which every way through the function ends in a `throw`, or in a call of a
/// function that only raises.
fn ends_in_a_throw(flow: &Flow, code: &[Option<DecodedInstr>]) -> BTreeSet<u32> {
    let throws = |d: &&DecodedInstr| flow.only_raises(d) || flow.never_returns(d);
    let throws = code.iter().flatten().filter(throws);
    let mut found: BTreeSet<u32> = throws.map(|d| d.pc).collect();
    if found.is_empty() {
        return found;
    }
    // Backward, until nothing is added: a loop that only a `throw` ends is
    // none of these, since it may go on.
    loop {
        let had = found.len();
        for (pc, to) in flow.succs.iter().rev() {
            if !to.is_empty() && to.iter().all(|to| found.contains(to)) {
                found.insert(*pc);
            }
        }
        if found.len() == had {
            return found;
        }
    }
}

/// What a loop inside another is to the outer loop's ring.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Inner {
    /// Its answer starts native: the outer loop's machine code runs
    /// into it. `whole` when all of it is native, so it calls the
    /// runtime for nothing and a list in view before it is in view
    /// after it.
    Native { whole: bool },
    /// The interpreter's whole: a stretch of the outer loop's machine
    /// code can hold it, its calls carried, for `held` more than it costs
    /// where the body is left around it ([`held`]).
    Quiet { held: u32 },
    /// Native in part, and not from its start: its body is entered
    /// inside it, so the outer loop is out of its body around it.
    Out,
}

impl Inner {
    fn is_quiet(&self) -> bool {
        matches!(self, Inner::Quiet { .. })
    }
}

/// What a loop of `items` that is the interpreter's whole, at `left` a turn,
/// costs more where a stretch of a body holds it than in the VM's own loop. All
/// of its turns are run there, and an instruction is slower in a loop of the
/// runtime's that has a body to come back to, and a call is slower still.
fn held(items: &[Item], left: u32) -> u32 {
    let is_call = |item: &&Item| match item {
        Item::Own(_, class) => matches!(
            class,
            Class::Call
                | Class::CallIndex
                | Class::Called(_)
                | Class::Tried
                | Class::Entry
                | Class::Small(_)
                | Class::Placed(_)
        ),
        _ => false,
    };
    let calls = items.iter().filter(is_call).count() as u32;
    let inside = items.iter().map(|item| match item {
        Item::Loop(_, _, Inner::Quiet { held }) => *held,
        _ => 0,
    });
    let slower = u64::from(left) * u64::from(COSTS.slower) / 100;
    let turn = slower + u64::from(calls) * u64::from(COSTS.held_call);
    let turn = turn + inside.map(u64::from).sum::<u64>();
    // Never so much that it could not be told from what cannot be.
    (turn * u64::from(COSTS.turns)).min(u64::from(NEVER / 1024)) as u32
}

/// One item of a loop's ring.
#[derive(Clone, Copy, Debug)]
enum Item {
    /// An instruction of the loop's own.
    Own(u32, Class),
    /// The second of a pair of `steps` ([`second_steps`]) in a function
    /// weighed as one with no body: left to the VM it is no instruction
    /// (the pair is counted at its first), as machine code it is one,
    /// and so it is in a stretch, which the runtime runs under a body.
    Second(u32),
    /// A loop inside it, from this pc to that.
    Loop(u32, u32, Inner),
}

/// Native, with no list known to be in view.
const NATIVE: usize = 0;
/// Native, with the lists the loop indexes in view: nothing has called
/// the runtime since each was asked for.
const VIEWED: usize = 1;
const STRETCH: usize = 2;
const LEAVE: usize = 3;
const STATES: [usize; 4] = [NATIVE, VIEWED, STRETCH, LEAVE];
/// The states a ring's first item is tried in: left first, so that of
/// two plans that cost the same the one with nothing native stays.
const LEFT_FIRST: [usize; 4] = [LEAVE, NATIVE, VIEWED, STRETCH];
/// More than any plan costs, and far from overflowing when added.
const NEVER: u32 = u32::MAX / 8;

fn is_native(state: usize) -> bool {
    state == NATIVE || state == VIEWED
}

/// The item is an inline index or field form: what brings a list's
/// elements or a map's values into view.
fn takes_view(item: &Item) -> bool {
    matches!(item, Item::Own(_, Class::Index(_) | Class::Field(_)))
}

/// What an item costs in a state: [`NEVER`] when it cannot be in it.
fn item_cost(item: &Item, state: usize, c: &Costs) -> u32 {
    // What a guess's failures cost, cut to a whole unit: the figures'
    // grain. [`cheapest`] says what a difference under a unit decides.
    let miss = |p: u8| c.stretch * (100 - u32::from(p.min(100))) * c.guess / 10_000;
    match (item, state) {
        (Item::Second(_), NATIVE | VIEWED) => c.native,
        (Item::Second(_), LEAVE) => 0,
        (Item::Second(_), _) => c.interp,
        (Item::Own(_, Class::Sure), NATIVE | VIEWED) => c.native,
        (Item::Own(_, Class::Guess(p)), NATIVE | VIEWED) => c.native + miss(*p),
        (Item::Own(_, Class::Index(p)), VIEWED) => c.index_native + miss(*p),
        (Item::Own(_, Class::Index(_)), NATIVE) => NEVER,
        (Item::Own(_, Class::Index(_)), _) => c.index_interp,
        (Item::Own(_, Class::Sure | Class::Guess(_)), _) => c.interp,
        (Item::Own(_, Class::Push), NATIVE) => c.push_native,
        (Item::Own(_, Class::Push), VIEWED) => NEVER,
        (Item::Own(_, Class::Push), _) => c.push_interp,
        (Item::Own(_, Class::Answer), NATIVE | VIEWED) => c.answer_native,
        (Item::Own(_, Class::Answer), _) => c.answer_interp,
        // What the builtin does is its own either way.
        (Item::Own(_, Class::Alone { moves: true }), VIEWED) => NEVER,
        (Item::Own(_, Class::Alone { .. }), NATIVE | VIEWED) => c.alone,
        (Item::Own(_, Class::Alone { .. }), _) => c.alone_interp,
        (Item::Own(_, Class::Field(p)), VIEWED) => c.field_native + miss(*p),
        (Item::Own(_, Class::Field(_)), NATIVE) => NEVER,
        (Item::Own(_, Class::Field(_)), _) => c.field_interp,
        // The interpreter's work is the instruction's own either way:
        // what machine code pays is the call.
        (Item::Own(_, Class::Quick { moves: true, .. }), VIEWED) => NEVER,
        (Item::Own(_, Class::Quick { direct: true, .. }), NATIVE | VIEWED) => c.quick,
        (Item::Own(_, Class::Quick { direct: false, .. }), NATIVE | VIEWED) => c.quick_call,
        (Item::Own(_, Class::Quick { .. }), _) => 0,
        (Item::Own(_, Class::Made(n)), NATIVE | VIEWED) => c.made.of(*n),
        (Item::Own(_, Class::Made(n)), _) => c.made_interp.of(*n),
        (Item::Own(_, Class::Repeated), NATIVE) => c.repeated,
        (Item::Own(_, Class::Repeated), VIEWED) => NEVER,
        (Item::Own(_, Class::Repeated), _) => c.repeated_interp,
        (Item::Own(_, Class::Interp), NATIVE | VIEWED) => NEVER,
        (Item::Own(_, Class::Interp), _) => 0,
        (Item::Own(_, Class::Nothing), _) => 0,
        // What the profile says the site is: the runtime is asked at
        // every turn, and what it may move is in view no longer.
        (Item::Own(_, Class::Told(t)), VIEWED) if t.moves() => NEVER,
        (Item::Own(_, Class::Told(t)), NATIVE | VIEWED) => c.site(*t).native,
        (Item::Own(_, Class::Told(t)), _) => c.site(*t).left,
        // The VM's own loop makes it for nothing more; under the body
        // the runtime's loop is started once more.
        (Item::Own(_, Class::Call | Class::CallIndex), LEAVE) => 0,
        (Item::Own(_, Class::Call), STRETCH) => c.carry,
        (Item::Own(_, Class::CallIndex), STRETCH) => c.carry_index,
        (Item::Own(_, Class::Call | Class::CallIndex), _) => NEVER,
        // The function may change whatever was in view. Whoever else calls it
        // goes into its body and comes out of it, where a call of a function on
        // the bytecode ([`Class::CallIndex`]) stands at nothing.
        // The map is looked into, the function found, and what it is called with
        // laid above the registers.
        (Item::Own(_, Class::Called(By::Method)), NATIVE) => c.called + 4 * c.field_native,
        (Item::Own(_, Class::Called(_)), NATIVE) => c.called,
        (Item::Own(_, Class::Called(_)), VIEWED) => NEVER,
        (Item::Own(_, Class::Called(_)), _) => c.call + c.inside,
        (Item::Own(_, Class::Tried), LEAVE) => 0,
        (Item::Own(_, Class::Tried), STRETCH) => c.carry,
        (Item::Own(_, Class::Tried), NATIVE) => c.tried,
        (Item::Own(_, Class::Tried), _) => NEVER,
        // What an entry does it does to its arguments alone.
        (Item::Own(_, Class::Entry), NATIVE | VIEWED) => c.typed,
        (Item::Own(_, Class::Entry), STRETCH) => c.call + c.entry + c.carry_index,
        (Item::Own(_, Class::Entry), _) => c.call + c.entry,
        // Its instructions, where the call and the return were.
        (Item::Own(_, Class::Small(run)), NATIVE | VIEWED) => c.native.saturating_mul(*run),
        (Item::Own(_, Class::Small(run)), _) => {
            let rest = run.saturating_sub(1);
            c.call.saturating_add(c.interp.saturating_mul(rest))
        }
        (Item::Own(_, Class::Placed(w)), VIEWED) if !w.quiet => NEVER,
        (Item::Own(_, Class::Placed(w)), NATIVE | VIEWED) => w.native,
        (Item::Own(_, Class::Placed(w)), _) => w.interp,
        (Item::Own(_, Class::Exit), LEAVE) => 0,
        (Item::Own(_, Class::Exit), _) => NEVER,
        (Item::Loop(_, _, Inner::Native { .. }), NATIVE) => 0,
        (Item::Loop(_, _, Inner::Native { whole: true }), VIEWED) => 0,
        (Item::Loop(_, _, Inner::Native { .. }), _) => NEVER,
        (Item::Loop(_, _, Inner::Quiet { .. }), NATIVE | VIEWED) => NEVER,
        (Item::Loop(_, _, Inner::Quiet { held }), STRETCH) => *held,
        (Item::Loop(_, _, Inner::Quiet { .. }), _) => 0,
        (Item::Loop(_, _, Inner::Out), LEAVE) => 0,
        (Item::Loop(_, _, Inner::Out), _) => NEVER,
    }
}

/// [`item_cost`], with the guards of the registers the item's
/// instruction leaves held on a guess (decision 0010): where the
/// instruction is machine code, each costs its compare and load
/// ([`Costs::guard`]) and what its leaves are expected to cost, a
/// leave ([`Costs::leave`]) as often as a held guess is taken to fail
/// ([`Costs::held`]), counted at the share a failed guess is
/// ([`Costs::guess`]: the runtime gives up a body whose guesses keep
/// failing). Cut to a whole unit, as a guess's failures are.
///
/// Where the interpreter runs the instruction there is no guard of its
/// own: what a stretch wrote is read back with its tag compared
/// whatever it holds, which the stretch's figure has.
fn guarded_cost(item: &Item, state: usize, c: &Costs, guards: &BTreeMap<u32, u32>) -> u32 {
    let cost = item_cost(item, state, c);
    let Item::Own(pc, _) = item else {
        return cost;
    };
    match guards.get(pc) {
        Some(n) if is_native(state) && cost < NEVER => {
            let fails = 10_000u32.saturating_sub(c.held);
            let leave =
                (u64::from(c.leave) * u64::from(fails) * u64::from(c.guess) / 1_000_000) as u32;
            cost.saturating_add(n.saturating_mul(c.guard.saturating_add(leave)))
        }
        _ => cost,
    }
}

/// What going from an item in state `from` to the item `next` in state
/// `to` costs. A list comes into view only at an inline index form,
/// for one call of the runtime.
fn step_cost(from: usize, to: usize, next: &Item, c: &Costs, begins: bool) -> u32 {
    let view = match takes_view(next) {
        true => c.view,
        false => NEVER,
    };
    // Into the body: at a function's first instruction, or anywhere
    // else.
    let enter = match begins {
        true => c.begin,
        false => c.enter,
    };
    match (from, to) {
        (LEAVE, LEAVE) if begins => c.stays,
        (NATIVE | VIEWED, STRETCH) => c.stretch,
        (NATIVE | VIEWED | STRETCH, LEAVE) => c.out,
        (LEAVE, NATIVE) => enter,
        (LEAVE, VIEWED) => enter.saturating_add(view),
        // Out of the body, a stretch is no different from the rest.
        (LEAVE, STRETCH) => NEVER,
        (NATIVE | STRETCH, VIEWED) => view,
        _ => 0,
    }
}

/// The cheapest states of a ring of items, and what they cost a turn.
///
/// Exact: the cheapest way to have each item in each state is kept as
/// the ring is walked, once for each state the first item can start
/// in, and the ring is closed on that state. A plan with an
/// instruction of the loop's own native also pays for entering and
/// leaving the loop, spread over the turns it is taken to make.
///
/// **A plan has to cost less than leaving everything to be taken.**
/// "Everything is the interpreter's" is the first candidate
/// ([`LEFT_FIRST`]), and only a cheaper one replaces the best so far: at
/// the same cost nothing is native. That is on purpose. The figures
/// have a grain of one unit (what a guess's failures cost is cut to a
/// whole unit, 14.4 to 14), so "the same" is level within what they can
/// tell, and level does not pay for machine code to carry, load and
/// enter.
#[cfg(test)]
fn cheapest(items: &[Item], c: &Costs) -> (Vec<usize>, u32) {
    cheapest_guarded(items, c, &BTreeMap::new(), &[])
}

/// [`cheapest`], with the guards of what the items leave held on a
/// guess ([`guarded_cost`]); and with how often each item runs in `often`,
/// where they do not all run each time ([`shares`]): what it costs, and what
/// going to it does, counts as often. The total is in [`WHOLE`]ths then.
fn cheapest_guarded(
    items: &[Item],
    c: &Costs,
    guards: &BTreeMap<u32, u32>,
    often: &[u32],
) -> (Vec<usize>, u32) {
    let share = |i: usize| often.get(i).copied().unwrap_or(1);
    // How often the item that runs most of those from here on does.
    let mut reach = vec![1; items.len()];
    let mut most = 0;
    for (i, reach) in reach.iter_mut().enumerate().rev() {
        most = share(i).max(most);
        *reach = most;
    }
    let mut best: Option<(Vec<usize>, u32)> = None;
    let Some(first) = items.first() else {
        return (Vec::new(), 0);
    };
    let tax = (c.enter + c.out) / c.turns.max(1);
    // Whether an instruction of the loop's own is native in the plan
    // so far is part of the state: `cost[state][native]`.
    let own_native = |item: &Item, state: usize| {
        matches!(item, Item::Own(..) | Item::Second(_)) && is_native(state)
    };
    // A line starts with its end item: the step out of it is the
    // step into the function.
    let line = matches!(first, Item::Own(ENDS, _));
    // A function with a loop that is native has a body whatever its line is.
    let has_body = items
        .iter()
        .any(|item| matches!(item, Item::Loop(_, _, Inner::Native { .. } | Inner::Out)));
    for start in LEFT_FIRST {
        let here = guarded_cost(first, start, c, guards);
        if here >= NEVER {
            continue;
        }
        let mut cost = [[NEVER; 2]; 4];
        cost[start][usize::from(own_native(first, start))] = here.saturating_mul(share(0));
        // For each item after the first: where its `[state][native]`
        // came from.
        let mut came: Vec<[[(usize, usize); 2]; 4]> = Vec::with_capacity(items.len());
        for (at, item) in items[1..].iter().enumerate() {
            let often = share(at + 1);
            // A step in a part that few calls run is made by the others where
            // the two ways meet again: as often as what follows is run.
            let goes = reach[at + 1];
            let mut next = [[NEVER; 2]; 4];
            let mut from = [[(LEAVE, 0); 2]; 4];
            for to in STATES {
                let here = guarded_cost(item, to, c, guards);
                if here >= NEVER {
                    continue;
                }
                let here = here.saturating_mul(often);
                for prev in STATES {
                    let step = step_cost(prev, to, item, c, line && at == 0);
                    if step >= NEVER {
                        continue;
                    }
                    let step = step.saturating_mul(goes);
                    for flag in [0, 1] {
                        if cost[prev][flag] >= NEVER {
                            continue;
                        }
                        let now = flag | usize::from(own_native(item, to));
                        // The first of a line that is native makes a body, and
                        // one that does not begin in it costs every call.
                        let beside = match line && at > 0 && flag < now && !has_body {
                            true => c.beside.saturating_mul(share(0)),
                            false => 0,
                        };
                        let total = cost[prev][flag]
                            .saturating_add(step)
                            .saturating_add(here)
                            .saturating_add(beside);
                        if total < next[to][now] {
                            next[to][now] = total;
                            from[to][now] = (prev, flag);
                        }
                    }
                }
            }
            cost = next;
            came.push(from);
        }
        // Close the ring.
        for flag in [0, 1] {
            for last in STATES {
                if cost[last][flag] >= NEVER {
                    continue;
                }
                let back = match line && is_native(last) {
                    true => c.end,
                    false => step_cost(last, start, first, c, false),
                };
                if back >= NEVER {
                    continue;
                }
                let total = cost[last][flag]
                    .saturating_add(back.saturating_mul(share(items.len() - 1)))
                    .saturating_add(if flag == 1 { tax } else { 0 });
                // Strictly less, or it is not taken: a tie stays with
                // the candidate found first, and that is "everything
                // left".
                if best.as_ref().is_some_and(|(_, least)| total >= *least) {
                    continue;
                }
                let mut states = vec![start; items.len()];
                let (mut state, mut f) = (last, flag);
                for i in (1..items.len()).rev() {
                    states[i] = state;
                    (state, f) = came[i - 1][state][f];
                }
                best = Some((states, total));
            }
        }
    }
    // A ring with nothing it can be (no structured loop makes one): the
    // interpreter's.
    best.unwrap_or_else(|| (vec![LEAVE; items.len()], 0))
}

/// What a ring's search weighed, a turn: the loop left to the VM, the
/// plan taken, and the plan as the search compares it.
///
/// The search charges a plan that has an instruction of the loop's
/// own native for entering and leaving, spread over the turns a loop
/// is taken to make ([`Costs::turns`]). That charge is the search's
/// margin and no cost of a turn: a loop is entered once however many
/// turns it makes, and with the charge in, what the plan is said to
/// save came out under what was counted in every program measured
/// (2026-12-22: the 90th percentile of the error is 0.77 with it and
/// 0.39 without, over 15 programs). So `left` and `planned` are
/// without it, for whoever sets a saving against a run's volume, and
/// `compared` is with it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Weighed {
    /// Every item left to the VM, in a module with no machine code at all: a
    /// call goes on in the bytecode of its function ([`on_bytecode`]). What
    /// the plans of a module save is then their sum, with the way into a
    /// callee's body in it once.
    pub left: u32,
    /// The plan taken, without the charge for entering and leaving.
    pub planned: u32,
    /// The plan taken with the charge: what was compared with leaving
    /// everything.
    pub compared: u32,
}

/// What an item costs the VM where no function has any machine code.
fn on_bytecode(item: &Item, c: &Costs) -> u32 {
    match item {
        Item::Own(_, Class::Called(_) | Class::Entry) => c.call,
        _ => item_cost(item, LEAVE, c),
    }
}

/// [`Weighed`] of a ring whose cheapest states are `states`, at the
/// total `compared`, each item run as often as `often` says
/// ([`cheapest_guarded`]).
fn weighed(items: &[Item], states: &[usize], compared: u32, c: &Costs, often: &[u32]) -> Weighed {
    let unit = if often.is_empty() { 1 } else { WHOLE };
    let compared = compared / unit;
    let left = items
        .iter()
        .enumerate()
        .map(|(i, item)| (on_bytecode(item, c), often.get(i)))
        .filter(|(cost, _)| *cost < NEVER)
        .map(|(cost, often)| cost.saturating_mul(often.copied().unwrap_or(1)))
        .fold(0u32, u32::saturating_add)
        / unit;
    let own_native = items
        .iter()
        .zip(states)
        .any(|(item, state)| matches!(item, Item::Own(..) | Item::Second(_)) && is_native(*state));
    let charge = match own_native {
        true => (c.enter + c.out) / c.turns.max(1),
        false => 0,
    };
    Weighed {
        left,
        planned: compared.saturating_sub(charge),
        compared,
    }
}

/// What [`settle`] found of one loop.
struct Settled {
    /// What the loop is to a loop around it.
    kind: Inner,
    /// The loop's own ring's totals: what [`Ring::weighed`] holds.
    #[cfg_attr(not(test), allow(dead_code))]
    weighed: Weighed,
}

/// Settle one loop: the loops inside it first, then its own ring. The
/// loop's answers go to `how`. Returns what it is to a loop around it,
/// and its own ring's totals ([`Weighed`]). Each ring of the nest is added to
/// `rings`, a loop inside before the loop around it; `outer` says no loop is
/// around this one.
///
/// Where only an error leads back to its start, what the loop does itself is the
/// interpreter's.
fn settle(
    l: &Loop,
    seen: &Seen,
    how: &mut BTreeMap<u32, How>,
    rings: &mut Vec<Ring>,
    outer: bool,
) -> Settled {
    // In a loop in a handler that is what an error leads to from the loop's start on.
    let is_in_a_handler = seen.aside.contains(&l.start);
    let own = is_in_a_handler.then(|| by_an_error(seen.flow, seen.ends, l.start));
    let aside = own.as_ref().unwrap_or(seen.aside);
    let mut items = Vec::new();
    let mut inner = l.inside.iter().peekable();
    let mut skip_to = l.start;
    for pc in seen
        .flow
        .pcs
        .iter()
        .copied()
        .filter(|pc| (l.start..l.end).contains(pc))
    {
        if pc < skip_to || seen.carried.contains(&pc) {
            continue;
        }
        let is_aside = aside.contains(&pc);
        if let Some(i) = inner.peek().filter(|i| i.start == pc) {
            let inside = settle(i, seen, how, rings, false);
            if !is_aside {
                items.push(Item::Loop(i.start, i.end, inside.kind));
            }
            skip_to = i.end;
            inner.next();
            continue;
        }
        if !is_aside {
            items.extend(seen.item(pc));
        }
    }
    let within = seen.flow.succs.range(l.start..l.end);
    let mut back = within.filter(|(_, to)| to.contains(&l.start));
    if !back.any(|(pc, _)| !aside.contains(pc) && !seen.ends.contains(pc)) {
        items.retain(|item| matches!(item, Item::Loop(..)));
    }
    let (states, compared) = cheapest_guarded(&items, &COSTS, seen.guards, &[]);
    let weighed = weighed(&items, &states, compared, &COSTS, &[]);
    let (any_native, whole) = answer(&items, &states, how);
    let kind = if how.get(&l.start) == Some(&How::Native) {
        Inner::Native { whole }
    } else if any_native {
        Inner::Out
    } else {
        Inner::Quiet {
            held: held(&items, weighed.left),
        }
    };
    rings.push(Ring {
        start: l.start,
        end: l.end,
        line: false,
        outer,
        runs_in: matches!(kind, Inner::Native { .. }),
        weighed,
    });
    Settled { kind, weighed }
}

/// Write a ring's or a line's answers to `how`. Returns whether
/// anything of it is native (an instruction of its own, or a loop
/// inside it that is native at all), and whether all of it is.
fn answer(items: &[Item], states: &[usize], how: &mut BTreeMap<u32, How>) -> (bool, bool) {
    let mut any_native = false;
    // Native whole: every instruction of its own, and every loop in it.
    let mut whole = !items.is_empty();
    for (item, state) in items.iter().zip(states) {
        match item {
            Item::Own(pc, _) | Item::Second(pc) => {
                let answer = match *state {
                    NATIVE | VIEWED => How::Native,
                    STRETCH => How::Stretch,
                    _ => How::Leave,
                };
                any_native |= answer == How::Native;
                whole &= answer == How::Native;
                if let Some(h) = how.get_mut(pc) {
                    *h = answer;
                }
            }
            Item::Loop(start, end, kind) => {
                match kind {
                    Inner::Native { whole: all } => {
                        any_native = true;
                        whole &= *all;
                    }
                    Inner::Out => {
                        any_native = true;
                        whole = false;
                    }
                    Inner::Quiet { .. } => whole = false,
                }
                // A quiet loop held by a stretch is part of that
                // stretch, whole.
                if kind.is_quiet() && *state == STRETCH {
                    for (_, h) in how.range_mut(*start..*end) {
                        *h = How::Stretch;
                    }
                }
            }
        }
    }
    (any_native, whole)
}

/// A pc no instruction has: the line's two ends, where the interpreter
/// has the frame.
const ENDS: u32 = u32::MAX;

/// Settle a function's own code outside its loops (`outer`, settled
/// already, each with what it is to the code around it): a line from
/// the call to the return. It is the search a loop's ring gets, with
/// one item more that only the interpreter can have: so the line
/// starts and ends out of the body, entering costs once where the
/// first native item is and leaving once after the last, and nothing
/// is spread over turns. Returns the line as a [`Ring`]: its totals a
/// call, the ways in and out among what is planned.
fn settle_line(
    outer: &[Loop],
    kinds: &[Inner],
    seen: &Seen,
    (shares, (by_vm, bare)): (&BTreeMap<u32, u32>, (u32, bool)),
    how: &mut BTreeMap<u32, How>,
) -> Ring {
    let costs = line(by_vm, bare);
    let mut items = vec![Item::Own(ENDS, Class::Exit)];
    let mut loops = outer.iter().zip(kinds).peekable();
    let mut skip_to = 0;
    for pc in seen.flow.pcs.iter().copied() {
        if pc < skip_to || seen.carried.contains(&pc) {
            continue;
        }
        let is_aside = seen.aside.contains(&pc);
        if let Some((l, kind)) = loops.peek().filter(|(l, _)| l.start == pc) {
            if !is_aside {
                items.push(Item::Loop(l.start, l.end, **kind));
            }
            skip_to = l.end;
            loops.next();
            continue;
        }
        if !is_aside {
            items.extend(seen.item(pc));
        }
    }
    let often: Vec<u32> = items
        .iter()
        .map(|item| {
            let (Item::Own(pc, _) | Item::Second(pc) | Item::Loop(pc, ..)) = item;
            shares.get(pc).copied().unwrap_or(WHOLE)
        })
        .collect();
    let (states, compared) = cheapest_guarded(&items, &costs, seen.guards, &often);
    // What a call by the runtime costs is in the plan of whoever makes it.
    let stays = states.get(1).is_some_and(|state| !is_native(*state));
    let of_others = match stays {
        true => costs.stays.saturating_mul(WHOLE),
        false => 0,
    };
    let compared = compared.saturating_sub(of_others);
    let weighed = weighed(&items, &states, compared, &costs, &often);
    answer(&items, &states, how);
    Ring {
        start: 0,
        // [`plan`] sets it: the function's length in words.
        end: 0,
        line: true,
        outer: true,
        runs_in: false,
        weighed,
    }
}

/// What a line weighs: a ring's figures, with nothing spread over
/// turns (entering and leaving are in the line itself). Only the calls the VM
/// makes go into the body at its first instruction and come out of it at its
/// return, `by_vm` of [`WHOLE`]. That is on a frame, or `bare` of one. The others
/// are machine code's, which goes into a `bare` one by itself and has the runtime
/// call any other.
fn line(by_vm: u32, bare: bool) -> Costs {
    let share = |cost: u32, of: u32| (u64::from(cost) * u64::from(of) / u64::from(WHOLE)) as u32;
    let (begin, end, stays) = match bare {
        true => (
            COSTS.inside,
            0,
            (COSTS.stretch + COSTS.call).saturating_sub(COSTS.called),
        ),
        false => (COSTS.begin, COSTS.end, 0),
    };
    Costs {
        turns: u32::MAX,
        begin: share(begin, by_vm),
        end: share(end, by_vm),
        stays: share(stays, WHOLE.saturating_sub(by_vm)),
        ..COSTS
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cigscript::cig_bytecode::instr::{decode_table, Instr};
    use cigscript::cig_bytecode::module::{FuncKind, Function, SpanBase};

    fn own(classes: &[Class]) -> Vec<Item> {
        classes
            .iter()
            .zip(0u32..)
            .map(|(c, pc)| Item::Own(pc, *c))
            .collect()
    }

    #[test]
    fn a_loop_of_proven_arithmetic_is_native_whole() {
        let (states, cost) = cheapest(&own(&[Class::Sure; 6]), &COSTS);
        assert_eq!(states, vec![NATIVE; 6]);
        // Six native instructions, and the loop's entering and leaving
        // spread over its turns.
        assert_eq!(
            cost,
            6 * COSTS.native + (COSTS.enter + COSTS.out) / COSTS.turns
        );
    }

    #[test]
    fn a_loop_the_interpreter_runs_anyway_is_left_to_it_whole() {
        // A list read, an add that guesses, a list write, a call.
        let items = own(&[
            Class::Interp,
            Class::Guess(75),
            Class::Interp,
            Class::Call,
            Class::Sure,
        ]);
        let (states, cost) = cheapest(&items, &COSTS);
        assert_eq!(states, vec![LEAVE; 5]);
        assert_eq!(cost, 2 * COSTS.interp);
    }

    #[test]
    fn a_guess_between_two_interpreter_instructions_joins_their_stretch() {
        // Enough proven work to be native, then: read, guess, write.
        let mut classes = vec![Class::Sure; 20];
        classes.extend([Class::Interp, Class::Guess(75), Class::Interp]);
        let (states, _) = cheapest(&own(&classes), &COSTS);
        assert_eq!(&states[..20], &[NATIVE; 20]);
        assert_eq!(&states[20..], &[STRETCH; 3], "one stretch, not two");
    }

    #[test]
    fn a_guess_among_proven_instructions_is_taken() {
        let mut classes = vec![Class::Sure; 12];
        classes.insert(6, Class::Guess(75));
        let (states, _) = cheapest(&own(&classes), &COSTS);
        assert_eq!(states, vec![NATIVE; 13]);
    }

    #[test]
    fn a_call_among_little_work_is_left_to_the_interpreter_with_its_loop() {
        let mut classes = vec![Class::Sure; 6];
        classes.push(Class::Call);
        let (states, _) = cheapest(&own(&classes), &COSTS);
        assert_eq!(states, vec![LEAVE; 7]);
    }

    /// A loop whose one call is written in place is weighed against the call
    /// as well: what else is the interpreter's costs less than that saves.
    #[test]
    fn a_call_in_place_saves_the_call() {
        let ring = |call: Class| {
            let items = own(&[Class::Interp, call, Class::Sure]);
            cheapest(&items, &COSTS).0
        };
        assert_eq!(ring(Class::Small(2)), [STRETCH, NATIVE, NATIVE]);
        let placed = Weight::of([(Class::Sure, WHOLE); 2].into_iter());
        assert_eq!(ring(Class::Placed(placed)), [STRETCH, NATIVE, NATIVE]);
        assert_eq!(ring(Class::CallIndex), [LEAVE; 3]);
        // And so is what few calls run of it: an eighth of a stretch.
        let seldom = [(Class::Sure, WHOLE), (Class::Interp, WHOLE / 8)];
        let weight = Weight::of(seldom.into_iter());
        assert_eq!(weight.interp, COSTS.call + COSTS.interp);
        assert_eq!(weight.native, COSTS.native + COSTS.stretch / 8);
    }

    #[test]
    fn a_call_among_much_work_is_carried_under_the_body() {
        let mut classes = vec![Class::Sure; 30];
        classes.push(Class::Call);
        let (states, cost) = cheapest(&own(&classes), &COSTS);
        assert_eq!(&states[..30], &[NATIVE; 30]);
        assert_eq!(states[30], STRETCH, "carried, not left");
        assert_eq!(
            cost,
            30 * COSTS.native
                + COSTS.stretch
                + COSTS.carry
                + (COSTS.enter + COSTS.out) / COSTS.turns
        );
        // What loads the callee is the interpreter's too (a variable
        // of another function): the two are one stretch.
        let mut classes = vec![Class::Sure; 30];
        classes.extend([Class::Interp, Class::Call]);
        let (states, with_load) = cheapest(&own(&classes), &COSTS);
        assert_eq!(&states[30..], &[STRETCH; 2]);
        assert_eq!(with_load, cost);
    }

    /// The states of a function's own line of `classes`, call to
    /// return.
    fn line(classes: &[Class]) -> Vec<usize> {
        let mut items = vec![Item::Own(ENDS, Class::Exit)];
        items.extend(own(classes));
        let (states, _) = cheapest(&items, &super::line(WHOLE, false));
        assert_eq!(
            states[0], LEAVE,
            "the interpreter has the frame at the call"
        );
        states[1..].to_vec()
    }

    #[test]
    fn a_functions_straight_code_is_native_when_there_is_enough_of_it() {
        // Entering and leaving are paid once a call: the least number
        // of proven instructions that pays for them.
        let pays = (1..)
            .find(|n| n * COSTS.native + COSTS.begin + COSTS.end < n * COSTS.interp)
            .unwrap();
        assert_eq!(
            line(&vec![Class::Sure; pays as usize]),
            vec![NATIVE; pays as usize]
        );
        let short = (pays - 1) as usize;
        assert_eq!(line(&vec![Class::Sure; short]), vec![LEAVE; short]);
    }

    #[test]
    fn a_function_is_entered_at_its_first_native_instruction() {
        // It starts with what the interpreter runs anyway (it loads a
        // variable of another function): the VM's loop runs that, and
        // the body is entered after it, where that much work is worth it.
        let ways = COSTS.enter + COSTS.end + COSTS.beside;
        let pays = (ways / (COSTS.interp - COSTS.native) + 1) as usize;
        for (work, state) in [(pays, NATIVE), (pays - 1, LEAVE)] {
            let mut classes = vec![Class::Interp];
            classes.extend(vec![Class::Sure; work]);
            let states = line(&classes);
            assert_eq!(states[0], LEAVE);
            assert_eq!(states[1..], vec![state; work]);
        }
    }

    #[test]
    fn a_call_in_a_functions_straight_code_is_carried() {
        let mut classes = vec![Class::Sure; 60];
        classes.insert(20, Class::Call);
        let states = line(&classes);
        assert_eq!(states[20], STRETCH);
        assert!(states
            .iter()
            .enumerate()
            .all(|(i, s)| i == 20 || *s == NATIVE));
    }

    #[test]
    fn a_loop_of_calls_alone_is_quiet_and_dear_to_hold() {
        // Nothing of it is native, so nothing is entered inside it.
        let items = own(&[Class::Interp, Class::Call, Class::Sure]);
        let (states, left) = cheapest(&items, &COSTS);
        assert_eq!(states, vec![LEAVE; 3]);
        // In a stretch all of its turns are run there, a call in each.
        let held = super::held(&items, left);
        let turn = left * COSTS.slower / 100 + COSTS.held_call;
        assert_eq!(held, turn * COSTS.turns);
        // Around it, a loop with enough work of its own is machine code, and
        // the body is left around the inner loop: a way out and one in cost
        // less than that.
        let around = |held: u32, work: usize| {
            let mut outer = own(&vec![Class::Sure; work]);
            outer.push(Item::Loop(work as u32, 90, Inner::Quiet { held }));
            cheapest(&outer, &COSTS).0
        };
        assert!(COSTS.enter + COSTS.out < COSTS.stretch + held);
        let states = around(held, 60);
        assert_eq!(&states[..60], &[NATIVE; 60]);
        assert_eq!(states[60], LEAVE);
        // With less work of its own it is left with it.
        assert_eq!(around(held, 20), vec![LEAVE; 21]);
        // A loop of one instruction that the interpreter runs is held.
        let small = super::held(&own(&[Class::Interp]), COSTS.interp);
        let states = around(small, 40);
        assert_eq!(&states[..40], &[NATIVE; 40]);
        assert_eq!(states[40], STRETCH);
        // And one around two such loops holds both, at the price of both.
        let two = [Item::Loop(0, 9, Inner::Quiet { held: small }); 2];
        assert_eq!(super::held(&two, 0), 2 * small * COSTS.turns);
    }

    #[test]
    fn a_native_loop_inside_draws_its_outer_loop_in() {
        // The outer loop's own work is three proven instructions around
        // a native loop: out of the body it would be entered every turn.
        let items = vec![
            Item::Own(0, Class::Sure),
            Item::Loop(1, 9, Inner::Native { whole: true }),
            Item::Own(9, Class::Sure),
            Item::Own(10, Class::Sure),
        ];
        let (states, _) = cheapest(&items, &COSTS);
        assert_eq!(states, vec![NATIVE; 4]);
    }

    #[test]
    fn a_loop_that_writes_a_list_and_counts_is_native_whole_with_the_list_in_view() {
        // `while m <= n { is[m] = false; m += p }`: a compare, a write
        // of an element, an add, a jump. Nothing in it calls the
        // runtime, so the list is asked for once and stays in view.
        let items = own(&[Class::Sure, Class::Index(90), Class::Sure, Class::Sure]);
        let (states, cost) = cheapest(&items, &COSTS);
        assert_eq!(states, vec![VIEWED; 4]);
        let miss = COSTS.stretch * 10 * COSTS.guess / 10_000;
        assert_eq!(
            cost,
            3 * COSTS.native + COSTS.index_native + miss + (COSTS.enter + COSTS.out) / COSTS.turns
        );
    }

    /// A builtin that may change what it's called on ends what is in view. Any other leaves it.
    #[test]
    fn an_index_after_a_builtin_that_changes_its_list_pays_for_its_view_each_turn() {
        let of = |moves: bool| {
            let mut classes = vec![Class::Sure; 20];
            classes.extend([Class::Index(100), Class::Alone { moves }, Class::Index(100)]);
            cheapest(&own(&classes), &COSTS)
        };
        let (stays, less) = of(false);
        assert_eq!(stays, vec![VIEWED; 23]);
        let (moves, more) = of(true);
        assert_eq!((moves[20], moves[21], moves[22]), (VIEWED, NATIVE, VIEWED));
        assert!(more > less, "{more} and {less}");
    }

    #[test]
    fn an_index_after_a_stretch_pays_for_its_view_each_turn() {
        // One element read among instructions the interpreter runs
        // anyway: asking where the list lies every turn costs more
        // than the read saves, so it joins the stretch.
        let mut classes = vec![Class::Sure; 20];
        classes.extend([Class::Interp, Class::Index(90), Class::Interp]);
        let (states, _) = cheapest(&own(&classes), &COSTS);
        assert_eq!(&states[20..], &[STRETCH; 3]);
        // Several reads after one stretch share the one view.
        let mut classes = vec![Class::Sure; 20];
        classes.push(Class::Interp);
        classes.extend([Class::Index(90); 8]);
        let (states, _) = cheapest(&own(&classes), &COSTS);
        assert_eq!(states[20], STRETCH);
        assert_eq!(&states[21..], &[VIEWED; 8]);
    }

    #[test]
    fn a_loop_native_whole_keeps_its_outer_loops_lists_in_view() {
        let around = |inner: Inner| {
            vec![
                Item::Own(0, Class::Index(90)),
                Item::Own(1, Class::Sure),
                Item::Loop(2, 9, inner),
                Item::Own(9, Class::Sure),
            ]
        };
        // Whole: the outer loop's read is in view every turn.
        let (states, whole) = cheapest(&around(Inner::Native { whole: true }), &COSTS);
        assert_eq!(states, vec![VIEWED; 4]);
        // With a stretch inside, the view is asked for again each turn.
        let (states, part) = cheapest(&around(Inner::Native { whole: false }), &COSTS);
        assert!(is_native(states[2]) && states[0] == VIEWED, "{states:?}");
        assert_eq!(part, whole + COSTS.view);
    }

    /// A top level made of `instrs`.
    fn top_level(instrs: Vec<Instr>) -> Function {
        Function {
            name: String::new(),
            kind: FuncKind::Main,
            reg_count: 16,
            arity: 1,
            requires_burn: false,
            upvalues: Vec::new(),
            constants: Vec::new(),
            children: Vec::new(),
            callees: Vec::new(),
            lists: Vec::new(),
            regions: Vec::new(),
            handlers: Vec::new(),
            instrs,
            span_base: SpanBase::default(),
            lines: Vec::new(),
            region_rows: Vec::new(),
        }
    }

    #[test]
    fn a_told_site_weighs_what_the_profile_says_it_is() {
        let tax = (COSTS.enter + COSTS.out) / COSTS.turns;
        for told in Told::ALL {
            let site = COSTS.site(told);
            let item = Item::Own(3, Class::Told(told));
            assert_eq!(item_cost(&item, LEAVE, &COSTS), site.left, "{told:?}");
            assert_eq!(item_cost(&item, STRETCH, &COSTS), site.left, "{told:?}");
            assert_eq!(item_cost(&item, NATIVE, &COSTS), site.native, "{told:?}");
            // What may move a list or a map leaves nothing in view.
            let viewed = match told {
                Told::KeySet | Told::MapMethod => NEVER,
                _ => site.native,
            };
            assert_eq!(item_cost(&item, VIEWED, &COSTS), viewed, "{told:?}");
            // A loop of the one site and three proven instructions is machine
            // code when those save more than the site costs there.
            let ring = own(&[Class::Sure, Class::Told(told), Class::Sure, Class::Sure]);
            let (states, cost) = cheapest(&ring, &COSTS);
            let left = 3 * COSTS.interp + site.left;
            let native = 3 * COSTS.native + site.native + tax;
            let state = match native < left {
                true => NATIVE,
                false => LEAVE,
            };
            assert_eq!(states, vec![state; 4], "{told:?}");
            assert_eq!(cost, left.min(native), "{told:?}");
        }
        // Two texts are compared and put in order in machine code, and a few bytes are put
        // behind one there. For a key the runtime is asked once where it lies. To join two
        // texts or two lists it does all of the work, for more than that costs on the
        // bytecode.
        let costs = |told: Told| (COSTS.site(told).native, COSTS.site(told).left);
        let by_itself = Told::ALL
            .iter()
            .filter(|told| costs(**told).0 < costs(**told).1);
        let by_itself: Vec<Told> = by_itself.copied().collect();
        let joins = |told: &Told| matches!(told, Told::StrAdd | Told::ListAdd);
        let others: Vec<Told> = Told::ALL.into_iter().filter(|told| !joins(told)).collect();
        assert_eq!(by_itself, others);
        // Among enough proven work the loop is machine code around the
        // site, and the runtime is asked from it.
        let among = |told: Told| {
            let mut classes = vec![Class::Sure; 30];
            classes.push(Class::Told(told));
            let (states, _) = cheapest(&own(&classes), &COSTS);
            assert_eq!(&states[..30], &[NATIVE; 30], "{told:?}");
            states[30]
        };
        for told in Told::ALL {
            assert_eq!(among(told), NATIVE, "{told:?}");
        }
    }

    #[test]
    fn a_typed_entry_pays_from_seven_instructions_a_call() {
        // 80 units for the VM's side of the call, 13 back for each
        // instruction: level at 6.2.
        assert!(!entry_pays(0));
        assert!(!entry_pays(6), "13 x 6 = 78 <= 80");
        assert!(entry_pays(7), "13 x 7 = 91 > 80");
        assert_eq!(entry_line(), 7);
        // A straight function runs each instruction once.
        let straight = top_level(vec![
            Instr::abc(Op::ADD, 1, 0, 0),
            Instr::abc(Op::ADD, 1, 1, 0),
            Instr::abc(Op::RET, 1, 0, 0),
        ]);
        let (_, code) = decode_table(&straight.instrs).expect("decodes");
        assert_eq!(run_of(&code), 3);
        // A loop's instructions count by the turns a loop is taken to
        // make: four before the loop, two in it, the return.
        let looped = top_level(vec![
            Instr::asbx(Op::LOADINT, 1, 0),
            Instr::asbx(Op::LOADINT, 2, 4),
            Instr::asbx(Op::LOADINT, 3, 1),
            Instr::asbx(Op::FORPREP, 1, 2),
            Instr::abc(Op::ADD, 5, 5, 5),
            Instr::asbx(Op::FORLOOP, 1, -2),
            Instr::abc(Op::RET, 0, 0, 0),
        ]);
        let (_, code) = decode_table(&looped.instrs).expect("decodes");
        assert_eq!(run_of(&code), 4 + 2 * COSTS.turns + 1);
        assert!(entry_pays(run_of(&code)));
        // The `nop`s an index instruction carries are none.
        let indexed = top_level(vec![
            Instr::abc(Op::GETINDEX, 2, 0, 1),
            Instr::abc(Op::NOP, 0, 0, 0),
            Instr::abc(Op::RET, 2, 0, 0),
        ]);
        let (_, code) = decode_table(&indexed.instrs).expect("decodes");
        assert_eq!(run_of(&code), 2);
    }

    /// The totals [`settle`] returns for the loop of a top level
    /// The shares of a function of `instrs`, in the order of its instructions.
    fn shares_of(instrs: Vec<Instr>) -> Vec<u32> {
        let f = top_level(instrs);
        let flow = flow::flow(&f).expect("flows");
        let (_, code) = decode_table(&f.instrs).expect("decodes");
        shares(&flow, &code).into_values().collect()
    }

    #[test]
    fn a_test_shares_what_comes_to_it_and_its_two_ways_meet_again() {
        let work = Instr::abc(Op::ADD, 1, 1, 1);
        let back = Instr::abc(Op::RET, 0, 0, 0);
        let half = WHOLE / 2;
        // `if R0 { work } work; return`.
        let meets = vec![Instr::abx(Op::TEST, 0, 1), work, work, back];
        assert_eq!(shares_of(meets), [WHOLE, half, WHOLE, WHOLE]);
        // `if R0 { return } if R0 { work } work; return`: what a return ended
        // comes to nothing after it.
        let ends = vec![
            Instr::abx(Op::TEST, 0, 1),
            back,
            Instr::abx(Op::TEST, 0, 1),
            work,
            work,
            back,
        ];
        assert_eq!(shares_of(ends), [WHOLE, half, half, half / 2, half, half]);
        // `if R0 { work } else { work }`.
        let either = vec![
            Instr::abx(Op::TEST, 0, 2),
            work,
            Instr::asbx(Op::JMP, 0, 1),
            work,
            back,
        ];
        assert_eq!(shares_of(either), [WHOLE, half, half, half, WHOLE]);
    }

    #[test]
    fn a_loop_has_what_comes_to_it_and_leaves_as_much() {
        let work = Instr::abc(Op::ADD, 0, 0, 0);
        let number = |r| Instr::asbx(Op::LOADINT, r, 1);
        // `if R0 { for .. { if R0 { work } work } work } return`.
        let shares = shares_of(vec![
            Instr::abx(Op::TEST, 0, 9),
            number(1),
            number(2),
            number(3),
            Instr::asbx(Op::FORPREP, 1, 4),
            Instr::abx(Op::TEST, 0, 1),
            work,
            work,
            Instr::asbx(Op::FORLOOP, 1, -4),
            work,
            Instr::abc(Op::RET, 0, 0, 0),
        ]);
        let half = WHOLE / 2;
        assert_eq!(shares[0], WHOLE);
        assert_eq!(&shares[1..10], [half; 9], "in the loop and after it");
        assert_eq!(shares[10], WHOLE);
    }

    /// A function's own code that is worth machine code when every call runs
    /// it is not when few do: each call pays for the body.
    #[test]
    fn work_that_few_calls_come_to_makes_no_body() {
        let line = |often: u32| {
            let mut items = vec![Item::Own(ENDS, Class::Exit), Item::Own(0, Class::Interp)];
            items.extend((1..=60).map(|pc| Item::Own(pc, Class::Sure)));
            let mut shares = vec![WHOLE; 2];
            shares.extend([often; 60]);
            let (states, _) =
                cheapest_guarded(&items, &super::line(WHOLE, false), &NO_GUARDS, &shares);
            states[41]
        };
        assert_eq!(line(WHOLE), NATIVE);
        assert_eq!(line(WHOLE / 2), NATIVE);
        // An eighth of 60 instructions, 12 cheaper each: 90 a call, and a way
        // into a body and out of it costs 310.
        assert_eq!(line(WHOLE / 8), LEAVE);
        // A function with a loop that is native has its body anyway.
        let mut items = vec![Item::Own(ENDS, Class::Exit)];
        items.push(Item::Loop(0, 1, Inner::Out));
        items.extend((1..=40).map(|pc| Item::Own(pc, Class::Sure)));
        let mut shares = vec![WHOLE; 2];
        shares.extend([WHOLE / 8; 40]);
        let (states, _) = cheapest_guarded(&items, &super::line(WHOLE, false), &NO_GUARDS, &shares);
        assert_eq!(states[41], NATIVE);
    }

    /// After a part that few calls run, what every call runs is left as often
    /// as it is run: leaving in front of it is no cheaper.
    #[test]
    fn where_two_ways_meet_both_have_left_the_body() {
        let mut items = vec![Item::Own(ENDS, Class::Exit)];
        items.extend((0..60).map(|pc| Item::Own(pc, Class::Sure)));
        let mut shares = vec![WHOLE; 61];
        shares[50..60].fill(WHOLE / 2);
        let (states, _) = cheapest_guarded(&items, &super::line(WHOLE, false), &NO_GUARDS, &shares);
        assert_eq!(&states[1..], [NATIVE; 60]);
    }

    /// `for i in 0..4 { BODY }`, with `class` for the body's
    /// instructions. `paired`: weighed as the function with no body,
    /// the second of two `steps` in a row counted with the first.
    fn ring_weighed(body: Vec<Instr>, class: &[Class], paired: bool) -> Weighed {
        let turn = body.len() as i16 + 1;
        let mut instrs = vec![
            Instr::asbx(Op::LOADINT, 1, 0),
            Instr::asbx(Op::LOADINT, 2, 4),
            Instr::asbx(Op::LOADINT, 3, 1),
            Instr::asbx(Op::FORPREP, 1, turn),
        ];
        instrs.extend(body);
        instrs.push(Instr::asbx(Op::FORLOOP, 1, -turn));
        instrs.push(Instr::abc(Op::RET, 0, 0, 0));
        let mut all = vec![Class::Sure; 4];
        all.extend_from_slice(class);
        all.extend([Class::Sure, Class::Exit]);
        let f = top_level(instrs);
        let flow = flow::flow(&f).expect("flows");
        let (_, code) = decode_table(&f.instrs).expect("decodes");
        let class: BTreeMap<u32, Class> = (0u32..).zip(all).collect();
        let seconds = match paired {
            true => second_steps(&flow, &code),
            false => BTreeSet::new(),
        };
        let seen = Seen {
            flow: &flow,
            class: &class,
            guards: &NO_GUARDS,
            carried: &carried_nops(&code),
            seconds: &seconds,
            aside: &BTreeSet::new(),
            ends: &BTreeSet::new(),
        };
        let loops = loops_of(&code);
        assert_eq!(loops.len(), 1);
        let mut how = flow.pcs.iter().map(|pc| (*pc, How::Leave)).collect();
        settle(&loops[0], &seen, &mut how, &mut Vec::new(), true).weighed
    }

    #[test]
    fn settle_returns_a_rings_totals_without_the_charge_for_entering() {
        let marks = || [steps_at(1), steps_at(1)];
        let add = Instr::abc(Op::ADD, 5, 5, 5);
        let charge = (COSTS.enter + COSTS.out) / COSTS.turns;
        // The rings of three programs as the audit of 2026-12-22 has
        // them (its item 6; each as the function with no body, the
        // pair of `steps` counted in one): left, the plan, and the
        // plan as it was compared.
        // `countto`: two `steps`, an add of proven ints, the loop's own.
        let mut body = marks().to_vec();
        body.push(add);
        let countto = ring_weighed(body.clone(), &[Class::Sure; 3], true);
        assert_eq!((countto.left, countto.compared), (45, 34));
        assert_eq!(countto.planned, 8);
        // `addany`: the add is of a value of unknown type.
        let addany = ring_weighed(
            body.clone(),
            &[Class::Sure, Class::Sure, Class::Guess(90)],
            true,
        );
        assert_eq!((addany.left, addany.compared), (45, 38));
        assert_eq!(addany.planned, 12);
        // `loop`: two writes that test what they write over, and an add.
        let mut longer = marks().to_vec();
        longer.extend([add, add, add]);
        let class = [
            Class::Sure,
            Class::Sure,
            Class::Guess(97),
            Class::Guess(97),
            Class::Sure,
        ];
        let looped = ring_weighed(longer, &class, true);
        assert_eq!((looped.left, looped.compared), (75, 40));
        assert_eq!(looped.planned, 14);
        // In each the two differ by the charge and by nothing else:
        // `countto` is said to save 11 units a turn with it (29
        // machine instructions, where 87 were counted) and 37 without
        // (97).
        for w in [countto, addany, looped] {
            assert_eq!(w.compared - w.planned, charge);
        }
        assert_eq!(countto.left - countto.compared, 11);
        assert_eq!(countto.left - countto.planned, 37);
        // Beside a body every `steps` is an instruction left to the VM.
        let beside = ring_weighed(body, &[Class::Sure; 3], false);
        assert_eq!((beside.left, beside.planned, beside.compared), (60, 8, 34));
        // A ring left whole was charged nothing: its totals are one.
        let left = ring_weighed(
            vec![steps_at(1), add],
            &[Class::Sure, Class::Told(Told::StrAdd)],
            false,
        );
        let site = COSTS.site(Told::StrAdd);
        assert_eq!(left.left, 2 * COSTS.interp + site.left);
        assert_eq!((left.planned, left.compared), (left.left, left.left));
    }

    /// A one-word `steps` of loop nesting `nest`.
    fn steps_at(nest: u8) -> Instr {
        Instr::abx(Op::STEPS, nest, 1)
    }

    /// The plan of a top level made of `instrs` under [`Rule::Loops`],
    /// with `class` for what machine code can do with each, by pc.
    fn planned(instrs: Vec<Instr>, class: &[Class]) -> Plan {
        let f = top_level(instrs);
        let flow = flow::flow(&f).expect("flows");
        let (_, code) = decode_table(&f.instrs).expect("decodes");
        let class: BTreeMap<u32, Class> = (0u32..).zip(class.iter().copied()).collect();
        let asked = Asked {
            straight: false,
            carry: true,
            by_vm: WHOLE,
            bare: false,
        };
        plan(
            Rule::Loops,
            &flow,
            &code,
            &class,
            &NO_GUARDS,
            f.instrs.len() as u32,
            asked,
        )
    }

    /// The plan of a function that is not the top level and that the VM makes
    /// `by_vm` of [`WHOLE`] calls of: `adds` proven additions with one instruction
    /// of `class` in the middle of them, and a `ret`.
    fn a_function_with(class: Class, adds: usize, by_vm: u32) -> Plan {
        a_function_called(class, adds, (by_vm, false))
    }

    /// The same of one that a body can call by itself, or cannot.
    fn a_function_called(class: Class, adds: usize, (by_vm, bare): (u32, bool)) -> Plan {
        let mut instrs = vec![Instr::abc(Op::ADD, 1, 1, 1); adds + 1];
        instrs.push(Instr::abc(Op::RET, 1, 0, 0));
        let f = top_level(instrs);
        let flow = flow::flow(&f).expect("flows");
        let (_, code) = decode_table(&f.instrs).expect("decodes");
        let end = adds as u32 + 2;
        let mut classes: BTreeMap<u32, Class> = (0..end).map(|pc| (pc, Class::Sure)).collect();
        classes.insert(adds as u32 / 2, class);
        classes.insert(end - 1, Class::Exit);
        let asked = Asked {
            straight: true,
            carry: true,
            by_vm,
            bare,
        };
        plan(Rule::Loops, &flow, &code, &classes, &NO_GUARDS, end, asked)
    }

    /// A list or a map of whatever size costs less as machine code than the interpreter
    /// takes to make it, so a loop gets machine code for making one and nothing else.
    #[test]
    fn a_loop_that_makes_a_list_is_worth_machine_code() {
        for n in 0..=32 {
            assert!(COSTS.made.of(n) < COSTS.made_interp.of(n), "{n} values");
        }
        // `loop: steps; add; make; jump back`, and with the runtime's call it was before.
        let how = |class: Class| {
            let made = Instr::abc(Op::ADD, 2, 2, 2);
            let instrs = vec![steps_at(1), made, made, Instr::asbx(Op::LOOP, 0, -4)];
            planned(instrs, &[Class::Sure, Class::Sure, class, Class::Sure]).how(2)
        };
        assert_eq!(how(Class::Made(2)), How::Native);
        assert_eq!(how(Class::Repeated), How::Native);
        let asked = Class::Quick {
            moves: false,
            direct: false,
        };
        assert_ne!(
            how(asked),
            How::Native,
            "nothing to gain but the call to pay"
        );
    }

    /// A small handler between the interpreter's code is the interpreter's too, whatever
    /// machine code would take for it: a way in and a way out are dearer. One that does much
    /// is worth both. One that leads back into machine code is worth what it saves, since the
    /// body is entered behind it in any case. One in the middle of a stretch is part of it.
    /// What stands around a handler is weighed as if it weren't there.
    #[test]
    fn a_handler_pays_for_its_own_way_in_and_out() {
        use cigscript::cig_bytecode::module::HandlerEntry;
        // A loop with a `try` of 40 additions, so many of a class in its handler, and
        // maybe 40 behind it.
        const TRIED: u32 = 40;
        const HANDLER: u32 = 4 + TRIED;
        let how = |class: Class, times: u32, around: Class, behind: u32| {
            let mut instrs = vec![steps_at(1), Instr::abx(Op::TRY_ENTER, 0, 0)];
            instrs.extend(vec![Instr::abc(Op::ADD, 2, 2, 2); TRIED as usize]);
            instrs.push(Instr::abx(Op::TRY_LEAVE, 0, 0));
            instrs.push(Instr::asbx(Op::JMP, 0, times as i16));
            instrs.extend(vec![Instr::abc(Op::ADD, 3, 3, 3); times as usize]);
            instrs.extend(vec![Instr::abc(Op::ADD, 2, 2, 2); behind as usize]);
            let back = HANDLER + times + behind + 1;
            instrs.push(Instr::asbx(Op::LOOP, 0, -(back as i16)));
            let mut f = top_level(instrs);
            f.handlers = vec![HandlerEntry {
                pc_start: 2,
                pc_end: 2 + TRIED,
                handler_pc: HANDLER,
                catch_reg: RESERVED_U32,
                finally_pc: RESERVED_U32,
            }];
            let flow = flow::flow(&f).expect("flows");
            let (_, code) = decode_table(&f.instrs).expect("decodes");
            let is = |d: &DecodedInstr| match d.op {
                Op::TRY_ENTER | Op::TRY_LEAVE => Class::Interp,
                _ if (HANDLER..HANDLER + times).contains(&d.pc) => class,
                _ => around,
            };
            let class = code.iter().flatten().map(|d| (d.pc, is(d))).collect();
            let asked = Asked {
                straight: false,
                carry: true,
                by_vm: WHOLE,
                bare: false,
            };
            let end = f.instrs.len() as u32;
            let plan = plan(Rule::Loops, &flow, &code, &class, &NO_GUARDS, end, asked);
            (plan.how(HANDLER), plan.rings[0].weighed)
        };
        let says = "the loop weighs the same without what it doesn't run";
        let (little, around) = how(Class::Made(4), 1, Class::Interp, 0);
        assert_eq!(little, How::Leave);
        let (much, still) = how(Class::Made(32), 8, Class::Interp, 0);
        assert_eq!(much, How::Native);
        assert_eq!(around, still, "{says}");
        let (little, around) = how(Class::Made(4), 1, Class::Sure, 40);
        assert_eq!(little, How::Native);
        let (none, still) = how(Class::Interp, 1, Class::Sure, 40);
        assert_eq!(none, How::Leave);
        assert_eq!(around, still, "{says}");
        let (little, _) = how(Class::Made(4), 1, Class::Sure, 0);
        assert_eq!(little, How::Stretch);
    }

    /// What a loop is planned as whose turn is a `try` of 40 additions and an instruction
    /// `last`, with an addition in its handler, and what a turn weighs left to the
    /// interpreter. `raises`: a call there is of a function that only raises.
    fn of_a_loop_of_tries(last: Instr, class: Class, raises: bool) -> (Vec<How>, u32) {
        use cigscript::cig_bytecode::module::HandlerEntry;
        let mut instrs = vec![steps_at(1), Instr::abx(Op::TRY_ENTER, 0, 0)];
        instrs.extend(vec![Instr::abc(Op::ADD, 2, 2, 2); 40]);
        instrs.extend([last, Instr::abx(Op::TRY_LEAVE, 0, 0)]); // pc 42
        instrs.push(Instr::asbx(Op::JMP, 0, 2));
        instrs.push(Instr::abc(Op::ADD, 3, 3, 3)); // pc 45: the handler
        instrs.push(Instr::abx(Op::TRY_LEAVE, 0, 0));
        instrs.push(Instr::asbx(Op::LOOP, 0, -48));
        let mut f = top_level(instrs);
        f.handlers = vec![HandlerEntry {
            pc_start: 2,
            pc_end: 44,
            handler_pc: 45,
            catch_reg: RESERVED_U32,
            finally_pc: RESERVED_U32,
        }];
        let mut flow = flow::flow(&f).expect("flows");
        flow.raises = raises.then_some(0).into_iter().collect();
        let (_, code) = decode_table(&f.instrs).expect("decodes");
        let is = |d: &DecodedInstr| match d.op {
            Op::TRY_ENTER | Op::TRY_LEAVE => Class::Nothing,
            _ if d.pc == 42 => class,
            _ => Class::Sure,
        };
        let class = code.iter().flatten().map(|d| (d.pc, is(d))).collect();
        let asked = Asked {
            straight: false,
            carry: true,
            by_vm: WHOLE,
            bare: false,
        };
        let end = f.instrs.len() as u32;
        let plan = plan(Rule::Loops, &flow, &code, &class, &NO_GUARDS, end, asked);
        let mut how: Vec<How> = code.iter().flatten().map(|d| plan.how(d.pc)).collect();
        how.dedup();
        (how, plan.rings[0].weighed.left)
    }

    /// Machine code would be left and entered in each turn of a loop that only an error
    /// leads round, so such a loop is the interpreter's, however much its turn does.
    #[test]
    fn a_loop_that_only_an_error_leads_round_is_the_interpreters() {
        let is_left = vec![How::Leave];
        let call = Instr::abc(Op::CALLF, 4, 0, 0);
        let called = Class::Called(By::Index);
        let (how, left) = of_a_loop_of_tries(call, called, true);
        assert_eq!((how, left), (is_left.clone(), 0));
        let throw = Instr::abc(Op::THROW, 4, 0, 0);
        assert_eq!(of_a_loop_of_tries(throw, Class::Exit, false).0, is_left);
        // The same call, of a function that may come back.
        let (how, left) = of_a_loop_of_tries(call, called, false);
        assert!(how.contains(&How::Native) && left > 0);
    }

    /// A branch that ends in a call of a function that only raises is weighed as one that
    /// ends in a `throw`: for nothing, and the body is left there.
    #[test]
    fn a_call_of_what_only_raises_is_weighed_as_a_throw() {
        // `loop: steps; test, over the next; last; 8 x add; jump back`
        let of = |last: Instr, class: Class, raises: bool| {
            let mut instrs = vec![steps_at(1), Instr::asbx(Op::TEST, 2, 1), last];
            instrs.extend(vec![Instr::abc(Op::ADD, 2, 2, 2); 8]);
            instrs.push(Instr::asbx(Op::LOOP, 0, -12));
            let f = top_level(instrs);
            let mut flow = flow::flow(&f).expect("flows");
            flow.raises = raises.then_some(0).into_iter().collect();
            let (_, code) = decode_table(&f.instrs).expect("decodes");
            let is = |pc: u32| if pc == 2 { class } else { Class::Sure };
            let class = code.iter().flatten().map(|d| (d.pc, is(d.pc))).collect();
            let asked = Asked {
                straight: false,
                carry: true,
                by_vm: WHOLE,
                bare: false,
            };
            let end = f.instrs.len() as u32;
            let plan = plan(Rule::Loops, &flow, &code, &class, &NO_GUARDS, end, asked);
            let how: Vec<How> = code.iter().flatten().map(|d| plan.how(d.pc)).collect();
            (how, plan.rings[0].weighed)
        };
        let thrown = of(Instr::abc(Op::THROW, 3, 0, 0), Class::Exit, false);
        assert_eq!(
            thrown.0[..4],
            [How::Native, How::Native, How::Leave, How::Native]
        );
        let call = Instr::abc(Op::CALLF, 3, 0, 0);
        assert_eq!(of(call, Class::Called(By::Index), true), thrown);
        assert_ne!(of(call, Class::Called(By::Index), false), thrown);
    }

    /// Only an error leads to a loop in a handler. Once there it turns as any other does,
    /// and is weighed so.
    #[test]
    fn a_loop_in_a_handler_is_weighed_as_any_other_loop() {
        use cigscript::cig_bytecode::module::HandlerEntry;
        let turn = || {
            let mut turn = vec![steps_at(1)];
            turn.extend(vec![Instr::abc(Op::ADD, 2, 2, 2); 8]);
            turn.push(Instr::asbx(Op::TEST, 2, -10));
            turn
        };
        let planned = |instrs: Vec<Instr>, handlers| {
            let mut f = top_level(instrs);
            f.handlers = handlers;
            let flow = flow::flow(&f).expect("flows");
            let (_, code) = decode_table(&f.instrs).expect("decodes");
            let is = |d: &DecodedInstr| match d.op {
                Op::TRY_ENTER | Op::TRY_LEAVE => Class::Nothing,
                Op::THROW | Op::RET => Class::Exit,
                _ => Class::Sure,
            };
            let class = code.iter().flatten().map(|d| (d.pc, is(d))).collect();
            let asked = Asked {
                straight: false,
                carry: true,
                by_vm: WHOLE,
                bare: false,
            };
            let end = f.instrs.len() as u32;
            let plan = plan(Rule::Loops, &flow, &code, &class, &NO_GUARDS, end, asked);
            let turns = code.iter().flatten().filter(|d| d.op == Op::ADD);
            let mut how: Vec<How> = turns.map(|d| plan.how(d.pc)).collect();
            how.dedup();
            (how, plan.rings[0].weighed)
        };
        let mut alone = turn();
        alone.push(Instr::abc(Op::RET, 2, 0, 0));
        let mut in_a_handler = vec![
            Instr::abx(Op::TRY_ENTER, 0, 0),
            Instr::abc(Op::THROW, 2, 0, 0),
        ];
        in_a_handler.extend(turn());
        in_a_handler.push(Instr::abx(Op::TRY_LEAVE, 0, 0));
        in_a_handler.push(Instr::abc(Op::RET, 2, 0, 0));
        let handler = HandlerEntry {
            pc_start: 1,
            pc_end: 2,
            handler_pc: 2,
            catch_reg: RESERVED_U32,
            finally_pc: RESERVED_U32,
        };
        let (how, weighed) = planned(alone, Vec::new());
        assert_eq!(how, [How::Native]);
        assert_eq!(planned(in_a_handler, vec![handler]), (how, weighed));
    }

    /// A `try` that the VM keeps no record of weighs nothing, whoever has the frame there:
    /// a loop with one in it is planned as the same loop without.
    #[test]
    fn a_try_that_needs_no_record_weighs_nothing() {
        use cigscript::cig_bytecode::module::HandlerEntry;
        let how = |with_a_try: bool, work: Class| {
            let mut instrs = vec![steps_at(1)];
            let the_try = |op: Op| with_a_try.then(|| Instr::abx(op, 0, 0));
            instrs.extend(the_try(Op::TRY_ENTER));
            instrs.push(Instr::abc(Op::ADD, 2, 2, 2));
            instrs.extend(the_try(Op::TRY_LEAVE));
            instrs.push(Instr::asbx(Op::JMP, 0, 1 + i16::from(with_a_try)));
            instrs.push(Instr::abc(Op::MOV, 3, 2, 0));
            instrs.extend(the_try(Op::TRY_LEAVE));
            instrs.push(Instr::asbx(Op::LOOP, 0, -(instrs.len() as i16) - 1));
            instrs.push(Instr::abc(Op::RET, 2, 0, 0));
            let mut f = top_level(instrs);
            if with_a_try {
                f.handlers = vec![HandlerEntry {
                    pc_start: 2,
                    pc_end: 4,
                    handler_pc: 5,
                    catch_reg: RESERVED_U32,
                    finally_pc: RESERVED_U32,
                }];
            }
            let flow = flow::flow(&f).expect("flows");
            assert_eq!(flow.quiet.is_some(), with_a_try);
            let (_, code) = decode_table(&f.instrs).expect("decodes");
            let is = |d: &DecodedInstr| match d.op {
                Op::TRY_ENTER | Op::TRY_LEAVE => Class::Nothing,
                Op::ADD => work,
                Op::RET => Class::Exit,
                _ => Class::Sure,
            };
            let class = code.iter().flatten().map(|d| (d.pc, is(d))).collect();
            let asked = Asked {
                straight: false,
                carry: true,
                by_vm: WHOLE,
                bare: false,
            };
            let end = f.instrs.len() as u32;
            let plan = plan(Rule::Loops, &flow, &code, &class, &NO_GUARDS, end, asked);
            let each = code.iter().flatten().filter(|d| !flow.is_nothing(d));
            let each: Vec<How> = each.map(|d| plan.how(d.pc)).collect();
            let tries = code.iter().flatten().filter(|d| flow.is_nothing(d));
            let tries: Vec<How> = tries.map(|d| plan.how(d.pc)).collect();
            (each, plan.rings[0].weighed, tries)
        };
        for (work, all) in [(Class::Sure, How::Native), (Class::Interp, How::Leave)] {
            let (without, weighed, _) = how(false, work);
            let (with, same, tries) = how(true, work);
            assert_eq!((&with, same), (&without, weighed), "{work:?}");
            assert_eq!(with[1], all, "{work:?}");
            assert_eq!(tries, [all; 3], "{work:?}");
        }
    }

    #[test]
    fn a_call_outside_every_loop_is_in_place_as_one_in_a_loop_is() {
        let weight = Weight {
            native: 30,
            interp: 300,
            quiet: true,
        };
        let plan = a_function_with(Class::Placed(weight), 40, WHOLE);
        assert_eq!(plan.how(20), How::Native);
        let run = Class::Small(4);
        assert_eq!(a_function_with(run, 40, WHOLE).how(20), How::Native);
    }

    #[test]
    fn a_function_only_machine_code_calls_pays_for_no_way_in() {
        // Two additions are cheaper as machine code, and the VM's way into a
        // body and out of it is worth some twenty-five.
        let native = |adds: usize, by_vm: u32| {
            a_function_with(Class::Sure, adds, by_vm).how(0) == How::Native
        };
        assert!(native(1, 0) && !native(10, WHOLE));
        let least = |by_vm: u32| (1..60).find(|adds| native(*adds, by_vm));
        let (all, half) = (least(WHOLE).expect("pays"), least(WHOLE / 2).expect("pays"));
        // One addition is there for the instruction of the class itself.
        let pays = (COSTS.begin + COSTS.end) / (COSTS.interp - COSTS.native) + 1;
        assert_eq!(all + 1, pays as usize);
        assert_eq!(half + 1, (pays as usize).div_ceil(2));
    }

    #[test]
    fn a_call_is_cheap_where_one_body_makes_it_of_another() {
        let called = Class::Called(By::Index);
        let item = Item::Own(0, called);
        // The VM goes into a body with little more than its own call takes.
        assert_eq!(item_cost(&item, LEAVE, &COSTS), COSTS.call + COSTS.inside);
        const { assert!(COSTS.inside < COSTS.call / 5) };
        // Machine code calls it for a third of that. It is enough by itself for
        // a function that machine code alone calls.
        assert!(3 * item_cost(&item, NATIVE, &COSTS) <= 2 * COSTS.call);
        let alone = a_function_with(called, 1, 0);
        assert_eq!(alone.how(0), How::Native);
        assert!(!alone.resumes.is_empty());
        // Of one that begins on the bytecode it is a call like any other: with
        // so little around it, it is left.
        let shut = a_function_with(called.shut(), 1, 0);
        assert_eq!(shut.how(0), How::Leave);
        assert!(shut.resumes.is_empty());
        // What a line's own way in is spread over does not change what the VM
        // pays for a callee's.
        for (by_vm, bare) in [(0, true), (WHOLE / 2, false), (WHOLE, true)] {
            let line = super::line(by_vm, bare);
            assert_eq!(item_cost(&item, LEAVE, &line), COSTS.call + COSTS.inside);
        }
    }

    #[test]
    fn a_function_that_stays_on_the_bytecode_costs_the_machine_code_that_calls_it() {
        // The runtime makes such a call, on the way out of the caller's body.
        let stays = |by_vm: u32, bare: bool| super::line(by_vm, bare).stays;
        assert_eq!(stays(0, true), COSTS.stretch + COSTS.call - COSTS.called);
        assert_eq!(stays(WHOLE / 2, true), stays(0, true) / 2);
        // The VM's own calls cost it nothing, and neither do those of a function
        // whose body machine code cannot enter: the runtime makes all of them.
        assert_eq!((stays(WHOLE, true), stays(0, false)), (0, 0));
        // One that builds a map and returns it has nothing that is faster as
        // machine code, and is it all the same where it is machine code's.
        let builds = |by_vm: u32, bare: bool| {
            let plan = a_function_called(Class::Interp, 2, (by_vm, bare));
            let [ring] = plan.rings[..] else {
                panic!("one line")
            };
            (plan.how(0) != How::Leave, ring.weighed)
        };
        let (is_native, line) = builds(0, true);
        assert!(is_native && line.planned > line.left);
        for (by_vm, bare) in [(WHOLE, true), (0, false)] {
            let (is_native, line) = builds(by_vm, bare);
            assert!(!is_native);
            // What its callers pay is in their plans.
            assert_eq!(line.planned, line.left);
        }
        // Between the two it is a matter of how many of the calls are.
        let begins = |by_vm: &u32| builds(*by_vm, true).0;
        let last = (0..=WHOLE).filter(begins).max().expect("one");
        assert!((0..=last).all(|by_vm| begins(&by_vm)) && last < WHOLE);
        // One that stays though some of its calls are machine code's: what those
        // pay is in no total of its own.
        assert!(stays(last + 1, true) > 0);
        let (_, line) = builds(last + 1, true);
        assert_eq!(line.planned, line.left);
    }

    #[test]
    fn a_result_held_on_a_guess_is_weighed_with_its_guard_where_it_is_machine_code() {
        let read = Item::Own(7, Class::Index(90));
        let add = Item::Own(9, Class::Sure);
        let one: BTreeMap<u32, u32> = BTreeMap::from([(7, 1)]);
        let two: BTreeMap<u32, u32> = BTreeMap::from([(7, 2)]);
        let none = BTreeMap::new();
        // The compare and load, and a leave as often as a held guess
        // is taken to fail, at the share a failed guess counts.
        let leave = COSTS.leave * (10_000 - COSTS.held) * COSTS.guess / 1_000_000;
        let guard = COSTS.guard + leave;
        assert!(COSTS.guard >= 1 && leave >= 1, "both are weighed");
        let plain = item_cost(&read, VIEWED, &COSTS);
        assert_eq!(guarded_cost(&read, VIEWED, &COSTS, &none), plain);
        assert_eq!(guarded_cost(&read, VIEWED, &COSTS, &one), plain + guard);
        assert_eq!(guarded_cost(&read, VIEWED, &COSTS, &two), plain + 2 * guard);
        // An instruction with no guarded result is what it was.
        assert_eq!(guarded_cost(&add, NATIVE, &COSTS, &one), COSTS.native);
        // Where the interpreter runs it there is no guard of its own,
        // and a state it cannot be in stays one.
        for state in [STRETCH, LEAVE] {
            assert_eq!(
                guarded_cost(&read, state, &COSTS, &one),
                item_cost(&read, state, &COSTS)
            );
        }
        assert_eq!(guarded_cost(&read, NATIVE, &COSTS, &one), NEVER);
        // A guard is dearer than no guard and cheaper than the test an
        // unheld operand's form makes with its failures counted: a
        // read and an add on it weigh less held than guessed.
        let held = guarded_cost(&read, VIEWED, &COSTS, &one) + item_cost(&add, NATIVE, &COSTS);
        let guessed = plain + item_cost(&Item::Own(9, Class::Guess(90)), NATIVE, &COSTS);
        assert!(held < guessed, "{held} against {guessed}");
        // The ring's search reads the guards: the same ring costs a
        // guard more a turn.
        let ring = [Item::Own(4, Class::Sure), read, add];
        let (states, with) = cheapest_guarded(&ring, &COSTS, &one, &[]);
        let (_, without) = cheapest(&ring, &COSTS);
        assert!(states.iter().all(|s| is_native(*s)), "{states:?}");
        assert_eq!(with, without + guard);
    }

    /// `for i in 0..4 { BODY }` around `body`, whose classes are
    /// `class`: the window at 0..3, the loop from 4, a `ret` after it.
    fn counted_loop(body: Vec<Instr>, class: &[Class]) -> Plan {
        let turn = body.len() as i16 + 1;
        let mut instrs = vec![
            Instr::asbx(Op::LOADINT, 1, 0),
            Instr::asbx(Op::LOADINT, 2, 4),
            Instr::asbx(Op::LOADINT, 3, 1),
            Instr::asbx(Op::FORPREP, 1, turn),
        ];
        instrs.extend(body);
        instrs.push(Instr::asbx(Op::FORLOOP, 1, -turn));
        instrs.push(Instr::abc(Op::RET, 0, 0, 0));
        let mut all = vec![Class::Sure; 4];
        all.extend_from_slice(class);
        all.extend([Class::Sure, Class::Exit]);
        planned(instrs, &all)
    }

    #[test]
    fn the_nops_after_an_index_instruction_are_no_work_of_the_loops() {
        // `for i in 0..4 { m["k${i}"] = i }` as the lowering has the
        // first loop of `maps`: the two marks, the constant, the index
        // moved beside it, the string built, the write, its two `nop`s,
        // the loop's own instruction.
        let body = || {
            vec![
                Instr::abx(Op::STEPS, 1, 1),
                Instr::abx(Op::STEPS, 1, 1),
                Instr::abx(Op::LOADK, 7, 0),
                Instr::abc(Op::MOV, 8, 4, 0),
                Instr::abc(Op::INTERP, 6, 7, 1),
                Instr::abc(Op::SETINDEX, 0, 6, 4),
                Instr::abc(Op::NOP, 0, 0, 0),
                Instr::abc(Op::NOP, 0, 0, 0),
            ]
        };
        let direct = Class::Quick {
            moves: false,
            direct: true,
        };
        let call = Class::Quick {
            moves: false,
            direct: false,
        };
        let with = |write: Class| {
            [
                Class::Sure,
                Class::Sure,
                direct,
                Class::Guess(97),
                call,
                write,
                Class::Sure,
                Class::Sure,
            ]
        };
        // The interpreter runs three instructions a turn beside the
        // two calls of the runtime (the pair of marks, the move, the
        // loop's own) and the write, not five.
        let p = counted_loop(body(), &with(Class::Index(60)));
        assert!(p.resumes.is_empty(), "left to the interpreter whole");
        assert!((4..13).all(|pc| p.how(pc) == How::Leave));
        let ring = p.rings.first().expect("a loop is weighed").weighed;
        assert_eq!(ring.left, 3 * COSTS.interp + COSTS.index_interp);
        // A loop whose one statement writes by a proven int into what
        // is most often a list pays, and its `nop`s are run by whoever
        // runs it.
        let write = vec![
            Instr::abx(Op::STEPS, 1, 1),
            Instr::abc(Op::SETINDEX, 0, 5, 4),
            Instr::abc(Op::NOP, 0, 0, 0),
            Instr::abc(Op::NOP, 0, 0, 0),
        ];
        let sure = Class::Index(90);
        let p = counted_loop(write, &[Class::Sure, sure, Class::Sure, Class::Sure]);
        assert_eq!(p.resumes, vec![4]);
        assert!((4..9).all(|pc| p.how(pc) == How::Native));
    }

    /// A loop of two marks in a row, seven plain instructions, one of them on a
    /// guess, and three calls of the runtime, a turn.
    fn marked_ring() -> [Class; 12] {
        let quick = |moves, direct| Class::Quick { moves, direct };
        let mut ring = [Class::Sure; 12];
        ring[3] = quick(false, true);
        ring[5] = quick(false, false);
        ring[7] = quick(true, false);
        ring[9] = Class::Guess(80);
        ring
    }

    #[test]
    fn a_loop_is_left_at_120_with_no_body_and_native_against_135_beside_one() {
        let native = 9 * COSTS.native
            + COSTS.stretch * 20 * COSTS.guess / 10_000
            + COSTS.quick
            + 2 * COSTS.quick_call
            + (COSTS.enter + COSTS.out) / COSTS.turns;
        assert_eq!(native, 125);
        // Where the function has no body the VM's fast loop counts the
        // two marks in one instruction, which makes the bytecode eight:
        // 120, and the loop is left.
        let mut paired = own(&marked_ring());
        paired[1] = Item::Second(1);
        let (states, cost) = cheapest(&paired, &COSTS);
        assert_eq!(states, vec![LEAVE; 12]);
        assert_eq!(cost, 8 * COSTS.interp);
        // Beside a body the VM reads the loop one instruction at a
        // time, nine of them the interpreter's work: 135, and the loop
        // is native.
        let (states, cost) = cheapest(&own(&marked_ring()), &COSTS);
        assert_eq!(states, vec![NATIVE; 12]);
        assert_eq!((cost, 9 * COSTS.interp), (native, 135));
    }

    #[test]
    fn the_second_of_two_steps_in_a_row_weighs_nothing_left_and_an_instruction_otherwise() {
        let second = Item::Second(1);
        assert_eq!(item_cost(&second, LEAVE, &COSTS), 0);
        assert_eq!(item_cost(&second, NATIVE, &COSTS), COSTS.native);
        assert_eq!(item_cost(&second, VIEWED, &COSTS), COSTS.native);
        // A stretch is run by the runtime under a body, which reads
        // every instruction as one.
        assert_eq!(item_cost(&second, STRETCH, &COSTS), COSTS.interp);
        // A loop of one add on a value of unknown type, as the
        // lowering has it (the two marks, the add, the loop's own
        // instruction): three instructions of the interpreter's, and
        // native all the same.
        let mut ring = own(&[Class::Sure, Class::Sure, Class::Guess(90), Class::Sure]);
        ring[1] = Item::Second(1);
        let (states, cost) = cheapest(&ring, &COSTS);
        assert_eq!(states, vec![NATIVE; 4]);
        let miss = COSTS.stretch * 10 * COSTS.guess / 10_000;
        assert_eq!(
            cost,
            4 * COSTS.native + miss + (COSTS.enter + COSTS.out) / COSTS.turns
        );
        assert!(cost < 3 * COSTS.interp);
        // Charged 30 a turn for entering and leaving, as it was before
        // the pair was weighed once (ten turns of 300 then, six of 187
        // now), it is left: the pair has to move with `turns`.
        let six = Costs { turns: 6, ..COSTS };
        assert!((six.enter + six.out) / six.turns >= 30);
        let (states, _) = cheapest(&ring, &six);
        assert_eq!(states, vec![LEAVE; 4]);
    }

    /// The top level of `instrs` and what `second_steps` finds in it.
    fn seconds(instrs: Vec<Instr>) -> Vec<u32> {
        let f = top_level(instrs);
        let flow = flow::flow(&f).expect("flows");
        let (_, code) = decode_table(&f.instrs).expect("decodes");
        second_steps(&flow, &code).into_iter().collect()
    }

    #[test]
    fn the_second_of_two_steps_in_a_row_is_found_as_the_fast_loop_pairs_them() {
        let steps = |nesting: u8, count: u16| Instr::abx(Op::STEPS, nesting, count);
        let ret = || Instr::abc(Op::RET, 0, 0, 0);
        // A pair; of three in a row the third stands alone, of four
        // there are two pairs.
        assert_eq!(seconds(vec![steps(1, 1), steps(1, 1), ret()]), vec![1]);
        assert_eq!(
            seconds(vec![steps(1, 1), steps(1, 1), steps(1, 1), ret()]),
            vec![1]
        );
        assert_eq!(
            seconds(vec![
                steps(1, 1),
                steps(1, 1),
                steps(1, 1),
                steps(1, 1),
                ret()
            ]),
            vec![1, 3]
        );
        // Not of two loop nestings, not two that count nothing, and not
        // with an instruction between them.
        assert!(seconds(vec![steps(1, 1), steps(2, 1), ret()]).is_empty());
        assert!(seconds(vec![steps(1, 0), steps(1, 0), ret()]).is_empty());
        assert_eq!(seconds(vec![steps(1, 0), steps(1, 1), ret()]), vec![1]);
        assert!(seconds(vec![
            steps(1, 1),
            Instr::asbx(Op::LOADINT, 1, 0),
            steps(1, 1),
            ret()
        ])
        .is_empty());
        // A second that a jump lands on starts a block: whatever jumps
        // to it runs it alone.
        assert!(seconds(vec![
            Instr::asbx(Op::LOADINT, 1, 0),
            steps(1, 1),
            steps(1, 1),
            Instr::asbx(Op::FORLOOP, 1, -2),
            ret()
        ])
        .is_empty());
    }

    /// `for i in 0..4 { .. }` twice in one top level: the loop of [`marked_ring`]
    /// when `has` (else nothing), then `for i in 0..4 { t += x }`
    /// with `x` of unknown type when `small`.
    fn has_and_small(has: bool, small: bool) -> Plan {
        let window = |r: u8| {
            vec![
                Instr::asbx(Op::LOADINT, r, 0),
                Instr::asbx(Op::LOADINT, r + 1, 4),
                Instr::asbx(Op::LOADINT, r + 2, 1),
            ]
        };
        let mut instrs = Vec::new();
        let mut class = Vec::new();
        if has {
            instrs.extend(window(2));
            instrs.extend([
                Instr::asbx(Op::FORPREP, 2, 12),
                Instr::abx(Op::STEPS, 1, 1),
                Instr::abx(Op::STEPS, 1, 1),
                Instr::abc(Op::MULK, 6, 5, 0),
                Instr::abx(Op::LOADK, 9, 1),
                Instr::abc(Op::MOV, 10, 6, 0),
                Instr::abc(Op::INTERP, 8, 9, 1),
                Instr::abc(Op::MOV, 7, 0, 0),
                Instr::abc(Op::CALLM, 7, 2, 1),
                Instr::asbx(Op::TESTN, 7, 2),
                Instr::abx(Op::STEPS, 1, 1),
                Instr::abc(Op::ADDK, 1, 1, 3),
                Instr::asbx(Op::FORLOOP, 2, -12),
            ]);
            class.extend([Class::Sure; 4]);
            class.extend(marked_ring());
        }
        if small {
            instrs.extend(window(11));
            instrs.extend([
                Instr::asbx(Op::FORPREP, 11, 4),
                Instr::abx(Op::STEPS, 1, 1),
                Instr::abx(Op::STEPS, 1, 1),
                Instr::abc(Op::ADD, 1, 1, 0),
                Instr::asbx(Op::FORLOOP, 11, -4),
            ]);
            class.extend([Class::Sure; 4]);
            class.extend([Class::Sure, Class::Sure, Class::Guess(90), Class::Sure]);
        }
        instrs.push(Instr::abc(Op::RET, 0, 0, 0));
        class.push(Class::Exit);
        planned(instrs, &class)
    }

    #[test]
    fn a_function_with_no_body_is_weighed_as_the_fast_loop_runs_it() {
        // The first loop alone: 120 as bytecode with its pair counted in
        // one, 125 as machine code. Nothing is native, so the function
        // has no body, and the VM does count the pair in one.
        let p = has_and_small(true, false);
        assert!(p.resumes.is_empty());
        assert!((0..17).all(|pc| p.how(pc) == How::Leave));
        // The small loop alone keeps its machine code against three
        // instructions of the interpreter's.
        let p = has_and_small(false, true);
        assert_eq!(p.resumes, vec![4]);
        assert!((4..8).all(|pc| p.how(pc) == How::Native));
    }

    #[test]
    fn a_function_that_keeps_a_body_is_weighed_with_every_steps_an_instruction() {
        // The small loop is native, so the function keeps a body and
        // the VM reads the other loop one instruction at a time: 135 as
        // bytecode, and it is native too. Entered at both loops.
        let p = has_and_small(true, true);
        assert_eq!(p.resumes, vec![4, 20]);
        assert!((4..16).all(|pc| p.how(pc) == How::Native));
        assert!((20..24).all(|pc| p.how(pc) == How::Native));
    }

    #[test]
    fn a_plan_that_only_ties_the_bytecode_is_not_taken() {
        let call = Class::Quick {
            moves: false,
            direct: false,
        };
        let ring = |seldom: usize, often: usize| {
            let mut classes = vec![Class::Guess(97); seldom];
            classes.extend(vec![Class::Guess(89); often]);
            classes.push(call);
            cheapest(&own(&classes), &COSTS)
        };
        let tax = (COSTS.enter + COSTS.out) / COSTS.turns;
        let miss = |p: u32| COSTS.stretch * (100 - p) * COSTS.guess / 10_000;
        // Four instructions whose guess fails now and then, one whose guess
        // fails more often, and a call of the runtime: the same either way.
        assert_eq!(
            5 * COSTS.native + 4 * miss(97) + miss(89) + COSTS.quick_call + tax,
            5 * COSTS.interp
        );
        let (states, cost) = ring(4, 1);
        assert_eq!(states, vec![LEAVE; 6], "a tie leaves everything");
        assert_eq!(cost, 5 * COSTS.interp);
        // One that fails less is a plan.
        let (states, cost) = ring(5, 0);
        assert_eq!(states, vec![NATIVE; 6]);
        assert_eq!(cost, 5 * COSTS.interp - miss(89) + miss(97));
    }

    #[test]
    fn nothing_native_is_a_candidate_whatever_the_ring_holds() {
        for classes in [
            vec![Class::Interp; 4],
            vec![Class::Call; 2],
            vec![Class::Guess(0); 9],
            Vec::new(),
        ] {
            let (states, _) = cheapest(&own(&classes), &COSTS);
            assert!(states.iter().all(|s| !is_native(*s)), "{classes:?}");
        }
    }
}
