// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! The code generator on its own: what it compiles and what it leaves,
//! that the same input gives the same bytes for either machine, and, on
//! a machine with a loader, what the code it makes does.
//!
//! Whole programs are held to the tree-walker by the differential suite
//! (`tests/differential.rs` at the workspace root), which builds each at
//! stage `c`. These tests are the generator's own, closer to a defect.

use std::collections::BTreeMap;

use cig_codegen::{compile, Output};
use cig_native::{Arch, Section, Ty};
use cigscript::lower::cir::infer;
use cigscript::lower::cir::ir::{FuncId, Module};
use cigscript::lower::cir::{lower_source, pass};

/// A script as the IR native code is compiled from: lowered, through the
/// passes of level 1.
fn module(src: &str) -> Module {
    let mut m = lower_source(src, "t.cig").expect("the script lowers");
    pass::run_passes(&mut m, &pass::level(1)).expect("the passes hold");
    m
}

/// Each function's index in a module. A build takes it from the
/// lowering to bytecode; here any numbering does.
fn index(m: &Module) -> BTreeMap<FuncId, u32> {
    m.funcs.iter().map(|f| (f.id, f.id.0)).collect()
}

fn generate(src: &str, to: impl Into<cig_codegen::For>) -> (Module, Output) {
    let m = module(src);
    let out = compile(&m, &infer::infer(&m), &index(&m), [7; 32], to).expect("it compiles");
    (m, out)
}

fn func(m: &Module, name: &str) -> FuncId {
    m.funcs
        .iter()
        .find(|f| f.name.as_deref() == Some(name))
        .unwrap_or_else(|| panic!("no function `{name}`"))
        .id
}

/// A script of several functions that compile, of every result type.
const SEVERAL: &str = "\
pull fib(n) {
  if n < 2 { snuff n }
  snuff fib(n - 1) + fib(n - 2)
}
pull scale(x) { snuff x * 1.5 }
pull positive(n) { snuff n > 0 }
pull nothing(n) { snuff }
pull sum_to(n) {
  roll s = 0
  for i in 0..n {
    if i == 2 { continue }
    s = s + i
  }
  snuff s
}
pull rem(a, b) { snuff a % b }
pull both(a, b) { snuff positive(a) and positive(b) }
exhale fib(10), scale(2.0), scale(3), positive(1), nothing(1), sum_to(7), rem(7, 3), both(1, 2)
";

#[test]
fn the_same_input_gives_the_same_bytes_for_each_machine() {
    let mut shapes = Vec::new();
    for arch in [Arch::X86_64, Arch::Aarch64] {
        let (_, first) = generate(SEVERAL, arch);
        let (_, again) = generate(SEVERAL, arch);
        let bytes = first.section.to_bytes().expect("a section");
        assert_eq!(Ok(&bytes), again.section.to_bytes().as_ref(), "{arch:?}");
        // What it wrote is a section, and reads back as it was made.
        assert_eq!(Section::parse(&bytes).as_ref(), Ok(&first.section));
        assert_eq!(first.section.arch, arch);
        assert_eq!(first.section.module, [7; 32]);
        // Code for a machine of fixed-size instructions is whole
        // instructions, and every entry starts one.
        let align = arch.code_align();
        assert_eq!(first.section.code.len() as u32 % align, 0);
        assert!(first.section.entries.iter().all(|e| e.offset % align == 0));
        shapes.push((
            first
                .section
                .entries
                .iter()
                .map(|e| (e.func, e.args.clone(), e.ret))
                .collect::<Vec<_>>(),
            first.section.sites.clone(),
        ));
    }
    // The two machines' code differs; what it is code for does not.
    assert_eq!(shapes[0], shapes[1]);
    assert!(shapes[0].0.len() >= 8, "{:?}", shapes[0].0);
}

#[test]
fn an_entry_has_its_functions_row_and_result_as_the_language_types_them() {
    use Ty::{Bool, Float, Int, Null};
    let (m, out) = generate(SEVERAL, Arch::X86_64);
    let entries = |name: &str| -> Vec<(Vec<Ty>, Ty)> {
        let f = func(&m, name).0;
        out.section
            .entries
            .iter()
            .filter(|e| e.func == f)
            .map(|e| (e.args.clone(), e.ret))
            .collect()
    };
    assert_eq!(entries("fib"), [(vec![Int], Int)]);
    // Two rows: called with a float and with an int.
    assert_eq!(entries("scale"), [(vec![Int], Float), (vec![Float], Float)]);
    assert_eq!(entries("positive"), [(vec![Int], Bool)]);
    assert_eq!(entries("nothing"), [(vec![Int], Null)]);
    assert_eq!(entries("sum_to"), [(vec![Int], Int)]);
    assert_eq!(entries("rem"), [(vec![Int, Int], Int)]);
    assert_eq!(entries("both"), [(vec![Int, Int], Bool)]);
}

#[test]
fn a_function_called_by_its_index_has_its_typed_entry_and_no_upvalue() {
    use cig_codegen::{script_section, Mode, Rule};
    use cigscript::cig_bytecode::instr::decode_table;
    use cigscript::cig_bytecode::module::Function;
    use cigscript::cig_bytecode::opcode::Op;
    // `fib` names itself and `both` names `positive`: neither captures
    // anything, so every call of the script is a `callf`, and the
    // callee of each has the entry the VM enters for its arguments.
    let program = cigscript::syntax::parse(SEVERAL).expect("parses");
    let lowered = cigscript::lower::lowered_with_cir(&program, "", 1).expect("lowers");
    let made = script_section(&lowered, Arch::X86_64, Rule::Every, Mode::Promoted).expect("made");
    let parsed = cigscript::cig_bytecode::parse_module(&lowered.bytes).expect("reads");
    fn walk<'a>(f: &'a Function, out: &mut Vec<&'a Function>) {
        out.push(f);
        for child in &f.children {
            walk(child, out);
        }
    }
    let mut functions = Vec::new();
    walk(&parsed.main, &mut functions);
    let entered = |index: u32| made.section.entries.iter().any(|e| e.func == index);
    let mut callfs = 0;
    for (at, f) in functions.iter().enumerate() {
        assert!(f.upvalues.is_empty(), "{}: {:?}", f.name, f.upvalues);
        let (_, code) = decode_table(&f.instrs).expect("decodes");
        for d in code.iter().flatten() {
            assert_ne!(
                d.op,
                Op::CALL,
                "{} calls through a value at pc {}",
                f.name,
                d.pc
            );
            if d.op != Op::CALLF {
                continue;
            }
            callfs += 1;
            let callee = f.callees[d.c as usize];
            assert!(
                entered(callee),
                "{} at pc {}: fn{callee} has no typed entry",
                f.name,
                d.pc
            );
            // The body of the function that makes the call can be
            // entered after it, where the entry's result is.
            let body = made.section.bodies.iter().find(|b| b.func == at as u32);
            let body = body.unwrap_or_else(|| panic!("{} has no body", f.name));
            assert!(body.resumes.contains(&(d.pc + d.width)), "{}", f.name);
        }
    }
    // `fib` twice in itself, `positive` twice in `both`, and the eight
    // calls of the top level.
    assert_eq!(callfs, 12);
    let fib = functions.iter().position(|f| f.name == "fib").expect("fib");
    let (_, code) = decode_table(&functions[fib].instrs).expect("decodes");
    let own: Vec<u32> = code
        .iter()
        .flatten()
        .filter(|d| d.op == Op::CALLF)
        .map(|d| functions[fib].callees[d.c as usize])
        .collect();
    assert_eq!(
        own,
        [fib as u32, fib as u32],
        "it calls itself by its index"
    );
    assert!(made
        .entries
        .iter()
        .any(|o| o.compiled && made.index.get(&o.func) == Some(&(fib as u32))));
}

