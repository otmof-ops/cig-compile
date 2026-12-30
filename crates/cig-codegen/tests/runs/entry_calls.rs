// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Calls of typed entries that a body makes by itself (decision 0026, "A call of
//! a typed entry"): a script's own entries beside its bodies, the one called by
//! the other, and a host that makes the call wherever the body may not.

use super::*;
use cig_native::frames::signature;
use cig_native::layout::returned;
use cig_native::{Frame, Record, Ty};

const CALLING: [Mode; 5] = [
    Mode::Promoted,
    Mode::Audited,
    Mode::Frame,
    Mode::Walked,
    Mode::WalkedAudited,
];

/// The budget of every run here.
const STEPS: i64 = 1_000;

/// A script's section, loaded, with the rows of its functions.
struct Script {
    module: Module,
    code: cig_native::Code,
    section: Section,
    functions: Functions,
    constants: Vec<Vec<Value>>,
}

/// What a run came to: the steps left, and what `work` gave, which is what its call
/// did.
struct Came {
    steps: i64,
    gave: String,
}

impl Script {
    /// `declared` and a function that calls one of them once, `work`, with every
    /// function compiled. Nobody has opened an entry yet.
    fn of(declared: &str, call: &str, mode: Mode) -> Script {
        let src = format!("{declared}pull work(n) {{\n  snuff {call}\n}}\nexhale work(1)\n");
        let program = cigscript::syntax::parse(&src).expect("parses");
        let lowered = cigscript::lower::lowered_with_cir(&program, "", 1).expect("lowers");
        let arch = Arch::host().expect("a machine with a loader");
        let made = cig_codegen::script_section(&lowered, arch, Rule::Every, mode).expect("made");
        let module = cigscript::cig_bytecode::parse_module(&lowered.bytes).expect("reads");
        let arities = every_function(&module).map(|f| u32::from(f.arity));
        Script {
            functions: Functions::of(arities.collect::<Vec<u32>>()),
            constants: every_function(&module).map(constants_of).collect(),
            code: armed(&made.section),
            section: made.section,
            module,
        }
    }

    fn func(&self, name: &str) -> usize {
        let mut all = every_function(&self.module);
        all.position(|f| f.name == name).expect("a function")
    }

    /// The row of function `name` says that its entry is there, and takes `args`
    /// and gives `ret`: what the entry does, or what a test says of it.
    fn opens(&self, name: &str, says: impl FnOnce(&cig_native::Entry) -> (Vec<Ty>, Ty)) {
        let func = self.func(name);
        let entries = &self.section.entries;
        let at = entries.iter().position(|e| e.func as usize == func);
        let at = at.expect("a typed entry");
        let (args, ret) = says(&entries[at]);
        let code = self.code.entry_address(at).expect("its code");
        self.functions.open_entry(func, code, signature(&args, ret));
    }

    /// `work`'s call: its pc, the pc after it, and the register of what it gives.
    fn call(&self) -> (u32, u32, usize) {
        let work = self.func("work");
        let f = every_function(&self.module).nth(work).expect("it");
        let (_, code) = cigscript::cig_bytecode::instr::decode_table(&f.instrs).expect("decodes");
        let call = code.iter().flatten().find(|d| d.op == Op::CALLF);
        let call = call.expect("a call by index");
        (call.pc, call.pc + call.width, call.a as usize)
    }

    /// Call `work` as the runtime does, on a record of the runtime's own, with room for
    /// so many calls.
    fn run(&self, calls: usize, host: &mut Recording) -> Came {
        let work = self.func("work");
        let bodies = &self.section.bodies;
        let body = bodies.iter().position(|b| b.func as usize == work);
        let body = body.expect("a body");
        assert_eq!(bodies[body].resumes[0], 0);
        host.sites.resize(256, 0);
        host.ways.resize(2 * WAYS, 0);
        for (func, constants) in self.constants.iter().enumerate() {
            let cells = host.sites.as_ptr();
            self.functions.know(func, cells, constants.as_ptr().cast());
        }
        let mut regs = vec![Value::Null; 40];
        let args = [Value::Int(1), Value::Null, Value::Null, Value::Null];
        let mut gave = Value::Null;
        // The limit on an entry's own calls is what the body makes of the room
        // there is: what the context says before it is nobody's.
        let mut ctx = Context::new(STEPS, 1_000_000);
        ctx.frame = regs.as_mut_ptr().cast();
        ctx.regs_end = regs.as_ptr_range().end.cast();
        ctx.ways = host.ways.as_ptr();
        ctx.functions = self.functions.first();
        let mut records = vec![Frame::default(); 1 + calls];
        records[0].marks = HERE;
        let records = records.as_mut_ptr_range();
        (ctx.top, ctx.top_end) = (records.start, records.end);
        host.frame = Some((regs.as_mut_ptr(), regs.len()));
        let (on, lent) = (Record::Ours(None), (&args, &mut gave));
        let what = self.code.enter_called(body, on, lent, &mut ctx, host);
        assert_eq!(ctx.top, records.start, "an entry has no record");
        assert_eq!(ctx.flags, 0);
        assert!(what.is_some_and(|what| returned(what).is_some()));
        super::called::have_nothing(&regs, "it leaves nothing");
        Came {
            steps: ctx.steps_left,
            gave: gave.repr(),
        }
    }
}

