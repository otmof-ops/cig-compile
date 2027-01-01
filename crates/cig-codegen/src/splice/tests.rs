// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! The one function is a function of the format like any other: the bytecode's
//! own verifier holds it, and the VM runs it. So what it means is tested by
//! running it: a module whose functions have their calls written in place
//! prints what the module prints, and counts the steps it counts.

use super::*;
use cigscript::burn::{Kernel, Mode};
use cigscript::cig_bytecode::instr::decode;
use cigscript::cig_bytecode::module::{Constant, FuncKind, HandlerEntry, Module};
use cigscript::cig_bytecode::{parse_module, verify_module, Quiet};
use cigscript::interp::Interp;
use std::cell::RefCell;
use std::io::Write;
use std::rc::Rc;

static NONE: BTreeSet<u32> = BTreeSet::new();

fn module(source: &str) -> Module {
    let program = cigscript::syntax::parse(source).expect("the script parses");
    let bytes = cigscript::lower::module_bytes(&program, "t.cig").expect("it lowers");
    parse_module(&bytes).expect("a module")
}

fn functions(module: &Module) -> crate::often::Functions<'_> {
    crate::body::functions(module)
}

/// The function numbered `func`, to write.
fn function_mut(module: &mut Module, func: u32) -> &mut BcFunction {
    fn find<'f>(f: &'f mut BcFunction, left: &mut u32) -> Option<&'f mut BcFunction> {
        if *left == 0 {
            return Some(f);
        }
        *left -= 1;
        f.children.iter_mut().find_map(|c| find(c, left))
    }
    let mut left = func;
    find(&mut module.main, &mut left).expect("the function")
}

/// The calls by index of `f`.
fn calls(f: &BcFunction) -> BTreeSet<u32> {
    let (_, code) = decode_table(&f.instrs).expect("it decodes");
    let calls = code.iter().flatten().filter(|d| d.op == Op::CALLF);
    calls.map(|d| d.pc).collect()
}

fn spliced(module: &Module, func: u32) -> Option<Spliced> {
    let functions = functions(module);
    let chosen = calls(functions[func as usize]);
    let bares = Bares::of(&functions, std::iter::empty());
    let f = functions[func as usize];
    let is_of_itself = |pc: &&u32| {
        let d = decode(&f.instrs, **pc).expect("a call");
        bares.is_of_itself(func, &d)
    };
    let itself = chosen.iter().filter(is_of_itself).copied().collect();
    splice(&bares, func, &chosen, &itself)
}

#[derive(Clone, Default)]
struct Out(Rc<RefCell<Vec<u8>>>);

