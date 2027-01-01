// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Bodies from bytecode (decision 0008): a function's native code, run
//! on the frame the VM made for the call.
//!
//! A **body** is entered at one of its function's resume points and
//! returns a stop: "the bytecode goes on at this pc", or what a helper
//! said. It never makes an error. Whatever it has no inline form for,
//! and whatever an inline form does not cover for the operands it
//! meets, the interpreter runs, on the same frame, through the `run`
//! helper reached from the context.
//!
//! ## What an instruction becomes
//!
//! - **Inline:** machine code. Each inline form is the interpreter's
//!   result for the operand types it tests for, and for any other
//!   operand it runs that one instruction through the interpreter
//!   (its *fall back*) before anything is written.
//! - **The interpreter's:** a run of consecutive instructions with no
//!   inline form is one call `run(ctx, from, to)`. When the stop is
//!   `to` the body goes on; when it is the last instruction's own jump
//!   target the body goes there; anything else is returned as it is.
//! - **A leave:** `call`, `callf`, `tailcall` and `ret` return `At(pc)`
//!   at once: the VM's own instruction makes and ends frames. (A `call`
//!   and a `callf` the plan carries are part of a stretch instead:
//!   [`crate::plan`], "Calls".)
//!
//! ## Where a register's value is
//!
//! In the frame, with its tag, unless the type pass ([`crate::types`])
//! proves it is an int, a float or a bool at that instruction: then,
//! in [`Mode::Promoted`], it is **held** in a machine register (a
//! Cranelift variable) and the frame's copy is stale. Three rules keep
//! that exact:
//!
//! 1. **Before anything else reads the frame, it has every held
//!    register that is read again:** before the runtime is asked for
//!    anything that reads registers, and before the body returns. One
//!    nobody reads before it is written ([`Emit::unread`]) is not
//!    stored, and one whose place has its value from the last store or
//!    the last read is not stored again ([`crate::unstored`]).
//!    [`Mode::Audited`] looks at each place a store is left out for.
//! 2. **A register is read back from the frame where its value comes
//!    from there:** at a resume point, and after the interpreter ran
//!    an instruction that wrote it. Its tag is compared with the type
//!    the pass proved; a mismatch is a defect in the pass, and the
//!    body returns `Defect(pc)`. (In a body that holds a register on a
//!    guess the type may be a guess, and a mismatch is its leave:
//!    "Registers held on a guess", below.)
//! 3. **A held register's place in the frame never holds a value that
//!    owns memory.** A register starts being held at an inline write,
//!    and an inline write is taken only when the register's old value
//!    owns no memory. So writing a held register back is a plain
//!    store: nothing has to be freed.
//!
//! Where two paths meet that do not agree on a register's type, the
//! pass has it as "anything" there, and each path writes the register
//! to the frame on its way in.
//!
//! ## A loop's scratch registers
//!
//! An inline write over a register whose old value is not proven tests
//! that value first, since one that owns memory is the runtime's to
//! free. In a loop that test would run at every write of every turn,
//! with a call of the runtime beside it that the loop never makes. So
//! for each loop the emitter finds the registers that own no memory
//! anywhere in it ([`PlainLoop`]): those nobody reads again when the
//! loop is entered, and that every instruction of the loop that writes
//! them can only leave a number, a bool or null in
//! ([`live::plain_writer`]). They are freed once, where the loop is
//! entered from outside ([`Emit::enter_loop`]), and written with a
//! plain store from then on. A turn of the loop goes to the head past
//! that entry. A body entered inside the loop, and one that comes back
//! into it from the interpreter, makes the same registers ready before
//! it goes on ([`Emit::make_ready`]). [`Mode::Checked`] tests every
//! such write instead of trusting it.
//!
//! ## A value inside a value
//!
//! A list's elements and a map's values are read and stored where they
//! lie, once the runtime has said where: a **view** ([`Emit::view`],
//! [`Emit::map_view`]), which holds until the runtime runs an instruction
//! or adds to a list, or the register is written. What lies there may be a
//! list or a map itself, and `rows[i].x` or `m.grid[y][x]` is a run of
//! instructions of which each reads what the next one looks into and
//! nothing else does. Such a run is one **access** ([`crate::paths`]). It
//! is compiled in one, ahead of the forms its instructions have by
//! themselves ([`Emit::reached`]):
//!
//! - **No register takes what lies on the way.** Each list and map there is
//!   looked at where it lies ([`Emit::inside`]), so the runtime counts no
//!   share of it and frees none, and a view of it is kept by the way to it
//!   ([`paths::Path`]) for the next access that goes the same way.
//! - **It is all or nothing.** Everything is tested before anything is
//!   written. Where a test fails, the instructions run by themselves from
//!   the first on: they read registers no one has written.
//! - **What it leaves out writing still counts as written.** A register
//!   whose write was left out keeps what it held, and is read by nothing
//!   afterwards. A path that names one names another value from there on:
//!   an access starts with forgetting those.
//! - **A view ends with what could end it.** A write to a register the path
//!   names ([`Emit::written`]), the runtime running anything that adds to a
//!   list or a map, takes from one or puts a value in the place of another
//!   ([`moves`]), and any run of the interpreter.
//!   [`Mode::Audited`] asks the runtime again at each view it takes to
//!   hold, and stops where the answer is another.
//!
//! A value that owns memory is shared by the runtime, by its address
//! (`take`, [`Emit::read_at`]): from an access, and from a plain read of a
//! list, a map or a loop's list.
//!
//! ## Guesses from a profile
//!
//! With no profile an inline form on a register of unknown type is
//! compiled for every type the form has, and tests its operands when it
//! runs. With a profile ([`bodies_from`]), an arithmetic, comparison or
//! index instruction whose record holds one tag an operand gets an
//! **operand guess** instead ([`crate::guess`] says which sites):
//!
//! - **Arithmetic and comparison.** Each operand in the frame is
//!   tested for its guessed tag (the guard), and past the guards the
//!   form is the one compiled for operands of those types. The guard's
//!   miss calls `again` directly, and so does everything else the form
//!   does not cover: past the guards it is a proven form's, which the
//!   runtime's `quick` does not run either.
//! - **An index.** The index's test for an int is the guard. The
//!   object has no test where its elements are in view (the view is
//!   the kept answer of one); where they are not, its tag is tested
//!   before the runtime is asked for them. Either miss calls `again`.
//!   What else the form does not cover is no failed guess of a tag (an
//!   element that owns memory, an index past the end), and keeps the
//!   path it has with no profile: `quick`, then `again`.
//!
//! `again` counts a miss and `quick` does not, so a guess that has
//! gone stale is seen by the runtime (decision 0010, section 1). The
//! type pass is not told of an operand guess: the result goes where it
//! goes with no profile. A body made with no profile has none of this.
//!
//! ## Registers held on a guess
//!
//! In [`Mode::Promoted`] a profile also says which registers to hold
//! that the type pass proves nothing of ([`guess::webs`]): a value all
//! of whose readers saw one type, an int, a float or a bool. The pass
//! takes that type where it has "anything" ([`typed::infer_with`]), and
//! whatever it then derives from it rests on the guess. Such a register
//! is held as a proven one is, with three differences
//! (decision 0010, sections 1, 3 and 4):
//!
//! 1. **A guard where the value is written.** The instruction's form
//!    stores its result in the frame, the tag is compared, and a match
//!    loads the machine register ([`Emit::inline`]). Where the
//!    interpreter or the runtime ran the instruction, the read back
//!    that follows is the guard.
//! 2. **A mismatch is a leave, never a defect.** In a body that holds
//!    any guess, a register that is not of its type where it comes
//!    from the frame (a landing, after the interpreter ran) returns
//!    `At(pc)` with the mark `LEFT_ON_A_GUESS` in the context's flags
//!    ([`Emit::leave_on_a_guess`]): at a landing with nothing written,
//!    after a guarded instruction with every register that is in a
//!    machine register and is read again written back, and the one
//!    that failed left as the instruction wrote it. The pc is an instruction boundary with
//!    nothing run at it, so no `steps` the body counted is counted
//!    again.
//! 3. **A way back in.** The first pc of each native loop is a resume
//!    point of such a body ([`Plan::with_loop_resumes`]): after a
//!    leave the body is entered again there, and runs the first turn
//!    that starts with every register it holds there and reads again
//!    of its type.
//!
//! And two more, which keep a held guess from costing more than the
//! test it replaces:
//!
//! 4. **Only what is read again is compared.** A register nobody reads
//!    before it is written ([`Emit::unread`]) is not compared where the
//!    body takes the frame, as it is not stored: a value that owns
//!    memory there is freed, after every compare.
//! 5. **The plan is made from the guessed types** ([`plan::Held`]): an
//!    instruction on held registers is weighed as the proven form it
//!    is compiled as, and each guarded result with its guard. So a
//!    profile can change which loops are machine code, under
//!    [`Rule::Loops`]; a nest of loops that holds a loop left to the
//!    interpreter is planned as with no profile.
//!
//! No register is held on a guess in a function with a `try` or a
//! burn, and none that carries a captured cell. With a
//! profile that gives no register a guess the body is the one the
//! operand guesses alone give.
//!
//! ## Determinism
//!
//! Functions are compiled in their module pre-order index, nothing
//! here holds an unordered map, and Cranelift is fed the same IR on
//! every host. The emitted code is a function of the module, the rule,
//! the mode, the target and the profile, and of nothing else.

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use cig_native::profile::Profile;
use cig_native::{value, Arch, Body, Placed, Rule, Stop};
use cigscript::cig_bytecode::instr::{decode_table, DecodedInstr};
use cigscript::cig_bytecode::module::{Constant, Function as BcFunction, Module as BcModule};
use cigscript::cig_bytecode::opcode::Op;
use cigscript::cig_bytecode::{Operand, Verified};

use crate::alone;
use crate::backend::{Backend, Fault, For, Made};
use crate::behind::Behind;
use crate::calls::Smalls;
use crate::entries::Entries;
use crate::flow::{self, Flow};
use crate::guess::{self, Records, Sites};
use crate::ir::{
    types, Block, Builder, FloatCC, Func, IntCC, Sig, Signature, Slot, Type, Value, Variable,
    ADDRESS,
};
use crate::keeper;
use crate::live::{self, Live};
use crate::many;
use crate::marks::{self, Marks};
use crate::names::{self, Named};
use crate::numbers;
use crate::often::{Called, Functions, Often};
use crate::ops::{self, Answer};
use crate::paths::{self, Access, Loan, Path, Paths, Root};
use crate::pays;
use crate::plan::{self, By, Class, How, Plan, Weight};
use crate::pushes::{self, Adds, Pushed, Pushes};
use crate::splice::{self, At, Bares, Captured, Lent as LentArgument, Spliced};
use crate::together::{self, Calls, Planned, Site, Then, Together};
use crate::types::{self as typed, Ty, Types};
use crate::unstored::{Loop, Step, Unstored};
use crate::Error;

mod blocks;
mod called;
mod entry_calls;
mod in_place;
mod on_numbers;
mod texts;
mod walk;

pub(crate) use called::Entered;

const CTX_STEPS_LEFT: i32 = cig_native::layout::CONTEXT_STEPS_LEFT as i32;
const CTX_FLAGS: i32 = cig_native::layout::CONTEXT_FLAGS as i32;
const CTX_FRAME: i32 = cig_native::layout::CONTEXT_FRAME as i32;
const CTX_HELPERS: i32 = cig_native::layout::CONTEXT_HELPERS as i32;
const CTX_WITHIN: i32 = cig_native::layout::CONTEXT_WITHIN as i32;
const HLP_RUN: i32 = cig_native::layout::HELPERS_RUN as i32;
const HLP_AGAIN: i32 = cig_native::layout::HELPERS_AGAIN as i32;
const HLP_LIST: i32 = cig_native::layout::HELPERS_LIST as i32;
const HLP_PUSH: i32 = cig_native::layout::HELPERS_PUSH as i32;
use cig_native::layout::{PUSH_CONSTANT, PUSH_NOWHERE, PUSH_SHARED};
use cig_native::layout::{WAY_BITS, WAY_SIZE, WAY_SPREAD};
const HLP_COPY: i32 = cig_native::layout::HELPERS_COPY as i32;
const HLP_CLEAR: i32 = cig_native::layout::HELPERS_CLEAR as i32;
const HLP_FIELDS: i32 = cig_native::layout::HELPERS_FIELDS as i32;
const HLP_QUICK: i32 = cig_native::layout::HELPERS_QUICK as i32;
const HLP_LOOK: i32 = cig_native::layout::HELPERS_LOOK as i32;
const HLP_CAPTURED: i32 = cig_native::layout::HELPERS_CAPTURED as i32;
const HLP_RUN_IN: i32 = cig_native::layout::HELPERS_RUN_IN as i32;
const HLP_AGAIN_IN: i32 = cig_native::layout::HELPERS_AGAIN_IN as i32;
const HLP_QUICK_IN: i32 = cig_native::layout::HELPERS_QUICK_IN as i32;
const HLP_WHICH: i32 = cig_native::layout::HELPERS_WHICH as i32;
const HLP_CAPTURED_IN: i32 = cig_native::layout::HELPERS_CAPTURED_IN as i32;
const HLP_NEW_MAP: i32 = cig_native::layout::HELPERS_NEW_MAP as i32;
const HLP_NEW_LIST: i32 = cig_native::layout::HELPERS_NEW_LIST as i32;
const HLP_LET_GO: i32 = cig_native::layout::HELPERS_LET_GO as i32;
const HLP_REPEATED: i32 = cig_native::layout::HELPERS_REPEATED as i32;
const HLP_COMPARES: i32 = cig_native::layout::HELPERS_COMPARES as i32;
const HLP_BUILTIN: i32 = cig_native::layout::HELPERS_BUILTIN as i32;
const HLP_AT_KEY: i32 = cig_native::layout::HELPERS_AT_KEY as i32;
const HLP_MAKE_ROOM: i32 = cig_native::layout::HELPERS_MAKE_ROOM as i32;
const HLP_NEW_FUNCTION: i32 = cig_native::layout::HELPERS_NEW_FUNCTION as i32;
const HLP_ITEM_OF: i32 = cig_native::layout::HELPERS_ITEM_OF as i32;
const HLP_NEW_FLAT: i32 = cig_native::layout::HELPERS_NEW_FLAT as i32;
const HLP_SETTLES: i32 = cig_native::layout::HELPERS_SETTLES as i32;
const HLP_APPEND: i32 = cig_native::layout::HELPERS_APPEND as i32;
const HLP_PUT_OVER: i32 = cig_native::layout::HELPERS_PUT_OVER as i32;
const HLP_MADE_PLAIN: i32 = cig_native::layout::HELPERS_MADE_PLAIN as i32;
const CTX_LEFT: i32 = cig_native::layout::CONTEXT_LEFT as i32;
/// In a field instruction's site cell: the shape, and the distance of the
/// field's value from the map's first.
const SITE_SHAPE: i32 = cig_native::layout::FIELD_SHAPE as i32;
const SITE_OFFSET: i32 = cig_native::layout::FIELD_OFFSET as i32;
const SITE_FROM: i32 = cig_native::layout::FIELD_FROM as i32;
const CTX_RIGHT: i32 = cig_native::layout::CONTEXT_RIGHT as i32;
const CTX_WAYS: i32 = cig_native::layout::CONTEXT_WAYS as i32;
/// The row of the texts of one byte, or null ([`cig_native::Context::letters`]).
const CTX_LETTERS: i32 = cig_native::layout::CONTEXT_LETTERS as i32;
const WAY_SITE: i32 = cig_native::layout::WAY_SITE as i32;
const WAY_CELL: i32 = cig_native::layout::WAY_CELL as i32;
// The 64-bit layout, whatever the host: the code made here is x86-64 or
// aarch64 code, and a constant taken from this build's own types would
// be another layout on a 32-bit host (#132). CI checks this crate for
// armv7, where such a constant fails here.
const _: () = {
    assert!(CTX_STEPS_LEFT == 0);
    assert!(CTX_FLAGS == 20);
    assert!(CTX_FRAME == 40);
    assert!(CTX_HELPERS == 48);
    assert!(CTX_WITHIN == 68);
    assert!(HLP_RUN == 0);
    assert!(HLP_AGAIN == 16);
    assert!(HLP_LIST == 8);
    assert!(HLP_PUSH == 24);
    assert!(HLP_COPY == 32);
    assert!(HLP_CLEAR == 40);
    assert!(HLP_FIELDS == 48);
    assert!(HLP_QUICK == 56);
    assert!(HLP_LOOK == 72);
    assert!(HLP_CAPTURED == 80);
    assert!(HLP_RUN_IN == 88);
    assert!(HLP_AGAIN_IN == 96);
    assert!(HLP_QUICK_IN == 104);
    assert!(HLP_WHICH == 112);
    assert!(HLP_CAPTURED_IN == 120);
    assert!(HLP_NEW_MAP == 136);
    assert!(HLP_NEW_LIST == 144);
    assert!(HLP_LET_GO == 152);
    assert!(HLP_REPEATED == 160);
    assert!(HLP_COMPARES == 168);
    assert!(HLP_BUILTIN == 176);
    assert!(HLP_AT_KEY == 184);
    assert!(HLP_MAKE_ROOM == 192);
    assert!(HLP_NEW_FUNCTION == 200);
    assert!(CTX_LEFT == 24);
    assert!(CTX_RIGHT == 32);
};

/// The widest counted loop the interpreter runs (`range_fits`): a wider
/// one is the interpreter's to refuse.
const MAX_TURNS: i64 = 10_000_000;

/// How a body keeps its registers.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    /// Every register stays in the frame and is read with its tag.
    Frame,
    /// As [`Mode::Frame`], and each instruction first compares the tag
    /// of every register it reads or writes with what the type pass
    /// proved of it, returning `Defect(pc)` on a mismatch. It is how the
    /// pass is held to the VM's real registers.
    Checked,
    /// A register the type pass proves to be an int, a float or a bool
    /// is held in a machine register.
    Promoted,
    /// As [`Mode::Promoted`], and wherever a held register is not
    /// written to the frame because its place has its value already
    /// ([`crate::unstored`]), the place is compared with the machine
    /// register, returning `Defect(pc)` when they differ. It is how that
    /// pass is held to a real frame. Before each store of a number, the
    /// place is looked at too: one that holds a value which owns memory
    /// is a `Defect(pc)`, since the store would leak it.
    Audited,
    /// What ships: a body is made from a picture of its frame that knows each
    /// register's value ([`walk`]). A function that has something in it which that
    /// has no form for is made as in [`Mode::Promoted`].
    Walked,
    /// As [`Mode::Walked`], and what the picture says is looked at where it is
    /// used: that a register's place in the frame has its value, or owns nothing;
    /// that a list or a map that was asked is still as it was. The body stops with
    /// `Defect(pc)` where it isn't so. A function that has no form is made as in
    /// [`Mode::Audited`]. It is how the picture is held to the memory it is of.
    WalkedAudited,
    /// As [`Mode::Walked`], and the questions say no that have a register hold what it is lent
    /// before something goes ([`walk::holders`]). Then it has to be held where that goes for good,
    /// whatever the picture says: a wrong answer may cost time, and nothing else.
    HeldLate,
    /// The same, and they say yes.
    HeldEarly,
}

impl Mode {
    /// How the bodies are made that a build ships.
    pub const SHIPS: Mode = Mode::Walked;

    /// Whether registers of known type are held in machine registers.
    pub(crate) fn holds(self) -> bool {
        !matches!(self, Mode::Frame | Mode::Checked)
    }

    /// Whether a function is made from a picture of its frame, where it can be.
    fn walks(self) -> bool {
        self.one_by_one() != self
    }

    /// What the questions say that have a register hold something early, if they aren't asked.
    fn holds_early(self) -> Option<bool> {
        match self {
            Mode::HeldLate => Some(false),
            Mode::HeldEarly => Some(true),
            _ => None,
        }
    }

    /// How a function is made that can't be.
    fn one_by_one(self) -> Mode {
        match self {
            Mode::Walked | Mode::HeldLate | Mode::HeldEarly => Mode::Promoted,
            Mode::WalkedAudited => Mode::Audited,
            mode => mode,
        }
    }
}

/// What a function's line in the report begins a clause with where its body
/// was made the plainer of two ways the back end has
/// ([`crate::backend::Backend::compile_to_keep`]); what was refused follows.
pub const SECOND_WAY: &str = "made the second way, each variable with a register of its own";

/// The same where the body isn't made from a picture of its frame, as nearly every one is
/// ([`Mode::Walked`]): the walk refused the function, or the back end what the walk had made of
/// it, or that took more than a body may. Why follows.
pub const OLDER_WAY: &str = "made the older way, with no picture of its frame";

/// The same where the bytecode would go on somewhere without a function that it has there
/// ([`Spliced::lacks`]). Both ways go by what was put together, so the function is made with none
/// of its calls in place, where nothing can be missing. What it would miss follows.
pub const ALONE_WAY: &str = "made with no other function in it";

/// One function's outcome: whether it got a body, and how big that body
/// is; or why it did not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BodyOutcome {
    /// The function's index in the bytecode module (0 is the top level).
    pub func: u32,
    /// `true` when the function has a body in [`Bodies::code`].
    pub compiled: bool,
    /// Why it has no body; empty when it does.
    pub why: String,
    /// The body's length in bytes. 0 when nothing was compiled.
    pub code_bytes: u32,
    /// How many of the function's instructions are machine code in the
    /// body, and how many it has in all.
    pub inline: (u32, u32),
    /// The pcs of the instructions that are machine code in the body,
    /// ascending: what the plan gave an inline form to. Empty when
    /// nothing was compiled.
    pub native: Vec<u32>,
    /// The plan weighed the function (its loops, and for any function
    /// but the top level its straight code) and left all of it to the
    /// bytecode: none would run faster as machine code.
    pub weighed: bool,
    /// What the profile's marks took from this build of the function
    /// ([`crate::marks`]), a clause each: a register held on no guess
    /// where one left, a closed point's region compiled with no guess
    /// or left to the interpreter, every guess after two lost builds.
    /// And a clause that begins with [`SECOND_WAY`] where the body was made
    /// the back end's plainer way, or with [`OLDER_WAY`] or [`ALONE_WAY`]. Empty with no
    /// profile and no such body, and where no mark took anything.
    pub narrowed: Vec<String>,
    /// The pcs of the calls that are written in place in the body, ascending:
    /// a small function's machine code where its `callf` was
    /// ([`crate::calls`]). Empty when nothing was compiled.
    pub in_place: Vec<u32>,
    /// The pcs at which the body takes runs at their word, ascending: they met
    /// one kind of thing there, and it leaves with any other
    /// ([`Records::of_runs`]). Those of calls in place aren't among them.
    pub lean: Vec<u32>,
}

/// What [`bodies`] gives back: the bodies' machine code, each body's
/// row (an offset into this code and the function's resume points), the
/// rule the build used, and the report.
#[derive(Debug, Clone)]
pub struct Bodies {
    /// The machine the code is for.
    pub arch: Arch,
    /// What divides each body's offset.
    align: usize,
    /// Every body one after another, each starting on an instruction
    /// boundary.
    pub code: Vec<u8>,
    /// One row per body, `func` strictly ascending; `offset` is into
    /// `code`.
    pub bodies: Vec<Body>,
    /// Which rule the build used.
    pub rule: Rule,
    /// One outcome per function of the module, in pre-order.
    pub report: Vec<BodyOutcome>,
    /// What the plan weighed of each function that has a body, by the
    /// function's index: what a body's saving is read from
    /// ([`crate::pays`]).
    pub(crate) rings: BTreeMap<u32, Vec<plan::Ring>>,
    /// The functions the plan gives a body that the rule of volume
    /// turned away before any code was made ([`Worth`]).
    pub(crate) unweighed: BTreeSet<u32>,
    /// Where the calls go that the bodies make.
    pub(crate) calls: pays::ByBodies,
}

impl Bodies {
    /// No body: what a section without bodies is made with.
    pub fn none(arch: Arch) -> Bodies {
        Bodies {
            arch,
            align: arch.code_align() as usize,
            code: Vec::new(),
            bodies: Vec::new(),
            rule: Rule::None,
            report: Vec::new(),
            rings: BTreeMap::new(),
            unweighed: BTreeSet::new(),
            calls: pays::ByBodies::default(),
        }
    }

    /// The bodies of the functions `kept` holds and no other, each
    /// one's bytes as they are here: a body's code names nothing
    /// outside itself, so leaving one out changes no byte of another.
    /// The outcome of a function that loses its body says `why(func)`.
    pub(crate) fn only(self, kept: &BTreeSet<u32>, why: impl Fn(u32) -> String) -> Bodies {
        let align = self.align;
        let mut code = Vec::with_capacity(self.code.len());
        let mut bodies = Vec::with_capacity(self.bodies.len());
        let bytes: BTreeMap<u32, u32> = self
            .report
            .iter()
            .filter(|o| o.compiled)
            .map(|o| (o.func, o.code_bytes))
            .collect();
        for body in self.bodies {
            if !kept.contains(&body.func) {
                continue;
            }
            let from = body.offset as usize;
            let len = bytes.get(&body.func).copied().unwrap_or(0) as usize;
            let own = self.code.get(from..from + len).unwrap_or(&[]);
            while !code.len().is_multiple_of(align) {
                code.push(0);
            }
            let offset = code.len() as u32;
            code.extend_from_slice(own);
            bodies.push(Body { offset, ..body });
        }
        while !code.len().is_multiple_of(align) {
            code.push(0);
        }
        let report = self
            .report
            .into_iter()
            .map(|o| match o.compiled && !kept.contains(&o.func) {
                true => BodyOutcome {
                    compiled: false,
                    why: why(o.func),
                    code_bytes: 0,
                    inline: (0, 0),
                    native: Vec::new(),
                    weighed: false,
                    in_place: Vec::new(),
                    ..o
                },
                false => o,
            })
            .collect();
        Bodies {
            arch: self.arch,
            align,
            code,
            bodies,
            rule: self.rule,
            report,
            rings: self.rings,
            unweighed: self.unweighed,
            calls: self.calls,
        }
    }

    /// Put the bodies into `section`, after the code it holds: each
    /// body's offset is moved by that code's length, and the section's
    /// rule becomes this one's.
    pub fn join(self, section: &mut cig_native::Section) -> Result<(), Error> {
        let align = self.align;
        while !section.code.len().is_multiple_of(align) {
            section.code.push(0);
        }
        let base = u32::try_from(section.code.len()).map_err(|_| Error::BodyTooMany {
            what: "bytes of code",
            count: section.code.len(),
        })?;
        section.code.extend_from_slice(&self.code);
        for mut b in self.bodies {
            b.offset = b.offset.checked_add(base).ok_or(Error::BodyTooMany {
                what: "bytes of code",
                count: section.code.len(),
            })?;
            section.bodies.push(b);
        }
        section.rule = self.rule;
        Ok(())
    }
}

/// Compile a body for every function of `module` the rule gives one,
/// with registers of proven type held in machine registers.
pub fn bodies(module: &BcModule, rule: Rule, arch: impl Into<For>) -> Result<Bodies, Error> {
    bodies_as(module, rule, arch, Mode::SHIPS)
}

/// [`bodies`], keeping registers as `mode` says.
///
/// The functions are taken in pre-order from the top level (index 0).
/// A function the rule covers gets a body unless its body's frame would
/// be larger than [`cig_native::MAX_BODY_FRAME`], or it holds an
/// instruction the generator has no answer for (`ops::answer`): then it
/// has no row, and its outcome says so.
pub fn bodies_as(
    module: &BcModule,
    rule: Rule,
    arch: impl Into<For>,
    mode: Mode,
) -> Result<Bodies, Error> {
    bodies_from(module, rule, arch, mode, None)
}

/// [`bodies_as`], with guesses compiled from `profile`: what earlier
/// runs of this module saw at its arithmetic, comparison and index
/// instructions ([`crate::guess`]). In every mode a site whose record
/// gives one gets an operand guess; in [`Mode::Promoted`] a register
/// whose readers saw one type is also held on it (the module's doc,
/// "Registers held on a guess").
///
/// With no profile the bodies are [`bodies_as`]' own, byte for byte. A
/// profile changes code, and adds a resume point at the first pc of
/// each native loop of a body that holds a register on a guess. Which
/// functions get a body and the report's reasons are the same.
///
/// The profile is a hint and is not held to the module here: every
/// guess is behind a test, so one of another module costs calls of the
/// runtime and nothing else. The caller that must refuse such a
/// profile compares [`Profile::module`] with the module's hash.
pub fn bodies_from(
    module: &BcModule,
    rule: Rule,
    arch: impl Into<For>,
    mode: Mode,
    profile: Option<&Profile>,
) -> Result<Bodies, Error> {
    let functions = functions(module).after(profile);
    let of = Source::of(module, &functions, profile);
    bodies_but(of, rule, arch.into(), mode, Frames::NONE)
}

/// What is known of the frames there will be, by their function's index in
/// the module.
#[derive(Clone, Copy)]
pub(crate) struct Frames<'a> {
    /// There will be none: every call of these in the module goes to a typed
    /// entry ([`crate::qualify::entered`]). A body would be entered by
    /// nothing, so they get none.
    pub entered: &'a BTreeSet<u32>,
    /// There is one now, in a run that goes on while the code is made: these
    /// get a body with a way in at each native loop's first pc, whether a
    /// guess is held or not. The frame is somewhere in a loop, on bytecode,
    /// and that is where it can go over (cig-script's decision 0015).
    pub running: &'a BTreeSet<u32>,
    /// The typed entries that lie beside the bodies, which these call where a
    /// call fits one.
    pub typed: &'a Entries,
    /// The profile is of what a file declares, not of a run
    /// (`cigcompile::declared`): it says what types operands are declared
    /// to have, and nothing of where a run went or how often. So nothing
    /// is taken from its having no record somewhere: a function is
    /// planned as with no profile ([`Stands::seen`]), and the guesses its
    /// records give are compiled into that plan.
    pub declared: bool,
    /// The code is for a run that may leave a body at any step, and then has to get back into
    /// it (`cig run`: cig-script's decision 0017, and what its interface 18 asks): each body
    /// has a way in at each native loop's first pc. So a loop without one is the bytecode's.
    /// A compiled program's bodies are left on a guess, or not at all.
    pub is_left: bool,
}

/// No function, for [`Frames`].
static NOBODY: BTreeSet<u32> = BTreeSet::new();

impl Frames<'static> {
    /// Nothing is known.
    pub(crate) const NONE: Frames<'static> = Frames {
        entered: &NOBODY,
        running: &NOBODY,
        typed: &Entries::NONE,
        declared: false,
        is_left: false,
    };
}

/// What bodies are made of: a module, its functions, and a profile of its runs. Whoever plans
/// them more than once has what is worked out of these once.
#[derive(Clone, Copy)]
pub(crate) struct Source<'a, 'f> {
    pub module: &'a BcModule,
    pub functions: &'a Functions<'f>,
    pub profile: Option<&'a Profile>,
    /// How often everything runs by the profile, where somebody has asked for it already.
    pub volumes: Option<&'a pays::Volumes>,
}

impl<'a, 'f> Source<'a, 'f> {
    /// `functions` are those of `module`, [`Functions::after`] the runs that made `profile`.
    pub(crate) fn of(
        module: &'a BcModule,
        functions: &'a Functions<'f>,
        profile: Option<&'a Profile>,
    ) -> Source<'a, 'f> {
        debug_assert!(
            functions.are_after(profile),
            "nobody told them of the marks"
        );
        Source {
            module,
            functions,
            profile,
            volumes: None,
        }
    }
}

/// [`bodies_from`], with what is known of the `frames`: the outcome of a
/// function that has no body for it says so.
pub(crate) fn bodies_but(
    of: Source<'_, '_>,
    rule: Rule,
    to: For,
    mode: Mode,
    frames: Frames<'_>,
) -> Result<Bodies, Error> {
    bodies_knowing(of, rule, to, mode, &ops::answer, frames, None)
}

/// [`bodies_but`], compiling only the bodies `worth` says are worth
/// it ([`Worth`]). A function it turns away has no body, its outcome
/// says so, and it is among [`Bodies::unweighed`] with what the plan
/// weighed of it.
pub(crate) fn bodies_worth(
    of: Source<'_, '_>,
    to: For,
    mode: Mode,
    frames: Frames<'_>,
    worth: Worth<'_>,
) -> Result<Bodies, Error> {
    let knows = &ops::answer;
    bodies_knowing(of, Rule::Loops, to, mode, knows, frames, Some(worth))
}

/// The functions of `module` in the order the VM numbers them.
pub(crate) fn functions(module: &BcModule) -> Functions<'_> {
    Functions::of(enumerate_functions(module))
}

/// The instructions one call of each function of `module` runs
/// ([`plan::run_of`]), by the function's index. A function that does
/// not decode is not listed.
pub(crate) fn runs(module: &BcModule) -> BTreeMap<u32, u32> {
    enumerate_functions(module)
        .iter()
        .zip(0u32..)
        .filter_map(|(f, func)| {
            let (_, code) = decode_table(&f.instrs).ok()?;
            Some((func, plan::run_of(&code)))
        })
        .collect()
}

/// [`bodies_as`], with every opcode of `declined` taken for one the
/// generator has no answer for.
///
/// It is how the tests hold the decline to instructions the generator
/// does compile: a function that holds one of them gets no body, its
/// outcome names the first such instruction, and every other function
/// gets the body [`bodies_as`] gives it. With `declined` empty it is
/// [`bodies_as`].
pub fn bodies_declining(
    module: &BcModule,
    rule: Rule,
    arch: impl Into<For>,
    mode: Mode,
    declined: &[Op],
) -> Result<Bodies, Error> {
    let knows = |op: Op| match declined.contains(&op) {
        true => Answer::Declined,
        false => ops::answer(op),
    };
    let functions = functions(module);
    let of = Source::of(module, &functions, None);
    bodies_knowing(of, rule, arch.into(), mode, &knows, Frames::NONE, None)
}

/// [`bodies_from`], with `knows` as the list of opcodes the generator
/// has an answer for ([`ops::answer`], but in a test of the decline),
/// and with `worth` asked of every planned body where there is one
/// ([`Worth`]).
fn bodies_knowing(
    of: Source<'_, '_>,
    rule: Rule,
    to: For,
    mode: Mode,
    knows: &dyn Fn(Op) -> Answer,
    frames: Frames<'_>,
    worth: Option<Worth<'_>>,
) -> Result<Bodies, Error> {
    let verified = cfg!(debug_assertions) || mode != Mode::SHIPS;
    let back_end = to.back_end(verified)?;
    let arch = to.arch;
    let align = back_end.round().max(arch.code_align() as usize);
    let behind = Behind::new(&*back_end, mode == Mode::WalkedAudited).map_err(Error::Keeper)?;
    let target = Target {
        back_end: &*back_end,
        behind: &behind,
    };
    let fns = of.functions;
    let records = Records::of(of.profile);
    let records = match frames.declared {
        true => records,
        false => records.of_runs(fns),
    };
    let captured_twice = captured_twice(of.module);
    let mut code = Vec::<u8>::new();
    let mut rows = Vec::<Body>::new();
    let mut report = Vec::<BodyOutcome>::with_capacity(fns.len());
    let mut rings = BTreeMap::new();
    let mut unweighed = BTreeSet::new();

    let worth_it = |func: u32, rings: &[plan::Ring]| worth.is_none_or(|worth| worth(func, rings));
    let of = Settling {
        of,
        fns,
        rule,
        mode,
        records: &records,
        knows,
        frames: &frames,
        captured_twice: &captured_twice,
        worth: &worth_it,
    };
    let (callees, each) = of.laid_out(frames.typed);
    let mut calls = pays::ByBodies::default();
    if let Some(together) = &callees.together {
        calls.enter = together.enters.clone();
    }

    // One function's code hangs on no other's from here on, so they are made side by
    // side. What came of them is looked at in their order, as if one had been made
    // after the other.
    let work = fns.iter().zip(&each).filter(|(_, laid)| laid.is_ok());
    let threads = many::threads(work.map(|(f, _)| f.instrs.len()).sum());
    let each = many::each(each, threads, |n, laid| {
        let (flow, own) = laid?;
        let func = n as u32;
        let worth_it = |rings: &[plan::Ring]| worth_it(func, rings);
        let seldom = own.called <= Called::Seldom;
        let compile = |own: Laid| {
            compile_one(
                fns[n], func, &flow, &callees, &records, &target, mode, own, &worth_it,
            )
        };
        // A function that is not made by its picture has no builtin's walk in it, and none of the
        // script's own that leaves something out. Without those of its own there can still be some in
        // the functions that it has in place: then it has none in place.
        let walks = callees.bares.walks(func).map(|(pc, _)| pc);
        let own_walks = callees.bares.walks_of_its_own(func).map(|(pc, ..)| pc);
        let walks: BTreeSet<u32> = walks.chain(own_walks).collect();
        let without = (!own.placed.is_empty()).then(|| own.clone());
        let is_left = |one: &Result<_, NoBody>| matches!(one, Err(NoBody::Left(why)) if why == splice::NO_WALK);
        let mut one = compile(own);
        if let Some(mut without) = without.filter(|_| is_left(&one)) {
            without.placed.retain(|pc| !walks.contains(pc));
            one = compile(without.clone());
            if is_left(&one) {
                without.placed.clear();
                one = compile(without);
            }
        }
        Ok::<_, String>((one, seldom))
    });

    for (func, made) in (0u32..).zip(each) {
        let left = |why: String| BodyOutcome {
            func,
            compiled: false,
            why,
            code_bytes: 0,
            inline: (0, 0),
            native: Vec::new(),
            weighed: false,
            narrowed: Vec::new(),
            in_place: Vec::new(),
            lean: Vec::new(),
        };
        let top = func == 0;
        let (one, seldom) = match made {
            Ok(made) => made,
            Err(why) => {
                report.push(left(why));
                continue;
            }
        };
        let (made, narrowed) = match one {
            Ok((Some(c), narrowed)) if c.unweighed => {
                report.push(BodyOutcome {
                    narrowed,
                    ..left(UNWEIGHED.to_string())
                });
                rings.insert(func, c.rings);
                unweighed.insert(func);
                continue;
            }
            Ok((Some(c), narrowed)) => (c, narrowed),
            // The plan found nothing that machine code would run faster.
            Ok((None, narrowed)) => {
                let why = match top {
                    true => "none of its loops would run faster as machine code",
                    false if seldom => {
                        "it is called seldom, and no loop of it would run faster as machine code"
                    }
                    false => "it would not run faster as machine code",
                };
                report.push(BodyOutcome {
                    weighed: true,
                    narrowed,
                    ..left(why.to_string())
                });
                continue;
            }
            Err(NoBody::Left(why)) => {
                report.push(left(why));
                continue;
            }
            Err(NoBody::Refused(why)) => return Err(Error::BodyRefused { func, why }),
        };
        if made.frame_bytes > cig_native::MAX_BODY_FRAME {
            report.push(left(format!(
                "its body's frame is larger than {} bytes",
                cig_native::MAX_BODY_FRAME
            )));
            continue;
        }
        if let Some(t) = made.traps.first() {
            return Err(Error::BodyTrap {
                func,
                what: t.clone(),
            });
        }
        if let Some(r) = made.stray_relocs.first() {
            return Err(Error::BodyStrayReloc {
                func,
                what: r.clone(),
            });
        }
        while !code.len().is_multiple_of(align) {
            code.push(0);
        }
        let offset = u32::try_from(code.len()).map_err(|_| Error::BodyTooMany {
            what: "bytes of body code",
            count: code.len(),
        })?;
        code.extend_from_slice(&made.code);
        rows.push(Body {
            func,
            offset,
            resumes: made.resumes,
            calls: made.calls,
        });
        rings.insert(func, made.rings);
        let in_place: BTreeSet<u32> = made.in_place.iter().copied().collect();
        calls.in_place.insert(func, in_place);
        calls.to_entries.insert(func, made.to_entries);
        report.push(BodyOutcome {
            func,
            compiled: true,
            why: String::new(),
            code_bytes: made.code.len() as u32,
            inline: made.inline,
            native: made.native,
            weighed: false,
            narrowed,
            in_place: made.in_place,
            lean: made.lean,
        });
    }
    while !code.len().is_multiple_of(align) {
        code.push(0);
    }
    Ok(Bodies {
        arch,
        align,
        code,
        bodies: rows,
        rule,
        report,
        rings,
        unweighed,
        calls,
    })
}

/// What the bodies of a module are settled from, all of them before one is made.
struct Settling<'a, 'f> {
    of: Source<'a, 'f>,
    fns: &'a Functions<'f>,
    rule: Rule,
    mode: Mode,
    records: &'a Records<'a>,
    knows: &'a dyn Fn(Op) -> Answer,
    frames: &'a Frames<'a>,
    captured_twice: &'a BTreeSet<u32>,
    worth: &'a dyn Fn(u32, &[plan::Ring]) -> bool,
}

impl<'f> Settling<'_, 'f> {
    /// Each function with its flow, laid out by the plan it has among the
    /// others ([`plan_together`]), or why it gets no body whatever is planned.
    /// And what each is where another calls it, with the ones that begin in machine code.
    #[allow(clippy::type_complexity)]
    fn laid_out(&self, typed: &Entries) -> (Callees<'f>, Vec<Result<(Flow, Laid), String>>) {
        let often = self.often();
        let reach = self.fns.reach();
        let told = (reach, self.seen());
        let mut callees = Callees::of(self.fns, self.records, self.mode, typed, told);
        let is_unused = |func: u32| match &often {
            Some(often) => func != 0 && !self.seen() && often.called(func) == Called::Never,
            None => false,
        };
        let mut known = std::mem::take(&mut callees.known);
        let may = |(func, f): (u32, &&BcFunction)| match is_unused(func) {
            true => Err("nothing in the program calls it".to_string()),
            false => self.may_have_a_body(f, func, &callees, known.remove(&func)),
        };
        let each: Vec<Result<May, String>> = (0u32..).zip(self.fns.iter()).map(may).collect();
        let (mut plans, together) = match &often {
            Some(often) => self.plan_together(&each, &callees, often),
            None => (each_alone(self.rule, &each), None),
        };
        callees.together = together;
        let laid = |(func, may): (u32, Result<May, String>)| {
            let May { flow, looked } = may?;
            let planned = plans.remove(&func).ok_or("nothing was planned for it")?;
            Ok((flow, looked.laid(planned)))
        };
        let each = (0u32..).zip(each).map(laid).collect();
        (callees, each)
    }

    /// A profile of runs says where they came, whatever the program's shape
    /// says. One of declared types says nothing of that.
    fn seen(&self) -> bool {
        self.of.profile.is_some() && !self.frames.declared
    }

    /// How often a run comes to each place, for a rule that weighs.
    fn often(&self) -> Option<Often> {
        let profile = self.of.profile.filter(|profile| profile.quantum != 0);
        (self.rule == Rule::Loops).then(|| match (profile, self.of.volumes) {
            (Some(_), Some(volumes)) => volumes.often(self.fns),
            (Some(profile), None) => pays::Volumes::of(self.fns, profile).often(self.fns),
            (None, _) => Often::guessed(self.fns),
        })
    }
}

/// A function that may get a body, with what every plan of it reads.
struct May {
    flow: Flow,
    looked: Looked,
}

impl Settling<'_, '_> {
    /// Function `func`, `f`, as far as it is known before anything is planned, or
    /// why it gets no body whatever the plan would be. `known` is what somebody has
    /// found out of it already.
    fn may_have_a_body(
        &self,
        f: &BcFunction,
        func: u32,
        callees: &Callees,
        known: Option<Known>,
    ) -> Result<May, String> {
        let (rule, mode, records) = (self.rule, self.mode, self.records);
        let frames = self.frames;
        let undecoded = |e: String| format!("the function does not decode: {e}");
        let (_, code) = decode_table(&f.instrs).map_err(|e| undecoded(format!("{e:?}")))?;
        let flow = callees.known_to(f, func, &code, flow::flow(f).map_err(undecoded)?);
        if rule == Rule::None {
            return Err("the rule gives no function a body".to_string());
        }
        let runs = frames.running.contains(&func);
        // A profile of declared types is no run's: it has no record where
        // nobody declared a type, and that says nothing of a run.
        let seen = self.seen();
        if frames.entered.contains(&func) && !runs {
            return Err(
                "every call of it in the module goes to its typed entry, so it gets no body"
                    .to_string(),
            );
        }
        if self.captured_twice.contains(&func) {
            return Err("two of its captured variables may be one variable".to_string());
        }
        // An instruction the generator has no answer for: nothing of
        // the function is typed, planned or emitted, and the VM runs
        // its bytecode. Every pass below reads only opcodes the list
        // has classed.
        if let Some((pc, op)) = ops::declined(&code, self.knows) {
            return Err(format!(
                "it holds an instruction the generator does not know (`{}` at pc {pc})",
                op.mnemonic()
            ));
        }
        // The top level runs once: only its loops are weighed.
        let top = func == 0;
        if rule == Rule::Loops && top && flow.loop_heads.is_empty() {
            return Err("it has no loop".to_string());
        }
        let sites = records.sites(func);
        // What the profile says earlier builds of the function lost
        // (decision 0010, section 5). Three lost builds end it.
        let marks = records.marks(func);
        if marks.no_body() {
            return Err(format!(
                "{} builds of it lost, so it gets no body",
                marks.lost
            ));
        }
        let bare = callees.entered.contains_key(&func);
        let stands = Stands {
            top,
            is_left: runs || frames.is_left,
            seen,
            bare,
        };
        let known = known.unwrap_or_else(|| Known::of(f, &flow, &code, &sites, &marks, mode));
        let looked = Looked::at(f, &flow, code, mode, stands, &sites, known);
        Ok(May { flow, looked })
    }
}

/// A function's plan, and what it was told of the ones around it.
struct Chosen {
    plan: Plan,
    shut: BTreeSet<u32>,
    by_vm: u32,
    called: Called,
}

impl Chosen {
    /// With nothing known of the functions around it: whatever it calls begins
    /// in machine code, and the VM calls it.
    fn alone(looked: &Looked, rule: Rule, flow: &Flow) -> Chosen {
        let (shut, by_vm, called) = (BTreeSet::new(), plan::WHOLE, Called::Again);
        let told = Told {
            shut: &shut,
            by_vm,
            called,
        };
        Chosen {
            plan: looked.plan(rule, flow, &told),
            shut,
            by_vm,
            called,
        }
    }

    fn told(&self) -> Told<'_> {
        Told {
            shut: &self.shut,
            by_vm: self.by_vm,
            called: self.called,
        }
    }
}

/// The plan of each function by itself, under a rule that weighs nothing.
fn each_alone(rule: Rule, each: &[Result<May, String>]) -> BTreeMap<u32, Chosen> {
    let each = (0u32..).zip(each);
    let each = each.filter_map(|(func, may)| Some((func, may.as_ref().ok()?)));
    let chosen = each.map(|(func, may)| (func, Chosen::alone(&may.looked, rule, &may.flow)));
    chosen.collect()
}

impl Settling<'_, '_> {
    /// The plans of a module's functions, made for one another
    /// ([`crate::together`]).
    fn plan_together(
        &self,
        each: &[Result<May, String>],
        callees: &Callees,
        often: &Often,
    ) -> (BTreeMap<u32, Chosen>, Option<Together>) {
        let (fns, records, worth) = (self.fns, self.records, self.worth);
        let by_value: BTreeMap<(u32, u32), Vec<u32>> = records.callees().collect();
        let may = |func: u32| each.get(func as usize)?.as_ref().ok();
        // Where each function calls which.
        let goes = |func: u32, f: &BcFunction, d: &DecodedInstr| -> Vec<u32> {
            match d.op {
                Op::CALLF => f.callees.get(d.c as usize).copied().into_iter().collect(),
                Op::CALL => match by_value.get(&(func, d.pc)) {
                    Some(callees) => callees.clone(),
                    None => often.may_reach(func, d.pc).to_vec(),
                },
                Op::CALLM | Op::CALLM_L => often.may_reach(func, d.pc).to_vec(),
                _ => Vec::new(),
            }
        };
        // A profile of runs says where they came, whatever the shape says.
        let called = |func: u32, looked: &Looked| match looked.stands.seen {
            true => Called::Again,
            false => often.called(func),
        };
        let mut calls = Calls::default();
        let mut known: BTreeMap<u32, u64> = BTreeMap::new();
        for (func, f) in (0u32..).zip(fns.iter()) {
            let Ok((_, code)) = decode_table(&f.instrs) else {
                continue;
            };
            let looked = may(func).map(|may| &may.looked);
            let mut sites = Vec::new();
            for d in code.iter().flatten() {
                let to = goes(func, f, d);
                let is_apart = |looked: &Looked| {
                    called(func, looked) != Called::Again && looked.apart.contains(&d.pc)
                };
                let then = match looked.and_then(|looked| looked.class.get(&d.pc)) {
                    _ if looked.is_some_and(is_apart) => Then::Call,
                    Some(Class::Placed(_)) => Then::Written,
                    Some(Class::Small(_) | Class::Entry) => Then::Gone,
                    _ => Then::Call,
                };
                for callee in &to {
                    let times = often.at(func, d.pc) / to.len() as u64;
                    let all = known.entry(*callee).or_insert(0);
                    *all = all.saturating_add(times);
                    sites.push(Site {
                        pc: d.pc,
                        callee: *callee,
                        times,
                        then,
                    });
                }
            }
            // Also where it calls nobody: everyone is planned.
            calls.sites.insert(func, sites);
        }
        for func in 0..fns.len() as u32 {
            let sites = known.get(&func).copied().unwrap_or(0);
            let others = often.calls(func).saturating_sub(sites);
            calls.others.insert(func, others);
        }
        let can = |func: &u32| callees.entered.contains_key(func) && may(*func).is_some();
        let can: BTreeSet<u32> = (0..fns.len() as u32).filter(can).collect();
        let mut plans: BTreeMap<u32, Chosen> = BTreeMap::new();
        let settled = together::settle(can, &calls, |func, together| {
            let Some(may) = may(func) else {
                return Planned::default();
            };
            let f = fns[func as usize];
            let code = may.looked.code.iter().flatten();
            // Where most of what a call may reach begins there, it is taken to.
            let is_shut = |to: &[u32]| {
                let open = to.iter().filter(|callee| together.is_opened(**callee));
                2 * open.count() < to.len().max(1)
            };
            let called = called(func, &may.looked);
            let is_apart = |pc: u32| called != Called::Again && may.looked.apart.contains(&pc);
            let shut = |d: &&DecodedInstr| {
                let class = may.looked.class.get(&d.pc);
                let is_call = matches!(class, Some(Class::Called(_))) || is_apart(d.pc);
                is_call && is_shut(&goes(func, f, d))
            };
            let shut: BTreeSet<u32> = code.clone().filter(shut).map(|d| d.pc).collect();
            let told = Told {
                shut: &shut,
                by_vm: together.by_vm(func),
                called,
            };
            let plan = may.looked.plan(Rule::Loops, &may.flow, &told);
            let is_native = |pc: u32| plan.how(pc) == How::Native;
            let is_worth = !plan.resumes.is_empty() && worth(func, &plan.rings);
            let calls = |d: &&DecodedInstr| match d.op {
                Op::CALLF | Op::CALL => true,
                _ => calls_a_method(f, &may.flow, d),
            };
            let made = code.filter(calls).filter(|d| is_native(d.pc));
            let came = Planned {
                begins: is_worth && is_native(0),
                calls: match is_worth {
                    true => made.map(|d| d.pc).collect(),
                    false => BTreeSet::new(),
                },
            };
            let (by_vm, called) = (told.by_vm, told.called);
            let chosen = Chosen {
                plan,
                shut,
                by_vm,
                called,
            };
            plans.insert(func, chosen);
            came
        });
        (plans, Some(settled))
    }
}

/// Why a function the rule of volume turned away before any code was
/// made has no body ([`Worth`]).
pub(crate) const UNWEIGHED: &str =
    "by the profile's volume its machine code would save nothing a run";

/// What one function's build from a profile is made with, before any
/// code is: what [`built_from`] says of it. It is what a test holds a
/// build to that the code's bytes do not show (decision 0010, section
/// 5: which guesses, held registers and regions a profile's marks
/// took).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Built {
    /// The function's index in the bytecode module (0 is the top level).
    pub func: u32,
    /// The plan is asked for the function. `false` where it gets no
    /// body before that: three builds of it lost, the rule gives no
    /// function a body, it has no loop (the top level), it does not
    /// decode, or it holds an instruction the generator does not know.
    /// Everything below is then empty.
    pub asked: bool,
    /// The registers held on a guess, each one value of a register.
    pub held: Vec<HeldValue>,
    /// The pcs whose instruction gets an operand guess.
    pub guessed: Vec<u32>,
    /// The pcs whose instruction reads a register of a type that is a
    /// guess or rests on one (decision 0010, section 1): a held value,
    /// or what the pass derived through one. Where the guess goes, the
    /// instruction reads the register from the frame again, and may
    /// test it there.
    pub rests: Vec<u32>,
    /// The pcs of the closed points' regions: no guess is made there.
    pub closed: Vec<u32>,
    /// Of those, the pcs that are the interpreter's: no machine code
    /// and no resume point.
    pub interp: Vec<u32>,
    /// The pcs the plan gives machine code; none where it gives the
    /// function no body.
    pub native: Vec<u32>,
    /// The body's resume points; none where the function has no body.
    pub resumes: Vec<u32>,
    /// Of `native`, the pcs of the calls of small functions, each an inline
    /// form ([`crate::calls`]).
    pub in_place: Vec<u32>,
    /// The other calls that are written in place, and the ones inside of
    /// those: the rows of the body's tables ([`crate::splice`]).
    pub placed: Vec<Placed>,
    /// The pcs whose instruction makes a list of numbers or bools, or expects one, as far as the
    /// program and its runs say ([`crate::reach`]). Of a function that gets no body, too.
    pub flat: Vec<u32>,
}

/// One value of a register that a build holds on a guess
/// ([`Built::held`]). A register holds values of other types in other
/// statements, and each is held or not by itself; which instructions
/// write one value is read from the bytecode's flow alone, so the same
/// value is the same three fields whatever the profile says.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct HeldValue {
    /// The register.
    pub reg: u32,
    /// The call left the value there.
    pub entry: bool,
    /// The pcs of the instructions that write it, ascending.
    pub defs: Vec<u32>,
    /// The pcs it is held across: each instruction it reaches while it
    /// is still to be read. Where the body lands at one, or comes to
    /// one from the instruction that wrote the value, its guess is
    /// compared.
    pub across: Vec<u32>,
}

/// What each function of `module` is built from under `rule` and
/// `mode` with `profile` ([`Built`]), in pre-order: what
/// [`bodies_from`] decides before it makes code, with none made.
pub fn built_from(
    module: &BcModule,
    rule: Rule,
    mode: Mode,
    profile: Option<&Profile>,
) -> Vec<Built> {
    let fns = functions(module).after(profile);
    let records = Records::of(profile).of_runs(&fns);
    let captured_twice = captured_twice(module);
    let mut out = Vec::new();
    let of = Settling {
        of: Source::of(module, &fns, profile),
        fns: &fns,
        rule,
        mode,
        records: &records,
        knows: &ops::answer,
        frames: &Frames::NONE,
        captured_twice: &captured_twice,
        worth: &|_, _| true,
    };
    let (callees, each) = of.laid_out(&Entries::NONE);
    for ((func, f), laid) in (0u32..).zip(fns.iter()).zip(each) {
        let mut built = Built {
            func,
            asked: false,
            held: Vec::new(),
            guessed: Vec::new(),
            rests: Vec::new(),
            closed: Vec::new(),
            interp: Vec::new(),
            native: Vec::new(),
            resumes: Vec::new(),
            in_place: Vec::new(),
            placed: Vec::new(),
            flat: callees.reach.flat(func, f.instrs.len() as u32),
        };
        if let Ok((flow, laid)) = laid {
            built.asked = true;
            if laid.guessing {
                built.held = laid
                    .narrowed
                    .webs
                    .iter()
                    .map(|web| HeldValue {
                        reg: web.reg,
                        entry: web.entry,
                        defs: web.defs.clone(),
                        across: web.across.clone(),
                    })
                    .collect();
            }
            let promoted = mode.holds();
            for d in laid.code.iter().flatten() {
                let seen = laid.narrowed.sites.at(d.pc);
                if seen.is_some_and(|seen| guess::given(d, &laid.types, promoted, seen)) {
                    built.guessed.push(d.pc);
                }
                let (typed, proven) = (laid.types.before(d.pc), laid.types.proven_before(d.pc));
                if typed::reads(d, f)
                    .into_iter()
                    .any(|r| typed.get(r as usize) != proven.get(r as usize))
                {
                    built.rests.push(d.pc);
                }
                let regions = &laid.narrowed.regions;
                if regions.iter().any(|r| (r.from..r.to).contains(&d.pc)) {
                    built.closed.push(d.pc);
                }
                if laid.narrowed.interp(d.pc) {
                    built.interp.push(d.pc);
                }
            }
            if !laid.plan.resumes.is_empty() {
                built.native = flow
                    .pcs
                    .iter()
                    .copied()
                    .filter(|pc| laid.plan.how(*pc) == How::Native)
                    .collect();
                let called = |pc: &u32| laid.types.call(*pc).is_some();
                built.in_place = built.native.iter().copied().filter(called).collect();
                built.resumes = laid.plan.resumes.clone();
                if let Some(one) = laid.in_place(&callees, &flow, func) {
                    built.placed = one.calls.iter().map(|call| call.placed).collect();
                }
            }
        }
        out.push(built);
    }
    out
}

/// What [`body_section`] gives back.
#[derive(Debug, Clone)]
pub struct BodySection {
    /// The section as [`cig_native::Section::to_bytes`] writes it; empty
    /// when no function got a body.
    pub bytes: Vec<u8>,
    /// How many bytes of it are machine code.
    pub code: usize,
    /// One outcome per function of the module, in pre-order.
    pub report: Vec<BodyOutcome>,
}

/// A verified module's bodies as a section that holds nothing else:
/// what compiles from a module someone kept, with no source and no IR
/// in hand.
///
/// The bodies are [`bodies`]' (registers of proven type in machine
/// registers), joined into a section for `arch` with no entry and no
/// site, `hash` (the module's own, [`cig_bytecode::module_hash`] of its
/// bytes) and `rule` in its footer. When no function gets a body there
/// is no section: the bytes are empty and the report says why, function
/// by function.
///
/// The module comes as [`Verified`], which only the verifier makes: the
/// reading of a function's control flow ([`flow`]) relies on what the
/// verifier checked.
///
/// [`cig_bytecode::module_hash`]: cigscript::cig_bytecode::module_hash
pub fn body_section(
    module: &Verified<'_>,
    hash: [u8; 32],
    rule: Rule,
    arch: impl Into<For>,
) -> Result<BodySection, Error> {
    body_section_from(module, hash, rule, arch, None)
}

/// [`body_section`], with guesses compiled from `profile`
/// ([`bodies_from`]). It is for a script's runs, so each native loop has a way
/// in, with a guess and without ([`Frames::is_left`]). With no profile the section is [`body_section`]'s
/// own, byte for byte.
pub fn body_section_from(
    module: &Verified<'_>,
    hash: [u8; 32],
    rule: Rule,
    arch: impl Into<For>,
    profile: Option<&Profile>,
) -> Result<BodySection, Error> {
    body_section_as(module, hash, rule, arch, Mode::SHIPS, profile)
}

/// [`body_section_from`], with the registers kept as `mode` says: for
/// the compiler's own tests, which run a build that is audited
/// ([`Mode::Audited`]) beside the one that ships.
pub fn body_section_as(
    module: &Verified<'_>,
    hash: [u8; 32],
    rule: Rule,
    arch: impl Into<For>,
    mode: Mode,
    profile: Option<&Profile>,
) -> Result<BodySection, Error> {
    let to: For = arch.into();
    let frames = Frames {
        is_left: true,
        ..Frames::NONE
    };
    let functions = functions(module.module()).after(profile);
    let of = Source::of(module.module(), &functions, profile);
    let mut made = bodies_but(of, rule, to, mode, frames)?;
    let report = std::mem::take(&mut made.report);
    if made.bodies.is_empty() {
        return Ok(BodySection {
            bytes: Vec::new(),
            code: 0,
            report,
        });
    }
    let mut section = cig_native::Section {
        arch: to.arch,
        module: hash,
        code: Vec::new(),
        entries: Vec::new(),
        sites: Vec::new(),
        bodies: Vec::new(),
        rule: Rule::None,
    };
    made.join(&mut section)?;
    Ok(BodySection {
        bytes: section.to_bytes()?,
        code: section.code.len(),
        report,
    })
}

/// Pre-order enumeration of a module's functions: the top level first,
/// each function's children after it in their own order. It is the
/// order the VM numbers them in.
fn enumerate_functions(module: &BcModule) -> Vec<&BcFunction> {
    fn push<'a>(f: &'a BcFunction, out: &mut Vec<&'a BcFunction>) {
        out.push(f);
        for c in &f.children {
            push(c, out);
        }
    }
    let mut out = Vec::new();
    push(&module.main, &mut out);
    out
}

/// The functions of `module` two of whose captured variables may be one: two
/// upvalues are the same register or upvalue of the function around it, there
/// or in a function further out.
///
/// The lowering gives a variable one upvalue in a function. A body rests on
/// it, since writing a captured variable ends what is in view by that
/// upvalue's number and no other's, and the format does not forbid it: a
/// module made by hand may have such a function, which gets no body.
fn captured_twice(module: &BcModule) -> BTreeSet<u32> {
    fn walk(f: &BcFunction, around: bool, func: &mut u32, out: &mut BTreeSet<u32>) {
        let mut seen = BTreeSet::new();
        let mut of = f.upvalues.iter().map(|u| (u.kind as u8, u.index));
        let twice = around || of.any(|u| !seen.insert(u));
        if twice {
            out.insert(*func);
        }
        *func += 1;
        for c in &f.children {
            walk(c, twice, func, out);
        }
    }
    let mut out = BTreeSet::new();
    walk(&module.main, false, &mut 0, &mut out);
    out
}

/// What the bodies of one module are compiled for, and by.
struct Target<'a> {
    back_end: &'a dyn Backend,
    /// The functions that a body may call by their names.
    behind: &'a Behind,
}

/// One compiled body's bytes and what is known of them.
struct OneBody {
    code: Vec<u8>,
    frame_bytes: usize,
    traps: Vec<String>,
    stray_relocs: Vec<String>,
    inline: (u32, u32),
    /// The pcs of the instructions that are machine code in it.
    native: Vec<u32>,
    /// The pcs of the calls that are written in place.
    in_place: Vec<u32>,
    /// The pcs at which it takes runs at their word.
    lean: Vec<u32>,
    /// The pcs of the calls that go to a typed entry.
    to_entries: BTreeSet<u32>,
    /// Where the VM enters it: the plan's.
    resumes: Vec<u32>,
    /// The calls in it the VM is told of ([`crate::splice`]).
    calls: Vec<Placed>,
    /// What the plan weighed of the function ([`Plan::rings`]).
    rings: Vec<plan::Ring>,
    /// No code was made: the caller's rule of volume said the plan's
    /// body is not worth compiling to be weighed ([`Worth`]). The
    /// plan's rings are all it holds.
    unweighed: bool,
}

/// Whether a function's body is worth compiling, asked when its plan
/// is made and before any code is: the function's index and what the
/// plan weighed of it. The rule of volume asks it ([`crate::pays`]);
/// nobody else does, and then every planned body is compiled.
pub(crate) type Worth<'a> = &'a (dyn Fn(u32, &[plan::Ring]) -> bool + Sync);

/// What one function is built from, before anything is emitted: its
/// decoded instructions, what the profile's marks took, the types the
/// body is compiled from and the plan made from them.
#[derive(Clone)]
struct Laid {
    code: Vec<Option<DecodedInstr>>,
    /// The records and registers the marks left ([`marks::narrowed`]).
    narrowed: marks::Narrowed,
    /// The types: the guessed ones where a guess is held, the proven
    /// ones otherwise.
    types: Types,
    /// A register is held on a guess.
    guessing: bool,
    /// The plan, with a resume point at each native loop's first pc
    /// where a guess is held or a run gets back into it ([`Stands::is_left`]).
    /// No resume point: nothing of the function is worth machine code.
    plan: Plan,
    /// The pcs of the machine code that runs alone: an inline form, for
    /// which the runtime reads the frame when a test of it fails and not
    /// before.
    alone: BTreeSet<u32>,
    /// The calls that are machine code by having the function's instructions
    /// where the call was. Of a small function's it is the types that say so
    /// ([`Types::call`]). Any other call of the machine code's enters the
    /// function's body.
    placed: BTreeSet<u32>,
    /// A profile of runs says where they came ([`Stands::seen`]).
    seen: bool,
    /// How often it is called ([`Told::called`]).
    called: Called,
}

/// What the functions of a module are where one of them is called: the ones
/// whose call is an inline form ([`crate::calls`]), and the ones whose
/// instructions can be where the call was ([`crate::splice`]).
struct Callees<'m> {
    smalls: Smalls,
    bares: Bares<'m>,
    /// What each of the second kind weighs in a call's place.
    weights: BTreeMap<u32, Weight>,
    /// The ones whose body another body can enter by itself, and how many
    /// functions the module has.
    entered: BTreeMap<u32, Entered>,
    functions: u32,
    /// The typed entries a body can call.
    typed: Entries,
    /// Which of the ones a body can enter begin in it, once that is settled.
    together: Option<Together>,
    /// The kinds of value that are expected ([`crate::reach`]).
    reach: Arc<crate::reach::Reach>,
    /// The calls that go to a function which a map has under a name of the runtime's, by
    /// the function each is in and its pc ([`Flow::own`]).
    own: BTreeSet<(u32, u32)>,
    /// How many variables each function captures.
    captures: Vec<u32>,
    /// The functions that each one's `closure`s make values of.
    children: Vec<Vec<u32>>,
    /// Which functions only raise ([`only_raises`]).
    raise: Vec<bool>,
    /// Which loops of each may walk a list itself.
    walks: crate::walked::Walks,
    /// What was found out of each of the second kind by itself. Whoever plans its own body
    /// takes it from here ([`Settling::laid_out`]).
    known: BTreeMap<u32, Known>,
}

/// Whether nothing comes back from a call of `f`: no `ret` is in it, nor a tail call. (A
/// word that is no instruction may look like one. Then the function is taken to come
/// back, which costs nothing but what knowing better would save.)
fn only_raises(f: &BcFunction) -> bool {
    let comes_back = |op| matches!(op, Some(Op::RET | Op::TAILCALL));
    !f.instrs.iter().any(|i| comes_back(i.op()))
}

/// The functions that each call through a value goes to and that can be written there, by the
/// function it is in and its pc there. A profile of runs (`is_seen`) has them in its records,
/// and a call with none never came. With no such profile it's the one that the program says.
/// In front of a function in place stands a question, so neither has to be right.
pub(crate) fn bares<'m>(
    functions: &[&'m BcFunction],
    records: &Records,
    reach: &crate::reach::Reach,
    is_seen: bool,
) -> Bares<'m> {
    let told = reach.callees().filter(|_| !is_seen);
    let told = told.filter(|(_, to)| to.len() == 1);
    let mut all: BTreeMap<splice::Place, Vec<u32>> =
        told.map(|(place, to)| (place, to.to_vec())).collect();
    all.extend(records.callees());
    let bares = Bares::of(functions, all.into_iter());
    let bares = bares.whose_walks(|name| !reach.name(name).may_be(crate::reach::Kinds::FUNCTION));
    match is_seen {
        true => bares,
        false => bares.uncounted(),
    }
}

impl<'m> Callees<'m> {
    fn of(
        functions: &[&'m BcFunction],
        records: &Records,
        mode: Mode,
        typed: &Entries,
        (reach, is_seen): (&Arc<crate::reach::Reach>, bool),
    ) -> Callees<'m> {
        let mut callees = Callees {
            // The walk makes as good code of a small function that is spliced in as
            // of one that has a form.
            smalls: match mode.walks() {
                true => Smalls::none(functions.len()),
                false => Smalls::of(functions, records),
            },
            bares: bares(functions, records, reach, is_seen),
            weights: BTreeMap::new(),
            entered: BTreeMap::new(),
            functions: functions.len() as u32,
            typed: Entries::NONE,
            together: None,
            reach: reach.clone(),
            own: BTreeSet::new(),
            captures: functions.iter().map(|f| f.upvalues.len() as u32).collect(),
            children: crate::often::children_of(functions),
            raise: functions.iter().map(|f| only_raises(f)).collect(),
            walks: crate::walked::Walks::of(functions),
            known: BTreeMap::new(),
        };
        // The checked build leaves every call to the VM, so that the tests run
        // both ways of making one.
        if mode == Mode::Checked {
            return callees;
        }
        callees.typed = typed.clone();
        let seen = |func, pc| records.sites(func).receiver(pc).map(walk::kinds_in);
        callees.own = reach.own(seen);
        for (func, _) in &callees.own {
            callees.bares.is_known_to_call(*func);
        }
        let entered = (0u32..).zip(functions);
        let entered = entered.filter_map(|(func, f)| Some((func, Entered::of(func, f)?)));
        callees.entered = entered.collect();
        // The records, the marks and the types ask for none of the weights, so once is enough.
        let known = (0u32..).zip(functions).filter_map(|(func, f)| {
            let code = &callees.bares.at(func)?.code;
            let flow = callees.known_to(f, func, code, flow::flow(f).ok()?);
            let (sites, marks) = (records.sites(func), records.marks(func));
            Some((func, Known::of(f, &flow, code, &sites, &marks, mode)))
        });
        callees.known = known.collect();
        // Round by round: a function weighs what the ones it calls weigh, as
        // deep as calls are written in one another.
        for round in 0..splice::DEEP {
            let numbered = (0u32..).zip(functions);
            let found: Vec<_> = numbered
                .filter(|(func, f)| {
                    let through = callees.bares.through(*func).next().is_some();
                    round == 0 || !f.callees.is_empty() || through
                })
                .filter_map(|(func, f)| Some((func, callees.classes_of(f, func, records, mode)?)))
                .collect();
            for (func, class) in found {
                if round == 0 {
                    let left = |d: &DecodedInstr| class.get(&d.pc).is_some_and(Class::is_left);
                    callees.bares.is_known_to_leave(func, left);
                }
                let Some(weight) = callees.weight_of(func, class) else {
                    continue;
                };
                callees.weights.insert(func, weight);
            }
        }
        callees
    }

    /// What function `func` weighs in a call's place, with its instructions of
    /// the classes `class`.
    fn weight_of(&self, func: u32, class: BTreeMap<u32, Class>) -> Option<Weight> {
        let bare = self.bares.at(func)?;
        let of = |pc| bare.shares.get(pc).copied().unwrap_or(plan::WHOLE);
        Some(Weight::of(class.iter().map(|(pc, class)| (*class, of(pc)))))
    }

    /// `flow`, which is that of `f`, function `func`, with what is known of the
    /// functions `f` calls: what the type pass and the plan read of a call.
    fn known_to(
        &self,
        f: &BcFunction,
        func: u32,
        code: &[Option<DecodedInstr>],
        flow: Flow,
    ) -> Flow {
        let mut flow = self.smalls.known_to(f, flow);
        flow.begins = self.walks.of_function(func);
        let raises = |func: &u32| self.raise.get(*func as usize) == Some(&true);
        let callees = (0u32..).zip(&f.callees);
        flow.raises = callees
            .filter_map(|(k, func)| raises(func).then_some(k))
            .collect();
        self.enters(f, &mut flow);
        if flow.functions != 0 {
            let own = self.own.range((func, 0)..=(func, u32::MAX));
            flow.own = own.map(|(_, pc)| *pc).collect();
        }
        if !self.weights.is_empty() && splice::takes_calls(f, code) {
            let callees = (0u32..).zip(&f.callees);
            let bare = callees.filter_map(|(k, func)| Some((k, *self.weights.get(func)?)));
            flow.bare = bare.collect();
            let through = self.bares.through(func).filter_map(|(pc, targets)| {
                let weights = targets.iter().filter(|target| **target != func);
                let weights = weights.filter_map(|target| self.weights.get(target));
                Some((pc, Weight::of_one_of(weights)?))
            });
            flow.through = through.collect();
            let walks = self.bares.walks(func).filter_map(|(pc, of)| {
                let weight = self.weights.get(&of).filter(|_| of != func)?;
                Some((pc, weight.walked()))
            });
            flow.walks = walks.collect();
            let own = self.bares.walks_of_its_own(func);
            let own = own.filter_map(|(pc, called, given)| {
                let its = given.iter().filter_map(|of| self.weights.get(&of.func));
                let weight = self.weights.get(&called)?;
                Some((pc, weight.handed(Weight::of_one_of(its)?)))
            });
            flow.walks.extend(own);
        }
        flow
    }

    /// `flow`, which is that of `f`, with the functions `f` calls whose typed
    /// entries or bodies its own body can call. None where a call ends a cell of
    /// the function's, which is the VM's to do.
    fn enters(&self, f: &BcFunction, flow: &mut Flow) {
        if flow.ends_a_cell {
            return;
        }
        flow.typed = self.typed.known_to(f);
        if !self.entered.is_empty() {
            let is_opened = |func: &u32| match &self.together {
                None => true,
                Some(together) => together.is_opened(*func),
            };
            let callees = (0u32..).zip(&f.callees).filter(|(_, func)| is_opened(func));
            let entered = callees.filter_map(|(k, func)| Some((k, *self.entered.get(func)?)));
            flow.entered = entered.collect();
            flow.functions = self.functions;
        }
    }

    /// What machine code can do with the instructions of `f`, which is function
    /// `func`, in a call's place, where it can be written there: as they are for
    /// any arguments. What a call's are known to be only makes one lighter.
    fn classes_of(
        &self,
        f: &BcFunction,
        func: u32,
        records: &Records,
        mode: Mode,
    ) -> Option<BTreeMap<u32, Class>> {
        let code = &self.bares.at(func)?.code;
        let known = self.known.get(&func)?;
        let mut flow = self.known_to(f, func, code, flow::flow(f).ok()?);
        // One that calls itself goes in once, and is a call in there.
        flow.bare
            .retain(|k, _| f.callees.get(*k as usize) != Some(&func));
        Some(known.classes(f, &flow, code, &records.sites(func), mode))
    }

    /// What the instructions of `one`, which is function `func` with others in
    /// it, are compiled from: each the records of the function it is of, less
    /// what the marks of that function's own builds take.
    fn sites_of(&self, one: &Spliced, func: u32, records: &Records) -> (Sites, Marks) {
        let mut sites = records.none();
        let mut marks = records.marks(func);
        let left = std::mem::take(&mut marks.left);
        let closed = std::mem::take(&mut marks.closed);
        marks.closed = closed.iter().filter_map(|pc| one.of_own(*pc)).collect();
        let mut of: BTreeMap<u32, (Sites, BTreeSet<u32>)> = BTreeMap::new();
        of.insert(func, (records.sites(func), left));
        for (pc, at) in one.instructions() {
            let from = one.function_at(pc, func);
            let (seen, left) = of
                .entry(from)
                .or_insert_with(|| self.known_of(from, records));
            sites.take(pc, seen, at.pc);
            if left.contains(&at.pc) {
                marks.left.insert(pc);
            }
        }
        (sites, marks)
    }

    /// The records of function `func`, less those of the regions its own
    /// closed points took, and the pcs its guesses left at.
    fn known_of(&self, func: u32, records: &Records) -> (Sites, BTreeSet<u32>) {
        let sites = records.sites(func);
        let marks = records.marks(func);
        // A closed point's region is taken to be all that follows it.
        let closed = marks.closed.iter().min().copied();
        let barred = |pc: u32| closed.is_some_and(|closed| pc >= closed);
        (sites.without(barred), marks.left)
    }
}

impl Laid {
    /// The function, which is function `func` and has the flow `flow`, with
    /// the calls in it that the plan has as machine code written in place.
    /// `None` where it has none.
    fn in_place(&self, callees: &Callees, flow: &Flow, func: u32) -> Option<Spliced> {
        let itself = match callees.bares.has_a_short_way(func) {
            true => self.calls_of_itself(callees, func),
            false => BTreeSet::new(),
        };
        let none = flow.bare.is_empty() && flow.through.is_empty() && flow.walks.is_empty();
        if none && itself.is_empty() {
            return None;
        }
        splice::splice(&callees.bares, func, &self.placed, &itself)
    }

    /// The calls of the function, which is function `func`, by itself that the plan has as
    /// machine code, by their pcs.
    fn calls_of_itself(&self, callees: &Callees, func: u32) -> BTreeSet<u32> {
        let calls = self.code.iter().flatten();
        let calls = calls.filter(|d| d.op == Op::CALLF && callees.bares.is_of_itself(func, d));
        let calls = calls.filter(|d| self.plan.how(d.pc) == How::Native);
        calls.map(|d| d.pc).collect()
    }
}

/// Where one function stands in the run its body is for.
#[derive(Clone, Copy)]
struct Stands {
    /// It is the module's top level, which runs once.
    top: bool,
    /// A run gets back into its body wherever that was left: it has a frame now
    /// ([`Frames::running`]), or may have one in a run that leaves bodies
    /// ([`Frames::is_left`]).
    is_left: bool,
    /// A profile of such runs was kept: one that runs recorded, which has
    /// a record wherever a run came. A profile of declared types is not
    /// one ([`Frames::declared`]).
    seen: bool,
    /// A call of it needs no frame ([`plan::Asked::bare`]).
    bare: bool,
}

/// What is known of one function before any plan of it: the same whatever
/// becomes of the functions around it.
struct Looked {
    code: Vec<Option<DecodedInstr>>,
    known: Known,
    /// What machine code can do with each instruction, if every function it
    /// calls by itself began in its own.
    class: BTreeMap<u32, Class>,
    guards: plan::Guards,
    /// The calls outside every loop that could be written in place, of
    /// functions whose bodies could be entered as well.
    apart: BTreeSet<u32>,
    stands: Stands,
    mode: Mode,
    end: u32,
}

impl Looked {
    /// At the function `f` with the flow `flow`, whose instructions are `code`.
    fn at(
        f: &BcFunction,
        flow: &Flow,
        code: Vec<Option<DecodedInstr>>,
        mode: Mode,
        stands: Stands,
        sites: &Sites,
        known: Known,
    ) -> Looked {
        let class = known.classes(f, flow, &code, sites, mode);
        let spans = plan::loop_spans(&code);
        let in_a_loop = |pc: u32| spans.iter().any(|(from, to)| (*from..*to).contains(&pc));
        let apart = code.iter().flatten().filter(|d| {
            let is_written = matches!(class.get(&d.pc), Some(Class::Placed(_)));
            let can_be_entered = d.op == Op::CALLF && flow.entered.contains_key(&d.c);
            is_written && can_be_entered && !in_a_loop(d.pc)
        });
        Looked {
            apart: apart.map(|d| d.pc).collect(),
            guards: known.guards(&code),
            code,
            known,
            class,
            stands,
            mode,
            end: f.instrs.len() as u32,
        }
    }

    /// The function's plan, with what it is `told` of the ones around it.
    fn plan(&self, rule: Rule, flow: &Flow, told: &Told<'_>) -> Plan {
        let asked = plan::Asked {
            straight: !self.stands.top && told.called >= Called::Some,
            // The checked build leaves every call to the VM's own loop:
            // the tests then run both ways of making one on every script.
            carry: self.mode != Mode::Checked,
            by_vm: told.by_vm,
            bare: self.stands.bare,
        };
        let class = told.of(&self.class, &self.apart);
        let plan = plan::plan(
            rule,
            flow,
            &self.code,
            &class,
            &self.guards,
            self.end,
            asked,
        )
        .without_resumes(|pc| self.known.narrowed.interp(pc));
        // A body that holds a guess gets a resume point at each native
        // loop's first pc, and so does one that a run gets back into.
        match (self.known.guessing || self.stands.is_left) && !plan.resumes.is_empty() {
            true => plan.with_loop_resumes(flow, |_| true),
            false => plan,
        }
    }

    /// The function laid out by the plan it was given.
    fn laid(self, chosen: Chosen) -> Laid {
        let class = chosen.told().of(&self.class, &self.apart);
        let (seen, called) = (self.stands.seen, chosen.called);
        self.known
            .laid(self.code, &class, chosen.plan, seen, called)
    }
}

/// What a function's plan is told of the ones around it.
struct Told<'a> {
    /// The pcs of its calls that go to no machine code.
    shut: &'a BTreeSet<u32>,
    /// How many of its calls the VM makes ([`plan::Asked::by_vm`]).
    by_vm: u32,
    /// How often it is called. What is around its loops is weighed where that is
    /// more than a few times. And only where it is over and over is a call
    /// outside of them written in place: elsewhere that is a call of the other
    /// one's body, which takes a few instructions more and leaves the code there
    /// once.
    called: Called,
}

impl Told<'_> {
    /// `class`, with the calls that go to no machine code as the calls the VM
    /// makes that they are, and the ones `apart` as calls where the function is
    /// not called often.
    fn of(&self, class: &BTreeMap<u32, Class>, apart: &BTreeSet<u32>) -> BTreeMap<u32, Class> {
        let mut class = class.clone();
        for pc in apart.iter().filter(|_| self.called != Called::Again) {
            class.insert(*pc, Class::Called(By::Index));
        }
        for pc in self.shut {
            if let Some(class) = class.get_mut(pc) {
                *class = class.shut();
            }
        }
        class
    }
}

/// Lay one function out ([`Laid`]) with nothing known of the ones around it.
#[cfg(test)]
fn lay_out(
    f: &BcFunction,
    flow: &Flow,
    mode: Mode,
    rule: Rule,
    stands: Stands,
    sites: &Sites,
    marks: &Marks,
) -> Result<Laid, String> {
    let (_, code) = decode_table(&f.instrs).map_err(|e| format!("{e:?}"))?;
    let known = Known::of(f, flow, &code, sites, marks, mode);
    let looked = Looked::at(f, flow, code, mode, stands, sites, known);
    let chosen = Chosen::alone(&looked, rule, flow);
    Ok(looked.laid(chosen))
}

/// Lay out `one`, which is function `func` with calls written in place, from
/// how the function by itself was laid out (`own`), which is where the plan
/// chose them.
///
/// Every instruction of the function's own is whose the plan said it is.
/// The ones of the calls are machine code, whatever each is weighed at by
/// itself: a call in the middle of one would leave the body in it. What has no
/// form there is the interpreter's, one stretch each.
///
/// A call from inside of one through a value only the walk makes (`walks`): the other
/// way nobody sees to it that the runtime finds the function of that one's frame.
#[allow(clippy::too_many_arguments)]
fn lay_out_in_place(
    one: &Spliced,
    flow: &Flow,
    own: &Laid,
    func: u32,
    callees: &Callees,
    records: &Records,
    (mode, walks): (Mode, bool),
) -> Result<Laid, String> {
    let f = &one.f;
    let (_, code) = decode_table(&f.instrs).map_err(|e| format!("{e:?}"))?;
    let (sites, marks) = callees.sites_of(one, func, records);
    let known = Known::of(f, flow, &code, &sites, &marks, mode);
    let class = known.classes(f, flow, &code, &sites, mode);
    let is_free = |pc: u32| {
        let d = code.get(pc as usize).and_then(Option::as_ref);
        d.is_some_and(|d| one.names_one_alone(d))
    };
    // The VM runs what a function begins with up to its first native instruction, and comes in there.
    // If it's for cells alone that this isn't the first of all, and there are none here, the body
    // begins where the function does.
    let first = own.plan.resumes.first().copied().unwrap_or(0);
    let in_front = own.code.iter().take(first as usize).flatten();
    let is_first = first > 0
        && in_front
            .into_iter()
            .all(|d| one.has_no(d) || one.of_own(d.pc).is_some_and(is_free));
    let how = class.iter().map(|(pc, class)| {
        let planned = match one.is_own(*pc) {
            true => match own.plan.how(one.at(*pc).pc) {
                // What the runtime did since the variable had a cell.
                How::Stretch if is_free(*pc) => How::Native,
                How::Leave if is_first && one.at(*pc).pc < first => How::Native,
                planned => planned,
            },
            false => How::Native,
        };
        // A call that is no instruction by itself, but a part of one in place,
        // or that is made where a closure's frame would be, is the runtime's. So
        // is one that reads what is lent: but for a method's, which finds each
        // operand where it lies.
        let is_made_there = || {
            let reads = matches!(class, Class::Called(By::Method)) || one.read(*pc).is_empty();
            let is_whole = !one.at(*pc).added && reads;
            let by_whom = walks || !one.is_in_one_of_a_value(*pc);
            is_whole && one.framed(*pc).is_empty() && by_whom
        };
        let formless = matches!(class, Class::Interp | Class::Call | Class::CallIndex)
            || matches!(class, Class::Called(_) | Class::Tried) && !is_made_there();
        let how = match (planned, class) {
            _ if one.shares_one(*pc) => How::Leave,
            _ if one.part(*pc).is_some() => How::Native,
            (How::Native, Class::Exit) => How::Leave,
            (How::Native, _) if formless => How::Stretch,
            _ => planned,
        };
        (*pc, how)
    });
    let how: BTreeMap<u32, How> = how.collect();
    let starts = flow.pcs.windows(2).filter(|w| one.cuts(w[0], w[1]));
    let cuts = starts.map(|w| w[1]).collect();
    let resumes = own.plan.resumes.iter();
    let resumes = resumes.map(|pc| match is_first && *pc == first {
        true => 0,
        false => one.way_in(*pc),
    });
    let resumes: BTreeSet<u32> = resumes.filter_map(|pc| one.of_own(pc)).collect();
    let resumes = resumes.into_iter().collect();
    let end = f.instrs.len() as u32;
    // A body may be left inside a call, so it needs a way back into each of its
    // loops.
    let plan = Plan::of(flow, &code, how, resumes, cuts, end);
    let plan = plan.with_loop_resumes(flow, |pc| one.is_own(pc));
    // And there is none between two calls that a builtin makes.
    let mut plan = plan.without_resumes(|pc| one.is_sealed(pc));
    plan.rings.clone_from(&own.plan.rings);
    Ok(known.laid(code, &class, plan, own.seen, own.called))
}

/// What the records and the marks give a function's instructions, before
/// anybody says who runs them.
struct Known {
    narrowed: marks::Narrowed,
    types: Types,
    guessing: bool,
}

impl Known {
    fn of(
        f: &BcFunction,
        flow: &Flow,
        code: &[Option<DecodedInstr>],
        sites: &Sites,
        marks: &Marks,
        mode: Mode,
    ) -> Known {
        // Held guesses (decision 0010): the webs the profile's records give
        // one type are that type where the pass has them as anything. With
        // no guess taken, nothing here changes: the types are the proven
        // ones, and the plan and the body are what they are with no
        // profile.
        //
        // What earlier builds lost is read first (section 5): a mark takes
        // a held register, a site's guess or a region's machine code, and
        // with no mark the records are read as they are.
        let narrowed = marks::narrowed(f, flow, code, sites, marks, mode.holds());
        let guessed = narrowed.types.clone();
        let guessing = guessed.is_some();
        let types = guessed.unwrap_or_else(|| typed::infer(f, flow));
        Known {
            narrowed,
            types,
            guessing,
        }
    }

    /// What machine code can do with each instruction ([`classes`]).
    fn classes(
        &self,
        f: &BcFunction,
        flow: &Flow,
        code: &[Option<DecodedInstr>],
        sites: &Sites,
        mode: Mode,
    ) -> BTreeMap<u32, Class> {
        classes(f, flow, code, &self.types, sites, &self.narrowed, mode)
    }

    /// What is held on a guess after each instruction, for the plan.
    fn guards(&self, code: &[Option<DecodedInstr>]) -> BTreeMap<u32, u32> {
        // The plan weighs a body as it will run: an instruction on held
        // registers as the proven form it is compiled as, and each result
        // held on a guess with its guard. A site whose record has more
        // than one tag holds nothing, so it is weighed as with no profile.
        match self.guessing {
            true => code
                .iter()
                .flatten()
                .map(|d| {
                    (
                        d.pc,
                        self.types.guarded_on(d.pc, d.pc + d.width).len() as u32,
                    )
                })
                .filter(|(_, n)| *n > 0)
                .collect(),
            false => BTreeMap::new(),
        }
    }

    /// The function laid out by `plan`.
    fn laid(
        self,
        code: Vec<Option<DecodedInstr>>,
        class: &BTreeMap<u32, Class>,
        plan: Plan,
        seen: bool,
        called: Called,
    ) -> Laid {
        let inline = |class: &Class| {
            matches!(
                class,
                Class::Sure | Class::Guess(_) | Class::Index(_) | Class::Field(_)
            )
        };
        let native = |of: &dyn Fn(&Class) -> bool| -> BTreeSet<u32> {
            let each = class.iter().filter(|(_, class)| of(class));
            let each = each.filter(|(pc, _)| plan.how(**pc) == How::Native);
            each.map(|(pc, _)| *pc).collect()
        };
        let alone = native(&inline);
        let placed = native(&|class| matches!(class, Class::Placed(_)));
        // A mark or the build may have taken what a small function's call could
        // be: it is a call then as any other is.
        let mut types = self.types;
        types.keep_calls(
            |pc| matches!(class.get(&pc), Some(Class::Small(_))),
            |pc| class.get(&pc) == Some(&Class::Entry),
        );
        Laid {
            code,
            narrowed: self.narrowed,
            types,
            guessing: self.guessing,
            plan,
            alone,
            placed,
            seen,
            called,
        }
    }
}

/// What machine code can do with each instruction of `f`, whose types are
/// `types`, before the plan says who runs it.
fn classes(
    f: &BcFunction,
    flow: &Flow,
    code: &[Option<DecodedInstr>],
    types: &Types,
    sites: &Sites,
    narrowed: &marks::Narrowed,
    mode: Mode,
) -> BTreeMap<u32, Class> {
    let mut class = BTreeMap::new();
    let mut after_interp = false;
    let written = guess::written(f, flow, code);
    for d in code.iter().flatten() {
        let mut c = class_of(f, flow, types, d);
        // The checked build leaves every call to the VM, and so does a
        // region where a mark takes the guesses.
        let small = matches!(c, Class::Small(_) | Class::Placed(_));
        if small && (mode == Mode::Checked || !narrowed.in_place(d.pc)) {
            c = match d.op {
                Op::CALLF if flow.entered.contains_key(&d.c) => Class::Called(By::Index),
                Op::CALL if flow.functions != 0 => Class::Called(By::Value),
                Op::CALL => Class::Call,
                Op::CALLM => class_of_others(f, flow, types, d),
                _ => Class::CallIndex,
            };
        }
        // A form that tests its operands when it runs, at a site
        // the profile's record says has operands the form does
        // not cover, or with no record the program itself: weighed as
        // what it is told to be. The code is the same.
        // (A check of a value's type compares no text, whatever a record
        // says its comparison saw: [`crate::names`].)
        let tellable = matches!(
            c,
            Class::Guess(_)
                | Class::Index(_)
                | Class::Quick { .. }
                | Class::Answer
                | Class::Repeated
        );
        if tellable && flow.names.at(d.pc).is_none() {
            let told = match sites.at(d.pc) {
                Some(_) => guess::told(d, sites),
                None => guess::told(d, sites).or_else(|| Some(written.get(&d.pc)?.told)),
            };
            // A record says that both are texts, and the program that one is a single byte.
            let of_a_byte = written.get(&d.pc).map(|written| written.told);
            let of_a_byte = of_a_byte.filter(|told| *told == plan::Told::StrByte);
            let told = told.map(|told| match told {
                plan::Told::StrOrd => of_a_byte.unwrap_or(told),
                _ => told,
            });
            if let Some(told) = told {
                c = Class::Told(told);
            }
        }
        // A `nop` after an instruction the interpreter runs carries
        // a position for it: the interpreter goes on past it, so it
        // is the interpreter's too.
        if d.op == Op::NOP && after_interp {
            c = Class::Interp;
        }
        // A closed point's region that is the interpreter's: no
        // inline form there, whatever the instruction has one for.
        // A call and a return are the VM's as they were.
        if narrowed.interp(d.pc) {
            c = match c {
                Class::Call | Class::CallIndex | Class::Exit => c,
                Class::Entry => Class::CallIndex,
                Class::Called(_) => c.made_by_the_vm(),
                _ => Class::Interp,
            };
        }
        after_interp = c == Class::Interp;
        class.insert(d.pc, c);
    }
    class
}

/// Why [`compile_one`] gives no body.
enum NoBody {
    /// The function stays with the bytecode, for this reason.
    Left(String),
    /// What was made of it is wrong, in a build that audits itself or in one that stops at
    /// whatever is given up ([`refusals_are_errors`]).
    Refused(String),
}

/// Why there is no body of the walk's.
enum GivenUp {
    /// It would take more than a body may, and nothing is wrong with it.
    TooMuch(String),
    /// The walk refused the function, or the back end what the walk had made of it.
    Refused(String),
}

impl<T: Into<String>> From<T> for NoBody {
    fn from(why: T) -> NoBody {
        NoBody::Left(why.into())
    }
}

/// One function's body, or `None` when the plan has nothing of it
/// native; and what the profile's marks took from the build
/// ([`marks::Narrowed::said`]).
#[allow(clippy::too_many_arguments)]
fn compile_one(
    f: &BcFunction,
    func: u32,
    flow: &Flow,
    callees: &Callees,
    records: &Records,
    target: &Target<'_>,
    mode: Mode,
    own: Laid,
    worth: &dyn Fn(&[plan::Ring]) -> bool,
) -> Result<(Option<OneBody>, Vec<String>), NoBody> {
    let asked = mode;
    let (walks, audits) = (mode.walks(), mode == Mode::WalkedAudited);
    let holds_early = mode.holds_early();
    let mode = mode.one_by_one();
    if own.plan.resumes.is_empty() {
        return Ok((None, own.narrowed.said));
    }
    if !worth(&own.plan.rings) {
        let unweighed = OneBody {
            code: Vec::new(),
            frame_bytes: 0,
            traps: Vec::new(),
            stray_relocs: Vec::new(),
            inline: (0, 0),
            native: Vec::new(),
            in_place: Vec::new(),
            lean: Vec::new(),
            to_entries: BTreeSet::new(),
            resumes: Vec::new(),
            calls: Vec::new(),
            rings: own.plan.rings,
            unweighed: true,
        };
        return Ok((Some(unweighed), own.narrowed.said));
    }
    // The function as machine code is made of it: with the calls in it that
    // the plan took, and what they call, where they are. The report is of the
    // function itself.
    let mut said = own.narrowed.said.clone();
    let native_of = |own: &Laid| {
        let native = |pc: &u32| own.plan.how(*pc) == How::Native;
        flow.pcs
            .iter()
            .copied()
            .filter(native)
            .collect::<Vec<u32>>()
    };
    let own_native = native_of(&own);
    let inline = (own_native.len() as u32, flow.pcs.len() as u32);
    let sure = |pc: &u32| own.narrowed.sites.is_sure(*pc);
    let sure: Vec<u32> = own_native.iter().copied().filter(sure).collect();
    let one = own.in_place(callees, flow, func);
    if let Some(why) = one.as_ref().and_then(Spliced::lacks) {
        if audits {
            return Err(NoBody::Refused(why.to_string()));
        }
        let given_up = is_given_up(ALONE_WAY, why)?;
        let alone = Laid {
            placed: BTreeSet::new(),
            ..own
        };
        let made = compile_one(f, func, flow, callees, records, target, asked, alone, worth)?;
        said.clone_from(&made.1);
        said.push(given_up);
        return Ok((made.0, said));
    }
    // How another body enters this one, where it can.
    let door = callees
        .entered
        .get(&func)
        .map(|_| called::Door::of(func, f, one.as_ref()));
    let small = |pc: &u32| own.types.call(*pc).is_some();
    let mut in_place: Vec<u32> = own_native.iter().copied().filter(small).collect();
    let is_typed = |pc: &u32| own.types.entry(*pc).is_some();
    let to_entries = own_native.iter().copied().filter(is_typed).collect();
    let flow_of_one;
    // What the function's own instructions prove of its registers, where it
    // is compiled with others.
    let own_types = one.is_some().then(|| own.types.clone());
    let keeps_records = flow.keeps_records();
    let its = (f, flow);
    let mut own = Some(own);
    let (f, flow, laid) = match &one {
        None => (f, flow, own.take().ok_or("it is laid out")?),
        Some(one) => {
            let is_whole = |call: &&splice::Call| call.placed.within == 0 && !call.is_short;
            let calls = one.calls.iter().filter(is_whole);
            in_place.extend(calls.map(|call| call.placed.pc));
            in_place.sort_unstable();
            let mut flow = callees.smalls.known_to(&one.f, flow::flow(&one.f)?);
            callees.enters(&one.f, &mut flow);
            if flow.functions != 0 {
                let is_own = |(pc, at): &(u32, splice::At)| {
                    let own = (one.function_at(*pc, func), at.pc);
                    callees.own.contains(&own)
                };
                let own = one.instructions().filter(is_own);
                flow.own = own.map(|(pc, _)| pc).collect();
            }
            let begins = one.instructions().filter_map(|(pc, at)| {
                let own = (one.function_at(pc, func), at.pc);
                let mut through = match callees.walks.at(own) {
                    Some(through) => through.to_vec(),
                    // Not whatever the function is handed, but maybe with what this call hands it.
                    None => {
                        let hold = one.handed(at.within);
                        (!hold.is_empty()).then(|| callees.bares.begins_with(own, &hold))??
                    }
                };
                if let Some(call) = at.within.checked_sub(1) {
                    let first = one.first(call as usize)?;
                    let bare = callees.bares.at(own.0)?;
                    through.retain(|to| bare.reads_from(at.pc, to.register));
                    for to in &mut through {
                        // An argument that it was lent the call has where the lender has it.
                        let own = first + to.register;
                        let lent = one.read(pc).iter().find(|lent| lent.to == own);
                        to.register = lent.map_or(own, |lent| lent.from);
                    }
                }
                Some((pc, through))
            });
            flow.begins = begins.collect();
            flow.captured = one.captured().to_vec();
            // The VM asks it of the function alone, and by that the plan has said already who
            // runs a `try` (`lay_out_in_place`). So no body leaves one out that the VM waits for.
            flow.quiet = flow.quiet.filter(|_| !keeps_records);
            flow_of_one = flow;
            let (own, how) = (own.as_ref().ok_or("it is laid out")?, (mode, walks));
            let laid = lay_out_in_place(one, &flow_of_one, own, func, callees, records, how)?;
            (&one.f, &flow_of_one, laid)
        }
    };
    let Laid {
        code,
        narrowed,
        types,
        guessing,
        plan,
        alone,
        placed: _,
        seen,
        called: _,
    } = laid;
    let sites = &narrowed.sites;
    let end = f.instrs.len() as u32;
    let one_by_one = || -> Result<crate::ir::Function, String> {
        let is_for_the_walk = |one: &Spliced| one.has_walks() || one.leaves_some_out();
        if one.as_ref().is_some_and(is_for_the_walk) {
            return Err(splice::NO_WALK.to_string());
        }
        // In a function with others in it the exact side: a register the bytecode
        // left undefined after a call is one a function in that call's place wrote.
        // Taken for one that is read again, it would be looked for in the frame
        // where a body is entered, and the bytecode has nothing there.
        let live = match &one {
            None => live::live(f, flow),
            Some(_) => live::live_by_way(f, flow),
        };
        // One instruction at a time there is no form for a variable that is shared: the `mov`s
        // that read and write one are the interpreter's. And there is none for an order beside a
        // text of the program, nor for a sum.
        let ordered = code.iter().flatten().filter(|d| {
            matches!(d.op, Op::LTK | Op::LEK | Op::ADDK)
                && texts::known_text(f, Some(d.c)).is_some()
        });
        let formless: BTreeSet<u32> = ordered.map(|d| d.pc).chain(flow.shares.clone()).collect();
        let shares_none = (!formless.is_empty()).then(|| {
            let without = Flow {
                shares: BTreeSet::new(),
                ..flow.clone()
            };
            let mut alone = alone.clone();
            alone.retain(|pc| !formless.contains(pc));
            let plan = plan.less(&without, &code, &formless);
            (without, plan, alone)
        });
        let (flow, plan, alone) = match &shares_none {
            None => (flow, &plan, &alone),
            Some((flow, plan, alone)) => (flow, plan, alone),
        };
        // The registers each loop can write with a plain store: a loop
        // counts where its first pc starts a block, which is where its
        // registers are made ready.
        let is_small = |pc: u32| {
            (types.call(pc).is_some() || types.entry(pc).is_some()) && plan.how(pc) == How::Native
        };
        let plain: Vec<PlainLoop> = plain_loops(f, flow, &types, &code, &live, &is_small)
            .into_iter()
            .filter(|l| plan.leaders.contains(&l.start))
            .collect();
        // The copies a `push` can do without ([`crate::pushes`]). The checked build
        // runs every instruction as it stands. A number held on a guess is in a
        // machine register as a proven one is, and what lies in its place in the
        // frame may be older.
        let is_held_before = |pc: u32, r: u32| {
            let now = types.before(pc).get(r as usize).copied();
            now.is_some_and(is_held)
        };
        let is_plain = |pc: u32, r: u32| {
            let proven = types.proven_before(pc).get(r as usize).copied();
            is_held_before(pc, r) || proven.and_then(tag_of).is_some()
        };
        let within = |pc: u32| match one.as_ref().map(|one| one.at(pc)) {
            None => Some(0),
            Some(at) => (!at.added).then_some(at.within),
        };
        // A call that machine code makes is no form: whatever it calls may read and
        // change what anything else here looks at. (A typed entry does neither.)
        let is_called = |pc: u32| {
            let calls = code.get(pc as usize).copied().flatten();
            let calls = calls.filter(|_| plan.how(pc) == How::Native);
            calls.is_some_and(|d| match d.op {
                Op::CALLF => types.call(pc).is_none() && types.entry(pc).is_none(),
                Op::CALLM | Op::CALLM_L => calls_a_method(f, flow, &d),
                op => op == Op::CALL,
            })
        };
        let about = pushes::Asked {
            native: &|pc| plan.how(pc) == How::Native && !is_called(pc),
            plain: &is_plain,
            within: &within,
            cells: &|r| flow.cells.contains(&r),
        };
        let pushes = match mode {
            Mode::Checked => Pushes::default(),
            _ => pushes::pushes(f, &code, &live, &|d| is_push(f, d), &about),
        };
        if let Some((pc, r)) = pushes.reads().find(|(pc, r)| is_held_before(*pc, *r)) {
            return Err(format!(
                "register {r} is held at pc {pc}, where a push reads the frame"
            ));
        }
        let left_out = checks_left_out(flow, plan);
        if let Some(pc) = left_out.iter().find(|pc| pushes.dropped.contains(pc)) {
            return Err(format!("the instruction at pc {pc} is left out twice"));
        }
        let stores = stores_at(f, &code, plan, &pushes, &left_out);
        let stores = |pc| stores(pc) || is_called(pc);
        let unstored = unstored_in(flow, &types, &code, plan, &live, mode, stores);

        let mut b = Builder::new(called::body_signature(f.arity as usize));
        // `carry(ctx, stop) -> u64`.
        let carry_sig = b.import_signature(Signature::new(&[ADDRESS, types::I64], &[types::I64]));

        // `run(ctx, from, to) -> u64`, as `cig_native::Helpers` has it.
        let run_sig = Signature::new(&[ADDRESS, types::I32, types::I32], &[types::I64]);
        let run_sig = b.import_signature(run_sig);
        // `push(ctx, list, value, dst) -> u32`, `copy(ctx, dst, src) -> u32`,
        // and `clear`, `list` and `fields`, each `(ctx, reg) -> u32`: a context
        // and so many registers.
        let mut regs_sig = |n: usize| {
            let params = [&[ADDRESS][..], &vec![types::I32; n]].concat();
            b.import_signature(Signature::new(&params, &[types::I32]))
        };
        let (push_sig, copy_sig, reg_sig) = (regs_sig(3), regs_sig(2), regs_sig(1));
        // `take(ctx, dst, at) -> u32` and `look(ctx, at) -> u32`: an address,
        // after a register in the first.
        let look_sig = b.import_signature(Signature::new(&[ADDRESS, ADDRESS], &[types::I32]));
        let keeper = keeper::import(&mut b);

        let entry = b.create_block();
        let params = b.take_params(entry);
        b.switch_to_block(entry);
        // Where the runtime enters the body each landing reads the last three.
        let [ctx, frame, steps, record] = called::in_common(&mut b, &params);
        let (null, zero) = (b.ins().iconst(ADDRESS, 0), b.ins().iconst(types::I64, 0));
        // Nothing is in view when the body is entered.
        let not_seen = |b: &mut Builder| {
            let slot = b.create_slot(InView::SIZE);
            let view = InView {
                slot,
                holder: false,
            };
            view.forget(b, null);
            view
        };
        let native = |pc: u32| plan.how(pc) == How::Native && !is_called(pc);
        let held = |pc: u32, r: u32| {
            let t = types.before(pc).get(r as usize).copied();
            t.filter(|t| mode.holds() && is_held(*t))
        };
        let alike = |from: u32, to: u32, r: u32| {
            let now = held(from, r);
            now == held(to, r)
                && (now.is_none() || unstored.before(from, r) == unstored.before(to, r))
        };
        let asked = paths::Asked {
            native: &native,
            alone: &|pc| alone.contains(&pc),
            alike: &alike,
        };
        let Paths { accesses, loans } = paths::paths(f, flow, &code, &live, &asked);
        let accesses: BTreeMap<u32, Access> =
            accesses.into_iter().map(|a| (a.start(), a)).collect();
        // Nor does an access take one of them: it has reads and stores, and what
        // an index is computed with.
        let of_accesses = accesses.values().chain(loans.iter().map(|l| &l.access));
        let mut of_accesses = of_accesses.flat_map(|a| a.from.iter().chain(&a.steps));
        if let Some(d) = of_accesses.find(|d| pushes.dropped.contains(&d.pc)) {
            return Err(format!("the copy at pc {} is part of an access", d.pc));
        }
        // What the runtime runs by its nature, and not where a test of machine
        // code fails: a call, a text or a list made, a method.
        let of_the_runtime = code.iter().flatten().filter(|d| {
            let class = class_of(f, flow, &types, d);
            // What stands in front of a check's comparison and is not left out.
            let asked = flow.names.ahead_at(d.pc).is_some() && !left_out.contains(&d.pc);
            let runs_there = matches!(
                class,
                Class::Quick { .. }
                    | Class::Alone { .. }
                    | Class::Made(_)
                    | Class::Repeated
                    | Class::Push
                    | Class::Called(_)
                    | Class::Tried
            );
            plan.how(d.pc) != How::Native || asked || runs_there
        });
        let spans = plan::loop_spans(&code);
        let quiet = keeper::quiet(&spans, of_the_runtime.map(|d| d.pc));
        let loops: Vec<LoopFacts> = spans
            .iter()
            .zip(quiet)
            .map(|((start, end), quiet)| LoopFacts::of(flow, &code, *start, *end, quiet))
            .collect();
        // A view of the list or the map in each register that an instruction in a
        // loop looks into and the loop doesn't write.
        let is_kept = |pc: u32, r: u32| {
            let around = innermost(&loops, pc);
            plan.how(pc) == How::Native && around.is_some_and(|l| !l.written.contains(&r))
        };
        let (mut views, mut maps) = (BTreeMap::new(), BTreeMap::new());
        for d in code.iter().flatten() {
            let (of, r) = match d.op {
                Op::GETINDEX => (&mut views, d.b_u),
                Op::SETINDEX => (&mut views, d.a),
                // The list `iterprep` made of what the loop walks.
                Op::ITERNEXT => (&mut views, d.a + 1),
                Op::GETFIELD => (&mut maps, d.b_u),
                Op::SETFIELD => (&mut maps, d.a),
                _ => continue,
            };
            if is_kept(d.pc, r) {
                of.entry(r).or_insert_with(|| not_seen(&mut b));
            }
        }
        // And one for each list and map inside another that an access looks into
        // where it lies.
        let mut inner = BTreeMap::new();
        for a in accesses.values().chain(loans.iter().map(|l| &l.access)) {
            // A register's own list or map has a view of its own.
            let of_the_path = match a.path.root {
                Root::Reg(_) => 1,
                Root::Captured(_) => 0,
            };
            for (n, d) in a.steps.iter().enumerate().skip(of_the_path) {
                let (path, is) = (a.into(n), Is::of(d));
                let lent = loans
                    .iter()
                    .any(|loan| lent_from(loan) == (path.clone(), is));
                if lent || settled(&loops, d.pc, &path) {
                    let view = inner.entry((path, is)).or_insert_with(|| not_seen(&mut b));
                    view.holder = lent;
                }
            }
        }

        // Where what the function captured lies, once the runtime said so.
        let mut captured = BTreeMap::new();
        for d in code.iter().flatten() {
            let one = match d.op {
                Op::GETUP => flow.captured(d.b_u),
                Op::SETUP => flow.captured(d.a),
                _ => continue,
            };
            if plan.how(d.pc) == How::Native {
                captured.entry((one.closure, one.up)).or_insert_with(|| {
                    let slot = b.create_slot(8);
                    b.ins().stack_store(null, slot, 0);
                    slot
                });
            }
        }

        // Which function each register holds that a call through a value asks
        // about, and what its closure captured, for as long as it holds that one.
        let mut asked_of = BTreeMap::new();
        for reg in one.iter().flat_map(Spliced::asked) {
            let which = b.create_slot(8);
            b.ins().stack_store(null, which, 0);
            let of_it = captured
                .iter()
                .filter(|((closure, _), _)| *closure == Some(reg));
            let captured = of_it.map(|(_, slot)| *slot).collect();
            asked_of.insert(reg, Holds { which, captured });
        }

        // And for each row that is lent a place in the machine's frame.
        let mut lent = Vec::with_capacity(loans.len());
        for loan in &loans {
            let indexes = match mode {
                Mode::Audited => loan.access.steps.len() as u32 - 1,
                _ => 0,
            };
            let bytes = Lent::INDEXES as u32 + 8 * indexes;
            let slot = b.create_slot(bytes);
            b.ins().stack_store(zero, slot, Lent::IS);
            lent.push(Lent { slot });
        }
        let mut lent_before: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
        for (i, loan) in loans.iter().enumerate() {
            for pc in &loan.within {
                lent_before.entry(*pc).or_default().push(i);
            }
        }

        let blocks: BTreeMap<u32, Block> = plan
            .leaders
            .iter()
            .map(|pc| (*pc, b.create_block()))
            .collect();
        for (pc, block) in &blocks {
            if one.as_ref().is_some_and(|one| one.is_seldom(*pc)) {
                b.set_cold_block(*block);
            }
        }
        let heads: BTreeMap<u32, Block> =
            plain.iter().map(|l| (l.start, b.create_block())).collect();

        // The table of the program's functions, where the body reads it: for a call
        // it makes by itself, and for where the site cells are of its field
        // instructions, its own and those of the calls it has in place.
        let reads = |asks: &dyn Fn(&DecodedInstr) -> bool| {
            let asks = |d: &&DecodedInstr| plan.how(d.pc) == How::Native && asks(d);
            code.iter().flatten().any(|d| asks(&d))
        };
        let is_own = |pc: u32| one.as_ref().is_none_or(|one| one.at(pc).within == 0);
        // A method finds its function as a field instruction its value.
        let is_field = |d: &DecodedInstr| {
            matches!(d.op, Op::GETFIELD | Op::SETFIELD) || calls_a_method(f, flow, d)
        };
        let reads_cells = reads(&|d| is_field(d) && is_own(d.pc));
        let is_typed = |d: &DecodedInstr| types.entry(d.pc).is_some();
        let is_text = |d: &DecodedInstr| {
            let k = (d.op == Op::LOADK).then_some(d.b_u);
            texts::known_text(f, k).is_some()
        };
        let reads_table =
            reads_cells || reads(&|d| is_field(d) || is_called(d.pc) || is_typed(d) || is_text(d));
        let table = called::Table::of(&mut b, params[0], func, reads_table, reads_cells)?;
        let mut e = Emit {
            func,
            written: guess::written(f, flow, &code),
            table,
            record,
            entered: door.is_some(),
            carry_sig,
            f,
            one: one.as_ref(),
            flow,
            types: &types,
            code: &code,
            plan,
            sites,
            guess: None,
            guessing,
            guarded: Vec::new(),
            after: None,
            mode,
            run_sig,
            push_sig,
            copy_sig,
            reg_sig,
            look_sig,
            captured,
            asked: asked_of,
            views,
            maps,
            inner,
            accesses: &accesses,
            joins: BTreeMap::new(),
            loans: &loans,
            lent: &lent,
            lent_before: &lent_before,
            pushes: &pushes,
            left_out: &left_out,
            profiled: seen,
            distance: None,
            broken: None,
            loops: &loops,
            keeper,
            none: null,
            ctx,
            frame,
            steps,
            ivar: BTreeMap::new(),
            fvar: BTreeMap::new(),
            blocks,
            live: &live,
            unstored: &unstored,
            plain: &plain,
            heads,
            edges: BTreeMap::new(),
            later: Vec::new(),
            end,
            filled: false,
        };

        // The entry: the way of a body that enters this one, and a jump table on
        // `at` over the resume points' landings.
        let defect = b.create_block();
        let mut landings = Vec::with_capacity(plan.resumes.len());
        for _ in &plan.resumes {
            landings.push(b.create_block());
        }
        let (by_a_body, by_the_vm) = (b.create_block(), b.create_block());
        b.ins().brif(params[called::RECORD], by_a_body, by_the_vm);
        b.switch_to_block(by_the_vm);
        let at = called::entered_at(&mut b, frame);
        b.ins().br_table(at, defect, &landings);
        // Where the function goes on that a body calls: at its first instruction, as
        // when the VM enters it there.
        b.switch_to_block(by_a_body);
        let begins = match door.filter(|_| plan.resumes.first() == Some(&0)) {
            None => {
                b.set_cold_block(by_a_body);
                called::refuses(&mut b, [e.ctx, e.steps]);
                None
            }
            Some(door) => {
                let begins = b.create_block();
                e.is_entered(&mut b, door, &params, begins)?;
                Some(begins)
            }
        };

        b.switch_to_block(defect);
        b.set_cold_block(defect);
        let bits = b.ins().iconst(types::I64, Stop::Defect(0).bits() as i64);
        called::comes_back(&mut b, [e.ctx, e.steps], bits);

        // A landing reads what a body finds when it is entered: the frame,
        // the steps left, and the registers held at that pc.
        for (pc, blk) in plan.resumes.iter().zip(&landings) {
            b.switch_to_block(*blk);
            e.filled = false;
            e.finds_the_context(&mut b);
            if let Some(begins) = begins.filter(|_| *pc == 0) {
                b.ins().jump(begins, &[]);
                b.switch_to_block(begins);
            }
            // Only the ones that are read again: a register nobody reads
            // before it is written is not compared, so what the interpreter
            // left in it (in a body that holds a guess, the value the guess
            // failed on, in the turn it finished) is no leave here.
            let (held, unread): (Vec<u32>, Vec<u32>) = (0..flow.reg_count)
                .filter(|r| e.held(*pc, *r).is_some())
                .partition(|r| !e.unread(*pc, *r));
            e.read_back(&mut b, *pc, &held);
            // Entered inside a loop: the loop may have been started by the
            // interpreter, which made nothing ready.
            e.make_ready(&mut b, *pc, |_| true);
            // After every compare, so that a landing that leaves has
            // written nothing.
            for r in &unread {
                e.free_unread(&mut b, *pc, *r);
            }
            // Of the registers of calls in place the pass knows what machine code
            // leaves in them, and the frame has what the bytecode left: an
            // argument, or whatever a call the runtime made had there. Nobody
            // reads it, and a store that takes the register to hold a number would
            // lose it.
            if let (Some(one), Some(own)) = (&one, &own_types) {
                let own = own.proven_before(one.own_at(*pc));
                let is_plain = |t: Option<&Ty>| t.copied().and_then(tag_of).is_some();
                for r in (0..flow.reg_count).filter(|r| !is_plain(own.get(*r as usize))) {
                    let taken = is_plain(types.proven_before(*pc).get(r as usize));
                    if taken && !live.before(*pc, r) {
                        e.free_dead(&mut b, *pc, r);
                    }
                }
            }
            let to = e.block(*pc)?;
            b.ins().jump(to, &[]);
        }

        // The blocks, in pc order.
        for (i, from) in plan.leaders.iter().enumerate() {
            let to = plan.leaders.get(i + 1).copied().unwrap_or(end);
            let blk = e.block(*from)?;
            b.switch_to_block(blk);
            e.filled = false;
            // A loop's first block is its entry from outside: its scratch
            // registers are made ready here, and the loop's own turns come
            // in past it.
            if let Some(head) = e.heads.get(from).copied() {
                e.enter_loop(&mut b, *from);
                b.ins().jump(head, &[]);
                b.switch_to_block(head);
            }
            e.block_body(&mut b, *from, to)?;
            // The block is closed: the edge blocks it asked for can be
            // filled.
            e.fill_edges(&mut b);
        }

        match e.broken.take() {
            Some(why) => Err(why),
            None => Ok(b.finish()),
        }
    };
    // A body calls nothing but what lies behind it and the runtime's
    // functions, those through the context: anything else in it that has to
    // be told an address is a defect.
    let made_of = |func: &crate::ir::Function| {
        let made = target.back_end.compile_to_keep(func)?;
        let refused = made.second.clone();
        let made = target.behind.join(target.back_end.arch(), made)?;
        Ok::<_, String>((made, refused))
    };
    // The walk has two versions of each block, and the frame may have no room for all
    // they hold. Such a function is made the other way, as is one that the back end
    // refuses.
    let walk = |audits: bool| {
        let func = walked(&walk::Given {
            seen: None,
            f,
            flow,
            code: &code,
            // What an instruction writes on one of its two ways is not read before
            // it on that way.
            live: &live::live_by_way(f, flow),
            plan: &plan,
            door,
            func,
            reach: &callees.reach,
            one: one.as_ref(),
            captures: &|func| callees.captures.get(func as usize).copied().unwrap_or(0),
            child: &|pc, child| {
                let (of, own) = match &one {
                    Some(one) => (one.function_at(pc, func), one.own_child(pc, child)),
                    None => (func, child),
                };
                callees
                    .children
                    .get(of as usize)?
                    .get(own as usize)
                    .copied()
            },
            left_out: &checks_left_out(flow, &plan),
            types: &types,
            sites,
            next: &walk::Next::of(f, &code, sites),
            loaded: &OnceCell::new(),
            due: &OnceCell::new(),
            audits,
            holds_early,
            keeps_the_common: target.back_end.keeps_the_common(),
        })?;
        let made = made_of(&func).map_err(GivenUp::Refused)?;
        match made.0.frame_bytes {
            n if n <= cig_native::MAX_BODY_FRAME => Ok(made),
            n => Err(GivenUp::TooMuch(format!("its frame would take {n} bytes"))),
        }
    };
    let mut made = None;
    if walks {
        let by_walk = match walk(audits) {
            // What looks at the picture takes room too, much more than the body itself.
            // Where there isn't so much the function is made as it ships: not looked at,
            // and still by its picture.
            Err(GivenUp::TooMuch(_)) if audits => walk(false),
            by_walk => by_walk,
        };
        match by_walk {
            Ok(it) => made = Some(it),
            Err(GivenUp::Refused(why)) if audits => return Err(NoBody::Refused(why)),
            Err(GivenUp::Refused(why)) => said.push(is_given_up(OLDER_WAY, &why)?),
            Err(GivenUp::TooMuch(why)) => said.push(format!("{OLDER_WAY}: {why}")),
        }
        // The other way some of its calls are the runtime's, and that is another plan.
        let is_another = one
            .as_ref()
            .is_some_and(|one| one.has_calls_in_one_of_a_value(flow));
        if let (None, Some(own), true) = (&made, own, is_another) {
            let (f, flow) = its;
            return compile_one(f, func, flow, callees, records, target, mode, own, worth);
        }
    }
    // Only the walk has a second version of anything to leave out.
    let lean = made.as_ref().map(|_| sure).unwrap_or_default();
    let (made, refused) = match made {
        Some(it) => it,
        None => made_of(&one_by_one()?).map_err(|why| match are_refusals_errors() {
            true => NoBody::Refused(why),
            false => NoBody::Left(why),
        })?,
    };
    if let Some(refused) = refused {
        said.push(is_given_up(SECOND_WAY, &refused)?);
    }
    let Made {
        code,
        frame_bytes,
        stray,
        faults,
        ..
    } = made;
    // The faults are those of the machine's division inside an `srem` and
    // an `sdiv`: a zero divisor, and the least int by -1. No run reaches
    // either: `%` and `/` test for both before they divide.
    let divisions = [Fault::DivisionByZero, Fault::DivisionOverflow];
    let traps = faults.iter().filter(|fault| !divisions.contains(fault));
    let traps = traps.map(|fault| format!("{fault:?}")).collect();
    let made = OneBody {
        code,
        frame_bytes,
        traps,
        stray_relocs: stray,
        inline,
        native: own_native,
        in_place,
        lean,
        to_entries,
        // The VM knows the functions, and not the one made of them.
        resumes: match &one {
            Some(one) => plan.resumes.iter().map(|pc| one.own_at(*pc)).collect(),
            None => plan.resumes.clone(),
        },
        calls: match &one {
            Some(one) => one.rows(),
            None => Vec::new(),
        },
        rings: plan.rings.clone(),
        unweighed: false,
    };
    Ok((Some(made), said))
}

/// Whether the instruction may run a function of the script's, or change a list
/// or a map that somebody has.
///
/// Any method may: a map can have a function of its own under each name, `len` too. Whoever
/// knows that `x` of an `x.len()` is a list or a text has no need to ask this.
fn may_run_others(f: &BcFunction, d: &DecodedInstr) -> bool {
    match d.op {
        Op::NOP | Op::MOV | Op::LOADK | Op::LOADNULL | Op::LOADBOOL | Op::LOADINT => false,
        Op::ADD | Op::SUB | Op::MUL | Op::DIV | Op::MOD | Op::POW => false,
        Op::ADDK | Op::SUBK | Op::MULK | Op::DIVK | Op::MODK | Op::POWK => false,
        Op::NEG | Op::NOT | Op::EQ | Op::LT | Op::LE | Op::EQK | Op::LTK | Op::LEK => false,
        Op::EQJ | Op::NEJ | Op::LTJ | Op::LEJ | Op::TEST | Op::TESTN | Op::TESTSET => false,
        Op::JMP | Op::LOOP | Op::FORPREP | Op::FORLOOP | Op::STEPS => false,
        Op::GETFIELD | Op::SETFIELD | Op::GETINDEX | Op::SETINDEX | Op::GETUP => false,
        // It takes the next item of a list, and changes none.
        Op::ITERNEXT => false,
        Op::LISTOF | Op::MAPOF | Op::NEWLIST | Op::NEWMAP | Op::INTERP | Op::INTERP_L => false,
        Op::CALLM | Op::CALLM_L => true,
        _ => numbers::call_of(f, d).is_none() && length_of(f, d).is_none(),
    }
}

/// Whether every build stops at a function that it gives up, as one that audits itself does.
static REFUSALS_ARE_ERRORS: AtomicBool = AtomicBool::new(false);

/// From here on each build that this process makes stops where the walk refuses a function, or the back
/// end what the walk had made of it, and says why ([`Error::BodyRefused`]). A build that ships makes
/// such a function a plainer way. That is right and only slower, and but for the function's line in a
/// report nobody would hear of it. (One that takes more than a body may is made so as well, and is no
/// error: the suite has a list of its own.) For the test suite; nothing a user can reach calls it.
#[doc(hidden)]
pub fn refusals_are_errors() {
    REFUSALS_ARE_ERRORS.store(true, Ordering::Relaxed);
}

fn are_refusals_errors() -> bool {
    #[cfg(all(test, target_os = "linux"))]
    if second_way::ARE_ERRORS.get() {
        return true;
    }
    REFUSALS_ARE_ERRORS.load(Ordering::Relaxed)
}

/// The function was given up for this reason and is made another `way`: what its line says of that,
/// or an error ([`refusals_are_errors`]), which says both.
fn is_given_up(way: &str, why: &str) -> Result<String, NoBody> {
    match are_refusals_errors() {
        true => Err(NoBody::Refused(format!(
            "{why} (where that's no error it is {way})"
        ))),
        false => Ok(format!("{way}: {why}")),
    }
}

/// What the walk has made in this process, by the functions' names: for tests that look into it.
#[cfg(test)]
static WALKED: std::sync::Mutex<Vec<(String, crate::ir::Function)>> =
    std::sync::Mutex::new(Vec::new());

/// The body made from a picture of its frame ([`walk`]), where it doesn't take too much
/// code. What was made is held to the IR's laws in every build.
///
/// Whoever walks through a loop knows at its end what a turn leaves behind in the frame, and at
/// its head only what the ways in do. So the first walk believes that a turn leaves nothing in
/// places that have no value of their own. If one does, another walk knows where. So does it
/// of the loops in which a number was taken for a float, which have two versions then.
fn walked(given: &walk::Given<'_>) -> Result<crate::ir::Function, GivenUp> {
    /// How many steps there are for a word of bytecode, at the most in the scripts looked at.
    const STEPS: usize = 32;
    let arguments = usize::from(given.f.arity);
    let through = |known: Option<&walk::Seen>, seen: &mut walk::Seen| {
        let mut b = Builder::new(called::body_signature(arguments));
        b.expects(given.code.len() * STEPS);
        let entry = b.create_block();
        let params = b.take_params(entry);
        b.switch_to_block(entry);
        let given = walk::Given {
            seen: known,
            ..*given
        };
        walk::body(&mut b, &params, &given, seen)?;
        let f = b.finish();
        f.check().map_err(|why| why.to_string())?;
        Ok::<_, String>(f)
    };
    let is_too_long = |made: &Result<_, String>| matches!(made, Err(why) if why == walk::TOO_LONG);
    let mut seen = walk::Seen::default();
    let mut made = through(Some(&walk::Seen::default()), &mut seen);
    if !seen.is_nothing() && !is_too_long(&made) {
        // A loop that has two versions is walked otherwise than it was seen. So there's another
        // walk, if that sees more. The last one believes nothing of all this.
        for _ in 0..2 {
            let known = seen.clone();
            made = through(Some(&known), &mut seen);
            if made.is_ok() || seen == known || is_too_long(&made) {
                break;
            }
        }
        if made.is_err() && !is_too_long(&made) {
            made = through(None, &mut seen);
        }
    }
    #[cfg(test)]
    if let (Ok(f), Ok(mut all)) = (&made, WALKED.lock()) {
        all.push((given.f.name.clone(), f.clone()));
    }
    made.map_err(|why| match why == walk::TOO_LONG {
        true => GivenUp::TooMuch(why),
        false => GivenUp::Refused(format!("the walk of {}: {why}", given.f.name)),
    })
}

/// An operand of an inline form.
#[derive(Clone, Copy)]
enum Opd {
    /// Null, known.
    Null,
    /// A bool, known: 0 or 1 in an `i64`.
    Bool(Value),
    /// An int, known.
    Int(Value),
    /// A float, known.
    Float(Value),
    /// A register in the frame, of whatever type its tag says.
    Reg(u32),
}

/// A condition known when the body is made, or only when it runs.
#[derive(Clone, Copy)]
enum Cond {
    Always,
    Never,
    If(Value),
}

/// A list's elements or a map's values as machine code has them in view: the
/// runtime said where the first lies, and how many there are or which shape
/// the map has. That holds until machine code next calls a function of the
/// runtime that runs the interpreter (it may grow the list, or put another
/// in the register) or runs an instruction that may move them.
///
/// Of a list or a map inside another no register holds it, but what it is in
/// does, by way of the path's root: its view holds as long as a register's
/// would, and as long as nothing writes a register the path names
/// ([`Path::names`]) and nothing is put in the place of a list or a map
/// ([`moves`]).
///
/// **It is kept in the machine's frame.** Whatever the runtime runs in an
/// instruction's place may end a view, so every instruction with a test that
/// can fail is followed by a place where two ways meet, one of which has
/// another idea of every view. In variables that is two values to merge for
/// each view at each such place, and in a long function the register allocator
/// copied each from one place of the frame to another there. In the frame the
/// way that runs in every turn writes nothing, and reads a view where it uses
/// it: over 23 programs and loops 1.5% fewer machine instructions and 3.6%
/// fewer cycles than with variables, the shortest loops among them.
#[derive(Clone, Copy)]
struct InView {
    slot: Slot,
    /// It says as well where the value lies that is the list or the map
    /// ([`Self::HOLDER`]).
    holder: bool,
}

impl InView {
    /// Where the first value lies, and zero while it is not in view. (An
    /// empty list's is an address too.)
    const FIRST: i32 = 0;
    /// How many elements a list has, or a map's shape.
    const OF: i32 = 8;
    /// Where the value lies that holds it, in the list, the map or the
    /// variable it was reached from: what gives it to a register that was
    /// lent it. Kept where a loan is made at the end of the way.
    const HOLDER: i32 = 16;
    const SIZE: u32 = 24;

    fn first(self, b: &mut Builder) -> Value {
        b.ins().stack_load(self.slot, Self::FIRST)
    }

    fn of(self, b: &mut Builder) -> Value {
        b.ins().stack_load(self.slot, Self::OF)
    }

    /// The runtime gave a view.
    fn keep(self, b: &mut Builder, first: Value, of: Value) {
        b.ins().stack_store(first, self.slot, Self::FIRST);
        b.ins().stack_store(of, self.slot, Self::OF);
    }

    /// It is not in view any more. `none` is an address that is none.
    fn forget(self, b: &mut Builder, none: Value) {
        b.ins().stack_store(none, self.slot, Self::FIRST);
    }
}

/// What is known of a register that calls through a value ask about.
struct Holds {
    /// Which function it holds, one more than its number: zero while nobody
    /// has asked since it was written, and where it holds none of the module's.
    which: Slot,
    /// Where the addresses are kept of the variables its closure captured.
    captured: Vec<Slot>,
}

/// What an instruction that reads or stores a value looks into.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Is {
    /// A map, for a field.
    Map,
    /// A list, for an index.
    List,
}

impl Is {
    fn of(d: &DecodedInstr) -> Is {
        match d.op {
            Op::GETFIELD | Op::SETFIELD => Is::Map,
            _ => Is::List,
        }
    }

    /// What the runtime's `look` answers when it found one.
    fn answer(self) -> u32 {
        match self {
            Is::Map => cig_native::Item::MAP,
            Is::List => cig_native::Item::LIST,
        }
    }

    /// The tag of a register that holds one.
    fn tag(self) -> u8 {
        match self {
            Is::Map => value::MAP,
            Is::List => value::LIST,
        }
    }

    /// What the runtime is asked with for a register's: `fields` or `list`,
    /// each `(ctx, reg) -> u32`.
    fn asked_with(self) -> i32 {
        match self {
            Is::Map => HLP_FIELDS,
            Is::List => HLP_LIST,
        }
    }
}

/// The way to what `loan` is of, and what that is.
fn lent_from(loan: &Loan) -> (Path, Is) {
    let access = &loan.access;
    (access.into(access.steps.len() - 1), Is::of(access.last()))
}

/// What machine code knows of a list or a map that may be lent ([`Loan`]), in
/// the machine's frame as a view is ([`InView`]): it is written where the loan
/// is made and read at every use of the register, and only ways that seldom
/// run change it.
///
/// It is a copy of the view it was lent from. That one ends where a register
/// its way names is written, which the last instruction that reads the row
/// may do (`k = r.next`).
#[derive(Clone, Copy)]
struct Lent {
    slot: Slot,
}

impl Lent {
    /// 1 while it is lent: its register does not have it. 0 once the
    /// register was given it, by the instruction that reads it, by
    /// [`Emit::deliver`], or by the interpreter the body took over from.
    const IS: i32 = 0;
    /// Where its first value lies, and how many it has or its shape, as it
    /// was in view when it was lent. That holds for as long as it is:
    /// whatever could change it has it delivered first.
    const FIRST: i32 = 8;
    const OF: i32 = 16;
    /// Where the value lies that it is, which gives it to the register.
    const HOLDER: i32 = 24;
    /// In [`Mode::Audited`], the index of each step to it as it was there,
    /// and nothing for a field: the way is gone again at every use.
    const INDEXES: i32 = 32;
}

/// Where a value lies that is in view: so far from the first of its list or
/// map.
#[derive(Clone, Copy)]
struct Place {
    first: Value,
    distance: Value,
}

impl Place {
    /// Its address.
    fn address(self, b: &mut Builder) -> Value {
        b.ins().iadd(self.first, self.distance)
    }

    /// Its address, for a block that seldom runs: a sum of its own, which is
    /// made there. The other one is in the address of each load and store
    /// beside it; asked for by such a block too, it would be put in a
    /// machine register on the way that runs in every turn.
    fn address_aside(self, b: &mut Builder) -> Value {
        b.ins().iadd(self.distance, self.first)
    }
}

/// A loop, by the pcs it runs from and to, and the registers and the
/// captured variables written in it.
struct LoopFacts {
    start: u32,
    end: u32,
    written: BTreeSet<u32>,
    captured: BTreeSet<Captured>,
    /// Whether a turn of it, the loops inside it aside, holds nothing that
    /// is the runtime's to run by its nature.
    quiet: bool,
}

/// The innermost of `loops` around `pc`.
fn innermost(loops: &[LoopFacts], pc: u32) -> Option<&LoopFacts> {
    let around = loops.iter().filter(|l| (l.start..l.end).contains(&pc));
    around.min_by_key(|l| l.end - l.start)
}

/// Whether the innermost of `loops` around `pc` writes nothing `path` names:
/// what lies there is then the same in every turn. `false` outside loops, where
/// there is one turn.
fn settled(loops: &[LoopFacts], pc: u32, path: &Path) -> bool {
    innermost(loops, pc).is_some_and(|l| {
        !l.written.iter().any(|r| path.names(*r))
            && !l.captured.iter().any(|one| path.names_captured(*one))
    })
}

impl LoopFacts {
    fn of(
        flow: &Flow,
        code: &[Option<DecodedInstr>],
        start: u32,
        end: u32,
        quiet: bool,
    ) -> LoopFacts {
        let inside = || {
            let all = code.iter().flatten();
            all.filter(|d| (start..end).contains(&d.pc))
        };
        let written = inside().flat_map(|d| typed::writes(d).regs);
        let captured = inside().filter(|d| d.op == Op::SETUP);
        let captured = captured.map(|d| flow.captured(d.a));
        LoopFacts {
            start,
            end,
            written: written.map(|(r, _)| r).collect(),
            captured: captured.collect(),
            quiet,
        }
    }
}

/// An operand guess while its instruction is emitted.
#[derive(Clone, Copy)]
struct Guessed {
    /// Where a guard that fails goes: the interpreter runs the
    /// instruction (`again`), with no `quick` first.
    miss: Block,
    /// What the form's own fall back is. `false`: `again` directly,
    /// as the miss (arithmetic and comparison: past the guards the form
    /// is a proven form's). `true`: the path the form has with no
    /// profile, `quick` then `again` (an index form, whose other fall
    /// backs are no failed guess of a tag).
    quick: bool,
}

/// A block on the way between two others.
struct EdgeBlock {
    block: Block,
    /// The registers it writes to the frame, each with the type it is
    /// held as.
    spill: Vec<(u32, Ty)>,
    /// In a body that is audited, the ones it would write if their place
    /// did not have their value, and the pc of the instruction the way
    /// comes from.
    audit: (u32, Vec<(u32, Ty)>),
    /// The block it goes on to.
    target: Block,
}

/// A loop and the registers that own no memory anywhere in it once it
/// has been entered: its scratch registers.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PlainLoop {
    /// The loop's first pc: the target of its backward jump.
    start: u32,
    /// The pc after the loop's last instruction.
    end: u32,
    /// The registers, ascending.
    regs: BTreeSet<u32>,
}

/// The loops of `f` that have scratch registers, an outer loop before
/// the loops inside it.
///
/// A register is one of a loop's when all of this holds:
/// - nobody reads it again where the loop starts (`live`), so what it
///   holds there can be freed;
/// - every instruction of the loop that writes it can only leave a
///   value that owns no memory ([`live::plain_writer`]), and no call in
///   the loop leaves it undefined. That is judged from the types the
///   pass proves with no guess ([`Types::proven_before`]), whatever
///   types the body is compiled from: a guessed type holds where
///   machine code compared the tag, and the interpreter, which may run
///   the guessed definition and such a write in one stretch, compares
///   none;
/// - it carries no cell.
///
/// A call written in place (`in_place`, by its pc) leaves a number in its
/// result and nothing undefined: a small function makes nothing else
/// ([`crate::calls`]), and that is so where the runtime makes the call, for
/// arguments whose types machine code has seen.
///
/// A loop counts only when its first pc is the one way into it: no
/// instruction outside it goes on to another of its instructions. None
/// counts in a function with a handler or a burn: an error and a
/// compensation go to code this cannot follow.
fn plain_loops(
    f: &BcFunction,
    flow: &Flow,
    types: &Types,
    code: &[Option<DecodedInstr>],
    live: &Live,
    in_place: &dyn Fn(u32) -> bool,
) -> Vec<PlainLoop> {
    if guess::tries_or_burns(f, flow, code) {
        return Vec::new();
    }
    let konst = |i: u32| types.konst(i);
    let mut out = Vec::new();
    for (start, end) in plan::loop_spans(code) {
        let inside = |pc: u32| (start..end).contains(&pc);
        // One way in: at its first pc.
        let one_way_in = flow
            .succs
            .iter()
            .all(|(from, tos)| inside(*from) || tos.iter().all(|to| !inside(*to) || *to == start));
        if !one_way_in {
            continue;
        }
        // Each register the loop writes: whether every write is plain.
        let mut written: BTreeMap<u32, bool> = BTreeMap::new();
        let mut undefined = u32::MAX;
        for d in code.iter().flatten().filter(|d| inside(d.pc)) {
            let w = typed::writes(d);
            if in_place(d.pc) {
                written.entry(d.a).or_insert(true);
                continue;
            }
            for (r, _) in &w.regs {
                // From what the pass proves alone: the interpreter may
                // run this write, and it compares no guessed tag.
                let plain = live::plain_writer(d, *r, types.proven_before(d.pc), &konst);
                *written.entry(*r).or_insert(true) &= plain;
            }
            if let Some(above) = w.above {
                undefined = undefined.min(above);
            }
        }
        let regs: BTreeSet<u32> = written
            .into_iter()
            .filter(|(r, plain)| {
                *plain
                    && *r < undefined
                    && *r < flow.reg_count
                    && !flow.cells.contains(r)
                    && !live.before(start, *r)
            })
            .map(|(r, _)| r)
            .collect();
        if !regs.is_empty() {
            out.push(PlainLoop { start, end, regs });
        }
    }
    out
}

struct Emit<'a> {
    /// The function's number in the module.
    func: u32,
    /// What its own text says of the operands of its instructions.
    written: BTreeMap<u32, guess::Written>,
    /// The table of the program's functions, read when the body is entered.
    table: called::Table,
    /// The record of the call that the body runs, whoever made it.
    record: Variable,
    /// Another body can enter this one, and gets its result.
    entered: bool,
    carry_sig: Sig,
    f: &'a BcFunction,
    /// Where each instruction is from, in a function that is made of several
    /// ([`crate::splice`]): `f` is that one then, and its pcs are nothing the
    /// runtime knows.
    one: Option<&'a Spliced>,
    flow: &'a Flow,
    types: &'a Types,
    code: &'a [Option<DecodedInstr>],
    plan: &'a Plan,
    /// What the profile says of this function's operand sites; nothing
    /// with no profile.
    sites: &'a Sites,
    /// The guess of the instruction being emitted, from where its
    /// guards are emitted to where its form's fall back is filled.
    guess: Option<Guessed>,
    /// The body holds a register on a guess, or on a type that rests on
    /// one (decision 0010, section 1): a register that is not of its
    /// type where it comes from the frame is a guess's leave, and no
    /// defect of the type pass.
    guessing: bool,
    /// The registers the instruction being emitted writes that are
    /// held on a guess from the next pc on, with their guessed types:
    /// its form stores each in the frame, and its tag is compared
    /// before the machine register is loaded ([`Emit::inline`]).
    guarded: Vec<(u32, Ty)>,
    /// Where the instruction being emitted goes on when the interpreter
    /// or the runtime ran it, while it has guarded registers: past the
    /// guards of the inline path, since what they wrote was read back
    /// and compared already ([`Emit::after_run`]).
    after: Option<Block>,
    mode: Mode,
    run_sig: Sig,
    push_sig: Sig,
    copy_sig: Sig,
    reg_sig: Sig,
    look_sig: Sig,
    /// The address of what each captured variable that machine code reads or
    /// writes holds, by its upvalue, in the machine's frame as a view is
    /// ([`InView`]): zero until the runtime was asked, and the same from then
    /// on for as long as the body runs.
    captured: BTreeMap<(Option<u32>, u32), Slot>,
    /// What is known of each register a call through a value asks about.
    asked: BTreeMap<u32, Holds>,
    /// The view of each register a native index form takes a list from.
    views: BTreeMap<u32, InView>,
    /// The view of each register a native field form takes a map from.
    maps: BTreeMap<u32, InView>,
    /// The view of each list and map inside another that an access looks
    /// into, by the way to it.
    inner: BTreeMap<(Path, Is), InView>,
    /// The runs of instructions that reach one value inside a list or a
    /// map, by the pc of the first ([`paths`]).
    accesses: &'a BTreeMap<u32, Access>,
    /// For the last instruction of an access, by its pc: the block its
    /// form goes on in, which the access goes to when it did it all.
    joins: BTreeMap<u32, Block>,
    /// The lists and maps that stay out of the register they are read into
    /// ([`Loan`]), and what machine code knows of each.
    loans: &'a [Loan],
    lent: &'a [Lent],
    /// The ones that may be lent before an instruction, by its pc.
    lent_before: &'a BTreeMap<u32, Vec<usize>>,
    /// The copies a `push` does without ([`crate::pushes`]).
    pushes: &'a Pushes,
    /// The instructions in front of a check's comparison that are left out
    /// ([`checks_left_out`]).
    left_out: &'a BTreeSet<u32>,
    /// The body is compiled from what runs of the script saw.
    profiled: bool,
    /// Where a field lies in its map, in the forms that find it in one of two
    /// places. All of them have this one: none reads it past its own
    /// instruction, and each of its own would keep a register for a whole loop.
    distance: Option<Variable>,
    /// What could not be emitted, where that is found too deep to be said:
    /// the body is given up at its end.
    broken: Option<String>,
    /// Every loop, with the registers its instructions write.
    loops: &'a [LoopFacts],
    /// What the seldom calls go through ([`Emit::seldom`]).
    keeper: Func,
    /// An address that is none, made where the body is entered: one value
    /// for every place that says so, so that a view no way brings along is
    /// known to be gone where two ways meet.
    none: Value,
    ctx: Variable,
    frame: Variable,
    steps: Variable,
    /// A held int's or bool's machine register, by register.
    ivar: BTreeMap<u32, Variable>,
    /// A held float's.
    fvar: BTreeMap<u32, Variable>,
    blocks: BTreeMap<u32, Block>,
    /// The registers that are read again, by pc.
    live: &'a Live,
    /// The held registers whose place in the frame may not have their
    /// value, by pc and by way.
    unstored: &'a Unstored,
    /// The loops with scratch registers, an outer one before those
    /// inside it.
    plain: &'a [PlainLoop],
    /// For each such loop's first pc, the block its turns go to: the
    /// loop's head past the entry that makes its registers ready.
    heads: BTreeMap<u32, Block>,
    /// Each register's type on an edge, as the pass has it.
    edges: BTreeMap<(u32, u32), Vec<Ty>>,
    /// Edge blocks made and not yet filled. A block is filled once the
    /// one being filled is closed.
    later: Vec<EdgeBlock>,
    end: u32,
    /// The block being filled has its last instruction.
    filled: bool,
}

fn is_held(t: Ty) -> bool {
    matches!(t, Ty::Int | Ty::Float | Ty::Bool)
}

fn tag_of(t: Ty) -> Option<u8> {
    Some(match t {
        Ty::Null => value::NULL,
        Ty::Bool => value::BOOL,
        Ty::Int => value::INT,
        Ty::Float => value::FLOAT,
        Ty::None | Ty::Any => return None,
    })
}

impl Emit<'_> {
    /// Where the instruction at `pc` is from.
    fn from(&self, pc: u32) -> At {
        match self.one {
            Some(one) => one.at(pc),
            None => At {
                within: 0,
                pc,
                next: pc,
                added: false,
            },
        }
    }

    /// The pc of the function the instruction at `from` is of, at which the
    /// runtime stands when it goes on at `to`.
    fn stands_at(&self, from: u32, to: u32) -> u32 {
        self.one.map_or(to, |one| one.stands_at(from, to))
    }

    /// The runtime is about to be told a pc: of the function the instruction
    /// at `pc` is of, which the context names when it is one of a call in
    /// place ([`cig_native::Context::within`]). Which pc.
    fn says_where(&self, b: &mut Builder, pc: u32) -> u32 {
        let at = self.from(pc);
        if at.within != 0 {
            let ctx = b.use_var(self.ctx);
            let within = b.ins().iconst(types::I32, i64::from(at.within));
            b.ins().store(within, ctx, CTX_WITHIN);
        }
        at.pc
    }

    /// The helper to ask for the instruction at `pc`: `own` for one of the
    /// body's own function, `inside` for one of a call in place, which the
    /// runtime has a second helper for.
    fn helper_at(&self, pc: u32, own: i32, inside: i32) -> i32 {
        match self.from(pc).within {
            0 => own,
            _ => inside,
        }
    }

    /// The runtime ran what it was told of at `pc`, and machine code goes on:
    /// no call in place is anybody's business from here.
    fn is_back(&self, b: &mut Builder, pc: u32) {
        if self.from(pc).within != 0 {
            let ctx = b.use_var(self.ctx);
            let none = b.ins().iconst(types::I32, 0);
            b.ins().store(none, ctx, CTX_WITHIN);
        }
    }

    /// The registers of calls in place that `lent` names show the arguments to
    /// the runtime, for the one instruction that `quick` runs: the bits of the
    /// value the caller has, which its register alone counts. `quick` reads an
    /// operand where it lies, and counts what it keeps of it. Nobody else may
    /// see them ([`Emit::hide`]): whoever ends a frame frees what its registers
    /// hold. What is held is in the frame by now.
    ///
    /// The copy that was left out would have freed what the register held: a
    /// list that was made for the call before, say. That is done here, for all
    /// of them before anything is shown: where one cannot be freed the body
    /// leaves, and nothing may be shown then.
    fn show(&mut self, b: &mut Builder, pc: u32, lent: &[LentArgument]) {
        for lent in lent {
            if tag_of(self.proven(pc, lent.to)).is_none() {
                self.free_dead(b, pc, lent.to);
            }
        }
        for lent in lent {
            self.audit_plain(b, pc, lent.to);
            let (tag, bits) = (self.tag(b, lent.from), self.bits(b, lent.from));
            let frame = b.use_var(self.frame);
            let to = Self::slot(lent.to);
            b.ins().store(tag, frame, to + value::TAG as i32);
            b.ins().store(bits, frame, to + value::PAYLOAD as i32);
        }
    }

    /// They hold nothing again.
    fn hide(&self, b: &mut Builder, lent: &[LentArgument]) {
        for lent in lent {
            self.store(b, lent.to, Opd::Null);
        }
    }

    /// The registers of calls in place that `lent` names get the arguments they
    /// would have: the bytecode, or an instruction the interpreter runs, reads
    /// them there ([`Spliced::due`], [`Spliced::read`]).
    fn give(&mut self, b: &mut Builder, lent: &[LentArgument]) {
        for lent in lent {
            let to = b.ins().iconst(types::I32, i64::from(lent.to));
            let from = b.ins().iconst(types::I32, i64::from(lent.from));
            self.helper(b, HLP_COPY, self.copy_sig, &[to, from]);
        }
    }

    /// They hold nothing again: no instruction of the body's knows of them.
    fn take_back(&mut self, b: &mut Builder, lent: &[LentArgument]) {
        for lent in lent {
            let reg = b.ins().iconst(types::I32, i64::from(lent.to));
            self.helper(b, HLP_CLEAR, self.reg_sig, &[reg]);
        }
    }

    /// The lent arguments that have to be in their registers where the
    /// bytecode goes on at `pc`.
    fn due(&self, pc: u32) -> Vec<LentArgument> {
        let mut due = self.one.map_or(Vec::new(), |one| one.due(pc).to_vec());
        for late in self.pushes.late.get(&pc).into_iter().flatten() {
            if !due.contains(late) {
                due.push(*late);
            }
        }
        due
    }

    /// The bytecode goes on at `pc`: the registers of what is lent get it, and
    /// a constant whose load was left out ahead of a push is loaded.
    fn give_due(&mut self, b: &mut Builder, pc: u32) {
        let due = self.due(pc);
        self.give(b, &due);
        self.load_due(b, pc);
    }

    /// The constants whose loads were left out ahead of a push, and are to be in
    /// their registers where the bytecode goes on at `pc`.
    fn load_due(&mut self, b: &mut Builder, pc: u32) {
        let pushes = self.pushes;
        for load in pushes.loads.get(&pc).into_iter().flatten() {
            let load = self.says_where(b, *load);
            let load = b.ins().iconst(types::I32, i64::from(load));
            self.helper(b, HLP_QUICK, self.reg_sig, &[load]);
        }
    }

    /// The ones the instructions of `from..to` read when the runtime runs them.
    fn read_there(&self, from: u32, to: u32) -> Vec<LentArgument> {
        let mut read: Vec<LentArgument> = Vec::new();
        let of = |pc| self.one.map_or(&[][..], |one| one.read(pc));
        for lent in (from..to).flat_map(of) {
            if !read.contains(lent) {
                read.push(*lent);
            }
        }
        read
    }

    /// The ones that have to be in their registers when the interpreter runs
    /// `from..to`: what the instructions read, and the closure of every frame
    /// around them.
    fn given_there(&self, from: u32, to: u32) -> Vec<LentArgument> {
        let mut given = self.read_there(from, to);
        for lent in self.one.map_or(&[][..], |one| one.framed(from)) {
            if !given.contains(lent) {
                given.push(*lent);
            }
        }
        given
    }

    /// The interpreter runs `from..to`: a register it may write there may hold
    /// another function after it.
    fn may_write(&self, b: &mut Builder, from: u32, to: u32) {
        if self.asked.is_empty() {
            return;
        }
        let written = self.code.iter().flatten();
        let written = written.filter(|d| (from..to).contains(&d.pc));
        let written: Vec<typed::Writes> = written.map(typed::writes).collect();
        for r in self.asked.keys() {
            let writes = |w: &typed::Writes| {
                w.above.is_some_and(|above| *r >= above) || w.regs.iter().any(|(x, _)| x == r)
            };
            if written.iter().any(writes) {
                self.forget_which(b, *r);
            }
        }
    }

    /// Return `stop` at `pc`.
    fn stops(&mut self, b: &mut Builder, stop: fn(u32) -> Stop, pc: u32) {
        if stop(pc) == Stop::At(pc) {
            self.give_due(b, pc);
        }
        let pc = self.says_where(b, pc);
        let bits = b.ins().iconst(types::I64, stop(pc).bits() as i64);
        called::comes_back(b, [self.ctx, self.steps], bits);
    }

    fn block(&self, pc: u32) -> Result<Block, String> {
        self.blocks
            .get(&pc)
            .copied()
            .ok_or_else(|| format!("pc {pc} starts no block"))
    }

    fn instr(&self, pc: u32) -> Result<DecodedInstr, String> {
        self.code
            .get(pc as usize)
            .copied()
            .flatten()
            .ok_or_else(|| format!("pc {pc} starts no instruction"))
    }

    /// The type register `r` is held as before the instruction at `pc`:
    /// `None` when it is in the frame.
    fn held(&self, pc: u32, r: u32) -> Option<Ty> {
        if !self.mode.holds() {
            return None;
        }
        self.types
            .before(pc)
            .get(r as usize)
            .copied()
            .filter(|t| is_held(*t))
    }

    /// What the pass proved of `r` before `pc`, when the body may rely
    /// on it: nothing in the modes that keep every register in the
    /// frame and read each with its tag.
    fn proven(&self, pc: u32, r: u32) -> Ty {
        if !self.mode.holds() {
            return Ty::Any;
        }
        self.types
            .before(pc)
            .get(r as usize)
            .copied()
            .unwrap_or(Ty::Any)
    }

    /// The type `r` is held as when `from` has run and the bytecode
    /// goes on at `to`.
    fn held_on(&mut self, from: u32, to: u32, r: u32) -> Option<Ty> {
        if !self.mode.holds() {
            return None;
        }
        let types = self.types;
        self.edges
            .entry((from, to))
            .or_insert_with(|| types.on_edge(from, to))
            .get(r as usize)
            .copied()
            .filter(|t| is_held(*t))
    }

    fn var(&mut self, b: &mut Builder, r: u32, t: Ty) -> Variable {
        if t == Ty::Float {
            *self
                .fvar
                .entry(r)
                .or_insert_with(|| b.declare_var(types::F64))
        } else {
            *self
                .ivar
                .entry(r)
                .or_insert_with(|| b.declare_var(types::I64))
        }
    }

    // ----- the frame ---------------------------------------------------------

    fn slot(r: u32) -> i32 {
        (r as i64 * value::SIZE as i64) as i32
    }

    fn tag(&self, b: &mut Builder, r: u32) -> Value {
        let frame = b.use_var(self.frame);
        b.ins()
            .load(types::I8, frame, Self::slot(r) + value::TAG as i32)
    }

    fn tag_is(&self, b: &mut Builder, r: u32, tag: u8) -> Value {
        let t = self.tag(b, r);
        b.ins().icmp_imm_s(IntCC::Equal, t, i64::from(tag))
    }

    /// `r`'s payload as an `i64`: an int, or a float's bits.
    fn bits(&self, b: &mut Builder, r: u32) -> Value {
        let frame = b.use_var(self.frame);
        b.ins()
            .load(types::I64, frame, Self::slot(r) + value::PAYLOAD as i32)
    }

    fn float(&self, b: &mut Builder, r: u32) -> Value {
        let frame = b.use_var(self.frame);
        b.ins()
            .load(types::F64, frame, Self::slot(r) + value::PAYLOAD as i32)
    }

    /// `r`'s bool, 0 or 1 in an `i64`.
    fn boolean(&self, b: &mut Builder, r: u32) -> Value {
        let frame = b.use_var(self.frame);
        let byte = b
            .ins()
            .load(types::I8, frame, Self::slot(r) + value::PAYLOAD as i32);
        b.ins().uextend(types::I64, byte)
    }

    /// Store a known value in `r`'s place in the frame. The caller has
    /// seen to it that what was there owns no memory.
    fn store(&self, b: &mut Builder, r: u32, v: Opd) {
        let frame = b.use_var(self.frame);
        let at = Self::slot(r);
        let (tag, payload) = match v {
            Opd::Null => (value::NULL, None),
            Opd::Bool(x) => (value::BOOL, Some(b.ins().ireduce(types::I8, x))),
            Opd::Int(x) => (value::INT, Some(x)),
            Opd::Float(x) => (value::FLOAT, Some(x)),
            Opd::Reg(_) => return,
        };
        let t = b.ins().iconst(types::I8, i64::from(tag));
        b.ins().store(t, frame, at + value::TAG as i32);
        if let Some(p) = payload {
            b.ins().store(p, frame, at + value::PAYLOAD as i32);
        }
    }

    // ----- the context -------------------------------------------------------

    /// What the runtime says where it enters the body: where the frame is and the call's
    /// record, both of which stay there, and the steps that are left.
    fn finds_the_context(&self, b: &mut Builder) {
        let ctx = b.use_var(self.ctx);
        let frame = b.ins().load(ADDRESS, ctx, CTX_FRAME);
        b.def_var(self.frame, frame);
        let record = b.ins().load(ADDRESS, ctx, called::CTX_TOP);
        b.def_var(self.record, record);
        self.reload_context(b);
    }

    /// What the body takes from the context again when the interpreter
    /// has run: the steps left. No list is in
    /// view after it: the interpreter may have grown one, or put
    /// another value in its register.
    fn reload_context(&self, b: &mut Builder) {
        let ctx = b.use_var(self.ctx);
        let steps = b.ins().load(types::I64, ctx, CTX_STEPS_LEFT);
        b.def_var(self.steps, steps);
        self.forget_views(b);
    }

    /// The elements of the list in register `r`: the address of the
    /// first and how many there are. They are asked of the runtime when
    /// they are not in view, and it goes to `fb` when the register
    /// holds no list machine code may read where it lies (it holds
    /// something else, or the list is borrowed).
    ///
    /// `list` reads that one register, which is in the frame: a
    /// register that holds a list is never held in a machine register.
    /// It runs no instruction, so the other views and the frame's
    /// address stand.
    ///
    /// Before the runtime is asked the register's tag is tested: a text
    /// is indexed too, and a map. `not_list` is where it goes then at a
    /// site guessed to read a list ([`Emit::guess_index`]). Where the
    /// elements are in view nothing is tested: the view is the kept answer
    /// of that test.
    fn view(
        &mut self,
        b: &mut Builder,
        pc: u32,
        r: u32,
        fb: Block,
        not_list: Option<Block>,
    ) -> Result<(Value, Value), String> {
        self.seen(b, pc, r, Is::List, fb, not_list)
    }

    /// The list or the map (`is`) in register `r`, for the instruction at
    /// `pc`: where its first value lies, and how many it has or its shape.
    /// They are asked of the runtime when they are not in view. It goes to
    /// `fb` when there is none, or by its tag alone to `not_it` where a site
    /// has another way for that.
    fn seen(
        &mut self,
        b: &mut Builder,
        pc: u32,
        r: u32,
        is: Is,
        fb: Block,
        not_it: Option<Block>,
    ) -> Result<(Value, Value), String> {
        if let Some(i) = self.loan_of(pc, r) {
            return self.lent_view(b, pc, i, is, fb, not_it);
        }
        let views = match is {
            Is::Map => &self.maps,
            Is::List => &self.views,
        };
        let kept = views.get(&r).copied();
        let around = self.around(pc);
        let Some(view) = kept.filter(|_| around.is_some_and(|l| !l.written.contains(&r))) else {
            // Another list or map is there the next time this comes by.
            return Ok(self.asked(b, pc, r, is, fb, not_it));
        };
        let have = b.create_block();
        let ask = b.create_block();
        let first = view.first(b);
        let kept = self.audited(b);
        b.ins().brif(first, kept.unwrap_or(have), ask);
        if let Some(kept) = kept {
            b.switch_to_block(kept);
            let reg = b.ins().iconst(types::I32, i64::from(r));
            let given = self.helper(b, is.asked_with(), self.reg_sig, &[reg]);
            let was = (view.first(b), view.of(b));
            let held = (self.tag(b, r), self.bits(b, r));
            self.has_to_hold(b, pc, (is, held), given, was, have);
        }
        b.switch_to_block(ask);
        b.set_cold_block(ask);
        let (first, of) = self.asked(b, pc, r, is, fb, not_it);
        view.keep(b, first, of);
        b.ins().jump(have, &[]);
        b.switch_to_block(have);
        Ok((view.first(b), view.of(b)))
    }

    /// What the block of the list or the map (`is`) in register `r` says, in
    /// the block being filled, which seldom runs: where the first value lies,
    /// and how many or which shape. An audited body asks the runtime as well.
    fn asked(
        &mut self,
        b: &mut Builder,
        pc: u32,
        r: u32,
        is: Is,
        fb: Block,
        not_it: Option<Block>,
    ) -> (Value, Value) {
        let is_one = self.tag_is(b, r, is.tag());
        self.only_if(b, is_one, not_it.unwrap_or(fb));
        let at = self.bits(b, r);
        let view = self.view_at(b, at, is, fb);
        if self.mode == Mode::Audited {
            let reg = b.ins().iconst(types::I32, i64::from(r));
            let given = self.helper(b, is.asked_with(), self.reg_sig, &[reg]);
            let held = (self.tag(b, r), at);
            self.as_the_runtime_has_it(b, pc, (is, held), given, view);
        }
        view
    }

    /// The address of element `index` of the list whose elements are
    /// in view, an int index: to `fb` when the list has no such
    /// element (a negative index is one of those: it is compared as an
    /// unsigned number).
    fn element(
        &mut self,
        b: &mut Builder,
        pc: u32,
        list: u32,
        index: Value,
        fb: Block,
        not_list: Option<Block>,
    ) -> Result<Place, String> {
        let (first, count) = self.view(b, pc, list, fb, not_list)?;
        Ok(self.element_at(b, first, count, index, fb))
    }

    /// [`Emit::element`] of a list whose first element is at `first`, of
    /// `count`.
    fn element_at(
        &mut self,
        b: &mut Builder,
        first: Value,
        count: Value,
        index: Value,
        fb: Block,
    ) -> Place {
        let inside = b.ins().icmp(IntCC::UnsignedLessThan, index, count);
        let ok = b.create_block();
        b.ins().brif(inside, ok, fb);
        b.switch_to_block(ok);
        let distance = b.ins().imul_imm_s(index, value::SIZE as i64);
        Place { first, distance }
    }

    /// An index operand as an int: to `fb` when it is not one.
    fn index_of(&mut self, b: &mut Builder, x: Opd, fb: Block) -> Value {
        match self.is_int(b, x) {
            Cond::Always => {}
            Cond::If(c) => {
                let ok = b.create_block();
                b.ins().brif(c, ok, fb);
                b.switch_to_block(ok);
            }
            Cond::Never => {
                let dead = b.create_block();
                b.ins().jump(fb, &[]);
                b.switch_to_block(dead);
            }
        }
        self.int_of(b, x)
    }

    /// `getindex A, B, C`: `R(A) = R(B)[R(C)]` for a list, an int
    /// index it has an element at, and an element that owns no memory
    /// (a number, a bool, null): the element is copied, tag and
    /// payload. Anything else is the interpreter's: a map, a string, an
    /// index past the end (its error), an element that is a string or
    /// a list (it is shared, and only the interpreter counts shares).
    fn getindex(&mut self, b: &mut Builder, d: &DecodedInstr) -> Result<(), String> {
        self.reached(b, d)?;
        self.not_lent(b, d.pc);
        let pc = d.pc;
        let fb = b.create_block();
        let join = self.join_of(b, pc);
        let x = self.operand(b, pc, d.c);
        let (x, not_list) = self.guess_index(b, d, x);
        let index = self.index_of(b, x, fb);
        let at = self.element(b, pc, d.b_u, index, fb, not_list)?;
        self.read_at(b, pc, d.a, at, fb);
        b.ins().jump(join, &[]);
        self.fall_back(b, d, fb, join)?;
        b.switch_to_block(join);
        Ok(())
    }

    /// `setindex A, B, C`: `R(A)[R(B)] = R(C)` for a list, an int index
    /// it has an element at, a value that owns no memory, and an
    /// element that owns none (so nothing is freed and nothing shared):
    /// the value is stored where the element lies.
    fn setindex(&mut self, b: &mut Builder, d: &DecodedInstr) -> Result<(), String> {
        let pc = d.pc;
        let fb = b.create_block();
        let join = self.join_of(b, pc);
        let x = self.operand(b, pc, d.b_u);
        let (x, not_list) = self.guess_index(b, d, x);
        let index = self.index_of(b, x, fb);
        // The value, as a tag and a payload.
        let v = self.operand(b, pc, d.c);
        let value = self.value_for(b, pc, v, fb);
        let at = self.element(b, pc, d.a, index, fb, not_list)?;
        self.write_at(b, pc, at, value, fb);
        b.ins().jump(join, &[]);
        self.fall_back(b, d, fb, join)?;
        b.switch_to_block(join);
        Ok(())
    }

    /// A value for the instruction at `pc` to store where one lies, as its
    /// tag and its payload (none for null). To `fb` when it owns memory and
    /// the instruction has to leave that to the runtime
    /// ([`Emit::may_replace`]).
    fn value_for(&mut self, b: &mut Builder, pc: u32, v: Opd, fb: Block) -> (Value, Option<Value>) {
        let value = self.tagged(b, v);
        if matches!(v, Opd::Reg(_)) && !self.may_replace(pc) {
            let owns = self.owns(b, value.0);
            let plain = b.create_block();
            b.ins().brif(owns, fb, plain);
            b.switch_to_block(plain);
        }
        value
    }

    /// A value as its tag and its payload (none for null).
    fn tagged(&self, b: &mut Builder, v: Opd) -> (Value, Option<Value>) {
        match v {
            Opd::Null => (b.ins().iconst(types::I8, i64::from(value::NULL)), None),
            Opd::Bool(x) => (
                b.ins().iconst(types::I8, i64::from(value::BOOL)),
                Some(b.ins().ireduce(types::I8, x)),
            ),
            Opd::Int(x) => (b.ins().iconst(types::I8, i64::from(value::INT)), Some(x)),
            Opd::Float(x) => (b.ins().iconst(types::I8, i64::from(value::FLOAT)), Some(x)),
            Opd::Reg(r) => (self.tag(b, r), Some(self.bits(b, r))),
        }
    }

    /// The address of the value the field instruction at `pc` names, in
    /// the map in register `r`: to `fb` when the register holds no map
    /// that has a shape, or the instruction has not found its field in
    /// a map of that shape yet.
    ///
    /// The runtime says where the map's values lie and which shape the
    /// map has (`fields`, asked when they are not in view). Maps of one
    /// shape have the same keys in the same places, and the function
    /// keeps, for each field instruction, the shape of the last map it
    /// found its field in and how far the field's value lay from the
    /// map's first (a site cell, written by the runtime when it runs the
    /// instruction). When that shape is this map's, the value lies as
    /// far from its first: one compare, with no key looked at.
    fn site(&mut self, b: &mut Builder, pc: u32, r: u32, fb: Block) -> Result<Place, String> {
        let (first, shape) = self.map_view(b, pc, r, fb)?;
        self.field_at(b, pc, first, shape, fb)
    }

    /// The map in register `r`: where its first value lies, and its shape.
    /// They are asked of the runtime (`fields`) when they are not in view,
    /// and it goes to `fb` when the register holds no map that has a shape
    /// and a value.
    fn map_view(
        &mut self,
        b: &mut Builder,
        pc: u32,
        r: u32,
        fb: Block,
    ) -> Result<(Value, Value), String> {
        self.seen(b, pc, r, Is::Map, fb, None)
    }

    /// The address of the value the field instruction at `pc` names in a
    /// map of `shape` whose first value is at `first`: to `fb` when the
    /// instruction last found its field in a map of another shape, or has
    /// found none.
    ///
    /// Where it may meet maps of several shapes ([`Emit::meets_others`]) the
    /// shapes it met before are looked for too, in the table the runtime
    /// keeps them in ([`cig_native::Context::ways`]).
    fn field_at(
        &mut self,
        b: &mut Builder,
        pc: u32,
        first: Value,
        shape: Value,
        fb: Block,
    ) -> Result<Place, String> {
        let from = self.from(pc);
        let cell = from.pc.checked_mul(8).and_then(|at| i32::try_from(at).ok());
        let cell = cell.ok_or("a function too long for its field sites")?;
        // What the instruction last found: a shape, zero (none) until it
        // found one, and the field's distance. A call in place has the cells
        // of its function, where the table for those says.
        let ctx = b.use_var(self.ctx);
        let sites = self.table.cells(b, self.one, from.within)?;
        let of = b.ins().uload32(sites, cell + SITE_SHAPE);
        let same = b.ins().icmp(IntCC::Equal, of, shape);
        let ok = b.create_block();
        let Some(likely) = self.meets_others(pc) else {
            b.ins().brif(same, ok, fb);
            b.switch_to_block(ok);
            let distance = b.ins().uload16(sites, cell + SITE_OFFSET);
            return Ok(Place { first, distance });
        };
        let distance = *(self.distance).get_or_insert_with(|| b.declare_var(ADDRESS));
        let [last, other, before] = [(); 3].map(|()| b.create_block());
        b.ins().brif(same, last, other);
        b.switch_to_block(last);
        let there = b.ins().uload16(sites, cell + SITE_OFFSET);
        b.def_var(distance, there);
        b.ins().jump(ok, &[]);
        // The row the cell and the shape share (`layout::way_at`): whose it is,
        // and for which shape.
        b.switch_to_block(other);
        if !likely {
            b.set_cold_block(other);
            b.set_cold_block(before);
        }
        let site = b.ins().iadd_imm_s(sites, i64::from(cell));
        let spread = b.ins().imul_imm_s(shape, i64::from(WAY_SPREAD));
        let sum = b.ins().iadd(site, spread);
        let bits = b.ins().iconst(ADDRESS, WAY_BITS as i64);
        let eights = b.ins().band(sum, bits);
        let far = b.ins().imul_imm_s(eights, WAY_SIZE as i64 / 8);
        let ways = b.ins().load(ADDRESS, ctx, CTX_WAYS);
        let row = b.ins().iadd(ways, far);
        let whose = b.ins().load(ADDRESS, row, WAY_SITE);
        let of = b.ins().uload32(row, WAY_CELL + SITE_SHAPE);
        let ours = b.ins().icmp(IntCC::Equal, whose, site);
        let same = b.ins().icmp(IntCC::Equal, of, shape);
        let is_it = b.ins().band(ours, same);
        b.ins().brif(is_it, before, fb);
        b.switch_to_block(before);
        let there = b.ins().uload16(row, WAY_CELL + SITE_OFFSET);
        b.def_var(distance, there);
        b.ins().jump(ok, &[]);
        b.switch_to_block(ok);
        let distance = b.use_var(distance);
        Ok(Place { first, distance })
    }

    /// Whether the field instruction at `pc` is to look for the shapes it met
    /// before the last one: `Some(true)` where a run saw it meet several, and
    /// `None` where a run saw one or never came there. With no run to go by it
    /// is, in a loop, as something that seldom happens.
    fn meets_others(&self, pc: u32) -> Option<bool> {
        match self.sites.several_shapes(pc) {
            Some(several) => several.then_some(true),
            None if !self.profiled && self.around(pc).is_some() => Some(false),
            None => None,
        }
    }

    // ----- a value inside a value --------------------------------------------

    /// The block the form of the instruction at `pc` goes on in: the one
    /// made for it where it is the last of an access ([`Emit::reached`]).
    fn join_of(&mut self, b: &mut Builder, pc: u32) -> Block {
        *self.joins.entry(pc).or_insert_with(|| b.create_block())
    }

    /// Where `first` starts an access ([`paths`]): what its instructions do
    /// in one, with no register taking the lists and maps on the way. They
    /// are looked at where they lie ([`Emit::inside`]), so the runtime
    /// counts no share of them and frees none, and what is in view stays
    /// in view for the next access that goes the same way.
    ///
    /// Nothing is written until everything that could fail has been tested.
    /// Where the instructions would do anything else than read or store a
    /// value where it lies, it goes on in the block that is being filled
    /// when this returns: the forms the instructions have by themselves,
    /// from the first, each with its own fall back. When it did what they
    /// do it goes on where the last one's form does.
    ///
    /// The registers it leaves out writing (what the reads on the way give,
    /// and the indexes computed there) are read by nothing afterwards. They
    /// keep what they held, except that one the instructions would leave a
    /// number in is freed of what owns memory, as an inline write frees it:
    /// the next write may count on it.
    fn reached(&mut self, b: &mut Builder, first: &DecodedInstr) -> Result<(), String> {
        let accesses = self.accesses;
        let Some(access) = accesses.get(&first.pc) else {
            return Ok(());
        };
        let pc = first.pc;
        let last = access.last();
        let loan = self.loan_by(last.pc);
        // They are written, as far as the script goes, and hold something
        // else than the last time: nothing is in view by a path that names
        // one.
        for r in access.unwritten() {
            self.written(b, r);
        }
        let other = b.create_block();
        let done = self.join_of(b, last.pc);
        // The indexes, in the order the instructions compute and read them:
        // no register is written, so each comes from where it was before
        // the first, or from what was computed since.
        let mut made: BTreeMap<u32, Opd> = BTreeMap::new();
        let mut indexes = Vec::with_capacity(access.steps.len());
        for d in access.in_order() {
            if access.between.iter().any(|x| x.pc == d.pc) {
                let v = self.on_the_way(b, pc, &d, &made, other)?;
                made.insert(d.a, v);
            } else {
                let index = paths::index(&d);
                indexes.push(index.map(|r| self.as_made(b, pc, r, &made)));
            }
        }
        // The whole way to a list or a map that stays where it lies: its
        // indexes are kept with it.
        let loan = loan.filter(|i| self.loans[*i].access.start() == pc);
        if loan.is_some() {
            for x in indexes.iter_mut().flatten() {
                *x = Opd::Int(self.index_of(b, *x, other));
            }
        }
        let value = paths::stored(last).map(|r| {
            let v = self.operand(b, pc, r);
            self.value_for(b, last.pc, v, other)
        });
        let at = self.place(b, access, access.steps.len() - 1, &indexes, other, other)?;
        for r in made.keys().filter(|r| **r != last.a) {
            self.over(b, pc, *r, other);
        }
        match value {
            Some(value) => self.write_at(b, last.pc, at, value, other),
            None => match loan {
                Some(i) => self.lend(b, i, &indexes, other)?,
                None => self.read_at(b, pc, last.a, at, other),
            },
        }
        b.ins().jump(done, &[]);
        b.switch_to_block(other);
        Ok(())
    }

    // ----- what is lent -------------------------------------------------------

    /// The loan that may stand before the instruction at `pc` for register
    /// `r`.
    fn loan_of(&self, pc: u32, r: u32) -> Option<usize> {
        let here = self.lent_before.get(&pc)?;
        here.iter().copied().find(|i| self.loans[*i].reg == r)
    }

    /// The loan of what the instruction at `pc` reads.
    fn loan_by(&self, pc: u32) -> Option<usize> {
        self.loans.iter().position(|l| l.given_by().pc == pc)
    }

    fn lent_now(&self, b: &mut Builder, i: usize, is: bool) {
        let is = b.ins().iconst(types::I64, i64::from(is));
        b.ins().stack_store(is, self.lent[i].slot, Lent::IS);
    }

    fn is_lent(&self, b: &mut Builder, i: usize) -> Value {
        b.ins().stack_load(self.lent[i].slot, Lent::IS)
    }

    /// What the loan `i` keeps at `at` of its place ([`Lent`]).
    fn lent_word(&self, b: &mut Builder, i: usize, at: i32) -> Value {
        let slot = self.lent[i].slot;
        b.ins().stack_load(slot, at)
    }

    /// The instruction at `pc` runs by itself: the register of what it would
    /// have lent gets it.
    fn not_lent(&self, b: &mut Builder, pc: u32) {
        if let Some(i) = self.loan_by(pc) {
            self.lent_now(b, i, false);
        }
    }

    /// The indexes that led to loan `i`, and none for what looks into it.
    fn lent_indexes(&self, b: &mut Builder, i: usize) -> Vec<Option<Opd>> {
        let steps = &self.loans[i].access.steps;
        let slot = self.lent[i].slot;
        let mut out = Vec::with_capacity(steps.len());
        let mut at = Lent::INDEXES;
        for step in &steps[..steps.len() - 1] {
            let kept = paths::index(step).map(|_| {
                let index = b.ins().stack_load(slot, at);
                Opd::Int(index)
            });
            out.push(kept);
            at += 8;
        }
        out.push(None);
        out
    }

    /// The list or the map that the way of loan `i` ends at stays where it
    /// lies: its register is not written, and is known not to be. `indexes`
    /// are the ones that led there, ints. To `fb` with nothing written when
    /// it is not what the instructions that read the register look into.
    fn lend(
        &mut self,
        b: &mut Builder,
        i: usize,
        indexes: &[Option<Opd>],
        fb: Block,
    ) -> Result<(), String> {
        let loans = self.loans;
        let access = &loans[i].access;
        let n = access.steps.len() - 1;
        let mut all = indexes.to_vec();
        all.push(None);
        let (first, of) = self.inside(b, access, n, &all, fb, fb)?;
        let view = self.inner.get(&lent_from(&loans[i])).copied();
        let view = view.ok_or("no view was made for what is lent")?;
        let slot = self.lent[i].slot;
        let holder = b.ins().stack_load(view.slot, InView::HOLDER);
        for (v, at) in [(first, Lent::FIRST), (of, Lent::OF), (holder, Lent::HOLDER)] {
            b.ins().stack_store(v, slot, at);
        }
        if self.mode == Mode::Audited {
            let mut at = Lent::INDEXES;
            for index in indexes {
                if let Some(Opd::Int(x)) = index {
                    b.ins().stack_store(*x, self.lent[i].slot, at);
                }
                at += 8;
            }
        }
        self.lent_now(b, i, true);
        // Another list or map is in the register from here on, as far as
        // the paths that start there go.
        self.written(b, loans[i].reg);
        Ok(())
    }

    /// [`Emit::seen`] of a register that may have been lent what it holds
    /// ([`Loan`]): its values are where they were when it was. Once the
    /// register has it the runtime is asked at each use, and nothing is kept:
    /// that is after an inline form's test has failed, and what this side
    /// learned would have to be carried on by the other.
    fn lent_view(
        &mut self,
        b: &mut Builder,
        pc: u32,
        i: usize,
        is: Is,
        fb: Block,
        not_it: Option<Block>,
    ) -> Result<(Value, Value), String> {
        let have = b.create_block();
        let first = b.append_block_param(have, ADDRESS);
        let of = b.append_block_param(have, types::I64);
        let (by_path, by_register) = (b.create_block(), b.create_block());
        let lent = self.is_lent(b, i);
        b.ins().brif(lent, by_path, by_register);
        b.switch_to_block(by_path);
        let was = [Lent::FIRST, Lent::OF].map(|at| self.lent_word(b, i, at));
        if self.mode == Mode::Audited {
            self.still_lent(b, pc, i, was)?;
        }
        b.ins().jump(have, &was);
        b.switch_to_block(by_register);
        let loans = self.loans;
        let (x, y) = self.asked(b, pc, loans[i].reg, is, fb, not_it);
        b.ins().jump(have, &[x, y]);
        b.switch_to_block(have);
        Ok((first, of))
    }

    /// In [`Mode::Audited`]: the whole way to what loan `i` is of is gone
    /// again, and the body stops with `Defect(pc)` unless that ends where it
    /// did (`was`) when it was lent.
    fn still_lent(
        &mut self,
        b: &mut Builder,
        pc: u32,
        i: usize,
        was: [Value; 2],
    ) -> Result<(), String> {
        let lost = b.create_block();
        let loans = self.loans;
        let indexes = self.lent_indexes(b, i);
        let n = indexes.len() - 1;
        let (first, of) = self.inside(b, &loans[i].access, n, &indexes, lost, lost)?;
        let same = b.ins().icmp(IntCC::Equal, first, was[0]);
        let same_of = b.ins().icmp(IntCC::Equal, of, was[1]);
        let both = b.ins().band(same, same_of);
        let on = b.create_block();
        b.ins().brif(both, on, lost);
        self.defect(b, lost, pc);
        b.switch_to_block(on);
        Ok(())
    }

    /// Before the instruction at `pc`: every register gets what it was lent.
    /// Whatever reads the frame next finds it as the instructions left it.
    fn deliver_all(&mut self, b: &mut Builder, pc: u32) {
        for i in self.lent_before.get(&pc).into_iter().flatten() {
            self.deliver(b, pc, *i);
        }
    }

    /// The register of loan `i` gets what it was lent, if it was: a share of
    /// it. It lies where it did: nothing that could have moved it, or put
    /// another value in its place, has run since.
    fn deliver(&mut self, b: &mut Builder, pc: u32, i: usize) {
        let due = b.create_block();
        let on = b.create_block();
        let lent = self.is_lent(b, i);
        b.ins().brif(lent, due, on);
        b.switch_to_block(due);
        b.set_cold_block(due);
        let lost = b.create_block();
        match self.held_at(b, i, lost) {
            Ok(at) => {
                let to = self.loans[i].reg;
                let tag = b.ins().load(types::I8, at, value::TAG as i32);
                let bits = b.ins().load(types::I64, at, value::PAYLOAD as i32);
                self.share_any(b, tag, bits);
                // What the register held may be the last to hold what the value
                // lies in: it is let go of once the value is shared.
                let ready = b.create_block();
                b.set_cold_block(ready);
                self.let_go(b, pc, to, ready, lost);
                b.switch_to_block(ready);
                self.takes(b, to, tag, bits);
                self.lent_now(b, i, false);
                b.ins().jump(on, &[]);
            }
            Err(why) => {
                self.broken.get_or_insert(why);
                b.ins().jump(on, &[]);
            }
        }
        self.defect(b, lost, pc);
        b.switch_to_block(on);
    }

    /// Where the value lies that loan `i` is of. In [`Mode::Audited`] the
    /// way to it is gone again: to `lost` unless it ends there.
    fn held_at(&mut self, b: &mut Builder, i: usize, lost: Block) -> Result<Value, String> {
        let at = self.lent_word(b, i, Lent::HOLDER);
        if self.mode == Mode::Audited {
            let loans = self.loans;
            let indexes = self.lent_indexes(b, i);
            let n = indexes.len() - 2;
            let now = self.place(b, &loans[i].access, n, &indexes, lost, lost)?;
            let now = now.address_aside(b);
            let same = b.ins().icmp(IntCC::Equal, now, at);
            let still = b.create_block();
            b.ins().brif(same, still, lost);
            b.switch_to_block(still);
        }
        Ok(at)
    }

    /// Before `doing`, the instructions at `pc` that are emitted in one: a
    /// register that one of them reads for itself, and not to look into, gets
    /// what it was lent. (A register that the way to it names is written by
    /// no instruction before the last that reads it: [`paths::paths`].)
    fn deliver_for(&mut self, b: &mut Builder, pc: u32, doing: &[DecodedInstr]) {
        for i in self.lent_before.get(&pc).into_iter().flatten() {
            let loans = self.loans;
            let loan = &loans[*i];
            let wants = |d: &DecodedInstr| {
                let read = typed::reads(d, self.f).contains(&loan.reg);
                let looks = paths::object(d) == Some(loan.reg)
                    && paths::index(d) != Some(loan.reg)
                    && paths::stored(d) != Some(loan.reg);
                read && !looks
            };
            if doing.iter().any(wants) {
                self.deliver(b, pc, *i);
            }
        }
    }

    /// Register `r` as the instructions of an access that starts at `pc`
    /// have it: what one of them put in it, or what it held before them.
    fn as_made(&mut self, b: &mut Builder, pc: u32, r: u32, made: &BTreeMap<u32, Opd>) -> Opd {
        match made.get(&r) {
            Some(v) => *v,
            None => self.operand(b, pc, r),
        }
    }

    /// What an instruction that computes an index on the way gives, an int:
    /// to `fb` when it gives anything else, or raises. Nothing is written.
    fn on_the_way(
        &mut self,
        b: &mut Builder,
        pc: u32,
        d: &DecodedInstr,
        made: &BTreeMap<u32, Opd>,
        fb: Block,
    ) -> Result<Opd, String> {
        let at = match d.op {
            Op::LOADINT => return Ok(Opd::Int(b.ins().iconst(types::I64, i64::from(d.b_s)))),
            Op::LOADK => return self.konst(b, d.b_u),
            Op::MOV => return Ok(self.as_made(b, pc, d.b_u, made)),
            Op::GETUP => self.captured(b, d.pc, self.flow.captured(d.b_u), fb)?,
            Op::GETFIELD => {
                let (first, shape) = self.map_view(b, d.pc, d.b_u, fb)?;
                self.field_at(b, d.pc, first, shape, fb)?
            }
            Op::GETINDEX => {
                let x = self.as_made(b, pc, d.c, made);
                let index = self.index_of(b, x, fb);
                self.element(b, d.pc, d.b_u, index, fb, None)?
            }
            _ => {
                let x = self.as_made(b, pc, d.b_u, made);
                let y = match d.op {
                    Op::ADD | Op::SUB | Op::MUL | Op::MOD => self.as_made(b, pc, d.c, made),
                    _ => self.konst(b, d.c)?,
                };
                let (x, y) = (self.index_of(b, x, fb), self.index_of(b, y, fb));
                return Ok(Opd::Int(self.int_op(b, d.op, x, y, fb)?));
            }
        };
        let at = at.address(b);
        // A value of a map or a list the register holds: an int, or not one
        // machine code has an index of.
        let tag = b.ins().load(types::I8, at, value::TAG as i32);
        let is = b.ins().icmp_imm_s(IntCC::Equal, tag, i64::from(value::INT));
        let ok = b.create_block();
        b.ins().brif(is, ok, fb);
        b.switch_to_block(ok);
        let bits = b.ins().load(types::I64, at, value::PAYLOAD as i32);
        Ok(Opd::Int(bits))
    }

    /// Where the value lies that step `n` of `access` names, with `indexes`
    /// the index of each step that has one. To `fb` when there is no such
    /// value, and to `untold` when a field's own instruction has not found
    /// it in a map of this shape yet.
    fn place(
        &mut self,
        b: &mut Builder,
        access: &Access,
        n: usize,
        indexes: &[Option<Opd>],
        fb: Block,
        untold: Block,
    ) -> Result<Place, String> {
        let d = &access.steps[n];
        let (first, of) = self.inside(b, access, n, indexes, fb, untold)?;
        match indexes[n] {
            None => self.field_at(b, d.pc, first, of, untold),
            Some(x) => {
                let index = self.index_of(b, x, fb);
                Ok(self.element_at(b, first, of, index, fb))
            }
        }
    }

    /// The list or the map that step `n` of `access` looks into: where its
    /// first value lies, and how many elements it has or its shape. The
    /// first step's is a register's. Any other lies in what the step before
    /// looks into: the runtime is asked for a view of it (`look`) when it is
    /// not in view, and it goes to `fb` when there is none.
    ///
    /// `look` runs no instruction and changes nothing, so every other view
    /// and the frame's address stand.
    fn inside(
        &mut self,
        b: &mut Builder,
        access: &Access,
        n: usize,
        indexes: &[Option<Opd>],
        fb: Block,
        untold: Block,
    ) -> Result<(Value, Value), String> {
        let d = &access.steps[n];
        let is = Is::of(d);
        if let (0, Root::Reg(root)) = (n, access.path.root) {
            return match is {
                Is::Map => self.map_view(b, d.pc, root, fb),
                Is::List => self.view(b, d.pc, root, fb, None),
            };
        }
        let path = access.into(n);
        // In a loop that writes nothing the path names it is asked for
        // once: the loop's own values keep their machine registers.
        let once = settled(self.loops, d.pc, &path);
        let kept = self.inner.get(&(path, is)).copied();
        let Some(view) = kept.filter(|view| once || view.holder) else {
            // Something else lies there the next time this comes by.
            let at = self.holder(b, access, n, indexes, fb, untold)?.address(b);
            return Ok(self.looked_at(b, d.pc, at, is, fb));
        };
        let have = b.create_block();
        let ask = b.create_block();
        let first = view.first(b);
        let kept = self.audited(b);
        b.ins().brif(first, kept.unwrap_or(have), ask);
        if let Some(kept) = kept {
            // The way is gone again, and has to end where it did. Not where
            // one of these instructions has not run yet: another one that
            // goes the same way has, and made the view, but this one's own
            // site says nothing of where its field lies.
            b.switch_to_block(kept);
            let lost = b.create_block();
            let place = self.holder(b, access, n, indexes, lost, have)?;
            let at = place.address(b);
            let got = self.helper(b, HLP_LOOK, self.look_sig, &[at]);
            let found = b
                .ins()
                .icmp_imm_s(IntCC::Equal, got, i64::from(is.answer()));
            let was = (view.first(b), view.of(b));
            let held = self.what_lies_at(b, at);
            self.has_to_hold(b, d.pc, (is, held), found, was, have);
            self.defect(b, lost, d.pc);
        }
        b.switch_to_block(ask);
        if once {
            b.set_cold_block(ask);
        }
        let at = self.holder(b, access, n, indexes, fb, untold)?.address(b);
        if view.holder {
            b.ins().stack_store(at, view.slot, InView::HOLDER);
        }
        let (first, of) = self.looked_at(b, d.pc, at, is, fb);
        view.keep(b, first, of);
        b.ins().jump(have, &[]);
        b.switch_to_block(have);
        Ok((view.first(b), view.of(b)))
    }

    /// The list or the map (`is`) that the value at `at` holds: where its first
    /// value lies, and how many or which shape. To `fb` when it holds none that
    /// can be looked into now. An audited body asks the runtime as well.
    fn looked_at(
        &mut self,
        b: &mut Builder,
        pc: u32,
        at: Value,
        is: Is,
        fb: Block,
    ) -> (Value, Value) {
        let tag = b.ins().load(types::I8, at, value::TAG as i32);
        let is_one = b.ins().icmp_imm_s(IntCC::Equal, tag, i64::from(is.tag()));
        self.only_if(b, is_one, fb);
        let block = b.ins().load(ADDRESS, at, value::PAYLOAD as i32);
        let view = self.view_at(b, block, is, fb);
        if self.mode == Mode::Audited {
            let got = self.helper(b, HLP_LOOK, self.look_sig, &[at]);
            let found = b
                .ins()
                .icmp_imm_s(IntCC::Equal, got, i64::from(is.answer()));
            let held = self.what_lies_at(b, at);
            self.as_the_runtime_has_it(b, pc, (is, held), found, view);
        }
        view
    }

    /// Where the value lies that holds what step `n` of `access` looks into:
    /// in what the step before looks into, or in the captured variable the
    /// way starts from.
    fn holder(
        &mut self,
        b: &mut Builder,
        access: &Access,
        n: usize,
        indexes: &[Option<Opd>],
        fb: Block,
        untold: Block,
    ) -> Result<Place, String> {
        match (n, access.path.root) {
            (0, Root::Captured(one)) => self.captured(b, access.start(), one, fb),
            _ => self.place(b, access, n - 1, indexes, fb, untold),
        }
    }

    /// Where the value lies that the captured variable `one` holds. The
    /// runtime is asked once a body ([`HLP_CAPTURED`]), and for the closure in
    /// a register once for each it holds: the closure or the variable's cell
    /// has it, and neither moves. An audited body asks again at every use and
    /// compares. To `fb` when there is no such variable, which no verified
    /// function asks for.
    fn captured(
        &mut self,
        b: &mut Builder,
        pc: u32,
        one: Captured,
        fb: Block,
    ) -> Result<Place, String> {
        let slot = *self
            .captured
            .get(&(one.closure, one.up))
            .ok_or_else(|| format!("no address was kept for {one:?}"))?;
        let (have, ask) = (b.create_block(), b.create_block());
        let was = b.ins().stack_load(slot, 0);
        b.ins().brif(was, have, ask);
        b.switch_to_block(ask);
        b.set_cold_block(ask);
        let given = self.where_captured(b, one);
        b.ins().stack_store(given, slot, 0);
        b.ins().brif(given, have, fb);
        b.switch_to_block(have);
        let first = b.ins().stack_load(slot, 0);
        if self.mode == Mode::Audited {
            let given = self.where_captured(b, one);
            let same = b.ins().icmp(IntCC::Equal, first, given);
            let (on, moved) = (b.create_block(), b.create_block());
            b.ins().brif(same, on, moved);
            self.defect(b, moved, pc);
            b.switch_to_block(on);
        }
        let distance = b.ins().iconst(ADDRESS, 0);
        Ok(Place { first, distance })
    }

    /// The runtime says where the captured variable `one` lies: what the
    /// function captured itself, or what the closure in a register did.
    fn where_captured(&mut self, b: &mut Builder, one: Captured) -> Value {
        match one.closure {
            None => self.seldom(b, HLP_CAPTURED, one.up, ADDRESS),
            Some(reg) => {
                let up = b.ins().iconst(ADDRESS, i64::from(one.up));
                self.seldom_at(b, HLP_CAPTURED_IN, reg, up, ADDRESS)
            }
        }
    }

    /// `getup A, B`: `R(A)` takes what the captured variable `B` holds, from
    /// where it lies, as [`Emit::read_at`] takes a value of a list.
    fn getup(&mut self, b: &mut Builder, d: &DecodedInstr) -> Result<(), String> {
        self.reached(b, d)?;
        let fb = b.create_block();
        let join = self.join_of(b, d.pc);
        let at = self.captured(b, d.pc, self.flow.captured(d.b_u), fb)?;
        self.read_at(b, d.pc, d.a, at, fb);
        b.ins().jump(join, &[]);
        self.fall_back(b, d, fb, join)?;
        b.switch_to_block(join);
        Ok(())
    }

    /// `setup A, B`: the captured variable `A` takes a value that owns no
    /// memory, over one that owns none. Nothing is in view by a way that
    /// names the variable.
    fn setup(&mut self, b: &mut Builder, d: &DecodedInstr) -> Result<(), String> {
        let one = self.flow.captured(d.a);
        self.forget_inner(b, |path| path.names_captured(one));
        let fb = b.create_block();
        let join = b.create_block();
        let v = self.operand(b, d.pc, d.b_u);
        let value = self.value_for(b, d.pc, v, fb);
        let at = self.captured(b, d.pc, one, fb)?;
        self.write_at(b, d.pc, at, value, fb);
        b.ins().jump(join, &[]);
        self.fall_back(b, d, fb, join)?;
        b.switch_to_block(join);
        Ok(())
    }

    /// The innermost loop around `pc`.
    fn around(&self, pc: u32) -> Option<&LoopFacts> {
        innermost(self.loops, pc)
    }

    /// What `list`, `fields` or `look` just gave a view on, as the context
    /// has it.
    fn given(&self, b: &mut Builder) -> (Value, Value) {
        let ctx = b.use_var(self.ctx);
        let first = b.ins().load(ADDRESS, ctx, CTX_LEFT);
        let of = b.ins().load(types::I64, ctx, CTX_RIGHT);
        (first, of)
    }

    /// In [`Mode::Audited`], a block for where a view is taken to hold, in
    /// which the runtime is asked for it again ([`Emit::has_to_hold`]). None
    /// in every other mode: the body goes on with the view at once.
    fn audited(&self, b: &mut Builder) -> Option<Block> {
        (self.mode == Mode::Audited).then(|| b.create_block())
    }

    /// The tag of the value at `at`, and the block it points to if it does.
    fn what_lies_at(&self, b: &mut Builder, at: Value) -> (Value, Value) {
        let tag = b.ins().load(types::I8, at, value::TAG as i32);
        (tag, b.ins().load(ADDRESS, at, value::PAYLOAD as i32))
    }

    /// In [`Mode::Audited`], where machine code read a view by itself: the
    /// runtime was asked for it too and answered `given`. The body stops with
    /// `Defect(pc)` unless that is `view` ([`Emit::has_to_hold`]).
    fn as_the_runtime_has_it(
        &mut self,
        b: &mut Builder,
        pc: u32,
        of: (Is, (Value, Value)),
        given: Value,
        view: (Value, Value),
    ) {
        let have = b.create_block();
        self.has_to_hold(b, pc, of, given, view, have);
        b.switch_to_block(have);
    }

    /// The end of such a block: the runtime answered `given`, and it goes
    /// on in `have` when that is a view and the one that `was` kept, and
    /// stops with `Defect(pc)` when it is not. What it was asked of is a list
    /// or a map (`is`), as a value of this tag and this block.
    ///
    /// The runtime has no place to give of a field in a map with no entry.
    /// Machine code has the map's shape in view all the same: no site knows a
    /// field of it, so nobody reads where it says the first one lies.
    fn has_to_hold(
        &mut self,
        b: &mut Builder,
        pc: u32,
        (is, (tag, block)): (Is, (Value, Value)),
        given: Value,
        (first, of): (Value, Value),
        have: Block,
    ) {
        let (gave, none, lost) = (b.create_block(), b.create_block(), b.create_block());
        b.ins().brif(given, gave, none);
        b.switch_to_block(gave);
        let (now, now_of) = self.given(b);
        let same = b.ins().icmp(IntCC::Equal, now, first);
        let same_of = b.ins().icmp(IntCC::Equal, now_of, of);
        let both = b.ins().band(same, same_of);
        b.ins().brif(both, have, lost);
        b.switch_to_block(none);
        match is {
            Is::List => {
                b.ins().jump(lost, &[]);
            }
            Is::Map => {
                let is_map = b.ins().icmp_imm_s(IntCC::Equal, tag, i64::from(value::MAP));
                self.only_if(b, is_map, lost);
                let is_empty = self.has_no_entry(b, block);
                b.ins().brif(is_empty, have, lost);
            }
        }
        self.defect(b, lost, pc);
    }

    /// Fill `bad`: the body stops with `Defect(pc)`.
    fn defect(&mut self, b: &mut Builder, bad: Block, pc: u32) {
        b.switch_to_block(bad);
        b.set_cold_block(bad);
        self.stops(b, Stop::Defect, pc);
    }

    /// `R(dst)` takes the value at `place`, which is in view, and it goes on
    /// in the block being filled. A value that owns memory is shared: its
    /// block counts one holder more. To `fb` when the register cannot be
    /// written here.
    ///
    /// The type pass has `R(dst)` as anything after a read: it is in the
    /// frame.
    fn read_at(&mut self, b: &mut Builder, pc: u32, dst: u32, place: Place, fb: Block) {
        let at = place.address(b);
        let tag = b.ins().load(types::I8, at, value::TAG as i32);
        // The value is read whole, and shared, before `R(dst)` is made ready:
        // the register may hold what the value lies in (`x = x[i]`), and
        // clearing it may free that.
        let bits = b.ins().load(types::I64, at, value::PAYLOAD as i32);
        self.share_any(b, tag, bits);
        self.over(b, pc, dst, fb);
        self.takes(b, dst, tag, bits);
    }

    /// Register `r`, which owns nothing, gets a value.
    fn takes(&mut self, b: &mut Builder, r: u32, tag: Value, bits: Value) {
        let frame = b.use_var(self.frame);
        let to = Self::slot(r);
        b.ins().store(tag, frame, to + value::TAG as i32);
        b.ins().store(bits, frame, to + value::PAYLOAD as i32);
        self.forget_view(b, r);
    }

    /// The value at `place` becomes `tag` and `payload`, and the one that was
    /// there is let go of. To `fb` with nothing changed when that is the last
    /// holder of what it owns, which the runtime frees, and at an instruction
    /// that has to leave what owns memory where it is
    /// ([`Emit::may_replace`]).
    ///
    /// `payload` is none for a value that has none. A value that owns memory
    /// is shared with the place it came from.
    fn write_at(
        &mut self,
        b: &mut Builder,
        pc: u32,
        place: Place,
        (tag, payload): (Value, Option<Value>),
        fb: Block,
    ) {
        let at = place.address(b);
        let old = b.ins().load(types::I8, at, value::TAG as i32);
        let owned = self.owns(b, old);
        if self.may_replace(pc) {
            let (aside, plain) = (b.create_block(), b.create_block());
            b.set_cold_block(aside);
            b.ins().brif(owned, aside, plain);
            b.switch_to_block(aside);
            // It may be what a register was lent, or what holds that.
            self.deliver_all(b, pc);
            let of = b.ins().load(ADDRESS, at, value::PAYLOAD as i32);
            self.unshare(b, of, fb);
            // A row that lay here is in view no more, and neither is what is
            // in it.
            self.forget_inner(b, |_| true);
            b.ins().jump(plain, &[]);
            b.switch_to_block(plain);
            if let Some(bits) = payload.filter(|bits| b.type_of(*bits) == types::I64) {
                self.share_any(b, tag, bits);
            }
        } else {
            let plain = b.create_block();
            b.ins().brif(owned, fb, plain);
            b.switch_to_block(plain);
        }
        b.ins().store(tag, at, value::TAG as i32);
        if let Some(p) = payload {
            b.ins().store(p, at, value::PAYLOAD as i32);
        }
    }

    /// Register `r` is written: nothing is in view by a path that names it.
    fn written(&self, b: &mut Builder, r: u32) {
        self.forget_inner(b, |path| path.names(r));
        self.forget_which(b, r);
    }

    /// Register `r` may hold another function than it did.
    fn forget_which(&self, b: &mut Builder, r: u32) {
        if let Some(holds) = self.asked.get(&r) {
            b.ins().stack_store(self.none, holds.which, 0);
        }
    }

    /// What lies where `which` says is not in view any more.
    fn forget_inner(&self, b: &mut Builder, which: impl Fn(&Path) -> bool) {
        for (_, view) in self.inner.iter().filter(|((path, _), _)| which(path)) {
            view.forget(b, self.none);
        }
    }

    /// `getfield A, B, K`: `R(A) = R(B).K` for a map of the shape the
    /// instruction last found the field in, and a value that owns no
    /// memory: the value is copied from where it lies. Anything else
    /// is the runtime's: a map of another shape or of none (it finds
    /// the field, and the instruction learns the shape), a value that
    /// is a string, a list or a map (it is shared), what is no map and
    /// a map without the field (the interpreter's error).
    fn getfield(&mut self, b: &mut Builder, d: &DecodedInstr) -> Result<(), String> {
        self.reached(b, d)?;
        self.not_lent(b, d.pc);
        let pc = d.pc;
        let fb = b.create_block();
        let join = self.join_of(b, pc);
        let at = self.site(b, pc, d.b_u, fb)?;
        self.read_at(b, pc, d.a, at, fb);
        b.ins().jump(join, &[]);
        self.fall_back(b, d, fb, join)?;
        b.switch_to_block(join);
        Ok(())
    }

    /// `setfield A, K, C`: `R(A).K = R(C)` for a map of the shape the
    /// instruction last found the field in, a value that owns no
    /// memory and a field that holds one that owns none (so nothing is
    /// freed and nothing shared): the value is stored where the
    /// field's lies. A field the map does not have yet is the
    /// runtime's to add, and nothing is in view after that ([`moves`]).
    fn setfield(&mut self, b: &mut Builder, d: &DecodedInstr) -> Result<(), String> {
        let pc = d.pc;
        let fb = b.create_block();
        let join = self.join_of(b, pc);
        let v = self.operand(b, pc, d.c);
        let value = self.value_for(b, pc, v, fb);
        let at = self.site(b, pc, d.a, fb)?;
        self.write_at(b, pc, at, value, fb);
        b.ins().jump(join, &[]);
        self.fall_back(b, d, fb, join)?;
        b.switch_to_block(join);
        Ok(())
    }

    /// The square root of `x`, a number: to `fb` where it is below zero.
    fn root_of(&mut self, b: &mut Builder, x: Opd, fb: Block) -> Opd {
        let v = self.float_of(b, x);
        let zero = b.ins().f64const(0.0);
        // Not a number (NaN) is not below zero: the builtin gives its
        // root, which is not a number either.
        let below = b.ins().fcmp(FloatCC::LessThan, v, zero);
        let ok = b.create_block();
        b.ins().brif(below, fb, ok);
        b.switch_to_block(ok);
        Opd::Float(b.ins().sqrt(v))
    }

    /// An instruction with no inline form that the runtime runs where
    /// the frame stands ([`Emit::quick`]), and the interpreter when the
    /// runtime does not.
    fn quick_form(&mut self, b: &mut Builder, d: &DecodedInstr) -> Result<(), String> {
        let join = b.create_block();
        self.fall_back_here(b, d, join)?;
        b.switch_to_block(join);
        Ok(())
    }

    /// [`Emit::quick_form`] for an instruction that is classed as one with
    /// nothing to ask ([`class_of`]) and is the runtime's all the same: the
    /// `callb` of a check whose comparison is not machine code in the same
    /// block ([`checks_left_out`]). The runtime is asked first, as for any
    /// instruction of its kind.
    fn asked_form(&mut self, b: &mut Builder, d: &DecodedInstr) -> Result<(), String> {
        let join = b.create_block();
        self.fall_back_as(b, d, join, false)?;
        b.switch_to_block(join);
        Ok(())
    }

    /// Whether `tag`, the tag of a value, is one of the tags from `first` to
    /// `last`: one compare. The tags of a name follow one another
    /// ([`Named::run`]).
    fn one_of(&self, b: &mut Builder, tag: Value, (first, last): (u8, u8)) -> Value {
        if first == last {
            return b.ins().icmp_imm_s(IntCC::Equal, tag, i64::from(first));
        }
        let from_first = b.ins().iadd_imm_s(tag, -i64::from(first));
        let more = i64::from(last - first);
        b.ins()
            .icmp_imm_s(IntCC::UnsignedLessThanOrEqual, from_first, more)
    }

    /// The comparison `d` that ends a check of a value's type by its name
    /// ([`crate::names`]): `type_of(x) == "int"` is whether the tag of `x`
    /// is an int's. A constant where the type of `x` is known; one compare
    /// of the tag in the frame otherwise. Neither the name nor the text is
    /// read, so it is the same whoever ran the instructions in front of it.
    ///
    /// An `eqj` and a `nej` write nothing and fail for nothing. An `eqk`
    /// writes its bool, over a register the runtime can always free (none
    /// of a check carries a cell); were it ever not to, the body leaves in
    /// front of the check, where nothing of it has been written, or in
    /// front of the comparison where the instructions before it were run.
    fn name_is(&mut self, b: &mut Builder, d: &DecodedInstr, named: Named) -> Result<(), String> {
        let (pc, next) = (d.pc, d.pc + d.width);
        let holds = match named.of {
            Operand::Reg(r) => {
                let r = u32::from(r);
                match self.operand(b, pc, r) {
                    Opd::Reg(r) => match named.run() {
                        Some(run) => {
                            let tag = self.tag(b, r);
                            self.one_of(b, tag, run)
                        }
                        // A text that is no kind's name.
                        None => b.ins().iconst(types::I8, 0),
                    },
                    x => {
                        let tag = tag_known(x).ok_or("a known operand with no tag")?;
                        b.ins().iconst(types::I8, i64::from(named.holds_for(tag)))
                    }
                }
            }
            Operand::Const(k) => {
                let k = self.f.constants.get(k as usize);
                let tag = k.map(names::tag_of_constant);
                let tag = tag.ok_or("a check of a constant the function does not have")?;
                b.ins().iconst(types::I8, i64::from(named.holds_for(tag)))
            }
        };
        let join = b.create_block();
        if d.op != Op::EQK {
            let jumps = match named.jumps(d, true) {
                Some(true) => holds,
                Some(false) => b.ins().bxor_imm_s(holds, 1),
                None => return Err(format!("{:?} ends no check", d.op)),
            };
            self.branch(b, d, jumps, join)?;
            b.switch_to_block(join);
            return Ok(());
        }
        let out = b.create_block();
        let v = b.ins().uextend(types::I64, holds);
        self.over(b, pc, d.a, out);
        self.write(b, pc, next, d.a, Opd::Bool(v));
        b.ins().jump(join, &[]);
        b.switch_to_block(out);
        b.set_cold_block(out);
        let back_to = match self.left_out.contains(&named.first) {
            true => named.first,
            false => pc,
        };
        self.leave(b, back_to);
        self.filled = false;
        b.switch_to_block(join);
        Ok(())
    }

    fn flush_steps(&self, b: &mut Builder) {
        let ctx = b.use_var(self.ctx);
        let s = b.use_var(self.steps);
        b.ins().store(s, ctx, CTX_STEPS_LEFT);
    }

    /// Whether nobody reads `r` again from `pc` on before something
    /// writes it: such a register is not stored at a way out, not
    /// compared where the body takes the frame, and not written where
    /// two ways meet. Its place in the frame keeps an older value, which
    /// nothing reads: what a turn of a loop computed on its way is not
    /// stored at the turn's end.
    fn unread(&self, pc: u32, r: u32) -> bool {
        !self.live.before(pc, r)
    }

    /// `r` is held as a type at `pc` and nobody reads it again
    /// ([`Emit::unread`]), where the frame is the interpreter's word:
    /// it is not compared. What its place holds is freed when it owns
    /// memory, since the body's next write to a register held as a
    /// number is a plain store ([`Emit::over`]). Nothing to do where
    /// the pass proves the type with no guess: its place has a value of
    /// it, or an older number, and either owns nothing.
    fn free_unread(&mut self, b: &mut Builder, pc: u32, r: u32) {
        let proven = self.types.proven_before(pc).get(r as usize).copied();
        if proven.is_some_and(|t| tag_of(t).is_some()) {
            return;
        }
        self.free_dead(b, pc, r);
    }

    /// Have every register held before `pc` that is read again
    /// ([`Emit::unread`]) in the frame. One whose place has its value already is not
    /// written again ([`crate::unstored`]).
    fn sync(&mut self, b: &mut Builder, pc: u32) {
        self.deliver_all(b, pc);
        for r in 0..self.flow.reg_count {
            if self.unread(pc, r) {
                continue;
            }
            if let Some(t) = self.held(pc, r) {
                match self.unstored.before(pc, r) {
                    true => self.write_back(b, pc, r, t),
                    false => self.audit(b, pc, r, t),
                }
            }
        }
    }

    /// Write `r`, held as a `t`, to its place in the frame, at `pc` or
    /// on a way from it.
    fn write_back(&mut self, b: &mut Builder, pc: u32, r: u32, t: Ty) {
        let var = self.var(b, r, t);
        let v = b.use_var(var);
        self.audit_plain(b, pc, r);
        self.store(b, r, known(t, v));
    }

    /// `r`, held as a `t`, is not written to the frame because its place
    /// has its value: in [`Mode::Audited`] that is looked at, and the
    /// body stops with `Defect(pc)` where the place has another.
    fn audit(&mut self, b: &mut Builder, pc: u32, r: u32, t: Ty) {
        let (Mode::Audited, Some(tag)) = (self.mode, tag_of(t)) else {
            return;
        };
        let var = self.var(b, r, t);
        let v = b.use_var(var);
        let (there, here) = match t {
            Ty::Float => {
                let bits = b.ins().bitcast(types::I64, v);
                (self.bits(b, r), bits)
            }
            Ty::Bool => (self.boolean(b, r), v),
            _ => (self.bits(b, r), v),
        };
        let is = self.tag_is(b, r, tag);
        let same = b.ins().icmp(IntCC::Equal, there, here);
        let ok = b.ins().band(is, same);
        self.defect_unless(b, pc, ok);
    }

    /// The place of `r` is about to be written with a plain store: in
    /// [`Mode::Audited`] the body stops with `Defect(pc)` where it holds
    /// a value that owns memory, which that store would leak.
    fn audit_plain(&mut self, b: &mut Builder, pc: u32, r: u32) {
        if self.mode != Mode::Audited {
            return;
        }
        let t = self.tag(b, r);
        let plain = b
            .ins()
            .icmp_imm_s(IntCC::UnsignedLessThan, t, i64::from(value::OWNS));
        self.defect_unless(b, pc, plain);
    }

    /// Go on where `ok` holds, and stop with `Defect(pc)` where it does
    /// not.
    fn defect_unless(&mut self, b: &mut Builder, pc: u32, ok: Value) {
        let bad = b.create_block();
        let good = b.create_block();
        b.set_cold_block(bad);
        b.ins().brif(ok, good, bad);
        b.switch_to_block(bad);
        self.stops(b, Stop::Defect, pc);
        b.switch_to_block(good);
    }

    /// Read each of `regs` that is held before `pc` back from the
    /// frame, its tag compared with the type it is held as: the
    /// proven one, or in a body that holds a guess the guessed one or
    /// one that rests on it ([`Emit::read_as`]).
    fn read_back(&mut self, b: &mut Builder, pc: u32, regs: &[u32]) {
        for r in regs {
            let Some(t) = self.held(pc, *r) else {
                continue;
            };
            self.read_as(b, pc, *r, t);
        }
    }

    /// Read `r` from the frame into its machine register as a `t`, its
    /// tag compared with that type first: where the body stands at
    /// `pc` with nothing run there, and the frame holds everything. A
    /// register of another type is [`Emit::not_as_typed`]'s.
    fn read_as(&mut self, b: &mut Builder, pc: u32, r: u32, t: Ty) {
        let Some(tag) = tag_of(t) else {
            return;
        };
        let ok = self.tag_is(b, r, tag);
        let bad = b.create_block();
        let good = b.create_block();
        b.set_cold_block(bad);
        b.ins().brif(ok, good, bad);
        b.switch_to_block(bad);
        self.not_as_typed(b, pc);
        b.switch_to_block(good);
        let v = match t {
            Ty::Float => self.float(b, r),
            Ty::Bool => self.boolean(b, r),
            _ => self.bits(b, r),
        };
        let var = self.var(b, r, t);
        b.def_var(var, v);
    }

    /// A register's place in the frame does not hold what the body
    /// took it to hold, where the body reads it from the frame at `pc`
    /// with nothing run there. In a body that holds no guess that is a
    /// defect of the type pass: `Defect(pc)`. In one that holds a guess
    /// the type may rest on it, so it is the guess's leave (decision
    /// 0010, section 1). Nothing is written back: at a landing nothing
    /// was read, and after a call of the runtime everything held was
    /// written before the call.
    fn not_as_typed(&mut self, b: &mut Builder, pc: u32) {
        if self.guessing {
            self.leave_on_a_guess(b, pc, &[]);
        } else {
            self.stops(b, Stop::Defect, pc);
        }
    }

    /// A guess's leave (decision 0010, section 4): `back` is written to
    /// the frame, each register from its machine register as the type
    /// it is held as; the context's flags get the mark that tells the
    /// runtime this stop is a guess's; and the body returns `At(pc)`.
    ///
    /// `back` is every register whose current value is in a machine
    /// register and not in the frame and that is read again
    /// ([`Emit::unread`]), and never the register that failed its
    /// guard: that one's place keeps what the instruction
    /// left there. `pc` is an instruction boundary with nothing run at
    /// it, so it is never a `steps` whose mark the body counted.
    fn leave_on_a_guess(&mut self, b: &mut Builder, pc: u32, back: &[(u32, Ty)]) {
        self.deliver_all(b, pc);
        for (r, t) in back {
            self.write_back(b, pc, *r, *t);
        }
        let ctx = b.use_var(self.ctx);
        let was = b.ins().load(types::I32, ctx, CTX_FLAGS);
        let mark = b
            .ins()
            .iconst(types::I32, i64::from(cig_native::Context::LEFT_ON_A_GUESS));
        let marked = b.ins().bor(was, mark);
        b.ins().store(marked, ctx, CTX_FLAGS);
        self.stops(b, Stop::At, pc);
    }

    /// Return `At(pc)`: the bytecode goes on there, with the frame
    /// whole.
    fn leave(&mut self, b: &mut Builder, pc: u32) {
        self.sync(b, pc);
        self.stops(b, Stop::At, pc);
        self.filled = true;
    }

    /// Call `run(ctx, from, to)` with the frame whole, and take the
    /// frame's address and the steps left again: the stop's bits.
    fn run(&mut self, b: &mut Builder, from: u32, to: u32) -> Value {
        self.sync(b, from);
        self.flush_steps(b);
        let ctx = b.use_var(self.ctx);
        let helpers = b.ins().load(ADDRESS, ctx, CTX_HELPERS);
        let which = self.helper_at(from, HLP_RUN, HLP_RUN_IN);
        let run = b.ins().load(ADDRESS, helpers, which);
        let given = self.given_there(from, to);
        self.give(b, &given);
        self.may_write(b, from, to);
        let to = self.stands_at(from, to);
        let from = self.says_where(b, from);
        let from_v = b.ins().iconst(types::I32, i64::from(from));
        let to_v = b.ins().iconst(types::I32, i64::from(to));
        let stop = b
            .ins()
            .call_indirect(self.run_sig, run, &[ctx, from_v, to_v])[0];
        self.reload_context(b);
        stop
    }

    /// Call `again(ctx, pc)` with the frame whole: the interpreter runs
    /// the one instruction at `pc`, whose inline form did not cover its
    /// operands. The stop's bits.
    fn again(&mut self, b: &mut Builder, pc: u32) -> Value {
        self.sync(b, pc);
        self.flush_steps(b);
        let given = self.given_there(pc, pc + 1);
        self.give(b, &given);
        self.may_write(b, pc, pc + 1);
        let at = self.says_where(b, pc);
        let again = self.helper_at(pc, HLP_AGAIN, HLP_AGAIN_IN);
        let stop = self.seldom(b, again, at, types::I64);
        self.reload_context(b);
        stop
    }

    /// The registers the instructions of `from..to` can have written,
    /// or have a type proven of that they did not have before: what is
    /// read back from the frame after the interpreter ran them.
    fn touched(&self, from: u32, to: u32) -> Result<BTreeSet<u32>, String> {
        let mut out = BTreeSet::new();
        let mut pc = from;
        while pc < to {
            let d = self.instr(pc)?;
            let w = typed::writes(&d);
            out.extend(w.regs.iter().map(|(r, _)| *r));
            if let Some(above) = w.above {
                out.extend(above..self.flow.reg_count);
            }
            // A counted loop's window is proven by the instruction that
            // checked it, which writes only part of it.
            if matches!(d.op, Op::FORPREP | Op::FORLOOP) {
                out.extend(d.a..d.a.saturating_add(4).min(self.flow.reg_count));
            }
            pc += d.width;
        }
        Ok(out)
    }

    // ----- edges -------------------------------------------------------------

    /// The block an inline instruction at `from` goes to on its way to
    /// `to`, which goes on in `target`: `target` itself, or a block
    /// that first writes to the frame each register held on the way
    /// that `to` does not hold, and on the way into a loop each one the
    /// loop has stored there for its turns ([`crate::unstored`]). The block is filled later
    /// ([`Emit::fill_edges`]): the one being filled is not closed yet.
    fn edge_into(&mut self, b: &mut Builder, from: u32, to: u32, target: Block) -> Block {
        let mut spill = Vec::new();
        let mut audit = Vec::new();
        for r in 0..self.flow.reg_count {
            // A guarded register is in the frame until its guard has
            // run: the block's own way on writes it where it must.
            if self.is_guarded(from, to, r) {
                continue;
            }
            // Nobody reads it at `to` or after: a temporary that is
            // dead at a loop's first pc is not stored a turn.
            if self.unread(to, r) {
                continue;
            }
            if let Some(t) = self.held_on(from, to, r) {
                if self.held(to, r) != Some(t) {
                    // One whose place has its value is not written.
                    match self.unstored.on(from, to, r) {
                        true => spill.push((r, t)),
                        false if self.mode == Mode::Audited => audit.push((r, t)),
                        false => {}
                    }
                } else if self.unstored.on_way_in(from, to, r) {
                    // For a loop's turns, which only read it.
                    spill.push((r, t));
                }
            }
        }
        if spill.is_empty() && audit.is_empty() {
            return target;
        }
        let block = b.create_block();
        self.later.push(EdgeBlock {
            block,
            spill,
            audit: (from, audit),
            target,
        });
        block
    }

    /// [`Emit::edge_into`] the block of `to`.
    fn edge(&mut self, b: &mut Builder, from: u32, to: u32) -> Result<Block, String> {
        if to >= self.end {
            return Err(format!("pc {from} goes on past the function's end"));
        }
        // A turn of a loop with scratch registers goes to its head past
        // the entry: they were made ready when the loop was entered.
        let turn = self
            .plain
            .iter()
            .find(|l| l.start == to && (l.start..l.end).contains(&from))
            .and_then(|l| self.heads.get(&l.start).copied());
        let target = match turn {
            Some(head) => head,
            None => self.block(to)?,
        };
        Ok(self.edge_into(b, from, to, target))
    }

    /// Fill the edge blocks made so far. The block being filled is
    /// closed when this is called.
    fn fill_edges(&mut self, b: &mut Builder) {
        for edge in std::mem::take(&mut self.later) {
            b.switch_to_block(edge.block);
            let (from, stored) = edge.audit;
            for (r, t) in stored {
                self.audit(b, from, r, t);
            }
            for (r, t) in edge.spill {
                self.write_back(b, from, r, t);
            }
            b.ins().jump(edge.target, &[]);
        }
    }

    /// Go on at `to` from the inline instruction at `from`.
    fn go(&mut self, b: &mut Builder, from: u32, to: u32) -> Result<(), String> {
        let blk = self.edge(b, from, to)?;
        b.ins().jump(blk, &[]);
        self.filled = true;
        Ok(())
    }

    /// After the interpreter ran `from..to` and stood at `at`: read
    /// back what it touched that `at` holds, and jump there.
    ///
    /// `joins` says `target` is not the block of `at` but the join of
    /// the one instruction at `from`, which the interpreter or the
    /// runtime ran where its inline form did not cover its operands.
    /// The code after that join is the inline path's too, and takes
    /// every register held on the way from `from` to `at` to be in its
    /// machine register: where two ways meet at `at` and it does not
    /// hold one of them, the block's way on stores that register to the
    /// frame from there ([`Emit::go`]). So what the instruction left
    /// in such a register is read back here as well; without it the
    /// store would write a stale machine register over what the
    /// runtime wrote (#140).
    fn after_run(
        &mut self,
        b: &mut Builder,
        from: u32,
        to: u32,
        at: u32,
        target: Block,
        joins: bool,
    ) -> Result<(), String> {
        let touched = self.touched(from, to)?;
        let (regs, unread): (Vec<u32>, Vec<u32>) = (0..self.flow.reg_count)
            .filter(|r| {
                self.held(at, *r).is_some()
                    && (touched.contains(r) || self.held(from, *r) != self.held(at, *r))
            })
            .partition(|r| !self.unread(at, *r));
        self.read_back(b, at, &regs);
        if joins {
            // What the instruction wrote on this way: `forloop` writes
            // where it jumps back, and this is its way on.
            let d = self.instr(from)?;
            let wrote: BTreeSet<u32> = match d.op {
                Op::FORLOOP => BTreeSet::new(),
                _ => typed::writes(&d).regs.iter().map(|(r, _)| *r).collect(),
            };
            for r in 0..self.flow.reg_count {
                let Some(t) = self.held_on(from, at, r) else {
                    continue;
                };
                // Held at `at` too: read above where it had to be.
                if self.held(at, r) == Some(t) {
                    continue;
                }
                // Nobody reads it again: the way on does not store it
                // ([`Emit::edge_into`]).
                if self.unread(at, r) {
                    continue;
                }
                // Written by the instruction, or of this type only
                // from it on (a counted loop's window): the machine
                // register does not have it. Any other was held
                // before and written to the frame before the call.
                // A register the instruction wrote that is held on a
                // guess is one of these: its tag is compared here as
                // the guard of the inline path compares it, and a
                // value of another type is the guess's leave.
                if wrote.contains(&r) || self.held(from, r) != Some(t) {
                    self.read_as(b, at, r, t);
                }
            }
        }
        // The interpreter went into a loop from outside it: nothing
        // made the loop's scratch registers ready on the way.
        self.make_ready(b, at, |l| from < l.start);
        // One nobody reads again was not compared: what the
        // interpreter left there is freed where it owns memory. After
        // every compare, as at a landing, so that a leave here has
        // freed nothing.
        for r in unread {
            self.free_unread(b, at, r);
        }
        b.ins().jump(target, &[]);
        Ok(())
    }

    /// The interpreter ran `from..to` and stopped with `stop`. When it
    /// stands at one of `exits` the body goes on in that exit's block;
    /// any other stop is returned as it is (a call, a return, an error,
    /// or the frame the runtime takes back). `join` is the exit that is
    /// the join of the one instruction that was run, where there is
    /// one ([`Emit::after_run`]).
    fn hand_back(
        &mut self,
        b: &mut Builder,
        stop: Value,
        from: u32,
        to: u32,
        exits: &[(u32, Block)],
        join: Option<Block>,
    ) -> Result<(), String> {
        let given = self.given_there(from, to.max(from + 1));
        self.hand_back_with(b, stop, (from, to), exits, join, &given)
    }

    /// [`Emit::hand_back`] where of what is lent `given` is in the registers the
    /// calls have it in, and nothing else.
    pub(super) fn hand_back_with(
        &mut self,
        b: &mut Builder,
        stop: Value,
        (from, to): (u32, u32),
        exits: &[(u32, Block)],
        join: Option<Block>,
        given: &[LentArgument],
    ) -> Result<(), String> {
        for (at, target) in exits {
            let hit = b.create_block();
            let miss = b.create_block();
            let stands = self.stands_at(from, *at);
            let there = b.ins().icmp_imm_s(IntCC::Equal, stop, i64::from(stands));
            b.ins().brif(there, hit, miss);
            b.switch_to_block(hit);
            self.is_back(b, from);
            self.take_back(b, given);
            self.after_run(b, from, to, *at, *target, Some(*target) == join)?;
            b.switch_to_block(miss);
            b.set_cold_block(miss);
        }
        // The bytecode goes on somewhere in there: it finds what it reads.
        let due = self.due(from).into_iter();
        let due: Vec<LentArgument> = due.filter(|lent| !given.contains(lent)).collect();
        self.give(b, &due);
        self.load_due(b, from);
        called::comes_back(b, [self.ctx, self.steps], stop);
        Ok(())
    }

    /// The block at `from` is the interpreter's, called from here: one
    /// `run` from `from` to the end of the stretch `from` is in, then
    /// on wherever the bytecode can leave that range for.
    fn stretch_from(&mut self, b: &mut Builder, from: u32) -> Result<(), String> {
        let to = self.plan.stretch_end(from);
        let stop = self.run(b, from, to);
        // The stretch's end first: it is where most runs come out.
        let mut exits = Vec::new();
        let mut seen = BTreeSet::new();
        if to < self.end {
            seen.insert(to);
            exits.push((to, self.block(to)?));
        }
        let mut pc = from;
        while pc < to {
            let d = self.instr(pc)?;
            let outside: Vec<u32> = self
                .flow
                .succs
                .get(&pc)
                .into_iter()
                .flatten()
                .copied()
                .filter(|s| (*s < from || *s >= to) && *s < self.end)
                .collect();
            for s in outside {
                if seen.insert(s) {
                    exits.push((s, self.block(s)?));
                }
            }
            pc += d.width;
        }
        self.hand_back(b, stop, from, to, &exits, None)?;
        self.filled = true;
        Ok(())
    }

    // ----- a block -----------------------------------------------------------

    /// The block from `from` to `to`. Every instruction of it has the
    /// one answer of the plan: the plan's answers start blocks.
    fn block_body(&mut self, b: &mut Builder, from: u32, to: u32) -> Result<(), String> {
        match self.plan.how(from) {
            // The VM's own loop runs the bytecode from here.
            How::Leave => {
                match self.instr(from)? {
                    d if d.op == Op::RET && self.entered => self.returns(b, &d),
                    _ => self.leave(b, from),
                }
                Ok(())
            }
            How::Stretch => self.stretch_from(b, from),
            How::Native => {
                let mut pc = from;
                let mut last = from;
                while pc < to && !self.filled {
                    let d = self.instr(pc)?;
                    last = pc;
                    self.check(b, &d);
                    let accesses = self.accesses;
                    match accesses.get(&pc) {
                        Some(access) => self.deliver_for(b, pc, &access.in_order()),
                        None => self.deliver_for(b, pc, &[d]),
                    }
                    // What is in view by a path stays so until a register
                    // the path names is written.
                    for (r, _) in typed::writes(&d).regs {
                        self.written(b, r);
                    }
                    self.inline(b, &d)?;
                    pc += d.width;
                }
                if !self.filled {
                    // The edge writes what the next block does not hold.
                    self.go(b, last, to)?;
                }
                Ok(())
            }
        }
    }

    /// [`Mode::Checked`]: every register the instruction reads that the
    /// pass proved a type of has that type's tag, or the body returns
    /// `Defect(pc)`. One it only writes owns no memory where a type of it
    /// is proven: that is what a plain store over it relies on, and all it
    /// does. (An access leaves some that nobody reads again unwritten:
    /// [`Emit::reached`].)
    fn check(&mut self, b: &mut Builder, d: &DecodedInstr) {
        if self.mode != Mode::Checked {
            return;
        }
        let reads: BTreeSet<u32> = typed::reads(d, self.f).into_iter().collect();
        let writes = typed::writes(d).regs;
        let regs: BTreeSet<u32> = writes
            .iter()
            .map(|(r, _)| *r)
            .chain(reads.clone())
            .collect();
        for r in regs {
            let claim = self.types.before(d.pc).get(r as usize).copied();
            let Some(tag) = claim.and_then(tag_of) else {
                continue;
            };
            if !reads.contains(&r) {
                self.must_be_plain(b, d.pc, r);
                continue;
            }
            let ok = self.tag_is(b, r, tag);
            let bad = b.create_block();
            let good = b.create_block();
            b.set_cold_block(bad);
            b.ins().brif(ok, good, bad);
            b.switch_to_block(bad);
            self.stops(b, Stop::Defect, d.pc);
            b.switch_to_block(good);
        }
    }

    // ----- operands ----------------------------------------------------------

    fn operand(&mut self, b: &mut Builder, pc: u32, r: u32) -> Opd {
        match self.held(pc, r) {
            Some(t) => {
                let var = self.var(b, r, t);
                known(t, b.use_var(var))
            }
            None if self.proven(pc, r) == Ty::Null => Opd::Null,
            None => Opd::Reg(r),
        }
    }

    fn konst(&self, b: &mut Builder, i: u32) -> Result<Opd, String> {
        scalar(b, self.f, i)
    }

    fn is_int(&self, b: &mut Builder, x: Opd) -> Cond {
        match x {
            Opd::Int(_) => Cond::Always,
            Opd::Reg(r) => Cond::If(self.tag_is(b, r, value::INT)),
            _ => Cond::Never,
        }
    }

    /// An int or a float.
    fn is_number(&self, b: &mut Builder, x: Opd) -> Cond {
        match x {
            Opd::Int(_) | Opd::Float(_) => Cond::Always,
            Opd::Reg(r) => {
                // INT and FLOAT are next to each other.
                let t = self.tag(b, r);
                let off = b.ins().iadd_imm_s(t, -i64::from(value::INT));
                Cond::If(b.ins().icmp_imm_s(
                    IntCC::UnsignedLessThanOrEqual,
                    off,
                    i64::from(value::FLOAT - value::INT),
                ))
            }
            _ => Cond::Never,
        }
    }

    fn int_of(&self, b: &mut Builder, x: Opd) -> Value {
        match x {
            Opd::Int(v) | Opd::Bool(v) => v,
            Opd::Reg(r) => self.bits(b, r),
            Opd::Float(v) => b.ins().bitcast(types::I64, v),
            Opd::Null => b.ins().iconst(types::I64, 0),
        }
    }

    /// A number as a float: an int converted, as the interpreter's
    /// `as_f64` converts it.
    fn float_of(&self, b: &mut Builder, x: Opd) -> Value {
        match x {
            Opd::Float(v) => v,
            Opd::Int(v) => b.ins().fcvt_from_sint(v),
            Opd::Reg(r) => {
                let is_int = self.tag_is(b, r, value::INT);
                let bits = self.bits(b, r);
                let as_float = b.ins().bitcast(types::F64, bits);
                let converted = b.ins().fcvt_from_sint(bits);
                b.ins().select(is_int, converted, as_float)
            }
            Opd::Null | Opd::Bool(_) => b.ins().f64const(0.0),
        }
    }

    // ----- a loop's scratch registers ---------------------------------------

    /// Whether `r` is a scratch register of a loop `pc` is in: it owns
    /// no memory there.
    fn plain_at(&self, pc: u32, r: u32) -> bool {
        self.plain
            .iter()
            .any(|l| (l.start..l.end).contains(&pc) && l.regs.contains(&r))
    }

    /// Stop when `r`'s place in the frame holds a value that owns
    /// memory, where this emitter took it to hold none: `Defect(pc)`,
    /// or the guess's leave in a body that holds one
    /// ([`Emit::not_as_typed`]).
    fn must_be_plain(&mut self, b: &mut Builder, pc: u32, r: u32) {
        let t = self.tag(b, r);
        let owns = b
            .ins()
            .icmp_imm_s(IntCC::UnsignedGreaterThanOrEqual, t, i64::from(value::OWNS));
        let bad = b.create_block();
        let good = b.create_block();
        b.set_cold_block(bad);
        b.ins().brif(owns, bad, good);
        b.switch_to_block(bad);
        self.not_as_typed(b, pc);
        b.switch_to_block(good);
    }

    /// Free what `r` holds when it owns memory, leaving null (`clear`):
    /// nobody reads it again. The body leaves at `pc`, with nothing
    /// run, where the runtime cannot.
    fn free_dead(&mut self, b: &mut Builder, pc: u32, r: u32) {
        let stuck = b.create_block();
        let ok = b.create_block();
        b.set_cold_block(stuck);
        self.let_go(b, pc, r, ok, stuck);
        b.switch_to_block(stuck);
        self.leave(b, pc);
        self.filled = false;
        b.switch_to_block(ok);
    }

    /// The entry of the loop that starts at `start`, from outside it:
    /// each of its scratch registers is freed of what it held. One an
    /// outer loop has as its own was made ready there; one the pass
    /// proved a number here holds one.
    fn enter_loop(&mut self, b: &mut Builder, start: u32) {
        let Some(l) = self.plain.iter().find(|l| l.start == start) else {
            return;
        };
        let regs: Vec<u32> = l.regs.iter().copied().collect();
        for r in regs {
            let outer = self
                .plain
                .iter()
                .any(|o| o.start < start && start < o.end && o.regs.contains(&r));
            if outer || tag_of(self.proven(start, r)).is_some() {
                continue;
            }
            self.free_dead(b, start, r);
        }
    }

    /// Native code goes on at `pc` without having come through the
    /// entry of each loop `through` names that `pc` is inside of (a
    /// body entered there, or the interpreter back from a run that
    /// began outside the loop): the loop's scratch registers are made
    /// ready here. One nobody reads again is freed of what it holds.
    /// One that is read again was written in this turn of the loop, by
    /// an instruction that only writes numbers: it is tested, and the
    /// body stops if it owns memory after all ([`Emit::must_be_plain`]:
    /// `Defect(pc)`, or a leave in a body that holds a guess, where
    /// every one is tested before any is freed).
    fn make_ready(&mut self, b: &mut Builder, pc: u32, through: impl Fn(&PlainLoop) -> bool) {
        let mut regs = BTreeSet::new();
        for l in self.plain {
            if l.start < pc && pc < l.end && through(l) {
                regs.extend(l.regs.iter().copied());
            }
        }
        // In a body that holds a guess a register that owns memory
        // after all is the guess's leave, with nothing run: every one
        // is tested before any is freed, so the frame is left as it
        // was found.
        if self.guessing {
            for r in &regs {
                if self.held(pc, *r).is_none() && self.live.before(pc, *r) {
                    self.must_be_plain(b, pc, *r);
                }
            }
        }
        for r in regs {
            if self.held(pc, r).is_some() {
                continue;
            }
            match self.live.before(pc, r) {
                false => self.free_dead(b, pc, r),
                true if self.guessing => {}
                true => self.must_be_plain(b, pc, r),
            }
        }
    }

    // ----- writing -----------------------------------------------------------

    /// Make `r`'s place in the frame one a number can be stored over.
    /// When it holds a value that owns memory, that is let go of and null
    /// is left there ([`Emit::let_go`]); it goes to `fb` when the runtime
    /// cannot free it. Nothing to test when the pass proved what the
    /// register holds.
    ///
    /// It is called where the instruction can no longer fail: after
    /// every test of its operands and after every operand is read, and
    /// just before the store. An instruction the interpreter runs
    /// instead must find the register as it was (it may read it, and it
    /// may raise and leave it), so nothing is cleared before that is
    /// ruled out.
    fn over(&mut self, b: &mut Builder, pc: u32, r: u32, fb: Block) {
        if tag_of(self.proven(pc, r)).is_some() {
            return;
        }
        // A scratch register of a loop this is in owns nothing: it was
        // made ready where the loop was entered.
        if self.plain_at(pc, r) {
            if self.mode == Mode::Checked {
                self.must_be_plain(b, pc, r);
            }
            return;
        }
        let ok = b.create_block();
        self.let_go(b, pc, r, ok, fb);
        b.switch_to_block(ok);
    }

    /// `R(r)` is let go of when it owns memory, leaving null, and the code
    /// goes on in `ok`: one holder less, or the runtime frees it where it was
    /// the last. To `stuck` with nothing changed where the runtime cannot.
    fn let_go(&mut self, b: &mut Builder, pc: u32, r: u32, ok: Block, stuck: Block) {
        let tag = self.tag(b, r);
        let owns = self.owns(b, tag);
        let (aside, last) = (b.create_block(), b.create_block());
        b.set_cold_block(aside);
        b.set_cold_block(last);
        b.ins().brif(owns, aside, ok);
        b.switch_to_block(aside);
        let at = self.bits(b, r);
        self.unshare(b, at, last);
        self.store(b, r, Opd::Null);
        self.forget_view(b, r);
        b.ins().jump(ok, &[]);
        b.switch_to_block(last);
        let done = self.clear(b, pc, r);
        self.forget_view(b, r);
        b.ins().brif(done, ok, stuck);
    }

    /// Call the runtime's function at `at` of its table with the
    /// context and `args`: its result. For the functions that run no
    /// instruction (`clear`, `copy`, `push`): the frame's address and
    /// the steps left stand after them.
    fn helper(&mut self, b: &mut Builder, at: i32, sig: Sig, args: &[Value]) -> Value {
        let ctx = b.use_var(self.ctx);
        let helpers = b.ins().load(ADDRESS, ctx, CTX_HELPERS);
        let f = b.ins().load(ADDRESS, helpers, at);
        let mut all = vec![ctx];
        all.extend_from_slice(args);
        b.ins().call_indirect(sig, f, &all)[0]
    }

    /// The same for a helper that takes a number, where the call is seldom
    /// made: it leaves every machine register as it was ([`crate::keeper`]),
    /// so that nothing is moved out of one for it on the way that does not
    /// make it. It costs some 60 instructions more when it is made.
    fn seldom(&mut self, b: &mut Builder, at: i32, n: u32, gives: Type) -> Value {
        let ctx = b.use_var(self.ctx);
        let what = keeper::what(b, at as usize, n);
        b.ins().call(self.keeper, &[ctx, what]);
        b.ins().load(gives, ctx, CTX_LEFT)
    }

    /// The same for a helper that takes an address after the number.
    fn seldom_at(
        &mut self,
        b: &mut Builder,
        at: i32,
        n: u32,
        address: Value,
        gives: Type,
    ) -> Value {
        let ctx = b.use_var(self.ctx);
        b.ins().store(address, ctx, CTX_LEFT);
        self.seldom(b, at, n, gives)
    }

    /// Whether the runtime seldom has anything to run where the form of `d`
    /// does not cover it. Where its operands are proven, only the register
    /// it writes can stand in the way, and `clear` was asked about that. And
    /// an operator that numbers alone have leaves an error to raise: a text
    /// has `+`, `*` and an order.
    fn seldom_left(&self, d: &DecodedInstr) -> bool {
        let class = class_of(self.f, self.flow, self.types, d);
        let of_numbers = matches!(
            d.op,
            Op::SUB | Op::SUBK | Op::DIV | Op::DIVK | Op::MOD | Op::MODK | Op::NEG
        );
        of_numbers || class == Class::Guess(NOTHING_TO_FREE)
    }

    /// The runtime frees what register `r` holds (`clear`), ahead of a store
    /// at `pc`. It seldom has to in a loop that makes nothing but numbers.
    /// Beside a call, or a text or a list made, the register may hold such a
    /// value in every turn, and what lives in machine registers goes to the
    /// stack around that anyway. (So it does in the code outside every loop,
    /// which ends in a `ret` at the least.)
    fn clear(&mut self, b: &mut Builder, pc: u32, r: u32) -> Value {
        if self.around(pc).is_some_and(|l| l.quiet) {
            return self.seldom(b, HLP_CLEAR, r, types::I32);
        }
        let reg = b.ins().iconst(types::I32, i64::from(r));
        self.helper(b, HLP_CLEAR, self.reg_sig, &[reg])
    }

    /// Register `r` no longer holds the list or the map machine code last
    /// saw there (the runtime put another value in it).
    fn forget_view(&self, b: &mut Builder, r: u32) {
        self.written(b, r);
        for view in self.views.get(&r).into_iter().chain(self.maps.get(&r)) {
            view.forget(b, self.none);
        }
    }

    /// No list is where machine code last saw it (the runtime added to
    /// one, which may have moved its elements).
    fn forget_views(&self, b: &mut Builder) {
        self.forget_inner(b, |_| true);
        for view in self.views.values().chain(self.maps.values()) {
            view.forget(b, self.none);
        }
    }

    /// `R(r) = v`, a known value, when the bytecode goes on at `to`
    /// after `pc`: into the machine register when `r` is held there,
    /// into the frame otherwise.
    fn write(&mut self, b: &mut Builder, pc: u32, to: u32, r: u32, v: Opd) {
        let t = match v {
            Opd::Null => Ty::Null,
            Opd::Bool(_) => Ty::Bool,
            Opd::Int(_) => Ty::Int,
            Opd::Float(_) => Ty::Float,
            Opd::Reg(_) => return,
        };
        // A guarded register's result goes to the frame, whatever its
        // type here: the guard reads it from there.
        if self.held_on(pc, to, r) == Some(t) && !self.is_guarded(pc, to, r) {
            let var = self.var(b, r, t);
            let x = match v {
                Opd::Bool(x) | Opd::Int(x) | Opd::Float(x) => x,
                _ => return,
            };
            b.def_var(var, x);
        } else {
            self.audit_plain(b, pc, r);
            self.store(b, r, v);
        }
    }

    /// `R(r) = v` where the instruction can no longer fail: the
    /// register is made ready ([`Emit::over`]), then written.
    #[allow(clippy::too_many_arguments)]
    fn put(&mut self, b: &mut Builder, pc: u32, to: u32, r: u32, fb: Block, v: Opd) {
        self.over(b, pc, r, fb);
        self.write(b, pc, to, r, v);
    }

    // ----- the runtime, for one instruction ---------------------------------

    /// Have the runtime run the instruction `d` where the frame stands
    /// (`quick`): on in `join` when it ran, the error returned when the
    /// instruction raised, and on to `none` when the runtime did
    /// nothing.
    ///
    /// The runtime reads the instruction's registers from the frame, so
    /// what machine code holds is written there first. It runs no other
    /// instruction and counts no step, so the frame's address and the
    /// steps left stand; what the instruction wrote is read back where
    /// the next instruction holds it in a machine register.
    fn quick(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
        none: Block,
        join: Block,
    ) -> Result<(), String> {
        let (pc, next) = (d.pc, d.pc + d.width);
        self.sync(b, pc);
        let read = self.read_there(pc, next);
        self.show(b, pc, &read);
        let at = self.says_where(b, pc);
        let quick = self.helper_at(pc, HLP_QUICK, HLP_QUICK_IN);
        let done = match self.seldom_left(d) {
            true => self.seldom(b, quick, at, types::I32),
            false => {
                let at = b.ins().iconst(types::I32, i64::from(at));
                self.helper(b, quick, self.reg_sig, &[at])
            }
        };
        // What it may have added to or taken from is no longer where
        // machine code saw it; otherwise only what it wrote is not.
        if moves(d.op) {
            self.forget_views(b);
            self.may_write(b, pc, next);
        } else {
            for (r, _) in typed::writes(d).regs {
                self.forget_view(b, r);
            }
        }
        let ran = b.create_block();
        let not = b.create_block();
        let one = b.ins().icmp_imm_s(IntCC::Equal, done, 1);
        b.ins().brif(one, ran, not);
        b.switch_to_block(not);
        b.set_cold_block(not);
        self.hide(b, &read);
        let raised = b.create_block();
        let two = b.ins().icmp_imm_s(IntCC::Equal, done, 2);
        b.ins().brif(two, raised, none);
        b.switch_to_block(raised);
        b.set_cold_block(raised);
        // Which call in place this is in was said before the runtime ran it.
        let bits = b.ins().iconst(types::I64, Stop::Raised(at).bits() as i64);
        called::comes_back(b, [self.ctx, self.steps], bits);
        b.switch_to_block(ran);
        self.is_back(b, pc);
        self.hide(b, &read);
        let on = self.after.unwrap_or(join);
        self.after_run(b, pc, next, next, on, true)
    }

    // ----- the fall back -----------------------------------------------------

    /// Fill `fb`: the interpreter runs the instruction (`again`), then
    /// the body goes on in `join` when it stands at the next pc, at the
    /// instruction's own jump target when it stands there, and returns
    /// the stop otherwise. A stop at the instruction's own pc is the
    /// runtime taking the frame back with nothing run, never a jump.
    ///
    /// At a site with a guess the miss of its guards is filled here
    /// too, and neither asks `quick` first unless the guess says the
    /// form's own fall back does ([`Guessed`]).
    fn fall_back(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
        fb: Block,
        join: Block,
    ) -> Result<(), String> {
        b.switch_to_block(fb);
        b.set_cold_block(fb);
        let Some(guess) = self.guess.take() else {
            return self.fall_back_here(b, d, join);
        };
        if guess.quick {
            self.fall_back_here(b, d, join)?;
            b.switch_to_block(guess.miss);
            b.set_cold_block(guess.miss);
            self.interpret(b, d, join)
        } else {
            self.interpret(b, d, join)?;
            // One call of `again` serves both: the miss goes on in the
            // form's fall back.
            b.switch_to_block(guess.miss);
            b.set_cold_block(guess.miss);
            b.ins().jump(fb, &[]);
            Ok(())
        }
    }

    /// [`Emit::fall_back`] in the block being filled. Before the
    /// interpreter, the runtime is asked to run the instruction where
    /// the frame stands ([`Emit::quick`]), which it can for most of
    /// what an inline form does not cover: a string where a number was
    /// guessed, a value that owns memory, a map of another shape. That
    /// is no failed guess, and costs a call; only what the runtime does
    /// not run that way either is the interpreter's.
    fn fall_back_here(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
        join: Block,
    ) -> Result<(), String> {
        // Not for a form whose types are proven: what that does not
        // cover (an overflow, a zero divisor) the runtime's fast path
        // does not either.
        let proven = class_of(self.f, self.flow, self.types, d) == Class::Sure;
        self.fall_back_as(b, d, join, proven)
    }

    /// [`Emit::fall_back_here`], for a form that is `proven` or not.
    fn fall_back_as(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
        join: Block,
        proven: bool,
    ) -> Result<(), String> {
        // What a call in place captured is no business of `quick`'s: it knows
        // the body's own frame.
        let at = self.from(d.pc);
        let captured = matches!(d.op, Op::GETUP | Op::SETUP | Op::CELLGET | Op::CELLSET);
        let runs = quick_runs(d.op) && !at.added && !(captured && at.within != 0);
        if !names_a_cell(self.f, self.flow, d) && runs && !proven {
            let none = b.create_block();
            self.quick(b, d, none, join)?;
            b.switch_to_block(none);
            b.set_cold_block(none);
        }
        self.interpret(b, d, join)
    }

    /// The interpreter runs the instruction `d` in the block being
    /// filled (`again`), and the body goes on where it then stands
    /// ([`Emit::fall_back`]).
    fn interpret(&mut self, b: &mut Builder, d: &DecodedInstr, join: Block) -> Result<(), String> {
        let (pc, next) = (d.pc, d.pc + d.width);
        if self.from(pc).added {
            // A part of a call or of a return, which the runtime runs whole.
            // (No register of such a function carries a cell, so nothing leads
            // here.)
            self.leave(b, pc);
            self.filled = false;
            return Ok(());
        }
        let stop = self.again(b, pc);
        let mut exits = Vec::new();
        // The interpreter goes on past the `nop`s after an index
        // instruction: that pc starts a block (the plan made it one).
        if let Some(past) = plan::past_nops(self.code, d).filter(|p| *p != next && *p < self.end) {
            exits.push((past, self.block(past)?));
        }
        // The join, or the block past the guards of an instruction
        // that has guarded registers: the same way on for this rule.
        let on = self.after.unwrap_or(join);
        exits.push((next, on));
        if let Some(t) = flow::target_of(d).filter(|t| *t != next && *t != pc && *t < self.end) {
            exits.push((t, self.block(t)?));
        }
        self.hand_back(b, stop, pc, next, &exits, Some(on))
    }

    // ----- guesses from a profile --------------------------------------------

    /// The guard of one operand of a guess: an operand in the frame is
    /// tested for `tag`, to `miss` when it has another, and is known
    /// to be of that type from here on. A known operand is as it was.
    fn guard(&mut self, b: &mut Builder, x: Opd, tag: u8, miss: Block) -> Opd {
        let Opd::Reg(r) = x else {
            return x;
        };
        let is = self.tag_is(b, r, tag);
        let hit = b.create_block();
        b.ins().brif(is, hit, miss);
        b.switch_to_block(hit);
        match tag {
            value::NULL => Opd::Null,
            value::BOOL => Opd::Bool(self.boolean(b, r)),
            value::INT => Opd::Int(self.bits(b, r)),
            value::FLOAT => Opd::Float(self.float(b, r)),
            // No inline form reads any other value as known.
            _ => x,
        }
    }

    /// The operands of an arithmetic or comparison instruction as its
    /// form takes them. Where the profile gives the site a guess
    /// ([`guess::pair`]) each operand in the frame is guarded and comes
    /// back known, and the guess waits for the form's fall back
    /// ([`Emit::fall_back`]). Otherwise they come back as they are.
    fn guess_two(&mut self, b: &mut Builder, d: &DecodedInstr, x: Opd, y: Opd) -> (Opd, Opd) {
        let Some(seen) = self.sites.at(d.pc) else {
            return (x, y);
        };
        let same = matches!((x, y), (Opd::Reg(p), Opd::Reg(q)) if p == q);
        let Some((left, right)) = guess::pair(d.op, (tag_known(x), tag_known(y)), same, seen)
        else {
            return (x, y);
        };
        let miss = b.create_block();
        let x = self.guard(b, x, left, miss);
        let y = if same {
            x
        } else {
            self.guard(b, y, right, miss)
        };
        self.guess = Some(Guessed { miss, quick: false });
        (x, y)
    }

    /// [`Emit::guess_two`] for a negation's one operand
    /// ([`guess::negated`]).
    fn guess_negated(&mut self, b: &mut Builder, d: &DecodedInstr, x: Opd) -> Opd {
        let guessed = self
            .sites
            .at(d.pc)
            .and_then(|seen| guess::negated(tag_known(x), seen));
        let Some(tag) = guessed else {
            return x;
        };
        let miss = b.create_block();
        let x = self.guard(b, x, tag, miss);
        self.guess = Some(Guessed { miss, quick: false });
        x
    }

    /// The index operand of an index instruction as its form takes it,
    /// and where the form goes when its object is no list. Where the
    /// profile gives the site a guess ([`guess::indexed`]) the index is
    /// guarded as an int and both go to the guess's miss; the form's
    /// other fall backs keep the path they have with no profile.
    /// Otherwise the operand comes back as it is, with no such place.
    fn guess_index(&mut self, b: &mut Builder, d: &DecodedInstr, x: Opd) -> (Opd, Option<Block>) {
        // The object and the index in one register: one value, never a
        // list and an int at once.
        let same = match d.op {
            Op::GETINDEX => d.b_u == d.c,
            _ => d.a == d.b_u,
        };
        let guessed = self
            .sites
            .at(d.pc)
            .is_some_and(|seen| guess::indexed(tag_known(x), same, seen));
        if !guessed {
            return (x, None);
        }
        let miss = b.create_block();
        let x = self.guard(b, x, value::INT, miss);
        self.guess = Some(Guessed { miss, quick: true });
        (x, Some(miss))
    }

    // ----- inline forms ------------------------------------------------------

    /// The inline form of `d` ([`Emit::form`]). A guess its operands
    /// were given is filled by the form's fall back; one that is left
    /// would be a block with no end, so it is an error here.
    ///
    /// Where the instruction writes a register that is held on a guess
    /// from the next pc on ([`Types::guarded_on`]), the guard follows
    /// the form: the result is in the frame, its tag is compared, and
    /// a match loads the machine register. A mismatch is the guess's
    /// leave at the next pc, with the instruction complete: every
    /// other register held on the way there is written back, and the
    /// one that failed keeps what the instruction left.
    ///
    /// The form's fall back does not come through the guard. The
    /// interpreter or the runtime ran the instruction, and what it
    /// wrote was read back and compared where it came back
    /// ([`Emit::after_run`]), so that path goes on past it.
    fn inline(&mut self, b: &mut Builder, d: &DecodedInstr) -> Result<(), String> {
        if self.pushes.dropped.contains(&d.pc) || self.left_out.contains(&d.pc) {
            return Ok(());
        }
        let next = d.pc + d.width;
        if self.guessing {
            self.guarded = self.types.guarded_on(d.pc, next);
        }
        if !self.guarded.is_empty() {
            self.after = Some(b.create_block());
        }
        self.form(b, d)?;
        if self.guess.take().is_some() {
            return Err(format!(
                "the guess at pc {} has a miss its form did not fill",
                d.pc
            ));
        }
        let Some(after) = self.after.take() else {
            return Ok(());
        };
        let guarded = std::mem::take(&mut self.guarded);
        if !self.filled {
            // What is in a machine register alone on the way to the next
            // pc: every register held there whose place may not have its
            // value, but the guarded ones, which the form left in the
            // frame.
            let mut back = Vec::new();
            for r in 0..self.flow.reg_count {
                if guarded.iter().any(|(g, _)| *g == r) {
                    continue;
                }
                // Nobody reads it at the next pc or after.
                if self.unread(next, r) {
                    continue;
                }
                if let Some(t) = self.held_on(d.pc, next, r) {
                    if self.unstored.on(d.pc, next, r) {
                        back.push((r, t));
                    }
                }
            }
            for (r, t) in &guarded {
                let Some(tag) = tag_of(*t) else {
                    continue;
                };
                let ok = self.tag_is(b, *r, tag);
                let bad = b.create_block();
                let good = b.create_block();
                b.set_cold_block(bad);
                b.ins().brif(ok, good, bad);
                b.switch_to_block(bad);
                self.leave_on_a_guess(b, next, &back);
                b.switch_to_block(good);
                let v = match t {
                    Ty::Float => self.float(b, *r),
                    Ty::Bool => self.boolean(b, *r),
                    _ => self.bits(b, *r),
                };
                let var = self.var(b, *r, *t);
                b.def_var(var, v);
            }
            b.ins().jump(after, &[]);
        }
        b.switch_to_block(after);
        self.filled = false;
        Ok(())
    }

    /// Whether `r` is a guarded register of the instruction being
    /// emitted, on its way from `from` to `to`.
    fn is_guarded(&self, from: u32, to: u32, r: u32) -> bool {
        self.after.is_some()
            && self.guarded.iter().any(|(g, _)| *g == r)
            && self.instr(from).is_ok_and(|d| to == from + d.width)
    }

    fn form(&mut self, b: &mut Builder, d: &DecodedInstr) -> Result<(), String> {
        let pc = d.pc;
        let next = pc + d.width;
        if let Some(named) = self.flow.names.ended_at(pc).copied() {
            return self.name_is(b, d, named);
        }
        if self.flow.names.ahead_at(pc).is_some() && d.op != Op::LOADK {
            // In front of a comparison that the interpreter runs: the
            // runtime's, as with no check.
            return self.asked_form(b, d);
        }
        match d.op {
            Op::NOP => Ok(()),
            _ if self.flow.is_nothing(d) => Ok(()),
            Op::JMP | Op::LOOP => {
                let t = flow::target_of(d).ok_or("a jump before the function")?;
                self.go(b, pc, t)
            }
            Op::STEPS => {
                let s = b.use_var(self.steps);
                let (left, spent) = b.ins().take_away(s, i64::from(d.b_u));
                let out = b.create_block();
                let on = b.create_block();
                b.set_cold_block(out);
                b.ins().brif(spent, out, on);
                // The budget does not hold them all: the interpreter
                // counts them one by one and raises at the one that
                // spends it.
                b.switch_to_block(out);
                self.leave(b, pc);
                self.filled = false;
                b.switch_to_block(on);
                b.def_var(self.steps, left);
                Ok(())
            }
            Op::CALLM | Op::CALLM_L if self.calls_a_method(d) => self.method_by_itself(b, d),
            Op::CALLM if is_push(self.f, d) => self.push(b, d),
            _ if length_of(self.f, d).is_some() => self.length(b, d),
            _ if asks(self.f, d) => self.quick_form(b, d),
            Op::LOADK if texts::known_text(self.f, Some(d.b_u)).is_some() => self.load_text(b, d),
            Op::LOADNULL | Op::LOADBOOL | Op::LOADINT | Op::LOADK => {
                let v = match d.op {
                    Op::LOADNULL => Opd::Null,
                    Op::LOADBOOL => Opd::Bool(b.ins().iconst(types::I64, i64::from(d.b_u != 0))),
                    Op::LOADINT => Opd::Int(b.ins().iconst(types::I64, i64::from(d.b_s))),
                    _ => self.konst(b, d.b_u)?,
                };
                self.set(b, d, d.a, v)
            }
            Op::MOV => {
                if d.a == d.b_u {
                    return Ok(());
                }
                match self.operand(b, pc, d.b_u) {
                    Opd::Reg(src) => self.copy(b, d, src),
                    v => self.set(b, d, d.a, v),
                }
            }
            Op::ADD | Op::SUB | Op::MUL | Op::DIV | Op::MOD => {
                let x = self.operand(b, pc, d.b_u);
                let y = self.operand(b, pc, d.c);
                let (x, y) = self.guess_two(b, d, x, y);
                self.arith(b, d, x, y)
            }
            Op::ADDK | Op::SUBK | Op::MULK | Op::DIVK | Op::MODK => {
                let x = self.operand(b, pc, d.b_u);
                let y = self.konst(b, d.c)?;
                let (x, y) = self.guess_two(b, d, x, y);
                self.arith(b, d, x, y)
            }
            Op::NEG => {
                let x = self.operand(b, pc, d.b_u);
                let x = self.guess_negated(b, d, x);
                self.negate(b, d, x)
            }
            Op::NOT => {
                let x = self.operand(b, pc, d.b_u);
                let fb = b.create_block();
                let join = b.create_block();
                let truth = self.truth(b, x, fb);
                let not = b.ins().bxor_imm_s(truth, 1);
                let v = b.ins().uextend(types::I64, not);
                self.over(b, pc, d.a, fb);
                self.write(b, pc, next, d.a, Opd::Bool(v));
                b.ins().jump(join, &[]);
                self.fall_back(b, d, fb, join)?;
                b.switch_to_block(join);
                Ok(())
            }
            Op::EQ | Op::EQK | Op::EQJ | Op::NEJ if self.text_beside(d).is_some() => {
                self.compare_with_a_text(b, d)
            }
            Op::EQ | Op::LT | Op::LE | Op::EQK | Op::LTK | Op::LEK => {
                let x = self.operand(b, pc, d.b_u);
                let y = match d.op {
                    Op::EQ | Op::LT | Op::LE => self.operand(b, pc, d.c),
                    _ => self.konst(b, d.c)?,
                };
                let (x, y) = self.guess_two(b, d, x, y);
                let fb = b.create_block();
                let join = b.create_block();
                let holds = match d.op {
                    Op::EQ | Op::EQK => self.equal(b, x, y, fb),
                    Op::LT | Op::LTK => self.ordered(b, x, y, false, fb),
                    _ => self.ordered(b, x, y, true, fb),
                };
                let v = b.ins().uextend(types::I64, holds);
                self.over(b, pc, d.a, fb);
                self.write(b, pc, next, d.a, Opd::Bool(v));
                b.ins().jump(join, &[]);
                self.fall_back(b, d, fb, join)?;
                b.switch_to_block(join);
                Ok(())
            }
            Op::EQJ | Op::NEJ | Op::LTJ | Op::LEJ => {
                let x = self.operand(b, pc, d.a);
                let y = self.operand(b, pc, d.b_u);
                let (x, y) = self.guess_two(b, d, x, y);
                let fb = b.create_block();
                let join = b.create_block();
                let holds = match d.op {
                    Op::EQJ => self.equal(b, x, y, fb),
                    Op::NEJ => {
                        let eq = self.equal(b, x, y, fb);
                        b.ins().bxor_imm_s(eq, 1)
                    }
                    Op::LTJ => self.ordered(b, x, y, false, fb),
                    _ => self.ordered(b, x, y, true, fb),
                };
                self.branch(b, d, holds, join)?;
                self.fall_back(b, d, fb, join)?;
                b.switch_to_block(join);
                Ok(())
            }
            Op::TEST if self.asks_for(pc).is_some() => self.ask(b, d),
            Op::TEST | Op::TESTN => {
                let x = self.operand(b, pc, d.a);
                let fb = b.create_block();
                let join = b.create_block();
                let truth = self.truth(b, x, fb);
                let jumps = if d.op == Op::TEST {
                    truth
                } else {
                    b.ins().bxor_imm_s(truth, 1)
                };
                self.branch(b, d, jumps, join)?;
                self.fall_back(b, d, fb, join)?;
                b.switch_to_block(join);
                Ok(())
            }
            Op::TESTSET => self.testset(b, d),
            Op::FORPREP => self.forprep(b, d),
            Op::FORLOOP => self.forloop(b, d),
            Op::GETINDEX => self.getindex(b, d),
            Op::SETINDEX => self.setindex(b, d),
            Op::GETFIELD => self.getfield(b, d),
            Op::SETFIELD => self.setfield(b, d),
            Op::GETUP => self.getup(b, d),
            Op::SETUP => self.setup(b, d),
            Op::ITERNEXT => self.iternext(b, d),
            Op::CALLB | Op::CALLB_L if numbers::call_of(self.f, d).is_some() => {
                self.on_numbers(b, d)
            }
            Op::CALL => self.call_by_itself(b, d),
            Op::CALLF if self.types.entry(pc).is_some() => self.call_of_an_entry(b, d),
            Op::CALLF if self.types.call(pc).is_none() => self.call_by_itself(b, d),
            Op::CALLF => self.call_in_place(b, d),
            other => Err(format!("{other:?} has no inline form")),
        }
    }

    /// Whether `d` calls a function of a map's that this body may enter by itself.
    fn calls_a_method(&self, d: &DecodedInstr) -> bool {
        calls_a_method(self.f, self.flow, d)
    }

    /// The function the instruction at `pc` asks for, where it is a question
    /// in front of one ([`Spliced::asks_for`]).
    fn asks_for(&self, pc: u32) -> Option<u32> {
        self.one.and_then(|one| one.asks_for(pc))
    }

    /// The question `d` in front of a function in a call's place: on where the
    /// register holds that function, to the target where it holds another. The
    /// runtime is asked once, until something is written to the register.
    fn ask(&mut self, b: &mut Builder, d: &DecodedInstr) -> Result<(), String> {
        let (pc, reg) = (d.pc, d.a);
        let ours = self.asks_for(pc).ok_or("no question is asked here")?;
        let ours = i64::from(ours) + 1;
        let holds = self.asked.get(&reg);
        let holds = holds.ok_or_else(|| format!("nobody asks about register {reg}"))?;
        let (which, captured) = (holds.which, holds.captured.clone());
        let t = flow::target_of(d).ok_or("a jump before the function")?;
        let join = b.create_block();
        let there = self.edge(b, pc, t)?;
        let on = self.edge_into(b, pc, pc + d.width, join);
        let (yes, no, asks) = (b.create_block(), b.create_block(), b.create_block());
        let known = b.ins().stack_load(which, 0);
        let is = b.ins().icmp_imm_s(IntCC::Equal, known, ours);
        b.ins().brif(is, yes, no);
        b.switch_to_block(no);
        b.ins().brif(known, there, asks);
        b.switch_to_block(asks);
        let given = self.which(b, pc, reg);
        b.ins().stack_store(given, which, 0);
        for slot in &captured {
            b.ins().stack_store(self.none, *slot, 0);
        }
        let is = b.ins().icmp_imm_s(IntCC::Equal, given, ours);
        b.ins().brif(is, on, there);
        b.switch_to_block(yes);
        if self.mode == Mode::Audited {
            let given = self.which(b, pc, reg);
            let same = b.ins().icmp_imm_s(IntCC::Equal, given, ours);
            let (as_it_was, moved) = (b.create_block(), b.create_block());
            b.ins().brif(same, as_it_was, moved);
            self.defect(b, moved, pc);
            b.switch_to_block(as_it_was);
        }
        b.ins().jump(on, &[]);
        b.switch_to_block(join);
        Ok(())
    }

    /// The runtime says which function register `reg` holds, for a question at
    /// `pc`. Where the loop around it writes the register it is asked in every
    /// turn.
    fn which(&mut self, b: &mut Builder, pc: u32, reg: u32) -> Value {
        let each_turn = self.around(pc).is_some_and(|l| l.written.contains(&reg));
        let given = match each_turn {
            true => {
                let reg = b.ins().iconst(types::I32, i64::from(reg));
                self.helper(b, HLP_WHICH, self.reg_sig, &[reg])
            }
            false => {
                if let Some(here) = b.current_block() {
                    b.set_cold_block(here);
                }
                self.seldom(b, HLP_WHICH, reg, types::I32)
            }
        };
        b.ins().uextend(types::I64, given)
    }

    /// A conditional jump: to the instruction's target when `jumps`
    /// holds, on to `join` otherwise.
    fn branch(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
        jumps: Value,
        join: Block,
    ) -> Result<(), String> {
        let next = d.pc + d.width;
        let t = flow::target_of(d).ok_or("a jump before the function")?;
        let there = self.edge(b, d.pc, t)?;
        // What a jump leaves held and the next pc does not is written
        // on the way on, as on the way to the target.
        let on = self.edge_into(b, d.pc, next, join);
        b.ins().brif(jumps, there, on);
        Ok(())
    }

    /// `R(dst) = v`, a known value, then on.
    fn set(&mut self, b: &mut Builder, d: &DecodedInstr, dst: u32, v: Opd) -> Result<(), String> {
        let fb = b.create_block();
        let join = b.create_block();
        self.over(b, d.pc, dst, fb);
        self.write(b, d.pc, d.pc + d.width, dst, v);
        b.ins().jump(join, &[]);
        self.fall_back(b, d, fb, join)?;
        b.switch_to_block(join);
        Ok(())
    }

    /// `mov A, B` of a frame register. What `B` owns is shared, or handed
    /// over where nobody reads `B` again, and what `A` held is let go of.
    fn copy(&mut self, b: &mut Builder, d: &DecodedInstr, src: u32) -> Result<(), String> {
        let next = d.pc + d.width;
        if self.is_result(d.pc, src) || (src != d.a && self.unread(next, src)) {
            return self.hand_over(b, d, src);
        }
        let fb = b.create_block();
        let join = b.create_block();
        let (tag, bits) = (self.tag(b, src), self.bits(b, src));
        self.share_any(b, tag, bits);
        self.over(b, d.pc, d.a, fb);
        self.takes(b, d.a, tag, bits);
        b.ins().jump(join, &[]);
        self.fall_back(b, d, fb, join)?;
        b.switch_to_block(join);
        Ok(())
    }

    /// The instruction at `pc` gives the result of a call in place, which lies
    /// in a register of the function's own, `src`: not in one of the caller's
    /// that is an argument.
    fn is_result(&self, pc: u32, src: u32) -> bool {
        let at = self.from(pc);
        let placed = at.within.checked_sub(1).filter(|_| at.added);
        let first = placed.and_then(|call| self.one?.first(call as usize));
        first.is_some_and(|first| src >= first)
    }

    /// `mov A, B` where nobody reads `B` again: a return. The value moves with
    /// the count it has, as a return of the runtime's moves it, and nothing is
    /// shared or freed but what `A` held.
    fn hand_over(&mut self, b: &mut Builder, d: &DecodedInstr, src: u32) -> Result<(), String> {
        let fb = b.create_block();
        let join = b.create_block();
        self.over(b, d.pc, d.a, fb);
        let t = self.tag(b, src);
        let bits = self.bits(b, src);
        let frame = b.use_var(self.frame);
        let at = Self::slot(d.a);
        b.ins().store(t, frame, at + value::TAG as i32);
        b.ins().store(bits, frame, at + value::PAYLOAD as i32);
        self.store(b, src, Opd::Null);
        self.forget_view(b, d.a);
        self.forget_view(b, src);
        b.ins().jump(join, &[]);
        self.fall_back(b, d, fb, join)?;
        b.switch_to_block(join);
        Ok(())
    }

    /// `+`, `-`, `*`, `/`, `%`: two ints (an overflow and a zero
    /// divisor are the interpreter's), or two numbers one of which is
    /// a float. An int divided by an int is an int when it divides
    /// exactly and a float otherwise, as the interpreter has it. A
    /// float's remainder is the interpreter's.
    fn arith(&mut self, b: &mut Builder, d: &DecodedInstr, x: Opd, y: Opd) -> Result<(), String> {
        let (pc, next) = (d.pc, d.pc + d.width);
        let op = match d.op {
            Op::ADD | Op::ADDK => Op::ADD,
            Op::SUB | Op::SUBK => Op::SUB,
            Op::MUL | Op::MULK => Op::MUL,
            Op::DIV | Op::DIVK => Op::DIV,
            _ => Op::MOD,
        };
        let fb = b.create_block();
        let join = b.create_block();

        let ints = {
            let p = self.is_int(b, x);
            let q = self.is_int(b, y);
            both(b, p, q)
        };
        let float_path = !matches!(ints, Cond::Always) && op != Op::MOD;
        let numbers = if float_path {
            {
                let p = self.is_number(b, x);
                let q = self.is_number(b, y);
                both(b, p, q)
            }
        } else {
            Cond::Never
        };

        // Two ints.
        let rest = b.create_block();
        match ints {
            Cond::Always => {}
            Cond::If(c) => {
                let yes = b.create_block();
                b.ins().brif(c, yes, rest);
                b.switch_to_block(yes);
            }
            Cond::Never => {
                b.ins().jump(rest, &[]);
            }
        }
        if !matches!(ints, Cond::Never) {
            let (xi, yi) = (self.int_of(b, x), self.int_of(b, y));
            let v = match op {
                Op::DIV => {
                    // What divides exactly is an int; anything else is the
                    // two as floats.
                    let exact = self.divides(b, xi, yi, fb);
                    let whole = b.create_block();
                    let part = b.create_block();
                    b.ins().brif(exact, whole, part);
                    b.switch_to_block(part);
                    let q = self.quotient(b, xi, yi);
                    self.put(b, pc, next, d.a, fb, Opd::Float(q));
                    b.ins().jump(join, &[]);
                    b.switch_to_block(whole);
                    b.ins().sdiv(xi, yi)
                }
                op => self.int_op(b, op, xi, yi, fb)?,
            };
            self.put(b, pc, next, d.a, fb, Opd::Int(v));
            b.ins().jump(join, &[]);
        }

        // Two numbers, not both ints.
        b.switch_to_block(rest);
        match numbers {
            Cond::Never => {
                b.ins().jump(fb, &[]);
            }
            other => {
                if let Cond::If(c) = other {
                    let yes = b.create_block();
                    b.ins().brif(c, yes, fb);
                    b.switch_to_block(yes);
                }
                let (xf, yf) = (self.float_of(b, x), self.float_of(b, y));
                let v = self.float_op(b, op, xf, yf, fb)?;
                self.put(b, pc, next, d.a, fb, Opd::Float(v));
                b.ins().jump(join, &[]);
            }
        }
        self.fall_back(b, d, fb, join)?;
        b.switch_to_block(join);
        Ok(())
    }

    /// `x op y` of two numbers whose types are known, and are no floats for
    /// `%`: to `fb` where the interpreter raises. An int by an int is what
    /// `gives` says, one of the two it can be, and goes to `fb` where it is the
    /// other.
    fn reckon(
        &mut self,
        b: &mut Builder,
        op: Op,
        (x, y): (Opd, Opd),
        gives: Ty,
        fb: Block,
    ) -> Result<Opd, String> {
        let (Opd::Int(xi), Opd::Int(yi)) = (x, y) else {
            let (xf, yf) = (self.float_of(b, x), self.float_of(b, y));
            return Ok(Opd::Float(self.float_op(b, op, xf, yf, fb)?));
        };
        if !matches!(op, Op::DIV | Op::DIVK) {
            return Ok(Opd::Int(self.int_op(b, op, xi, yi, fb)?));
        }
        let exact = self.divides(b, xi, yi, fb);
        let ok = b.create_block();
        if gives == Ty::Int {
            b.ins().brif(exact, ok, fb);
            b.switch_to_block(ok);
            return Ok(Opd::Int(b.ins().sdiv(xi, yi)));
        }
        b.ins().brif(exact, fb, ok);
        b.switch_to_block(ok);
        Ok(Opd::Float(self.quotient(b, xi, yi)))
    }

    /// Whether the int `x` divides by the int `y` with nothing left. To `fb`
    /// for a zero divisor, which is the interpreter's error, and for the least
    /// int by -1, its overflow: the one quotient that does not fit, which the
    /// machine's division would trap on.
    fn divides(&mut self, b: &mut Builder, x: Value, y: Value, fb: Block) -> Value {
        let zero = b.ins().icmp_imm_s(IntCC::Equal, y, 0);
        let ok = b.create_block();
        b.ins().brif(zero, fb, ok);
        b.switch_to_block(ok);
        let least = b.ins().icmp_imm_s(IntCC::Equal, x, i64::MIN);
        let minus_one = b.ins().icmp_imm_s(IntCC::Equal, y, -1);
        let over = b.ins().band(least, minus_one);
        let fits = b.create_block();
        b.ins().brif(over, fb, fits);
        b.switch_to_block(fits);
        let rem = b.ins().srem(x, y);
        b.ins().icmp_imm_s(IntCC::Equal, rem, 0)
    }

    /// An int by an int that it does not divide by: the two as floats.
    fn quotient(&mut self, b: &mut Builder, x: Value, y: Value) -> Value {
        let xf = b.ins().fcvt_from_sint(x);
        let yf = b.ins().fcvt_from_sint(y);
        b.ins().fdiv(xf, yf)
    }

    /// `x op y` of two floats for `+`, `-`, `*` and `/`: to `fb` for a divisor
    /// that is zero.
    fn float_op(
        &mut self,
        b: &mut Builder,
        op: Op,
        x: Value,
        y: Value,
        fb: Block,
    ) -> Result<Value, String> {
        Ok(match op {
            Op::ADD | Op::ADDK => b.ins().fadd(x, y),
            Op::SUB | Op::SUBK => b.ins().fsub(x, y),
            Op::MUL | Op::MULK => b.ins().fmul(x, y),
            Op::DIV | Op::DIVK => {
                let zero = b.ins().f64const(0.0);
                let by_zero = b.ins().fcmp(FloatCC::Equal, y, zero);
                let ok = b.create_block();
                b.ins().brif(by_zero, fb, ok);
                b.switch_to_block(ok);
                b.ins().fdiv(x, y)
            }
            op => return Err(format!("{op:?} is no arithmetic on two floats")),
        })
    }

    /// `x op y` of two ints for `+`, `-`, `*` and `%`: to `fb` where the
    /// interpreter raises.
    fn int_op(
        &mut self,
        b: &mut Builder,
        op: Op,
        x: Value,
        y: Value,
        fb: Block,
    ) -> Result<Value, String> {
        let (v, over) = match op {
            Op::ADD | Op::ADDK => b.ins().sadd_overflow(x, y),
            Op::SUB | Op::SUBK => b.ins().ssub_overflow(x, y),
            Op::MUL | Op::MULK => b.ins().smul_overflow(x, y),
            Op::MOD | Op::MODK => {
                // A zero divisor is an error; by -1 the remainder is 0
                // (`wrapping_rem`), which the machine's division would trap
                // on for the least int.
                let zero = b.ins().icmp_imm_s(IntCC::Equal, y, 0);
                let ok = b.create_block();
                b.ins().brif(zero, fb, ok);
                b.switch_to_block(ok);
                let minus_one = b.ins().icmp_imm_s(IntCC::Equal, y, -1);
                let one = b.ins().iconst(types::I64, 1);
                let safe = b.ins().select(minus_one, one, y);
                return Ok(b.ins().srem(x, safe));
            }
            op => return Err(format!("{op:?} is no arithmetic on two ints")),
        };
        let ok = b.create_block();
        b.ins().brif(over, fb, ok);
        b.switch_to_block(ok);
        Ok(v)
    }

    /// Unary `-`: an int that is not the least, a float.
    fn negate(&mut self, b: &mut Builder, d: &DecodedInstr, x: Opd) -> Result<(), String> {
        let (pc, next) = (d.pc, d.pc + d.width);
        let fb = b.create_block();
        let join = b.create_block();
        let floats = b.create_block();
        match self.is_int(b, x) {
            Cond::Never => {
                b.ins().jump(floats, &[]);
            }
            int => {
                if let Cond::If(c) = int {
                    let yes = b.create_block();
                    b.ins().brif(c, yes, floats);
                    b.switch_to_block(yes);
                }
                let xi = self.int_of(b, x);
                let least = b.ins().icmp_imm_s(IntCC::Equal, xi, i64::MIN);
                let ok = b.create_block();
                b.ins().brif(least, fb, ok);
                b.switch_to_block(ok);
                let v = b.ins().ineg(xi);
                self.put(b, pc, next, d.a, fb, Opd::Int(v));
                b.ins().jump(join, &[]);
            }
        }
        b.switch_to_block(floats);
        let float = match x {
            Opd::Float(_) => Cond::Always,
            Opd::Reg(r) => Cond::If(self.tag_is(b, r, value::FLOAT)),
            _ => Cond::Never,
        };
        match float {
            Cond::Never => {
                b.ins().jump(fb, &[]);
            }
            other => {
                if let Cond::If(c) = other {
                    let yes = b.create_block();
                    b.ins().brif(c, yes, fb);
                    b.switch_to_block(yes);
                }
                let xf = match x {
                    Opd::Float(v) => v,
                    Opd::Reg(r) => self.float(b, r),
                    _ => b.ins().f64const(0.0),
                };
                let v = b.ins().fneg(xf);
                self.put(b, pc, next, d.a, fb, Opd::Float(v));
                b.ins().jump(join, &[]);
            }
        }
        self.fall_back(b, d, fb, join)?;
        b.switch_to_block(join);
        Ok(())
    }

    /// Whether `x` is truthy, as `Value::truthy` has it for null, a
    /// bool, an int and a float; any other value is the interpreter's.
    fn truth(&mut self, b: &mut Builder, x: Opd, fb: Block) -> Value {
        match x {
            Opd::Null => b.ins().iconst(types::I8, 0),
            Opd::Bool(v) | Opd::Int(v) => b.ins().icmp_imm_s(IntCC::NotEqual, v, 0),
            Opd::Float(v) => {
                let zero = b.ins().f64const(0.0);
                b.ins().fcmp(FloatCC::NotEqual, v, zero)
            }
            Opd::Reg(r) => {
                let t = self.tag(b, r);
                let out = b.declare_var(types::I8);
                let done = b.create_block();
                let gives = |b: &mut Builder, v: Value| {
                    b.def_var(out, v);
                    b.ins().jump(done, &[]);
                };
                let is = |b: &mut Builder, tag: u8, other: Block| {
                    let yes = b.create_block();
                    let same = b.ins().icmp_imm_s(IntCC::Equal, t, i64::from(tag));
                    b.ins().brif(same, yes, other);
                    b.switch_to_block(yes);
                };
                // Each kind is asked for by itself, and its payload read as wide
                // as it is. (Both widths read, and one of them chosen, had the
                // processor wait: a bool that was just put there is one byte,
                // and eight are not to be had of it before it is in the cache.)
                let (not_bool, not_float) = (b.create_block(), b.create_block());
                is(b, value::BOOL, not_bool);
                let byte = self.boolean(b, r);
                let v = b.ins().icmp_imm_s(IntCC::NotEqual, byte, 0);
                gives(b, v);
                b.switch_to_block(not_bool);
                is(b, value::FLOAT, not_float);
                let f = self.float(b, r);
                let zero = b.ins().f64const(0.0);
                let v = b.ins().fcmp(FloatCC::NotEqual, f, zero);
                gives(b, v);
                // A value that owns memory.
                b.switch_to_block(not_float);
                let owns = b.ins().icmp_imm_s(
                    IntCC::UnsignedGreaterThanOrEqual,
                    t,
                    i64::from(value::OWNS),
                );
                let (plain, null) = (b.create_block(), b.create_block());
                b.ins().brif(owns, fb, plain);
                b.switch_to_block(plain);
                is(b, value::INT, null);
                let whole = self.bits(b, r);
                let v = b.ins().icmp_imm_s(IntCC::NotEqual, whole, 0);
                gives(b, v);
                b.switch_to_block(null);
                let no = b.ins().iconst(types::I8, 0);
                gives(b, no);
                b.switch_to_block(done);
                b.use_var(out)
            }
        }
    }

    /// `x == y`, as `Value::equals` has it: two numbers compare as
    /// numbers, null and a bool only with their own kind, and a value
    /// that owns memory is never equal to one that does not. Two that
    /// own memory are compared where they lie ([`Emit::owners_equal`]); what is
    /// in two lists or two maps is the interpreter's to compare.
    fn equal(&mut self, b: &mut Builder, x: Opd, y: Opd, fb: Block) -> Value {
        let no = |b: &mut Builder| b.ins().iconst(types::I8, 0);
        match (x, y) {
            (Opd::Null, Opd::Null) => b.ins().iconst(types::I8, 1),
            (Opd::Null, Opd::Reg(r)) | (Opd::Reg(r), Opd::Null) => self.tag_is(b, r, value::NULL),
            (Opd::Bool(p), Opd::Bool(q)) => b.ins().icmp(IntCC::Equal, p, q),
            (Opd::Bool(p), Opd::Reg(r)) | (Opd::Reg(r), Opd::Bool(p)) => {
                let is_bool = self.tag_is(b, r, value::BOOL);
                let q = self.boolean(b, r);
                let same = b.ins().icmp(IntCC::Equal, p, q);
                b.ins().band(is_bool, same)
            }
            (Opd::Int(p), Opd::Int(q)) => b.ins().icmp(IntCC::Equal, p, q),
            (Opd::Int(_) | Opd::Float(_), Opd::Int(_) | Opd::Float(_)) => {
                let (p, q) = (self.float_of(b, x), self.float_of(b, y));
                b.ins().fcmp(FloatCC::Equal, p, q)
            }
            (Opd::Int(_) | Opd::Float(_), Opd::Reg(r))
            | (Opd::Reg(r), Opd::Int(_) | Opd::Float(_)) => {
                // A number and a register: equal only to a number.
                let known = if matches!(x, Opd::Reg(_)) { y } else { x };
                let out = b.declare_var(types::I8);
                let done = b.create_block();
                let number = b.create_block();
                let other = b.create_block();
                match self.is_number(b, Opd::Reg(r)) {
                    Cond::If(c) => {
                        b.ins().brif(c, number, other);
                    }
                    _ => {
                        b.ins().jump(number, &[]);
                    }
                }
                b.switch_to_block(other);
                let f = no(b);
                b.def_var(out, f);
                b.ins().jump(done, &[]);
                b.switch_to_block(number);
                let v = match known {
                    Opd::Int(p) => {
                        // Two ints compare as ints; an int and a float
                        // as floats.
                        let is_int = self.tag_is(b, r, value::INT);
                        let q = self.bits(b, r);
                        let ints = b.ins().icmp(IntCC::Equal, p, q);
                        let pf = b.ins().fcvt_from_sint(p);
                        let qf = self.float_of(b, Opd::Reg(r));
                        let floats = b.ins().fcmp(FloatCC::Equal, pf, qf);
                        b.ins().select(is_int, ints, floats)
                    }
                    _ => {
                        let (p, q) = (self.float_of(b, known), self.float_of(b, Opd::Reg(r)));
                        b.ins().fcmp(FloatCC::Equal, p, q)
                    }
                };
                b.def_var(out, v);
                b.ins().jump(done, &[]);
                b.switch_to_block(done);
                b.use_var(out)
            }
            (Opd::Reg(p), Opd::Reg(q)) => {
                let (tp, tq) = (self.tag(b, p), self.tag(b, q));
                let out = b.declare_var(types::I8);
                let done = b.create_block();
                let top = b.ins().bor(tp, tq);
                let owns = self.owns(b, top);
                let (owners, plain) = (b.create_block(), b.create_block());
                let (yes, not) = (b.create_block(), b.create_block());
                for aside in [owners, yes, not] {
                    b.set_cold_block(aside);
                }
                b.ins().brif(owns, owners, plain);
                b.switch_to_block(owners);
                self.owners_equal(b, ((p, tp), (q, tq)), (yes, not, fb));
                for (way, is) in [(yes, 1), (not, 0)] {
                    b.switch_to_block(way);
                    let is = b.ins().iconst(types::I8, is);
                    b.def_var(out, is);
                    b.ins().jump(done, &[]);
                }
                b.switch_to_block(plain);
                // Two numbers.
                let pn = self.is_number(b, Opd::Reg(p));
                let qn = self.is_number(b, Opd::Reg(q));
                let numbers = both(b, pn, qn);
                let number = b.create_block();
                let other = b.create_block();
                if let Cond::If(c) = numbers {
                    b.ins().brif(c, number, other);
                }
                b.switch_to_block(number);
                let pi = self.tag_is(b, p, value::INT);
                let qi = self.tag_is(b, q, value::INT);
                let ints_both = b.ins().band(pi, qi);
                let (pb, qb) = (self.bits(b, p), self.bits(b, q));
                let ints = b.ins().icmp(IntCC::Equal, pb, qb);
                let (pf, qf) = (self.float_of(b, Opd::Reg(p)), self.float_of(b, Opd::Reg(q)));
                let floats = b.ins().fcmp(FloatCC::Equal, pf, qf);
                let v = b.ins().select(ints_both, ints, floats);
                b.def_var(out, v);
                b.ins().jump(done, &[]);
                // Null and bools: equal when the tags are and, for two
                // bools, the bytes are.
                b.switch_to_block(other);
                let same_tag = b.ins().icmp(IntCC::Equal, tp, tq);
                let is_null = b.ins().icmp_imm_s(IntCC::Equal, tp, i64::from(value::NULL));
                let (pb, qb) = (self.boolean(b, p), self.boolean(b, q));
                let same_byte = b.ins().icmp(IntCC::Equal, pb, qb);
                let same_value = b.ins().bor(is_null, same_byte);
                let v = b.ins().band(same_tag, same_value);
                b.def_var(out, v);
                b.ins().jump(done, &[]);
                b.switch_to_block(done);
                b.use_var(out)
            }
            // Null or a bool against a number or against each other.
            _ => no(b),
        }
    }

    /// `x < y` (`x <= y` with `or_equal`) on two numbers: two ints as
    /// ints, otherwise as floats, where a NaN is the interpreter's
    /// error. Anything else is the interpreter's (two strings order;
    /// the rest raises).
    fn ordered(&mut self, b: &mut Builder, x: Opd, y: Opd, or_equal: bool, fb: Block) -> Value {
        let (icc, fcc) = if or_equal {
            (IntCC::SignedLessThanOrEqual, FloatCC::LessThanOrEqual)
        } else {
            (IntCC::SignedLessThan, FloatCC::LessThan)
        };
        let ints = {
            let p = self.is_int(b, x);
            let q = self.is_int(b, y);
            both(b, p, q)
        };
        if let Cond::Always = ints {
            let (p, q) = (self.int_of(b, x), self.int_of(b, y));
            return b.ins().icmp(icc, p, q);
        }
        let out = b.declare_var(types::I8);
        let done = b.create_block();
        let rest = b.create_block();
        match ints {
            Cond::If(c) => {
                let yes = b.create_block();
                b.ins().brif(c, yes, rest);
                b.switch_to_block(yes);
                let (p, q) = (self.int_of(b, x), self.int_of(b, y));
                let v = b.ins().icmp(icc, p, q);
                b.def_var(out, v);
                b.ins().jump(done, &[]);
            }
            _ => {
                b.ins().jump(rest, &[]);
            }
        }
        b.switch_to_block(rest);
        let numbers = {
            let p = self.is_number(b, x);
            let q = self.is_number(b, y);
            both(b, p, q)
        };
        match numbers {
            Cond::Never => {
                b.ins().jump(fb, &[]);
            }
            numbers => {
                if let Cond::If(c) = numbers {
                    let yes = b.create_block();
                    b.ins().brif(c, yes, fb);
                    b.switch_to_block(yes);
                }
                let (p, q) = (self.float_of(b, x), self.float_of(b, y));
                let nan = b.ins().fcmp(FloatCC::Unordered, p, q);
                let ok = b.create_block();
                b.ins().brif(nan, fb, ok);
                b.switch_to_block(ok);
                let v = b.ins().fcmp(fcc, p, q);
                b.def_var(out, v);
                b.ins().jump(done, &[]);
            }
        }
        b.switch_to_block(done);
        b.use_var(out)
    }

    /// `testset A, B`: a truthy `R(B)` is copied to `R(A)` and the
    /// bytecode goes on; a falsy one jumps.
    fn testset(&mut self, b: &mut Builder, d: &DecodedInstr) -> Result<(), String> {
        let (pc, next) = (d.pc, d.pc + d.width);
        let x = self.operand(b, pc, d.b_u);
        let fb = b.create_block();
        let join = b.create_block();
        let truth = self.truth(b, x, fb);
        let t = flow::target_of(d).ok_or("a jump before the function")?;
        let jump = self.edge(b, pc, t)?;
        let stays = b.create_block();
        b.ins().brif(truth, stays, jump);
        b.switch_to_block(stays);
        if d.a != d.b_u {
            match x {
                Opd::Reg(src) => {
                    // `truth` has seen that it owns no memory. It is
                    // read before `R(A)` is made ready.
                    let tag = self.tag(b, src);
                    let bits = self.bits(b, src);
                    self.over(b, pc, d.a, fb);
                    let frame = b.use_var(self.frame);
                    let at = Self::slot(d.a);
                    b.ins().store(tag, frame, at + value::TAG as i32);
                    b.ins().store(bits, frame, at + value::PAYLOAD as i32);
                }
                v => self.put(b, pc, next, d.a, fb, v),
            }
        }
        let on = self.edge_into(b, pc, next, join);
        b.ins().jump(on, &[]);
        self.fall_back(b, d, fb, join)?;
        b.switch_to_block(join);
        Ok(())
    }

    /// The three ints of a counted loop's window, `R(A)`, `R(A+1)` and
    /// `R(A+2)`, with a step of 1: any other window is the
    /// interpreter's.
    fn window(&mut self, b: &mut Builder, d: &DecodedInstr, fb: Block) -> (Value, Value) {
        let mut ints = Vec::with_capacity(3);
        for r in d.a..d.a + 3 {
            let x = self.operand(b, d.pc, r);
            match self.is_int(b, x) {
                Cond::Always => {}
                Cond::If(c) => {
                    let ok = b.create_block();
                    b.ins().brif(c, ok, fb);
                    b.switch_to_block(ok);
                }
                Cond::Never => {
                    let dead = b.create_block();
                    b.ins().jump(fb, &[]);
                    b.switch_to_block(dead);
                }
            }
            ints.push(self.int_of(b, x));
        }
        let one = b.ins().icmp_imm_s(IntCC::Equal, ints[2], 1);
        let ok = b.create_block();
        b.ins().brif(one, ok, fb);
        b.switch_to_block(ok);
        (ints[0], ints[1])
    }

    /// The window is ints on this way on: hold what the next pc holds.
    fn hold_window(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
        to: u32,
        start: Value,
        limit: Value,
    ) {
        let one = b.ins().iconst(types::I64, 1);
        for (r, v) in [(d.a, start), (d.a + 1, limit), (d.a + 2, one)] {
            if self.held_on(d.pc, to, r) == Some(Ty::Int) && self.held(d.pc, r).is_none() {
                let var = self.var(b, r, Ty::Int);
                b.def_var(var, v);
            }
        }
    }

    /// `forprep A`: no turn jumps; otherwise `R(A+3)` is the start. A
    /// range wider than the interpreter runs is its to refuse.
    fn forprep(&mut self, b: &mut Builder, d: &DecodedInstr) -> Result<(), String> {
        let (pc, next) = (d.pc, d.pc + d.width);
        let fb = b.create_block();
        let join = b.create_block();
        let (start, limit) = self.window(b, d, fb);
        let t = flow::target_of(d).ok_or("a jump before the function")?;
        let none = b.ins().icmp(IntCC::SignedGreaterThanOrEqual, start, limit);
        let runs = b.create_block();
        let skip = self.edge(b, pc, t)?;
        b.ins().brif(none, skip, runs);
        b.switch_to_block(runs);
        // `limit > start`: the width is their difference as an
        // unsigned number, whatever their signs.
        let width = b.ins().isub(limit, start);
        let wide = b
            .ins()
            .icmp_imm_s(IntCC::UnsignedGreaterThan, width, MAX_TURNS);
        let fits = b.create_block();
        b.ins().brif(wide, fb, fits);
        b.switch_to_block(fits);
        self.over(b, pc, d.a + 3, fb);
        self.hold_window(b, d, next, start, limit);
        self.write(b, pc, next, d.a + 3, Opd::Int(start));
        let on = self.edge_into(b, pc, next, join);
        b.ins().jump(on, &[]);
        self.fall_back(b, d, fb, join)?;
        b.switch_to_block(join);
        Ok(())
    }

    /// `forloop A`: the next number, when there is one below the
    /// limit, goes to `R(A)` and `R(A+3)` and the loop jumps back.
    fn forloop(&mut self, b: &mut Builder, d: &DecodedInstr) -> Result<(), String> {
        let (pc, next) = (d.pc, d.pc + d.width);
        let fb = b.create_block();
        let join = b.create_block();
        let (cur, limit) = self.window(b, d, fb);
        let t = flow::target_of(d).ok_or("a jump before the function")?;
        // The next number: past the largest int there is none, and the
        // loop ends.
        let (n, over) = {
            let one = b.ins().iconst(types::I64, 1);
            b.ins().sadd_overflow(cur, one)
        };
        let below = b.ins().icmp(IntCC::SignedLessThan, n, limit);
        let not_over = b.ins().bxor_imm_s(over, 1);
        let more = b.ins().band(below, not_over);
        let again = b.create_block();
        let on = self.edge_into(b, pc, next, join);
        b.ins().brif(more, again, on);
        b.switch_to_block(again);
        // `R(A)` is one of the window's three ints (the form saw so);
        // `R(A+3)` is the loop's variable, which the script may have
        // given anything.
        self.over(b, pc, d.a + 3, fb);
        self.hold_window(b, d, t, n, limit);
        self.write(b, pc, t, d.a, Opd::Int(n));
        self.write(b, pc, t, d.a + 3, Opd::Int(n));
        let back = self.edge(b, pc, t)?;
        b.ins().jump(back, &[]);
        self.fall_back(b, d, fb, join)?;
        b.switch_to_block(join);
        Ok(())
    }

    /// `iternext A`: the next item of the list `iterprep` made of what
    /// the loop walks (`R(A+1)`), by the count in `R(A+2)`. When there
    /// is one it is copied to `R(A+3)` ([`Emit::read_at`]) and the count goes
    /// up; when there is none left the loop jumps out, with nothing written.
    fn iternext(&mut self, b: &mut Builder, d: &DecodedInstr) -> Result<(), String> {
        let (pc, next) = (d.pc, d.pc + d.width);
        let fb = b.create_block();
        let join = b.create_block();
        let t = flow::target_of(d).ok_or("a jump before the function")?;
        let x = self.operand(b, pc, d.a + 2);
        let at = self.index_of(b, x, fb);
        let (first, count) = self.view(b, pc, d.a + 1, fb, None)?;
        // A count below zero is no item either: it is compared as an
        // unsigned number.
        let more = b.ins().icmp(IntCC::UnsignedLessThan, at, count);
        let have = b.create_block();
        let out = self.edge(b, pc, t)?;
        b.ins().brif(more, have, out);
        b.switch_to_block(have);
        let distance = b.ins().imul_imm_s(at, value::SIZE as i64);
        let item = Place { first, distance };
        self.read_at(b, pc, d.a + 3, item, fb);
        let n = b.ins().iadd_imm_s(at, 1);
        self.write(b, pc, next, d.a + 2, Opd::Int(n));
        let on = self.edge_into(b, pc, next, join);
        b.ins().jump(on, &[]);
        self.fall_back(b, d, fb, join)?;
        b.switch_to_block(join);
        Ok(())
    }

    /// `callm A, "push", 1`: a list's own `push` of one value. Where the
    /// list has room for it, it is written behind the last item
    /// ([`Emit::add`]). Else the runtime adds it, which may move them all.
    /// The list is in `R(A)` and stays there, which is what the call gives.
    /// When the register holds no list that can be added to, the interpreter
    /// runs the call.
    fn push(&mut self, b: &mut Builder, d: &DecodedInstr) -> Result<(), String> {
        let pc = d.pc;
        let fb = b.create_block();
        let join = b.create_block();
        // The value's register is read in the frame.
        self.sync(b, pc);
        let pushed = self.pushes.at.get(&pc).copied();
        let argument = d.a + 1;
        let (list, adds, gives) = match pushed {
            Some(Pushed { list, adds }) => (list, adds, PUSH_NOWHERE),
            // One that is read after the call, or may be by what the bytecode
            // says, stays in its register, which every other place takes to
            // have it still.
            None if !self.unread(pc + d.width, argument) => (d.a, Adds::Shared(argument), d.a),
            None => (d.a, Adds::Argument, d.a),
        };
        // A text among the constants lies where only the runtime knows.
        let value = match adds {
            Adds::Argument => Some(Opd::Reg(argument)),
            Adds::Shared(from) => Some(Opd::Reg(from)),
            Adds::Constant(number) => self.konst(b, number).ok(),
        };
        let ask = b.create_block();
        match value {
            Some(value) => {
                b.set_cold_block(ask);
                let (tag, bits) = self.tagged(b, value);
                self.add(b, list, (tag, bits), ask);
                match (adds, bits) {
                    (Adds::Argument, _) => self.store(b, argument, Opd::Null),
                    (Adds::Shared(_), Some(bits)) => self.share_any(b, tag, bits),
                    _ => {}
                }
                // There is one more than a view of the list says.
                self.forget_views(b);
                b.ins().jump(join, &[]);
            }
            None => b.ins().jump(ask, &[]),
        }
        let value = match adds {
            Adds::Argument => argument,
            Adds::Shared(from) => from | PUSH_SHARED,
            Adds::Constant(number) => number | PUSH_CONSTANT,
        };
        b.switch_to_block(ask);
        let operands = [list, value, gives].map(|x| b.ins().iconst(types::I32, i64::from(x)));
        let done = self.helper(b, HLP_PUSH, self.push_sig, &operands);
        // The list's elements may have moved.
        self.forget_views(b);
        b.ins().brif(done, join, fb);
        if pushed.is_some() {
            // No list, or one something walks: the interpreter runs the call,
            // on what the bytecode would have put there for it.
            b.switch_to_block(fb);
            b.set_cold_block(fb);
            self.give_due(b, pc);
            self.interpret(b, d, join)?;
        } else {
            self.fall_back(b, d, fb, join)?;
        }
        b.switch_to_block(join);
        Ok(())
    }
}

/// Whether `d` reads or writes a register that can carry a cell, as an
/// operand, in a window it spans or in the list it names. The runtime's
/// own list of what an instruction names decides it, the one its fast
/// path stops by, so the two agree on every instruction.
fn names_a_cell(f: &BcFunction, flow: &Flow, d: &DecodedInstr) -> bool {
    !flow.cells.is_empty()
        && cigscript::cig_bytecode::names_register(d, &f.lists, |r| flow.cells.contains(&r))
}

/// Whether the runtime may be asked to run an instruction of this kind
/// where the frame stands (`quick`): one that goes on at the next
/// instruction and nowhere else, counts no step and ends no frame. The
/// runtime has the same list and the last word: it answers 0 for
/// anything it does not run that way.
fn quick_runs(op: Op) -> bool {
    !matches!(
        op,
        Op::JMP
            | Op::LOOP
            | Op::EQJ
            | Op::NEJ
            | Op::LTJ
            | Op::LEJ
            | Op::TEST
            | Op::TESTN
            | Op::TESTSET
            | Op::STEPS
            | Op::FORPREP
            | Op::FORLOOP
            | Op::ITERNEXT
            | Op::CALL
            | Op::CALLF
            | Op::TAILCALL
            | Op::RET
            | Op::THROW
            | Op::WIDE
    )
}

/// How often, in a hundred, a register that is written is taken to hold
/// nothing the runtime has to free first: the guess of a form whose operands
/// are all proven ([`class_of`]).
const NOTHING_TO_FREE: u8 = 97;

/// The same of a form that copies a value of whatever kind: one more holds what
/// it owns, and one fewer what was there. Both are counted by machine code, and
/// what is no longer held by anybody is the runtime's to free.
const COPIED: u8 = 90;

/// Whether the form of `d` asks the runtime on every way through it, so
/// that every held register is in the frame when it is done: what a
/// string, a list, a map, a call of a builtin or of a method, an upvalue
/// and a constant in a frame's place is to machine code. The other forms
/// ask only where their operands are not what they cover.
fn asks(f: &BcFunction, d: &DecodedInstr) -> bool {
    if length_of(f, d).is_some() {
        return false;
    }
    match d.op {
        Op::CALLB | Op::CALLB_L => numbers::call_of(f, d).is_none(),
        Op::CALLM
        | Op::CALLM_L
        | Op::NEWLIST
        | Op::NEWMAP
        | Op::APPENDLIST
        | Op::INSERTMAP
        | Op::INTERP
        | Op::INTERP_L
        | Op::LISTOF
        | Op::MAPOF
        | Op::CLOSURE
        | Op::ITERPREP
        | Op::CELLGET => true,
        _ => false,
    }
}

/// Whether the instruction at a pc of the body `plan` lays out finds and
/// leaves every held register in the frame: what asks the runtime does, and
/// so does what the interpreter runs, a stretch or what the body leaves to the
/// VM's own loop. What is left out ahead of a `push` asks nobody, nor does
/// what is left out in front of a check's comparison (`left_out`:
/// [`checks_left_out`]).
fn stores_at<'a>(
    f: &'a BcFunction,
    code: &'a [Option<DecodedInstr>],
    plan: &'a Plan,
    pushes: &'a Pushes,
    left_out: &'a BTreeSet<u32>,
) -> impl Fn(u32) -> bool + Copy + 'a {
    move |pc| {
        let d = code.get(pc as usize).copied().flatten();
        let asks = |d| plan.how(pc) != How::Native || asks(f, &d);
        !pushes.dropped.contains(&pc) && !left_out.contains(&pc) && d.is_some_and(asks)
    }
}

/// The instructions in front of a check's comparison that machine code
/// leaves out ([`crate::names`]): those of each check that the plan has as
/// machine code whole and in one block. The plan answers an instruction at
/// a time, so a check can be the interpreter's in part; its `callb` and its
/// `loadk` are the runtime's then, as they are of no check.
fn checks_left_out(flow: &Flow, plan: &Plan) -> BTreeSet<u32> {
    let whole = |named: &&Named| {
        let behind = named.load.into_iter().chain([named.last]);
        let native = named.ahead().chain([named.last]);
        native.into_iter().all(|pc| plan.how(pc) == How::Native)
            && behind.into_iter().all(|pc| !plan.leaders.contains(&pc))
    };
    let checks = flow.names.all().filter(whole);
    checks.flat_map(Named::ahead).collect()
}

/// The registers whose place in the frame may not have their value, in the
/// body `plan` lays out ([`crate::unstored`]), whose instructions store as
/// `stores` says ([`stores_at`]).
fn unstored_in(
    flow: &Flow,
    types: &Types,
    code: &[Option<DecodedInstr>],
    plan: &Plan,
    live: &Live,
    mode: Mode,
    stores: impl Fn(u32) -> bool + Copy,
) -> Unstored {
    let step = |pc: u32| {
        let Some(d) = code.get(pc as usize).copied().flatten() else {
            return Step::default();
        };
        let stores = stores(pc);
        let skips = match stores {
            true => live.dead(pc),
            false => Vec::new(),
        };
        let ways = flow.succs.get(&pc).into_iter().flatten();
        let writes = ways
            .map(|to| {
                let regs = typed::written_on(&d, *to);
                // The types on a way are a row of every register: asked
                // for where a register's is needed.
                if stores || regs.is_empty() {
                    return (*to, regs.into_iter().map(|r| (r, false)).collect());
                }
                let on = types.on_edge(pc, *to);
                let guarded = types.guarded_on(pc, *to);
                // What the interpreter or the runtime wrote is read from
                // the frame, and so is a result with a guard; a form's
                // own result is in a machine register where the way
                // holds it, and in the frame where it does not.
                let alone = |r: u32| {
                    on.get(r as usize).is_some_and(|t| is_held(*t))
                        && !guarded.iter().any(|(g, _)| *g == r)
                };
                (*to, regs.into_iter().map(|r| (r, alone(r))).collect())
            })
            .collect();
        Step {
            stores,
            skips,
            writes,
        }
    };
    let held = |pc: u32| {
        let row = types.before(pc);
        move |r: u32| mode.holds() && row.get(r as usize).copied().is_some_and(is_held)
    };
    // The loops that ask at every turn.
    let mut loops = Vec::new();
    for (start, end) in plan::loop_spans(code) {
        if !plan.leaders.contains(&start) || turns_unasked(flow, start, end, stores) {
            continue;
        }
        let mut written = BTreeSet::new();
        let turn = code.get(start as usize..end as usize);
        for d in turn.into_iter().flatten().flatten() {
            let w = typed::writes(d);
            written.extend(w.regs.iter().map(|(r, _)| *r));
            written.extend(w.above.into_iter().flat_map(|a| a..flow.reg_count));
        }
        // One nobody reads again is not stored for the turns, as no
        // question stores it.
        let unwritten = (0..flow.reg_count)
            .filter(|r| !written.contains(r) && live.before(start, *r))
            .collect();
        loops.push(Loop { start, unwritten });
    }
    Unstored::of(flow, step, held, &loops)
}

/// Whether some turn of the loop `start..end` comes back to `start`
/// through no instruction `asks` names.
fn turns_unasked(flow: &Flow, start: u32, end: u32, asks: impl Fn(u32) -> bool) -> bool {
    let mut seen = BTreeSet::new();
    let mut work = vec![start];
    while let Some(pc) = work.pop() {
        if asks(pc) || !seen.insert(pc) {
            continue;
        }
        for to in flow.succs.get(&pc).into_iter().flatten() {
            if *to == start {
                return true;
            }
            if (start..end).contains(to) {
                work.push(*to);
            }
        }
    }
    false
}

/// From interface 12 on the runtime adds a field to its map where a body asks it to
/// write one ([`moves`]). A runtime that did more than this knows of would leave a body
/// with places that nothing lies at any more. From interface 14 on it gives new blocks
/// that a body fills, and takes the last holder of one back. From interface 15 on a
/// function that returns leaves nothing in its registers, and a body looks at none of
/// its own when it is entered. From interface 16 on a call hands over its first
/// arguments and its result in registers of the machine's. And the runtime finds the
/// `try` that takes an error by where that was raised, so a body opens and closes none
/// for it ([`Flow::is_nothing`]).
/// Since then, too, a list or a map is one block, and what it is made with lies behind its
/// head. A map without a shape says so in the word that would have it, and so does one whose
/// values lie elsewhere. From interface 17 on the runtime says where the value of a cell lies
/// that a register carries, and loads a body that has calls in place beside one. From
/// interface 18 on a script's run leaves a body at any step, and counts on a way in at each
/// loop that is machine code ([`Frames::is_left`]). And a builtin that looks at nothing but
/// its arguments needs no frame ([`crate::alone`]). From interface 19 on the runtime makes a
/// function out of what a body says that it captures, with no frame either
/// ([`walk::captured_here`]).
/// From interface 20 on a list says how much room it has in four bytes, behind a length for each kind of
/// thing that may lie in it by itself. None has any yet. From interface 21 on a function's registers
/// and the records of calls stay where they are, and a call hands over where the function's are, the
/// steps that are left and the record that the caller has written ([`called`]). From interface 22 on
/// a body may say of a register of a call in place that nobody has made the function it would have
/// ([`Spliced::rows`]). From interface 23 on whole numbers, floats and bools lie in a list by
/// themselves. The runtime makes room for one more, puts in one of another kind, or makes a list one of
/// values, with no frame.
const _: () = assert!(cig_native::INTERFACE == 23);

/// Whether an instruction the runtime runs may add to a list or a map
/// or take from one, so that nothing is where machine code last saw
/// it: a call of a builtin or a method, an element or a key added, a
/// store by an index or into a field (a map's may add its key).
fn moves(op: Op) -> bool {
    matches!(
        op,
        Op::CALLB
            | Op::CALLM
            | Op::CALLB_L
            | Op::CALLM_L
            | Op::APPENDLIST
            | Op::INSERTMAP
            | Op::SETINDEX
            | Op::SETFIELD
    )
}

/// The methods that call a script's function, which the runtime does
/// not run where the frame stands.
const CALLS_BACK: [&str; 8] = [
    "map", "filter", "reduce", "each", "any", "all", "find", "sort_by",
];

/// Whether `d` calls a builtin or a method that calls a script's function.
pub(crate) fn calls_back(f: &BcFunction, d: &DecodedInstr) -> bool {
    match d.op {
        Op::CALLB | Op::CALLB_L => {
            let builtin = cigscript::stdlib::builtin_catalogue().get(d.b_u as usize);
            builtin.is_some_and(|builtin| builtin.calls_back)
        }
        Op::CALLM | Op::CALLM_L => match f.constants.get(d.b_u as usize) {
            Some(Constant::Str(name)) => CALLS_BACK.contains(&name.as_str()),
            _ => false,
        },
        _ => false,
    }
}

/// The register whose length `d` asks for, in each way the lowering writes that:
/// the builtin called with it in the window behind the result, or by a list of
/// operands, and the method of what is in the call's own register, or in the one
/// the list names. A list and a text have no other `len`; a map may.
pub(crate) fn length_of(f: &BcFunction, d: &DecodedInstr) -> Option<u32> {
    let is_method = match d.op {
        Op::CALLB | Op::CALLB_L => {
            let builtin = cigscript::stdlib::builtin_catalogue().get(d.b_u as usize)?;
            if builtin.name != "len" {
                return None;
            }
            false
        }
        Op::CALLM | Op::CALLM_L => match f.constants.get(d.b_u as usize)? {
            Constant::Str(name) if name == "len" => true,
            _ => return None,
        },
        _ => return None,
    };
    match (d.op, is_method) {
        (Op::CALLB, _) if d.c == 1 => Some(d.a + 1),
        (Op::CALLM, _) if d.c == 0 => Some(d.a),
        (Op::CALLB_L | Op::CALLM_L, _) => match typed::operands(d, f) {
            [Operand::Reg(r)] => Some(u32::from(*r)),
            _ => None,
        },
        _ => None,
    }
}

/// Whether `d` calls a function of a map's under a name ([`Flow::method`]) that machine
/// code can enter by itself: there are bodies to enter, and no register of `f`
/// carries a cell.
fn calls_a_method(f: &BcFunction, flow: &Flow, d: &DecodedInstr) -> bool {
    flow.functions != 0 && flow.method(f, d).is_some()
}

/// The register with the list whose last item `d` takes out (`xs.pop()`), in each way the
/// lowering writes that, as [`length_of`] has it. A map may have a function of that name.
fn popped_from(f: &BcFunction, d: &DecodedInstr) -> Option<u32> {
    let is_pop = || match f.constants.get(d.b_u as usize) {
        Some(Constant::Str(name)) => name == "pop",
        _ => false,
    };
    match d.op {
        Op::CALLM if d.c == 0 && is_pop() => Some(d.a),
        Op::CALLM_L if is_pop() => match typed::operands(d, f) {
            [Operand::Reg(r)] => Some(u32::from(*r)),
            _ => None,
        },
        _ => None,
    }
}

/// Whether `d` is a method call machine code has a form for: a `push`
/// of one value (`xs.push(v)`), which a list answers.
pub(crate) fn is_push(f: &BcFunction, d: &DecodedInstr) -> bool {
    has_one(f, d, "push")
}

/// Whether `d` is a list's or a text's `repeat` of so many times.
fn is_repeat(f: &BcFunction, d: &DecodedInstr) -> bool {
    has_one(f, d, "repeat")
}

/// Whether `d` calls the method `name` with one argument, which is in the register behind
/// that of what it is called on.
fn has_one(f: &BcFunction, d: &DecodedInstr, name: &str) -> bool {
    let is = |k: &Constant| matches!(k, Constant::Str(own) if own.as_str() == name);
    d.op == Op::CALLM && d.c == 1 && f.constants.get(d.b_u as usize).is_some_and(is)
}

/// What machine code can do with the instruction `d` ([`Class`]): which
/// of them have an inline form in [`Emit::inline`], and whether the
/// types cover what that form tests when it runs. With no profile
/// those are the types the pass proves, whatever mode the body is
/// built in, so one function has one plan. A body that holds
/// registers on a guess ([`Mode::Promoted`], from a profile) is
/// classed from the guessed types, as it is compiled: its plan can be
/// another than the plan of a build that holds no register.
///
/// The estimates beside a guess are of scripts as they are written: a
/// register written over usually held a number or nothing before; a
/// value of unknown type that is added or ordered is usually a number;
/// one that is moved or compared for equality is more often a string, a
/// list or a map. They lean towards the guess holding: the runtime
/// gives up a body whose guesses keep failing, so a wrong estimate
/// costs microseconds, where a guess not taken costs the loop.
fn class_of(f: &BcFunction, flow: &Flow, types: &Types, d: &DecodedInstr) -> Class {
    match flow.walks.get(&d.pc) {
        Some(weight) => Class::Placed(*weight),
        None => class_of_others(f, flow, types, d),
    }
}

/// [`class_of`], whatever a builtin can have in its place.
fn class_of_others(f: &BcFunction, flow: &Flow, types: &Types, d: &DecodedInstr) -> Class {
    if flow.is_nothing(d) {
        return Class::Nothing;
    }
    if flow.only_raises(d) {
        return Class::Exit;
    }
    // The generator's one list of opcodes first. A `callf` makes a
    // frame as a `call` does, and is left or carried as one: which
    // function it enters is the VM's to read from the instruction.
    match ops::answer(d.op) {
        // Reached only for the opcodes the list answers `Call` for.
        Answer::Call => {
            return match d.op {
                Op::CALLF => match (types.call(d.pc), flow.bare.get(&d.c)) {
                    (Some(call), _) => Class::Small(call.run),
                    _ if types.entry(d.pc).is_some() => Class::Entry,
                    (None, Some(weight)) => Class::Placed(*weight),
                    (None, None) if flow.entered.contains_key(&d.c) => Class::Called(By::Index),
                    (None, None) => Class::CallIndex,
                },
                _ => match flow.through.get(&d.pc) {
                    Some(weight) => Class::Placed(*weight),
                    // One that gives a register, of whatever a value says.
                    None if flow.functions != 0 && d.c == 0 => Class::Called(By::Value),
                    None => Class::Call,
                },
            };
        }
        Answer::Exit => return Class::Exit,
        // No form, whatever its operands. (A declined instruction is
        // never classed: its function gets no body.)
        Answer::Interp | Answer::Prefix | Answer::Declined => return Class::Interp,
        Answer::Inline => {}
    }
    // A register that can carry a cell is read and written through it.
    if names_a_cell(f, flow, d) {
        return match flow.shares.contains(&d.pc) {
            true => Class::Guess(COPIED),
            false => Class::Interp,
        };
    }
    // Its two ways on are one (a `forprep` whose jump goes to the next
    // pc, as a range value has it), and it writes on one of them alone:
    // whether it wrote is then nothing a pc can be asked. The
    // interpreter runs it, and what is held after it is read from the
    // frame.
    if flow::target_of(d) == Some(d.pc + d.width) && !typed::writes(d).regs.is_empty() {
        return Class::Interp;
    }
    let before = types.before(d.pc);
    let ty = |r: u32| match before.get(r as usize).copied() {
        None | Some(Ty::None) => Ty::Any,
        Some(t) => t,
    };
    let konst = |i: u32| match f.constants.get(i as usize) {
        Some(Constant::Bool(_)) => Some(Ty::Bool),
        Some(Constant::Int(_)) => Some(Ty::Int),
        Some(Constant::Float(_)) => Some(Ty::Float),
        _ => None,
    };
    // A write is plain when what the register held is proven to own no
    // memory, and tests for that otherwise.
    let dst = |r: u32| match tag_of(ty(r)) {
        Some(_) => Class::Sure,
        None => Class::Guess(NOTHING_TO_FREE),
    };
    let number = |t: Ty| matches!(t, Ty::Int | Ty::Float);
    let no_number = |t: Ty| matches!(t, Ty::Null | Ty::Bool);
    // The runtime runs an instruction where the frame stands when none of
    // the registers it names can carry a cell, which holds here.
    let quick = |moves: bool, direct: bool| Class::Quick { moves, direct };
    // A check of a value's type by its name ([`crate::names`]): the
    // comparison is a compare of a tag, which fails for no value, and what
    // stands in front of it is left out where the check is machine code.
    if flow.names.at(d.pc).is_some() {
        return match d.op {
            Op::EQK => dst(d.a),
            _ => Class::Sure,
        };
    }
    match d.op {
        Op::NOP | Op::JMP | Op::LOOP | Op::STEPS => Class::Sure,
        Op::LOADNULL | Op::LOADBOOL | Op::LOADINT => dst(d.a),
        Op::LOADK => match konst(d.b_u) {
            Some(_) => dst(d.a),
            None => Class::Guess(COPIED),
        },
        Op::MOV if d.a == d.b_u => Class::Sure,
        Op::MOV => match ty(d.b_u) {
            Ty::Any => Class::Guess(COPIED),
            _ => dst(d.a),
        },
        Op::ADD
        | Op::SUB
        | Op::MUL
        | Op::DIV
        | Op::MOD
        | Op::ADDK
        | Op::SUBK
        | Op::MULK
        | Op::DIVK
        | Op::MODK => {
            let x = ty(d.b_u);
            let y = match d.op {
                Op::ADD | Op::SUB | Op::MUL | Op::DIV | Op::MOD => ty(d.c),
                _ => match konst(d.c) {
                    Some(t) => t,
                    None => {
                        // Beside a text only another has a sum.
                        let is_sum = x == Ty::Any && d.op == Op::ADDK;
                        let text = texts::known_text(f, Some(d.c)).filter(|_| is_sum);
                        let told = text.map(|text| plan::Told::sum(d, text));
                        return told.map_or(Class::Interp, Class::Told);
                    }
                },
            };
            let rem = matches!(d.op, Op::MOD | Op::MODK);
            if no_number(x) || no_number(y) {
                // The interpreter's error, or its string.
                Class::Interp
            } else if rem && (x == Ty::Float || y == Ty::Float) {
                Class::Interp
            } else if number(x) && number(y) {
                dst(d.a)
            } else {
                Class::Guess(90)
            }
        }
        Op::NEG => match ty(d.b_u) {
            t if number(t) => dst(d.a),
            Ty::Any => Class::Guess(90),
            _ => Class::Interp,
        },
        Op::NOT => match ty(d.b_u) {
            Ty::Any => Class::Guess(90),
            _ => dst(d.a),
        },
        Op::EQ | Op::EQK => {
            let y = match d.op {
                Op::EQ => ty(d.c),
                _ => match konst(d.c) {
                    Some(t) => t,
                    // A text's bytes are in the code, but for a long one's.
                    None => match texts::known_text(f, Some(d.c)) {
                        Some(text) if texts::is_in_the_code(text) => {
                            return Class::Told(plan::Told::StrEq)
                        }
                        _ => return Class::Interp,
                    },
                },
            };
            // Only two values of unknown type can both own memory, and only
            // what is in two lists or two maps is not compared here.
            match (ty(d.b_u), y) {
                (Ty::Any, Ty::Any) => Class::Guess(NOTHING_TO_FREE),
                _ => dst(d.a),
            }
        }
        Op::LT | Op::LE | Op::LTK | Op::LEK => {
            let x = ty(d.b_u);
            let y = match d.op {
                Op::LT | Op::LE => ty(d.c),
                _ => match (konst(d.c), texts::known_text(f, Some(d.c))) {
                    (Some(t), _) => t,
                    // Whatever has an order with a text is one, and what comes first
                    // their bytes say.
                    (None, Some(text)) if x == Ty::Any => {
                        return Class::Told(plan::Told::order(text))
                    }
                    _ => return Class::Interp,
                },
            };
            if no_number(x) || no_number(y) {
                Class::Interp
            } else if number(x) && number(y) {
                dst(d.a)
            } else {
                Class::Guess(90)
            }
        }
        Op::EQJ | Op::NEJ => match (ty(d.a), ty(d.b_u)) {
            (Ty::Any, Ty::Any) => Class::Guess(NOTHING_TO_FREE),
            _ => Class::Sure,
        },
        Op::LTJ | Op::LEJ => {
            let (x, y) = (ty(d.a), ty(d.b_u));
            if no_number(x) || no_number(y) {
                Class::Interp
            } else if number(x) && number(y) {
                Class::Sure
            } else {
                Class::Guess(90)
            }
        }
        Op::TEST | Op::TESTN => match ty(d.a) {
            Ty::Any => Class::Guess(90),
            _ => Class::Sure,
        },
        Op::TESTSET => match ty(d.b_u) {
            Ty::Any => Class::Guess(80),
            _ if d.a == d.b_u => Class::Sure,
            _ => dst(d.a),
        },
        Op::FORPREP | Op::FORLOOP => {
            let last = d.a.saturating_add(3);
            if (d.a..last).all(|r| ty(r) == Ty::Int) {
                dst(last)
            } else {
                Class::Guess(90)
            }
        }
        // A list's element, by an int: a proven int index is most often
        // into a list of numbers; an index of unknown type is as often
        // a map's key.
        Op::GETINDEX => match ty(d.c) {
            Ty::Int => Class::Index(90),
            Ty::Any => Class::Index(60),
            _ => Class::Interp,
        },
        Op::SETINDEX => match (ty(d.b_u), ty(d.c)) {
            (Ty::Null | Ty::Bool | Ty::Float, _) => Class::Interp,
            (Ty::Int, Ty::Any) => Class::Index(80),
            (Ty::Int, _) => Class::Index(90),
            (_, Ty::Any) => Class::Index(50),
            (_, _) => Class::Index(60),
        },
        // The beginning of a loop: a `mov` of a list that nobody writes to in it, and else
        // a list of what there is to visit.
        Op::ITERPREP if flow.begins.contains_key(&d.pc) => Class::Guess(COPIED),
        Op::ITERPREP => quick(false, false),
        // The next item of a `for` loop over a list, whatever it is.
        Op::ITERNEXT => Class::Index(COPIED),
        // A map's field, at a site that sees one shape, or a few.
        Op::GETFIELD => Class::Field(95),
        Op::SETFIELD => match ty(d.c) {
            Ty::Any => Class::Field(COPIED),
            _ => Class::Field(95),
        },
        // A function of a map's: a call, whoever makes it.
        Op::CALLM | Op::CALLM_L if calls_a_method(f, flow, d) => Class::Called(By::Method),
        Op::CALLM | Op::CALLM_L if flow.method(f, d).is_some() => Class::Call,
        // `xs.push(v)`: the runtime's own function for it.
        Op::CALLM if is_push(f, d) => Class::Push,
        _ if length_of(f, d).is_some() => Class::Answer,
        // What the runtime runs where the frame stands: an upvalue, a
        // string, a list or a map made, a builtin or a method that
        // calls no function of the script.
        Op::CELLGET => quick(false, true),
        // What the function captured, read and written where it lies.
        Op::GETUP | Op::SETUP => Class::Guess(COPIED),
        // A list or a map that a body makes by itself.
        Op::NEWLIST | Op::NEWMAP | Op::LISTOF | Op::MAPOF if walk::made_here(f, d).is_some() => {
            Class::Made(walk::made_here(f, d).unwrap_or(0))
        }
        Op::CALLM if is_repeat(f, d) => Class::Repeated,
        // A text in quotes, put together with no frame: that takes as long as on the bytecode.
        Op::INTERP | Op::INTERP_L
            if alone::call_where(f, d, |r| tag_of(ty(r)).is_some()).is_some() =>
        {
            quick(false, true)
        }
        // A function made with no frame, out of what it captures.
        Op::CLOSURE if walk::captured_here(f, d, |r| flow.cells.contains(&r)).is_some() => {
            Class::Alone { moves: false }
        }
        Op::NEWLIST | Op::NEWMAP | Op::INTERP | Op::CLOSURE => quick(false, false),
        Op::INTERP_L | Op::LISTOF | Op::MAPOF => quick(false, false),
        Op::APPENDLIST | Op::INSERTMAP => quick(true, false),
        // A builtin on numbers that is called with something else is the
        // runtime's to answer.
        Op::CALLB | Op::CALLB_L if numbers::call_of(f, d).is_some() => {
            let args = numbers::call_of(f, d).map_or(Vec::new(), |(_, args)| args);
            let mut args = args.iter().map(|arg| match arg {
                Operand::Reg(r) => ty(u32::from(*r)),
                Operand::Const(k) => konst(u32::from(*k)).unwrap_or(Ty::None),
            });
            match args.any(|t| matches!(t, Ty::Null | Ty::Bool)) {
                true => quick(true, false),
                false => Class::Answer,
            }
        }
        _ if alone::changes(f, d).is_some() => Class::Alone {
            moves: !alone::is_quiet(f, d),
        },
        Op::CALLB | Op::CALLB_L => match cigscript::stdlib::builtin_catalogue().get(d.b_u as usize)
        {
            Some(builtin) if !builtin.calls_back => quick(true, false),
            _ => Class::Interp,
        },
        Op::CALLM | Op::CALLM_L => match f.constants.get(d.b_u as usize) {
            Some(Constant::Str(name)) if !CALLS_BACK.contains(&name.as_str()) => quick(true, false),
            _ => Class::Interp,
        },
        // Reached by no opcode today: each one the list gives a form
        // has its arm above. One whose arm is taken out is the
        // interpreter's.
        _ => Class::Interp,
    }
}

/// The tag of an operand the generator knows the type of; `None` for
/// one in the frame, whose tag is read when the code runs.
fn tag_known(x: Opd) -> Option<u8> {
    match x {
        Opd::Null => Some(value::NULL),
        Opd::Bool(_) => Some(value::BOOL),
        Opd::Int(_) => Some(value::INT),
        Opd::Float(_) => Some(value::FLOAT),
        Opd::Reg(_) => None,
    }
}

/// Constant `i` of `f`'s pool, a number or a bool.
fn scalar(b: &mut Builder, f: &BcFunction, i: u32) -> Result<Opd, String> {
    Ok(match f.constants.get(i as usize) {
        Some(Constant::Bool(x)) => Opd::Bool(b.ins().iconst(types::I64, i64::from(*x))),
        Some(Constant::Int(x)) => Opd::Int(b.ins().iconst(types::I64, *x)),
        Some(Constant::Float(x)) => Opd::Float(b.ins().f64const(*x)),
        _ => return Err("a constant with no inline form".to_string()),
    })
}

fn known(t: Ty, v: Value) -> Opd {
    match t {
        Ty::Float => Opd::Float(v),
        Ty::Bool => Opd::Bool(v),
        _ => Opd::Int(v),
    }
}

fn both(b: &mut Builder, x: Cond, y: Cond) -> Cond {
    match (x, y) {
        (Cond::Never, _) | (_, Cond::Never) => Cond::Never,
        (Cond::Always, c) | (c, Cond::Always) => c,
        (Cond::If(p), Cond::If(q)) => Cond::If(b.ins().band(p, q)),
    }
}

#[cfg(test)]
mod scratch {
    //! Which registers a loop can write with a plain store
    //! ([`plain_loops`]), and which ones a body has yet to store
    //! ([`unstored_in`]).

    use super::*;
    use cigscript::cig_bytecode::instr::Instr;
    use cigscript::cig_bytecode::module::{FuncKind, HandlerEntry, SpanBase, RESERVED_U32};

    fn function(reg_count: u32, instrs: Vec<Instr>) -> BcFunction {
        BcFunction {
            name: String::new(),
            kind: FuncKind::Main,
            reg_count,
            arity: 0,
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

    fn found(f: &BcFunction) -> Vec<(u32, u32, Vec<u32>)> {
        let flow = flow::flow(f).expect("flows");
        let types = typed::infer(f, &flow);
        let (_, code) = decode_table(&f.instrs).expect("decodes");
        let live = live::live(f, &flow);
        plain_loops(f, &flow, &types, &code, &live, &|_| false)
            .into_iter()
            .map(|l| (l.start, l.end, l.regs.into_iter().collect()))
            .collect()
    }

    /// [`found`], from the types the pass has with the guesses of
    /// `seeds` taken.
    fn found_from(f: &BcFunction, seeds: &typed::Seeds) -> Vec<(u32, u32, Vec<u32>)> {
        let flow = flow::flow(f).expect("flows");
        let types = typed::infer_with(f, &flow, seeds);
        assert!(types.guessed(), "the guess is taken");
        let (_, code) = decode_table(&f.instrs).expect("decodes");
        let live = live::live(f, &flow);
        plain_loops(f, &flow, &types, &code, &live, &|_| false)
            .into_iter()
            .map(|l| (l.start, l.end, l.regs.into_iter().collect()))
            .collect()
    }

    /// A register's scratch standing is read from what the pass proves,
    /// never from a guess: the interpreter may run the guessed
    /// definition and the write after it in one stretch, and it
    /// compares no tag. A sum of a call's result, guessed a float, and
    /// an unknown is a list when the call gave one.
    #[test]
    fn a_register_written_from_a_guessed_one_is_not_scratch() {
        // 5 loadint R5, 0; 6 mov R8, R0; 7 call R8; 8 add R5, R8, R6;
        // 9 sub R7, R8, R6.
        let f = counted(
            9,
            vec![
                Instr::asbx(Op::LOADINT, 5, 0),
                Instr::abc(Op::MOV, 8, 0, 0),
                Instr::abc(Op::CALL, 8, 0, 0),
                Instr::abc(Op::ADD, 5, 8, 6),
                Instr::abc(Op::SUB, 7, 8, 6),
            ],
        );
        // With no guess: R5 is not scratch (two unknowns may be two
        // lists); the loop's variable R4 and R7 are (a difference is a
        // number or an error).
        assert_eq!(found(&f), vec![(5, 11, vec![4, 7])]);
        // The call's result guessed a float: the same.
        let mut seeds = typed::Seeds::default();
        seeds.after.insert((7, 8), Ty::Float);
        assert_eq!(found_from(&f, &seeds), vec![(5, 11, vec![4, 7])]);
        // The guess is still what the body holds the register on.
        let flow = flow::flow(&f).expect("flows");
        let types = typed::infer_with(&f, &flow, &seeds);
        assert_eq!(types.before(8)[8], Ty::Float);
        assert_eq!(types.proven_before(8)[8], Ty::Any);
    }

    /// A counted loop of `turn`, the instructions of one turn, between
    /// `total = 0` in R0 and `return total`: its window is R1..R3 and
    /// its variable R4, and the turn starts at pc 5.
    fn counted(reg_count: u32, turn: Vec<Instr>) -> BcFunction {
        let n = turn.len() as i16;
        let mut instrs = vec![
            Instr::asbx(Op::LOADINT, 0, 0),
            Instr::asbx(Op::LOADINT, 1, 0),
            Instr::asbx(Op::LOADINT, 2, 10),
            Instr::asbx(Op::LOADINT, 3, 1),
            Instr::asbx(Op::FORPREP, 1, n + 1),
        ];
        instrs.extend(turn);
        instrs.push(Instr::asbx(Op::FORLOOP, 1, -(n + 1)));
        instrs.push(Instr::abc(Op::RET, 0, 0, 0));
        function(reg_count, instrs)
    }

    /// [`unstored_in`] for a body that gives every instruction it has a
    /// form for machine code, on the types with the guesses of `seeds`
    /// taken.
    fn unstored(f: &BcFunction, seeds: &typed::Seeds) -> Unstored {
        let flow = flow::flow(f).expect("flows");
        let (sites, marks) = (Sites::default(), Marks::default());
        let mode = Mode::Promoted;
        let stands = Stands {
            top: false,
            is_left: false,
            seen: false,
            bare: false,
        };
        let laid = lay_out(f, &flow, mode, Rule::Every, stands, &sites, &marks).expect("lays out");
        let types = typed::infer_with(f, &flow, seeds);
        let live = live::live(f, &flow);
        let pushes = Pushes::default();
        let left_out = checks_left_out(&flow, &laid.plan);
        let stores = stores_at(f, &laid.code, &laid.plan, &pushes, &left_out);
        unstored_in(&flow, &types, &laid.code, &laid.plan, &live, mode, stores)
    }

    /// What stands in front of a check's comparison is left out where the
    /// plan has the whole check as machine code. The plan answers an
    /// instruction at a time: with any of the three in a stretch nothing is
    /// left out, and the comparison would read a name nobody made.
    #[test]
    fn a_check_is_left_out_whole_or_not_at_all() {
        // 0 callb.l R1, type_of, [R0]; 1 loadk R2, "int"; 2 eqj R1, R2 -> 5;
        // 3 loadint R3, 0; 4 ret R3; 5 loadint R3, 1; 6 ret R3.
        let type_of = cigscript::stdlib::builtin_index("type_of").expect("a builtin") as u8;
        let mut f = function(
            4,
            vec![
                Instr::abc(Op::CALLB_L, 1, type_of, 0),
                Instr::abx(Op::LOADK, 2, 0),
                Instr::abc(Op::EQJ, 1, 2, 2),
                Instr::asbx(Op::LOADINT, 3, 0),
                Instr::abc(Op::RET, 3, 0, 0),
                Instr::asbx(Op::LOADINT, 3, 1),
                Instr::abc(Op::RET, 3, 0, 0),
            ],
        );
        f.constants = vec![Constant::Str("int".into())];
        f.lists = vec![vec![Operand::Reg(0)]];
        let flow = flow::flow(&f).expect("flows");
        assert_eq!(flow.names.all().count(), 1);
        let (sites, marks) = (Sites::default(), Marks::default());
        let stands = Stands {
            top: false,
            is_left: false,
            seen: false,
            bare: false,
        };
        let laid = lay_out(
            &f,
            &flow,
            Mode::Promoted,
            Rule::Every,
            stands,
            &sites,
            &marks,
        );
        let plan = laid.expect("lays out").plan;
        assert_eq!(checks_left_out(&flow, &plan), BTreeSet::from([0, 1]));
        for pc in [0, 1, 2] {
            let plan = plan.clone().with_a_stretch_at(pc);
            assert_eq!(checks_left_out(&flow, &plan), BTreeSet::new(), "pc {pc}");
        }
        // Nor where a block starts inside it.
        let mut cut = plan.clone();
        cut.leaders.push(2);
        assert_eq!(checks_left_out(&flow, &cut), BTreeSet::new());
        // An instruction that is left out stores nothing, and one that is
        // not asks the runtime as any `callb` does.
        let pushes = Pushes::default();
        let (_, code) = decode_table(&f.instrs).expect("decodes");
        let left_out = checks_left_out(&flow, &plan);
        let stores = stores_at(&f, &code, &plan, &pushes, &left_out);
        assert_eq!([0, 1, 2].map(stores), [false, false, false]);
        let none = BTreeSet::new();
        let stores = stores_at(&f, &code, &plan, &pushes, &none);
        assert_eq!([0, 1, 2].map(stores), [true, false, false]);
    }

    /// A loop that asks the runtime at each turn (a list made of its
    /// variable) and adds to a sum. On the way into it the limit is
    /// stored, for the turns that only read it. The sum is not: a turn
    /// changes it, and the next one's question stores what it is then.
    #[test]
    fn a_loop_stores_ahead_what_it_reads_and_not_what_it_writes() {
        // 5 newlist R5; 6 appendlist R5, R4; 7 add R0, R0, R2.
        let f = counted(
            6,
            vec![
                Instr::abc(Op::NEWLIST, 5, 0, 0),
                Instr::abc(Op::APPENDLIST, 5, 4, 0),
                Instr::abc(Op::ADD, 0, 0, 2),
            ],
        );
        let u = unstored(&f, &typed::Seeds::default());
        // Both came to the loop in a machine register alone.
        assert!(u.on(4, 5, 0) && u.on(4, 5, 2));
        assert!(u.on_way_in(4, 5, 2), "the limit");
        assert!(!u.on_way_in(4, 5, 0), "the sum");
        assert!(!u.before(5, 2) && u.before(5, 0));
        // The loop's own turn is no way in.
        assert!(!u.on_way_in(8, 5, 2));
    }

    /// A result with a guard is read back from the frame, which has it:
    /// no later question stores it again. A sum's is in its machine
    /// register alone.
    #[test]
    fn a_guarded_result_is_in_the_frame_already() {
        // 5 getindex R5, R6, R4, guessed an int; 6 add R0, R0, R5;
        // 7 newlist R7; 8 appendlist R7, R5.
        let f = counted(
            8,
            vec![
                Instr::abc(Op::GETINDEX, 5, 6, 4),
                Instr::abc(Op::ADD, 0, 0, 5),
                Instr::abc(Op::NEWLIST, 7, 0, 0),
                Instr::abc(Op::APPENDLIST, 7, 5, 0),
            ],
        );
        let mut seeds = typed::Seeds::default();
        seeds.after.insert((5, 5), Ty::Int);
        let u = unstored(&f, &seeds);
        assert!(!u.on(5, 6, 5) && !u.before(7, 5), "the guarded one");
        assert!(u.on(6, 7, 0) && u.before(7, 0), "the sum");
    }

    #[test]
    fn a_register_a_loop_writes_before_it_reads_it_is_its_scratch() {
        // R5 = i - 1; total = total + R5.
        let f = counted(
            6,
            vec![Instr::abc(Op::SUB, 5, 4, 3), Instr::abc(Op::ADD, 0, 0, 5)],
        );
        assert_eq!(found(&f), [(5, 8, vec![5])]);
    }

    #[test]
    fn a_register_the_loop_reads_first_is_not() {
        // total = total + R5; R5 = i - 1: what R5 held before the loop
        // is read in the first turn.
        let f = counted(
            6,
            vec![Instr::abc(Op::ADD, 0, 0, 5), Instr::abc(Op::SUB, 5, 4, 3)],
        );
        assert_eq!(found(&f), []);
    }

    #[test]
    fn a_register_a_sum_of_two_unknowns_is_written_to_is_not() {
        // R5 = R6 + R7, of which nothing is known: two strings make a
        // string. R8 = R6 - R7 is a number or an error. (The loop's
        // variable R4 is one too here: this turn never reads it.)
        let f = counted(
            9,
            vec![Instr::abc(Op::ADD, 5, 6, 7), Instr::abc(Op::SUB, 8, 6, 7)],
        );
        assert_eq!(found(&f), [(5, 8, vec![4, 8])]);
    }

    #[test]
    fn a_loop_inside_another_has_its_own_and_the_outer_has_them_too() {
        // for i { R5 = i - 1; for j { R10 = j - i; total += R10 }; total += R5 }
        let f = function(
            11,
            vec![
                Instr::asbx(Op::LOADINT, 0, 0),
                Instr::asbx(Op::LOADINT, 1, 0),
                Instr::asbx(Op::LOADINT, 2, 3),
                Instr::asbx(Op::LOADINT, 3, 1),
                Instr::asbx(Op::FORPREP, 1, 12),
                Instr::abx(Op::STEPS, 1, 1),
                Instr::abc(Op::SUB, 5, 4, 3),
                Instr::asbx(Op::LOADINT, 6, 0),
                Instr::asbx(Op::LOADINT, 7, 2),
                Instr::asbx(Op::LOADINT, 8, 1),
                Instr::asbx(Op::FORPREP, 6, 4),
                Instr::abx(Op::STEPS, 2, 1),
                Instr::abc(Op::SUB, 10, 9, 4),
                Instr::abc(Op::ADD, 0, 0, 10),
                Instr::asbx(Op::FORLOOP, 6, -4),
                Instr::abc(Op::ADD, 0, 0, 5),
                Instr::asbx(Op::FORLOOP, 1, -12),
                Instr::abc(Op::RET, 0, 0, 0),
            ],
        );
        // The outer loop: its scratch value, the inner loop's window
        // (set before the inner loop reads it) and the inner scratch.
        // The inner loop's variable is not: a counted loop writes it on
        // the way into a turn only, so it is not known to be written
        // before it is read.
        assert_eq!(
            found(&f),
            [(5, 17, vec![5, 6, 7, 8, 10]), (11, 15, vec![10])]
        );
    }

    #[test]
    fn a_call_in_the_loop_leaves_the_registers_above_its_row_out() {
        // R5 = i - 1; call R6 with no argument; R7 = i - 1.
        let f = counted(
            8,
            vec![
                Instr::abc(Op::SUB, 5, 4, 3),
                Instr::abc(Op::CALL, 6, 0, 0),
                Instr::abc(Op::SUB, 7, 4, 3),
            ],
        );
        assert_eq!(found(&f), [(5, 9, vec![5])]);
    }

    #[test]
    fn an_instruction_is_classed_as_the_list_of_opcodes_answers_for_it() {
        for op in (0..=u8::MAX).filter_map(Op::from_byte) {
            if op == Op::WIDE {
                continue;
            }
            let f = function(
                8,
                vec![Instr::abc(op, 1, 2, 3), Instr::abc(Op::RET, 0, 0, 0)],
            );
            let flow = flow::flow(&f).expect("flows");
            let types = typed::infer(&f, &flow);
            let (_, code) = decode_table(&f.instrs).expect("decodes");
            let d = code[0].expect("an instruction");
            let class = class_of(&f, &flow, &types, &d);
            match ops::answer(op) {
                Answer::Call => {
                    let want = match op {
                        Op::CALLF => Class::CallIndex,
                        _ => Class::Call,
                    };
                    assert_eq!(class, want, "{op:?}")
                }
                Answer::Exit => assert_eq!(class, Class::Exit, "{op:?}"),
                Answer::Interp => assert_eq!(class, Class::Interp, "{op:?}"),
                Answer::Inline => {
                    assert!(
                        !matches!(class, Class::Call | Class::CallIndex | Class::Exit),
                        "{op:?}"
                    )
                }
                Answer::Prefix | Answer::Declined => panic!("{op:?} has no answer"),
            }
            // What the runtime's `quick` is never asked to run: a call
            // and the frame's end among them.
            if matches!(ops::answer(op), Answer::Call | Answer::Exit) {
                assert!(!quick_runs(op), "{op:?}");
            }
        }
    }

    #[test]
    fn a_callf_in_the_loop_leaves_every_register_above_its_result_out() {
        // The loop of the test above with a `callf` for its `call`: R6
        // is the result (anything), and R7 is undefined after it, so
        // neither is the loop's scratch. Its third operand names the
        // callee and is no row of nulls.
        let f = counted(
            8,
            vec![
                Instr::abc(Op::SUB, 5, 4, 3),
                Instr::abc(Op::CALLF, 6, 0, 1),
                Instr::abc(Op::SUB, 7, 4, 3),
            ],
        );
        assert_eq!(found(&f), [(5, 9, vec![5])]);
        // Where the `callf` is the last thing to write below a register
        // the loop only writes numbers to, that register is scratch: a
        // `callf` at R6 undefines nothing under R7.
        let f = counted(
            8,
            vec![Instr::abc(Op::CALLF, 6, 0, 1), Instr::abc(Op::SUB, 5, 4, 3)],
        );
        assert_eq!(found(&f), [(5, 8, vec![5])]);
    }

    #[test]
    fn a_function_with_a_handler_has_none() {
        let mut f = counted(
            6,
            vec![Instr::abc(Op::SUB, 5, 4, 3), Instr::abc(Op::ADD, 0, 0, 5)],
        );
        f.handlers = vec![HandlerEntry {
            pc_start: 5,
            pc_end: 7,
            handler_pc: 8,
            catch_reg: RESERVED_U32,
            finally_pc: RESERVED_U32,
        }];
        assert_eq!(found(&f), []);
    }
}

#[cfg(all(test, target_os = "linux"))]
mod second_way {
    //! A body that Flint refuses for its shared registers is made
    //! once more with none shared. One that it refuses for anything else is made with no picture
    //! of its frame, if it was made from one. The function's outcome says so either way, and the
    //! suite, which has such refusals as errors, gets one.

    use super::{ALONE_WAY, OLDER_WAY, SECOND_WAY};
    use crate::backend::{BackEnd, For};
    use crate::flint::{with_one_given_up, with_variables_together};
    use crate::splice::with_a_row_forgotten;
    use crate::{script_section_from, Error, Mode, ScriptSection};
    use cig_native::{Arch, Rule};
    use std::cell::Cell;

    thread_local! {
        /// Refusals are errors in what this thread makes ([`super::refusals_are_errors`]).
        pub(super) static ARE_ERRORS: Cell<bool> = const { Cell::new(false) };
    }

    fn with_errors<T>(f: impl FnOnce() -> T) -> T {
        ARE_ERRORS.set(true);
        let out = f();
        ARE_ERRORS.set(false);
        out
    }

    /// A loop whose variables are all asked for at one place.
    const SUMS: &str = "\
pull sums(n) {
  roll a = 0
  roll b = 1
  for i in 0..n {
    a = a + i
    b = b + a
  }
  snuff a + b
}
exhale sums(9)
";

    fn made(arch: Arch, mode: Mode) -> Result<ScriptSection, Error> {
        made_of(SUMS, arch, mode)
    }

    fn made_of(source: &str, arch: Arch, mode: Mode) -> Result<ScriptSection, Error> {
        let program = cigscript::syntax::parse(source).expect("it parses");
        assert!(cigscript::check::check(&program, &[]).errors.is_empty());
        let level = cigscript::lower::DEFAULT_LEVEL;
        let lowered = cigscript::lower::lowered_with_cir(&program, "", level);
        let lowered = lowered.unwrap_or_else(|stop| panic!("{}", stop.what));
        let to = For {
            arch,
            by: BackEnd::Flint,
        };
        script_section_from(&lowered, to, Rule::Every, mode, None)
    }

    fn clauses(arch: Arch, mode: Mode) -> Vec<Vec<String>> {
        let made = made(arch, mode).unwrap_or_else(|e| panic!("{e}"));
        assert!(made.bodies.iter().all(|o| o.compiled), "{:?}", made.bodies);
        made.bodies.into_iter().map(|o| o.narrowed).collect()
    }

    #[test]
    fn a_body_made_the_second_way_says_so() {
        for arch in [Arch::X86_64, Arch::Aarch64] {
            let none: Vec<Vec<String>> = vec![Vec::new(); 2];
            for mode in [Mode::Promoted, Mode::Walked, Mode::WalkedAudited] {
                assert_eq!(clauses(arch, mode), none, "{arch:?}: the first way");
            }
            // The defect is planted: variables share a register whether
            // their lives meet or not, and the emitter refuses the loop.
            let said = with_variables_together(|| clauses(arch, Mode::Promoted));
            let second: Vec<&String> = said.iter().flatten().collect();
            assert!(!second.is_empty(), "{arch:?}: {said:?}");
            for clause in second {
                let what = clause.strip_prefix(SECOND_WAY).expect("the second way");
                assert!(what.contains("two variables in one register: "), "{clause}");
            }
        }
    }

    #[test]
    fn a_body_made_the_older_way_says_so() {
        for arch in [Arch::X86_64, Arch::Aarch64] {
            // The first function that is made: the back end refuses it, and not what comes next,
            // which is the same function with no picture.
            let said = with_one_given_up(|| clauses(arch, Mode::Walked)).concat();
            assert_eq!(said.len(), 1, "{arch:?}: {said:?}");
            let what = said[0].strip_prefix(OLDER_WAY).expect("the older way");
            assert!(what.contains("an instruction has every register"), "{what}");
        }
    }

    /// A walk, and a function that nobody makes for it.
    const WALKS: &str = "\
pull each(xs, f) {
  for x in xs { f(x) }
}
pull adds_up(xs) {
  roll t = 0
  each(xs, pack(x) { t += x })
  snuff t
}
exhale adds_up([1, 2, 3])
";

    /// With a row too few the bytecode would call null where it goes on. Neither way knows better
    /// than the rows do, so the function is made with no call in place. To a build that audits itself,
    /// and to the suite, it's an error.
    #[test]
    fn a_body_whose_rows_miss_a_function_is_made_with_no_other_in_it() {
        for arch in [Arch::X86_64, Arch::Aarch64] {
            let adds_up = |made: &ScriptSection| made.bodies[2].clone();
            let whole = made_of(WALKS, arch, Mode::Walked).unwrap_or_else(|e| panic!("{e}"));
            let whole = adds_up(&whole);
            assert!(whole.compiled && whole.narrowed.is_empty(), "{whole:?}");
            assert_eq!(whole.in_place.len(), 1, "{arch:?}");
            let fewer = || with_a_row_forgotten(|| made_of(WALKS, arch, Mode::Walked));
            let alone = adds_up(&fewer().unwrap_or_else(|e| panic!("{e}")));
            assert!(alone.compiled && alone.in_place.is_empty(), "{alone:?}");
            let what = alone.narrowed.concat();
            let what = what.strip_prefix(ALONE_WAY).expect("it says so");
            assert!(what.contains("and the rows say none"), "{what}");
            for stops in [
                with_errors(fewer),
                with_a_row_forgotten(|| made_of(WALKS, arch, Mode::WalkedAudited)),
            ] {
                let why = stops.err().map(|e| e.to_string()).unwrap_or_default();
                let is_it = why.contains("is refused") && why.contains("and the rows say none");
                assert!(is_it, "{arch:?}: {why:?}");
            }
        }
    }

    /// Where refusals are errors nothing is made in place of what was given up.
    #[test]
    fn what_is_given_up_is_an_error_to_the_suite() {
        for arch in [Arch::X86_64, Arch::Aarch64] {
            for mode in [Mode::Walked, Mode::WalkedAudited] {
                assert!(with_errors(|| made(arch, mode)).is_ok(), "{arch:?}");
            }
            let stops = |planted: Result<ScriptSection, Error>, way: &str, why: &str| {
                let stops = planted.err().map(|e| e.to_string()).unwrap_or_default();
                let is = stops.contains("is refused") && stops.contains(way);
                assert!(is && stops.contains(why), "{arch:?}, {way}: {stops:?}");
            };
            let every = "an instruction has every register";
            let one = || with_one_given_up(|| made(arch, Mode::Walked));
            stops(with_errors(one), OLDER_WAY, every);
            // A build that audits itself stops there anyway.
            stops(
                with_one_given_up(|| made(arch, Mode::WalkedAudited)),
                "",
                every,
            );
            let two = || with_variables_together(|| made(arch, Mode::Walked));
            stops(
                with_errors(two),
                SECOND_WAY,
                "two variables in one register",
            );
        }
    }
}