/// Functions with a loop, which nobody writes in place of a call, one for each
/// type of number there is, and what a call of each gives.
const LOOPS: &str = "\
pull sum_to(n) {
  roll s = 0
  for i in 0..n { s = s + i }
  snuff s
}
pull halves(n, by) {
  roll s = 0.0
  for i in 0..n { s = s + by }
  snuff s
}
pull over(n, most) {
  roll s = 0
  for i in 0..n { s = s + i }
  snuff s > most
}
pull nothing(n) {
  roll s = 0
  for i in 0..n { s = s + i }
  snuff
}
";

/// The entry gets the numbers and gives one, whichever kind they are. The host
/// hears of nothing, and the steps the entry counted are taken.
#[test]
fn a_typed_entry_is_called_with_the_numbers_alone() {
    let each = [
        ("sum_to", "sum_to(5)", "10"),
        ("sum_to", "sum_to(0 - 3)", "0"),
        ("halves", "halves(3, 0.5)", "1.5"),
        ("over", "over(5, 9)", "true"),
        ("over", "over(5, 10)", "false"),
        ("nothing", "nothing(5)", "null"),
    ];
    for mode in CALLING {
        for (name, call, gives) in each {
            let script = Script::of(LOOPS, call, mode);
            script.opens(name, |e| (e.args.clone(), e.ret));
            let mut host = Recording::default();
            let came = script.run(9, &mut host);
            assert_eq!(came.gave, gives, "{call}, {mode:?}");
            assert_eq!(host.run_calls, [], "{call}, {mode:?}");
        }
        let left = |turns: u32| {
            let script = Script::of(LOOPS, &format!("sum_to({turns})"), mode);
            script.opens("sum_to", |e| (e.args.clone(), e.ret));
            script.run(9, &mut Recording::default()).steps
        };
        let (three, five, nine) = (left(3), left(5), left(9));
        assert!(three > five, "{mode:?}: a turn is a step or more");
        assert_eq!((three - five) * 2, five - nine, "{mode:?}: each the same");
    }
}

/// The run of `script` where the host has to make the call: it is asked for that
/// alone, with the budget as it was before the call and nothing said of an
/// error, and what it leaves is what the body goes on with.
fn is_the_runtimes(script: &Script, calls: usize, what: &str) {
    let (pc, next, reg) = script.call();
    let mut host = Recording {
        run_returns: vec![Stop::At(next)],
        run_writes: vec![vec![(reg as u32, Value::Int(77))]],
        ..Recording::default()
    };
    let came = script.run(calls, &mut host);
    assert_eq!(host.run_calls, [(pc, next)], "{what}");
    assert_eq!(came.gave, "77", "{what}");
    let (steps, flags) = host.run_found[0];
    assert_eq!((steps, flags), (came.steps, 0), "{what}");
    assert!((STEPS - 3..STEPS).contains(&steps), "{what}: {steps}");
}

/// An entry is called where the function's row has one that takes just these
/// types and gives what the body was compiled for, and nowhere else.
#[test]
fn a_row_with_no_entry_or_another_one_is_the_runtimes_to_call() {
    for mode in CALLING {
        let script = Script::of(LOOPS, "sum_to(5)", mode);
        is_the_runtimes(&script, 9, "nobody opened it");
        script.opens("sum_to", |_| (vec![Ty::Float], Ty::Int));
        is_the_runtimes(&script, 9, "it takes a float");
        script.opens("sum_to", |_| (vec![Ty::Int], Ty::Float));
        is_the_runtimes(&script, 9, "it gives a float");
        script.opens("sum_to", |_| (vec![Ty::Int; 2], Ty::Int));
        is_the_runtimes(&script, 9, "it takes two");
        script.opens("sum_to", |e| (e.args.clone(), e.ret));
        is_the_runtimes(&script, 0, "there is no room for a call");
        let mut host = Recording::default();
        assert_eq!(script.run(1, &mut host).gave, "10", "{mode:?}");
        assert_eq!(host.run_calls, [], "room for one");
    }
}

/// An entry that comes back with an error did nothing. The runtime makes the
/// call again and finds the error where the interpreter would, with the steps
/// the entry took put back.
#[test]
fn an_entry_that_fails_is_called_again_by_the_runtime() {
    let fails = "\
pull grows(n) {
  roll s = 9223372036854775000
  for i in 0..n { s = s + 100 }
  snuff s
}
pull shares(n, by) {
  roll s = 0
  for i in 0..n { s = s + 7 % by }
  snuff s
}
pull deep(n) {
  if n == 0 { snuff 0 }
  snuff deep(n - 1) + 1
}
pull all(n, of) {
  roll s = 0
  for i in 0..n { s = s + grows(of) % 7 }
  snuff s
}
";
    for mode in CALLING {
        for (name, call, fine) in [
            ("grows", "grows(50)", ("grows(3)", "9223372036854775300")),
            ("shares", "shares(9, 0)", ("shares(9, 4)", "27")),
            ("deep", "deep(9)", ("deep(8)", "8")),
            // The one that fails is called in a loop of the one that is.
            ("all", "all(2, 50)", ("all(2, 3)", "8")),
        ] {
            let script = Script::of(fails, fine.0, mode);
            script.opens(name, |e| (e.args.clone(), e.ret));
            let mut host = Recording::default();
            assert_eq!(script.run(9, &mut host).gave, fine.1, "{mode:?}");
            assert_eq!(host.run_calls, [], "{}, {mode:?}", fine.0);
            let script = Script::of(fails, call, mode);
            script.opens(name, |e| (e.args.clone(), e.ret));
            is_the_runtimes(&script, 9, call);
        }
    }
}