#[test]
fn every_specialization_is_reported_compiled_or_with_its_reason() {
    let (m, out) = generate(SEVERAL, Arch::X86_64);
    let specs = infer::infer(&m);
    assert_eq!(out.report.len(), specs.specs().len());
    for o in &out.report {
        assert_eq!(o.compiled, o.why.is_empty(), "{:?}: {:?}", o.func, o.why);
    }
    // The top level is a specialization, and is never compiled.
    let top = out
        .report
        .iter()
        .find(|o| o.func == FuncId(0))
        .expect("the top level");
    assert_eq!(top.why, "the top level is not compiled");
    assert_eq!(out.report.iter().filter(|o| o.compiled).count(), 8);
}

/// The reason function `name` of `src` is left to the bytecode.
fn left(src: &str, name: &str) -> String {
    let (m, out) = generate(src, Arch::X86_64);
    let f = func(&m, name);
    let o = out
        .report
        .iter()
        .find(|o| o.func == f)
        .unwrap_or_else(|| panic!("`{name}` has no specialization"));
    assert!(!o.compiled, "`{name}` was compiled");
    assert!(out.section.entries.iter().all(|e| e.func != f.0));
    o.why.clone()
}

#[test]
fn what_native_code_cannot_hold_yet_is_left_to_the_bytecode_with_its_reason() {
    let mut wrong = Vec::new();
    for (body, call, why) in [
        // An int divided by an int is an int or a float by its values.
        (
            "snuff a / 2",
            "f(7)",
            "line 2: an int divided by an int (an int or a float, by its values)",
        ),
        ("snuff a % 2.5", "f(7)", "line 2: `%` with a float"),
        ("snuff \"n = ${a}\"", "f(7)", "line 2: a string"),
        ("snuff [a, a]", "f(7)", "line 2: a list or a map"),
        ("snuff str(a)", "f(7)", "line 2: calls a builtin"),
        ("snuff a.b", "f({b: 1})", "it is called with a map"),
        ("snuff a", "f(\"s\")", "it is called with a string"),
        ("exhale a\n  snuff a", "f(7)", "line 2: `exhale`"),
        ("snuff -a", "f(true)", "line 2: `-` on a bool"),
        (
            "snuff a + 1",
            "f(true)",
            "line 2: arithmetic on a bool and an int",
        ),
        (
            "roll s = 0\n  for x in [a, a] { s = s + x }\n  snuff s",
            "f(7)",
            "line 2: the variable `s` is not an int, a float, a bool or null on every path",
        ),
        (
            "try { snuff a + 1 } ashtray e { snuff 0 }",
            "f(7)",
            "line 2: a burn or a try",
        ),
        (
            "stick g = pack(x) => x + a\n  snuff g(1)",
            "f(7)",
            "line 2: a closure",
        ),
        // A value of two types on two paths.
        (
            "if a > 0 { snuff 1 }\n  snuff 1.5",
            "f(7)",
            "its result is not of one type on every path",
        ),
        // A `for` over what is not `a..b`.
        (
            "for i in a { }\n  snuff 1",
            "f(7)",
            "line 2: a `for` over something that is not `a..b` of two ints",
        ),
    ] {
        let src = format!("pull f(a) {{\n  {body}\n}}\nexhale {call}\n");
        let said = left(&src, "f");
        if said != why {
            wrong.push(format!("{body:?}: {said:?}, not {why:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    // A variable a closure shares, and a function that calls one that is
    // left.
    let shared = "\
pull counter(n) {
  roll total = n
  pull bump() { total = total + 1 }
  bump()
  snuff total
}
exhale counter(1)
";
    assert_eq!(
        left(shared, "counter"),
        "line 2: a variable another function shares (`total`)"
    );
    let chain = "\
pull text(n) { snuff str(n) }
pull calls(n) { snuff text(n) }
exhale calls(1)
";
    assert_eq!(left(chain, "text"), "line 1: calls a builtin");
    assert_eq!(
        left(chain, "calls"),
        "line 2: calls `text`, whose result is not of one type on every path"
    );
    let numbers = "\
pull halve(n) { snuff n / 2.0 }
pull uses(n) {
  stick h = halve(n)
  snuff str(h)
}
exhale uses(3)
";
    let (m, out) = generate(numbers, Arch::X86_64);
    assert!(out
        .report
        .iter()
        .any(|o| o.func == func(&m, "halve") && o.compiled));
    assert_eq!(left(numbers, "uses"), "line 4: calls a builtin");
}

#[test]
fn a_function_whose_frame_is_over_the_bound_is_left_and_so_is_its_caller() {
    // Six hundred values kept across a call: more than fit in registers
    // and 4,096 bytes of frame.
    let n = 600;
    let mut big = String::from("pull one(a) { snuff a + 1 }\npull big(a) {\n");
    for i in 0..n {
        big += &format!("  stick v{i} = a + {i}\n");
    }
    big += "  roll s = one(a)\n";
    for i in 0..n {
        big += &format!("  s = s + v{i}\n");
    }
    big += "  snuff s\n}\npull calls_big(a) { snuff big(a) + 1 }\nexhale calls_big(1)\n";
    for arch in [Arch::X86_64, Arch::Aarch64] {
        let (m, out) = generate(&big, arch);
        let why = |name: &str| {
            let f = func(&m, name);
            out.report
                .iter()
                .find(|o| o.func == f)
                .map(|o| (o.compiled, o.why.clone()))
        };
        assert_eq!(why("one"), Some((true, String::new())), "{arch:?}");
        assert_eq!(
            why("big"),
            Some((false, "frame larger than 4096 bytes".to_string())),
            "{arch:?}"
        );
        assert_eq!(
            why("calls_big"),
            Some((false, "calls a function not compiled".to_string())),
            "{arch:?}"
        );
        assert_eq!(out.section.entries.len(), 1, "{arch:?}");
    }
}

/// On a machine with a loader: what the generated code does.
#[cfg(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
mod runs {
    use super::*;
    use cig_native::{op, Code, Context, Exit, Mapped, Site, Tables};
    use std::io::Write;

    /// A script's code, mapped and callable, with its tables.
    struct Loaded {
        m: Module,
        tables: Tables,
        code: Code,
        _keep: tempfile::NamedTempFile,
    }

    fn load(src: &str) -> Loaded {
        let (m, out) = generate(src, Arch::host().expect("a machine with a loader"));
        let body = out.section.to_bytes().expect("a section");
        let mut file = tempfile::NamedTempFile::new().expect("a temp file");
        // Where a program keeps the section: on a 64 KiB boundary.
        file.write_all(&vec![0; 65_536]).expect("written");
        file.write_all(&body).expect("written");
        file.flush().expect("flushed");
        let read = std::fs::File::open(file.path()).expect("opened");
        let tables = Tables::parse(&body).expect("its tables");
        let code_len = tables.code_len as usize;
        let mapped = Mapped::map(&read, 65_536, code_len).expect("mapped");
        // SAFETY: the file is this test's own and nothing writes it
        // after the flush; the code is what the generator made a moment
        // ago in this process, for this machine, with these tables.
        let code = unsafe { mapped.arm(&body[..code_len], &tables) }.expect("armed");
        Loaded {
            m,
            tables,
            code,
            _keep: file,
        }
    }

    impl Loaded {
        /// Call `name`'s entry for a row of `args.len()` ints or floats
        /// (the first that has that many arguments), with `steps` steps
        /// and `depth` calls: the status, the result slot and the
        /// context as it came back.
        fn call(&self, name: &str, args: &[u64], steps: i64, depth: i64) -> (u32, u64, Context) {
            let f = func(&self.m, name).0;
            let entry = self
                .tables
                .entries
                .iter()
                .position(|e| e.func == f && e.args.len() == args.len())
                .unwrap_or_else(|| panic!("`{name}` has no entry"));
            let mut ctx = Context::new(steps, depth);
            let (status, slot) = self.code.call(entry, &mut ctx, args).expect("called");
            (status, slot, ctx)
        }

        /// `name` on ints: its result, when it returned.
        fn int(&self, name: &str, args: &[i64]) -> Result<i64, (Exit, Site, Box<Context>)> {
            let slots: Vec<u64> = args.iter().map(|a| *a as u64).collect();
            let (status, slot, ctx) = self.call(name, &slots, 1_000_000, 100);
            match Exit::from_u8(status as u8) {
                None => Ok(slot as i64),
                Some(exit) => {
                    let site = self.tables.sites[ctx.site as usize].clone();
                    Err((exit, site, Box::new(ctx)))
                }
            }
        }
    }

    #[test]
    fn functions_return_what_the_tree_walker_computes() {
        let l = load(SEVERAL);
        assert_eq!(l.int("fib", &[10]), Ok(55));
        assert_eq!(l.int("fib", &[20]), Ok(6765));
        // 0 + 1 + 3 + 4 + 5 + 6: `continue` goes on to the next number.
        assert_eq!(l.int("sum_to", &[7]), Ok(19));
        assert_eq!(l.int("sum_to", &[0]), Ok(0));
        assert_eq!(l.int("sum_to", &[-5]), Ok(0));
        // The remainder has the dividend's sign; by -1 it is 0 for any
        // dividend.
        for (a, b, r) in [(7, 3, 1), (-7, 3, -1), (7, -3, 1), (-7, -3, -1)] {
            assert_eq!(l.int("rem", &[a, b]), Ok(r), "{a} % {b}");
        }
        assert_eq!(l.int("rem", &[i64::MIN, -1]), Ok(0));
        assert_eq!(l.int("rem", &[i64::MAX, -1]), Ok(0));
        // A bool is 0 or 1, null is 0, a float is its bits.
        assert_eq!(l.int("positive", &[5]), Ok(1));
        assert_eq!(l.int("positive", &[0]), Ok(0));
        assert_eq!(l.int("nothing", &[5]), Ok(0));
        assert_eq!(l.int("both", &[1, 2]), Ok(1));
        assert_eq!(l.int("both", &[1, -2]), Ok(0));
        assert_eq!(l.int("both", &[-1, 2]), Ok(0));
        let scaled = |x: f64| {
            let (status, slot, _) = l.call("scale", &[x.to_bits()], 100, 10);
            assert_eq!(status, 0);
            f64::from_bits(slot)
        };
        // The second row of `scale` is the float's (rows sort int first).
        let f = func(&l.m, "scale").0;
        let float_row = l
            .tables
            .entries
            .iter()
            .position(|e| e.func == f && e.args == [Ty::Float])
            .expect("the float row");
        let mut ctx = Context::new(100, 10);
        let (status, slot) = l
            .code
            .call(float_row, &mut ctx, &[2.0f64.to_bits()])
            .expect("called");
        assert_eq!((status, f64::from_bits(slot)), (0, 3.0));
        let _ = scaled;
    }

    #[test]
    fn a_for_gives_its_variable_each_number_afresh() {
        let l = load(
            "\
pull turns(n) {
  roll s = 0
  for i in 0..n {
    i = i + 10
    s = s + 1
  }
  snuff s
}
pull last(a, b) {
  roll seen = -1
  for i in a..b { seen = i }
  snuff seen
}
exhale turns(5), last(1, 2)
",
        );
        // Storing to the variable does not move the loop.
        assert_eq!(l.int("turns", &[5]), Ok(5));
        assert_eq!(l.int("last", &[3, 6]), Ok(5));
        assert_eq!(l.int("last", &[6, 6]), Ok(-1));
        assert_eq!(l.int("last", &[7, 6]), Ok(-1));
        assert_eq!(l.int("last", &[i64::MAX - 1, i64::MAX]), Ok(i64::MAX - 1));
        assert_eq!(l.int("last", &[i64::MIN, i64::MIN + 3]), Ok(i64::MIN + 2));
        // Wider than the limit, by any distance: it leaves at the range.
        for (a, b) in [(0, 10_000_001), (i64::MIN, i64::MAX), (-1, i64::MAX)] {
            let (exit, site, ctx) = l.int("last", &[a, b]).expect_err("too wide");
            assert_eq!((exit, site.kind, site.line), (Exit::Range, Exit::Range, 11));
            assert_eq!((ctx.left as i64, ctx.right as i64), (a, b));
            assert!(!site.in_loop);
        }
        // The widest there is: ten million turns, two steps each.
        let (status, slot, ctx) = l.call("last", &[0, 10_000_000], i64::MAX, 100);
        assert_eq!((status, slot), (0, 9_999_999));
        assert_eq!(i64::MAX - ctx.steps_left, 20_000_003);
    }

    #[test]
    fn what_cannot_give_a_result_leaves_with_its_site_and_its_operands() {
        let l = load(
            "\
pull add(a, b) { snuff a + b }
pull mul(a, b) { snuff a * b }
pull neg(a) { snuff -a }
pull rem(a, b) { snuff a % b }
pull div(a, b) { snuff a / b }
pull less(a, b) { snuff a < b }
exhale add(1, 2), mul(1, 2), neg(1), rem(1, 2), div(1, 2.0), less(1, 2.0)
",
        );
        let (exit, site, ctx) = l.int("add", &[i64::MAX, 1]).expect_err("overflows");
        assert_eq!(
            (exit, site.kind, site.op),
            (Exit::Operator, Exit::Operator, op::ADD)
        );
        assert_eq!((site.left, site.right, site.line), (Ty::Int, Ty::Int, 1));
        assert_eq!((ctx.left as i64, ctx.right), (i64::MAX, 1));
        assert_eq!(l.int("add", &[i64::MAX, 0]), Ok(i64::MAX));
        let (_, site, ctx) = l.int("mul", &[i64::MIN, -1]).expect_err("overflows");
        assert_eq!((site.op, site.line), (op::MUL, 2));
        assert_eq!((ctx.left as i64, ctx.right as i64), (i64::MIN, -1));
        let (exit, site, ctx) = l.int("neg", &[i64::MIN]).expect_err("overflows");
        assert_eq!(
            (exit, site.left, site.right),
            (Exit::Negate, Ty::Int, Ty::Null)
        );
        assert_eq!(ctx.left as i64, i64::MIN);
        assert_eq!(l.int("neg", &[i64::MAX]), Ok(-i64::MAX));
        let (_, site, ctx) = l.int("rem", &[5, 0]).expect_err("by zero");
        assert_eq!((site.op, ctx.left, ctx.right), (op::REM, 5, 0));
        // An int by a float: the operands leave as they were, the int
        // an int.
        let div = |a: i64, b: f64| l.call("div", &[a as u64, b.to_bits()], 100, 10);
        let (status, slot, _) = div(1, 4.0);
        assert_eq!((status, f64::from_bits(slot)), (0, 0.25));
        for zero in [0.0, -0.0] {
            let (status, _, ctx) = div(7, zero);
            let site = &l.tables.sites[ctx.site as usize];
            assert_eq!(status, Exit::Operator as u32);
            assert_eq!(
                (site.op, site.left, site.right),
                (op::DIV, Ty::Int, Ty::Float)
            );
            assert_eq!((ctx.left, ctx.right), (7, zero.to_bits()));
        }
        // By a NaN it does not leave: the quotient is a NaN.
        let (status, slot, _) = div(7, f64::NAN);
        assert!(status == 0 && f64::from_bits(slot).is_nan());
        let less = |a: i64, b: f64| l.call("less", &[a as u64, b.to_bits()], 100, 10);
        assert_eq!(less(1, 1.5).0, 0);
        assert_eq!((less(1, 1.5).1, less(2, 1.5).1), (1, 0));
        let (status, _, ctx) = less(3, f64::NAN);
        let site = &l.tables.sites[ctx.site as usize];
        assert_eq!(status, Exit::Operator as u32);
        assert_eq!(
            (site.op, site.left, site.right),
            (op::LT, Ty::Int, Ty::Float)
        );
        assert_eq!((ctx.left, f64::from_bits(ctx.right).is_nan()), (3, true));
    }

    #[test]
    fn steps_and_depth_are_counted_mark_by_mark_and_call_by_call() {
        let l = load(
            "\
pull down(n) {
  if n <= 0 { snuff 0 }
  snuff down(n - 1) + 1
}
pull spin(n) {
  roll i = 0
  while i < n {
    i = i + 1
  }
  snuff i
}
pull outer(n) {
  roll s = 0
  for i in 0..n {
    s = s + spin(3)
  }
  snuff s
}
exhale down(3), spin(3), outer(2)
",
        );
        // `down(3)`: four calls of two statements each.
        let (status, slot, ctx) = l.call("down", &[3], 1000, 100);
        assert_eq!((status, slot), (0, 3));
        let took = 1000 - ctx.steps_left;
        assert_eq!(took, 8);
        // With exactly that many it returns, with none left; with one
        // fewer it leaves at a mark, one step overspent.
        let (status, _, ctx) = l.call("down", &[3], took, 100);
        assert_eq!((status, ctx.steps_left), (0, 0));
        let (status, _, ctx) = l.call("down", &[3], took - 1, 100);
        assert_eq!((status, ctx.steps_left), (Exit::Budget as u32, -1));
        assert_eq!(l.tables.sites[ctx.site as usize].kind, Exit::Budget);
        // Three calls nest under `down(3)`: three are enough, two are
        // not, and the depth is given back when it returns.
        let (status, _, ctx) = l.call("down", &[3], 1000, 3);
        assert_eq!((status, ctx.depth_left), (0, 3));
        let (status, _, ctx) = l.call("down", &[3], 1000, 2);
        let site = &l.tables.sites[ctx.site as usize];
        assert_eq!(
            (status, site.kind, site.line),
            (Exit::Depth as u32, Exit::Depth, 3)
        );
        // A budget spent in a loop says so at its site; spent in a
        // function called from a loop, the caller's flag says so.
        let (status, _, ctx) = l.call("spin", &[1_000_000], 50, 10);
        let site = &l.tables.sites[ctx.site as usize];
        assert_eq!(
            (status, site.in_loop, ctx.flags),
            (Exit::Budget as u32, true, 0)
        );
        // `outer`: two statements, then a turn's mark and its statement,
        // then `spin(3)` takes its first statement's step and is out.
        let (status, _, ctx) = l.call("outer", &[2], 4, 10);
        let site = &l.tables.sites[ctx.site as usize];
        assert_eq!(status, Exit::Budget as u32);
        assert_eq!((site.line, site.in_loop, ctx.flags & 1), (6, false, 1));
    }

    /// One figure, said and not held: `fib(32)` as native code.
    /// `cargo test --release -p cig-codegen -- --ignored --nocapture`.
    #[test]
    #[ignore = "a timing, for a person to read"]
    fn fib_32_timed() {
        let l = load(SEVERAL);
        let mut times: Vec<std::time::Duration> = (0..20)
            .map(|_| {
                let t = std::time::Instant::now();
                assert_eq!(l.int("fib", &[32]), Ok(2_178_309));
                t.elapsed()
            })
            .collect();
        times.sort();
        eprintln!("fib(32) as native code: {:?} (the median of 20)", times[10]);
    }
}

/// FNV-1a, 64 bits: a fingerprint of bytes, for a test to hold.
fn fingerprint(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// A program's native code is held to a fresh compile of its script,
/// which may run on another system than the build did: the bytes must be
/// the same on every host. This holds them to what one host made; every
/// system CI tests on runs it.
///
/// It fails, rightly, when the generator, the IR it reads or Cranelift's
/// version changes what is generated: read the change, then put the
/// numbers the failure prints here.
#[test]
fn the_bytes_are_the_same_on_every_host() {
    use cig_codegen::{BackEnd, For};
    let (x86_64, aarch64) = (Arch::X86_64, Arch::Aarch64);
    // Updated for interface 23, whose number a section has (decision 0057), and for what lies at
    // home and is taken along in its register as well (decision 0060).
    let held = [
        (x86_64, BackEnd::Cranelift, 3384, 12_483_791_467_041_431_830),
        (x86_64, BackEnd::Flint, 2896, 13_031_324_930_592_115_304),
        (aarch64, BackEnd::Cranelift, 3216, 300_485_329_344_403_445),
        (aarch64, BackEnd::Flint, 3280, 14_292_821_875_007_292_725),
    ];
    let made = held.map(|(arch, by, _, _)| {
        let section = generate(SEVERAL, For { arch, by }).1.section;
        let bytes = section.to_bytes().expect("a section");
        (arch, by, bytes.len(), fingerprint(&bytes))
    });
    assert_eq!(made, held, "what this host generates (length, fingerprint)");
}

/// A script's run leaves a body at any step, and gets back into it at a loop's first
/// instruction. So in the code of a run each native loop has a way in, whether anything is
/// guessed in its body or not, and one without is the bytecode's. A compiled program's
/// bodies are entered where the plan says and have no more code than that.
#[test]
fn each_native_loop_of_a_runs_code_has_a_way_in_and_a_programs_has_what_the_plan_says() {
    use cig_codegen::{script_section_declared, script_section_from, Mode, Rule};
    let src = "pull work(n) {\n  roll t = 0\n  for i in 0..n {\n    for k in 0..9 {\n      t = (t * 31 + i + k) % 1009\n    }\n  }\n  snuff t\n}\n\
               pull twice(f, n) {\n  snuff f(n) + f(n)\n}\nexhale twice(work, 1000)\n";
    let program = cigscript::syntax::parse(src).expect("parses");
    let lowered = cigscript::lower::lowered_with_cir(&program, "", 1).expect("lowers");
    let ways = |made: cig_codegen::ScriptSection| -> usize {
        let work = made.index[&func(&module(src), "work")];
        let body = made.section.bodies.iter().find(|b| b.func == work);
        body.expect("a body").resumes.len()
    };
    let (arch, rule, mode) = (Arch::X86_64, Rule::Loops, Mode::SHIPS);
    let run = script_section_from(&lowered, arch, rule, mode, None).expect("made");
    let program = script_section_declared(&lowered, arch, rule, mode, None).expect("made");
    // What stands in front of the loops asks the runtime, so nobody comes in at the start.
    let both = "each of its two loops, and the outer one alone";
    assert_eq!((ways(run), ways(program)), (2, 1), "{both}");
}

/// A function that nobody makes and a variable that has no cell are for a body made from a picture of its
/// frame, which says so in its rows (decision 0058). The older generator makes every function and every
/// cell, and has no walk in place that leaves one out.
#[test]
fn the_older_generator_makes_every_function_and_every_cell() {
    use cig_codegen::{script_section, Mode, Rule};
    use cigscript::cig_native::Placed;
    let src = "pull each(xs, f) {\n  for x in xs { f(x) }\n}\npull work(xs) {\n  roll t = 0\n  each(xs, pack(x) { t += x })\n  snuff t\n}\nexhale work([1, 2, 3])\n";
    let program = cigscript::syntax::parse(src).expect("parses");
    let lowered = cigscript::lower::lowered_with_cir(&program, "", 1).expect("lowers");
    let work = func(&module(src), "work");
    let left_out = |mode| {
        let made = script_section(&lowered, Arch::X86_64, Rule::Every, mode).expect("made");
        let of = made.index[&work];
        let mut bodies = made.section.bodies.iter();
        let body = bodies.find(|body| body.func == of).expect("a body");
        let rows = body.calls.iter();
        rows.filter(|row| row.within & Placed::LATE != 0).count()
    };
    // The function in front of its call and inside of it, and the variable that it shares.
    assert_eq!(left_out(Mode::Walked), 3);
    assert_eq!(left_out(Mode::Promoted), 0);
}

// ----- typed entries the plan leaves out (decision 0008, "Typed entries") -----

/// The section of `src` under `rule`, with its reports.
fn section(src: &str, rule: cig_codegen::Rule) -> cig_codegen::ScriptSection {
    let program = cigscript::syntax::parse(src).expect("parses");
    let lowered = cigscript::lower::lowered_with_cir(&program, "", 1).expect("lowers");
    cig_codegen::script_section(&lowered, Arch::X86_64, rule, cig_codegen::Mode::Promoted)
        .expect("made")
}

/// The outcome of the one specialization of the function `name`: whether
/// it has a typed entry, and why not.
fn entry_of(made: &cig_codegen::ScriptSection, src: &str, name: &str) -> (bool, String) {
    let f = func(&module(src), name);
    let of: Vec<_> = made.entries.iter().filter(|o| o.func == f).collect();
    assert_eq!(of.len(), 1, "`{name}` has one specialization");
    (of[0].compiled, of[0].why.clone())
}

/// The body's outcome of the function `name`.
fn body_of(made: &cig_codegen::ScriptSection, src: &str, name: &str) -> (bool, String) {
    let f = func(&module(src), name);
    let at = made.index[&f];
    let of = made
        .bodies
        .iter()
        .find(|b| b.func == at)
        .expect("an outcome");
    (of.compiled, of.why.clone())
}

/// A function that writes a variable of the script's has captured it, so it's called through a
/// value. The program says which function comes there, where no profile does, and the loop at
/// the top has it in place. Where two may come it says nothing, and the call is made.
#[test]
fn a_function_that_writes_a_variable_of_the_scripts_is_in_place_without_a_profile() {
    let source = |more: &str| {
        let functions = "pull f(x) {\n  n += x\n}\npull g(x) {\n  n -= x\n}\n";
        format!("roll n = 0\n{functions}roll h = f\n{more}for i in 0..99 {{\n  h(i)\n}}\nexhale n, g(1)\n")
    };
    let (one, two) = (source(""), source("if n == 1 { h = g }\n"));
    for (source, are) in [(&one, 1), (&two, 0)] {
        let made = section(source, cig_codegen::Rule::Loops);
        let top = made.section.bodies.iter().find(|body| body.func == 0);
        assert_eq!(top.expect("a body").calls.len(), are, "{source}");
    }
}

/// A loop that looks into a list which the loop before it asked about, and that one may
/// have been told that it is something else.
const ASKED_TWICE: &str = r#"
roll all = {g: [[1, 2, 3], [4, 5, 6], [7, 8, 9]], l: [1, 2, 3], n: 3}
pull asked_twice(rows, m, by) {
  roll t = 0
  for i in 0..5 {
    t += m.g[i % 3][i % 3]
    t += rows[i % 3]?.none ?? 1
  }
  for i in 0..5 { rows[i % 3].c = by }
  for i in 0..5 { t += m.l[i % m.n] + rows[i % 3].c }
  snuff t
}
exhale asked_twice([{a: 1}, {a: 3}, {a: 5}], all, 0)
"#;

/// A loop whose variables get values that only a list holds, which goes in the same turn.
const LENT_ROUND: &str = r#"
pull pair(a, b) { snuff [a, b] }
pull lent_round(items, n) {
  roll xs = items
  roll t = 0
  roll u = 1.5
  roll k = 1
  for i in 0..n {
    roll x = xs[i % xs.len()]
    xs[i % xs.len()] = pair(i, u)
    t = pair(k, x)
    if i > 3 { k = x } else { u = t }
  }
  snuff [t, u, k, xs]
}
exhale lent_round([4.0, 0.5], 31)
"#;

/// A loop whose counter was taken for something else on the way in. The loop's end can't
/// count it then, and is made all the same, with its ways out.
const COUNTED_WRONG: &str = r#"
pull counted_wrong(all, o, n) {
  roll seen = []
  for i in 0..n {
    stick p = all[i % len(all)]
    try { seen.push(o.swap(i, i)) } ashtray e { seen.push(e.message) }
    o = p
  }
  snuff seen
}
exhale counted_wrong([{swap: pack(a, b) => a + b}], {swap: 1}, 4)
"#;

/// A catch that keeps a part of the error. The error goes where the turn ends, and its part gets
/// a holder in the variable's own place then, which had nothing when the loop began. That shows
/// where only machine code calls the function: nobody else brings the loop a holder then.
const KEPT_BY_A_CATCH: &str = r#"
pull kept_by_a_catch(xs, n) {
  roll said = null
  roll sum = 0
  for i in 0..n {
    try {
      if i % 2 == 0 { cough {message: [i, xs], line: 3} }
      sum += 1
    } ashtray e {
      said = e.message
      sum += len(said)
    }
  }
  snuff [said, sum]
}
roll sum = 0
for turn in 0..70 {
  stick got = kept_by_a_catch([turn], turn)
  sum += len(got) * 2 + turn % 3
}
exhale sum
"#;

/// A walk in the function that another walk calls, over a parameter that a wrong guess in front of
/// both took for something else. The outer walk's next turn wants what that guess said, and where
/// it begins nobody can leave.
const WALK_IN_A_WALK: &str = r#"
pull over(l) { snuff l.map(pack(q) => [q]) }
pull walk_in_a_walk(xs, k, ys) {
  stick a = ys.map(pack(x) { stick z = over(xs).len(); if z <= 1 { snuff z }; snuff x + k })
  stick b = ys.filter(pack(x) { snuff over(xs).len() > x + k })
  roll r = 0
  try { r = [k, 3].map(pack(x) { snuff 2 / x }) } ashtray e { r = e.message }
  snuff [a, b, r]
}
roll all = []
for i in 0..70 {
  try { all.push(walk_in_a_walk([1, 2, i], i % 3, [i, 2])) } ashtray e { all.push(e.message) }
}
exhale all[3], all[69]
"#;

/// A walk whose function leaves a text in a place where the analysis has numbers only, and a list
/// that is lent meanwhile. Whoever empties that place where a turn ends may have to leave.
const LEFT_BY_A_TURN: &str = r#"
pull plus(x) { snuff x + 1 }
pull first(x) {
  if type_of(x) == "list" { snuff x[0] }
  snuff x
}
pull sums(x) {
  roll s = 0
  for q in [1, 2, x] { s += q }
  snuff s
}
pull left_by_a_turn(xs, k, ys, o) {
  roll y = 1
  stick mine = pack(x) => [x, k, y]
  roll other = plus
  if k == 2 { other = first }
  stick all = []
  for i in 0..4 {
    y = i
    all.push(ys.filter(sums))
  }
  stick more = xs.map(pack(x) { try { x } ashtray e { x = e.message } finally { roll v = k }; snuff x[1] })
  snuff [all, more]
}
stick all = [[1, 2], ["a", "b"], [[0, 0]], [15, 21, 8]]
stick o = null
for t in 0..4 { exhale left_by_a_turn(all[t], t % 4, all[0], o) }
"#;

/// A loop that reads one field twice, first to look into it and then to write there. Under a lie the
/// one read expects a number and the other a list.
const READ_TWICE: &str = r#"
pull read_twice(o, n) {
  roll t = 0
  for i in 0..n {
    t += o.xs[i % 3]
    o.xs[i % 3] = t % 100
  }
  snuff [t, o]
}
exhale read_twice({xs: [1, 2, 3], by: 1}, 70)
"#;

/// What the analysis says of a value is a guess. Where it's wrong a function's machine code
/// is slower, and there is some all the same: a build that audits itself refuses nothing.
/// Two wrong guesses about one value contradict each other, and the way behind the second
/// ends there. Made to its end, it brings what the next block has no room for, and has ways
/// out that miss a register.
///
/// As a build ships it the plan says which functions have one, and nobody but the way from its
/// beginning comes into the loops of one that machine code calls. So their heads know more.
#[test]
fn a_function_has_its_body_however_wrong_the_analysis_is() {
    let made_by = |rule: cig_codegen::Rule, lowered: &cigscript::lower::Lowered| {
        let mode = cig_codegen::Mode::WalkedAudited;
        cig_codegen::script_section(lowered, Arch::X86_64, rule, mode)
    };
    let made = |lowered: &cigscript::lower::Lowered| made_by(cig_codegen::Rule::Every, lowered);
    for (name, src) in [
        ("asked_twice", ASKED_TWICE),
        ("lent_round", LENT_ROUND),
        ("counted_wrong", COUNTED_WRONG),
        ("kept_by_a_catch", KEPT_BY_A_CATCH),
        ("walk_in_a_walk", WALK_IN_A_WALK),
        ("left_by_a_turn", LEFT_BY_A_TURN),
        ("read_twice", READ_TWICE),
    ] {
        let program = cigscript::syntax::parse(src).expect("parses");
        let lowered = cigscript::lower::lowered_with_cir(&program, "", 1).expect("lowers");
        let right = made(&lowered).expect("made").section.to_bytes();
        let right = right.expect("bytes");
        let mut others = 0;
        // (Behind those come the ones that `left_by_a_turn` and `read_twice` need.)
        for lie in (0..26).chain([53, 57, 76]) {
            let wrong = cig_codegen::misled(lie, || made(&lowered));
            let wrong = wrong.unwrap_or_else(|why| panic!("`{name}` under lie {lie}: {why}"));
            let (compiled, why) = body_of(&wrong, src, name);
            assert!(compiled, "`{name}` under lie {lie} has no body: {why}");
            others += usize::from(wrong.section.to_bytes().expect("bytes") != right);
            let ships = || made_by(cig_codegen::Rule::Loops, &lowered);
            if let Err(why) = cig_codegen::misled(lie, ships) {
                panic!("`{name}` as it ships under lie {lie}: {why}");
            }
        }
        assert!(
            others > 20,
            "`{name}`: only {others} of 29 lies changed any code"
        );
    }
}

/// What a `snuff` leaves for behind a `finally` is nobody's in the loop in front, where a
/// call lies over the register that it's put in. An error in the second `try` comes to its
/// `finally` as well, and goes on behind nobody.
#[test]
fn what_is_returned_through_a_finally_is_not_alive_in_front_of_its_try() {
    let src = r#"
pull shown(v) {
  stick s = str(v)
  if len(s) > 60 { snuff [len(s), s.slice(0, 40)] }
  snuff s
}
pull work(l, n) {
  roll t = 0
  for i in 0..n { try { t += l[i] } finally { exhale t, shown(i) } }
  try { stick all = [t, l]; snuff all } finally { exhale "end" }
}
exhale work([1, 2, 3], 3)
"#;
    let program = cigscript::syntax::parse(src).expect("parses");
    let lowered = cigscript::lower::lowered_with_cir(&program, "", 1).expect("lowers");
    let mode = cig_codegen::Mode::WalkedAudited;
    let rule = cig_codegen::Rule::Every;
    let made = cig_codegen::script_section(&lowered, Arch::X86_64, rule, mode);
    let made = made.unwrap_or_else(|why| panic!("{why}"));
    let (compiled, why) = body_of(&made, src, "work");
    assert!(compiled, "{why}");
}

/// A text in quotes takes as long in machine code as on the bytecode, so for a text's sake alone
/// nothing is made. A loop that throws one in each turn would have its body left and entered
/// again each time, and took 1.3 times as long.
#[test]
fn a_loop_that_throws_a_text_in_each_turn_stays_the_interpreters() {
    let src = r#"
pull refuse(i) { cough "no ${i}" }
pull work(n) {
  roll t = 0
  for i in 0..n {
    try { refuse(i) } ashtray e { t += 1 }
  }
  snuff t
}
exhale work(9)
"#;
    let made = section(src, cig_codegen::Rule::Loops);
    for name in ["refuse", "work"] {
        let (compiled, why) = body_of(&made, src, name);
        assert!(!compiled, "`{name}` has a body");
        assert!(!why.is_empty(), "`{name}` has none, and nobody says why");
    }
}

/// A `finally` with a function in it is one block for all ways, and the VM keeps records of
/// the tries. One beside it is written out all the same: only errors come to the end of its
/// own block, which raises them again. A way from there to the next `try` brought nothing of
/// what that one reads, so the function had no body made from a picture.
#[test]
fn a_finally_for_errors_leads_nowhere_beside_one_for_all_ways() {
    let src = r#"
stick z = {n: 0, one: 1}
pull work(big, n) {
  try { } ashtray e { } finally { }
  try { } ashtray f { } finally {
    exhale big
    z.one = [z.n].map(pack(v) => v)[0]
  }
}
work(1, 2)
"#;
    let program = cigscript::syntax::parse(src).expect("parses");
    let lowered = cigscript::lower::lowered_with_cir(&program, "", 1).expect("lowers");
    let mode = cig_codegen::Mode::WalkedAudited;
    let rule = cig_codegen::Rule::Every;
    let made = cig_codegen::script_section(&lowered, Arch::X86_64, rule, mode);
    let made = made.unwrap_or_else(|why| panic!("{why}"));
    let (compiled, why) = body_of(&made, src, "work");
    assert!(compiled, "{why}");
}

/// A `finally` with a function in it goes on behind it where each of its ways came from. If all
/// of them are a `snuff`, nobody goes on to the next instruction, but there's code for that way,
/// and what a loop behind it reads wasn't there. If one of them is, only that one has what it
/// gives back, and where the runtime came through the whole block by itself, the others had
/// nothing in its place. Neither function had a body.
#[test]
fn a_finally_for_all_ways_has_what_each_of_them_reads_behind_it() {
    let all_snuff = r#"
stick z = {n: 0, one: 1}
pull work(big, n) {
  roll e = 0
  try { snuff e } finally { z.one = [z.n].map(pack(v) => v)[0] }
  try { for i in 0..4 { big.l[0] = big.n } } ashtray f { }
}
work({l: [1], n: 1}, 2)
"#;
    let one_does = r#"
stick z = {n: 0, one: 1}
pull other(n) { }
pull work(big, n) {
  roll c = 0
  roll e = 0
  try { if z.n % 3 == 0 { snuff e } } finally {
    z.one = [z.n].map(pack(v) => v)[0]
    other(z.n % 5)
  }
  try { for i in 0..4 { c = null } } ashtray f { }
}
work({l: [1], n: 1}, 2)
"#;
    for src in [all_snuff, one_does] {
        let program = cigscript::syntax::parse(src).expect("parses");
        let lowered = cigscript::lower::lowered_with_cir(&program, "", 1).expect("lowers");
        for rule in [cig_codegen::Rule::Loops, cig_codegen::Rule::Every] {
            let mode = cig_codegen::Mode::WalkedAudited;
            let made = cig_codegen::script_section(&lowered, Arch::X86_64, rule, mode);
            let made = made.unwrap_or_else(|why| panic!("{why}\n{src}"));
            let (compiled, why) = body_of(&made, src, "work");
            assert!(compiled, "{why}\n{src}");
        }
    }
}

/// A script whose top level calls `work`, a function of `statements`
/// adds on its argument, in a loop.
fn straight(statements: usize) -> String {
    let mut src = String::from("pull work(n) {\n  roll x = n\n");
    for _ in 0..statements {
        src.push_str("  x = x + n\n");
    }
    src.push_str("  snuff x\n}\nroll t = 0\nfor i in 0..10 {\n  t += work(i)\n}\nexhale t\n");
    src
}

/// How many instructions the reason says one call runs.
fn run_in(why: &str) -> u32 {
    let rest = why
        .strip_prefix("one call of it runs ")
        .unwrap_or_else(|| panic!("not the entry rule's reason: {why}"));
    rest.split(' ').next().unwrap().parse().expect("a count")
}

#[test]
fn a_function_too_short_for_its_typed_entry_to_pay_gets_none_under_the_plans_rule() {
    use cig_codegen::Rule;
    // The VM's side of a call into a typed entry costs more than the
    // entry saves until the callee runs seven instructions.
    let mut runs = Vec::new();
    let mut first_kept = None;
    for statements in 0..8 {
        let src = straight(statements);
        let (compiled, why) = entry_of(&section(&src, Rule::Loops), &src, "work");
        // Whatever the plan says, the rule the tests build with
        // compiles everything that qualifies.
        let (every, _) = entry_of(&section(&src, Rule::Every), &src, "work");
        assert!(every, "{statements} statements, under the rule Every");
        match compiled {
            false => {
                assert!(first_kept.is_none(), "longer, and left again: {why}");
                assert!(why.ends_with("the entry saves under 7"), "{why}");
                assert!(why.contains("nothing compiled calls it"), "{why}");
                runs.push(run_in(&why));
            }
            true => {
                first_kept.get_or_insert(statements);
            }
        }
    }
    // Both sides of the line: a call that runs 6 is left, the next
    // longer function keeps its entry.
    assert!(runs.windows(2).all(|w| w[0] < w[1]), "{runs:?}");
    assert_eq!(runs.last(), Some(&6), "{runs:?}");
    let kept = first_kept.expect("a function long enough keeps its entry");
    assert_eq!(kept, runs.len());
    // With no entry the call is the interpreter's, and the section has
    // none for it.
    let src = straight(0);
    let made = section(&src, Rule::Loops);
    assert!(made.section.entries.is_empty());
}

/// A short function with a loop, and a short function something
/// compiled calls, keep their entries.
#[test]
fn a_short_function_with_a_loop_or_a_compiled_caller_keeps_its_typed_entry() {
    use cig_codegen::Rule;
    let looped = "\
pull count(n) {
  roll s = 0
  for i in 0..n { s += i }
  snuff s
}
exhale count(10)
";
    let (compiled, why) = entry_of(&section(looped, Rule::Loops), looped, "count");
    assert!(compiled, "{why}");
    // And the shortest functions with a loop: counted once an
    // instruction they are under the line, and a loop's instructions
    // count by its turns.
    let spins = "\
pull spin(n) {
  for i in 0..n { }
  snuff n
}
pull wind(n) {
  roll i = n
  while i > 0 { i -= 1 }
  snuff i
}
exhale spin(10) + wind(10)
";
    let made = section(spins, Rule::Loops);
    for name in ["spin", "wind"] {
        let (compiled, why) = entry_of(&made, spins, name);
        assert!(compiled, "{name}: {why}");
    }
    // `one` runs two instructions a call. Called from the top level
    // alone it gets no entry; called from `sum`, which is compiled,
    // it keeps it: that call is a machine call.
    let alone = "\
pull one(n) { snuff n }
roll t = 0
for i in 0..10 { t += one(i) }
exhale t
";
    let (compiled, why) = entry_of(&section(alone, Rule::Loops), alone, "one");
    assert!(!compiled);
    assert_eq!(run_in(&why), 2, "{why}");
    let called = "\
pull one(n) { snuff n }
pull sum(n) {
  roll s = 0
  for i in 0..n { s += one(i) }
  snuff s
}
exhale sum(10)
";
    let made = section(called, Rule::Loops);
    let (compiled, why) = entry_of(&made, called, "one");
    assert!(compiled, "{why}");
    let (compiled, why) = entry_of(&made, called, "sum");
    assert!(compiled, "{why}");
    // A short function that calls a compiled one is not left out
    // either: what it calls runs under it, as machine code.
    let through = "\
pull one(n) { snuff n }
pull two(n) { snuff one(n) }
roll t = 0
for i in 0..10 { t += two(i) }
exhale t
";
    let made = section(through, Rule::Loops);
    for name in ["one", "two"] {
        let (compiled, why) = entry_of(&made, through, name);
        assert!(compiled, "{name}: {why}");
    }
    // A function that calls itself is called by something compiled.
    let own = "\
pull down(n) {
  if n < 1 { snuff 0 }
  snuff down(n - 1)
}
exhale down(3)
";
    let (compiled, why) = entry_of(&section(own, Rule::Loops), own, "down");
    assert!(compiled, "{why}");
}