impl Write for Out {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// What a run of `module` prints, how it ends, and the steps it counts.
fn run(module: &Module) -> (String, Option<String>, u64) {
    let verified = verify_module(module).unwrap_or_else(|e| panic!("it does not verify: {e}"));
    let program = cigscript::vm::load(verified).expect("it loads");
    let out = Out::default();
    let mut interp = Interp::new(Kernel::ephemeral(Mode::Run));
    interp.out = Box::new(out.clone());
    let end = cigscript::vm::run_script(&mut interp, &program).err();
    let said = String::from_utf8(out.0.borrow().clone()).expect("text");
    (
        said,
        end.map(|e| format!("{} {}", e.code, e.message)),
        interp.steps(),
    )
}

/// How many functions `fs` and what is declared in them are.
fn count(fs: &[BcFunction]) -> u32 {
    fs.iter().map(|f| 1 + count(&f.children)).sum()
}

/// `change` for `f` and every function declared in it.
fn each(f: &mut BcFunction, change: &mut impl FnMut(&mut BcFunction)) {
    change(f);
    for child in &mut f.children {
        each(child, change);
    }
}

/// Writes `one` in the place of function `func` of `module`. The functions it
/// makes for its calls stand behind its own, so the ones after them have other
/// numbers: `numbers` says which one each function of the module had first has
/// now, and every call by number follows.
fn put(module: &mut Module, numbers: &mut [u32], func: u32, one: &Spliced) {
    let at = numbers[func as usize];
    let own = functions(module)[at as usize].children.clone();
    let mut f = one.f.clone();
    let mut made = f.children.split_off(own.len());
    let (first, more) = (at + 1 + count(&own), count(&made));
    f.children.clear();
    let mut named = |f: &mut BcFunction| {
        for callee in &mut f.callees {
            *callee = numbers[*callee as usize];
        }
    };
    each(&mut f, &mut named);
    made.iter_mut().for_each(|child| each(child, &mut named));
    f.children = own.into_iter().chain(made).collect();
    *function_mut(module, at) = f;
    let after = |number: &mut u32| {
        if *number >= first {
            *number += more;
        }
    };
    each(&mut module.main, &mut |f| {
        f.callees.iter_mut().for_each(after)
    });
    numbers.iter_mut().for_each(after);
}

/// `source` runs the same with the calls of each function written in place, one
/// function after the other and all of them at once; and every instruction of
/// each is where its [`At`] says it is from. How many calls that were.
fn same_in_place(source: &str) -> usize {
    let module = module(source);
    let want = run(&module);
    let mut all = module.clone();
    let mut count = 0;
    let numbered = functions(&module).len() as u32;
    let first: Vec<u32> = (0..numbered).collect();
    let mut now = first.clone();
    for func in 0..numbered {
        let Some(one) = spliced(&module, func) else {
            continue;
        };
        count += one.calls.len();
        says_where_it_is_from(&module, func, &one);
        catches_what_they_do_alone(&module, func, &one);
        assert_eq!(one.lacks(), None, "fn{func} of {source}");
        let (mut changed, mut numbers) = (module.clone(), first.clone());
        put(&mut changed, &mut numbers, func, &one);
        assert_eq!(run(&changed), want, "fn{func} of {source}");
        put(&mut all, &mut now, func, &one);
    }
    assert_eq!(run(&all), want, "{source}");
    count
}

/// The VM asks each function alone whether it has to keep a record of its tries, and which one
/// takes an error: the one that it's raised in first, and then each that called. Machine code
/// is made of the function with its calls in place and asks that one, so both have to say the
/// same.
fn catches_what_they_do_alone(module: &Module, func: u32, one: &Spliced) {
    let functions = functions(module);
    let quiet = |f: &BcFunction| {
        let (_, code) = decode_table(&f.instrs).expect("it decodes");
        Quiet::of(f, &code)
    };
    let alone: Vec<Option<Quiet>> = functions.iter().map(|f| quiet(f)).collect();
    let together = quiet(&one.f);
    let own = functions[func as usize];
    let keeps_records = !own.handlers.is_empty() && alone[func as usize].is_none();
    let has_a_table = !one.f.handlers.is_empty() && !keeps_records;
    assert_eq!(together.is_some(), has_a_table, "fn{func}");
    let Some(together) = together else {
        return;
    };
    // Where it goes on in `f`, and whether an error waits there.
    let lands = |quiet: &Quiet, f: &BcFunction, pc: u32, is_exit: bool| {
        let takes = match is_exit {
            true => quiet.after_exit(pc as usize)?,
            false => quiet.at(pc as usize)?,
        };
        let h = f.handlers[takes.handler as usize];
        let to = if takes.waits {
            h.finally_pc
        } else {
            h.handler_pc
        };
        Some((to, takes.waits))
    };
    for pc in crate::flow::flow(&one.f).expect("it flows").pcs {
        for is_exit in [false, true] {
            let at = one.at(pc);
            let (mut within, mut own) = (at.within, at.pc);
            let want = loop {
                let of = match within {
                    0 => func,
                    n => one.calls[n as usize - 1].placed.func,
                } as usize;
                let takes = alone[of].as_ref();
                let takes = takes.and_then(|quiet| lands(quiet, functions[of], own, is_exit));
                if let Some((to, waits)) = takes {
                    break Some((within, to, waits));
                }
                if within == 0 {
                    break None;
                }
                let call = &one.calls[within as usize - 1].placed;
                (within, own) = (call.within, call.pc);
            };
            let found = lands(&together, &one.f, pc, is_exit);
            let found = found.map(|(to, waits)| (one.at(to).within, one.at(to).pc, waits));
            assert_eq!(found, want, "fn{func}, pc {pc}");
        }
    }
}

/// Each instruction of the one function that is not added is the one its place
/// names, on registers as far from it as the call's are.
fn says_where_it_is_from(module: &Module, func: u32, one: &Spliced) {
    let functions = functions(module);
    let (_, code) = decode_table(&one.f.instrs).expect("it decodes");
    let end = functions[func as usize].instrs.len() as u32;
    assert_eq!(
        one.own_at(one.f.instrs.len() as u32),
        end,
        "its end is its own"
    );
    let mut firsts = vec![0];
    for call in &one.calls {
        let around = call.placed.within;
        let caller = match around {
            0 => func,
            n => one.calls[n as usize - 1].placed.func,
        };
        let d = decode(&functions[caller as usize].instrs, call.placed.pc).expect("a call");
        // (Whom a `call` calls is said by whoever called the function around it.)
        assert!(matches!(d.op, Op::CALLF | Op::CALL), "{:?}", d.op);
        if d.op == Op::CALLF {
            assert_eq!(
                functions[caller as usize].callees[d.c as usize],
                call.placed.func
            );
        }
        firsts.push(firsts[around as usize] + d.a + 1);
    }
    let mut last = None;
    for d in code.iter().flatten() {
        let at = one.at(d.pc);
        let of = functions[one.function_at(d.pc, func) as usize];
        if !at.added {
            let from = decode(&of.instrs, at.pc).expect("an instruction");
            // (What a function captured that nobody made lies in a register around.)
            let is_around = d.op == Op::MOV && matches!(from.op, Op::GETUP | Op::SETUP);
            assert!(is_around || d.op == from.op, "pc {} is {at:?}: {d:?}", d.pc);
            let is_set = is_around && from.op == Op::SETUP;
            if !is_set && matches!(d.op.info().a, OperandKind::Reg | OperandKind::RegRange) {
                let to = from.a + firsts[at.within as usize];
                let lent = Lent { to, from: d.a };
                let read = one.read(d.pc);
                assert!(d.a == to || read.contains(&lent), "pc {}: {read:?}", d.pc);
            }
        }
        // A function made there is the one its place makes, and captures what
        // that one does where the call has it.
        if d.op == Op::CLOSURE {
            let made = &one.f.children[d.b_u as usize];
            // (Behind a `closure` that makes nothing it has that one's place, up to the call.)
            let (_, theirs) = decode_table(&of.instrs).expect("it decodes");
            let theirs = theirs.iter().flatten().filter(|it| it.pc >= at.pc);
            let mut theirs = theirs.filter(|it| it.op == Op::CLOSURE);
            let theirs = theirs.find(|it| match at.added {
                true => of.children[it.b_u as usize].instrs == made.instrs,
                false => it.pc == at.pc,
            });
            let theirs = &of.children[theirs.expect("its closure").b_u as usize];
            assert_eq!((&made.name, &made.instrs), (&theirs.name, &theirs.instrs));
            for (has, had) in made.upvalues.iter().zip(&theirs.upvalues) {
                let to = u32::from(had.index) + firsts[at.within as usize];
                let from = u32::from(has.index);
                let read = one.read(d.pc);
                let is_lent = read.contains(&Lent { to, from });
                assert!(from == to || is_lent, "pc {}: {read:?}", d.pc);
            }
        }
        if one.is_own(d.pc) {
            // Whoever comes to a call that has questions in front of it is asked first.
            let first = one.of_own(at.pc).expect("its place");
            let is_asked = one.at(first).added && one.at(first).pc == at.pc;
            assert!(first == d.pc || is_asked, "pc {}, and first {first}", d.pc);
            assert!(last < Some(at.pc), "its own are in their order");
            last = Some(at.pc);
            // What gives a variable a cell that needs none is left out. Whoever goes on behind it
            // does that first.
            let goes_on = one.own_at(d.pc);
            let mut before = (goes_on..at.pc).map(|pc| decode(&of.instrs, pc).expect("one word"));
            assert!(
                goes_on <= at.pc && before.all(|d| d.op == Op::CELLNEW),
                "pc {}: {goes_on}",
                d.pc
            );
        }
        // Where one is run and the next one is another function's, the runtime
        // stands at the call that starts there.
        let next = d.pc + d.width;
        if !at.added && code.get(next as usize).is_some_and(Option::is_some) {
            let from = decode(&of.instrs, at.pc).expect("an instruction");
            assert_eq!(one.stands_at(d.pc, next), at.pc + from.width, "pc {}", d.pc);
            assert_eq!(at.next, at.pc + from.width, "pc {}", d.pc);
        }
    }
}

/// `source` prints the same, and ends the same, with the walks of its builtins written in
/// place in each function, one function after the other and all of them at once. How many
/// walks that were.
///
/// The parts of a walk are instructions here: a list that is asked for is one with something
/// in it, and the call itself is made for one with nothing. So the scripts have lists alone.
/// And the bytecode's verifier takes no loop that counts no steps. A walk is none of the
/// bytecode's, so here each of its functions counts some, and none gets a copy of the list.
/// (The scripts of `tests/corpus/walk` have the others.)
fn same_walks(source: &str) -> usize {
    same_walks_of(&module(source), source)
}

/// `one` as bytecode that goes into each of its walks. Machine code asks there whether a register
/// has a list, and the function that is written in the walk. As it stands, a `test` would go to the
/// call behind the walk wherever there is anything, and the walk would never run. Here no way leads
/// to that call: there have to be lists alone, and those functions.
fn goes_into_its_walks(mut one: Spliced) -> Spliced {
    let (_, code) = decode_table(&one.f.instrs).expect("it decodes");
    for d in code.iter().flatten() {
        if let Some(Part::Asks { .. } | Part::Holds { .. }) = one.part(d.pc) {
            assert_eq!((d.op, d.width), (Op::TEST, 1));
            one.f.instrs[d.pc as usize] = Instr::abc(Op::NOP, 0, 0, 0);
        }
    }
    one
}

/// [`same_walks`] of the module that comes of `source`.
fn same_walks_of(module: &Module, source: &str) -> usize {
    let (said, end, _) = run(module);
    let functions = functions(module);
    let bares = Bares::of(&functions, std::iter::empty());
    let mut all = module.clone();
    let first: Vec<u32> = (0..functions.len() as u32).collect();
    let mut now = first.clone();
    let mut count = 0;
    for func in first.clone() {
        let its = bares.handed.keys().filter(|(of, _)| *of == func);
        let chosen: BTreeSet<u32> = its.map(|(_, pc)| *pc).collect();
        let Some(one) = splice(&bares, func, &chosen, &NONE) else {
            assert!(chosen.is_empty(), "fn{func} of {source}");
            continue;
        };
        let one = goes_into_its_walks(one);
        let walks = one.calls.iter().filter(|call| call.walk.is_some());
        count += walks.count();
        let (mut changed, mut numbers) = (module.clone(), first.clone());
        put(&mut changed, &mut numbers, func, &one);
        let (its, stops, _) = run(&changed);
        assert_eq!((&its, &stops), (&said, &end), "fn{func} of {source}");
        put(&mut all, &mut now, func, &one);
    }
    let (its, stops, _) = run(&all);
    assert_eq!((its, stops), (said, end), "{source}");
    count
}

#[test]
fn a_builtin_that_walks_in_place_makes_what_it_makes() {
    let of = |functions: &[&str]| -> usize {
        let call = |f: &&str| {
            format!(
                "  try {{\n    exhale {f}, xs\n  }} ashtray e {{\n    exhale e.message, xs\n  }}\n"
            )
        };
        let calls: Vec<String> = functions.iter().map(call).collect();
        let source = format!(
            "pull one(xs, k) {{\n{}}}\nfor xs in [[], [4], [1, 2, 3], [\"a\", 5, null, [1]], (0..40).map(str)] {{\n  one(xs, 3)\n}}\n",
            calls.concat()
        );
        same_walks(&source)
    };
    // Ways on that return early, one that gives nothing, and an argument that is written.
    let plain = [
        "xs.map(pack(x) { snuff [x] })",
        "xs.map(pack(x) { snuff null })",
        "xs.map(pack(x) { if x == 2 { snuff \"two\" }; snuff x })",
        "xs.map(pack(x) { x = [x, x]; snuff x })",
        "xs.filter(pack(x) { snuff x })",
        "xs.filter(pack(x) { if x == 1 { snuff true }; if x == 3 { snuff false } })",
    ];
    assert_eq!(of(&plain), 6);
    // What it captures, an error in the middle, and one walk behind the other.
    let others = [
        "xs.map(pack(x) { snuff [x, k] })",
        "xs.map(pack(x) { snuff x * k })",
        "xs.filter(pack(x) { snuff x != k }).map(pack(x) { snuff [k, x] })",
    ];
    assert_eq!(of(&others), 4);
    // One with a loop of its own, and one that takes the error that it raises.
    let turns = [
        "xs.map(pack(x) { roll s = 0; for i in 0..3 { s = s + i * k }; snuff [x, s] })",
        "xs.map(pack(x) { try { snuff x + 1 } ashtray e { snuff [k, e.message] } })",
    ];
    assert_eq!(of(&turns), 2);
    // A variable that it shares with the function around, which writes to it between the walks.
    let shared = "pull one(xs) {\n  roll c = 1\n  for i in 0..3 {\n    exhale xs.map(pack(x) { snuff [x, c] })\n    c += 10\n  }\n}\none([1, 2])\none([])\n";
    assert_eq!(same_walks(shared), 1);
}

/// `f(x)` reads R1 before it is written. That's null in every call that a builtin makes,
/// whatever the last one left there.
#[test]
fn a_register_the_function_reads_first_is_null_for_every_item() {
    let source = "exhale [7, 8].map(pack(x) { stick y = x; snuff y })\n";
    let mut module = module(source);
    let f = &mut module.main.children[0];
    f.reg_count = 3;
    f.instrs = vec![
        Instr::abc(Op::STEPS, 0, 1, 0),
        Instr::abc(Op::MOV, 2, 1, 0),
        Instr::abc(Op::MOV, 1, 0, 0),
        Instr::abc(Op::RET, 2, 0, 0),
    ];
    assert_eq!(run(&module).0, "[null, null]\n");
    assert_eq!(same_walks_of(&module, source), 1);
}

/// Between the `closure` and the call registers may be copied, but none to a variable that the
/// function captured: its value has what that was when it was made. No script has such a copy.
#[test]
fn a_variable_that_is_written_behind_the_closure_is_what_it_was() {
    let source =
        "pull one(xs, k, other) {\n  snuff [xs.map(pack(x) { snuff x + k }), k, other]\n}\n\
                  exhale one([2, 3], 7, 50)\n";
    let with = |to: u8, from: u8| {
        let mut module = module(source);
        let one = function_mut(&mut module, 1);
        let (_, code) = decode_table(&one.instrs).expect("it decodes");
        let made = code.iter().flatten().find(|d| d.op == Op::CLOSURE);
        let behind = made.expect("a closure").pc as usize + 1;
        let copy = Instr::abc(Op::MOV, to, from, 0);
        one.instrs.insert(behind, copy);
        module
    };
    // `k` is in R1, and `other` in R2.
    let another = with(2, 1);
    assert_eq!(run(&another).0, "[[9, 10], 7, 7]\n");
    assert_eq!(same_walks_of(&another, source), 1);
    let its = with(1, 2);
    assert_eq!(run(&its).0, "[[9, 10], 50, 50]\n");
    assert_eq!(same_walks_of(&its, source), 0);
}

/// A walk is written with a function that is known: one that is written in the call, or one
/// that a variable has for good.
#[test]
fn a_builtin_walks_with_a_function_that_is_known() {
    let walks = |source: &str| {
        let module = module(source);
        let bares = Bares::of(&functions(&module), std::iter::empty());
        let made = bares.handed.values().map(|of| of.made.is_some());
        made.collect::<Vec<bool>>()
    };
    let f = "pull f(x) {\n  snuff x\n}\n";
    let is = |rest: &str| walks(&format!("{f}stick xs = [1]\n{rest}\n"));
    for f in [
        "x",
        // One with a loop, and one with a `try`.
        "{ for i in 0..3 { x = x + i }; snuff x }",
        "{ try { snuff 1 / x } ashtray e { snuff 0 } }",
    ] {
        let f = format!(
            "exhale xs.map(pack(x) {}{f})",
            if f == "x" { "=> " } else { "" }
        );
        assert_eq!(is(&f), [true], "{f}");
    }
    // One that has a name: here, in a function around, one that is made in a function, and a
    // variable's second one.
    for rest in [
        "exhale xs.map(f)",
        "pull all(xs) {\n  snuff xs.filter(f)\n}\nexhale all(xs)",
        "stick g = pack(x) => [x]\nexhale xs.map(g)",
        "roll g = f\ng = pack(x) => 0\nexhale xs.map(g)",
        "pull all(xs, k) {\n  stick g = pack(x) => [x, k]\n  snuff xs.map(g)\n}\nexhale all(xs, 1)",
    ] {
        assert_eq!(is(rest), [false], "{rest}");
    }
    for rest in [
        // Another method, and one that isn't given a function alone.
        "exhale xs.each(pack(x) => x)",
        "exhale xs.reduce(pack(a, x) => a + x, 0)",
        // Two functions that come to one call.
        "exhale xs.map(xs[0] == 1 and (pack(x) => x) or (pack(x) => 0))",
        // A variable that may have got another one, an argument, and one that a map has.
        "roll g = f\nif xs[0] == 1 { g = pack(x) => 0 }\nexhale xs.map(g)",
        "pull all(xs, g) {\n  snuff xs.map(g)\n}\nexhale all(xs, f)",
        "stick m = {f: f}\nexhale xs.map(m.f)",
        // Functions of two arguments, and of none.
        "exhale xs.map(pack(x, y) => x)",
        "pull g() {\n  snuff 1\n}\nexhale xs.map(g)",
        // One that shares a variable with a function of its own.
        "exhale xs.map(pack(x) { roll y = x; stick g = pack() { y += 1; snuff y }; snuff g() })",
    ] {
        assert_eq!(is(rest), Vec::<bool>::new(), "{rest}");
    }
    // One that is as long as a function may be for that, and a longer one.
    let long = |n: usize| format!("exhale xs.map(pack(x) => x{})", " + x".repeat(n));
    let size = |n: usize| {
        let module = module(&format!("stick xs = [1]\n{}\n", long(n)));
        let bares = Bares::of(&functions(&module), std::iter::empty());
        bares.at(1).expect("it can be in place").size
    };
    let more = HANDED as usize - size(1) as usize;
    assert_eq!(size(1 + more), HANDED);
    assert_eq!(is(&long(1 + more)), [true]);
    assert_eq!(is(&long(2 + more)), Vec::<bool>::new());
}

/// Whoever goes on in front of a call, at the `closure` of a function that nobody makes, copies the other
/// arguments again. What a copy reads that another one puts there first needn't be there: a variable that has
/// a cell in the bytecode is read into a register of the call's, and from there it's copied.
#[test]
fn a_copy_of_a_copy_reads_nothing_from_before() {
    let source = "pull leaves(xs, f, g) {\n  for x in xs { f(x) }\n}\npull work(xs, k) {\n  roll t = k\n  leaves(xs, pack(x) { t += x }, t)\n  snuff t\n}\nexhale work([1, 2], 5)\n";
    let module = module(source);
    let functions = functions(&module);
    let func = functions.iter().position(|f| f.name == "work");
    let func = func.expect("it's there") as u32;
    let one = spliced(&module, func).expect("a call in place");
    let (_, own) = decode_table(&functions[func as usize].instrs).expect("it decodes");
    let (_, code) = decode_table(&one.f.instrs).expect("it decodes");
    let of = |op: Op| own.iter().flatten().filter(move |d| d.op == op);
    let closure = of(Op::CLOSURE).next().expect("the function").pc;
    let call = of(Op::CALLF).next().expect("the call").pc;
    let between: Vec<_> = of(Op::MOV)
        .filter(|d| (closure..call).contains(&d.pc))
        .collect();
    let twice = between
        .iter()
        .find(|d| between.iter().any(|other| other.b_u == d.a));
    let twice = twice.expect("one that another one copies");
    // `t`, and the list: what was there before.
    let mut read: Vec<u32> = between.iter().map(|d| d.b_u).collect();
    read.retain(|r| *r != twice.a);
    let there = code.iter().flatten().filter(|d| {
        let at = one.at(d.pc);
        (at.within, at.pc, at.added) == (0, closure, true)
    });
    let wants: BTreeSet<&[u32]> = there.map(|d| one.wants(d.pc)).collect();
    assert_eq!(wants, BTreeSet::from([&read[..]]));
}

/// Where a walk's own instructions are, nobody can come in from the bytecode, and the runtime
/// is told of the registers that it needs to go on with the walk.
#[test]
fn between_two_calls_of_a_walk_nobody_comes_in() {
    let module =
        module("pull one(xs, k) {\n  snuff xs.map(pack(x) => x + k)\n}\nexhale one([1, 2], 3)\n");
    let functions = functions(&module);
    let bares = Bares::of(&functions, std::iter::empty());
    let (&(func, pc), handed) = bares.handed.iter().next().expect("a walk");
    let one = splice(&bares, func, &BTreeSet::from([pc]), &NONE).expect("in place");
    let (_, code) = decode_table(&one.f.instrs).expect("it decodes");
    let behind = functions[func as usize].reg_count;
    let [list, next, made] = [WALK_LIST, WALK_NEXT, WALK_MADE].map(|r| behind + r);
    let mut inside = 0;
    for d in code.iter().flatten() {
        let at = one.at(d.pc);
        if at.within != 0 && !at.added {
            assert_eq!(one.function_at(d.pc, func), handed.func);
            assert!([list, next, made]
                .iter()
                .all(|r| one.wants(d.pc).contains(r)));
            assert!(!one.is_sealed(d.pc), "pc {}", d.pc);
            inside += 1;
        }
        // Where the list is asked for the bytecode copies it for its call once more.
        if let Some(Part::Asks { .. }) = one.part(d.pc) {
            assert_eq!(one.wants(d.pc), [0]);
        }
        // Nobody goes on where the walk begins, or where it goes to its next item. Where the
        // function returns the bytecode can: it has its `ret` there.
        match one.part(d.pc) {
            Some(Part::Makes { .. } | Part::Next { .. } | Part::Made { .. } | Part::Copied) => {
                assert!(one.is_sealed(d.pc), "pc {}", d.pc);
            }
            Some(
                Part::Asks { .. } | Part::Holds { .. } | Part::Gives { .. } | Part::Ends { .. },
            ) => {
                assert!(!one.is_sealed(d.pc), "pc {}", d.pc);
            }
            None => {}
        }
    }
    assert!(inside > 0);
}

#[test]
fn a_function_with_its_calls_in_place_runs_the_same() {
    let calls = [
        // A list read, a map written, a text built, one call in another.
        "pull at(xs, i) {\n  snuff xs[i]\n}\npull swap(xs, i, j) {\n  stick t = at(xs, i)\n  xs[i] = at(xs, j)\n  xs[j] = t\n}\nroll xs = [5, 3, 9, 1]\nfor i in 0..3 {\n  for j in 0..3 {\n    if at(xs, j) > at(xs, j + 1) {\n      swap(xs, j, j + 1)\n    }\n  }\n}\nexhale xs\n",
        "pull moved(p, by) {\n  p.x = p.x + by\n  p.log.push(\"{p.x}\")\n  snuff p\n}\nroll p = {x: 1, log: []}\nfor i in 0..5 {\n  p = moved(p, i)\n}\nexhale p\n",
        // Ways on that return early, one that gives nothing, and a function
        // that is its own caller.
        "pull sign(x) {\n  if x > 0 {\n    snuff \"+\"\n  } else if x < 0 {\n    snuff \"-\"\n  }\n  snuff \"0\"\n}\npull nothing(x) {\n  if x == 2 {\n    snuff\n  }\n}\npull down(n) {\n  if n == 0 {\n    snuff [0]\n  }\n  stick under = down(n - 1)\n  under.push(n)\n  snuff under\n}\nroll s = \"\"\nfor x in [-1, 0, 2] {\n  s = s + sign(x)\n  exhale nothing(x)\n}\nexhale s, down(6)\n",
        // An error in the middle, caught outside and by nobody.
        "pull at(xs, i) {\n  stick k = i * 2\n  snuff xs[k]\n}\npull tried(xs, i) {\n  try {\n    snuff at(xs, i)\n  } ashtray e {\n    snuff e.message\n  }\n}\nfor i in 0..3 {\n  exhale tried([1, 2, 3], i)\n}\npull all(xs) {\n  roll t = 0\n  for i in 0..9 {\n    t = t + at(xs, i)\n  }\n  snuff t\n}\nexhale all([1, 2, 3, 4])\n",
        // `and`, `or`, `null`, texts that are constants of both, builtins and
        // methods with lists of operands.
        "pull named(m, k) {\n  snuff m[k] or \"none\"\n}\npull both(a, b) {\n  stick x = a and b\n  snuff [x, a == null, \"none\", math.min(3, 2), \"{a}/{b}\"]\n}\nstick m = {a: \"none\", b: null}\nfor k in [\"a\", \"b\", \"c\"] {\n  exhale named(m, k), both(m[k], k), \"none\"\n}\n",
        // An argument the function writes, and one it writes on one way only.
        "pull up(x, by) {\n  x = x + by\n  snuff [x, by]\n}\npull most(xs, k) {\n  if k > 1 {\n    xs = [k]\n  }\n  xs.push(0)\n  snuff xs\n}\nstick held = [7]\nfor i in 0..3 {\n  stick y = i * 10\n  exhale up(y, 1), y\n  exhale most(held, i), held\n}\n",
        // An argument that comes to the call on two ways.
        "pull at(xs, i) {\n  snuff xs[i]\n}\nroll a = null\nstick b = 1\nfor k in 2..4 {\n  exhale at([5, 6, 7, 8], a or b)\n  a = k\n}\n",
    ];
    let mut in_place = Vec::new();
    for source in calls {
        in_place.push(same_in_place(source));
    }
    assert_eq!(in_place, [7, 1, 4, 4, 2, 2, 1]);
}

/// An error in a call in place comes to the `try` around it, with the registers as
/// they are then, and the table of the function's says where that is.
#[test]
fn a_function_with_a_try_runs_the_same_with_its_calls_in_place() {
    let calls = [
        // What the catch finds of its variables, in front of the first call that raises
        // and behind it.
        "pull at(xs, i) {\n  stick k = i * 2\n  snuff xs[k]\n}\nroll t = 0\nfor i in 0..5 {\n  try {\n    t = t + at([1, 2, 3], i)\n    t = t + at([t], i)\n  } ashtray e {\n    exhale i, t, e.message\n  }\n}\nexhale t\n",
        // One in another, with a `finally`, and calls in each part of them. The one in the
        // `finally` is there twice.
        "pull half(x) {\n  if x % 2 == 1 {\n    cough \"odd ${x}\"\n  }\n  snuff x / 2\n}\npull said(x) {\n  snuff \"said ${x}\"\n}\nfor i in 0..6 {\n  try {\n    try {\n      exhale half(i)\n    } finally {\n      exhale said(i)\n    }\n    exhale half(half(i))\n  } ashtray e {\n    exhale said(e.message), half(4)\n  }\n}\n",
        // Ways out of one that raise nothing, and an error that nobody catches.
        "pull known(m, k) {\n  stick v = m[k]\n  if v == null {\n    cough k\n  }\n  snuff v\n}\npull first(m, ks) {\n  for k in ks {\n    try {\n      snuff known(m, k)\n    } ashtray e {\n      if k == \"last\" {\n        break\n      }\n      continue\n    }\n  }\n  snuff known(m, \"none\")\n}\nexhale first({b: 2}, [\"a\", \"b\"])\nexhale first({b: 2}, [\"a\", \"last\", \"b\"])\n",
    ];
    let mut in_place = Vec::new();
    for source in calls {
        in_place.push(same_in_place(source));
    }
    assert_eq!(in_place, [2, 7, 2]);
}

/// A `try` of a function in place takes an error that is raised in it, with what its catch
/// reads where it lies: what the caller lent, too.
#[test]
fn a_function_with_a_try_of_its_own_runs_the_same_in_place() {
    let half = "pull half(x) {\n  if x % 2 == 1 {\n    cough \"odd ${x}\"\n  }\n  snuff x / 2\n}\n";
    let calls = [
        // With an error in every other turn, from the function and out of one it calls.
        "pull at(xs, i) {\n  try {\n    snuff xs[i]\n  } ashtray e {\n    snuff [len(xs), i, e.message]\n  }\n}\npull tried(x) {\n  roll y = x + 1\n  try {\n    y = half(x)\n    y += 1\n  } ashtray e {\n    y = [x, y, e.message]\n  }\n  snuff y\n}\nstick xs = [1, 2]\nfor i in 0..4 {\n  exhale at(xs, i), tried(i)\n}\n",
        // One in the `try` of the caller, and one in another: who is asked first, and who when
        // the catch raises again.
        "pull again(x) {\n  try {\n    snuff half(x)\n  } ashtray e {\n    if x > 2 {\n      cough \"again: ${e.message}\"\n    }\n    snuff 0\n  }\n}\npull both(x) {\n  try {\n    snuff again(x) + half(x + 1)\n  } ashtray e {\n    snuff e.message\n  }\n}\nfor i in 0..6 {\n  try {\n    exhale both(i), again(i)\n  } ashtray e {\n    exhale \"out\", e.message\n  }\n}\n",
        // With a `finally` on every way out, for a value, a `snuff` in there, and an error that
        // comes through it.
        "roll open = 0\npull counted(x) {\n  open += 1\n  try {\n    if x == 4 {\n      snuff [open]\n    }\n    snuff half(x)\n  } finally {\n    open -= 1\n  }\n}\npull own(x) {\n  try {\n    x = half(x)\n  } ashtray {\n    x = 0 - x\n  } finally {\n    if x == 2 {\n      snuff \"own\"\n    }\n    x *= 10\n  }\n  snuff x\n}\nfor i in 0..6 {\n  try {\n    exhale own(i)\n    exhale counted(i), open\n  } ashtray e {\n    exhale e.message, open\n  }\n}\n",
        // Where the VM keeps records for the caller, one with a `try` stays a call.
        "pull tried(x) {\n  try {\n    snuff half(x)\n  } ashtray {\n    snuff 0\n  }\n}\npull kept(x) {\n  try {\n    snuff [tried(x), half(4)]\n  } finally {\n    exhale [x].map(pack(y) => y)\n  }\n}\nfor i in 0..3 {\n  exhale kept(i)\n}\n",
    ];
    let mut in_place = Vec::new();
    for source in calls {
        in_place.push(same_in_place(&format!("{half}{source}")));
    }
    // `counted` of the third one shares a variable with the top level, so it's called through a
    // value, and nobody has seen here which one that is.
    assert_eq!(in_place, [4, 10, 4, 2]);
}

/// And so does one with a loop beside its `try`: the catch runs in the middle of the function's
/// loop and of the caller's, and both go on from there.
#[test]
fn a_function_with_a_loop_and_a_try_runs_the_same_in_place() {
    let calls = [
        // The `try` in the loop, where each turn may raise and the others go on, and the loop
        // in the `try`.
        "pull each_turn(xs) {\n  roll t = 0\n  for x in xs {\n    try {\n      t += x - 1\n    } ashtray e {\n      t += 1000\n    }\n  }\n  snuff t\n}\npull whole(xs) {\n  roll seen = 0\n  try {\n    for x in xs {\n      seen += 10 - x\n    }\n  } ashtray e {\n    snuff [seen, e.message]\n  }\n  snuff seen\n}\nfor i in 0..3 {\n  stick xs = [[1, 2], [3, \"four\", 5], []][i]\n  exhale each_turn(xs), whole(xs)\n}\n",
        // Ways out of the loop through a `finally`, an error among them, and a way back to its
        // beginning out of the catch.
        "pull ways(xs, n) {\n  roll i = 0\n  roll said = 0\n  while i < n {\n    try {\n      if xs[i] == 3 {\n        break\n      }\n      if xs[i] == 7 {\n        snuff [said]\n      }\n      said += xs[i]\n    } finally {\n      said += 1\n    }\n    i += 1\n  }\n  snuff said\n}\npull goes_on(xs, n) {\n  roll i = 0\n  roll t = 0\n  while i < n {\n    try {\n      t += xs[i] - 1\n    } ashtray {\n      i += 2\n      continue\n    }\n    i += 1\n  }\n  snuff [t, i]\n}\nfor i in 0..4 {\n  stick xs = [[1, 2], [1, 3], [2, 7, \"x\"], [1, \"two\", 4]][i]\n  try {\n    exhale goes_on(xs, 3 + i)\n    exhale ways(xs, i + 1)\n  } ashtray e {\n    exhale e.message\n  }\n}\n",
        // A loop in the catch, and a catch that reads what the last whole turn left.
        "pull there(xs, k) {\n  try {\n    snuff xs[k] - 1\n  } ashtray e {\n    roll t = 0\n    for x in xs {\n      t += 1\n    }\n    snuff [t, e.message]\n  }\n}\npull last_whole(xs, k) {\n  roll last = null\n  try {\n    for x in xs {\n      if x == k {\n        cough k\n      }\n      last = [x, last == null]\n    }\n  } ashtray e {\n    snuff last\n  }\n  snuff xs\n}\nfor i in 0..5 {\n  exhale there([5, \"six\"], i), last_whole([1, 2, 3], i)\n}\n",
    ];
    let mut in_place = Vec::new();
    for source in calls {
        in_place.push(same_in_place(source));
    }
    assert_eq!(in_place, [2, 2, 2]);
}

/// One with a `try` is written in place as a whole, and has no short way: an error there would
/// look for the catch, which the short way leaves out.
#[test]
fn a_function_with_a_try_has_no_short_way() {
    let plain = "snuff t(n - 1) + t(n - 1)";
    let tried = format!("try {{\n    {plain}\n  }} ashtray {{\n    snuff 0\n  }}");
    for (rest, has) in [(plain, true), (tried.as_str(), false)] {
        let source =
            format!("pull t(n) {{\n  if n == 0 {{\n    snuff 1\n  }}\n  {rest}\n}}\nexhale t(3)\n");
        let module = module(&source);
        let functions = functions(&module);
        let bares = Bares::of(&functions, std::iter::empty());
        assert!(bares.at(1).is_some(), "{rest}");
        assert_eq!(bares.has_a_short_way(1), has, "{rest}");
    }
}

/// A function that makes functions is written in place where each of them takes
/// what it captures from the registers of the one that makes it.
#[test]
fn a_function_that_makes_functions_runs_the_same_in_place() {
    let calls = [
        // What it captures is a parameter, one the caller still has in a
        // register of its own, and a sum of both.
        "pull adds(by, base) {\n  stick sum = by + base\n  snuff pack(x) => x + sum * by\n}\npull uses(n) {\n  stick f = adds(n, 10)\n  stick g = adds(f(1), n)\n  snuff [f(2), g(3), n]\n}\nfor i in 0..4 {\n  exhale uses(i)\n}\n",
        // Two of one maker, a maker in a maker, and functions of the file
        // declared after them that are called by number.
        "pull inner(x, y) {\n  snuff pack() => [x, y]\n}\npull outer(x) {\n  stick f = inner(x, x + 1)\n  stick g = inner(f, \"t\")\n  snuff {f: f, g: g, h: pack(k) => k * x}\n}\nroll all = []\nfor i in 0..3 {\n  stick m = outer(i)\n  all.push([m.f(), m.g()[1], m.h(3), last(i)])\n}\npull twice(n) {\n  snuff n * 2\n}\npull last(n) {\n  snuff twice(n) + twice(1)\n}\nexhale all\n",
        // One that captures nothing, one of its own caller's, and the list
        // both share.
        "pull zero() {\n  snuff pack() => 0\n}\npull keeps(xs, x) {\n  xs.push(x)\n  snuff pack() => xs.len()\n}\nstick shared = []\nroll t = 0\nfor i in 0..5 {\n  stick at = i\n  stick own = pack() => at * 100\n  stick n = keeps(shared, i)\n  t = t + zero()() + n() + own()\n}\nexhale t, shared\n",
        // A function made where a call in place gives an error a line later.
        "pull makes(xs, i) {\n  stick f = pack() => i\n  snuff [f, xs[i]]\n}\npull uses(i) {\n  stick made = makes([1, 2], i)\n  snuff made[0]() + made[1]\n}\npull tried(i) {\n  try {\n    snuff uses(i)\n  } ashtray e {\n    snuff e.message\n  }\n}\nfor i in 0..3 {\n  exhale tried(i)\n}\n",
    ];
    let mut in_place = Vec::new();
    for source in calls {
        in_place.push(same_in_place(source));
    }
    // Two in `uses`, and it with them in the top level; and so on.
    assert_eq!(in_place, [5, 10, 2, 6]);
    // What the maker itself captured is its own closure's, which a call in
    // place has not: it stays a call, where one that reads the same variable
    // and hands on a value of its own does not.
    let makers = "pull around(a) {\n  pull hands_on(b) {\n    snuff pack(c) => a + b + c\n  }\n  pull adds(b) {\n    stick s = a + b\n    snuff pack(c) => s + c\n  }\n  snuff [hands_on(1), adds(1)]\n}\nstick both = around(4)\nexhale both[0](5), both[1](5)\n";
    let module = module(makers);
    let functions = functions(&module);
    let number = |name: &str| {
        let at = functions.iter().position(|f| f.name == name);
        at.expect("it is there") as u32
    };
    let around = number("around");
    let (_, code) = decode_table(&functions[around as usize].instrs).expect("it decodes");
    let calls = code.iter().flatten().filter(|d| d.op == Op::CALL);
    let seen = calls.map(|d| ((around, d.pc), vec![number("hands_on"), number("adds")]));
    let bares = Bares::of(&functions, seen);
    assert!(bares.at(number("adds")).is_some());
    assert!(bares.at(number("hands_on")).is_none());
    same_in_place(makers);
}

/// `source` runs the same with each call through a value written for the
/// functions `names`, in their order, where every such call goes to the one
/// named `taken`. The VM knows no question in front of a function, so each is
/// answered here: on for that one, and to the next for any other. How many
/// calls through values were written.
fn same_through(source: &str, names: &[&str], taken: &str) -> usize {
    let module = module(source);
    let want = run(&module);
    let functions = functions(&module);
    let number = |name: &str| {
        let at = functions.iter().position(|f| f.name == name);
        at.unwrap_or_else(|| panic!("no function is {name}")) as u32
    };
    let targets: Vec<u32> = names.iter().map(|name| number(name)).collect();
    let through = |func: u32| {
        let (_, code) = decode_table(&functions[func as usize].instrs).expect("it decodes");
        let calls = code.into_iter().flatten().filter(|d| d.op == Op::CALL);
        calls.map(|d| d.pc).collect::<Vec<u32>>()
    };
    let numbered = 0..functions.len() as u32;
    let seen = numbered.clone().flat_map(|func| {
        let calls = through(func).into_iter();
        calls.map(move |pc| (func, pc))
    });
    let seen = seen.map(|place| (place, targets.clone()));
    let bares = Bares::of(&functions, seen);
    let mut count = 0;
    let mut all = module.clone();
    let mut now: Vec<u32> = numbered.clone().collect();
    for func in numbered {
        let mut chosen = calls(functions[func as usize]);
        chosen.extend(through(func));
        let Some(mut one) = splice(&bares, func, &chosen, &NONE) else {
            continue;
        };
        let (_, code) = decode_table(&one.f.instrs).expect("it decodes");
        for d in code.into_iter().flatten() {
            let Some(asked) = one.asks_for(d.pc) else {
                continue;
            };
            assert_eq!(d.op, Op::TEST);
            count += usize::from(asked == targets[0]);
            one.f.instrs[d.pc as usize] = match asked == number(taken) {
                true => Instr::abc(Op::NOP, 0, 0, 0),
                false => Instr::asbx(Op::JMP, 0, d.b_s as i16),
            };
        }
        put(&mut all, &mut now, func, &one);
    }
    assert_eq!(run(&all), want, "{taken} of {names:?} in {source}");
    count
}

#[test]
fn a_call_through_a_value_with_its_functions_in_place_runs_the_same() {
    // What the first function calls in place has loans of its own: the second
    // one's arguments are still the call's. (A map has the function that is handed
    // over, so that nobody knows which it is.)
    let nested = |taken: &str| {
        format!(
            "pull ends(xs) {{\n  snuff [xs[0], xs.len()]\n}}\npull both(a, b) {{\n  snuff [a, b]\n}}\npull one(xs, i) {{\n  snuff ends(both(i, xs.slice(0, 2)))\n}}\npull two(xs, i) {{\n  snuff both(xs.slice(1, 3), ends(xs))\n}}\npull with(f, xs, i) {{\n  snuff f(xs, i)\n}}\nstick of = {{f: {taken}}}\nfor i in 0..3 {{\n  exhale with(of.f, [i, 7, 8, 9], i)\n}}\n"
        )
    };
    for taken in ["one", "two"] {
        let source = nested(taken);
        for names in [["one", "two"], ["two", "one"]] {
            assert_eq!(same_through(&source, &names, taken), 2, "{names:?}");
        }
    }
    // Ways on that return early or give nothing, a register the function reads
    // first, an argument that one of them writes, and an error in the middle.
    let ways = "pull early(x, y) {\n  if x > 1 {\n    snuff y\n  }\n  x = x + 10\n  snuff x\n}\npull none(x, y) {\n  if x == 0 {\n    snuff\n  }\n  roll z = null\n  if y == 3 {\n    z = x\n  }\n  snuff z\n}\npull apart(x, y) {\n  snuff 10 / (x - 2) + y\n}\npull with(f, x, y) {\n  stick a = f(x, y)\n  snuff [a, x, y, f(y, x)]\n}\nstick of = {f: TAKEN}\nfor i in 0..5 {\n  try {\n    exhale with(of.f, i, 3)\n  } ashtray e {\n    exhale e.message\n  }\n}\n";
    for taken in ["early", "none", "apart"] {
        let source = ways.replace("TAKEN", taken);
        let written = same_through(&source, &["early", "none", "apart"], taken);
        // And with it in the top level's `try`.
        assert_eq!(written, 4, "both calls of `with`, for {taken}");
    }
}

/// The runtime makes a frame of every call around the one that machine code makes, and it finds the
/// function of a call through a value in the register that the call has it in. So the function stays
/// there wherever something in it calls another: its own instructions do, or the function that a
/// builtin's walk in it has in place does, however deep that lies.
#[test]
fn a_call_through_a_value_has_its_function_where_a_frame_of_it_is_made() {
    let later =
        "pull later(v) {\n  LONG\n  snuff v\n}\n".replace("LONG", &"v = v + 1\n".repeat(90));
    for (walks, has_calls) in [
        ("xs.map(pack(x) => later(x))", true),
        ("xs.filter(pack(x) => later(x) > 9)", true),
        ("xs.map(pack(x) => [x].map(pack(y) => later(y)))", true),
        ("xs.map(pack(x) => x * 2)", false),
        ("later(xs[0])", true),
        ("xs[0]", false),
    ] {
        let source = format!(
            "{later}pull goes(xs) {{\n  snuff {walks}\n}}\npull with(f, xs) {{\n  snuff f(xs)\n}}\nstick of = {{f: goes}}\nexhale with(of.f, [7, 8])\n"
        );
        let module = module(&source);
        let functions = functions(&module);
        let number = |name: &str| functions.iter().position(|f| f.name == name).expect(name) as u32;
        let (goes, with) = (number("goes"), number("with"));
        let (_, code) = decode_table(&functions[with as usize].instrs).expect("it decodes");
        let mut calls = code.into_iter().flatten().filter(|d| d.op == Op::CALL);
        let call = calls.next().expect("a call through a value");
        let bares = Bares::of(&functions, [((with, call.pc), vec![goes])].into_iter());
        let one =
            splice(&bares, with, &BTreeSet::from([call.pc]), &NONE).expect("it goes in place");
        let around: BTreeSet<u32> = one
            .instructions()
            .filter(|(_, at)| at.within != 0)
            .flat_map(|(pc, _)| one.functions_around(pc))
            .collect();
        let want: BTreeSet<u32> = has_calls.then_some(call.a).into_iter().collect();
        assert_eq!(around, want, "{walks}");
        // It's written there: nobody is lent it from elsewhere.
        assert!(
            !has_calls || lent(&one).iter().all(|(to, _)| *to != call.a),
            "{walks}"
        );
    }
}

/// The functions a place is compiled for take what the call hands over and give
/// one value back, as a call in place does.
#[test]
fn a_call_through_a_value_is_of_functions_it_can_be_a_call_of() {
    let function = |arity: u16| BcFunction {
        reg_count: 4,
        arity,
        instrs: vec![Instr::abc(Op::RET, 0, 0, 0)],
        ..empty()
    };
    let targets = |handed: u8, more: u8| {
        let main = BcFunction {
            reg_count: 8,
            instrs: vec![
                Instr::abx(Op::CLOSURE, 0, 0),
                Instr::abc(Op::CALL, 0, handed, more),
                Instr::abc(Op::RET, 0, 0, 0),
            ],
            ..empty()
        };
        let functions = [main, function(1), function(2)];
        let seen = [((0, 1), vec![1, 2])].into_iter();
        let functions: Vec<&BcFunction> = functions.iter().collect();
        Bares::of(&functions, seen).targets(0, 1).to_vec()
    };
    assert_eq!(targets(1, 0), [1]);
    assert_eq!(targets(2, 0), [2]);
    assert_eq!(targets(3, 0), Vec::<u32>::new());
    assert_eq!(targets(1, 1), Vec::<u32>::new(), "it gives two registers");
}

/// The functions of one place count together against what a function may grow
/// by.
#[test]
fn the_functions_of_a_place_add_up() {
    let long = |name: &str| {
        let sums = "  t = t + x\n".repeat(36);
        format!("pull {name}(x) {{\n  roll t = x\n{sums}  snuff t\n}}\n")
    };
    let names = ["a", "b", "c", "d"];
    let functions: String = names.iter().map(|name| long(name)).collect();
    let source = format!(
        "{functions}pull with(f, x) {{\n  stick one = f(x)\n  stick two = f(one)\n  snuff two\n}}\nexhale with(a, 1), with(d, 2)\n"
    );
    let module = module(&source);
    let all = super::super::body::functions(&module);
    let number = |name: &str| {
        all.iter()
            .position(|f| f.name == name)
            .expect("it is there") as u32
    };
    let caller = number("with");
    let (_, code) = decode_table(&all[caller as usize].instrs).expect("it decodes");
    let through = code.iter().flatten().filter(|d| d.op == Op::CALL);
    let places: BTreeSet<u32> = through.map(|d| d.pc).collect();
    assert_eq!(places.len(), 2);
    let targets = names.map(number).to_vec();
    let seen = places.iter().map(|pc| ((caller, *pc), targets.clone()));
    let bares = Bares::of(&all, seen);
    let size = bares.at(targets[0]).expect("one that can be in place").size;
    let one = splice(&bares, caller, &places, &NONE).expect("calls in place");
    let fit = (SUM / size) as usize;
    assert!((4..8).contains(&fit), "{size} instructions each");
    assert_eq!(one.calls.len(), fit, "of eight");
}

/// With no profile, what a function in place calls through a value goes in as well where every
/// run comes to that call, up to [`NESTED`] instructions. A function has [`TOLD`] at most where
/// no loop calls it. A profile counted the calls that it says, so none of this holds with one.
#[test]
fn what_a_function_in_place_calls_goes_in_where_every_run_makes_the_call() {
    let sums = |n: usize| "  t = t + x\n".repeat(n);
    let (long, too_long) = (sums(6), sums(9));
    let source = format!(
        "pull work(x) {{\n  snuff x + 1\n}}\npull long(x) {{\n  roll t = x\n{long}  snuff t\n}}\n\
         pull too_long(x) {{\n  roll t = x\n{too_long}  snuff t\n}}\n\
         pull twice(f, x) {{\n  stick a = f(x)\n  if x > 5 {{\n    snuff f(a)\n  }}\n  snuff a\n}}\n\
         pull half(f, x) {{\n  if x > 3 {{\n    snuff twice(f, x)\n  }}\n  snuff 0\n}}\n\
         pull after(f, x) {{\n  roll y = x\n  if x > 3 {{\n    y = twice(f, x)\n  }}\n  snuff f(y)\n}}\n\
         pull seven(f, x) {{\n  snuff f(f(f(f(f(f(f(x)))))))\n}}\n\
         pull with(g, f, x) {{\n  roll r = 0\n  for i in 0..2 {{\n    r = g(f, x)\n  }}\n  snuff r\n}}\n\
         exhale with(twice, work, 9), with(half, work, 9), with(after, work, 9), with(seven, long, 1)\n"
    );
    let module = module(&source);
    let all = functions(&module);
    let number = |name: &str| {
        let at = all.iter().position(|f| f.name == name);
        at.expect("it is there") as u32
    };
    let through = |func: u32| -> BTreeSet<u32> {
        let (_, code) = decode_table(&all[func as usize].instrs).expect("it decodes");
        let calls = code.iter().flatten().filter(|d| d.op == Op::CALL);
        calls.map(|d| d.pc).collect()
    };
    let caller = number("with");
    // `with` calls `outer`, and that one and whatever else is in there call `inner`.
    let placed = |outer: &str, inner: &str, is_counted: bool| -> Vec<&str> {
        let callers = [
            (caller, outer),
            (number("twice"), inner),
            (number("after"), inner),
            (number("seven"), inner),
        ];
        let seen = callers.into_iter().flat_map(|(func, callee)| {
            let calls = through(func).into_iter();
            calls.map(move |pc| ((func, pc), vec![number(callee)]))
        });
        let bares = Bares::of(&all, seen);
        let bares = if is_counted { bares } else { bares.uncounted() };
        let one = splice(&bares, caller, &through(caller), &NONE).expect("calls in place");
        let calls = one.calls.iter();
        calls
            .map(|call| all[call.placed.func as usize].name.as_str())
            .collect()
    };
    assert_eq!(placed("twice", "work", true), ["twice", "work", "work"]);
    assert_eq!(placed("twice", "work", false), ["twice", "work"]);
    // Every run of `twice` calls `work`, and half of those of `half` call `twice`.
    let seen = ["half", "twice", "work", "work"];
    assert_eq!(placed("half", "work", true), seen);
    assert_eq!(placed("half", "work", false), seen[..2]);
    // What comes behind that is every run's again.
    let after = placed("after", "work", false);
    assert_eq!(after, ["after", "twice", "work"]);
    let known = ["long", "too_long"].map(|name| ((caller, 0), vec![number(name)]));
    let bares = known.map(|seen| Bares::of(&all, [seen].into_iter()));
    let size = |n: usize, name: &str| bares[n].at(number(name)).expect("one in place").size;
    let (long, too_long) = (size(0, "long"), size(1, "too_long"));
    assert!(long <= TOLD && TOLD < too_long, "{long} and {too_long}");
    let fit = (NESTED / long) as usize;
    assert!((3..7).contains(&fit), "{long} instructions");
    assert_eq!(placed("seven", "long", true).len(), 1 + 7);
    assert_eq!(placed("seven", "long", false).len(), 1 + fit);
    assert_eq!(placed("seven", "too_long", true).len(), 1 + 7);
    assert_eq!(placed("seven", "too_long", false), ["seven"]);
}

/// The program says whom a call through a value reaches where no run was recorded, if the
/// function has [`REPEATED`] instructions at most and a loop calls it. Where one was, a call that
/// has no record never came, and nothing goes in place there. One that has a record was counted,
/// and a function of any length goes in that fits.
#[test]
fn the_program_speaks_for_a_call_only_where_no_profile_does() {
    use cig_native::profile::{Bucket, Function, Profile, Seen, Site};
    for (lines, is_small) in [(1, true), (12, false)] {
        let work = "  n += x\n".repeat(lines);
        let source =
            format!("roll n = 0\npull f(x) {{\n{work}}}\nfor i in 0..9 {{\n  f(i)\n}}\nexhale n\n");
        let module = module(&source);
        let all = functions(&module);
        let (_, code) = decode_table(&all[0].instrs).expect("it decodes");
        let calls = code.iter().flatten().filter(|d| d.op == Op::CALL);
        let calls: Vec<u32> = calls.map(|d| d.pc).collect();
        assert_eq!(calls.len(), 1);
        let came = Site {
            pc: calls[0],
            seen: Seen::Call {
                callees: vec![1],
                more: false,
            },
        };
        let of = |sites: Vec<Site>| Profile {
            functions: vec![Function {
                sites,
                ..Function::new(0, Bucket::Reached)
            }],
            ..Profile::new([0; 32], 0, 0, 0)
        };
        let own = [
            (None, is_small),
            (Some(vec![]), false),
            (Some(vec![came]), true),
        ];
        for (sites, goes_in) in own {
            let said = format!("{lines} lines, a profile: {sites:?}");
            let (profile, is_seen) = (sites.clone().map(of), sites.is_some());
            let records = crate::guess::Records::of(profile.as_ref());
            let bares = crate::body::bares(&all, &records, all.reach(), is_seen);
            assert_eq!(bares.targets(0, calls[0]) == [1], goes_in, "{said}");
        }
    }
}

/// With no profile a function that is longer than [`TOLD`] goes in place of a call that a loop of
/// the function around makes, and not of one that every run of that makes once.
#[test]
fn a_loop_has_larger_functions_in_place_than_a_run_through() {
    let work = "  n += x\n".repeat(7);
    let source = format!(
        "roll n = 0\npull f(x) {{\n{work}}}\nf(1)\nfor i in 0..9 {{\n  f(i)\n}}\nf(2)\nexhale n\n"
    );
    let module = module(&source);
    let all = functions(&module);
    let (_, code) = decode_table(&all[0].instrs).expect("it decodes");
    let calls = code.iter().flatten().filter(|d| d.op == Op::CALL);
    let calls: Vec<u32> = calls.map(|d| d.pc).collect();
    let records = crate::guess::Records::of(None);
    let bares = crate::body::bares(&all, &records, all.reach(), false);
    let size = bares.at(1).expect("a bare one").size;
    assert!((TOLD + 1..=REPEATED).contains(&size), "{size} instructions");
    let goes_in: Vec<bool> = calls
        .iter()
        .map(|pc| bares.targets(0, *pc) == [1])
        .collect();
    assert_eq!(goes_in, [false, true, false]);
}

/// How long a function is goes by the machine code it makes, and a builtin's call makes as much
/// as [`ASKED`] plain instructions, if it's the runtime that does it. So a function with a few of
/// them is a call where one with as many sums goes in place, and as many `math.abs(n)`, which
/// machine code does by itself.
#[test]
fn a_builtin_counts_for_as_much_code_as_it_makes() {
    let lines = [
        ("  n += 1\n", true),
        ("  n = math.abs(n)\n", true),
        ("  n = len(x)\n", true),
        ("  n = x.contains(\"a\")\n", false),
    ];
    for (line, goes_in) in lines {
        let work = line.repeat(5);
        let source = format!(
            "roll n = 0\npull f(x) {{\n{work}}}\nfor i in 0..9 {{\n  f(\"b\")\n}}\nexhale n\n"
        );
        let module = module(&source);
        let all = functions(&module);
        let (_, code) = decode_table(&all[0].instrs).expect("it decodes");
        let calls = code.iter().flatten().filter(|d| d.op == Op::CALL);
        let calls: Vec<u32> = calls.map(|d| d.pc).collect();
        assert_eq!(calls.len(), 1);
        let records = crate::guess::Records::of(None);
        let bares = crate::body::bares(&all, &records, all.reach(), false);
        assert_eq!(bares.targets(0, calls[0]) == [1], goes_in, "{line}");
        let size = bares.at(1).expect("a bare one").size;
        assert_eq!(size > 5 * ASKED, !goes_in, "{line}: {size}");
    }
}

/// Which variable each captured one is, by the function whose register it is:
/// through a function in between, too.
#[test]
fn a_variable_is_followed_to_the_function_it_is_of() {
    let source = "pull outer(a, b) {\n  roll x = a\n  roll y = b\n  stick near = pack() {\n    x = x + 1\n    snuff x\n  }\n  stick around = pack() {\n    stick deep = pack() {\n      y = y + 1\n      x = x + y\n      snuff x\n    }\n    snuff [deep(), y]\n  }\n  snuff [near, around]\n}\nexhale outer(1, 2)[1]()\n";
    let module = module(source);
    let of = variables(&module.main);
    let all = super::super::body::functions(&module);
    assert_eq!(of.len(), all.len());
    let captured: Vec<&Vec<(u32, u32)>> = of.iter().filter(|of| !of.is_empty()).collect();
    let [near, around, deep] = &captured[..] else {
        panic!("three closures: {of:?}");
    };
    let outer = all.iter().position(|f| f.name == "outer").expect("outer") as u32;
    assert!(near
        .iter()
        .chain(*around)
        .chain(*deep)
        .all(|(f, _)| *f == outer));
    let (x, both) = (near[0], BTreeSet::from_iter(around.iter().copied()));
    assert!(both.contains(&x) && both.len() == 2, "{both:?}");
    assert_eq!(BTreeSet::from_iter(deep.iter().copied()), both);
}

#[test]
fn a_register_the_function_reads_first_is_null_at_every_call() {
    // `f(x)`: R1 is read before it is written: null in a call, whatever the
    // last one left there.
    let f = BcFunction {
        name: "f".into(),
        kind: FuncKind::Pull,
        reg_count: 3,
        arity: 1,
        instrs: vec![
            Instr::abc(Op::MOV, 2, 1, 0),
            Instr::abc(Op::MOV, 1, 0, 0),
            Instr::abc(Op::RET, 2, 0, 0),
        ],
        ..empty()
    };
    // Two calls, one after the other, with one row of registers.
    let main = BcFunction {
        reg_count: 8,
        instrs: vec![
            Instr::asbx(Op::LOADINT, 3, 7),
            Instr::abc(Op::CALLF, 2, 1, 0),
            Instr::abc(Op::EXHALE, 2, 1, 0),
            Instr::asbx(Op::LOADINT, 3, 8),
            Instr::abc(Op::CALLF, 2, 1, 0),
            Instr::abc(Op::EXHALE, 2, 1, 0),
            Instr::abc(Op::RET, 2, 0, 0),
        ],
        callees: vec![1],
        children: vec![f],
        ..empty()
    };
    let module = Module {
        source_name: String::new(),
        main,
    };
    let want = run(&module);
    assert_eq!(want.0, "null\nnull\n");
    let one = spliced(&module, 0).expect("two calls in place");
    let (_, code) = decode_table(&one.f.instrs).expect("it decodes");
    let nulls: Vec<(u32, At)> = code
        .iter()
        .flatten()
        .filter(|d| d.op == Op::LOADNULL)
        .map(|d| (d.a, one.at(d.pc)))
        .collect();
    let at = |pc| At {
        within: 0,
        pc,
        next: pc + 1,
        added: true,
    };
    // In front of each call it has not begun.
    assert_eq!(nulls, [(4, at(1)), (4, at(4))]);
    let mut changed = module.clone();
    changed.main = BcFunction {
        children: module.main.children.clone(),
        ..one.f
    };
    assert_eq!(run(&changed), want);
}

/// The arguments `one` has lent, wherever they are read or due.
fn lent(one: &Spliced) -> Vec<(u32, u32)> {
    let everywhere = one.read.values().chain(one.due.values()).flatten();
    let lent: BTreeSet<(u32, u32)> = everywhere.map(|lent| (lent.to, lent.from)).collect();
    lent.into_iter().collect()
}

/// `f(x) { t = 7; snuff x + t }`, with `t` in its last register.
fn seven_more() -> BcFunction {
    BcFunction {
        name: "f".into(),
        reg_count: 4,
        arity: 1,
        instrs: vec![
            Instr::asbx(Op::LOADINT, 3, 7),
            Instr::abc(Op::ADD, 1, 0, 3),
            Instr::abc(Op::RET, 1, 0, 0),
        ],
        ..empty()
    }
}

/// An argument is read where the caller has it for as long as that holds what
/// the call would have. The lowering writes no call of the last four kinds,
/// and a module may: but for a function through a value, which the last is, too.
#[test]
fn an_argument_is_lent_while_the_caller_keeps_its_value() {
    // `R1 = 5`, then `R3 = f(R4)`: its registers are `R4` to `R7`.
    let is_five = Instr::asbx(Op::LOADINT, 1, 5);
    let copied = Instr::abc(Op::MOV, 4, 1, 0);
    let written = Instr::asbx(Op::LOADINT, 1, 9);
    let read = Instr::abc(Op::MOV, 2, 4, 0);
    let celled = Instr::abc(Op::CELLNEW, 1, 0, 0);
    let above = [Instr::asbx(Op::LOADINT, 7, 5), Instr::abc(Op::MOV, 4, 7, 0)];
    for (ahead, is_lent, says) in [
        (vec![is_five, copied], vec![(4, 1)], "12 5 null"),
        (vec![is_five, copied, written], vec![], "12 9 null"),
        (vec![is_five, copied, read], vec![], "12 5 5"),
        (above.to_vec(), vec![], "12 null null"),
        (vec![is_five, celled, copied], vec![], "12 5 null"),
    ] {
        let mut instrs = ahead;
        instrs.extend([
            Instr::abc(Op::CALLF, 3, 1, 0),
            Instr::abc(Op::EXHALE, 3, 1, 0),
            Instr::abc(Op::EXHALE, 1, 2, 0),
            Instr::abc(Op::RET, 3, 0, 0),
        ]);
        let main = BcFunction {
            reg_count: 8,
            instrs,
            callees: vec![1],
            children: vec![seven_more()],
            ..empty()
        };
        let module = Module {
            source_name: String::new(),
            main,
        };
        let want = run(&module);
        assert_eq!(
            want.0.split_whitespace().collect::<Vec<_>>().join(" "),
            says
        );
        let one = spliced(&module, 0).expect("a call in place");
        assert_eq!(lent(&one), is_lent, "{says}");
        let mut changed = module.clone();
        changed.main = BcFunction {
            children: module.main.children.clone(),
            ..one.f
        };
        assert_eq!(run(&changed), want);
    }
}

/// An error comes in behind the copy of an argument, and there the register has something
/// else. The lowering writes no such `try`, and a module may.
#[test]
fn an_argument_is_not_lent_over_the_beginning_of_a_catch() {
    // `R3 = f(R4)`, where `R4` is 5 or, behind the error, still 8.
    let main = BcFunction {
        reg_count: 8,
        instrs: vec![
            Instr::asbx(Op::LOADINT, 1, 5),
            Instr::asbx(Op::LOADINT, 4, 8),
            Instr::abc(Op::TRY_ENTER, 0, 0, 0),
            Instr::abc(Op::SUB, 2, 1, 0), // `5 - null`
            Instr::abc(Op::MOV, 4, 1, 0),
            Instr::abc(Op::TRY_LEAVE, 0, 0, 0),
            Instr::abc(Op::CALLF, 3, 1, 0), // the catch
            Instr::abc(Op::EXHALE, 3, 1, 0),
            Instr::abc(Op::RET, 3, 0, 0),
        ],
        handlers: vec![HandlerEntry {
            pc_start: 3,
            pc_end: 5,
            handler_pc: 6,
            catch_reg: 2,
            finally_pc: RESERVED_U32,
        }],
        callees: vec![1],
        children: vec![seven_more()],
        ..empty()
    };
    let module = Module {
        source_name: String::new(),
        main,
    };
    let want = run(&module);
    assert_eq!(want.0.trim(), "15");
    let one = spliced(&module, 0).expect("a call in place");
    assert_eq!(lent(&one), []);
    let mut changed = module.clone();
    changed.main = BcFunction {
        children: module.main.children.clone(),
        ..one.f
    };
    assert_eq!(run(&changed), want);
}

/// A `try` may reach to its function's last instruction, with the catch in front of it. The
/// lowering writes no such one, and a module may.
#[test]
fn a_try_that_ends_with_its_function_ends_with_it_in_place() {
    let raises = BcFunction {
        name: "raises".into(),
        reg_count: 4,
        arity: 1,
        instrs: vec![
            Instr::asbx(Op::JMP, 0, 2),
            Instr::asbx(Op::LOADINT, 3, 7), // the catch
            Instr::abc(Op::RET, 3, 0, 0),
            Instr::abc(Op::TRY_ENTER, 0, 0, 0),
            Instr::abc(Op::THROW, 0, 0, 0),
        ],
        handlers: vec![HandlerEntry {
            pc_start: 4,
            pc_end: 5,
            handler_pc: 1,
            catch_reg: 2,
            finally_pc: RESERVED_U32,
        }],
        ..empty()
    };
    let main = BcFunction {
        reg_count: 8,
        instrs: vec![
            Instr::asbx(Op::LOADINT, 2, 5),
            Instr::abc(Op::CALLF, 1, 1, 0),
            Instr::abc(Op::EXHALE, 1, 1, 0),
            Instr::abc(Op::RET, 1, 0, 0),
        ],
        callees: vec![1],
        children: vec![raises],
        ..empty()
    };
    let module = Module {
        source_name: String::new(),
        main,
    };
    let want = run(&module);
    assert_eq!(want.0.trim(), "7");
    let one = spliced(&module, 0).expect("a call in place");
    let mut changed = module.clone();
    changed.main = BcFunction {
        children: module.main.children.clone(),
        ..one.f
    };
    assert_eq!(run(&changed), want);
}

/// A call ends the cells of its caller from its first argument on, and one in place ends
/// none. The lowering writes no call that has one to end, and a module may.
#[test]
fn a_call_that_ends_a_cell_is_not_in_place() {
    for (celled, is_placed) in [(2, true), (3, true), (4, false), (7, false)] {
        let main = BcFunction {
            reg_count: 8,
            instrs: vec![
                Instr::abc(Op::CELLNEW, celled, 0, 0),
                Instr::asbx(Op::LOADINT, 4, 8),
                Instr::abc(Op::CALLF, 3, 1, 0),
                Instr::abc(Op::RET, 3, 0, 0),
            ],
            callees: vec![1],
            children: vec![seven_more()],
            ..empty()
        };
        let module = Module {
            source_name: String::new(),
            main,
        };
        assert_eq!(spliced(&module, 0).is_some(), is_placed, "R{celled}");
    }
}

/// A range names its registers by the first one: none of them can be read
/// somewhere else.
#[test]
fn an_argument_in_a_range_of_registers_is_not_lendable() {
    let of = |work: Instr| {
        let f = BcFunction {
            reg_count: 4,
            arity: 2,
            instrs: vec![work, Instr::abc(Op::RET, 3, 0, 0)],
            ..empty()
        };
        let (_, code) = decode_table(&f.instrs).expect("it decodes");
        [0, 1].map(|p| is_lendable(&f, &code, p))
    };
    assert_eq!(of(Instr::abc(Op::ADD, 3, 0, 1)), [true, true]);
    assert_eq!(of(Instr::abc(Op::EXHALE, 0, 2, 0)), [false, false]);
    assert_eq!(of(Instr::abc(Op::EXHALE, 1, 1, 0)), [true, false]);
    assert_eq!(of(Instr::abc(Op::MOV, 1, 0, 0)), [true, false], "written");
}

/// A function with nothing in it.
fn empty() -> BcFunction {
    BcFunction {
        name: String::new(),
        kind: FuncKind::Pull,
        reg_count: 0,
        arity: 0,
        requires_burn: false,
        upvalues: Vec::new(),
        constants: Vec::new(),
        callees: Vec::new(),
        lists: Vec::new(),
        children: Vec::new(),
        regions: Vec::new(),
        handlers: Vec::new(),
        instrs: Vec::new(),
        span_base: SpanBase::default(),
        lines: Vec::new(),
        region_rows: Vec::new(),
    }
}

#[test]
fn numbers_that_a_word_does_not_hold_take_two() {
    // Three hundred names in front of the call put its registers past what a
    // byte holds, and as many constants the callee's.
    let mut source = String::from(
        "pull f(a, b) {\n  roll m = {k: a}\n  m.k = m.k + b\n  if m.k < 3 {\n    snuff \"low\"\n  }\n  snuff [m.k, \"high\", b == 1000]\n}\npull g(n) {\n",
    );
    for i in 0..300 {
        source.push_str(&format!("  roll v{i} = n + {i}.5\n"));
    }
    source.push_str("  roll out = []\n  for i in 0..4 {\n    if i != 2 {\n      out.push(f(i, v299 - v298))\n    }\n  }\n");
    source.push_str("  snuff [out, v0, v150, v299]\n}\nexhale g(1)\n");
    assert_eq!(same_in_place(&source), 1, "`g` has a loop");
    let module = module(&source);
    let g = functions(&module).len() as u32 - 1;
    let one = spliced(&module, g).expect("a call in place");
    let (_, code) = decode_table(&one.f.instrs).expect("it decodes");
    let wide = |d: &&DecodedInstr| d.wide && one.at(d.pc).within != 0;
    assert!(code.iter().flatten().filter(wide).count() > 5);
}

#[test]
fn an_items_words_say_what_it_is() {
    let jumps = [0, 1, -1, 127, 128, -128, -129, 32767, -32768, 32768, -40000];
    for op in [
        Op::MOV,
        Op::LOADK,
        Op::LOADINT,
        Op::LTJ,
        Op::JMP,
        Op::GETFIELD,
    ] {
        for number in [0u32, 1, 255, 256, 0x1234, 0xFFFF, 0x1_0000] {
            for reach in jumps {
                let fmt = op.info().fmt;
                let b = match fmt {
                    Fmt::AsBx => number.wrapping_neg(),
                    _ => number,
                };
                let to = (op == Op::LTJ || op == Op::JMP).then_some((0, 0));
                let item = Item {
                    at: At {
                        within: 0,
                        pc: 0,
                        next: 1,
                        added: false,
                    },
                    op,
                    a: number,
                    b,
                    c: number,
                    to,
                    dropped: false,
                };
                let narrow = item.is_narrow(reach);
                let mut words = Vec::new();
                let holds = item.write(reach, !narrow, &mut words).is_some();
                let half = number <= 0xFFFF;
                let far = to.is_none() || fmt != Fmt::ABC || i16::try_from(reach).is_ok();
                assert_eq!(holds, half && far, "{op:?} {number} {reach}");
                if !holds {
                    continue;
                }
                let d = decode(&words, 0).expect("it decodes");
                assert_eq!((d.op, d.a, d.wide), (op, number, !narrow));
                assert_eq!(words.len(), 2 - usize::from(narrow));
                match (fmt, to) {
                    (Fmt::ABC, None) => assert_eq!((d.b_u, d.c), (number, number)),
                    (Fmt::ABC, Some(_)) => assert_eq!((d.b_u, d.c_s), (number, reach)),
                    (Fmt::ABx, _) => assert_eq!(d.b_u, number),
                    (Fmt::AsBx, None) => assert_eq!(d.b_s, b as i32),
                    (Fmt::AsBx, Some(_)) => assert_eq!(d.b_s, reach),
                }
            }
        }
    }
}

#[test]
fn a_function_goes_in_so_often_and_so_deep_and_no_further() {
    // A chain of five, each calling the next.
    let chain = "pull a(x) {\n  snuff [x]\n}\npull b(x) {\n  snuff [a(x)]\n}\npull c(x) {\n  snuff [b(x)]\n}\npull d(x) {\n  snuff [c(x)]\n}\nexhale d(1)\n";
    assert!(same_in_place(chain) > 6);
    let one = spliced(&module(chain), 0).expect("calls in place");
    let within: Vec<u32> = one.calls.iter().map(|call| call.placed.within).collect();
    assert_eq!(within, [0, 1, 2], "three, one in another; `a` is called");
    // One that calls itself: once, beside its first call.
    let itself = "pull tree(n) {\n  if n == 0 {\n    snuff null\n  }\n  snuff {l: tree(n - 1), r: tree(n - 1)}\n}\nexhale tree(4)\n";
    same_in_place(itself);
    let module_of_it = module(itself);
    let within = |func: u32| {
        let one = spliced(&module_of_it, func).expect("calls in place");
        let within = one.calls.iter().map(|call| call.placed.within);
        within.collect::<Vec<_>>()
    };
    assert_eq!(within(0), [0], "`tree` in the top level, and none in that");
    let short = "two calls of it, and its short way at the two calls in each";
    assert_eq!(within(1), [0, 1, 1, 0, 4, 4], "{short}");
    // Eighty calls of a function of some ten: the sum ends it.
    let body = "  t = t + f(t, 1)\n".repeat(80);
    let many = format!("pull f(a, b) {{\n  stick l = [a, b]\n  snuff l[0] + l[1]\n}}\nroll t = 0\n{body}exhale t\n");
    same_in_place(&many);
    let many = module(&many);
    let one = spliced(&many, 0).expect("calls in place");
    let bares = functions(&many);
    let size = Bares::of(&bares, std::iter::empty())
        .at(1)
        .expect("`f` can be")
        .size;
    assert_eq!(one.calls.len() as u32, SUM / size, "each of {size}");
}

#[test]
fn what_holds_more_than_registers_is_a_call() {
    let f = |body: &str| format!("pull f(x) {{\n{body}}}\nexhale f(3)\n");
    let control = f("  snuff [x]\n");
    assert_eq!(same_in_place(&control), 1);
    for body in [
        // A `finally` with a function in it isn't written out: the VM keeps a record.
        "  try {\n    snuff [x]\n  } finally {\n    exhale [x].map(pack(y) => y)\n  }\n",
        "  roll n = x\n  stick g = pack() => n\n  n = n + 1\n  snuff g()\n",
        "  burn {\n    snuff [x]\n  }\n",
    ] {
        let source = f(body);
        assert!(spliced(&module(&source), 0).is_none(), "{body}");
    }
    // Forty instructions and no more.
    let long = f(&format!(
        "  roll t = [x]\n{}  snuff t\n",
        "  t.push(1)\n".repeat(20)
    ));
    assert!(spliced(&module(&long), 0).is_none());
    // And a caller that has a burn open. One that shares a variable ends no cell of its own
    // with the call.
    let source = |caller: &str| format!("pull f(x) {{\n  snuff [x]\n}}\n{caller}");
    let burns = source("burn {\n  exhale f(1)\n}\n");
    assert!(spliced(&module(&burns), 0).is_none());
    let shares = "roll n = 0\nstick see = pack() => n\nn = 1\nexhale see(), f(n), n\n";
    assert_eq!(same_in_place(&source(shares)), 1);
}

/// One with a loop goes in place if it calls nobody and is short. What another one with a loop
/// calls goes in place there.
#[test]
fn a_function_with_a_loop_goes_in_place_if_it_calls_nobody() {
    let made = "pull made(n) {\n  roll t = []\n  for i in 0..n {\n    if i == 2 {\n      continue\n    }\n    t = t + [i]\n  }\n  snuff t\n}\n";
    let turns = format!("{made}for k in 1..5 {{\n  exhale made(k), made(k + 1)\n}}\n");
    assert_eq!(same_in_place(&turns), 2);
    // It has no way back, and is a loop all the same.
    let once = "pull f(x) {\n  while true {\n    snuff [x]\n  }\n}\nexhale f(3), f([])\n";
    assert_eq!(same_in_place(once), 2);
    let rows = "pull rows(n) {\n  roll t = []\n  for i in 0..n {\n    t = t + [made(i)]\n  }\n  snuff t\n}\nexhale rows(4)\n";
    let rows = format!("{made}{rows}");
    assert_eq!(same_in_place(&rows), 1, "`made` in `rows`");
    assert!(spliced(&module(&rows), 0).is_none(), "`rows` stays a call");
    // Not a long one: without its loop it goes in.
    let long = |head: &str, foot: &str| {
        let body = "    t = t + [x, x]\n".repeat(20);
        format!("pull f(x) {{\n  roll t = []\n  {head} {{\n{body}  }}{foot}\n  snuff t\n}}\nexhale f(3)\n")
    };
    let in_place = [long("for i in 0..x", ""), long("if x > 1", "")].map(|source| {
        let module = module(&source);
        let size = Bares::of(&functions(&module), std::iter::empty())
            .at(1)
            .expect("one that can be in place")
            .size;
        assert!((TURNING + 1..=MOST).contains(&size), "{size}");
        spliced(&module, 0).is_some()
    });
    assert_eq!(in_place, [false, true]);
    // Those with a loop have a sum of their own, and leave the others theirs.
    let many = format!(
        "{made}pull plain(x) {{\n  snuff [x]\n}}\n{}exhale plain(1)\n",
        "exhale made(1)\n".repeat(30)
    );
    same_in_place(&many);
    let many = module(&many);
    let one = spliced(&many, 0).expect("calls in place");
    let size = Bares::of(&functions(&many), std::iter::empty())
        .at(1)
        .expect("`made` can be")
        .size;
    let of = |func: u32| {
        one.calls
            .iter()
            .filter(|call| call.placed.func == func)
            .count() as u32
    };
    assert_eq!((of(1), of(2)), (LOOPS / size, 1), "each of {size}");
}

/// Walks that a script writes itself, and a function that has no loop.
const ITS_OWN: &str = "pull fold(xs, f) {\n  roll t = 0\n  for x in xs { t = f(t, x) }\n  snuff t\n}\npull of(o, f) {\n  snuff fold(o.items, f)\n}\npull first(xs, f) {\n  for x in xs { if f(x) { snuff x } }\n  snuff null\n}\npull both(xs, f, g) {\n  roll t = []\n  for x in xs { t = t + [f(g(x))] }\n  snuff t\n}\npull pairs(xs, f) {\n  roll t = 0\n  for x in xs { for y in xs { t += f(x, y) } }\n  snuff t\n}\npull twice(f, x) { snuff f(f(x)) }\n";

/// A function with a loop that calls whom it's handed goes in place where it's known who that is, and
/// that one goes in with it. Nobody asks which function it is.
#[test]
fn a_walk_of_the_scripts_own_goes_in_place_with_its_function() {
    let calls = [
        ("exhale fold([1, 2, 3], pack(t, x) => t * 2 + x)", 2),
        ("exhale fold([], pack(t, x) => t * 2 + x)", 2),
        // Handed on.
        ("exhale of({items: [4, 5]}, pack(t, x) => t * 2 + x)", 3),
        (
            "exhale first([1, 2, 3, 4], pack(x) => x > 2), first([1], pack(x) => x > 2)",
            4,
        ),
        (
            "exhale both([1, 2], pack(x) => x + 1, pack(x) => x * 10)",
            3,
        ),
        ("exhale pairs([1, 2, 3], pack(x, y) => x * y)", 2),
        ("exhale twice(pack(x) => [x], 5)", 3),
        // By a variable that has one function on every way.
        (
            "stick f = pack(t, x) => t + x\nfor i in 0..3 { exhale fold([i, i], f) }",
            2,
        ),
        // An error in it, and one of the walk.
        ("exhale fold([1, 2, \"x\"], pack(t, x) => t + x)", 2),
        ("exhale fold(3, pack(t, x) => t + x)", 2),
        // One in the function that another is handed.
        (
            "exhale fold([[1, 2], [3]], pack(t, xs) => t + fold(xs, pack(t, x) => t * 10 + x))",
            4,
        ),
    ];
    for (call, many) in calls {
        let source = format!("{ITS_OWN}{call}\n");
        assert_eq!(same_in_place(&source), many, "{call}");
        let one = spliced(&module(&source), 0).expect("calls in place");
        assert!(one.asks.is_empty(), "{call}");
        assert_eq!(one.captured(), [], "{call}");
    }
}

/// How many functions a call in place of function `func` of `source` is handed that aren't made.
fn unmade(source: &str, func: u32) -> usize {
    let module = module(source);
    let functions = functions(&module);
    let Some(one) = spliced(&module, func) else {
        return 0;
    };
    let is_made_there = |(_, row): &&(u32, Placed)| {
        let of = match row.within {
            0 => func,
            n => one.calls[n as usize - 1].placed.func,
        };
        let d = decode(&functions[of as usize].instrs, row.pc);
        d.expect("an instruction").op == Op::CLOSURE
    };
    one.late.iter().filter(is_made_there).count()
}

/// A function that is made for such a call alone isn't made. What it captured it finds in the
/// registers of the function around, and what it changes there that one sees.
#[test]
fn a_function_that_is_made_for_a_walk_isnt_made() {
    let calls = [
        // It reads a variable and an argument, and writes to one.
        ("pull sums(xs, by) {\n  roll t = 0\n  stick from = 5\n  fold(xs, pack(a, x) { t += x * by + from\n    snuff a })\n  snuff t\n}\nexhale sums([1, 2, 3], 10), sums([], 1)\n", 1),
        // Handed on, and two at once.
        ("pull sums(o, by) {\n  roll n = 0\n  stick t = of(o, pack(t, x) { n += 1\n    snuff t + x * by })\n  snuff [t, n]\n}\nexhale sums({items: [1, 2, 3]}, 10)\n", 1),
        ("pull two(xs, k) {\n  roll n = 0\n  stick t = both(xs, pack(x) { n += x\n    snuff x + k }, pack(x) => x * k)\n  snuff [t, n]\n}\nexhale two([1, 2, 3], 10)\n", 2),
        // An error in it, which the function around catches and finds its variables as they are.
        ("pull until(xs) {\n  roll n = 0\n  try { fold(xs, pack(t, x) { n += 1\n    snuff 6 / x }) } ashtray e { snuff [n, e.message] }\n  snuff n\n}\nexhale until([1, 0, 2]), until([1, 2])\n", 1),
    ];
    for (source, many) in calls {
        let source = format!("{ITS_OWN}{source}");
        assert!(same_in_place(&source) > many, "{source}");
        let module = module(&source);
        let functions = functions(&module);
        let is_it = |f: &&BcFunction| ["sums", "two", "until"].contains(&f.name.as_str());
        let func = functions.iter().position(is_it);
        let func = func.expect("one of these") as u32;
        assert_eq!(unmade(&source, func), many, "{source}");
        let one = spliced(&module, func).expect("calls in place");
        // Each has rows behind those of all calls: its `closure`, and the `mov`s that hand it on, or
        // that have it called.
        let rows = one.rows();
        assert_eq!(
            rows.len(),
            one.calls.len() + one.late.len() + one.alone.len()
        );
        for ((call, late), row) in one.late.iter().zip(&rows[one.calls.len()..]) {
            let within = Placed::LATE | call;
            assert_eq!(*row, Placed { within, ..*late });
        }
        let mut made = 0;
        for (call, late) in &one.late {
            let its = one.calls[*call as usize - 1].placed;
            assert_eq!(late.within, its.within, "{source}");
            let caller = match late.within {
                0 => func,
                n => one.calls[n as usize - 1].placed.func,
            };
            let d = decode(&functions[caller as usize].instrs, late.pc).expect("decodes");
            match d.op {
                Op::CLOSURE => {
                    let child = &functions[caller as usize].children[d.b_u as usize];
                    assert_eq!(child.name, functions[late.func as usize].name);
                    made += 1;
                }
                op => assert_eq!(op, Op::MOV, "{source}"),
            }
        }
        assert_eq!(made, many, "{source}");
        // Nobody makes one, and whoever goes on in front of the call goes on where it's made.
        let (_, code) = decode_table(&one.f.instrs).expect("it decodes");
        assert!(
            !code.iter().flatten().any(|d| d.op == Op::CLOSURE),
            "{source}"
        );
    }
}

/// A builtin's walk has a function in place, and that one has a walk with a function that nobody makes. The
/// registers that have it lie behind all of the function's own, and say nothing of those. (The list may be
/// copied in front of such a walk, in a loop that counts no steps, so the bytecode's verifier takes none of
/// these. `walk/a-walk-in-the-function-of-a-map` runs them.)
#[test]
fn a_walk_in_a_builtins_walk_is_none_of_the_functions_own() {
    for (body, many) in [
        ("rows.map(pack(row) { snuff fold(row, pack(t, x) => t + x) })", 1),
        ("rows.filter(pack(row) { snuff fold(row, pack(t, x) => t + x) > k })", 1),
        // Two in one function, and two such walks.
        ("rows.map(pack(row) { snuff fold(row, pack(t, x) => t + x) * fold(row, pack(t, x) => t * 2 + x) })", 2),
        ("[rows.map(pack(row) { snuff fold(row, pack(t, x) => t + x) }), rows.map(pack(row) { snuff fold(row, pack(t, x) => x) })]", 2),
    ] {
        let source = format!("{ITS_OWN}pull sums(rows, k) {{\n  snuff {body}\n}}\nexhale sums([[1, 2], [3], []], 2)\n");
        let module = module(&source);
        let functions = functions(&module);
        let func = functions.iter().position(|f| f.name == "sums");
        let func = func.expect("it's there") as u32;
        let bares = Bares::of(&functions, std::iter::empty());
        let chosen = bares.walks(func).map(|(pc, _)| pc).collect();
        let one = splice(&bares, func, &chosen, &NONE).expect("a walk in place");
        // Each is the function's one, and the walk of the script's own in it, which has one that nobody makes.
        let late: BTreeSet<Place> = one.late.iter().map(|(_, row)| (row.within, row.pc)).collect();
        assert!(late.len() >= 2 * many && one.calls.len() > 2 * many, "{source}");
        assert_eq!(one.lacks(), None, "{source}");
    }
}

/// Every place where the bytecode may go on is looked at when a body is made. A row too few, one too
/// many, or one of another function is found there, and not by a run that comes by.
#[test]
fn rows_that_miss_a_function_or_name_one_too_many_are_found() {
    let sources = [
        // One that `fold` calls.
        "pull work(xs, by) {\n  roll t = 0\n  fold(xs, pack(a, x) { t += x * by })\n  snuff t\n}\nexhale work([1, 2, 3], 10)\n",
        // Handed on, and a walk in front that has another.
        "pull work(o, by) {\n  roll n = fold(o.items, pack(t, x) => t + x)\n  stick t = of(o, pack(t, x) { n += 1\n    snuff t + x * by })\n  snuff [t, n]\n}\nexhale work({items: [1, 2, 3]}, 10)\n",
        // Two at once, and a loop around.
        "pull work(xs, k) {\n  roll n = 0\n  for i in 0..k {\n    both(xs, pack(x) { n += x\n      snuff x + k }, pack(x) => x * i)\n  }\n  snuff n\n}\nexhale work([1, 2, 3], 3)\n",
        "pull work(xs, k) {\n  roll n = 0\n  stick t = pairs(xs, pack(x, y) { n += 1\n    snuff x * y + k })\n  snuff [n, t]\n}\nexhale work([1, 2, 3], 3)\n",
    ];
    let mut looked = 0;
    for source in sources {
        let module = module(&format!("{ITS_OWN}{source}"));
        let functions = functions(&module);
        let func = functions.iter().position(|f| f.name == "work");
        let func = func.expect("it's there") as u32;
        let bares = Bares::of(&functions, std::iter::empty());
        let mut one = spliced(&module, func).expect("calls in place");
        let instr = |one: &Spliced, n: usize| {
            let row = one.late[n].1;
            let of = match row.within {
                0 => func,
                n => one.calls[n as usize - 1].placed.func,
            };
            decode(&functions[of as usize].instrs, row.pc).expect("it decodes")
        };
        let its = 0..one.late.len();
        let made: Vec<usize> = its.filter(|n| instr(&one, *n).op == Op::CLOSURE).collect();
        let place = |one: &Spliced, n: usize| (one.late[n].1.within, one.late[n].1.pc);
        let left_out: BTreeSet<Place> = made.iter().map(|n| place(&one, *n)).collect();
        assert!(!made.is_empty() && made.len() < one.late.len(), "{source}");
        assert_eq!(one.finds_what_nobody_made(&bares, &left_out), Ok(()));
        for n in 0..one.late.len() {
            let row = one.late.remove(n);
            let why = one.finds_what_nobody_made(&bares, &left_out);
            let why = why.expect_err("a row too few");
            assert!(why.contains("and the rows say none"), "{why}");
            one.late.insert(n, row);
            looked += 1;
        }
        for n in made {
            one.late[n].1.func += 1;
            let why = one.finds_what_nobody_made(&bares, &left_out);
            assert!(why.is_err(), "another function");
            one.late[n].1.func -= 1;
            // This one is made, and whatever lies there is no function of the rows.
            let mut fewer = left_out.clone();
            fewer.remove(&place(&one, n));
            let why = one.finds_what_nobody_made(&bares, &fewer);
            let why = why.expect_err("a row too many");
            let is_it = why.contains("has none") || why.contains("has no cell");
            assert!(is_it, "{why}");
        }
    }
    assert!(looked > 10, "{looked}");
}

/// How many variables of the function `name` of `source` have a cell in the bytecode and none with its
/// calls in place, and how many still have one there. With `of_lists` nothing but a list has a `map`.
fn cells(source: &str, name: &str, of_lists: bool) -> (usize, usize) {
    let module = module(source);
    let functions = functions(&module);
    let func = functions.iter().position(|f| f.name == name);
    let func = func.expect("it's there") as u32;
    let bares = Bares::of(&functions, std::iter::empty()).whose_walks(|_| of_lists);
    let f = functions[func as usize];
    let (_, own) = decode_table(&f.instrs).expect("it decodes");
    let calls = own.iter().flatten();
    let calls = calls.filter(|d| matches!(d.op, Op::CALLF | Op::CALLM));
    let calls = calls.map(|d| d.pc).collect();
    let one = splice(&bares, func, &calls, &BTreeSet::new()).expect("calls in place");
    // A row names the `cellnew` of each.
    let rows = one.rows();
    for (r, pc) in &one.alone {
        let d = decode(&f.instrs, *pc).expect("an instruction");
        assert_eq!((d.op, d.a), (Op::CELLNEW, *r), "{source}");
        let (within, pc) = (Placed::LATE, *pc);
        assert!(rows.contains(&Placed { within, pc, func }), "{source}");
    }
    let (_, code) = decode_table(&one.f.instrs).expect("it decodes");
    let left = code.iter().flatten().filter(|d| d.op == Op::CELLNEW);
    let left: BTreeSet<u32> = left.map(|d| d.a).collect();
    assert!(left.iter().all(|r| !one.alone.contains_key(r)), "{source}");
    // Whoever makes a function over such a variable is the bytecode.
    for d in code.iter().flatten().filter(|d| d.op == Op::CLOSURE) {
        let its = one.f.children[d.b_u as usize].upvalues.iter();
        let mut its = its.map(|up| u32::from(up.index));
        let is_shared = its.any(|r| one.alone.contains_key(&r));
        assert_eq!(one.shares_one(d.pc), is_shared, "{source}");
    }
    (one.alone.len(), left.len())
}

/// In the bytecode a variable has a cell if a function that captures it may see it change. It needs
/// none where each such function is in place and nobody makes a value of it.
#[test]
fn a_variable_that_nobody_shares_has_no_cell() {
    const EACH: &str = "pull each(xs, f) {\n  for x in xs { f(x) }\n}\n";
    let each = [
        ("roll t = 0\n  each(xs, pack(x) { t += x })\n  snuff t", (1, 0)),
        // Two variables, and two functions that share one of them.
        ("roll t = 0\n  roll n = 0\n  each(xs, pack(x) { t += x })\n  each(xs, pack(x) { n += t })\n  snuff [t, n]", (2, 0)),
        // An argument, and a variable that each turn has anew.
        ("roll all = []\n  for i in 0..3 {\n    roll t = i\n    each(xs, pack(x) { t += x })\n    all.push(t)\n  }\n  snuff all", (1, 0)),
        ("each([1], pack(x) { xs = [xs, x] })\n  snuff xs", (1, 0)),
        // Somebody else has it too, which is made.
        ("roll t = 0\n  stick f = pack() => t\n  each(xs, pack(x) { t += x })\n  snuff [t, f()]", (0, 1)),
        ("roll t = 0\n  roll n = 0\n  stick f = pack() => n\n  each(xs, pack(x) {\n    t += x\n    n += 1\n  })\n  snuff [t, f()]", (1, 1)),
        // The function around catches an error, and finds what was there by then.
        ("roll t = 0\n  try {\n    each(xs, pack(x) {\n      t += 1\n      if x > 1 { cough \"no\" }\n    })\n  } ashtray e { t = [t, e.message] }\n  snuff t", (1, 0)),
    ];
    for (body, is) in each {
        let source =
            format!("{EACH}pull sums(xs) {{\n  {body}\n}}\nexhale sums([1, 2, 3]), sums([])\n");
        assert!(same_in_place(&source) > 1, "{source}");
        assert_eq!(cells(&source, "sums", false), is, "{source}");
    }
    // A builtin's walk has the call itself behind it, and with that the function. Where nothing but a
    // list has such a method that's an error, and the bytecode's.
    let source = "pull sums(xs) {\n  roll n = 0\n  stick ys = xs.map(pack(x) {\n    n += x\n    snuff n\n  })\n  snuff [n, ys]\n}\nexhale sums([1, 2, 3])\n";
    assert_eq!(cells(source, "sums", false), (0, 1));
    assert_eq!(cells(source, "sums", true), (1, 0));
}

/// Where somebody may want the value it's made: a walk that does something else with it as well,
/// one that isn't in place, and a function that has a name.
#[test]
fn a_function_that_somebody_may_want_is_made() {
    let calls = [
        "pull back(xs, f) {\n  for x in xs { f(x) }\n  snuff f\n}\nexhale back([1], pack(x) => x)(5)\n",
        "pull same(xs, f) {\n  roll n = 0\n  for x in xs { if f(x) == 1 and f == f { n += 1 } }\n  snuff n\n}\nexhale same([1, 2], pack(x) => x)\n",
        "pull keeps(xs, f) {\n  roll of = null\n  for x in xs { f(x)\n    of = {f: f} }\n  snuff of.f(7)\n}\nexhale keeps([1, 2], pack(x) => x)\n",
        "pull caught(xs, f) {\n  roll all = []\n  for x in xs { f(x)\n    all.push(pack() => f(x)) }\n  snuff all[0]()\n}\nexhale caught([1, 2], pack(x) => x)\n",
        "stick f = pack(t, x) => t + x\nexhale fold([1, 2], f)\n",
    ];
    for call in calls {
        let source = format!("{ITS_OWN}{call}");
        same_in_place(&source);
        assert_eq!(unmade(&source, 0), 0, "{call}");
    }
    // Of two that one call is handed the one is made that somebody wants. The other one isn't, but
    // where it stands in front: whoever goes on with the bytecode in between would begin at it again,
    // and so would the interpreter, where it's the one to make the second.
    let walks = "pull odd(xs, f, g) {\n  roll t = 0\n  for x in xs { t += f(g(x)) }\n  snuff [t, g]\n}\npull even(xs, f, g) {\n  roll t = 0\n  for x in xs { t += f(g(x)) }\n  snuff [t, f]\n}\n";
    for (walk, isnt) in [("odd", 0), ("even", 1)] {
        let source = format!("{walks}pull sums(xs, k) {{\n  stick both = {walk}(xs, pack(x) => x + k, pack(x) => x * k)\n  snuff [both[0], both[1](7)]\n}}\nexhale sums([1, 2, 3], 10), sums([], 2)\n");
        assert!(same_in_place(&source) >= 3, "{source}");
        let module = module(&source);
        let functions = functions(&module);
        let func = functions.iter().position(|f| f.name == "sums");
        let func = func.expect("there") as u32;
        assert_eq!(unmade(&source, func), isnt, "{source}");
        let one = spliced(&module, func).expect("calls in place");
        let (_, code) = decode_table(&one.f.instrs).expect("it decodes");
        let made = code.iter().flatten().filter(|d| d.op == Op::CLOSURE);
        assert_eq!(made.count(), 2 - isnt, "{source}");
    }
    // One that can't go in place: a function in it captures what it has captured itself.
    let source = format!("{ITS_OWN}pull sums(xs, k) {{\n  snuff twice(pack(x) {{ snuff fold(xs, pack(t, y) => t + y * k) + x }}, 4)\n}}\nexhale sums([1, 2], 3)\n");
    assert!(same_in_place(&source) > 0, "`twice` is");
    let whole = module(&source);
    let func = functions(&whole).iter().position(|f| f.name == "sums");
    assert_eq!(unmade(&source, func.expect("there") as u32), 0);
    // One that is too long to go in place is called, and then it's made for that.
    let long = "    n += x * x\n".repeat(40);
    let source = format!("{ITS_OWN}pull sums(xs) {{\n  roll n = 0\n  fold(xs, pack(t, x) {{\n{long}    snuff t\n  }})\n  snuff n\n}}\nexhale sums([1, 2])\n");
    same_in_place(&source);
    let module = module(&source);
    let func = functions(&module).iter().position(|f| f.name == "sums");
    assert_eq!(unmade(&source, func.expect("there") as u32), 0);
}

/// From behind the `closure` of a function that nobody makes here up to the call the bytecode has made
/// it, and the variables that it shares are in its cells. The VM that would come in there does so in
/// front of the `closure`.
#[test]
fn nobody_comes_in_where_the_bytecode_has_made_a_function() {
    // The instructions of `sums` where nobody comes in, in their order.
    let shut = |source: &str, of_lists: bool| {
        let module = module(source);
        let functions = functions(&module);
        let func = functions.iter().position(|f| f.name == "sums");
        let func = func.expect("it's there") as u32;
        let bares = Bares::of(&functions, std::iter::empty()).whose_walks(|_| of_lists);
        let (_, code) = decode_table(&functions[func as usize].instrs).expect("it decodes");
        let calls = code.iter().flatten();
        let calls = calls.filter(|d| matches!(d.op, Op::CALLF | Op::CALLM));
        let calls = calls.map(|d| d.pc).collect();
        let one = splice(&bares, func, &calls, &BTreeSet::new()).expect("calls in place");
        let all = code.iter().flatten();
        let all = all.filter(|d| one.way_in(d.pc) != d.pc).map(|d| {
            let begins = one.way_in(d.pc);
            let first = code[begins as usize].expect("an instruction");
            assert!(first.op == Op::CLOSURE && begins < d.pc, "{source}");
            // (Of several it's the first. At another one the bytecode has made that.)
            assert_eq!(one.way_in(begins), begins, "{source}");
            d.op
        });
        all.collect::<Vec<Op>>()
    };
    let beside = "pull beside(f, xs, g) {\n  for x in xs {\n    f(x)\n    g(x)\n  }\n}\n";
    for (body, is) in [
        (
            "roll t = 0\n  fold(xs, pack(s, x) {\n    t += x\n    snuff s\n  })\n  snuff t",
            vec![Op::MOV, Op::CALLF],
        ),
        (
            "roll t = fold(xs, pack(s, x) => s + x)\n  t += 1\n  snuff t",
            vec![Op::MOV, Op::CALLF],
        ),
        // Two of them: the first is where it begins.
        (
            "roll t = 0\n  beside(pack(x) { t += x }, xs, pack(x) { t += 1 })\n  snuff t",
            vec![Op::CLOSURE, Op::MOV, Op::CALLF],
        ),
        // One that is made, and shares nothing.
        ("stick f = pack(s, x) => s + x\n  snuff fold(xs, f)", vec![]),
    ] {
        let source =
            format!("{ITS_OWN}{beside}pull sums(xs) {{\n  {body}\n}}\nexhale sums([1, 2])\n");
        assert!(same_in_place(&source) > 1, "{source}");
        assert_eq!(shut(&source, false), is, "{source}");
    }
    // A list's own walk, over a variable that has no cell for it.
    let source = "pull sums(xs) {\n  roll n = 0\n  xs.map(pack(x) {\n    n += x\n    snuff n\n  })\n  snuff n\n}\nexhale sums([1, 2, 3])\n";
    assert_eq!(shut(source, true), [Op::MOV, Op::CALLM]);
    assert_eq!(shut(source, false), []);
}

/// Nobody asks which function it is that everybody knows, so nothing would read the register that it's
/// lent from. The bytecode does, in front of each call of it.
#[test]
fn a_function_that_is_known_is_copied_for_each_call_of_it() {
    let source =
        "pull twice(g, xs) {\n  snuff g(xs) + g(xs)\n}\nexhale twice(pack(l) => l.len(), [1, 2])\n";
    assert_eq!(same_in_place(source), 3);
    assert_eq!(unmade(source, 0), 0, "the list is made in between");
    let one = spliced(&module(source), 0).expect("calls in place");
    let (_, code) = decode_table(&one.f.instrs).expect("it decodes");
    let mut made = code.iter().flatten().filter(|d| d.op == Op::CLOSURE);
    let of = made.rfind(|_| true).expect("it's made").a;
    let copied = code.iter().flatten();
    let copied = copied.filter(|d| d.op == Op::MOV && d.b_u == of);
    assert_eq!(copied.count(), 2);
}

/// Where it isn't known which function that is, or it's not the only one that is called, the walk
/// stays a call.
#[test]
fn a_walk_whose_function_nobody_knows_stays_a_call() {
    let calls = [
        // One of two, and one that somebody else may have changed.
        "roll f = pack(t, x) => t + x\nif args.len() > 5 { f = pack(t, x) => t * x }\nexhale fold([1, 2], f)\n",
        "roll f = pack(t, x) => t + x\npull another() { f = pack(t, x) => t * x }\nanother()\nexhale fold([1, 2], f)\n",
        // A builtin, and no function at all.
        "exhale first([1, 2], int)\n",
        "try { exhale first([1, 2], null) } ashtray e { exhale e.message }\n",
        // Another number of arguments than it takes.
        "try { exhale fold([1, 2], pack(x) => x) } ashtray e { exhale e.message }\n",
        // The walk calls somebody else as well, or a method of a map.
        "pull more(xs, f, o) {\n  for x in xs { f(x)\n    o.g(x) }\n}\nmore([1], pack(x) => x, {g: pack(x) => x})\n",
        "pull unknown(xs, f, g) {\n  for x in xs { f(x)\n    g(x) }\n}\nroll g = pack(x) => x\nif args.len() > 5 { g = pack(x) => 1 }\nunknown([1], pack(x) => x, g)\n",
        // It has another function by then.
        "pull or_another(xs, f) {\n  if xs.len() > 1 { f = pack(x) => 7 }\n  roll t = 0\n  for x in xs { t += f(x) }\n  snuff t\n}\nexhale or_another([1, 2], pack(x) => x)\n",
    ];
    for call in calls {
        let source = format!("{ITS_OWN}{call}");
        assert_eq!(same_in_place(&source), 0, "{call}");
    }
    // One without a loop goes in place all the same, and calls a function there that takes another
    // number of arguments.
    let source = format!("{ITS_OWN}try {{ exhale twice(pack(x, y) => [x, y], 5) }} ashtray e {{ exhale e.message }}\n");
    assert_eq!(same_in_place(&source), 1);
    // One with a loop that calls others would stay a call in there: so does the walk.
    let source = format!("{ITS_OWN}exhale fold([1, 2], pack(t, x) {{\n  for y in [1, 2] {{ t += twice(pack(z) => z + y, x) }}\n  snuff t\n}})\n");
    same_in_place(&source);
    assert!(spliced(&module(&source), 0).is_none());
}

/// The function of a variable is known where every way to the call gives it that one, and there are
/// ways that stand nowhere in the code: an error leads into a catch from the middle of its `try`, and
/// a `finally` that is one block for all goes on behind whoever came into it.
#[test]
fn a_variables_function_is_known_if_every_way_gives_it_that_one() {
    let ways = [
        ("n += 1", true),
        ("f = g", true),
        ("f = g\nf = pack(t, x) => x", true),
        ("if n > 1 { f = g }", false),
        ("for i in 0..2 { f = g }", false),
        // The error comes in front of the new one, or behind it.
        ("try {\n  raised(n)\n  f = g\n} ashtray e { }", false),
        ("try {\n  f = g\n  raised(n)\n} ashtray e { }", false),
        ("f = g\ntry { raised(n) } ashtray e { }", true),
        ("try { raised(n) } ashtray e { n = 5 }", true),
        ("try { raised(n) } ashtray e { f = g }", false),
        ("try { raised(n) } ashtray e { }\nf = g", true),
        // These are written out, once for the error and once for whoever comes with none.
        (
            "try {\n  try {\n    raised(n)\n    f = g\n  } finally { n = 5 }\n} ashtray e { }",
            false,
        ),
        (
            "try {\n  try { raised(n) } finally { f = g }\n} ashtray e { }",
            false,
        ),
        (
            "try {\n  try { raised(n) } finally { n = 5 }\n} ashtray e { }",
            true,
        ),
        // A function is written in this one, so it's one block. The `break` leads through it, and
        // every way that stands in the code gives the variable `g`.
        (
            "f = g\nwhile true {\n  try { if n >= 0 { break } } finally {\n    f = h\n    [1].map(pack(x) => x)\n  }\n  cough \"never\"\n}",
            false,
        ),
    ];
    for (way, is_known) in ways {
        for n in [0, 2] {
            let before = "pull raised(n) {\n  if n > 1 { cough \"no\" }\n  snuff n\n}\nstick g = pack(t, x) => t * x\nstick h = pack(t, x) => [t, x]\nroll f = pack(t, x) => t + x\n";
            let source =
                format!("{ITS_OWN}{before}roll n = {n}\n{way}\nexhale fold([3, 4], f), n\n");
            let module = module(&source);
            let functions = functions(&module);
            let bares = Bares::of(&functions, std::iter::empty());
            let known = bares.given.range((0, 0)..(1, 0)).count();
            assert_eq!(known == 1, is_known, "{way}");
            // Whoever is called there, it's the one that the bytecode calls.
            same_in_place(&source);
        }
    }
    // The catch has its error in a register that a function was in before.
    let source = format!("{ITS_OWN}pull work(n) {{\n  stick g = pack(t, x) => t * x\n  fold([1], g)\n  try {{\n    if n > 1 {{ cough \"no\" }}\n  }} ashtray e {{\n    try {{ fold([1], e) }} ashtray why {{ exhale why.message }}\n  }}\n}}\nwork(0)\nwork(2)\n");
    let module = module(&source);
    let functions = functions(&module);
    let work = functions.iter().position(|f| f.name == "work");
    let f = functions[work.expect("it's there")];
    let (_, code) = decode_table(&f.instrs).expect("it decodes");
    let made = code.iter().flatten().find(|d| d.op == Op::CLOSURE);
    let caught = f
        .handlers
        .iter()
        .any(|h| Some(h.catch_reg) == made.map(|d| d.a));
    assert!(caught, "the register is the same one");
    let bares = Bares::of(&functions, std::iter::empty());
    assert_eq!(bares.given.len(), 1);
    same_in_place(&source);
}

#[test]
fn a_call_that_is_not_chosen_stays_one() {
    let source = "pull f(x) {\n  snuff [x]\n}\npull g(x) {\n  snuff [f(x)]\n}\nexhale f(1), g(2)\n";
    let module = module(source);
    let functions = functions(&module);
    let bares = Bares::of(&functions, std::iter::empty());
    let chosen = calls(functions[0]);
    assert_eq!(chosen.len(), 2);
    let second = BTreeSet::from([*chosen.last().expect("two calls")]);
    let one = splice(&bares, 0, &second, &NONE).expect("one call in place");
    // `g`, and the `f` in it: what is inside goes in with it.
    let rows: Vec<Placed> = one.calls.iter().map(|call| call.placed).collect();
    assert_eq!(rows.len(), 2);
    assert_eq!((rows[0].within, rows[1].within), (0, 1));
    assert!(second.contains(&rows[0].pc));
    let left = calls(&one.f);
    assert_eq!(left.len(), 1, "the first is a call still");
    assert!(splice(&bares, 0, &NONE, &NONE).is_none());
    let constants = |f: &BcFunction| {
        f.constants
            .iter()
            .filter(|k| matches!(k, Constant::Str(_)))
            .count()
    };
    assert_eq!(constants(&one.f), constants(functions[0]));
}

/// How many short ways a module has where its functions call themselves, which runs the same
/// with them.
fn short_ways(source: &str) -> usize {
    same_in_place(source);
    let module = module(source);
    let all = (0..functions(&module).len() as u32).filter_map(|func| spliced(&module, func));
    let calls: Vec<Call> = all.flat_map(|one| one.calls).collect();
    calls.iter().filter(|call| call.is_short).count()
}

/// Where a function calls itself, a question stands in front of each call that isn't in place
/// whether its arguments take the short way, and that way is there. Whatever the function does
/// in front of its test it does once, and a step counts once.
#[test]
fn a_call_of_itself_has_the_functions_short_way_in_front_of_it() {
    // The discs of a tower: the first level is in place, and its two calls have the short way.
    let towers = "stick o = {moves: 0}\npull moves(o) { o.moves += 1 }\n\
        pull discs(o, n, from, to) {\n  if n == 1 {\n    moves(o)\n  } else {\n    \
        discs(o, n - 1, from, 3 - from - to)\n    moves(o)\n    discs(o, n - 1, 3 - from - to, to)\n  }\n}\n\
        discs(o, 7, 0, 1)\nexhale o\n";
    assert_eq!(short_ways(towers), 4);
    // One with a loop, and the test in front of that. It isn't in place where it's called, so
    // its own two calls are all.
    let permutes = "stick o = {count: 0, v: [0, 1, 2, 3]}\npull swaps(v, i, j) {\n  stick t = v[i]\n  \
        v[i] = v[j]\n  v[j] = t\n}\npull permutes(o, n) {\n  o.count += 1\n  if n != 0 {\n    \
        permutes(o, n - 1)\n    for i in 0..n {\n      swaps(o.v, n - 1, i)\n      permutes(o, n - 1)\n      \
        swaps(o.v, n - 1, i)\n    }\n  }\n}\npermutes(o, 4)\nexhale o\n";
    assert_eq!(short_ways(permutes), 2);
    // It counts itself in front of the test.
    let counts = "stick o = {count: 0}\npull down(o, n) {\n  o.count += 1\n  if n != 0 {\n    \
        down(o, n - 1)\n    down(o, n - 1)\n  }\n}\ndown(o, 6)\nexhale o\n";
    assert_eq!(short_ways(counts), 4);
    // It asks by less than, of two arguments, and gives something back.
    let sums = "pull sum(v, from, to) {\n  if to <= from { snuff 0 }\n  stick rest = (from + to) % 2\n  \
        stick at = (from + to - rest) / 2\n  snuff sum(v, from, at) + v[at] + sum(v, at + 1, to)\n}\n\
        exhale sum([1, 2, 3, 4, 5, 6, 7], 0, 7)\n";
    assert_eq!(short_ways(sums), 4);
    let fib = "pull fib(n) {\n  if n < 2 { snuff n }\n  snuff fib(n - 1) + fib(n - 2)\n}\nexhale fib(12), fib(1), fib(0 - 3)\n";
    assert_eq!(short_ways(fib), 4);
    let depth = "pull depth(t, seen) {\n  if t == null { snuff seen }\n  stick a = depth(t.a, seen + 1)\n  \
        stick b = depth(t.b, seen + 1)\n  if a > b { snuff a }\n  snuff b\n}\n\
        exhale depth({a: {a: null, b: {a: null, b: null}}, b: null}, 0)\n";
    assert_eq!(short_ways(depth), 4);
}

/// What the test asks has to be the arguments as they come. There is no such way where the
/// function has changed one, asks for something that it reads, calls itself on both sides or
/// only once, or doesn't come to an end soon.
#[test]
fn a_function_without_such_a_way_is_called_as_ever() {
    let changed = "pull down(n) {\n  n = n - 1\n  if n < 1 { snuff 1 }\n  snuff down(n) + down(n - 1)\n}\nexhale down(9)\n";
    let reads = "pull down(o) {\n  if o.n < 1 { snuff 1 }\n  o.n -= 1\n  snuff down(o) + down({n: o.n - 1})\n}\nexhale down({n: 7})\n";
    let both = "pull down(n) {\n  if n > 5 { snuff down(n - 2) }\n  if n < 1 { snuff 0 }\n  snuff down(n - 1) + 1\n}\nexhale down(11)\n";
    let once =
        "pull down(n) {\n  if n < 1 { snuff 0 }\n  snuff down(n - 1) + 1\n}\nexhale down(9)\n";
    let turns = "pull down(n) {\n  if n < 1 {\n    roll t = 0\n    while t < 3 { t += 1 }\n    snuff t\n  }\n  snuff down(n - 1) + down(n - 2)\n}\nexhale down(6)\n";
    for source in [changed, reads, both, once, turns] {
        assert_eq!(short_ways(source), 0, "{source}");
    }
}

/// An error on the short way comes from the function, and one of the question itself from
/// the function's own test: the call is made for that.
#[test]
fn an_error_on_the_short_way_is_the_functions() {
    let raises = "pull down(n) {\n  if n == 0 { cough \"at the bottom\" }\n  snuff down(n - 1) + down(n - 1)\n}\nexhale down(5)\n";
    let kinds = "pull down(n, least) {\n  if n < least { snuff n }\n  snuff down(n - 1, \"one\") + down(n - 1, least)\n}\nexhale down(5, 1)\n";
    for source in [raises, kinds] {
        assert_eq!(short_ways(source), 4, "{source}");
        assert!(run(&module(source)).1.is_some(), "{source}");
    }
}