/// A loop of arithmetic the plan gives a body, in a function with a
/// typed entry.
const SUMS: &str = "\
pull sums(n) {
  roll s = 0
  for i in 0..n {
    s = s + i * 2 - 1
    s = s + i * 3 - 2
  }
  snuff s
}
";

#[test]
fn a_function_whose_every_call_goes_to_its_typed_entry_gets_no_body() {
    use cig_codegen::Rule;
    let reason = "every call of it in the module goes to its typed entry, so it gets no body";
    // Called with an int, twice: both calls enter the entry.
    let entered = format!("{SUMS}exhale sums(10)\nexhale sums(20)\n");
    let made = section(&entered, Rule::Loops);
    assert!(entry_of(&made, &entered, "sums").0);
    assert_eq!(
        body_of(&made, &entered, "sums"),
        (false, reason.to_string())
    );
    assert!(made.section.bodies.is_empty());
    // The rule the tests build with gives it both.
    let every = section(&entered, Rule::Every);
    assert!(entry_of(&every, &entered, "sums").0);
    assert!(body_of(&every, &entered, "sums").0);
    // One call with a value of no one type runs the bytecode: the body
    // stays, beside the entry.
    let mixed = format!("{SUMS}roll xs = [10, 2.5]\nexhale sums(10)\nexhale sums(xs[0])\n");
    let made = section(&mixed, Rule::Loops);
    let (compiled, why) = body_of(&made, &mixed, "sums");
    assert!(compiled, "{why}");
    // Read as a value, it can be called from anywhere with anything.
    let valued = format!("{SUMS}roll f = sums\nexhale sums(10)\nexhale f(3)\n");
    let made = section(&valued, Rule::Loops);
    let (compiled, why) = body_of(&made, &valued, "sums");
    assert!(compiled, "{why}");
    // A function with no typed entry keeps its body.
    let untyped = format!("{SUMS}roll xs = [10, 2.5]\nexhale sums(xs[0])\n");
    let made = section(&untyped, Rule::Loops);
    assert!(!entry_of(&made, &untyped, "sums").0);
    let (compiled, why) = body_of(&made, &untyped, "sums");
    assert!(compiled, "{why}");
}
