// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Bodies from bytecode (decision 0008), on their own: which functions
//! get one and where it is entered, that the same input gives the same
//! bytes for either machine, and, on a machine with a loader, what a
//! body does to a real frame: a loop that runs to its end in machine
//! code, the step budget, an operand an inline form does not cover, a
//! stretch the interpreter runs, a call carried in one, an int divided
//! by an int, and a register that is not of its proven type; and what a
//! profile changes: the code of a site it gives a guess, where that
//! guess's miss goes, and nothing else (decision 0010).
//!
//! What a whole program does with its bodies is the differential
//! suite's (`tests/differential.rs`, `DIFF_BODIES`): every script, held
//! to the interpreter.

use cig_codegen::{bodies, bodies_as, bodies_declining, bodies_from, Mode, Profile, Rule};
use cig_codegen::{BackEnd, For};
use cig_native::profile::{self, Seen};
use cig_native::tagset::{Lists, TagSet};
use cig_native::Arch;
use cigscript::cig_bytecode::instr::Instr;
use cigscript::cig_bytecode::module::{
    Constant, FuncKind, Function, Module, SpanBase, UpvalDesc, UpvalKind,
};
use cigscript::cig_bytecode::opcode::Op;
use cigscript::cig_bytecode::Operand;

fn function(reg_count: u32, arity: u16, instrs: Vec<Instr>) -> Function {
    Function {
        name: String::new(),
        kind: FuncKind::Main,
        reg_count,
        arity,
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

fn module(main: Function) -> Module {
    Module {
        source_name: String::new(),
        main,
    }
}

fn steps(nest: u8, n: u16) -> Instr {
    Instr::abx(Op::STEPS, nest, n)
}

/// `total = 0; for i in 0..10 { total = total + i }; return total`,
/// with every register an int the type pass can prove.
///
/// ```text
/// 0 loadint R0, 0      total
/// 1 loadint R1, 0      the window: start,
/// 2 loadint R2, 10       limit,
/// 3 loadint R3, 1        step
/// 4 forprep R1 -> 8
/// 5 steps 1, 1         <- the loop: three instructions a turn
/// 6 add R0, R0, R4
/// 7 forloop R1 -> 5
/// 8 ret R0
/// ```
fn sum_loop() -> Module {
    module(function(
        5,
        0,
        vec![
            Instr::asbx(Op::LOADINT, 0, 0),
            Instr::asbx(Op::LOADINT, 1, 0),
            Instr::asbx(Op::LOADINT, 2, 10),
            Instr::asbx(Op::LOADINT, 3, 1),
            Instr::asbx(Op::FORPREP, 1, 3),
            steps(1, 1),
            Instr::abc(Op::ADD, 0, 0, 4),
            Instr::asbx(Op::FORLOOP, 1, -3),
            Instr::abc(Op::RET, 0, 0, 0),
        ],
    ))
}

/// A loop of the same shape whose turn makes a list and calls it: no
/// instruction of it is faster as machine code.
fn call_loop() -> Module {
    module(function(
        7,
        0,
        vec![
            Instr::asbx(Op::LOADINT, 0, 0),
            Instr::asbx(Op::LOADINT, 1, 0),
            Instr::asbx(Op::LOADINT, 2, 10),
            Instr::asbx(Op::LOADINT, 3, 1),
            Instr::asbx(Op::FORPREP, 1, 4),
            steps(1, 1),
            Instr::abc(Op::NEWLIST, 5, 0, 0),
            Instr::abc(Op::CALL, 5, 0, 0),
            Instr::asbx(Op::FORLOOP, 1, -4),
            Instr::abc(Op::RET, 0, 0, 0),
        ],
    ))
}

/// `fn(a, b) { return a + b }`: its operands are whatever the caller
/// passed.
fn add_args() -> Module {
    module(function(
        3,
        2,
        vec![Instr::abc(Op::ADD, 2, 0, 1), Instr::abc(Op::RET, 2, 0, 0)],
    ))
}

/// `fn(xs) { total = 0; for i in 0..4 { total = total + xs[i] }; return total }`.
///
/// ```text
/// 0 loadint R1, 0      total
/// 1 loadint R2, 0      the window
/// 2 loadint R3, 4
/// 3 loadint R4, 1
/// 4 forprep R2 -> 10
/// 5 steps 1, 1         <- the loop
/// 6 getindex R6, R0, R5
/// 7 nop                the read's position
/// 8 add R1, R1, R6
/// 9 forloop R2 -> 5
/// 10 ret R1
/// ```
fn sum_list() -> Module {
    module(function(
        7,
        1,
        vec![
            Instr::asbx(Op::LOADINT, 1, 0),
            Instr::asbx(Op::LOADINT, 2, 0),
            Instr::asbx(Op::LOADINT, 3, 4),
            Instr::asbx(Op::LOADINT, 4, 1),
            Instr::asbx(Op::FORPREP, 2, 5),
            steps(1, 1),
            Instr::abc(Op::GETINDEX, 6, 0, 5),
            Instr::abc(Op::NOP, 0, 0, 0),
            Instr::abc(Op::ADD, 1, 1, 6),
            Instr::asbx(Op::FORLOOP, 2, -5),
            Instr::abc(Op::RET, 1, 0, 0),
        ],
    ))
}

/// `fn(xs) { for i in 0..4 { xs[i] = i } }`, the write followed by the
/// two `nop`s that carry its positions.
fn fill_list() -> Module {
    module(function(
        6,
        1,
        vec![
            Instr::asbx(Op::LOADINT, 1, 0),
            Instr::asbx(Op::LOADINT, 2, 4),
            Instr::asbx(Op::LOADINT, 3, 1),
            Instr::asbx(Op::FORPREP, 1, 5),
            steps(1, 1),
            Instr::abc(Op::SETINDEX, 0, 4, 4),
            Instr::abc(Op::NOP, 0, 0, 0),
            Instr::abc(Op::NOP, 0, 0, 0),
            Instr::asbx(Op::FORLOOP, 1, -5),
            Instr::abc(Op::RET, 0, 0, 0),
        ],
    ))
}

/// A loop of twenty proven adds, a value printed and called:
///
/// ```text
/// 0 loadint R0, 0      total
/// 1..3                 the window: 0, 3, 1
/// 4 forprep R1 -> 29
/// 5 steps 1, 1         <- the loop
/// 6..25 add R0, R0, R4
/// 26 exhale R5         the interpreter's,
/// 27 call R5           and the VM's
/// 28 forloop R1 -> 5
/// 29 ret R0
/// ```
fn work_and_call() -> Module {
    let mut code = vec![
        Instr::asbx(Op::LOADINT, 0, 0),
        Instr::asbx(Op::LOADINT, 1, 0),
        Instr::asbx(Op::LOADINT, 2, 3),
        Instr::asbx(Op::LOADINT, 3, 1),
        Instr::asbx(Op::FORPREP, 1, 24),
        steps(1, 1),
    ];
    code.extend(std::iter::repeat_n(Instr::abc(Op::ADD, 0, 0, 4), 20));
    code.extend([
        Instr::abc(Op::EXHALE, 5, 1, 0),
        Instr::abc(Op::CALL, 5, 0, 0),
        Instr::asbx(Op::FORLOOP, 1, -24),
        Instr::abc(Op::RET, 0, 0, 0),
    ]);
    module(function(7, 0, code))
}

/// `work_and_call`'s loop with a call by index for its call: the
/// callee is the module's function 1 (`K = 0` of the top level's
/// table), its argument is the loop's variable, and its result is
/// added to the total. `before` is put just before the `callf`.
///
/// ```text
/// 0 loadint R0, 0      total
/// 1 loadint R1, 0      the window
/// 2 loadint R2, 3
/// 3 loadint R3, 1
/// 4 forprep R1 -> the return
/// 5 steps 1, 1         <- the loop
/// 6 add R0, R0, R4     twenty of these: machine code
/// 26 mov R6, R4        the argument, an int machine code holds
///    (`before`)
/// 27 callf R5, n=1, K=0   R5 = f(R6): the VM's
/// 28 add R0, R0, R5    the result, read from the frame
/// 29 forloop R1 -> 5
/// 30 ret R0
/// ```
fn work_and_callf_after(before: Vec<Instr>) -> Module {
    let more = before.len() as i16;
    let mut code = vec![
        Instr::asbx(Op::LOADINT, 0, 0),
        Instr::asbx(Op::LOADINT, 1, 0),
        Instr::asbx(Op::LOADINT, 2, 3),
        Instr::asbx(Op::LOADINT, 3, 1),
        Instr::asbx(Op::FORPREP, 1, 25 + more),
        steps(1, 1),
    ];
    code.extend(std::iter::repeat_n(Instr::abc(Op::ADD, 0, 0, 4), 20));
    code.push(Instr::abc(Op::MOV, 6, 4, 0));
    code.extend(before);
    code.extend([
        Instr::abc(Op::CALLF, 5, 1, 0),
        Instr::abc(Op::ADD, 0, 0, 5),
        Instr::asbx(Op::FORLOOP, 1, -25 - more),
        Instr::abc(Op::RET, 0, 0, 0),
    ]);
    let mut main = function(7, 0, code);
    // `fn(a) { r = a + a, ninety times over; return r }`: enough
    // straight code to get a body of its own, and too much to be written
    // where it is called.
    let mut callee = vec![Instr::abc(Op::ADD, 1, 0, 0)];
    callee.extend(std::iter::repeat_n(Instr::abc(Op::ADD, 1, 1, 1), 90));
    callee.push(Instr::abc(Op::RET, 1, 0, 0));
    main.children.push(Function {
        kind: FuncKind::Pull,
        name: "f".to_string(),
        ..function(2, 1, callee)
    });
    main.callees = vec![1];
    module(main)
}

fn work_and_callf() -> Module {
    work_and_callf_after(Vec::new())
}

#[test]
fn a_callf_among_enough_native_work_is_made_by_the_body() {
    let m = work_and_callf();
    let out = bodies(&m, Rule::Loops, Arch::X86_64).expect("bodies");
    assert_eq!(out.bodies.len(), 2, "the loop's function and the callee");
    // The loop's start alone: the body enters the callee's, or has the runtime
    // make the call, and goes on after it either way.
    assert_eq!(out.bodies[0].resumes, vec![5]);
    assert_eq!(out.report[0].inline, (25, 31), "all of the loop");
    assert!(out.report[0].native.contains(&27), "the `callf` with it");
    // Every way in the bytecode has: the pc after the `callf` is one.
    let every = bodies(&m, Rule::Every, Arch::X86_64).expect("bodies");
    assert_eq!(every.bodies[0].resumes, vec![0, 5, 28]);
    // The checked build leaves every call to the VM's own loop: the
    // body is left at the `callf` and entered again after it.
    let checked = bodies_as(&m, Rule::Every, Arch::X86_64, Mode::Checked).expect("bodies");
    assert_eq!(checked.bodies[0].resumes, vec![0, 5, 28]);
    // A `call` in its place is planned the same.
    let mut with_call = work_and_callf();
    with_call.main.instrs[27] = Instr::abc(Op::CALL, 5, 1, 0);
    let call = bodies(&with_call, Rule::Loops, Arch::X86_64).expect("bodies");
    assert_eq!(call.bodies[0].resumes, out.bodies[0].resumes);
    assert_eq!(call.report[0].native, out.report[0].native);
}

#[test]
fn a_carried_callf_is_weighed_at_its_own_figure() {
    // A loop of thirteen plain instructions and a call: the step mark,
    // ten adds, the argument's move, the loop's own instruction.
    //
    // ```text
    // 5 steps 1, 1
    // 6 add R0, R0, R4     ten of these
    // 16 mov R6, R4
    // 17 the call          R5 = f(R6)
    // 18 forloop R1 -> 5
    // 19 ret R0
    // ```
    let tipped = |call: Instr| {
        let mut code = vec![
            Instr::asbx(Op::LOADINT, 0, 0),
            Instr::asbx(Op::LOADINT, 1, 0),
            Instr::asbx(Op::LOADINT, 2, 3),
            Instr::asbx(Op::LOADINT, 3, 1),
            Instr::asbx(Op::FORPREP, 1, 14),
            steps(1, 1),
        ];
        code.extend(std::iter::repeat_n(Instr::abc(Op::ADD, 0, 0, 4), 10));
        code.extend([
            Instr::abc(Op::MOV, 6, 4, 0),
            call,
            Instr::asbx(Op::FORLOOP, 1, -14),
            Instr::abc(Op::RET, 0, 0, 0),
        ]);
        module(function(7, 0, code))
    };
    // A `callf` carried in a stretch costs the stretch and nothing
    // more: machine code for the thirteen pays for it.
    let by_index = bodies(
        &tipped(Instr::abc(Op::CALLF, 5, 1, 0)),
        Rule::Loops,
        Arch::X86_64,
    )
    .expect("bodies");
    assert_eq!(by_index.bodies.len(), 1, "{:?}", by_index.report[0].why);
    assert_eq!(by_index.bodies[0].resumes, vec![5, 18]);
    assert_eq!(by_index.report[0].inline, (13, 20));
    assert!(!by_index.report[0].native.contains(&17));
    // A `call` there costs the stretch and the runtime's loop started
    // once more, and thirteen instructions do not pay for both: the
    // loop is the bytecode's.
    let by_value = bodies(
        &tipped(Instr::abc(Op::CALL, 5, 1, 0)),
        Rule::Loops,
        Arch::X86_64,
    )
    .expect("bodies");
    assert!(by_value.bodies.is_empty());
    assert!(by_value.report[0].weighed);
    assert_eq!(
        by_value.report[0].why,
        "none of its loops would run faster as machine code"
    );
}

#[test]
fn a_function_that_holds_an_instruction_the_generator_declines_gets_no_body() {
    let m = work_and_callf();
    for arch in [Arch::X86_64, Arch::Aarch64] {
        let known = bodies_as(&m, Rule::Every, arch, Mode::Promoted).expect("bodies");
        assert_eq!(known.bodies.len(), 2, "{arch:?}");
        // Nothing declined: the bodies it always makes.
        let none = bodies_declining(&m, Rule::Every, arch, Mode::Promoted, &[]).expect("bodies");
        assert_eq!(none.code, known.code, "{arch:?}");
        // With `callf` taken for an instruction the generator has no
        // answer for, the function that holds one is the bytecode's:
        // no row, no code, and the report names the instruction as it
        // names any other reason.
        let out =
            bodies_declining(&m, Rule::Every, arch, Mode::Promoted, &[Op::CALLF]).expect("bodies");
        assert!(!out.report[0].compiled, "{arch:?}");
        assert_eq!(
            out.report[0].why,
            "it holds an instruction the generator does not know (`callf` at pc 27)"
        );
        assert_eq!(out.report[0].code_bytes, 0);
        assert!(out.report[0].native.is_empty() && !out.report[0].weighed);
        // The function it calls holds none and keeps its body.
        assert_eq!(out.bodies.len(), 1, "{arch:?}");
        assert_eq!(out.bodies[0].func, 1);
        assert!(out.report[1].compiled);
        assert_eq!(out.report[1].code_bytes, known.report[1].code_bytes);
        // Under every rule that weighs anything, and in every mode.
        for rule in [Rule::Loops, Rule::Every] {
            for mode in [
                Mode::Promoted,
                Mode::Frame,
                Mode::Checked,
                Mode::Walked,
                Mode::WalkedAudited,
            ] {
                let out = bodies_declining(&m, rule, arch, mode, &[Op::CALLF]).expect("bodies");
                assert!(out.bodies.iter().all(|b| b.func != 0), "{rule:?} {mode:?}");
                assert!(out.report[0].why.contains("`callf` at pc 27"));
            }
        }
        // The rule that gives no function a body says that.
        let out =
            bodies_declining(&m, Rule::None, arch, Mode::Promoted, &[Op::CALLF]).expect("bodies");
        assert_eq!(out.report[0].why, "the rule gives no function a body");
        // An instruction the function does not hold declines nothing.
        let out =
            bodies_declining(&m, Rule::Every, arch, Mode::Promoted, &[Op::CALLM]).expect("bodies");
        assert_eq!(out.code, known.code, "{arch:?}");
    }
}

/// `fn(xs) { c = 0; for b in xs { if b { c = c + 1 } }; return c }`.
///
/// ```text
/// 0 loadint R1, 0      c
/// 1 loadint R6, 1
/// 2 mov R2, R0         what the loop walks
/// 3 iterprep R2        R3 = its items, R4 = 0
/// 4 iternext R2 -> 9   <- the loop: R5 = the next item
/// 5 steps 1, 1
/// 6 testn R5 -> 8
/// 7 add R1, R1, R6
/// 8 loop -> 4
/// 9 ret R1
/// ```
fn count_true() -> Module {
    module(function(
        7,
        1,
        vec![
            Instr::asbx(Op::LOADINT, 1, 0),
            Instr::asbx(Op::LOADINT, 6, 1),
            Instr::abc(Op::MOV, 2, 0, 0),
            Instr::abc(Op::ITERPREP, 2, 0, 0),
            Instr::asbx(Op::ITERNEXT, 2, 4),
            steps(1, 1),
            Instr::asbx(Op::TESTN, 5, 1),
            Instr::abc(Op::ADD, 1, 1, 6),
            Instr::asbx(Op::LOOP, 0, -5),
            Instr::abc(Op::RET, 1, 0, 0),
        ],
    ))
}

/// `fn(xs) { for i in 0..4 { xs.push(i) }; return xs }`, the receiver
/// and the value moved to the call's registers as the lowering has
/// them.
///
/// ```text
/// 0..2                 the window: 0, 4, 1
/// 3 forprep R1 -> 9
/// 4 steps 1, 1         <- the loop
/// 5 mov R5, R0         the list
/// 6 mov R6, R4         the value
/// 7 callm R5, "push", 1
/// 8 forloop R1 -> 4
/// 9 ret R0
/// ```
fn push_all() -> Module {
    let mut f = function(
        7,
        1,
        vec![
            Instr::asbx(Op::LOADINT, 1, 0),
            Instr::asbx(Op::LOADINT, 2, 4),
            Instr::asbx(Op::LOADINT, 3, 1),
            Instr::asbx(Op::FORPREP, 1, 5),
            steps(1, 1),
            Instr::abc(Op::MOV, 5, 0, 0),
            Instr::abc(Op::MOV, 6, 4, 0),
            Instr::abc(Op::CALLM, 5, 0, 1),
            Instr::asbx(Op::FORLOOP, 1, -5),
            Instr::abc(Op::RET, 0, 0, 0),
        ],
    );
    f.constants = vec![Constant::Str("push".to_string())];
    module(f)
}

#[test]
fn a_loop_over_a_lists_items_and_a_loop_that_pushes_get_bodies() {
    let out = bodies(&count_true(), Rule::Loops, Arch::X86_64).expect("bodies");
    assert_eq!(out.bodies[0].resumes, vec![4]);
    assert_eq!(
        out.report[0].inline,
        (5, 10),
        "the next item, the mark, the test, the add and the jump back"
    );
    let out = bodies(&push_all(), Rule::Loops, Arch::X86_64).expect("bodies");
    assert_eq!(out.bodies[0].resumes, vec![4]);
    assert_eq!(out.report[0].inline, (5, 10));
}

/// [`count_true`]'s loop with `call` in each turn and then `adds` more
/// adds of two proven ints.
fn walk_and_call(call: Vec<Instr>, adds: usize) -> Module {
    let turn = 3 + (call.len() + adds) as i16;
    let mut instrs = vec![
        Instr::asbx(Op::LOADINT, 1, 0),
        Instr::asbx(Op::LOADINT, 6, 1),
        Instr::abc(Op::MOV, 2, 0, 0),
        Instr::abc(Op::ITERPREP, 2, 0, 0),
        Instr::asbx(Op::ITERNEXT, 2, turn - 1),
        steps(1, 1),
    ];
    instrs.extend(call);
    instrs.extend(std::iter::repeat_n(Instr::abc(Op::ADD, 1, 1, 6), adds));
    instrs.push(Instr::asbx(Op::LOOP, 0, -turn));
    instrs.push(Instr::abc(Op::RET, 1, 0, 0));
    let mut f = function(9, 1, instrs);
    f.constants = vec![Constant::Str("len".to_string())];
    f.lists = vec![vec![Operand::Reg(5)], vec![Operand::Reg(0)]];
    module(f)
}

/// An item whose method is called owns memory, and is read as any other: a
/// loop that calls a method of its items pays with as much work of its own as
/// one that calls a method of another value, by a window and by a list alike.
#[test]
fn a_loop_that_calls_a_method_of_its_items_is_weighed_as_any_other() {
    let window = |r: u8| vec![Instr::abc(Op::MOV, 7, r, 0), Instr::abc(Op::CALLM, 7, 0, 0)];
    let list = |l: u8| vec![Instr::abc(Op::CALLM_L, 7, 0, l)];
    for (said, item, other) in [("window", window(5), window(0)), ("list", list(0), list(1))] {
        let least = |call: &Vec<Instr>| {
            let pays = |adds: &usize| weighed(&walk_and_call(call.clone(), *adds)).0;
            (0..20).find(pays).expect("enough adds")
        };
        assert_eq!(least(&item), least(&other), "{said}");
    }
}

/// `fn(m) { t = 0; for i in 0..4 { t = t + m.x; m.y = t }; return t }`.
///
/// ```text
/// 0 loadint R1, 0      t
/// 1..3                 the window: 0, 4, 1
/// 4 forprep R2 -> 10
/// 5 steps 1, 1         <- the loop
/// 6 getfield R6, R0, "x"
/// 7 add R1, R1, R6
/// 8 setfield R0, "y", R1
/// 9 forloop R2 -> 5
/// 10 ret R1
/// ```
fn sum_fields() -> Module {
    let mut f = function(
        7,
        1,
        vec![
            Instr::asbx(Op::LOADINT, 1, 0),
            Instr::asbx(Op::LOADINT, 2, 0),
            Instr::asbx(Op::LOADINT, 3, 4),
            Instr::asbx(Op::LOADINT, 4, 1),
            Instr::asbx(Op::FORPREP, 2, 5),
            steps(1, 1),
            Instr::abc(Op::GETFIELD, 6, 0, 0),
            Instr::abc(Op::ADD, 1, 1, 6),
            Instr::abc(Op::SETFIELD, 0, 1, 1),
            Instr::asbx(Op::FORLOOP, 2, -5),
            Instr::abc(Op::RET, 1, 0, 0),
        ],
    );
    f.constants = vec![
        Constant::Str("x".to_string()),
        Constant::Str("y".to_string()),
    ];
    module(f)
}

#[test]
fn a_loop_that_reads_and_writes_a_maps_fields_gets_a_body() {
    let out = bodies(&sum_fields(), Rule::Loops, Arch::X86_64).expect("bodies");
    assert_eq!(out.bodies.len(), 1);
    assert_eq!(out.bodies[0].resumes, vec![5], "entered at the loop");
}

/// A module whose top level only makes one function, `child`.
fn with_child(child: Function) -> Module {
    let mut main = function(
        1,
        0,
        vec![Instr::abx(Op::CLOSURE, 0, 0), Instr::abc(Op::RET, 0, 0, 0)],
    );
    main.children.push(Function {
        kind: FuncKind::Pull,
        name: "f".to_string(),
        ..child
    });
    module(main)
}

#[test]
fn a_function_that_may_have_one_variable_twice_gets_no_body() {
    // The lowering gives a captured variable one upvalue in a function. A
    // module made by hand may give it two, there or further out, and then a
    // write by one number would leave what is in view by the other.
    let up = |kind, index| UpvalDesc { kind, index };
    let local = |index| up(UpvalKind::ParentLocal, index);
    let outer = |index| up(UpvalKind::ParentUpvalue, index);
    for (own, inner, bodies) in [
        // Each its own variable: the same number of the other kind is one.
        (
            vec![local(0), local(1), outer(0)],
            vec![outer(0), outer(1), local(0)],
            vec![1, 2],
        ),
        (vec![local(0), local(1)], vec![outer(1), outer(1)], vec![1]),
        (vec![local(1), local(0), local(1)], vec![outer(0)], vec![]),
        (vec![outer(2), outer(2)], vec![], vec![]),
    ] {
        let work = |upvalues| {
            let mut code = vec![Instr::asbx(Op::LOADINT, 1, 1)];
            code.extend(std::iter::repeat_n(Instr::abc(Op::ADD, 1, 1, 1), 40));
            code.push(Instr::abc(Op::RET, 1, 0, 0));
            Function {
                upvalues,
                ..function(2, 1, code)
            }
        };
        let said = format!("{own:?}, {inner:?}");
        let mut f = work(own);
        f.children = vec![work(inner)];
        let m = with_child(f);
        let out = every(&m, Arch::X86_64, None);
        let have: Vec<u32> = out.bodies.iter().map(|b| b.func).collect();
        let have: Vec<u32> = have.into_iter().filter(|f| *f > 0).collect();
        assert_eq!(have, bodies, "{said}");
        for func in [1, 2].into_iter().filter(|f| !bodies.contains(f)) {
            let why = &out.report[func as usize].why;
            assert_eq!(why, "two of its captured variables may be one variable");
        }
    }
}

#[test]
fn a_functions_straight_code_gets_a_body_when_there_is_enough_of_it() {
    // `fn(a) { r = 1; r = r + r, forty times; return r }`: ints the
    // type pass proves from the second instruction on.
    let mut code = vec![Instr::asbx(Op::LOADINT, 1, 1)];
    code.extend(std::iter::repeat_n(Instr::abc(Op::ADD, 1, 1, 1), 40));
    code.push(Instr::abc(Op::RET, 1, 0, 0));
    let m = with_child(function(2, 1, code));
    let out = bodies(&m, Rule::Loops, Arch::X86_64).expect("bodies");
    assert_eq!(out.bodies.len(), 1);
    assert_eq!(out.bodies[0].func, 1);
    assert_eq!(
        out.bodies[0].resumes,
        vec![0],
        "entered at the function's first instruction"
    );
    assert_eq!(out.report[1].inline, (41, 42), "all but the return");
    // The top level runs once: its straight code is the bytecode's.
    assert_eq!(out.report[0].why, "it has no loop");
    // Two instructions do not pay for entering and leaving.
    let short = function(
        3,
        2,
        vec![Instr::abc(Op::ADD, 2, 0, 1), Instr::abc(Op::RET, 2, 0, 0)],
    );
    let out = bodies(&with_child(short), Rule::Loops, Arch::X86_64).expect("bodies");
    assert!(out.bodies.is_empty());
    assert!(out.report[1].weighed);
    assert_eq!(out.report[1].why, "it would not run faster as machine code");
}

/// Functions are made side by side, and nobody can tell from what comes out how many
/// threads there were: the bytes, the rows and the report are the same.
#[test]
fn any_number_of_threads_makes_the_same() {
    let mut src = String::new();
    for n in 0..60 {
        // A function of its own length each, and every seventh with a loop that calls
        // the one before it.
        let work = format!("  s = s * {n} + 1 - s\n").repeat(3 + n % 11);
        let calls = match n % 7 == 6 {
            true => format!("  for i in 0..x {{ s = s + f{}(i) }}\n", n - 1),
            false => "  for i in 0..x { s = s + i }\n".to_string(),
        };
        src += &format!("pull f{n}(x) {{\n  roll s = x\n{work}{calls}  snuff s\n}}\n");
    }
    src += "for j in 0..9 {\n";
    (0..60).for_each(|n| src += &format!("  f{n}(j)\n"));
    src += "}\n";
    let ast = cigscript::syntax::parse(&src).expect("the script parses");
    let bytes = cigscript::lower::module_bytes(&ast, "t.cig").expect("the script lowers");
    let m = cigscript::cig_bytecode::parse_module(&bytes).expect("the module reads");
    for to in EACH {
        let made = [1, 2, 3, 8, 64].map(|threads| {
            cig_codegen::use_threads(threads);
            bodies(&m, Rule::Loops, to).expect("bodies")
        });
        cig_codegen::use_threads(1);
        let one = &made[0];
        assert!(one.bodies.len() >= 60, "{} bodies", one.bodies.len());
        for other in &made[1..] {
            assert!(one.code == other.code, "{to:?}: the same bytes");
            assert_eq!(one.bodies, other.bodies);
            assert_eq!(format!("{:?}", one.report), format!("{:?}", other.report));
        }
    }
}

#[test]
fn what_nothing_calls_gets_no_body_and_what_is_called_seldom_only_its_loops() {
    let work = "roll s = x\n".to_string() + &"  s = s * 2 + 1 - s\n".repeat(12);
    let src = format!(
        "pull never(x) {{\n  {work}  snuff s\n}}\npull twice(x) {{\n  {work}  snuff s\n}}\npull fourth(x) {{\n  {work}  snuff s\n}}\npull turns(x) {{\n  {work}  for i in 0..x {{ s = s + i }}\n  snuff s\n}}\ntwice(1)\ntwice(2)\nfourth(1)\nfourth(2)\nfourth(3)\nfourth(4)\nturns(9)\n"
    );
    let ast = cigscript::syntax::parse(&src).expect("the script parses");
    let bytes = cigscript::lower::module_bytes(&ast, "t.cig").expect("the script lowers");
    let m = cigscript::cig_bytecode::parse_module(&bytes).expect("the module reads");
    let out = bodies(&m, Rule::Loops, Arch::X86_64).expect("bodies");
    let why = |func: usize| out.report[func].why.as_str();
    assert_eq!(why(1), "nothing in the program calls it");
    let seldom = "it is called seldom, and no loop of it would run faster as machine code";
    assert_eq!(why(2), seldom, "two calls of straight code");
    let have: Vec<u32> = out.bodies.iter().map(|b| b.func).collect();
    assert_eq!(have, [3, 4]);
    assert_eq!(out.bodies[0].resumes, [0], "four calls of the same");
    // The loop has its way in, and what is in front of it is the bytecode's.
    assert!(!out.bodies[1].resumes.contains(&0), "{:?}", out.bodies[1]);
}

/// The VM runs what a function begins with up to its first native instruction. A variable that a walk's
/// function shares has a cell in the bytecode, and that is made there. A body that has none begins where
/// its function does.
#[test]
fn a_body_begins_where_its_function_does_if_only_cells_stood_in_front() {
    let begins = |more: &str| {
        let src = format!("pull each(xs, f) {{\n  for x in xs {{ f(x) }}\n}}\npull sums(xs) {{\n  roll t = 0\n  roll n = 1\n{more}  each(xs, pack(x) {{\n    t += x\n    n = n * 2\n  }})\n  snuff [t, n]\n}}\nfor i in 0..100 {{ sums([i, 2, 3]) }}\n");
        let ast = cigscript::syntax::parse(&src).expect("the script parses");
        let bytes = cigscript::lower::module_bytes(&ast, "t.cig").expect("the script lowers");
        let m = cigscript::cig_bytecode::parse_module(&bytes).expect("the module reads");
        let out = bodies(&m, Rule::Loops, Arch::X86_64).expect("bodies");
        let sums = out.bodies.iter().find(|body| body.func == 2);
        sums.expect("one for `sums`").resumes[0]
    };
    assert_eq!(begins(""), 0);
    // A function that is made shares one of the two, so that one has its cell.
    assert!(begins("  stick g = pack() => t\n") > 0);
}

#[test]
fn a_call_among_enough_native_work_is_carried_in_a_stretch() {
    let out = bodies(&work_and_call(), Rule::Loops, Arch::X86_64).expect("bodies");
    assert_eq!(out.bodies.len(), 1);
    // The loop's start, and the instruction after the stretch that
    // holds the call: where the bytecode comes back to machine code
    // when the runtime could not carry the call.
    assert_eq!(out.bodies[0].resumes, vec![5, 28]);
    assert_eq!(
        out.report[0].inline,
        (22, 30),
        "the step mark, the adds and the `forloop`"
    );
}

#[test]
fn a_loop_that_reads_a_list_by_an_int_gets_a_body() {
    let out = bodies(&sum_list(), Rule::Loops, Arch::X86_64).expect("bodies");
    assert_eq!(out.bodies.len(), 1);
    assert_eq!(out.bodies[0].resumes, vec![5]);
    // The loop's five instructions: the step mark, the read, its `nop`,
    // the add and the `forloop`.
    assert_eq!(out.report[0].inline, (5, 11));
    let out = bodies(&fill_list(), Rule::Loops, Arch::X86_64).expect("bodies");
    assert_eq!(out.bodies[0].resumes, vec![4]);
    assert_eq!(out.report[0].inline, (5, 10));
}

/// A loop that builds `"k${i}"` each turn and hands it to `last`, as
/// the lowering has it: the two marks a loop's first statement makes,
/// the constant, the value moved beside it, the string built.
///
/// ```text
/// 0..2                 the window: 0, 4, 1
/// 3 forprep R1 -> past the loop
/// 4 steps 1, 1         <- the loop
/// 5 steps 1, 1
/// 6 loadk R7, "k"
/// 7 mov R8, R4
/// 8 interp R6, R7, x1
/// ...                  `last`
/// forloop R1 -> 4
/// ret R0
/// ```
fn built_string_loop(last: Vec<Instr>) -> Module {
    let turn = 6 + last.len() as i16;
    let mut instrs = vec![
        Instr::asbx(Op::LOADINT, 1, 0),
        Instr::asbx(Op::LOADINT, 2, 4),
        Instr::asbx(Op::LOADINT, 3, 1),
        Instr::asbx(Op::FORPREP, 1, turn),
        steps(1, 1),
        steps(1, 1),
        Instr::abx(Op::LOADK, 7, 0),
        Instr::abc(Op::MOV, 8, 4, 0),
        Instr::abc(Op::INTERP, 6, 7, 3),
    ];
    instrs.extend(last);
    instrs.push(Instr::asbx(Op::FORLOOP, 1, -turn));
    instrs.push(Instr::abc(Op::RET, 0, 0, 0));
    let mut f = function(10, 1, instrs);
    f.constants = vec![
        Constant::Str("k".to_string()),
        Constant::Str("push".to_string()),
    ];
    module(f)
}

/// What the plan says of the one function of `m`: whether it has a
/// body, and why not.
fn weighed(m: &Module) -> (bool, String) {
    let out = bodies(m, Rule::Loops, Arch::X86_64).expect("bodies");
    (!out.bodies.is_empty(), out.report[0].why.clone())
}

#[test]
fn a_loop_whose_work_is_the_runtimes_one_call_at_a_time_gets_no_body() {
    let no = "none of its loops would run faster as machine code";
    // `m["k${i}${a}${b}"] = i`, with more parts than a body hands over with no
    // frame: the write by a string meets no list, and its
    // two `nop`s are nobody's work. What is left for machine code is
    // the two marks, a move and the loop's own instruction
    // (cig-compile#117: the first loop of `maps`).
    let write = vec![
        Instr::abc(Op::SETINDEX, 0, 6, 4),
        Instr::abc(Op::NOP, 0, 0, 0),
        Instr::abc(Op::NOP, 0, 0, 0),
    ];
    assert_eq!(weighed(&built_string_loop(write)), (false, no.to_string()));
    // `xs.push("k${i}${a}${b}")`: the push is the runtime's own function, at
    // half the interpreter's method call, and the loop keeps its body
    // (`strings`).
    let push = vec![Instr::abc(Op::MOV, 5, 0, 0), Instr::abc(Op::CALLM, 5, 1, 1)];
    assert_eq!(weighed(&built_string_loop(push)), (true, String::new()));
}

/// A loop of four turns whose one statement is `work`, after the
/// function's first instructions `first` (which end with the loop's
/// window in R2..R4, so the index is R5), as the lowering has it: the
/// two marks a loop's first statement makes, the statement, the loop's
/// own instruction.
fn small_loop(first: Vec<Instr>, work: Vec<Instr>) -> (Module, u32) {
    let head = first.len() as u32 + 1;
    let turn = work.len() as i16 + 3;
    let mut instrs = first;
    instrs.push(Instr::asbx(Op::FORPREP, 2, turn));
    instrs.extend([steps(1, 1), steps(1, 1)]);
    instrs.extend(work);
    instrs.push(Instr::asbx(Op::FORLOOP, 2, -turn));
    instrs.push(Instr::abc(Op::RET, 1, 0, 0));
    let mut f = function(9, 2, instrs);
    f.constants = vec![Constant::Float(0.0)];
    (module(f), head)
}

#[test]
fn a_small_loop_of_inline_forms_keeps_its_body() {
    // Each of these runs 1.9 to 3.4 times the instructions as bytecode
    // (`docs/research/data/plan-costs/micro`). A loop of one or two
    // inline forms is three or four instructions of the interpreter's
    // with its pair of marks counted in one, and a share of an entry
    // and a leave is charged against its machine code every turn: at a
    // tenth of them (`turns` = 10) the first three lost their bodies.
    // `countto` is the plainest loop of the kind and keeps its body by
    // a wider margin.
    let window = |limit: Instr| {
        vec![
            Instr::asbx(Op::LOADINT, 2, 0),
            limit,
            Instr::asbx(Op::LOADINT, 4, 1),
        ]
    };
    let four = || Instr::asbx(Op::LOADINT, 3, 4);
    let with = |total: Instr, limit: Instr| {
        let mut first = vec![total];
        first.extend(window(limit));
        first
    };
    let cases = [
        // `addany`: `t += x`, x of unknown type (an argument here, a
        // list's element there).
        (
            "addany",
            with(Instr::asbx(Op::LOADINT, 1, 0), four()),
            vec![Instr::abc(Op::ADD, 1, 1, 0)],
        ),
        // `float`: the same on a float total.
        (
            "float",
            with(Instr::abx(Op::LOADK, 1, 0), four()),
            vec![Instr::abc(Op::ADD, 1, 1, 0)],
        ),
        // `sumidx`: `t += xs[k]`, k of unknown type.
        (
            "sumidx",
            with(Instr::asbx(Op::LOADINT, 1, 0), four()),
            vec![
                Instr::abc(Op::GETINDEX, 7, 0, 1),
                Instr::abc(Op::NOP, 0, 0, 0),
                Instr::abc(Op::ADD, 1, 1, 7),
            ],
        ),
        // `countto`: `for i in 0..n { t += i }`, n of unknown type.
        (
            "countto",
            with(Instr::asbx(Op::LOADINT, 1, 0), Instr::abc(Op::MOV, 3, 0, 0)),
            vec![Instr::abc(Op::ADD, 1, 1, 5)],
        ),
    ];
    for (name, first, work) in cases {
        let (m, head) = small_loop(first, work);
        let out = bodies(&m, Rule::Loops, Arch::X86_64).expect("bodies");
        assert_eq!(out.bodies.len(), 1, "{name} has a body");
        assert_eq!(out.bodies[0].resumes, vec![head], "{name}");
    }
}

/// A loop the plan leaves to the interpreter with no profile: a list made
/// (the runtime's, a call as machine code) and three differences of the
/// function's two arguments, whose types nothing proves.
///
/// ```text
///  0..=2 loadint       the window in R2..R4
///  3 forprep R2 -> 11
///  4 steps 1, 1        <- the loop
///  5 steps 1, 1
///  6 interp R6, R3, 1
///  7 sub R7, R0, R1
///  8 sub R8, R0, R1
///  9 sub R9, R0, R1
/// 10 forloop R2 -> 4
/// 11 ret R7
/// ```
fn three_differences() -> Module {
    let f = function(
        10,
        2,
        vec![
            Instr::asbx(Op::LOADINT, 2, 0),
            Instr::asbx(Op::LOADINT, 3, 4),
            Instr::asbx(Op::LOADINT, 4, 1),
            Instr::asbx(Op::FORPREP, 2, 7),
            steps(1, 1),
            steps(1, 1),
            Instr::abc(Op::INTERP, 6, 3, 3),
            Instr::abc(Op::SUB, 7, 0, 1),
            Instr::abc(Op::SUB, 8, 0, 1),
            Instr::abc(Op::SUB, 9, 0, 1),
            Instr::asbx(Op::FORLOOP, 2, -7),
            Instr::abc(Op::RET, 7, 0, 0),
        ],
    );
    module(f)
}

/// The plan weighs a register held on a guess as the body runs it
/// (decision 0010): an instruction on held registers is the proven
/// form, at the proven form's figure, where with no profile it is a
/// form that tests its operands, with its failures counted. So a loop
/// the plan leaves to the interpreter with no profile can be worth
/// machine code from one. A site whose record has more than one tag
/// holds nothing, and neither does a build that keeps every register
/// in the frame: both are weighed as with no profile.
#[test]
fn the_plan_weighs_a_register_held_on_a_guess_as_the_proven_form_it_runs() {
    let m = three_differences();
    let no = "none of its loops would run faster as machine code";
    assert_eq!(weighed(&m), (false, no.to_string()));
    let ints = || operands(TagSet::INT, TagSet::INT);
    let from = |p: &Profile, mode: Mode| {
        let out = bodies_from(&m, Rule::Loops, Arch::X86_64, mode, Some(p)).expect("bodies");
        out.bodies
            .iter()
            .map(|b| b.resumes.clone())
            .collect::<Vec<_>>()
    };
    // Both arguments held as ints: three proven differences.
    let seen = profile_of(0, vec![(7, ints()), (8, ints()), (9, ints())]);
    assert_eq!(
        cig_codegen::held_guesses(&m, &seen)
            .iter()
            .map(|g| g.reg)
            .collect::<Vec<_>>(),
        vec![0, 1]
    );
    assert_eq!(
        from(&seen, Mode::Promoted),
        vec![vec![4]],
        "the loop is machine code, entered at its first pc"
    );
    // One site saw a float too on its left: that argument is held at
    // no site, every difference tests it, and the loop is left as it
    // is with no profile.
    let both = TagSet::INT.join(TagSet::FLOAT);
    let wider = profile_of(
        0,
        vec![(7, ints()), (8, operands(both, TagSet::INT)), (9, ints())],
    );
    assert_eq!(
        cig_codegen::held_guesses(&m, &wider)
            .iter()
            .map(|g| g.reg)
            .collect::<Vec<_>>(),
        vec![1],
        "the right operand alone"
    );
    assert_eq!(from(&wider, Mode::Promoted), Vec::<Vec<u32>>::new());
    // A build that holds no register holds no guess.
    assert_eq!(from(&seen, Mode::Frame), Vec::<Vec<u32>>::new());
    // With a body for every function nothing is weighed: the same
    // bodies and resume points from a profile as from none.
    let every_from = |p: Option<&Profile>| {
        let out = bodies_from(&m, Rule::Every, Arch::X86_64, Mode::Promoted, p).expect("bodies");
        out.bodies
            .iter()
            .map(|b| b.resumes.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(every_from(Some(&seen)), every_from(None));
}

/// An outer loop that holds two loops: `call_loop`'s, which makes a
/// list and calls it and is left to the interpreter whole, and
/// `three_differences`', which a profile that holds both arguments
/// makes worth machine code where it stands alone.
///
/// ```text
///  0..=2 loadint         the outer window in R2..R4
///  3 forprep R2 -> 25
///  4 steps 1, 1          <- the outer loop
///  5..=7 loadint         a window in R6..R8
///  8 forprep R6 -> 13
///  9 steps 2, 1          <- the loop of calls
/// 10 newlist R11
/// 11 call R11
/// 12 forloop R6 -> 9
/// 13..=15 loadint       a window in R12..R14
/// 16 forprep R12 -> 24
/// 17 steps 2, 1          <- the loop of differences
/// 18 steps 2, 1
/// 19 interp R16, R13, 1
/// 20 sub R17, R0, R1
/// 21 sub R18, R0, R1
/// 22 sub R19, R0, R1
/// 23 forloop R12 -> 17
/// 24 forloop R2 -> 4
/// 25 ret R0
/// ```
fn calls_beside_differences() -> Module {
    let f = function(
        20,
        2,
        vec![
            Instr::asbx(Op::LOADINT, 2, 0),
            Instr::asbx(Op::LOADINT, 3, 4),
            Instr::asbx(Op::LOADINT, 4, 1),
            Instr::asbx(Op::FORPREP, 2, 21),
            steps(1, 1),
            Instr::asbx(Op::LOADINT, 6, 0),
            Instr::asbx(Op::LOADINT, 7, 10),
            Instr::asbx(Op::LOADINT, 8, 1),
            Instr::asbx(Op::FORPREP, 6, 4),
            steps(2, 1),
            Instr::abc(Op::NEWLIST, 11, 0, 0),
            Instr::abc(Op::CALL, 11, 0, 0),
            Instr::asbx(Op::FORLOOP, 6, -4),
            Instr::asbx(Op::LOADINT, 12, 0),
            Instr::asbx(Op::LOADINT, 13, 4),
            Instr::asbx(Op::LOADINT, 14, 1),
            Instr::asbx(Op::FORPREP, 12, 7),
            steps(2, 1),
            steps(2, 1),
            Instr::abc(Op::INTERP, 16, 13, 3),
            Instr::abc(Op::SUB, 17, 0, 1),
            Instr::abc(Op::SUB, 18, 0, 1),
            Instr::abc(Op::SUB, 19, 0, 1),
            Instr::asbx(Op::FORLOOP, 12, -7),
            Instr::asbx(Op::FORLOOP, 2, -21),
            Instr::abc(Op::RET, 0, 0, 0),
        ],
    );
    module(f)
}

/// The bodies' functions and resume points of `m` under the plan's own
/// rule, compiled from `profile`.
fn planned_from(m: &Module, profile: Option<&Profile>) -> Vec<(u32, Vec<u32>)> {
    let out = bodies_from(m, Rule::Loops, Arch::X86_64, Mode::Promoted, profile).expect("bodies");
    out.bodies
        .iter()
        .map(|b| (b.func, b.resumes.clone()))
        .collect()
}

/// A loop that a profile makes worth machine code is so beside a loop that the
/// interpreter keeps, as where it stands alone. The loop of calls stays the
/// interpreter's, and the loop around both is not drawn in around it: a stretch
/// that held it would run its calls slower than the VM's own loop does.
#[test]
fn a_loop_a_profile_makes_worth_machine_code_is_so_beside_one_the_interpreter_keeps() {
    let m = calls_beside_differences();
    let ints = || operands(TagSet::INT, TagSet::INT);
    let seen = profile_of(0, vec![(20, ints()), (21, ints()), (22, ints())]);
    assert_eq!(
        cig_codegen::held_guesses(&m, &seen)
            .iter()
            .map(|g| g.reg)
            .collect::<Vec<_>>(),
        vec![0, 1],
        "both arguments are held"
    );
    assert_eq!(planned_from(&m, None), Vec::new(), "with none it is left");
    let out = bodies_from(&m, Rule::Loops, Arch::X86_64, Mode::Promoted, Some(&seen));
    let native = &out.expect("bodies").report[0].native;
    assert!((17..24).all(|pc| native.contains(&pc)), "{native:?}");
    assert!((9..13).all(|pc| !native.contains(&pc)), "{native:?}");
    // The loop of differences alone is taken from the same records.
    let alone = profile_of(0, vec![(7, ints()), (8, ints()), (9, ints())]);
    assert_eq!(
        planned_from(&three_differences(), Some(&alone)),
        vec![(0, vec![4])]
    );
}

/// [`three_differences`] with the minuend moved to a register of its
/// own first, and `differences` of them: the moved value is held on a
/// guess that is guarded after the `mov`, every turn. What it is moved
/// from is held on none, since another difference reads it too.
///
/// ```text
///  0 sub R5, R0, R1    which saw an int and a float in R0
///  1..=3 loadint       the window in R2..R4
///  4 forprep R2 -> ..
///  5 steps 1, 1        <- the loop
///  6 steps 1, 1
///  7 interp R6, R3, 1
///  8 mov R7, R0
///  9.. sub R8.., R7, R1
///  .. forloop R2 -> 5
///  .. ret R0
/// ```
fn moved_differences(differences: u32) -> Module {
    let turn = 5 + differences as i16;
    let mut instrs = vec![
        Instr::abc(Op::SUB, 5, 0, 1),
        Instr::asbx(Op::LOADINT, 2, 0),
        Instr::asbx(Op::LOADINT, 3, 4),
        Instr::asbx(Op::LOADINT, 4, 1),
        Instr::asbx(Op::FORPREP, 2, turn),
        steps(1, 1),
        steps(1, 1),
        Instr::abc(Op::INTERP, 6, 3, 3),
        Instr::abc(Op::MOV, 7, 0, 0),
    ];
    for n in 0..differences as u8 {
        instrs.push(Instr::abc(Op::SUB, 8 + n, 7, 1));
    }
    instrs.push(Instr::asbx(Op::FORLOOP, 2, -turn));
    instrs.push(Instr::abc(Op::RET, 0, 0, 0));
    module(function(8 + differences, 2, instrs))
}

/// The guard of a result held on a guess is weighed where the body is
/// compiled. With two differences the loop would pay as machine code, and
/// does not once the moved value's guard is counted; with three it pays all
/// the same, and is entered at its first pc.
#[test]
fn the_guard_of_a_held_result_is_weighed_where_the_body_is_compiled() {
    let ints = || operands(TagSet::INT, TagSet::INT);
    let both = operands(TagSet::INT.join(TagSet::FLOAT), TagSet::INT);
    let seen = |differences: u32| {
        let first = (0, both.clone());
        let each = (0..differences).map(|n| (9 + n, ints()));
        profile_of(0, std::iter::once(first).chain(each).collect())
    };
    for differences in [2, 3] {
        let m = moved_differences(differences);
        assert_eq!(
            cig_codegen::held_guesses(&m, &seen(differences))
                .iter()
                .map(|g| g.reg)
                .collect::<Vec<_>>(),
            vec![1, 7],
            "{differences}: the subtrahend from the call, the moved value from the `mov`"
        );
    }
    assert_eq!(
        planned_from(&moved_differences(2), Some(&seen(2))),
        Vec::new(),
        "the guard takes the loop past what it saves"
    );
    assert_eq!(
        planned_from(&moved_differences(3), Some(&seen(3))),
        vec![(0, vec![5])]
    );
}

/// A value whose definition does not reach a recorded read on every
/// way is not held: `for x in items { if c { t = t + x } }`. The add
/// saw floats, and says nothing of the items the test sends past it;
/// the item's guard would sit where the item is taken, and fail on
/// each of those.
///
/// ```text
/// 0 loadk R2, 0.0      t
/// 1 mov R3, R0         what the loop walks
/// 2 iterprep R3        R4 = its items, R5 = 0
/// 3 iternext R3 -> 8   <- the loop: R6 = the next item
/// 4 steps 1, 1
/// 5 testn R1 -> 7
/// 6 add R2, R2, R6
/// 7 loop -> 3
/// 8 ret R2
/// ```
fn sum_if() -> Module {
    let mut f = function(
        8,
        2,
        vec![
            Instr::abx(Op::LOADK, 2, 0),
            Instr::abc(Op::MOV, 3, 0, 0),
            Instr::abc(Op::ITERPREP, 3, 0, 0),
            Instr::asbx(Op::ITERNEXT, 3, 4),
            steps(1, 1),
            Instr::asbx(Op::TESTN, 1, 1),
            Instr::abc(Op::ADD, 2, 2, 6),
            Instr::asbx(Op::LOOP, 0, -5),
            Instr::abc(Op::RET, 2, 0, 0),
        ],
    );
    f.constants = vec![Constant::Float(0.0)];
    module(f)
}

#[test]
fn a_value_that_does_not_reach_a_recorded_read_on_every_way_is_not_held() {
    let m = sum_if();
    let seen = profile_of(0, vec![(6, operands(TagSet::FLOAT, TagSet::FLOAT))]);
    assert_eq!(
        cig_codegen::held_guesses(&m, &seen),
        Vec::new(),
        "neither the item nor the sum"
    );
    // The same walk with the add on every way holds the item.
    let always = {
        let mut f = function(
            8,
            2,
            vec![
                Instr::abx(Op::LOADK, 2, 0),
                Instr::abc(Op::MOV, 3, 0, 0),
                Instr::abc(Op::ITERPREP, 3, 0, 0),
                Instr::asbx(Op::ITERNEXT, 3, 3),
                steps(1, 1),
                Instr::abc(Op::ADD, 2, 2, 6),
                Instr::asbx(Op::LOOP, 0, -4),
                Instr::abc(Op::RET, 2, 0, 0),
            ],
        );
        f.constants = vec![Constant::Float(0.0)];
        module(f)
    };
    let seen = profile_of(0, vec![(5, operands(TagSet::FLOAT, TagSet::FLOAT))]);
    assert_eq!(
        cig_codegen::held_guesses(&always, &seen)
            .iter()
            .map(|g| g.reg)
            .collect::<Vec<_>>(),
        vec![6],
        "the item, guarded where it is taken"
    );
}

#[test]
fn the_rule_none_gives_no_function_a_body() {
    let out = bodies(&sum_loop(), Rule::None, Arch::X86_64).expect("bodies");
    assert!(out.bodies.is_empty() && out.code.is_empty());
    assert_eq!(out.rule, Rule::None);
    assert_eq!(out.report.len(), 1);
    assert_eq!(out.report[0].why, "the rule gives no function a body");
}

#[test]
fn a_top_level_without_a_loop_has_no_body() {
    // It runs once: nothing of it is weighed.
    let out = bodies(&add_args(), Rule::Loops, Arch::X86_64).expect("bodies");
    assert!(out.bodies.is_empty());
    assert_eq!(out.report[0].why, "it has no loop");
    assert!(!out.report[0].weighed);
}

#[test]
fn a_loop_of_proven_arithmetic_gets_a_body_entered_at_the_loop() {
    let out = bodies(&sum_loop(), Rule::Loops, Arch::X86_64).expect("bodies");
    assert_eq!(out.bodies.len(), 1);
    assert_eq!(out.bodies[0].func, 0);
    // The loop's start, and nothing else: the code before the loop and
    // the return after it run once and are the bytecode's.
    assert_eq!(out.bodies[0].resumes, vec![5]);
    let r = &out.report[0];
    assert!(r.compiled && r.why.is_empty());
    assert_eq!(r.inline, (3, 9), "the loop's three instructions of nine");
    // What follows it is there to round the end.
    let after = &out.code[r.code_bytes as usize..];
    assert!(after.len() < 32, "{} bytes after it", after.len());
}

#[test]
fn a_loop_the_interpreter_runs_anyway_gets_no_body() {
    let out = bodies(&call_loop(), Rule::Loops, Arch::X86_64).expect("bodies");
    assert!(out.bodies.is_empty() && out.code.is_empty());
    let r = &out.report[0];
    assert!(!r.compiled && r.weighed);
    assert_eq!(r.why, "none of its loops would run faster as machine code");
}

#[test]
fn the_rule_every_gives_every_function_a_body_at_every_resume_point() {
    // The function's start, the loop's start, and (with a call) the
    // instruction after it.
    let out = bodies(&sum_loop(), Rule::Every, Arch::X86_64).expect("bodies");
    assert_eq!(out.bodies[0].resumes, vec![0, 5]);
    assert_eq!(out.report[0].inline, (8, 9), "all but the return");
    let out = bodies(&call_loop(), Rule::Every, Arch::X86_64).expect("bodies");
    assert_eq!(out.bodies[0].resumes, vec![0, 5, 8]);
    let out = bodies(&add_args(), Rule::Every, Arch::X86_64).expect("bodies");
    assert_eq!(out.bodies[0].resumes, vec![0]);
}

#[test]
fn bodies_are_in_the_modules_order_and_join_a_section_after_its_code() {
    let mut main = sum_loop().main;
    main.children.push(Function {
        kind: FuncKind::Pull,
        ..sum_loop().main
    });
    let m = module(main);
    let out = bodies(&m, Rule::Every, Arch::X86_64).expect("bodies");
    assert_eq!(
        out.bodies.iter().map(|b| b.func).collect::<Vec<_>>(),
        vec![0, 1]
    );
    assert_eq!(out.bodies[0].offset, 0);
    assert!(out.bodies[1].offset > 0);
    let first = out.bodies[1].offset;
    let mut section = cig_native::Section {
        arch: Arch::X86_64,
        module: [0; 32],
        code: vec![0xC3; 5],
        entries: Vec::new(),
        sites: Vec::new(),
        bodies: Vec::new(),
        rule: Rule::None,
    };
    let len = out.code.len();
    out.join(&mut section).expect("joined");
    assert_eq!(section.rule, Rule::Every);
    // The code that was there, padded to the machine's alignment, then
    // the bodies, each offset moved by as much.
    let base = section.bodies[0].offset;
    assert!(base >= 5 && section.bodies[1].offset == base + first);
    assert_eq!(section.code.len(), base as usize + len);
    section.to_bytes().expect("a section the format takes");
}

/// The bytes of a body are a function of the module, the rule, the
/// mode and the target, on every host: a fingerprint holds the
/// generator to that. A change here is a change to the generator, and
/// is made on purpose.
#[test]
fn the_same_input_gives_the_same_bytes_for_either_machine_on_every_host() {
    fn fnv(bytes: &[u8]) -> u64 {
        bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
            (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3)
        })
    }
    let m = sum_loop();
    let made = EACH.map(|to| {
        let a = bodies(&m, Rule::Loops, to).expect("bodies");
        let b = bodies(&m, Rule::Loops, to).expect("bodies");
        assert_eq!(a.code, b.code, "{to:?}: twice the same");
        assert_eq!(a.bodies, b.bodies);
        (a.code.len(), fnv(&a.code))
    });
    assert_eq!(made, SUM_LOOP, "the generator's bytes changed, of {EACH:?}");
    let arm = bodies(&m, Rule::Loops, Arch::Aarch64).expect("bodies");
    assert_eq!(arm.code.len() % 4, 0, "whole instructions");
    // A mode is part of the input: the same function, other bytes.
    let held = bodies_as(&m, Rule::Every, Arch::X86_64, Mode::Promoted).expect("bodies");
    let frame = bodies_as(&m, Rule::Every, Arch::X86_64, Mode::Frame).expect("bodies");
    let checked = bodies_as(&m, Rule::Every, Arch::X86_64, Mode::Checked).expect("bodies");
    assert_ne!(held.code, frame.code);
    assert_ne!(frame.code, checked.code);
    assert_eq!(held.bodies[0].resumes, checked.bodies[0].resumes);
}

/// `total = 0; for i in 0..10 { total = f(total, i) }; return total`,
/// where `f` is `callee`, a function of two arguments.
///
/// ```text
///  0..=3 loadint       total in R0, the window in R1..R3
///  4 forprep R1 -> 11
///  5 steps 1, 1        <- the loop
///  6 mov R6, R0
///  7 mov R7, R4
///  8 callf R5, 2, K0
///  9 mov R0, R5
/// 10 forloop R1 -> 5
/// 11 ret R0
/// ```
fn loop_that_calls(callee: Function) -> Module {
    let mut main = function(
        8,
        0,
        vec![
            Instr::asbx(Op::LOADINT, 0, 0),
            Instr::asbx(Op::LOADINT, 1, 0),
            Instr::asbx(Op::LOADINT, 2, 10),
            Instr::asbx(Op::LOADINT, 3, 1),
            Instr::asbx(Op::FORPREP, 1, 6),
            steps(1, 1),
            Instr::abc(Op::MOV, 6, 0, 0),
            Instr::abc(Op::MOV, 7, 4, 0),
            Instr::abc(Op::CALLF, 5, 2, 0),
            Instr::abc(Op::MOV, 0, 5, 0),
            Instr::asbx(Op::FORLOOP, 1, -6),
            Instr::abc(Op::RET, 0, 0, 0),
        ],
    );
    main.children = vec![callee];
    main.callees = vec![1];
    module(main)
}

/// `pull f(a, b) { <work> }`: a step, `work` on `R0` and `R1` with its
/// result in `R2`, and the return.
fn small(work: Vec<Instr>, constants: Vec<Constant>) -> Function {
    let mut instrs = vec![steps(0, 1)];
    instrs.extend(work);
    instrs.push(Instr::abc(Op::RET, 2, 0, 0));
    let mut f = function(4, 2, instrs);
    f.kind = FuncKind::Pull;
    f.constants = constants;
    f
}

fn add() -> Function {
    small(vec![Instr::abc(Op::ADD, 2, 0, 1)], Vec::new())
}

/// A profile of one function's sites: `(pc, what it saw)`.
fn profile_of(func: u32, sites: Vec<(u32, Seen)>) -> Profile {
    Profile {
        functions: vec![profile::Function {
            sites: sites
                .into_iter()
                .map(|(pc, seen)| profile::Site { pc, seen })
                .collect(),
            ..profile::Function::new(func, profile::Bucket::Reached)
        }],
        ..Profile::new([0; 32], 0, 0, 0)
    }
}

/// An operands record: one set a side.
fn operands(left: TagSet, right: TagSet) -> Seen {
    // (Whoever makes a list for a test makes one of values: [`tests::list_of`].)
    let lists = match left.has(cig_native::value::LIST) {
        true => Lists::VALUES,
        false => Lists::NONE,
    };
    Seen::Operands { left, right, lists }
}

/// A function of two arguments that is one instruction `R2 = R0 op R1`
/// and a return.
fn two_args(op: Op) -> Module {
    module(function(
        3,
        2,
        vec![Instr::abc(op, 2, 0, 1), Instr::abc(Op::RET, 2, 0, 0)],
    ))
}

/// `fn(a) { return a op k }`, with the one constant `k`.
fn arg_and_constant(op: Op, k: Constant) -> Module {
    let mut f = function(
        2,
        1,
        vec![Instr::abc(op, 1, 0, 0), Instr::abc(Op::RET, 1, 0, 0)],
    );
    f.constants = vec![k];
    module(f)
}

/// `fn(xs, i) { return xs[i] }`: an index of unknown type.
///
/// ```text
/// 0 getindex R2, R0, R1
/// 1 nop                the read's position
/// 2 ret R2
/// ```
fn read_at() -> Module {
    module(function(
        3,
        2,
        vec![
            Instr::abc(Op::GETINDEX, 2, 0, 1),
            Instr::abc(Op::NOP, 0, 0, 0),
            Instr::abc(Op::RET, 2, 0, 0),
        ],
    ))
}

/// `fn(xs, i, v) { xs[i] = v }`.
///
/// ```text
/// 0 setindex R0, R1, R2
/// 1 nop                the write's positions
/// 2 nop
/// 3 ret R2
/// ```
fn write_at() -> Module {
    module(function(
        3,
        3,
        vec![
            Instr::abc(Op::SETINDEX, 0, 1, 2),
            Instr::abc(Op::NOP, 0, 0, 0),
            Instr::abc(Op::NOP, 0, 0, 0),
            Instr::abc(Op::RET, 2, 0, 0),
        ],
    ))
}

/// `fn(a, b) { if a op b { return 1 } return 0 }`, as a comparison that
/// jumps.
///
/// ```text
/// 0 <op> R0, R1 -> 3
/// 1 loadint R2, 0
/// 2 ret R2
/// 3 loadint R2, 1
/// 4 ret R2
/// ```
fn jump_on(op: Op) -> Module {
    module(function(
        3,
        2,
        vec![
            Instr::abc(op, 0, 1, 2),
            Instr::asbx(Op::LOADINT, 2, 0),
            Instr::abc(Op::RET, 2, 0, 0),
            Instr::asbx(Op::LOADINT, 2, 1),
            Instr::abc(Op::RET, 2, 0, 0),
        ],
    ))
}

/// The bodies of `m` with every function given one, from `profile`.
fn every(m: &Module, to: impl Into<For>, profile: Option<&Profile>) -> cig_codegen::Bodies {
    bodies_from(m, Rule::Every, to, Mode::Promoted, profile).expect("bodies")
}

/// Cranelift, for a machine.
const fn by_cranelift(arch: Arch) -> For {
    let by = BackEnd::Cranelift;
    For { arch, by }
}

/// Each back end for each machine it makes code for: Cranelift for x86-64
/// and for aarch64, and cig's own for x86-64.
const EACH: [For; 4] = [
    by_cranelift(Arch::X86_64),
    by_cranelift(Arch::Aarch64),
    For {
        arch: Arch::X86_64,
        by: BackEnd::Flint,
    },
    For {
        arch: Arch::Aarch64,
        by: BackEnd::Flint,
    },
];

/// [`every`], with every register kept in the frame: no register is
/// held, on a proof or on a guess.
fn framed(m: &Module, arch: Arch, profile: Option<&Profile>) -> cig_codegen::Bodies {
    bodies_from(m, Rule::Every, arch, Mode::Frame, profile).expect("bodies")
}

/// Decision 0010, section 2, site by site: a record of one tag a side
/// for a pair the generator has a form for changes the site's code, and
/// nothing else a profile can hold changes a byte.
///
/// The cases are built with every register in the frame
/// ([`Mode::Frame`]), where a profile gives operand guesses and nothing
/// else. With registers held, a register one of whose readers saw one
/// tag is held on it as well, whatever the pair: `held` below.
#[test]
fn a_profile_changes_the_code_of_a_site_it_gives_a_guess_and_of_no_other() {
    let (int, float, text) = (TagSet::INT, TagSet::FLOAT, TagSet::STR);
    let (list, map) = (TagSet::LIST, TagSet::MAP);
    let none = TagSet::NONE;
    let int_k = || arg_and_constant(Op::ADDK, Constant::Int(1));
    let negate = || {
        module(function(
            2,
            1,
            vec![Instr::abc(Op::NEG, 1, 0, 0), Instr::abc(Op::RET, 1, 0, 0)],
        ))
    };
    // The module, the record of its pc 0, and whether that is a guess.
    let cases: Vec<(&str, Module, Seen, bool)> = vec![
        ("int + int", two_args(Op::ADD), operands(int, int), true),
        (
            "float + float",
            two_args(Op::ADD),
            operands(float, float),
            true,
        ),
        ("int + float", two_args(Op::ADD), operands(int, float), true),
        ("float - int", two_args(Op::SUB), operands(float, int), true),
        ("int * int", two_args(Op::MUL), operands(int, int), true),
        (
            "float / float",
            two_args(Op::DIV),
            operands(float, float),
            true,
        ),
        ("int % int", two_args(Op::MOD), operands(int, int), true),
        ("int + 1", int_k(), operands(int, int), true),
        ("float + 1", int_k(), operands(float, int), true),
        ("-int", negate(), operands(int, none), true),
        ("-float", negate(), operands(float, none), true),
        ("int == int", two_args(Op::EQ), operands(int, int), true),
        (
            "null == bool",
            two_args(Op::EQ),
            operands(TagSet::NULL, TagSet::BOOL),
            true,
        ),
        ("int < int", two_args(Op::LT), operands(int, int), true),
        ("float <= int", two_args(Op::LE), operands(float, int), true),
        (
            "int == int, jumping",
            jump_on(Op::EQJ),
            operands(int, int),
            true,
        ),
        (
            "float != float, jumping",
            jump_on(Op::NEJ),
            operands(float, float),
            true,
        ),
        (
            "int < int, jumping",
            jump_on(Op::LTJ),
            operands(int, int),
            true,
        ),
        (
            "int <= float, jumping",
            jump_on(Op::LEJ),
            operands(int, float),
            true,
        ),
        ("list[int]", read_at(), operands(list, int), true),
        ("list[int] = v", write_at(), operands(list, int), true),
        // Two tags in a set.
        (
            "{int, float} + int",
            two_args(Op::ADD),
            operands(int.join(float), int),
            false,
        ),
        (
            "int + {int, str}",
            two_args(Op::ADD),
            operands(int, int.join(text)),
            false,
        ),
        (
            "{int, float} < int",
            two_args(Op::LT),
            operands(int.join(float), int),
            false,
        ),
        (
            "{list, map}[int]",
            read_at(),
            operands(list.join(map), int),
            false,
        ),
        (
            "-{int, float}",
            negate(),
            operands(int.join(float), none),
            false,
        ),
        // One tag a side, and no inline form for the pair.
        ("str + str", two_args(Op::ADD), operands(text, text), false),
        (
            "float % float",
            two_args(Op::MOD),
            operands(float, float),
            false,
        ),
        ("str < str", two_args(Op::LT), operands(text, text), false),
        ("str == str", two_args(Op::EQ), operands(text, text), false),
        ("map[str]", read_at(), operands(map, text), false),
        ("str[int]", read_at(), operands(text, int), false),
        ("map[str] = v", write_at(), operands(map, text), false),
        ("-str", negate(), operands(text, none), false),
        // A set with no tag where the instruction has an operand.
        (
            "int + nothing",
            two_args(Op::ADD),
            operands(int, none),
            false,
        ),
        // An equality against a constant has no miss to move.
        (
            "int == 1",
            arg_and_constant(Op::EQK, Constant::Int(1)),
            operands(int, int),
            false,
        ),
        // A field's, a call's and a method's record.
        (
            "a field's record",
            two_args(Op::ADD),
            Seen::Field {
                shapes: vec![vec!["x".to_string()]],
                more: false,
            },
            false,
        ),
        (
            "a call's record",
            two_args(Op::ADD),
            Seen::Call {
                callees: vec![0],
                more: false,
            },
            false,
        ),
        (
            "a method's record",
            two_args(Op::ADD),
            Seen::Method {
                receiver: int,
                lists: Lists::NONE,
            },
            false,
        ),
    ];
    for arch in [Arch::X86_64, Arch::Aarch64] {
        for (what, m, seen, guessed) in &cases {
            assert_eq!(
                every(m, arch, None).code,
                bodies_as(m, Rule::Every, arch, Mode::Promoted)
                    .unwrap()
                    .code,
                "{arch:?} {what}: no profile is the body there was"
            );
            let plain = framed(m, arch, None);
            assert_eq!(
                plain.code,
                bodies_as(m, Rule::Every, arch, Mode::Frame).unwrap().code,
                "{arch:?} {what}: no profile is the body there was"
            );
            let from = framed(m, arch, Some(&profile_of(0, vec![(0, seen.clone())])));
            assert_eq!(
                from.code != plain.code,
                *guessed,
                "{arch:?} {what}: a guess is {guessed}"
            );
            // Whatever the profile says, the body is entered where it was.
            assert_eq!(
                from.bodies[0].resumes, plain.bodies[0].resumes,
                "{arch:?} {what}"
            );
            assert_eq!(from.bodies.len(), plain.bodies.len());
        }
        // No record of the site: none of the function, one of another
        // function, one of another pc, and a profile of nothing.
        let m = two_args(Op::ADD);
        let ints = || operands(int, int);
        for (what, p) in [
            ("no site", profile_of(0, Vec::new())),
            ("another function's", profile_of(1, vec![(0, ints())])),
            ("another pc's", profile_of(0, vec![(1, ints())])),
            (
                "no function",
                Profile {
                    functions: Vec::new(),
                    ..profile_of(0, Vec::new())
                },
            ),
        ] {
            for mode in [
                Mode::Promoted,
                Mode::Frame,
                Mode::Checked,
                Mode::Walked,
                Mode::WalkedAudited,
            ] {
                assert_eq!(
                    bodies_from(&m, Rule::Every, arch, mode, Some(&p))
                        .unwrap()
                        .code,
                    bodies_as(&m, Rule::Every, arch, mode).unwrap().code,
                    "{arch:?} {mode:?}: {what}"
                );
            }
        }
        // A guess is a function of the profile: the same one, the same
        // bytes; another pair, other bytes.
        let of = |seen: Seen| framed(&m, arch, Some(&profile_of(0, vec![(0, seen)]))).code;
        assert_eq!(of(ints()), of(ints()), "{arch:?}");
        assert_ne!(of(ints()), of(operands(float, float)), "{arch:?}");
        assert_ne!(
            of(operands(int, float)),
            of(operands(float, int)),
            "{arch:?}"
        );
    }
    // An operand the type pass proved is not guessed: `sum_loop`'s add
    // has two proven ints, and a record of it changes nothing, whatever
    // it says.
    let m = sum_loop();
    for mode in [Mode::Promoted, Mode::Walked] {
        let of = |p: Option<&Profile>| bodies_from(&m, Rule::Loops, Arch::X86_64, mode, p).unwrap();
        let plain = of(None);
        for seen in [operands(int, int), operands(float, float)] {
            let p = profile_of(0, vec![(6, seen)]);
            assert_eq!(of(Some(&p)).code, plain.code, "{mode:?}");
        }
    }
}

/// Two registers that hold one value, read by a loop and behind it. The records may say
/// anything of each site, and of one value two things that can't both be so. The
/// function has a body all the same, and one that keeps the IR's laws.
///
/// ```text
///  1 mov R2, R0
///  2 ltj R2, R1 -> 4    somebody looks at it
///  3 jmp -> 4
///  4 loadint R4, 0      the window: start,
///  5 loadint R5, 3        limit,
///  6 loadint R6, 1        step
///  7 forprep R4 -> 12
///  8 steps 1, 1         <- the loop
///  9 add R8, R0, R7
/// 10 add R9, R2, R7
/// 11 forloop R4 -> 8
/// 12 mul R3, R0, R1
/// 13 sub R3, R2, R3
/// 14 ret R3
/// ```
#[test]
fn one_value_is_of_one_kind_whatever_is_said_of_its_registers() {
    let code = vec![
        steps(0, 1),
        Instr::abc(Op::MOV, 2, 0, 0),
        Instr::abc(Op::LTJ, 2, 1, 1),
        Instr::asbx(Op::JMP, 0, 0),
        Instr::asbx(Op::LOADINT, 4, 0),
        Instr::asbx(Op::LOADINT, 5, 3),
        Instr::asbx(Op::LOADINT, 6, 1),
        Instr::asbx(Op::FORPREP, 4, 4),
        steps(1, 1),
        Instr::abc(Op::ADD, 8, 0, 7),
        Instr::abc(Op::ADD, 9, 2, 7),
        Instr::asbx(Op::FORLOOP, 4, -4),
        Instr::abc(Op::MUL, 3, 0, 1),
        Instr::abc(Op::SUB, 3, 2, 3),
        Instr::abc(Op::RET, 3, 0, 0),
    ];
    let m = with_child(function(10, 2, code));
    let said = [TagSet::INT, TagSet::FLOAT, TagSet::NULL];
    // What is said of the two registers at the five places that read one of them.
    for n in 0..said.len().pow(5) {
        let of = |place: u32| said[n / said.len().pow(place) % said.len()];
        let sites = vec![
            (2, operands(of(0), TagSet::INT)),
            (9, operands(of(1), TagSet::INT)),
            (10, operands(of(2), TagSet::INT)),
            (12, operands(of(3), TagSet::INT)),
            (13, operands(of(4), TagSet::FLOAT)),
        ];
        let p = profile_of(1, sites);
        for to in EACH.into_iter().filter(|to| to.by == BackEnd::Flint) {
            let made = bodies_from(&m, Rule::Every, to, Mode::WalkedAudited, Some(&p)).unwrap();
            let f = made.report.iter().find(|f| f.func == 1).expect("a report");
            assert!(f.compiled, "{to:?}, {n}: {}", f.why);
        }
    }
}

/// R`first` to R`last` begin with three times R0, where three is the function's first
/// constant. So many `times` another one of them is added to each, and in the end all of them
/// to the first. Each sum may be too large for an int, so there is a way out from each.
fn sums_of_each_other(first: u8, last: u8, times: u32) -> Vec<Instr> {
    let count = u32::from(last - first) + 1;
    let mut code: Vec<Instr> = (first..=last)
        .map(|r| Instr::abc(Op::MULK, r, 0, 0))
        .collect();
    for n in 0..times {
        let other = |r: u8| first + ((u32::from(r) * 7 + n) % count) as u8;
        code.extend((first..=last).map(|r| Instr::abc(Op::ADD, r, r, other(r))));
    }
    code.extend((first + 1..=last).map(|r| Instr::abc(Op::ADD, first, first, r)));
    code
}

/// `fn(x)` of such sums of R1 to R`last`, which gives the first of them.
fn gives_sums(last: u8, times: u32) -> Module {
    let mut code = vec![steps(0, 1)];
    code.extend(sums_of_each_other(1, last, times));
    code.push(Instr::abc(Op::RET, 1, 0, 0));
    let mut f = function(u32::from(last) + 1, 1, code);
    f.constants = vec![Constant::Int(3)];
    with_child(f)
}

/// The walk has a value for everything an instruction makes, and the frame a word for
/// each value that another block reads, as a way out does that writes the registers.
/// Nine hundred sums that may each be too large for an int are more than a body's
/// frame has words, so the function is made the other way, where a register has one
/// word whatever is written to it.
#[test]
fn a_function_whose_values_have_no_room_is_made_the_other_way() {
    let m = gives_sums(9, 100);
    for to in EACH.into_iter().filter(|to| to.by == BackEnd::Flint) {
        let made = bodies_as(&m, Rule::Every, to, Mode::Walked).unwrap();
        let f = made.report.iter().find(|f| f.func == 1).expect("a report");
        assert!(f.compiled, "{to:?}: {}", f.why);
    }
}

/// Each sum may be too large for an int, and the way out from there writes all sixty
/// registers to the frame. A thousand sums make that a body nobody wants to wait for,
/// so the walk gives it up, and the code is what the other way makes.
#[test]
fn a_function_that_takes_too_many_steps_is_made_the_other_way() {
    let m = gives_sums(60, 17);
    for to in EACH.into_iter().filter(|to| to.by == BackEnd::Flint) {
        let bytes = |mode| {
            let made = bodies_as(&m, Rule::Every, to, mode).unwrap();
            let f = made.report.iter().find(|f| f.func == 1).expect("a report");
            assert!(f.compiled, "{to:?}: {}", f.why);
            f.code_bytes
        };
        assert_eq!(bytes(Mode::Walked), bytes(Mode::Promoted), "{to:?}");
    }
}

// ----- held guesses (decision 0010, sections 1 to 4) -------------------------

/// `fn(xs, k) { t = 0.0; for i in 0..3 { t = t + xs[i] * k }; return t }`.
///
/// ```text
/// 0 loadk R2, 0.0      t
/// 1 loadint R3, 0      the window: start,
/// 2 loadint R4, 3        limit,
/// 3 loadint R5, 1        step
/// 4 forprep R3 -> 11
/// 5 steps 1, 1         <- the loop
/// 6 getindex R7, R0, R6
/// 7 nop                the read's position
/// 8 mul R8, R7, R1
/// 9 add R2, R2, R8
/// 10 forloop R3 -> 5
/// 11 ret R2
/// ```
fn scale() -> Module {
    let mut f = function(
        9,
        2,
        vec![
            Instr::abx(Op::LOADK, 2, 0),
            Instr::asbx(Op::LOADINT, 3, 0),
            Instr::asbx(Op::LOADINT, 4, 3),
            Instr::asbx(Op::LOADINT, 5, 1),
            Instr::asbx(Op::FORPREP, 3, 6),
            steps(1, 1),
            Instr::abc(Op::GETINDEX, 7, 0, 6),
            Instr::abc(Op::NOP, 0, 0, 0),
            Instr::abc(Op::MUL, 8, 7, 1),
            Instr::abc(Op::ADD, 2, 2, 8),
            Instr::asbx(Op::FORLOOP, 3, -6),
            Instr::abc(Op::RET, 2, 0, 0),
        ],
    );
    f.constants = vec![Constant::Float(0.0)];
    module(f)
}

/// What runs of [`scale`] on a list of floats and a float record: the
/// read saw a list and an int, the product and the sum two floats.
fn scale_seen() -> Profile {
    let floats = || operands(TagSet::FLOAT, TagSet::FLOAT);
    profile_of(
        0,
        vec![
            (6, operands(TagSet::LIST, TagSet::INT)),
            (8, floats()),
            (9, floats()),
        ],
    )
}

/// A function with forty adds and then a loop that squares its second
/// argument: enough straight work that its body is entered at its first
/// instruction and runs into the loop in machine code.
///
/// ```text
/// 0 loadint R2, 1
/// 1..=40 add R2, R2, R2
/// 41 loadint R3, 0     the window: start,
/// 42 loadint R4, 3       limit,
/// 43 loadint R5, 1       step
/// 44 forprep R3 -> 49
/// 45 steps 1, 1        <- the loop
/// 46 mul R7, R1, R1
/// 47 add R2, R2, R6
/// 48 forloop R3 -> 45
/// 49 ret R2
/// ```
fn work_then_a_loop() -> Module {
    let mut code = vec![Instr::asbx(Op::LOADINT, 2, 1)];
    code.extend(std::iter::repeat_n(Instr::abc(Op::ADD, 2, 2, 2), 40));
    code.extend([
        Instr::asbx(Op::LOADINT, 3, 0),
        Instr::asbx(Op::LOADINT, 4, 3),
        Instr::asbx(Op::LOADINT, 5, 1),
        Instr::asbx(Op::FORPREP, 3, 4),
        steps(1, 1),
        Instr::abc(Op::MUL, 7, 1, 1),
        Instr::abc(Op::ADD, 2, 2, 6),
        Instr::asbx(Op::FORLOOP, 3, -4),
        Instr::abc(Op::RET, 2, 0, 0),
    ]);
    with_child(function(8, 2, code))
}

/// Decision 0010, section 2, on real functions: which registers a
/// profile's records hold, as [`cig_codegen::held_guesses`] reports
/// them.
#[test]
fn a_profile_holds_the_registers_whose_readers_saw_one_holdable_tag() {
    use cig_native::value;
    let held = |m: &Module, p: &Profile| -> Vec<(u32, u32, u8)> {
        cig_codegen::held_guesses(m, p)
            .into_iter()
            .map(|g| (g.func, g.reg, g.tag))
            .collect()
    };
    // `k` (R1) is what the call left and the product reads it as a
    // float; the element (R7) is written by the read and the product
    // reads it as a float. The product (R8) and the sum (R2) are floats
    // the pass derives from those, and the loop's variable (R6) is a
    // proven int: none of the three is a guess. The list (R0) is no
    // value a machine register holds.
    let seen = scale_seen();
    assert_eq!(
        held(&scale(), &seen),
        vec![(0, 1, value::FLOAT), (0, 7, value::FLOAT)]
    );
    let guesses = cig_codegen::held_guesses(&scale(), &seen);
    assert_eq!(guesses[0].sites, vec![(8, true)], "the product's right");
    assert_eq!(guesses[1].sites, vec![(8, false)], "the product's left");
    // A function with a burn holds nothing, whatever its records say.
    let mut burning = scale();
    burning.main.requires_burn = true;
    assert_eq!(held(&burning, &seen), Vec::new());
    // A profile of another function holds nothing here.
    let mut elsewhere = scale_seen();
    elsewhere.functions[0].index = 3;
    assert_eq!(held(&scale(), &elsewhere), Vec::new());
    // Two sites that read one register as two types: the join is two
    // tags, and nothing is held.
    let m = module(function(
        4,
        2,
        vec![
            Instr::abc(Op::ADD, 2, 0, 1),
            Instr::abc(Op::MUL, 3, 0, 1),
            Instr::abc(Op::RET, 3, 0, 0),
        ],
    ));
    let two = profile_of(
        0,
        vec![
            (0, operands(TagSet::INT, TagSet::INT)),
            (1, operands(TagSet::FLOAT, TagSet::FLOAT)),
        ],
    );
    assert_eq!(held(&m, &two), Vec::new());
    // The same two sites agreeing hold both arguments.
    let one = profile_of(
        0,
        vec![
            (0, operands(TagSet::INT, TagSet::INT)),
            (1, operands(TagSet::INT, TagSet::INT)),
        ],
    );
    assert_eq!(held(&m, &one), vec![(0, 0, value::INT), (0, 1, value::INT)]);
}

/// Decision 0010, section 3: in a body that holds a guess, the first pc
/// of a loop is a resume point where that pc is native. With no
/// profile, and with one that holds nothing, the body is entered where
/// it was.
#[test]
fn in_a_body_that_holds_a_guess_a_native_loops_first_pc_is_a_resume_point() {
    let m = work_then_a_loop();
    for mode in [Mode::Promoted, Mode::Walked, Mode::WalkedAudited] {
        its_resume_points(&m, mode);
    }
    // The modes that hold no register leave them alone.
    let floats = profile_of(1, vec![(46, operands(TagSet::FLOAT, TagSet::FLOAT))]);
    for mode in [Mode::Frame, Mode::Checked] {
        let from = bodies_from(&m, Rule::Loops, Arch::X86_64, mode, Some(&floats)).expect("bodies");
        assert_eq!(from.bodies[0].resumes, vec![0], "{mode:?}");
    }
}

fn its_resume_points(m: &Module, mode: Mode) {
    let of = |p: Option<&Profile>| bodies_from(m, Rule::Loops, Arch::X86_64, mode, p);
    let plain = of(None).expect("bodies");
    assert_eq!(plain.bodies.len(), 1);
    assert_eq!(plain.bodies[0].func, 1);
    assert_eq!(
        plain.bodies[0].resumes,
        vec![0],
        "native from its first instruction into the loop: no way back in"
    );
    let floats = profile_of(1, vec![(46, operands(TagSet::FLOAT, TagSet::FLOAT))]);
    let held = of(Some(&floats)).expect("bodies");
    assert_eq!(held.bodies[0].resumes, vec![0, 45], "the loop's first pc");
    assert_eq!(
        held.report[1].inline, plain.report[1].inline,
        "the same plan"
    );
    // A record that holds nothing (two strings were multiplied: no
    // machine register holds one) leaves the resume points alone.
    let strings = profile_of(1, vec![(46, operands(TagSet::STR, TagSet::STR))]);
    let from = of(Some(&strings)).expect("bodies");
    assert_eq!(from.bodies[0].resumes, vec![0]);
    if mode == Mode::Promoted {
        assert_eq!(from.code, plain.code);
    }
}

/// A body's length in bytes and its [`fingerprint`].
type Print = (usize, u64);

/// FNV-1a over a body's bytes: what a fingerprint here is.
fn fingerprint(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// Bodies whose operands are of unknown type, compiled with no profile
/// and a body for every function: each body's length and fingerprint
/// for x86-64 and for aarch64, taken from the generator as it was
/// before it read a profile (`cig-codegen` 0.1.0). With no profile
/// every body is byte for byte what it was (decision 0010, section 6),
/// and these are the sites a profile can change. The last two were taken
/// again when a value that owns memory came to be shared by its address
/// and an object's tag to be tested before its elements are asked for
/// (decision 0013), and once more when a list came to be one block (decision 0039): with a
/// profile or without one.
const WITH_NO_PROFILE: [(&str, Print, Print); 10] = [
    (
        "add",
        (1257, 2_993_073_747_419_813_304),
        (1116, 7_736_902_721_338_524_163),
    ),
    (
        "mod",
        (1013, 15_228_426_730_795_946_396),
        (872, 7_808_519_535_726_819_613),
    ),
    (
        "eq",
        (1415, 12_890_603_407_399_148_665),
        (1288, 7_197_962_563_815_412_963),
    ),
    (
        "lt",
        (1220, 14_919_627_247_472_583_681),
        (1068, 14_928_617_923_126_911_292),
    ),
    (
        "addk",
        (1157, 1_782_497_009_797_033_682),
        (1016, 2_167_057_612_768_213_305),
    ),
    (
        "neg",
        (1101, 15_209_877_929_378_656_768),
        (968, 16_506_043_261_460_822_387),
    ),
    (
        "ltj",
        (1669, 4_894_087_313_990_423_706),
        (1488, 7_183_624_552_964_339_596),
    ),
    (
        "nej",
        (1892, 11_074_273_737_316_509_988),
        (1732, 6_783_833_588_857_348_217),
    ),
    (
        "read",
        (1080, 8_820_322_443_358_567_397),
        (952, 9_951_951_206_991_846_938),
    ),
    (
        "write",
        (907, 12_021_836_728_483_160_839),
        (840, 5_302_062_620_354_540_404),
    ),
];

/// The modules [`WITH_NO_PROFILE`] names.
fn unknown_operands(name: &str) -> Module {
    match name {
        "add" => two_args(Op::ADD),
        "mod" => two_args(Op::MOD),
        "eq" => two_args(Op::EQ),
        "lt" => two_args(Op::LT),
        "addk" => arg_and_constant(Op::ADDK, Constant::Int(1)),
        "neg" => module(function(
            2,
            1,
            vec![Instr::abc(Op::NEG, 1, 0, 0), Instr::abc(Op::RET, 1, 0, 0)],
        )),
        "ltj" => jump_on(Op::LTJ),
        "nej" => jump_on(Op::NEJ),
        "read" => read_at(),
        "write" => write_at(),
        other => panic!("no module is named {other}"),
    }
}

#[test]
fn with_no_profile_a_body_is_the_bytes_it_was_before_there_were_profiles() {
    let made = WITH_NO_PROFILE.map(|(name, _, _)| {
        let m = unknown_operands(name);
        // Cranelift was all there was before there were profiles.
        let [x86_64, aarch64, ..] = EACH.map(|to| {
            let none = every(&m, to, None).code;
            let plain = bodies_as(&m, Rule::Every, to, Mode::Promoted).expect("bodies");
            assert_eq!(plain.code, none, "{name} for {to:?}");
            (none.len(), fingerprint(&none))
        });
        (name, x86_64, aarch64)
    });
    assert_eq!(made, WITH_NO_PROFILE, "with no profile a body changed");
}

/// The generator's version when a profile's guesses compile to
/// [`GUESSED_ADD`]: a section kept from one version of the generator is
/// told from another's by it (decision 0010, section 6), so the two
/// move together. A change to what a guess compiles to changes the
/// fingerprints below, and is made with a new version here and in the
/// crate's manifest.
const GENERATOR: &str = "0.12.0";

/// `fn(a, b) { return a + b }` from a profile that saw two ints, with a
/// body for every function: the length and fingerprint, as each of
/// [`EACH`] makes it. Both arguments are held as ints from the landing on
/// (decision 0010, section 1), and a way out stores the ones that are
/// read again and that the frame does not have. Both were just read
/// from it, so neither is.
const GUESSED_ADD: [(usize, u64); 4] = [
    (1176, 7_089_560_662_588_081_914),
    (1064, 9_072_300_574_192_130_257),
    (800, 16_115_275_328_025_050_681),
    (932, 13_890_660_473_858_881_056),
];

#[test]
fn the_generators_version_moved_with_the_guesses_it_compiles() {
    assert_eq!(
        cig_codegen::VERSION,
        GENERATOR,
        "the generator's version is the one its guesses were compiled at"
    );
    let made_by = cig_codegen::BackEnd::ALL.map(cig_codegen::BackEnd::generator);
    let this = format!("cig-codegen-{GENERATOR}+");
    assert!(
        made_by[0].starts_with(&format!("{this}cranelift-")),
        "{made_by:?}"
    );
    assert_eq!(made_by[1], format!("{this}flint"));
    // The version before the generator read a profile names other code.
    assert_ne!(GENERATOR, "0.1.0");
    let m = two_args(Op::ADD);
    let p = profile_of(0, vec![(0, operands(TagSet::INT, TagSet::INT))]);
    let made = EACH.map(|to| {
        let code = every(&m, to, Some(&p)).code;
        (code.len(), fingerprint(&code))
    });
    assert_eq!(
        made, GUESSED_ADD,
        "what a guess compiles to changed, and the generator's version moves with it"
    );
}

/// `sum_loop` under `Rule::Loops`: the body's length and fingerprint, as
/// each of [`EACH`] makes it.
const SUM_LOOP: [(usize, u64); 4] = [
    (505, 186_204_676_391_583_196),
    (544, 1_719_970_472_687_120_638),
    (448, 14_313_649_648_035_467_868),
    (608, 12_360_595_995_726_302_500),
];

/// On Linux x86-64 and aarch64 a body is mapped and entered on a real
/// frame, with a host that records what the body asks of the runtime.
#[cfg(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
mod runs {
    use super::*;
    use cig_native::frames::{Functions, HERE, NEW};
    use cig_native::layout::{way_at, PUSH_CONSTANT, PUSH_NOWHERE, PUSH_SHARED, WAYS};
    use cig_native::{
        ByKey, Came, Compare, Context, Host, Item, Laid, LaidDown, Lies, Mapped, Section, Stop,
        Tables,
    };
    use cigscript::value::Value;
    use std::cell::RefCell;
    use std::collections::{BTreeMap, LinkedList};
    use std::io::Write;

    mod alike;
    mod alone;
    mod audited;
    mod bets;
    mod budgets;
    mod called;
    mod counted;
    mod entry_calls;
    mod finding;
    mod flat;
    mod functions;
    mod gaining;
    mod growing;
    mod items;
    mod keyed;
    mod largest;
    mod lean;
    mod left;
    mod lengths;
    mod letters;
    mod limits;
    mod methods;
    mod moved;
    mod numbers;
    mod orders;
    mod quiet;
    mod repeats;
    mod replaced;
    mod shared;
    mod stays;
    mod texts;
    mod tries;
    mod truth;
    mod walked;
    mod ways;

    /// A host that answers from a script and records how it was asked.
    #[derive(Default)]
    struct Recording {
        /// The body's own record, and its registers: where the host stands to
        /// begin with. None in a run with no calls of the bodies' own.
        own: Option<(*mut cig_native::Frame, *mut u8)>,
        /// How many registers above the body's own the ones of a function are
        /// that it calls by itself, for a test whose function asks for
        /// something.
        called_at: usize,
        /// The records the host found that it had not seen, the outermost
        /// first: one list each time it was asked for something and found any.
        stood: Vec<Vec<u32>>,
        /// How many steps were left when each of those calls was made.
        stood_steps: Vec<i64>,
        /// What `carry` was given, in order, and how many records there were
        /// above the body's own.
        carry_calls: Vec<(Stop, usize)>,
        /// And how many steps were left then.
        carry_steps: Vec<i64>,
        /// Every register as each of those found it.
        carry_frames: Vec<Vec<String>>,
        /// What it returns, and what it writes first into the body's register:
        /// one a call, in order.
        carry_returns: Vec<(Stop, Option<(u32, Value)>)>,
        /// The cells that registers carry, the last one of each: `captured` says where that
        /// holds its value. None moves when another comes.
        cells: BTreeMap<u32, LinkedList<Value>>,
        /// What `run` does to a cell, one a call: the register, whether it gets another one,
        /// and what that holds then.
        run_cells: Vec<Option<(u32, bool, Value)>>,
        /// What `run` returns, one a call, in order.
        run_returns: Vec<Stop>,
        /// Each `run` puts this behind the last item of the list in that register.
        run_puts: Option<(u32, Value)>,
        run_calls: Vec<(u32, u32)>,
        /// The steps left and the flags in the context as each `run` found it.
        run_found: Vec<(i64, u32)>,
        /// The frame as each `run` found it, before it wrote anything:
        /// every register as it prints.
        run_frames: Vec<Vec<String>>,
        /// The registers `run` writes before it returns, and what it
        /// writes there, one list a call, in order; none when none is
        /// left.
        run_writes: Vec<Vec<(u32, Value)>>,
        /// `run` runs a function of the script's that gives the map in this register these
        /// fields: it may have them already, and be longer behind it.
        run_fills: Option<(u32, Vec<(String, Value)>)>,
        /// What `again` returns, one a call, in order.
        again_returns: Vec<Stop>,
        again_calls: Vec<u32>,
        /// The register `again` writes before it returns, and what it
        /// writes there, one a call, in order; none when none is left.
        again_writes: Vec<(u32, Value)>,
        /// The registers `list` was asked for, in order.
        list_calls: Vec<u32>,
        /// What `push`, `copy` and `clear` were asked for, in order.
        /// Each does what the runtime's does, on the frame.
        push_calls: Vec<(u32, u32, u32)>,
        copy_calls: Vec<(u32, u32)>,
        clear_calls: Vec<u32>,
        /// What the register below a called function's own held at each of them.
        below_at_clear: Vec<String>,
        /// `push`, `copy` and `clear` say they cannot, and do nothing.
        refuses: bool,
        /// `push` alone does.
        no_push: bool,
        /// The function's constants, where `push` is told of one.
        constants: Vec<Value>,
        /// The pcs `quick` was asked to run, in order, and the frame as
        /// each found it: every register as it prints.
        quick_calls: Vec<u32>,
        quick_frames: Vec<Vec<String>>,
        /// And whose record was the innermost: how many behind the one of the runtime's own.
        quick_records: Vec<isize>,
        /// The sixteen bytes that this register of the body's own had each time, where a
        /// test names one.
        looks_in: Option<usize>,
        was_there: Vec<[u64; 2]>,
        /// What `quick` answers, one a call, in order, and the register
        /// it writes first when it says it ran. When none is left it
        /// answers 0, having done nothing: the interpreter is asked.
        quick_returns: Vec<(u32, Option<(u32, Value)>)>,
        /// The builtins that a body called with no frame: the number of each, and what it was
        /// given, as that prints.
        builtin_calls: Vec<(u32, Vec<String>)>,
        /// How many held each list among what the last one was given.
        builtin_holders: Vec<usize>,
        /// What each of them gives, in order. When none is left there is another way.
        builtin_returns: Vec<Came<Value>>,
        /// A list that every builtin takes the last item off.
        builtin_shortens: Option<Value>,
        /// The texts that a body handed over to be made longer: by what, what each was, and
        /// what is put behind it.
        grow_calls: Vec<(u32, Vec<String>)>,
        /// How many held each of those texts.
        grow_holders: Vec<usize>,
        /// What becomes of each. With none left the host says that it does it another way.
        grown: Vec<Value>,
        /// `quick` gives the map in this register a key of this name where it is asked
        /// for the instruction at this pc.
        quick_adds: Option<(u32, u32, &'static str)>,
        /// `quick` and `again` put other items into the list this register
        /// holds, each a hundred more than the one that was there, and keep the
        /// old ones.
        moves_list: Option<u32>,
        moved: Vec<Vec<Value>>,
        /// The registers `fields` was asked for, in order. It answers
        /// as the runtime does, from the map on the frame.
        fields_calls: Vec<u32>,
        /// What `look` was asked to look at, in order, as it prints. It
        /// answers as the runtime does.
        look_calls: Vec<String>,
        /// `look` answers with an address that is not the value's from this
        /// call on (counted from zero), as if what lies there had moved.
        moves_at: Option<usize>,
        /// A value to look at whenever `clear`, `quick` or a builtin is asked for: how
        /// many held it then, once a call.
        watched: Option<Value>,
        held_at_clear: Vec<usize>,
        held_at_quick: Vec<usize>,
        held_at_builtin: Vec<usize>,
        /// The functions it was asked to make, by their numbers, each with what the body laid
        /// down for it, and what it gives, one a call. None when none is left.
        function_calls: Vec<(u32, Vec<(u8, u64)>)>,
        function_returns: Vec<Option<Value>>,
        /// The function's site cells, one a pc: what its field
        /// instructions last found, as the runtime keeps them.
        sites: Vec<u64>,
        /// The table of what site cells held before, as the runtime keeps it:
        /// two numbers a row.
        ways: Vec<u64>,
        /// The runtime's texts of one character, where it has any.
        letters: Vec<cig_native::text::Text>,
        /// What the function captured, one a variable, and which of them
        /// `captured` was asked for, in order.
        captures: Vec<Value>,
        captured_calls: Vec<u32>,
        /// Where they lie, for a test whose function has a closure of its own.
        captured_at: Vec<usize>,
        /// `captured` answers with the next variable's address from this
        /// call on (counted from zero), as if the closure had moved.
        captured_moves_at: Option<usize>,
        /// The captured variable `run` writes before it returns, and what
        /// it writes there, one a call, in order; none when none is left.
        run_captures: Vec<(usize, Value)>,
        /// The closures captured the body's own variables: `captured_in` finds
        /// them in `captures`.
        shares: bool,
        /// The frame the body runs on: where `list` finds a register.
        frame: Option<(*mut Value, usize)>,
        /// `quick` keeps nothing of what it finds in the frame, where the test is
        /// writing to a list that is there.
        reads_nothing: bool,
        /// The calls in place it was asked to run an instruction in, by the
        /// numbers the context named them by, in order.
        within: Vec<u32>,
        /// The site cells of the functions of the calls in place, a function
        /// after the other.
        placed: Vec<Vec<u64>>,
        /// The registers `which` was asked about, in order. The text `fn 2`
        /// stands for a closure of function 2 ([`function_of`]).
        which_calls: Vec<u32>,
        /// `which` answers with the next function's number from this call on
        /// (counted from zero), as if the register held another.
        which_moves_at: Option<usize>,
        /// What each function's closure captured, by its number, and what
        /// `captured_in` was asked for, in order.
        closed: BTreeMap<u32, Vec<Value>>,
        captured_in_calls: Vec<(u32, u32)>,
    }

    /// How often the runtime is asked for what machine code finds by itself:
    /// not at all, but by a body that is audited, which holds what it found to
    /// the runtime's answer.
    fn if_audited(mode: Mode, times: usize) -> usize {
        match mode {
            Mode::Audited => times,
            _ => 0,
        }
    }

    /// How many hold what `value` owns.
    fn holders(value: &Value) -> usize {
        match value {
            Value::List(list) => cigscript::held::Held::strong_count(list),
            Value::Map(map) => cigscript::held::Held::strong_count(map),
            Value::Str(text) => cig_native::text::Text::count(text),
            _ => panic!("{} is no text, no list and no map", value.repr()),
        }
    }

    /// The value the tests have for a closure of function `func`.
    fn closure(func: u32) -> Value {
        Value::str(format!("fn {func}"))
    }

    /// The function the value is a closure of.
    fn function_of(value: &Value) -> Option<u32> {
        let Value::Str(text) = value else {
            return None;
        };
        text.strip_prefix("fn ")?.parse().ok()
    }

    impl Recording {
        /// The frame's registers.
        fn regs(&mut self) -> &mut [Value] {
            let (frame, len) = self.frame.expect("a frame");
            // SAFETY: `enter` set `frame` to the frame the body runs on,
            // which outlives the body's run and is touched by nothing
            // else while a helper runs.
            unsafe { std::slice::from_raw_parts_mut(frame, len) }
        }

        /// What `moves_list` says.
        fn move_list(&mut self) {
            let Some(reg) = self.moves_list else {
                return;
            };
            let Value::List(list) = self.regs()[reg as usize].clone() else {
                panic!("no list to move")
            };
            let more = |v: &Value| match v {
                Value::Int(n) => Value::Int(n + 100),
                v => panic!("{} is no int", v.repr()),
            };
            // One that has its numbers as such has them so behind this, as behind any builtin.
            if list.has_numbers() {
                // It gets longer than there's room in its block, and short again. What lay in the
                // block still does.
                assert!(list.len() <= 8, "a few that lie in its block");
                for _ in 0..64 {
                    assert!(list.push_item(Value::Int(0)).is_ok(), "one more");
                }
                for _ in 0..64 {
                    assert!(list.pop_item().is_ok(), "the last one");
                }
                for at in 0..list.len() {
                    let item = list.item(at).expect("an item");
                    assert!(list.put_item(at, &more(&item)), "another number");
                }
                return;
            }
            let others: Vec<Value> = list.borrow().iter().map(more).collect();
            let mut items = list.borrow_mut();
            let old = items.take();
            // Out of its block, too, if they lay there.
            items.reserve(old.capacity() + cig_native::block::OWN);
            items.put(others);
            self.moved.push(old);
        }
    }

    /// Leaves rubbish in every machine register a function may use by the
    /// system's convention. What a body still wants to find in one after it
    /// called the runtime is lost, whatever this build of the runtime's
    /// function would have used.
    fn wreck_registers() {
        // SAFETY: it writes registers alone, and names each one.
        #[cfg(target_arch = "x86_64")]
        unsafe {
            core::arch::asm!(
                "or rax, -1",
                "or rcx, -1",
                "or rdx, -1",
                "or rsi, -1",
                "or rdi, -1",
                "or r8, -1",
                "or r9, -1",
                "or r10, -1",
                "or r11, -1",
                "pcmpeqd xmm0, xmm0",
                "pcmpeqd xmm1, xmm1",
                "pcmpeqd xmm2, xmm2",
                "pcmpeqd xmm3, xmm3",
                "pcmpeqd xmm4, xmm4",
                "pcmpeqd xmm5, xmm5",
                "pcmpeqd xmm6, xmm6",
                "pcmpeqd xmm7, xmm7",
                "pcmpeqd xmm8, xmm8",
                "pcmpeqd xmm9, xmm9",
                "pcmpeqd xmm10, xmm10",
                "pcmpeqd xmm11, xmm11",
                "pcmpeqd xmm12, xmm12",
                "pcmpeqd xmm13, xmm13",
                "pcmpeqd xmm14, xmm14",
                "pcmpeqd xmm15, xmm15",
                clobber_abi("C"),
                options(nomem, nostack),
            );
        }
        // SAFETY: as above.
        #[cfg(target_arch = "aarch64")]
        unsafe {
            core::arch::asm!(
                "mov x0, #-1",
                "mov x1, #-1",
                "mov x2, #-1",
                "mov x3, #-1",
                "mov x4, #-1",
                "mov x5, #-1",
                "mov x6, #-1",
                "mov x7, #-1",
                "mov x8, #-1",
                "mov x9, #-1",
                "mov x10, #-1",
                "mov x11, #-1",
                "mov x12, #-1",
                "mov x13, #-1",
                "mov x14, #-1",
                "mov x15, #-1",
                "mov x16, #-1",
                "mov x17, #-1",
                "movi v0.16b, #255",
                "movi v1.16b, #255",
                "movi v2.16b, #255",
                "movi v3.16b, #255",
                "movi v4.16b, #255",
                "movi v5.16b, #255",
                "movi v6.16b, #255",
                "movi v7.16b, #255",
                "movi v16.16b, #255",
                "movi v17.16b, #255",
                "movi v18.16b, #255",
                "movi v19.16b, #255",
                "movi v20.16b, #255",
                "movi v21.16b, #255",
                "movi v22.16b, #255",
                "movi v23.16b, #255",
                "movi v24.16b, #255",
                "movi v25.16b, #255",
                "movi v26.16b, #255",
                "movi v27.16b, #255",
                "movi v28.16b, #255",
                "movi v29.16b, #255",
                "movi v30.16b, #255",
                "movi v31.16b, #255",
                clobber_abi("C"),
                options(nomem, nostack),
            );
        }
    }

    /// The two words of a value, as they lie in a register's place.
    fn laid_as(value: &Value) -> (u8, u64) {
        use cig_native::value::{NULL, PAYLOAD, TAG};
        let at = std::ptr::from_ref(value).cast::<u8>();
        // SAFETY: a value is sixteen bytes. Its kind is the first. What it is lies in the last
        // eight, and all of those are written for each kind that isn't null or a bool, which the
        // tests here don't ask about.
        unsafe {
            match at.add(TAG).read() {
                NULL => (NULL, 0),
                kind => (kind, at.add(PAYLOAD).cast::<u64>().read()),
            }
        }
    }

    /// A function, as the runtime has them. (It's one of the tree-walker's, which needs no
    /// program.)
    fn a_function() -> Value {
        use cigscript::interp::env::Scope;
        use cigscript::syntax::{ast, span::Span};
        use cigscript::value::{FnCode, Function};
        let nothing = ast::Block {
            stmts: Vec::new(),
            span: Span::default(),
            pending: ast::Pending::default(),
        };
        let code = FnCode::Block(std::rc::Rc::new(nothing));
        let params = std::rc::Rc::from([]);
        let it = Function::walked(None, &params, code, &Scope::root());
        Value::Func(std::rc::Rc::new(it))
    }

    impl Host for Recording {
        type Value = Value;
        fn stand(&mut self, ctx: &mut Context) {
            wreck_registers();
            let Some((own, frame)) = self.own else {
                return;
            };
            let (mut new, mut at) = (Vec::new(), ctx.top);
            // SAFETY: the records are this run's, from the body's own on up to
            // the one on top.
            unsafe {
                while at != own {
                    if (*at).marks & NEW != 0 {
                        new.push((*at).marks);
                        self.stood_steps.push((*at).steps_then());
                    }
                    (*at).marks = 0;
                    at = at.sub(1);
                }
                (*own).marks = 0;
                (*ctx.top).marks = HERE;
            }
            new.reverse();
            if !new.is_empty() {
                self.stood.push(new);
            }
            // From here on it is asked by the function that was called, or by
            // the body again.
            let end = self.regs().as_ptr_range().end;
            let up = if ctx.top == own { 0 } else { self.called_at };
            // SAFETY: a test's registers go on past those of what it calls.
            let first = unsafe { frame.cast::<Value>().add(up) };
            // SAFETY: both are of the one run's registers.
            let left = unsafe { end.offset_from(first) };
            self.frame = Some((first, left as usize));
            ctx.frame = first.cast();
        }
        fn carry(&mut self, ctx: &mut Context, stop: Stop) -> Stop {
            wreck_registers();
            let (own, frame) = self.own.expect("a body's own record");
            // SAFETY: both are records of the one run.
            let above = unsafe { ctx.top.offset_from(own) };
            self.carry_calls.push((stop, above as usize));
            self.carry_steps.push(ctx.steps_left);
            let found = self.regs().iter().map(Value::repr).collect();
            self.carry_frames.push(found);
            // What runs on the way may change a list.
            self.move_list();
            (ctx.top, ctx.frame) = (own, frame);
            self.stand(ctx);
            assert!(
                !self.carry_returns.is_empty(),
                "no call was expected to stop: {stop:?}"
            );
            // Nothing is left of the function that was called.
            let its = self.called_at;
            if its != 0 {
                self.regs()[its..].fill_with(|| Value::Null);
            }
            let (stop, writes) = self.carry_returns.remove(0);
            if let Some((reg, value)) = writes {
                self.regs()[reg as usize] = value;
            }
            stop
        }
        fn run(&mut self, ctx: &mut Context, from: u32, to: u32) -> Stop {
            wreck_registers();
            self.run_calls.push((from, to));
            self.run_found.push((ctx.steps_left, ctx.flags));
            let found = self.regs().iter().map(Value::repr).collect();
            self.run_frames.push(found);
            assert!(
                !self.run_returns.is_empty(),
                "run was not expected: {:?} in {:?}",
                self.run_calls,
                self.within
            );
            if let Some((reg, item)) = self.run_puts.clone() {
                let Value::List(list) = self.regs()[reg as usize].clone() else {
                    panic!("no list in R{reg}")
                };
                assert!(list.push_item(item).is_ok(), "nobody has it open");
            }
            if !self.run_writes.is_empty() {
                for (reg, value) in self.run_writes.remove(0) {
                    self.regs()[reg as usize] = value;
                }
            }
            if !self.run_cells.is_empty() {
                if let Some((reg, is_new, value)) = self.run_cells.remove(0) {
                    let cells = self.cells.entry(reg).or_default();
                    match cells.back_mut().filter(|_| !is_new) {
                        Some(cell) => *cell = value,
                        None => cells.push_back(value),
                    }
                }
            }
            if !self.run_captures.is_empty() {
                let (up, value) = self.run_captures.remove(0);
                self.captures[up] = value;
            }
            if let Some((reg, fields)) = self.run_fills.take() {
                let Value::Map(map) = self.regs()[reg as usize].clone() else {
                    panic!("no map in R{reg}");
                };
                let mut map = map.borrow_mut();
                for (name, value) in fields {
                    map.insert(name.as_str().into(), value);
                }
            }
            // As the runtime does. The context may still say where the registers of a
            // function were that the body called by itself.
            if let Some((frame, _)) = self.frame {
                ctx.frame = frame.cast();
            }
            self.run_returns.remove(0)
        }
        fn grows(&mut self, which: u32, text: &mut Value, args: &[Value]) -> bool {
            wreck_registers();
            let given = std::iter::once(&*text).chain(args);
            let given = given.map(Value::repr).collect();
            self.grow_calls.push((which, given));
            self.grow_holders.push(holders(text));
            if self.grown.is_empty() {
                return false;
            }
            *text = self.grown.remove(0);
            true
        }
        fn new_function(&mut self, which: u32, laid: LaidDown<'_, Value>) -> Option<Value> {
            wreck_registers();
            let laid = laid.each().map(|it| match it {
                Laid::Value(value) => laid_as(value),
                // The register's number, of the frame that the body runs on.
                Laid::Shared(at) => {
                    let (frame, _) = self.frame.expect("a frame");
                    let from = at - frame as usize as u64;
                    let r = from / cig_native::value::SIZE as u64;
                    (cig_native::block::SHARED, r)
                }
            });
            self.function_calls.push((which, laid.collect()));
            self.held_at_builtin
                .extend(self.watched.iter().map(holders));
            match self.function_returns.is_empty() {
                true => None,
                false => self.function_returns.remove(0),
            }
        }
        fn builtin(&mut self, which: u32, args: &[Value]) -> Came<Value> {
            wreck_registers();
            let given = args.iter().map(Value::repr).collect();
            self.builtin_calls.push((which, given));
            let lists = args.iter().filter_map(|arg| match arg {
                Value::List(list) => Some(cigscript::value::List::strong_count(list)),
                _ => None,
            });
            self.builtin_holders = lists.collect();
            self.held_at_builtin
                .extend(self.watched.iter().map(holders));
            self.move_list();
            if let Some(Value::List(list)) = &self.builtin_shortens {
                // (However it lies, and it lies so still.)
                list.pop_item().expect("a list that nobody reads");
            }
            match self.builtin_returns.is_empty() {
                true => Came::AnotherWay,
                false => self.builtin_returns.remove(0),
            }
        }
        fn list(&mut self, ctx: &mut Context, reg: u32) -> bool {
            wreck_registers();
            self.list_calls.push(reg);
            let (frame, len) = self.frame.expect("a frame");
            assert!((reg as usize) < len);
            // SAFETY: `enter` set `frame` to the frame the body runs on,
            // which outlives the body's run and is touched by nothing
            // else while a helper runs.
            let value = unsafe { &*frame.add(reg as usize) };
            let Value::List(list) = value else {
                return false;
            };
            let Ok(mut elements) = list.try_borrow_mut() else {
                return false;
            };
            ctx.left = elements.as_mut_ptr() as u64;
            ctx.right = elements.len() as u64;
            true
        }
        fn again(&mut self, _ctx: &mut Context, pc: u32) -> Stop {
            wreck_registers();
            self.again_calls.push(pc);
            assert!(!self.again_returns.is_empty(), "again was not expected");
            self.move_list();
            if !self.again_writes.is_empty() {
                let (reg, value) = self.again_writes.remove(0);
                self.regs()[reg as usize] = value;
            }
            self.again_returns.remove(0)
        }
        fn push(&mut self, _ctx: &mut Context, list: u32, value: u32, dst: u32) -> bool {
            wreck_registers();
            self.push_calls.push((list, value, dst));
            if self.refuses || self.no_push {
                return false;
            }
            let Value::List(items) = &self.regs()[list as usize] else {
                return false;
            };
            let items = items.clone();
            // One that somebody has open is the interpreter's to answer for. (To open one of numbers
            // makes it one of values.)
            let has_numbers = items.has_numbers();
            if !has_numbers && items.try_borrow_mut().is_err() {
                return false;
            }
            let from = (value & !(PUSH_SHARED | PUSH_CONSTANT)) as usize;
            let v = match value {
                _ if value & PUSH_CONSTANT != 0 => self.constants[from].clone(),
                _ if value & PUSH_SHARED != 0 => self.regs()[from].clone(),
                _ => std::mem::replace(&mut self.regs()[from], Value::Null),
            };
            let left = match has_numbers {
                true => items.push_item(v),
                false => Err(v),
            };
            if let Err(v) = left {
                items.borrow_mut().push(v);
            }
            if dst != PUSH_NOWHERE {
                self.regs()[dst as usize] = Value::List(items);
            }
            true
        }
        fn copy(&mut self, _ctx: &mut Context, dst: u32, src: u32) -> bool {
            wreck_registers();
            self.copy_calls.push((dst, src));
            if self.refuses {
                return false;
            }
            let regs = self.regs();
            regs[dst as usize] = regs[src as usize].clone();
            true
        }
        fn clear(&mut self, _ctx: &mut Context, reg: u32) -> bool {
            wreck_registers();
            self.clear_calls.push(reg);
            if self.called_at != 0 {
                let (frame, _) = self.frame.expect("a frame");
                // SAFETY: a called function's registers start past its caller's
                // first, so there is one below them.
                let below = unsafe { &*frame.sub(1) };
                self.below_at_clear.push(below.repr());
            }
            let held = self.watched.as_ref().map(holders);
            self.held_at_clear.extend(held);
            if self.refuses {
                return false;
            }
            self.regs()[reg as usize] = Value::Null;
            true
        }
        fn fields(&mut self, ctx: &mut Context, reg: u32) -> bool {
            wreck_registers();
            self.fields_calls.push(reg);
            let Value::Map(map) = &self.regs()[reg as usize] else {
                return false;
            };
            let Ok(mut entries) = map.try_borrow_mut() else {
                return false;
            };
            let shape = entries.shape();
            if shape == cigscript::shape::NONE {
                return false;
            }
            let Some(first) = entries.values_mut().next() else {
                return false;
            };
            ctx.left = first as *mut Value as u64;
            ctx.right = u64::from(shape);
            true
        }
        fn quick(&mut self, ctx: &mut Context, pc: u32) -> u32 {
            wreck_registers();
            self.quick_calls.push(pc);
            if let Some((own, _)) = self.own {
                // SAFETY: both are records of the one run.
                self.quick_records.push(unsafe { ctx.top.offset_from(own) });
            }
            self.held_at_quick.extend(self.watched.iter().map(holders));
            if let Some(r) = self.looks_in {
                let (_, frame) = self.own.expect("a body's own record");
                // SAFETY: the body's own registers lie in front of those of the function
                // that was called.
                let there = unsafe { &*frame.cast::<Value>().add(r) };
                self.was_there.push(called::words(there));
            }
            if !self.reads_nothing {
                let found = self.regs().iter().map(Value::repr).collect();
                self.quick_frames.push(found);
            }
            if let Some((_, reg, name)) = self.quick_adds.filter(|(at, ..)| *at == pc) {
                let Value::Map(map) = &self.regs()[reg as usize] else {
                    panic!("R{reg} has no map");
                };
                map.borrow_mut().add_field(name, Value::Int(0));
            }
            if self.quick_returns.is_empty() {
                return 0;
            }
            let (answer, write) = self.quick_returns.remove(0);
            if let (1, Some((reg, value))) = (answer, write) {
                self.regs()[reg as usize] = value;
            }
            self.move_list();
            answer
        }
        fn step_in(&mut self, ctx: &mut Context, _pc: u32) -> bool {
            wreck_registers();
            self.within.push(ctx.within);
            ctx.within != 0
        }
        fn step_out(&mut self, _ctx: &mut Context) {
            wreck_registers();
        }
        fn quick_in(&mut self, ctx: &mut Context, pc: u32) -> u32 {
            self.within.push(ctx.within);
            self.quick(ctx, pc)
        }
        fn take(&mut self, _ctx: &mut Context, dst: u32, _value: Value) -> bool {
            panic!("a body puts what it is lent into R{dst} by itself")
        }
        fn look(&mut self, ctx: &mut Context, value: &Value) -> Item {
            wreck_registers();
            let moved = self.moves_at.is_some_and(|n| self.look_calls.len() >= n);
            self.look_calls.push(value.repr());
            let (left, right, found) = match value {
                Value::Map(map) => {
                    let mut entries = map.borrow_mut();
                    let shape = entries.shape();
                    let first = entries.values_mut().next();
                    match first.filter(|_| shape != cigscript::shape::NONE) {
                        Some(first) => (first as *mut Value as u64, u64::from(shape), Item::Map),
                        None => return Item::Neither,
                    }
                }
                Value::List(row) => {
                    let mut row = row.borrow_mut();
                    (row.as_mut_ptr() as u64, row.len() as u64, Item::List)
                }
                _ => return Item::Neither,
            };
            ctx.left = left + if moved { 16 } else { 0 };
            ctx.right = right;
            found
        }
        fn captured(&mut self, up: u32) -> *const Value {
            wreck_registers();
            if up & cig_native::layout::OWN_CELL != 0 {
                self.captured_calls.push(up);
                let own = up & !cig_native::layout::OWN_CELL;
                if let Some(at) = self.captured_at.get(own as usize) {
                    return *at as *const Value;
                }
                let cells = self.cells.get_mut(&own);
                let cell = cells.and_then(LinkedList::back_mut);
                return cell.map_or(std::ptr::null(), |cell| std::ptr::from_mut(cell));
            }
            let calls = self.captured_calls.len();
            let moved = self.captured_moves_at.is_some_and(|n| calls >= n);
            self.captured_calls.push(up);
            if let Some(at) = self.captured_at.get(up as usize + usize::from(moved)) {
                return *at as *const Value;
            }
            match self.captures.get_mut(up as usize + usize::from(moved)) {
                Some(value) => std::ptr::from_mut(value).cast_const(),
                None => std::ptr::null(),
            }
        }
        fn which(&mut self, reg: u32) -> u32 {
            wreck_registers();
            let moved = self
                .which_moves_at
                .is_some_and(|n| self.which_calls.len() >= n);
            self.which_calls.push(reg);
            let func = function_of(&self.regs()[reg as usize]);
            func.map_or(0, |func| func + 1 + u32::from(moved))
        }
        fn captured_in(&mut self, reg: u32, up: u32) -> *const Value {
            wreck_registers();
            self.captured_in_calls.push((reg, up));
            if let Some(at) = self.captured_at.get(up as usize) {
                return *at as *const Value;
            }
            let func = function_of(&self.regs()[reg as usize]);
            let closed = match self.shares {
                true => func.map(|_| &mut self.captures),
                false => func.and_then(|func| self.closed.get_mut(&func)),
            };
            match closed.and_then(|closed| closed.get_mut(up as usize)) {
                Some(value) => std::ptr::from_mut(value).cast_const(),
                None => std::ptr::null(),
            }
        }
        fn new_map(room: u32) -> u64 {
            wreck_registers();
            MAP_ROOMS.with_borrow_mut(|all| all.push(room));
            let entries = cigscript::shape::Entries::with_capacity(room as usize);
            cigscript::value::Map::given_up(entries.into())
        }
        fn new_list(room: u32) -> u64 {
            wreck_registers();
            ROOMS.with_borrow_mut(|all| all.push(room));
            let list = cigscript::held::New::with_room(room as usize);
            cigscript::value::List::given_up(list.into())
        }
        /// Another list each time, and the one before is gone.
        fn repeated(value: &mut Value, times: i64) -> bool {
            wreck_registers();
            let Value::List(list) = &*value else {
                panic!("{} is no list", value.repr());
            };
            if times < 1 || cigscript::held::Held::strong_count(list) > 1 {
                return false;
            }
            let items = list.borrow().to_vec();
            let all = items.len() * times as usize;
            *value = Value::list(items.into_iter().cycle().take(all).collect());
            true
        }
        fn make_room(list: &Value) -> u64 {
            wreck_registers();
            ROOM_MADE.set(ROOM_MADE.get() + 1);
            let Value::List(list) = list else {
                panic!("{} is no list", list.repr());
            };
            list.makes_room()
        }
        fn item_of(list: &Value, index: i64) -> Option<(u8, u64)> {
            wreck_registers();
            ITEMS_OF.with_borrow_mut(|all| all.push(index));
            let Value::List(list) = list else {
                panic!("{} is no list", list.repr());
            };
            let len = list.len() as i64;
            let at = if index < 0 { index + len } else { index };
            list.lends_item(usize::try_from(at).ok()?)
        }
        fn made_plain(list: &Value, more: u32) -> u64 {
            wreck_registers();
            MADE_PLAIN.with_borrow_mut(|all| all.push(more));
            let Value::List(list) = list else {
                panic!("{} is no list", list.repr());
            };
            list.made_plain(more as usize)
        }
        fn new_flat(kind: u16, room: u32) -> u64 {
            wreck_registers();
            ROOMS.with_borrow_mut(|all| all.push(room));
            cigscript::value::List::given_up(cigscript::value::List::empty_of(kind, room as usize))
        }
        fn settles(list: &Value) {
            wreck_registers();
            SETTLED.set(SETTLED.get() + 1);
            let Value::List(list) = list else {
                panic!("{} is no list", list.repr());
            };
            list.settles();
        }
        fn append(list: &Value, value: Value) {
            wreck_registers();
            APPENDED.with_borrow_mut(|all| all.push(value.repr()));
            let Value::List(list) = list else {
                panic!("{} is no list", list.repr());
            };
            if let Err(value) = list.push_item(value) {
                list.borrow_mut().push(value);
            }
        }
        fn put_over(list: &Value, index: i64, value: Value) -> Result<Value, Value> {
            wreck_registers();
            WRITTEN.with_borrow_mut(|all| all.push((index, value.repr())));
            let Value::List(list) = list else {
                panic!("{} is no list", list.repr());
            };
            let at = usize::try_from(index).expect("a body asks for the place itself");
            if list.put_item(at, &value) {
                return Ok(value);
            }
            match list.borrow_mut().get_mut(at) {
                Some(item) => Ok(std::mem::replace(item, value)),
                None => Err(value),
            }
        }
        fn at_key(how: ByKey, map: &Value, key: &Value) -> Lies<Value> {
            wreck_registers();
            LOOKED_FOR.with_borrow_mut(|all| all.push((how, key.repr())));
            let (Value::Map(map), Value::Str(key)) = (map, key) else {
                panic!("{} of {}", key.repr(), map.repr());
            };
            if ANOTHER_WAY.get() {
                return Lies::AnotherWay;
            }
            let first = match how {
                ByKey::Item | ByKey::Has | ByKey::Get => None,
                ByKey::Inc => Some(Value::Int(0)),
                ByKey::Set => Some(Value::Null),
            };
            let mut map = map.borrow_mut();
            let at = match (map.get_index_of(key), first) {
                (Some(at), _) => at,
                (None, None) => return Lies::Nowhere,
                (None, Some(first)) => map.insert_full(key.clone(), first).0,
            };
            Lies::At(std::ptr::from_ref(map.value_at(at).expect("a value")))
        }
        fn compares(how: Compare, x: &Value, y: &Value) -> Option<bool> {
            wreck_registers();
            COMPARED.set(COMPARED.get() + 1);
            let order = || match (x, y) {
                (Value::Str(x), Value::Str(y)) => Some(x.cmp(y)),
                _ => x.as_f64()?.partial_cmp(&y.as_f64()?),
            };
            match how {
                Compare::Equal => Some(x.equals(y)),
                Compare::Less => order().map(std::cmp::Ordering::is_lt),
                Compare::LessOrEqual => order().map(std::cmp::Ordering::is_le),
            }
        }
    }

    thread_local! {
        /// How much room each list was to have that a body asked for, in order.
        static ROOMS: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
        /// The same of each map.
        static MAP_ROOMS: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
        /// How often a list was given room for one item more.
        static ROOM_MADE: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
        /// How much room each list was to have that a body had made one of values, in order.
        static MADE_PLAIN: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
        /// How often the runtime looked through a list of values for numbers of one kind.
        static SETTLED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
        /// The items that a body asked the runtime for, in order.
        static ITEMS_OF: RefCell<Vec<i64>> = const { RefCell::new(Vec::new()) };
        /// What a body had the runtime put behind the last item of a list, in order, and what it
        /// had it put in an item's place.
        static APPENDED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
        static WRITTEN: RefCell<Vec<(i64, String)>> = const { RefCell::new(Vec::new()) };
        /// How often a body asked what the runtime says of two values.
        static COMPARED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
        /// The keys that bodies asked for, in order, and what for.
        static LOOKED_FOR: RefCell<Vec<(ByKey, String)>> = const { RefCell::new(Vec::new()) };
        /// The runtime says of no key where its value lies.
        static ANOTHER_WAY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    /// `m`'s bodies under `rule` and `mode`, mapped and armed, with
    /// their rows.
    fn load(m: &Module, rule: Rule, mode: Mode) -> (cig_native::Code, Vec<cig_native::Body>) {
        load_from(m, rule, mode, None)
    }

    /// [`load`], with the bodies compiled from `profile`.
    fn load_from(
        m: &Module,
        rule: Rule,
        mode: Mode,
        profile: Option<&Profile>,
    ) -> (cig_native::Code, Vec<cig_native::Body>) {
        let arch = Arch::host().expect("a machine with a loader");
        let out = bodies_from(m, rule, arch, mode, profile).expect("bodies");
        assert!(!out.code.is_empty(), "nothing is made: {:?}", out.report);
        let rows = out.bodies.clone();
        let section = Section {
            arch,
            module: [0u8; 32],
            code: out.code,
            entries: Vec::new(),
            sites: Vec::new(),
            bodies: out.bodies,
            rule: out.rule,
        };
        let code = armed(&section);
        let constants = every_function(m).map(constants_of).collect();
        LOADED.with_borrow_mut(|all| all.push((rows.clone(), constants)));
        (code, rows)
    }

    /// The code of `section`, which this generator has just made for this
    /// machine, mapped and armed.
    fn armed(section: &Section) -> cig_native::Code {
        let body = section.to_bytes().expect("a section");
        let mut file = tempfile::NamedTempFile::new().expect("a temp file");
        file.write_all(&vec![0u8; 65_536]).expect("written");
        file.write_all(&body).expect("written");
        file.flush().expect("flushed");
        let read = std::fs::File::open(file.path()).expect("opened");
        let tables = Tables::parse(&body).expect("its tables");
        let code_len = tables.code_len as usize;
        let mapped = Mapped::map(&read, 65_536, code_len).expect("mapped");
        // SAFETY: the file is this test's own and nothing writes it
        // after `flush`; the code is this generator's fresh output for
        // this machine, with these tables.
        unsafe { mapped.arm(&body[..code_len], &tables) }.expect("armed")
    }

    /// The constants of each function of a module, as the runtime has them.
    type Constants = Vec<Vec<Value>>;

    thread_local! {
        /// What a test has loaded: the rows of its bodies and the constants
        /// they read where they lie.
        static LOADED: std::cell::RefCell<Vec<(Vec<cig_native::Body>, Constants)>> =
            const { std::cell::RefCell::new(Vec::new()) };
    }

    /// The functions of `m` in the order the VM numbers them.
    fn every_function(m: &Module) -> impl Iterator<Item = &Function> {
        fn each<'m>(f: &'m Function, out: &mut Vec<&'m Function>) {
            out.push(f);
            f.children.iter().for_each(|child| each(child, out));
        }
        let mut out = Vec::new();
        each(&m.main, &mut out);
        out.into_iter()
    }

    fn constants_of(f: &Function) -> Vec<Value> {
        let value = |constant: &Constant| match constant {
            Constant::Bool(b) => Value::bool(*b),
            Constant::Int(n) => Value::Int(*n),
            Constant::Float(n) => Value::float(*n),
            Constant::Str(text) => Value::Str(text.as_str().into()),
        };
        f.constants.iter().map(value).collect()
    }

    /// Where the constants of function `func` lie, of the module whose bodies
    /// have these `rows`.
    fn constants_at(rows: &[cig_native::Body], func: usize) -> *const Value {
        LOADED.with_borrow(|all| {
            let loaded = all.iter().rev().find(|(theirs, _)| theirs == rows);
            let of = loaded.and_then(|(_, constants)| constants.get(func));
            of.map_or(std::ptr::null(), Vec::as_ptr)
        })
    }

    /// Enter body 0 at the resume point whose pc is `pc`, on `frame`,
    /// with `steps` of the budget left.
    fn enter(
        code: &cig_native::Code,
        rows: &[cig_native::Body],
        pc: u32,
        frame: &mut [Value],
        steps: i64,
        host: &mut Recording,
    ) -> (Stop, Context) {
        enter_with(code, rows, pc, frame, (steps, 10), host)
    }

    /// [`enter`], with so many calls left to nest from here too.
    fn enter_with(
        code: &cig_native::Code,
        rows: &[cig_native::Body],
        pc: u32,
        frame: &mut [Value],
        room: (i64, i64),
        host: &mut Recording,
    ) -> (Stop, Context) {
        let (stop, gave, ctx) = comes_back(code, rows, pc, frame, room, host);
        let stop = stop.unwrap_or_else(|| panic!("no stop, but {}", gave.repr()));
        (stop, ctx)
    }

    /// [`enter_with`], of a function that another body can call too: no stop where it gets to its
    /// return, and what it gives.
    fn comes_back(
        code: &cig_native::Code,
        rows: &[cig_native::Body],
        pc: u32,
        frame: &mut [Value],
        (steps, depth): (i64, i64),
        host: &mut Recording,
    ) -> (Option<Stop>, Value, Context) {
        let at = rows[0]
            .resumes
            .iter()
            .position(|p| *p == pc)
            .unwrap_or_else(|| panic!("pc {pc} is no resume point of {:?}", rows[0].resumes));
        let mut ctx = Context::new(steps, depth);
        // The calls in place have their registers above the function's own, where
        // the VM's stack goes on.
        let own = frame.len();
        let take = |reg: &mut Value| std::mem::replace(reg, Value::Null);
        let mut stack: Vec<Value> = frame.iter_mut().map(take).collect();
        stack.resize(own + 64, Value::Null);
        ctx.frame = stack.as_mut_ptr().cast();
        host.frame = Some((stack.as_mut_ptr(), own));
        // A cell for every pc a test's function can have.
        if host.sites.len() < 256 {
            host.sites.resize(256, 0);
        }
        host.ways.resize(2 * WAYS, 0);
        ctx.ways = host.ways.as_ptr();
        if !host.letters.is_empty() {
            // A text is the address of its block.
            const { assert!(size_of::<cig_native::text::Text>() == 8) }
            ctx.letters = host.letters.as_ptr().cast();
        }
        let func = rows[0].func as usize;
        let functions = Functions::of([0; 64]);
        let constants = |func: usize| constants_at(rows, func).cast();
        functions.know(func, host.sites.as_ptr(), constants(func));
        for (n, call) in rows[0].calls.iter().enumerate() {
            let func = call.func as usize;
            let cells = host.placed.get(n).unwrap_or(&host.sites);
            functions.know(func, cells.as_ptr(), constants(func));
        }
        ctx.functions = functions.first();
        // The body's own record, room for so many calls, and the record of the call that is
        // one too many: that one is written before anybody looks.
        let mut records = vec![cig_native::Frame::default(); 2 + depth.max(0) as usize];
        records[0].marks = HERE;
        ctx.top = records.as_mut_ptr();
        ctx.top_end = &raw const records[records.len() - 1];
        let mut gave = Value::Null;
        let bits = code
            .enter_frame(0, at as u32, &mut gave, &mut ctx, host)
            .expect("a body and a resume point it has");
        for (reg, value) in frame.iter_mut().zip(stack) {
            *reg = value;
        }
        let stop = Stop::from_bits(bits);
        let is_over = cig_native::layout::returned(bits).is_some();
        assert!(stop.is_some() != is_over, "{bits:#x}");
        (stop, gave, ctx)
    }

    /// The frame of [`loop_that_calls`] at the loop's start, turn `i` with
    /// `total` so far.
    fn at_the_call(total: i64, i: i64) -> Vec<Value> {
        let mut frame = at_the_loop(total, i);
        frame.extend([Value::Null, Value::Null, Value::Null]);
        frame
    }

    /// Where a body leaves for something that comes seldom, it says so as at a guess that failed, if
    /// there's a next build: that one has code for it. A function with a call in place knows whether
    /// there is one as any other does.
    #[test]
    fn what_comes_seldom_in_a_call_in_place_is_told_to_the_next_build() {
        // `f(x, i) { if x { snuff 1 }; snuff 2 }`. The first turn finds `x` in R7.
        let work = vec![
            Instr::asbx(Op::LOADINT, 2, 1),
            Instr::asbx(Op::TEST, 0, 1),
            Instr::asbx(Op::LOADINT, 2, 2),
        ];
        let mut m = loop_that_calls(small(work, Vec::new()));
        m.main.instrs[6] = Instr::abc(Op::MOV, 6, 7, 0);
        let runs = profile_of(0, Vec::new());
        for seen in [None, Some(&runs)] {
            let (code, rows) = load_from(&m, Rule::Every, Mode::Walked, seen);
            assert_eq!(rows[0].calls.len(), 1, "the call is in place");
            let mut frame = at_the_call(0, 0);
            // Its block doesn't say whether it has any keys.
            frame[7] = Value::record(cigscript::shape::Entries::unshaped(0));
            let mut host = Recording::default();
            let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
            assert!(matches!(stop, Stop::At(_)) && ctx.within != 0, "{stop:?}");
            let counts = ctx.flags & Context::LEFT_ON_A_GUESS != 0;
            assert_eq!(counts, seen.is_some());
        }
    }

    #[test]
    fn a_small_function_is_written_where_a_loop_calls_it() {
        let m = loop_that_calls(add());
        for mode in [
            Mode::Promoted,
            Mode::Audited,
            Mode::Frame,
            Mode::Walked,
            Mode::WalkedAudited,
        ] {
            for rule in [Rule::Loops, Rule::Every] {
                let (code, rows) = load(&m, rule, mode);
                let mut frame = at_the_call(0, 0);
                let mut host = Recording::default();
                let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
                // Ten turns, each a step of the loop's and one of the
                // function's, and nobody was asked for anything.
                assert_eq!(stop, Stop::At(11), "{mode:?}");
                assert_eq!(ctx.steps_left, 980, "{mode:?}");
                assert!(host.run_calls.is_empty() && host.again_calls.is_empty());
                assert!(matches!(frame[0], Value::Int(45)), "{}", frame[0].repr());
            }
        }
        // The checked build leaves every call to the VM.
        let (code, rows) = load(&m, Rule::Every, Mode::Checked);
        let mut frame = at_the_call(0, 3);
        let mut host = Recording::default();
        let (stop, _) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(8));
    }

    /// The steps of the way a call takes, and no other's: one ends in a jump,
    /// one falls through.
    #[test]
    fn a_call_in_place_counts_the_steps_of_the_way_it_goes() {
        // `if b < 5 { a - b } else { a + b }`, with three steps in one and two
        // in the other.
        let work = vec![
            Instr::asbx(Op::LOADINT, 3, 5),
            Instr::abc(Op::LTJ, 1, 3, 3), // pc 2 -> 6
            steps(0, 2),
            Instr::abc(Op::ADD, 2, 0, 1),
            Instr::asbx(Op::JMP, 0, 2), // pc 5 -> 8
            steps(0, 3),
            Instr::abc(Op::SUB, 2, 0, 1),
        ];
        let (code, rows) = load(
            &loop_that_calls(small(work, Vec::new())),
            Rule::Loops,
            Mode::Promoted,
        );
        let mut frame = at_the_call(0, 0);
        let mut host = Recording::default();
        let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(11));
        // Five turns of 1, 1 and 3 steps, and five of 1, 1 and 2.
        assert_eq!(ctx.steps_left, 1_000 - 45);
        assert!(matches!(frame[0], Value::Int(25)), "{}", frame[0].repr());
        assert!(host.again_calls.is_empty());
    }

    /// `testset`: a value that is true goes to the register, and one that is
    /// not jumps.
    #[test]
    fn a_testset_in_a_call_in_place_keeps_what_is_true() {
        // `R2 = 100; if b { R2 = b; R2 += 1000 }; snuff a + R2`.
        let work = vec![
            Instr::asbx(Op::LOADINT, 2, 100),
            Instr::abc(Op::TESTSET, 2, 1, 1), // pc 2 -> 4
            Instr::abc(Op::ADDK, 2, 2, 0),
            Instr::abc(Op::ADD, 2, 0, 2),
        ];
        let (code, rows) = load(
            &loop_that_calls(small(work, vec![Constant::Int(1000)])),
            Rule::Loops,
            Mode::Promoted,
        );
        let mut frame = at_the_call(0, 0);
        let mut host = Recording::default();
        let (stop, _) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(11));
        // 100 for the 0 of the first turn, and 1 to 9 with a thousand each.
        let want = Value::Int(100 + 45 + 9 * 1000);
        assert_eq!(frame[0].repr(), want.repr());
        assert!(host.again_calls.is_empty());
    }

    /// `f(a, b) { snuff g(b, a) }` and `g(a, b) { snuff a - b }`: each argument
    /// of the call in the call is where that call has it.
    #[test]
    fn a_call_in_a_call_in_place_has_its_own_arguments() {
        let mut f = function(
            6,
            2,
            vec![
                steps(0, 1),
                Instr::abc(Op::MOV, 4, 1, 0),
                Instr::abc(Op::MOV, 5, 0, 0),
                Instr::abc(Op::CALLF, 3, 2, 0),
                Instr::abc(Op::RET, 3, 0, 0),
            ],
        );
        f.kind = FuncKind::Pull;
        f.callees = vec![2];
        let mut m = loop_that_calls(f);
        let g = small(vec![Instr::abc(Op::SUB, 2, 0, 1)], Vec::new());
        m.main.children.push(g);
        let (code, rows) = load(&m, Rule::Loops, Mode::Promoted);
        let mut frame = at_the_call(0, 0);
        let mut host = Recording::default();
        let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(11));
        // `total = i - total`, ten times from 0.
        assert!(matches!(frame[0], Value::Int(5)), "{}", frame[0].repr());
        assert_eq!(ctx.steps_left, 1_000 - 30);
        assert!(host.again_calls.is_empty());
    }

    /// Whatever the function did before it could not go on is forgotten: the
    /// runtime makes the call from its first instruction, with the arguments
    /// where a call has them and the steps that were left before it.
    #[test]
    fn a_call_in_place_that_cannot_go_on_is_made_by_the_runtime_from_its_start() {
        // Two steps and a product before the sum that overflows.
        let work = vec![
            Instr::abc(Op::MUL, 3, 1, 1),
            steps(0, 1),
            Instr::abc(Op::ADD, 2, 0, 3),
        ];
        let m = loop_that_calls(small(work, Vec::new()));
        for mode in [Mode::Promoted, Mode::Audited, Mode::Frame] {
            let (code, rows) = load(&m, Rule::Loops, mode);
            let mut frame = at_the_call(i64::MAX - 65, 8);
            let mut host = Recording {
                again_returns: vec![Stop::At(9)],
                again_writes: vec![(5, Value::Int(70))],
                ..Recording::default()
            };
            let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 100, &mut host);
            // Turn 8 adds 64, and turn 9 would add 81 to the one below the
            // largest int. The runtime made that call and says 70.
            assert_eq!(stop, Stop::At(11), "{mode:?}");
            assert_eq!(host.again_calls, vec![8], "{mode:?}");
            let largest = Value::Int(i64::MAX - 1).repr();
            assert_eq!(frame[6].repr(), largest, "{mode:?}: the first argument");
            assert_eq!(frame[7].repr(), "9", "{mode:?}: the second");
            assert!(matches!(frame[0], Value::Int(70)), "{}", frame[0].repr());
            // A step of the loop's each turn, and the function's two in the
            // one that went on: the runtime counts the other's.
            assert_eq!(ctx.steps_left, 96, "{mode:?}");
            // It raised: the body returns that, and nothing ran after it.
            let mut frame = at_the_call(i64::MAX, 9);
            let mut host = Recording {
                again_returns: vec![Stop::Raised(8)],
                ..Recording::default()
            };
            let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 100, &mut host);
            assert_eq!(stop, Stop::Raised(8), "{mode:?}");
            assert_eq!(ctx.steps_left, 99, "{mode:?}");
        }
    }

    /// A budget that does not hold the call, and a stack that does not hold
    /// its frame: the runtime makes it, which finds the step or the frame
    /// there is none for.
    #[test]
    fn a_call_in_place_needs_the_steps_and_the_depth_a_call_needs() {
        let (code, rows) = load(&loop_that_calls(add()), Rule::Loops, Mode::Promoted);
        for (left, depth, asked) in [(2, 1, false), (1, 1, true), (2, 0, true)] {
            let mut frame = at_the_call(0, 9);
            let mut host = Recording {
                again_returns: vec![Stop::At(8)],
                ..Recording::default()
            };
            let (stop, ctx) = enter_with(&code, &rows, 5, &mut frame, (left, depth), &mut host);
            assert_eq!(
                host.again_calls.len(),
                usize::from(asked),
                "{left}, {depth}"
            );
            // The loop's own step is counted either way, the function's where
            // it ran.
            let (at, spent) = if asked { (8, 1) } else { (11, 2) };
            assert_eq!(stop, Stop::At(at), "{left}, {depth}");
            assert_eq!(ctx.steps_left, left - spent, "{left}, {depth}");
        }
    }

    /// What an int by an int gives is a guess, by who reads it: here the sum
    /// after the call, which saw ints. One that does not divide is made by the
    /// runtime, and the float that comes is that guess's leave. The function
    /// does not read its first argument, so that may be anything.
    #[test]
    fn a_quotient_in_place_is_the_int_its_reader_saw_or_the_runtimes() {
        let half = small(vec![Instr::abc(Op::DIVK, 2, 1, 0)], vec![Constant::Int(2)]);
        let mut m = loop_that_calls(half);
        // total = total + f("text", i)
        m.main.instrs[6] = Instr::abx(Op::LOADK, 6, 0);
        m.main.constants = vec![Constant::Str("text".to_string())];
        m.main.instrs[9] = Instr::abc(Op::ADD, 0, 0, 5);
        let ints = || operands(TagSet::INT, TagSet::INT);
        let seen = profile_of(0, vec![(9, ints())]);
        // With no profile nothing says which of the two it is.
        let (_, rows) = load(&m, Rule::Every, Mode::Promoted);
        assert!(!rows.is_empty());
        let built = |seen| cig_codegen::built_from(&m, Rule::Every, Mode::Promoted, seen);
        assert_eq!(built(None)[0].in_place, Vec::<u32>::new());
        assert_eq!(built(Some(&seen))[0].in_place, [8]);
        let (code, rows) = load_from(&m, Rule::Every, Mode::Promoted, Some(&seen));
        // Turn 8 adds 4, and turn 9 would add 4.5.
        let mut frame = at_the_call(6, 8);
        let mut host = Recording {
            quick_returns: vec![(1, Some((6, Value::str("text")))); 2],
            again_returns: vec![Stop::At(9)],
            again_writes: vec![(5, Value::float(4.5))],
            ..Recording::default()
        };
        let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 100, &mut host);
        assert_eq!(host.again_calls, vec![8], "turn 9's alone");
        assert_eq!(stop, Stop::At(9));
        assert!(ctx.flags & Context::LEFT_ON_A_GUESS != 0);
        assert!(matches!(frame[0], Value::Int(10)), "{}", frame[0].repr());
        assert_eq!(frame[5].repr(), "4.5");
    }

    /// The other way round: where the reader of a quotient saw a float, one
    /// that leaves nothing is an int, and the runtime's.
    #[test]
    fn a_quotient_in_place_is_the_float_its_reader_saw_or_the_runtimes() {
        let half = small(vec![Instr::abc(Op::DIVK, 2, 1, 0)], vec![Constant::Int(2)]);
        let mut m = loop_that_calls(half);
        // total = total + f("text", i)
        m.main.instrs[6] = Instr::abx(Op::LOADK, 6, 0);
        m.main.constants = vec![Constant::Str("text".to_string())];
        m.main.instrs[9] = Instr::abc(Op::ADD, 0, 0, 5);
        let floats = operands(TagSet::FLOAT, TagSet::FLOAT);
        let seen = profile_of(0, vec![(9, floats)]);
        let (code, rows) = load_from(&m, Rule::Every, Mode::Promoted, Some(&seen));
        // Turn 7 adds 3.5, and turn 8 would add 4.
        let mut frame = at_the_call(0, 7);
        frame[0] = Value::float(0.0);
        let mut host = Recording {
            quick_returns: vec![(1, Some((6, Value::str("text")))); 2],
            again_returns: vec![Stop::At(9)],
            again_writes: vec![(5, Value::Int(4))],
            ..Recording::default()
        };
        let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 100, &mut host);
        assert_eq!(host.again_calls, vec![8], "turn 8's alone");
        assert_eq!(stop, Stop::At(9));
        assert!(ctx.flags & Context::LEFT_ON_A_GUESS != 0);
        assert_eq!(frame[0].repr(), "3.5");
        assert!(matches!(frame[5], Value::Int(4)));
    }

    /// The least int has no opposite: the runtime makes the call, and raises.
    #[test]
    fn a_call_in_place_that_negates_the_least_int_is_the_runtimes() {
        // total = -total
        let less = small(vec![Instr::abc(Op::NEG, 2, 0, 0)], Vec::new());
        let (code, rows) = load(&loop_that_calls(less), Rule::Loops, Mode::Promoted);
        let mut frame = at_the_call(-7, 0);
        let mut host = Recording::default();
        let (stop, _) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(11));
        assert!(matches!(frame[0], Value::Int(-7)), "ten times the other");
        let mut frame = at_the_call(i64::MIN, 0);
        let mut host = Recording {
            again_returns: vec![Stop::Raised(8)],
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!((stop, host.again_calls), (Stop::Raised(8), vec![8]));
    }

    /// A function that jumps back has a loop, whatever it jumps with: its call
    /// is made.
    #[test]
    fn a_function_that_jumps_back_is_not_written_where_it_is_called() {
        // `R2 = 0; do { R2 += 1 } while R2 < b; snuff R2`, and the same once.
        let turns = |to: i8| {
            let work = vec![
                Instr::asbx(Op::LOADINT, 2, 0),
                Instr::abc(Op::ADDK, 2, 2, 0),
                Instr::abc(Op::LTJ, 2, 1, to as u8), // pc 3
            ];
            let m = loop_that_calls(small(work, vec![Constant::Int(1)]));
            cig_codegen::built_from(&m, Rule::Loops, Mode::Promoted, None)[0]
                .in_place
                .clone()
        };
        assert_eq!(turns(0), [8]);
        assert_eq!(turns(-2), Vec::<u32>::new());
    }

    /// `for i in 0..10 { total += f(held, i) }` with `callee` as `f`: the
    /// loop's registers as in [`sum_loop`], `held` in `R5`, the call's result in
    /// `R6` and its arguments in `R7` and `R8`.
    fn loop_that_gives(callee: Function) -> Module {
        let mut main = function(
            12,
            0,
            vec![
                Instr::asbx(Op::LOADINT, 0, 0),
                Instr::asbx(Op::LOADINT, 1, 0),
                Instr::asbx(Op::LOADINT, 2, 10),
                Instr::asbx(Op::LOADINT, 3, 1),
                Instr::asbx(Op::FORPREP, 1, 6),
                steps(1, 1),
                Instr::abc(Op::MOV, 7, 5, 0),
                Instr::abc(Op::MOV, 8, 4, 0),
                Instr::abc(Op::CALLF, 6, 2, 0),
                Instr::abc(Op::ADD, 0, 0, 6),
                Instr::asbx(Op::FORLOOP, 1, -6),
                Instr::abc(Op::RET, 0, 0, 0),
            ],
        );
        main.children = vec![callee];
        main.callees = vec![1];
        module(main)
    }

    /// The frame of [`loop_that_gives`] at the loop's start, in its first
    /// turn.
    fn about_to_give(held: Value) -> Vec<Value> {
        let mut frame = at_the_loop(0, 0);
        frame.push(held);
        // Room for a call in the call.
        frame.resize(16, Value::Null);
        frame
    }

    /// `pull f(xs, i) { snuff xs[i] }`.
    fn element() -> Function {
        small(vec![Instr::abc(Op::GETINDEX, 2, 0, 1)], Vec::new())
    }

    #[test]
    fn a_function_on_a_list_is_written_where_a_loop_calls_it() {
        let m = loop_that_gives(element());
        for mode in [
            Mode::Promoted,
            Mode::Audited,
            Mode::Frame,
            Mode::Walked,
            Mode::WalkedAudited,
        ] {
            for rule in [Rule::Loops, Rule::Every] {
                let (code, rows) = load(&m, rule, mode);
                let placed = cig_native::Placed {
                    within: 0,
                    pc: 8,
                    func: 1,
                };
                assert_eq!(rows[0].calls, [placed], "what the runtime is told");
                let xs = list_of(ints(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10]));
                let mut frame = about_to_give(xs);
                let mut host = Recording::default();
                let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
                assert_eq!(stop, Stop::At(11), "{mode:?}");
                assert_eq!(frame[0].repr(), "55", "{mode:?}");
                assert_eq!(ctx.steps_left, 980, "a step of each, ten times");
                assert_eq!(ctx.within, 0);
                // The list was looked into where the caller has it (an
                // audited body has the runtime look as well, in every turn):
                // no argument was copied, and nobody asked for anything else.
                assert_eq!(host.list_calls, vec![5; if_audited(mode, 10)], "{mode:?}");
                assert!(host.copy_calls.is_empty(), "{:?}", host.copy_calls);
                assert!(host.within.is_empty() && host.again_calls.is_empty());
                assert!(matches!(frame[7], Value::Null), "{}", frame[7].repr());
            }
        }
        // The checked build leaves every call to the VM.
        let (code, rows) = load(&m, Rule::Every, Mode::Checked);
        assert!(rows[0].calls.is_empty());
        let mut frame = about_to_give(list_of(ints(&[1])));
        let (stop, _) = enter(
            &code,
            &rows,
            5,
            &mut frame,
            1_000,
            &mut Recording::default(),
        );
        assert_eq!(stop, Stop::At(8));
    }

    /// The runtime is told the callee's own pc, and which call it is in. For
    /// its quick way the argument's register shows the caller's value, and
    /// holds nothing afterwards.
    #[test]
    fn an_error_in_a_call_in_place_is_raised_in_there() {
        let (code, rows) = load(&loop_that_gives(element()), Rule::Loops, Mode::Promoted);
        let xs = list_of(ints(&[1, 2, 3]));
        let mut frame = about_to_give(xs.clone());
        let mut host = Recording {
            quick_returns: vec![(2, None)],
            ..Recording::default()
        };
        // The fourth turn's element is past the end.
        let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!((stop, ctx.within), (Stop::Raised(1), 1));
        assert_eq!((host.quick_calls, host.within), (vec![1], vec![1]));
        assert_eq!(host.quick_frames[0][7..9], ["[1, 2, 3]", "3"]);
        assert_eq!(frame[0].repr(), "6");
        assert!(matches!(frame[7], Value::Null), "{}", frame[7].repr());
        assert!(host.copy_calls.is_empty());
        let Value::List(xs) = &xs else {
            panic!("a list")
        };
        // This one and the frame's: the shown one was nobody's.
        drop(frame);
        assert_eq!(cigscript::held::Held::strong_count(xs), 1);
    }

    /// The interpreter gets the argument itself: whatever it runs may end the
    /// frame that is made for it.
    #[test]
    fn what_the_interpreter_runs_in_a_call_in_place_has_its_arguments() {
        let (code, rows) = load(&loop_that_gives(element()), Rule::Loops, Mode::Promoted);
        // The runtime's quick way has nothing for the fourth turn, and the
        // interpreter has: the turn goes on after it, and the fifth is ended
        // in there.
        let mut frame = about_to_give(list_of(ints(&[1, 2, 3])));
        let mut host = Recording {
            again_returns: vec![Stop::At(2), Stop::At(0)],
            again_writes: vec![(9, Value::Int(100))],
            ..Recording::default()
        };
        let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!((stop, ctx.within), (Stop::At(0), 1));
        assert_eq!(host.again_calls, vec![1, 1]);
        assert_eq!(host.within, vec![1; 4], "each asked for both ways");
        assert_eq!(frame[0].repr(), "106", "what it gave went on");
        // Both arguments' registers had their copies each time, which are still
        // there where the body stopped. The first were gone again when it went
        // on: nothing in it reads those registers.
        assert_eq!(host.copy_calls, [(7, 5), (8, 4)].repeat(2));
        assert!(host.clear_calls.contains(&7), "{:?}", host.clear_calls);
        assert_eq!(frame[7].repr(), "[1, 2, 3]");
        assert_eq!(frame[8].repr(), "4", "and the number is there too");
    }

    /// What a function makes is handed to its caller, not shared with a
    /// register nobody reads again.
    #[test]
    fn what_a_call_in_place_gives_is_moved_to_its_caller() {
        // `f(a, b) { snuff [] }`, and the caller keeps the last.
        let mut m = loop_that_gives(small(vec![Instr::abc(Op::NEWLIST, 2, 0, 0)], Vec::new()));
        m.main.instrs[9] = Instr::abc(Op::MOV, 5, 6, 0);
        let (code, rows) = load(&m, Rule::Every, Mode::Promoted);
        assert_eq!(rows[0].calls.len(), 1);
        let made = |n: i64| (1, Some((9, list_of(ints(&[n])))));
        let mut frame = about_to_give(Value::Null);
        let mut host = Recording {
            quick_returns: (0..10).map(made).collect(),
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(11));
        assert_eq!(host.quick_calls, vec![1; 10]);
        assert!(matches!(frame[9], Value::Null), "{}", frame[9].repr());
        let from_there = |(_, from): &&(u32, u32)| *from == 9;
        assert_eq!(host.copy_calls.iter().filter(from_there).count(), 0);
        let Value::List(last) = &frame[5] else {
            panic!("{}", frame[5].repr())
        };
        let others = usize::from(matches!(frame[6], Value::List(_)));
        assert_eq!(cigscript::held::Held::strong_count(last), 1 + others);
    }

    /// A field's site is the callee's own: the context's table has its cells.
    #[test]
    fn a_field_read_in_a_call_in_place_knows_the_callees_site() {
        // `f(m, i) { snuff m.x }`.
        let field = small(
            vec![Instr::abc(Op::GETFIELD, 2, 0, 0)],
            vec![Constant::Str("x".to_string())],
        );
        let (code, rows) = load(&loop_that_gives(field), Rule::Loops, Mode::Promoted);
        let map = record(&[("x", Value::Int(7)), ("y", Value::Int(0))]);
        let mut cells = vec![0; 256];
        cells[1] = found(shape_of(&map), 0);
        let mut host = Recording {
            placed: vec![cells],
            ..Recording::default()
        };
        let mut frame = about_to_give(map);
        let (stop, _) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(11));
        assert_eq!(frame[0].repr(), "70");
        assert!(host.fields_calls.is_empty(), "machine code looks itself");
        assert!(host.quick_calls.is_empty() && host.copy_calls.is_empty());
    }

    /// `f(xs, i) { snuff g(xs, i) }` and `g(xs, i) { snuff xs[i] }`: the calls
    /// are numbered from the outer one, and a stop in the inner one names that.
    #[test]
    fn a_call_in_a_call_in_place_is_named_by_its_own_number() {
        let mut f = function(
            6,
            2,
            vec![
                steps(0, 1),
                Instr::abc(Op::MOV, 3, 0, 0),
                Instr::abc(Op::MOV, 4, 1, 0),
                Instr::abc(Op::CALLF, 2, 2, 0),
                Instr::abc(Op::RET, 2, 0, 0),
            ],
        );
        f.kind = FuncKind::Pull;
        f.callees = vec![2];
        let mut m = loop_that_gives(f);
        m.main.children.push(element());
        let (code, rows) = load(&m, Rule::Loops, Mode::Promoted);
        let row = |within, pc, func| cig_native::Placed { within, pc, func };
        assert_eq!(rows[0].calls, [row(0, 8, 1), row(1, 3, 2)]);
        let mut frame = about_to_give(list_of(ints(&[1, 2, 3])));
        let mut host = Recording {
            quick_returns: vec![(2, None)],
            ..Recording::default()
        };
        let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!((stop, ctx.within), (Stop::Raised(1), 2));
        assert_eq!(host.within, vec![2]);
        // Its registers start after the outer call's `R2`: `R7 + 3`.
        assert_eq!(host.quick_frames[0][10..12], ["[1, 2, 3]", "3"]);
        assert_eq!(frame[0].repr(), "6");
        // The step of each of the three functions, four times.
        assert_eq!(ctx.steps_left, 1_000 - 12);
    }

    /// The budget ends in the call: the body stops there, and the bytecode goes
    /// on with the arguments the call would have.
    #[test]
    fn a_budget_that_ends_in_a_call_in_place_stops_the_body_in_there() {
        let (code, rows) = load(&loop_that_gives(element()), Rule::Loops, Mode::Promoted);
        let mut frame = about_to_give(list_of(ints(&[1, 2, 3])));
        let mut host = Recording::default();
        // Three steps: the loop's, the function's, the loop's.
        let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 3, &mut host);
        assert_eq!((stop, ctx.within), (Stop::At(0), 1));
        assert_eq!(ctx.steps_left, 0);
        assert_eq!(
            frame[7..9].iter().map(Value::repr).collect::<Vec<_>>(),
            ["[1, 2, 3]", "1"]
        );
        assert_eq!(host.copy_calls, vec![(7, 5), (8, 4)]);
    }

    /// `f(x) { x.map(x); snuff x }`, called on `R5` once, with an instruction of
    /// the interpreter's alone in front of the call and as its first one.
    fn a_call_among_the_interpreters() -> Module {
        let mut main = function(
            10,
            0,
            vec![
                Instr::asbx(Op::LOADINT, 0, 0),
                Instr::asbx(Op::LOADINT, 1, 0),
                Instr::asbx(Op::LOADINT, 2, 1),
                Instr::asbx(Op::LOADINT, 3, 1),
                Instr::asbx(Op::FORPREP, 1, 5),
                steps(1, 1),
                Instr::abc(Op::MOV, 7, 5, 0),
                Instr::abc(Op::EXHALE, 5, 1, 0),
                Instr::abc(Op::CALLF, 6, 1, 0),
                Instr::asbx(Op::FORLOOP, 1, -5),
                Instr::abc(Op::RET, 6, 0, 0),
            ],
        );
        let maps = Instr::abc(Op::CALLM_L, 1, 0, 0);
        let mut f = function(2, 1, vec![maps, Instr::abc(Op::RET, 0, 0, 0)]);
        f.kind = FuncKind::Pull;
        f.constants = vec![Constant::Str("map".into())];
        f.lists = vec![vec![Operand::Reg(0), Operand::Reg(0)]];
        main.children = vec![f];
        main.callees = vec![1];
        module(main)
    }

    /// The interpreter runs to the edge of a call and no further, and is told in
    /// which function it runs. The argument is there for as long as it does, and
    /// what the function gives back is the caller's still.
    #[test]
    fn the_interpreter_runs_up_to_a_call_in_place_and_then_in_it() {
        let m = a_call_among_the_interpreters();
        let (code, rows) = load(&m, Rule::Every, Mode::Promoted);
        assert_eq!(rows[0].calls.len(), 1);
        let xs = list_of(ints(&[1, 2]));
        let mut frame = ints(&[0, 0, 1, 1, 0]);
        frame.push(xs.clone());
        frame.resize(10, Value::Null);
        let mut host = Recording {
            run_returns: vec![Stop::At(8), Stop::At(1)],
            ..Recording::default()
        };
        let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!((stop, ctx.within), (Stop::At(10), 0), "it is in no call");
        assert_eq!(host.run_calls, [(7, 8), (0, 1)]);
        assert_eq!(host.within, [1], "the second one is in the call");
        assert_eq!(host.run_frames[1][7], "[1, 2]", "with its argument");
        assert_eq!(host.copy_calls, [(7, 5)], "what it gives is not asked for");
        assert_eq!(host.clear_calls, [7]);
        let held: Vec<_> = frame[5..8].iter().map(Value::repr).collect();
        assert_eq!(held, ["[1, 2]", "[1, 2]", "null"]);
        let Value::List(xs) = &xs else {
            panic!("a list")
        };
        assert_eq!(
            cigscript::held::Held::strong_count(xs),
            3,
            "this one and those two"
        );
    }

    /// The copy of an argument that was left out is made where the bytecode goes
    /// on between it and the call.
    #[test]
    fn a_lent_argument_is_there_where_the_body_stops_ahead_of_the_call() {
        let m = a_call_among_the_interpreters();
        let (code, rows) = load(&m, Rule::Every, Mode::Promoted);
        let mut frame = ints(&[0, 0, 1, 1, 0]);
        frame.push(list_of(ints(&[1, 2])));
        frame.resize(10, Value::Null);
        let mut host = Recording {
            run_returns: vec![Stop::At(7)],
            ..Recording::default()
        };
        let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!((stop, ctx.within), (Stop::At(7), 0));
        assert_eq!(host.copy_calls, [(7, 5)]);
        assert_eq!(frame[7].repr(), "[1, 2]");
    }

    /// A stop in a call in a call has the arguments of both, where the outer
    /// function reads its own again.
    #[test]
    fn a_stop_has_the_arguments_of_every_call_it_is_in() {
        // `f(xs, i) { snuff xs[g(xs, i)] }` and `g(xs, i) { snuff xs[i] }`.
        let work = vec![
            steps(0, 1),
            Instr::abc(Op::MOV, 3, 0, 0),
            Instr::abc(Op::MOV, 4, 1, 0),
            Instr::abc(Op::CALLF, 2, 2, 0),
            Instr::abc(Op::GETINDEX, 2, 0, 2),
            Instr::abc(Op::RET, 2, 0, 0),
        ];
        let mut f = function(6, 2, work);
        f.kind = FuncKind::Pull;
        f.callees = vec![2];
        let mut m = loop_that_gives(f);
        m.main.children.push(element());
        let (code, rows) = load(&m, Rule::Loops, Mode::Promoted);
        assert_eq!(rows[0].calls.len(), 2);
        let mut frame = about_to_give(list_of(ints(&[0, 1])));
        let mut host = Recording::default();
        // Two steps: the loop's and the outer function's.
        let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 2, &mut host);
        assert_eq!((stop, ctx.within), (Stop::At(0), 2));
        let held: Vec<_> = frame[7..12].iter().map(Value::repr).collect();
        assert_eq!(held, ["[0, 1]", "null", "null", "[0, 1]", "0"]);
        assert_eq!(host.copy_calls, [(10, 5), (11, 4), (7, 5)]);
    }

    /// The register of a lent argument still has what an earlier call had there.
    /// The copy that is left out would have freed it, so it is freed before the
    /// argument is shown to the runtime.
    #[test]
    fn what_lay_in_a_lent_arguments_register_is_freed_before_it_is_shown() {
        // `R7` is the call's `xs`, which nothing in the loop writes.
        for mode in [Mode::Promoted, Mode::Audited] {
            let (code, rows) = load(&loop_that_gives(element()), Rule::Loops, mode);
            let older = list_of(ints(&[7; 8]));
            // The runtime's quick way has the fourth turn's element, and the
            // fifth is an error.
            let mut frame = about_to_give(list_of(ints(&[1, 2, 3])));
            frame[7] = older.clone();
            let mut host = Recording {
                quick_returns: vec![(1, Some((9, Value::Int(100)))), (2, None)],
                ..Recording::default()
            };
            let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
            assert_eq!((stop, ctx.within), (Stop::Raised(1), 1), "{mode:?}");
            assert_eq!(frame[0].repr(), "106", "{mode:?}");
            // This test has the older list as well, so machine code counts
            // one holder less. The last one is the runtime's to take away.
            assert!(!host.clear_calls.contains(&7), "{:?}", host.clear_calls);
            let Value::List(older) = &older else {
                panic!("a list")
            };
            let held = cigscript::held::Held::strong_count(older);
            assert_eq!(held, 1, "{mode:?}: nobody else has it");
        }
    }

    /// The bytecode finished a call the body left, and an argument is still
    /// where the call had it. Machine code takes the register to hold what it
    /// left there itself, so the list is freed where the body is entered.
    #[test]
    fn what_a_call_left_in_its_registers_is_freed_where_the_body_is_entered() {
        // `total += f(4, i)`.
        let mut m = loop_that_gives(element());
        m.main.instrs[6] = Instr::asbx(Op::LOADINT, 7, 4);
        let (code, rows) = load(&m, Rule::Every, Mode::Promoted);
        assert!(rows[0].resumes.contains(&9), "{:?}", rows[0].resumes);
        let left = list_of(ints(&[1, 2, 3]));
        let mut frame = about_to_give(Value::Null);
        (frame[6], frame[7]) = (Value::Int(5), left.clone());
        let mut host = Recording {
            again_returns: vec![Stop::Raised(1)],
            ..Recording::default()
        };
        let (stop, ctx) = enter(&code, &rows, 9, &mut frame, 1_000, &mut host);
        // The next turn's call reads an element of a number.
        assert_eq!((stop, ctx.within), (Stop::Raised(1), 1));
        assert_eq!(frame[0].repr(), "5");
        assert!(!host.clear_calls.contains(&7), "{:?}", host.clear_calls);
        let Value::List(left) = &left else {
            panic!("a list")
        };
        assert_eq!(
            cigscript::held::Held::strong_count(left),
            1,
            "nobody else has it"
        );
    }

    /// A loop after the call keeps its variable in a register the function
    /// called had: nobody reads what that left there. The bytecode has nothing
    /// in it where the body is entered after a call it made, and machine code
    /// asks for nothing.
    #[test]
    fn what_a_call_leaves_in_a_register_is_not_looked_for_where_the_body_is_entered() {
        // `f(xs, i) { xs[i]; snuff 9 }`: its `R2` is the caller's `R9`.
        let work = vec![
            Instr::abc(Op::GETINDEX, 3, 0, 1),
            Instr::asbx(Op::LOADINT, 2, 9),
        ];
        let mut m = loop_that_gives(small(work, Vec::new()));
        m.main.instrs.truncate(11);
        // `for j in 0..3 { total += j }`, with `R9` for `j`.
        m.main.instrs.extend([
            Instr::asbx(Op::LOADINT, 6, 0),
            Instr::asbx(Op::LOADINT, 7, 3),
            Instr::asbx(Op::LOADINT, 8, 1),
            Instr::asbx(Op::FORPREP, 6, 3),
            steps(1, 1),
            Instr::abc(Op::ADD, 0, 0, 9),
            Instr::asbx(Op::FORLOOP, 6, -3),
            Instr::abc(Op::RET, 0, 0, 0),
        ]);
        for mode in [
            Mode::Promoted,
            Mode::Audited,
            Mode::Walked,
            Mode::WalkedAudited,
        ] {
            let (code, rows) = load(&m, Rule::Every, mode);
            assert!(rows[0].resumes.contains(&9), "{:?}", rows[0].resumes);
            assert_eq!(rows[0].calls.len(), 1);
            // The eighth turn's call has returned.
            let mut frame = at_the_loop(63, 7);
            frame.extend([list_of(ints(&[0; 10])), Value::Int(9)]);
            frame.resize(16, Value::Null);
            let mut host = Recording::default();
            let (stop, _) = enter(&code, &rows, 9, &mut frame, 1_000, &mut host);
            assert_eq!(stop, Stop::At(18), "{mode:?}");
            assert_eq!(frame[0].repr(), "93", "{mode:?}");
        }
    }

    /// `for i in 0..10 { total += f(xs, i) }` with `f` a value: the loop's
    /// registers as in [`sum_loop`], `f` in `R5` and `xs` in `R6`; `R7` for the
    /// function, its arguments after it, and what it gives. The module has
    /// `callees`, from function 1 on.
    fn loop_through_a_value(callees: Vec<Function>) -> Module {
        let mut main = function(
            10,
            0,
            vec![
                Instr::asbx(Op::LOADINT, 0, 0),
                Instr::asbx(Op::LOADINT, 1, 0),
                Instr::asbx(Op::LOADINT, 2, 10),
                Instr::asbx(Op::LOADINT, 3, 1),
                Instr::asbx(Op::FORPREP, 1, 7),
                steps(1, 1),
                Instr::abc(Op::MOV, 7, 5, 0),
                Instr::abc(Op::MOV, 8, 6, 0),
                Instr::abc(Op::MOV, 9, 4, 0),
                Instr::abc(Op::CALL, 7, 2, 0),
                Instr::abc(Op::ADD, 0, 0, 7),
                Instr::asbx(Op::FORLOOP, 1, -7),
                Instr::abc(Op::RET, 0, 0, 0),
            ],
        );
        main.children = callees;
        module(main)
    }

    /// A run that saw the call of [`loop_through_a_value`] go to `callees`.
    fn seen_there(callees: &[u32], more: bool) -> Profile {
        let callees = callees.to_vec();
        profile_of(0, vec![(9, Seen::Call { callees, more })])
    }

    /// The frame of [`loop_through_a_value`] at the loop's start, in its first
    /// turn.
    fn about_to_call(f: Value, xs: Value) -> Vec<Value> {
        let mut frame = at_the_loop(0, 0);
        frame.extend([f, xs]);
        frame.resize(20, Value::Null);
        frame
    }

    /// `pull f(xs, i) { snuff xs[i] * 100 }`.
    fn a_hundred_times() -> Function {
        let work = vec![
            Instr::abc(Op::GETINDEX, 2, 0, 1),
            Instr::abc(Op::MULK, 2, 2, 0),
        ];
        small(work, vec![Constant::Int(100)])
    }

    fn one_to_ten() -> Value {
        list_of(ints(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10]))
    }

    /// The functions a run saw are where the call was, each behind a question
    /// that is asked of the runtime once: the register keeps its value.
    #[test]
    fn a_function_that_a_run_saw_called_through_a_value_is_written_there() {
        let m = loop_through_a_value(vec![element(), a_hundred_times()]);
        let row = |func| cig_native::Placed {
            within: 0,
            pc: 9,
            func,
        };
        for mode in [Mode::Promoted, Mode::Audited] {
            let (code, rows) = load_from(&m, Rule::Loops, mode, Some(&seen_there(&[1, 2], false)));
            assert_eq!(rows[0].calls, [row(1), row(2)], "{mode:?}");
            for (func, total) in [(1, "55"), (2, "5500")] {
                let mut frame = about_to_call(closure(func), one_to_ten());
                let mut host = Recording::default();
                let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
                assert_eq!(stop, Stop::At(12), "{mode:?}");
                assert_eq!(frame[0].repr(), total, "{mode:?}");
                assert_eq!(ctx.steps_left, 980, "a step of each, ten times");
                assert!(host.copy_calls.is_empty(), "{:?}", host.copy_calls);
                // An audited body holds every answer it goes by to a new one:
                // the first question had this one from the runtime itself.
                let asked = match mode {
                    Mode::Audited => 9 + func as usize,
                    _ => 1,
                };
                assert_eq!(host.which_calls, vec![5; asked], "{mode:?}");
            }
        }
        // Nothing is, where the run saw more functions there than its record
        // holds, or one that takes something else, or with no run at all.
        let mut takes_one = element();
        takes_one.arity = 1;
        let other = loop_through_a_value(vec![takes_one]);
        let arch = Arch::host().expect("a machine with a loader");
        let calls_in = |m: &Module, seen: Option<&Profile>| {
            let made = bodies_from(m, Rule::Every, arch, Mode::Promoted, seen);
            let bodies = made.expect("bodies").bodies;
            bodies.iter().map(|body| body.calls.len()).sum::<usize>()
        };
        assert_eq!(calls_in(&m, Some(&seen_there(&[1, 2], false))), 2);
        assert_eq!(calls_in(&m, Some(&seen_there(&[1, 2], true))), 0);
        assert_eq!(calls_in(&m, None), 0);
        assert_eq!(calls_in(&other, Some(&seen_there(&[1], false))), 0);
    }

    /// Any other value is called as the bytecode calls it: with the function and
    /// its arguments where a call has them, and what it leaves there is what a
    /// call leaves.
    #[test]
    fn a_function_no_run_saw_is_called_as_it_was() {
        let m = loop_through_a_value(vec![element(), a_hundred_times()]);
        let seen = seen_there(&[1], false);
        let (code, rows) = load_from(&m, Rule::Loops, Mode::Promoted, Some(&seen));
        for other in [closure(2), Value::Int(7)] {
            let mut frame = about_to_call(other.clone(), one_to_ten());
            // The last two turns; each call gives 1000.
            frame[..5].clone_from_slice(&ints(&[45, 8, 10, 1, 8]));
            let mut host = Recording {
                run_returns: vec![Stop::At(10); 2],
                run_writes: vec![vec![(7, Value::Int(1000))]; 2],
                ..Recording::default()
            };
            let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
            assert_eq!((stop, ctx.within), (Stop::At(12), 0));
            assert_eq!(host.run_calls, [(9, 10); 2]);
            // The arguments that were left out are there, and so is the loop's
            // number, which only a machine register has by the second turn.
            assert!(host.copy_calls.is_empty(), "{:?}", host.copy_calls);
            for (at, turn) in ["8", "9"].into_iter().enumerate() {
                let given = [&*other.repr(), &one_to_ten().repr(), turn];
                assert_eq!(host.run_frames[at][7..10], given, "{turn}");
            }
            assert_eq!(frame[0].repr(), "2045");
        }
        // An error of it is the call's own, in the function the body is of.
        let mut frame = about_to_call(Value::Int(7), one_to_ten());
        let mut host = Recording {
            run_returns: vec![Stop::Raised(9)],
            ..Recording::default()
        };
        let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!((stop, ctx.within), (Stop::Raised(9), 0));
        assert_eq!(frame[8].repr(), one_to_ten().repr(), "it is there");
    }

    /// The answer stands for as long as the register keeps the value.
    #[test]
    fn a_register_that_is_written_is_asked_about_again() {
        // In turn 4 the loop takes another function: `if i == 4 { f = g }`, with
        // `g` in `R7`, below the call's registers.
        let mut m = loop_through_a_value(vec![element(), a_hundred_times()]);
        m.main.reg_count = 14;
        m.main.instrs.splice(
            4..,
            [
                Instr::asbx(Op::FORPREP, 1, 10),
                steps(1, 1),
                Instr::asbx(Op::LOADINT, 8, 4),
                Instr::abc(Op::NEJ, 4, 8, 1), // to the first `mov` of the call
                Instr::abc(Op::MOV, 5, 7, 0),
                Instr::abc(Op::MOV, 9, 5, 0),
                Instr::abc(Op::MOV, 10, 6, 0),
                Instr::abc(Op::MOV, 11, 4, 0),
                Instr::abc(Op::CALL, 9, 2, 0),
                Instr::abc(Op::ADD, 0, 0, 9),
                Instr::asbx(Op::FORLOOP, 1, -10),
                Instr::abc(Op::RET, 0, 0, 0),
            ],
        );
        let seen = Seen::Call {
            callees: vec![1, 2],
            more: false,
        };
        let seen = profile_of(0, vec![(12, seen)]);
        for mode in [Mode::Promoted, Mode::Audited] {
            let (code, rows) = load_from(&m, Rule::Loops, mode, Some(&seen));
            assert_eq!(rows[0].calls.len(), 2, "{mode:?}");
            let mut frame = about_to_call(closure(1), one_to_ten());
            frame[7] = closure(2);
            let mut host = Recording::default();
            let (stop, _) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
            assert_eq!(stop, Stop::At(15), "{mode:?}");
            // 1 to 4, and a hundred times 5 to 10.
            assert_eq!(frame[0].repr(), (10 + 4500).to_string(), "{mode:?}");
            if mode == Mode::Promoted {
                assert_eq!(host.which_calls, [5, 5], "once for each");
            }
        }
    }

    /// `pull f(xs, i) { snuff kept[i] + n }`, on two variables it captured.
    fn on_what_it_captured() -> Function {
        let work = vec![
            Instr::abc(Op::GETUP, 3, 0, 0),
            Instr::abc(Op::GETINDEX, 2, 3, 1),
            Instr::abc(Op::GETUP, 3, 1, 0),
            Instr::abc(Op::ADD, 2, 2, 3),
        ];
        let mut f = small(work, Vec::new());
        f.upvalues = [5, 6].map(captured_local).to_vec();
        f
    }

    /// A variable of the function around, in its register `index`.
    fn captured_local(index: u16) -> UpvalDesc {
        UpvalDesc {
            kind: UpvalKind::ParentLocal,
            index,
        }
    }

    /// What a closure captured is read in the closure that is called, where it
    /// lies. The runtime says where once for each closure.
    #[test]
    fn a_captured_variable_is_the_called_closures() {
        let m = loop_through_a_value(vec![on_what_it_captured(), on_what_it_captured()]);
        let seen = seen_there(&[1, 2], false);
        for mode in [Mode::Promoted, Mode::Audited] {
            let (code, rows) = load_from(&m, Rule::Loops, mode, Some(&seen));
            assert_eq!(rows[0].calls.len(), 2);
            let ones = list_of(ints(&[1; 10]));
            for (func, total) in [(1, "55"), (2, "30")] {
                let mut frame = about_to_call(closure(func), Value::Null);
                let mut host = Recording {
                    // Not the variables of the function the body is of.
                    captures: vec![Value::Null, Value::Null],
                    closed: BTreeMap::from([
                        (1, vec![one_to_ten(), Value::Int(0)]),
                        (2, vec![ones.clone(), Value::Int(2)]),
                    ]),
                    ..Recording::default()
                };
                let (stop, _) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
                assert_eq!(stop, Stop::At(12), "{mode:?}");
                assert_eq!(frame[0].repr(), total, "{mode:?}");
                assert!(host.captured_calls.is_empty(), "{:?}", host.captured_calls);
                if mode == Mode::Promoted {
                    assert_eq!(host.captured_in_calls, [(5, 0), (5, 1)], "{func}");
                }
            }
        }
    }

    /// A closure in place is lent as an argument is, and a frame of its
    /// function takes it from the register below its own: there it is where the
    /// bytecode goes on in the function, and where the interpreter runs an
    /// instruction of it.
    #[test]
    fn a_closure_in_place_is_in_its_register_for_a_frame_of_it() {
        let m = loop_through_a_value(vec![on_what_it_captured()]);
        let seen = seen_there(&[1], false);
        let (code, rows) = load_from(&m, Rule::Loops, Mode::Promoted, Some(&seen));
        let keeping = |kept: Value| Recording {
            closed: BTreeMap::from([(1, vec![kept, Value::Int(0)])]),
            ..Recording::default()
        };
        let there = [(7, 5), (9, 4)];

        // Three steps: the loop's, the function's, the loop's.
        let mut frame = about_to_call(closure(1), one_to_ten());
        let mut host = keeping(one_to_ten());
        let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 3, &mut host);
        assert_eq!((stop, ctx.within), (Stop::At(0), 1));
        assert_eq!(host.copy_calls, there, "the list is none of its business");
        assert_eq!((function_of(&frame[7]), &*frame[9].repr()), (Some(1), "1"));

        // The runtime's quick way has nothing for the fourth turn, and the
        // interpreter has: the turn goes on after it, and the fifth is ended in
        // there.
        let short = list_of(ints(&[1, 2, 3]));
        let mut frame = about_to_call(closure(1), Value::Null);
        let mut host = Recording {
            again_returns: vec![Stop::At(3), Stop::At(0)],
            again_writes: vec![(10, Value::Int(100))],
            ..keeping(short.clone())
        };
        let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!((stop, ctx.within), (Stop::At(0), 1));
        assert_eq!(host.again_calls, [2, 2]);
        assert_eq!(frame[0].repr(), "106", "what it gave went on");
        for (to, from) in there {
            let given = host.copy_calls.iter().filter(|given| **given == (to, from));
            assert_eq!(given.count(), 2, "R{to}, each time");
            assert!(host.clear_calls.contains(&to), "R{to}, after the first");
        }
        assert_eq!(function_of(&frame[7]), Some(1), "after the second it stays");

        // An error is raised in there. Its frame reads nothing it captured.
        let mut frame = about_to_call(closure(1), Value::Null);
        let mut host = Recording {
            quick_returns: vec![(2, None)],
            ..keeping(short)
        };
        let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!((stop, ctx.within), (Stop::Raised(2), 1));
        assert_eq!((host.quick_calls, host.within), (vec![2], vec![1]));
        assert_eq!(host.quick_frames[0][9], "3");
        assert_eq!(host.quick_frames[0][11], "[1, 2, 3]");
        assert!(host.copy_calls.is_empty(), "{:?}", host.copy_calls);
        assert_eq!(frame[7].repr(), "3", "what the call before gave");
    }

    /// A call through a value may have to be made after all, by whoever the
    /// register holds then: its function and every argument are there where the
    /// bytecode goes on in front of it, read by the functions in place or not.
    #[test]
    fn a_call_through_a_value_has_all_it_hands_over_where_the_body_stops_ahead() {
        // `f(xs, i) { snuff 1 }`, with an instruction of the interpreter's
        // between the copies and the call.
        let mut m = loop_through_a_value(vec![small(
            vec![Instr::asbx(Op::LOADINT, 2, 1)],
            Vec::new(),
        )]);
        m.main.instrs.splice(
            4..,
            [
                Instr::asbx(Op::FORPREP, 1, 8),
                steps(1, 1),
                Instr::abc(Op::MOV, 7, 5, 0),
                Instr::abc(Op::MOV, 8, 6, 0),
                Instr::asbx(Op::LOADINT, 9, 3),
                Instr::abc(Op::EXHALE, 0, 1, 0),
                Instr::abc(Op::CALL, 7, 2, 0),
                Instr::abc(Op::ADD, 0, 0, 7),
                Instr::asbx(Op::FORLOOP, 1, -8),
                Instr::abc(Op::RET, 0, 0, 0),
            ],
        );
        let callees = vec![1];
        let seen = profile_of(
            0,
            vec![(
                10,
                Seen::Call {
                    callees,
                    more: false,
                },
            )],
        );
        let (code, rows) = load_from(&m, Rule::Every, Mode::Promoted, Some(&seen));
        assert_eq!(rows[0].calls.len(), 1);
        let mut frame = about_to_call(closure(1), one_to_ten());
        let mut host = Recording {
            run_returns: vec![Stop::At(9)],
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(9));
        assert_eq!(function_of(&frame[7]), Some(1));
        assert_eq!(frame[8].repr(), one_to_ten().repr());
        assert_eq!(host.copy_calls, [(7, 5), (8, 6)]);
    }

    /// The interpreter puts another closure in the register in each turn: which
    /// function it is, and where its variables lie, is asked each time.
    #[test]
    fn a_register_the_interpreter_writes_is_asked_about_again() {
        // `f = names.map(names)`, and then `total += f(xs, i)`, where `f` reads
        // a variable it captured.
        let mut reads = small(vec![Instr::abc(Op::GETUP, 2, 0, 0)], Vec::new());
        reads.upvalues = vec![captured_local(6)];
        let mut m = loop_through_a_value(vec![reads]);
        m.main.constants = vec![Constant::Str("map".into())];
        m.main.lists = vec![vec![Operand::Reg(6), Operand::Reg(6)]];
        m.main.instrs.splice(
            4..,
            [
                Instr::asbx(Op::FORPREP, 1, 8),
                steps(1, 1),
                Instr::abc(Op::CALLM_L, 5, 0, 0),
                Instr::abc(Op::MOV, 7, 5, 0),
                Instr::abc(Op::MOV, 8, 6, 0),
                Instr::abc(Op::MOV, 9, 4, 0),
                Instr::abc(Op::CALL, 7, 2, 0),
                Instr::abc(Op::ADD, 0, 0, 7),
                Instr::asbx(Op::FORLOOP, 1, -8),
                Instr::abc(Op::RET, 0, 0, 0),
            ],
        );
        let callees = vec![1];
        let seen = profile_of(
            0,
            vec![(
                10,
                Seen::Call {
                    callees,
                    more: false,
                },
            )],
        );
        let (code, rows) = load_from(&m, Rule::Every, Mode::Promoted, Some(&seen));
        assert_eq!(rows[0].calls.len(), 1);
        let mut frame = about_to_call(Value::Null, one_to_ten());
        frame[2] = Value::Int(4);
        let mut host = Recording {
            closed: BTreeMap::from([(1, vec![Value::Int(7)])]),
            run_returns: vec![Stop::At(7); 4],
            run_writes: vec![vec![(5, closure(1))]; 4],
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!((stop, &*frame[0].repr()), (Stop::At(13), "28"));
        assert_eq!(host.which_calls, [5; 4], "in each turn");
        assert_eq!(host.captured_in_calls, [(5, 0); 4], "of each closure");
    }

    /// `pull f(xs, i) { n = xs; snuff 1 }`: a list over a captured variable is
    /// the runtime's to write, and its quick way knows the body's own closure
    /// alone. So the interpreter does it, in a frame of the function.
    #[test]
    fn what_a_closure_captured_is_the_interpreters_where_it_owns_memory() {
        let work = vec![
            Instr::abc(Op::SETUP, 0, 0, 0),
            Instr::asbx(Op::LOADINT, 2, 1),
        ];
        let mut keeps = small(work, Vec::new());
        keeps.upvalues = vec![captured_local(6)];
        let m = loop_through_a_value(vec![keeps]);
        let seen = seen_there(&[1], false);
        let (code, rows) = load_from(&m, Rule::Loops, Mode::Promoted, Some(&seen));
        let mut frame = about_to_call(closure(1), one_to_ten());
        let mut host = Recording {
            closed: BTreeMap::from([(1, vec![Value::Null])]),
            again_returns: vec![Stop::At(2); 10],
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!((stop, &*frame[0].repr()), (Stop::At(12), "10"));
        assert_eq!(host.again_calls, [1; 10]);
        assert_eq!(host.within, [1; 10], "in the call, each time");
        assert!(host.quick_calls.is_empty(), "{:?}", host.quick_calls);
    }

    /// `pull f(xs, i) { n = n + i; snuff n }`, with `n` captured.
    #[test]
    fn what_a_closure_in_place_writes_is_written_in_the_closure() {
        let work = vec![
            Instr::abc(Op::GETUP, 2, 0, 0),
            Instr::abc(Op::ADD, 2, 2, 1),
            Instr::abc(Op::SETUP, 0, 2, 0),
        ];
        let mut adds = small(work, Vec::new());
        adds.upvalues = vec![captured_local(5)];
        let m = loop_through_a_value(vec![adds]);
        let seen = seen_there(&[1], false);
        for mode in [Mode::Promoted, Mode::Audited] {
            let (code, rows) = load_from(&m, Rule::Loops, mode, Some(&seen));
            let mut frame = about_to_call(closure(1), Value::Null);
            let mut host = Recording {
                captures: vec![Value::Int(-1)],
                closed: BTreeMap::from([(1, vec![Value::Int(10)])]),
                ..Recording::default()
            };
            let (stop, _) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
            assert_eq!(stop, Stop::At(12), "{mode:?}");
            // 10, 11, 13, 16 and so on to 55.
            assert_eq!(frame[0].repr(), "265", "{mode:?}");
            assert_eq!(host.closed[&1][0].repr(), "55", "{mode:?}");
            assert_eq!(
                host.captures[0].repr(),
                "-1",
                "{mode:?}: not the body's own"
            );
            assert!(host.again_calls.is_empty() && host.captured_calls.is_empty());
            if mode == Mode::Promoted {
                assert_eq!(host.captured_in_calls, [(5, 0)], "it is asked for once");
            }
        }
    }

    /// A closure in place and the function the body is of may have captured one
    /// variable. What the closure writes there ends what the body knew by it; a
    /// variable of its own does not.
    #[test]
    fn a_variable_that_a_closure_in_place_shares_is_read_again() {
        // `total += f(xs, i); total += rows[k][1]`, where `f` counts a variable
        // it captured up and gives 0, and `k` is the body's own captured one.
        let work = vec![
            Instr::abc(Op::GETUP, 2, 0, 0),
            Instr::abc(Op::ADDK, 2, 2, 0),
            Instr::abc(Op::SETUP, 0, 2, 0),
            Instr::asbx(Op::LOADINT, 2, 0),
        ];
        // Eleven rows, `[0, 0]` to `[0, 10]`.
        let rows_of = || list_of((0..11).map(|n| list_of(ints(&[0, n]))).collect());
        for (index, total) in [(0, "55"), (1, "30")] {
            let mut counts = small(work.clone(), vec![Constant::Int(1)]);
            counts.upvalues = vec![UpvalDesc {
                kind: UpvalKind::ParentUpvalue,
                index,
            }];
            let mut m = loop_through_a_value(vec![counts]);
            m.main.upvalues = vec![captured_local(0), captured_local(1)];
            m.main.instrs.splice(
                4..,
                [
                    Instr::asbx(Op::FORPREP, 1, 10),
                    steps(1, 1),
                    Instr::abc(Op::MOV, 7, 5, 0),
                    Instr::abc(Op::MOV, 8, 6, 0),
                    Instr::abc(Op::MOV, 9, 4, 0),
                    Instr::abc(Op::CALL, 7, 2, 0),
                    Instr::abc(Op::GETUP, 8, 0, 0),
                    Instr::abc(Op::GETINDEX, 8, 6, 8),
                    Instr::abc(Op::GETINDEX, 8, 8, 3),
                    Instr::abc(Op::ADD, 0, 0, 8),
                    Instr::asbx(Op::FORLOOP, 1, -10),
                    Instr::abc(Op::RET, 0, 0, 0),
                ],
            );
            let seen = seen_there(&[1], false);
            // An audited body stops with a defect at a view that is not what
            // the runtime finds there.
            for mode in [Mode::Promoted, Mode::Audited] {
                let (code, rows) = load_from(&m, Rule::Loops, mode, Some(&seen));
                assert_eq!(rows[0].calls.len(), 1);
                // `k` is 3 where the closure counts another variable.
                let k = if index == 0 { 0 } else { 3 };
                let mut host = Recording {
                    captures: vec![Value::Int(k)],
                    closed: BTreeMap::from([(1, vec![Value::Int(0)])]),
                    shares: index == 0,
                    ..Recording::default()
                };
                let mut frame = about_to_call(closure(1), rows_of());
                let (stop, _) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
                assert_eq!(stop, Stop::At(15), "{index} {mode:?}");
                assert_eq!(frame[0].repr(), total, "{index} {mode:?}");
                assert!(host.again_calls.is_empty() && host.quick_calls.is_empty());
            }
        }
    }

    /// Two values printed, then a number loaded, then a return.
    /// Printing is the interpreter's alone: the runtime does not run it
    /// where the frame stands.
    fn two_prints() -> Module {
        module(function(
            3,
            0,
            vec![
                Instr::abc(Op::EXHALE, 0, 1, 0),
                Instr::abc(Op::EXHALE, 1, 1, 0),
                Instr::asbx(Op::LOADINT, 2, 7),
                Instr::abc(Op::RET, 2, 0, 0),
            ],
        ))
    }

    fn ints(values: &[i64]) -> Vec<Value> {
        values.iter().map(|v| Value::Int(*v)).collect()
    }

    /// The frame of `sum_loop` as the interpreter leaves it at the
    /// loop's start, turn `i` with `total` so far.
    fn at_the_loop(total: i64, i: i64) -> Vec<Value> {
        ints(&[total, i, 10, 1, i])
    }

    #[test]
    fn a_loop_runs_to_its_end_in_machine_code_and_the_frame_has_what_is_read_after() {
        for mode in [
            Mode::Promoted,
            Mode::Audited,
            Mode::Frame,
            Mode::Checked,
            Mode::Walked,
            Mode::WalkedAudited,
        ] {
            let (code, rows) = load(&sum_loop(), Rule::Loops, mode);
            let mut frame = at_the_loop(0, 0);
            let mut host = Recording::default();
            let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
            // The bytecode goes on at the return, with ten turns' steps
            // spent and nothing asked of the runtime.
            assert_eq!(stop, Stop::At(8), "{mode:?}");
            assert_eq!(ctx.steps_left, 990, "{mode:?}");
            assert!(host.run_calls.is_empty() && host.again_calls.is_empty());
            assert!(
                matches!(frame[0], Value::Int(45)),
                "{mode:?}: {}",
                frame[0].repr()
            );
            // Nobody reads the loop's variable after it: a body that holds
            // it in a machine register does not store it.
            let last = match mode {
                Mode::Frame | Mode::Checked => "9",
                _ => "0",
            };
            assert_eq!(frame[4].repr(), last, "{mode:?}");
        }
    }

    #[test]
    fn a_loop_entered_part_way_goes_on_from_the_frame_it_is_given() {
        let (code, rows) = load(&sum_loop(), Rule::Loops, Mode::Promoted);
        // Turn 7, with 0 + 1 + ... + 6 so far.
        let mut frame = at_the_loop(21, 7);
        let mut host = Recording::default();
        let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(8));
        assert_eq!(ctx.steps_left, 997);
        assert!(matches!(frame[0], Value::Int(45)), "{}", frame[0].repr());
    }

    #[test]
    fn the_step_budget_stops_a_loop_at_the_steps_instruction_that_spends_it() {
        let (code, rows) = load(&sum_loop(), Rule::Loops, Mode::Promoted);
        let mut frame = at_the_loop(0, 0);
        let mut host = Recording::default();
        // Three steps: three turns run, and the fourth's `steps` is the
        // interpreter's to raise at, with the frame as that turn finds
        // it and the budget untouched by the instruction that stopped.
        let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 3, &mut host);
        assert_eq!(stop, Stop::At(5));
        assert_eq!(ctx.steps_left, 0);
        assert!(matches!(frame[0], Value::Int(3)), "{}", frame[0].repr());
        assert!(matches!(frame[4], Value::Int(3)), "{}", frame[4].repr());
        assert!(matches!(frame[1], Value::Int(3)), "{}", frame[1].repr());
        assert!(host.run_calls.is_empty() && host.again_calls.is_empty());
    }

    #[test]
    fn an_overflow_is_the_interpreters_and_the_loop_goes_on_after_it() {
        let (code, rows) = load(&sum_loop(), Rule::Loops, Mode::Promoted);
        // `total + 9` overflows on the last turn.
        let mut frame = at_the_loop(i64::MAX - 3, 9);
        let mut host = Recording {
            // The interpreter ran the add (it would raise; here it is
            // scripted to go on) and stands at the `forloop`.
            again_returns: vec![Stop::At(7)],
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!(host.again_calls, vec![6], "the add, and only it");
        assert_eq!(stop, Stop::At(8));
        // The frame was whole when the runtime was called: the total
        // as it stood, not a wrapped sum.
        assert!(
            matches!(frame[0], Value::Int(v) if v == i64::MAX - 3),
            "{}",
            frame[0].repr()
        );
    }

    #[test]
    fn two_numbers_are_added_inline_and_anything_else_goes_through_again() {
        let (code, rows) = load(&add_args(), Rule::Every, Mode::Promoted);
        // Two ints.
        let mut frame = vec![Value::Int(2), Value::Int(3), Value::Null];
        let mut host = Recording::default();
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!(stop, Stop::At(1), "the return is the bytecode's");
        assert!(matches!(frame[2], Value::Int(5)), "{}", frame[2].repr());
        assert!(host.again_calls.is_empty());
        // An int and a float, as two floats.
        let mut frame = vec![Value::Int(2), Value::float(0.5), Value::Null];
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!(stop, Stop::At(1));
        assert!(
            matches!(frame[2], Value::Float(v) if v.get() == 2.5),
            "{}",
            frame[2].repr()
        );
        assert!(host.again_calls.is_empty());
        // A string: the interpreter's, and the body goes on where it
        // says the bytecode does.
        let mut frame = vec![Value::Str("a".into()), Value::Int(3), Value::Null];
        host.again_returns = vec![Stop::At(1)];
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!(stop, Stop::At(1));
        assert_eq!(host.again_calls, vec![0]);
        assert!(
            matches!(frame[2], Value::Null),
            "nothing was written inline"
        );
        // A register that holds a string is not written over by
        // machine code: the runtime frees what it held (`clear`), and
        // then the sum is stored.
        let mut frame = vec![Value::Int(2), Value::Int(3), Value::Str("held".into())];
        host.again_calls.clear();
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!(stop, Stop::At(1));
        assert!(host.again_calls.is_empty());
        assert_eq!(host.clear_calls, vec![2]);
        assert!(matches!(frame[2], Value::Int(5)), "{}", frame[2].repr());
        // Where the runtime cannot (the register carries a cell), the
        // interpreter runs the instruction, and nothing was written.
        let mut frame = vec![Value::Int(2), Value::Int(3), Value::Str("held".into())];
        host.refuses = true;
        host.again_returns = vec![Stop::At(1)];
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!(stop, Stop::At(1));
        assert_eq!(host.again_calls, vec![0]);
        assert!(matches!(&frame[2], Value::Str(s) if &**s == "held"));
        // And a string among the operands is the interpreter's before
        // anything is cleared: it must find the register as it was.
        let mut frame = vec![
            Value::Str("a".into()),
            Value::Int(3),
            Value::Str("held".into()),
        ];
        host.refuses = false;
        host.clear_calls.clear();
        host.again_calls.clear();
        host.again_returns = vec![Stop::At(1)];
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!(stop, Stop::At(1));
        assert_eq!(host.again_calls, vec![0]);
        assert!(host.clear_calls.is_empty());
        assert!(matches!(&frame[2], Value::Str(s) if &**s == "held"));
    }

    #[test]
    fn a_stop_at_the_instructions_own_pc_hands_the_frame_back() {
        // The runtime ran nothing (it has given the body up): the body
        // returns the stop as it is.
        let (code, rows) = load(&add_args(), Rule::Every, Mode::Promoted);
        let mut frame = vec![Value::Str("a".into()), Value::Int(3), Value::Null];
        let mut host = Recording {
            again_returns: vec![Stop::At(0)],
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!(stop, Stop::At(0));
        // And an error a helper raised is returned as it is too.
        host.again_returns = vec![Stop::Raised(0)];
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!(stop, Stop::Raised(0));
    }

    #[test]
    fn instructions_with_no_inline_form_are_one_run_of_the_interpreter() {
        let (code, rows) = load(&two_prints(), Rule::Every, Mode::Promoted);
        let mut frame = vec![Value::Null, Value::Null, Value::Null];
        let mut host = Recording {
            // The interpreter printed both and stands after them.
            run_returns: vec![Stop::At(2)],
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!(host.run_calls, vec![(0, 2)], "both, in one call");
        // Then the load runs inline, and the return is the bytecode's.
        assert_eq!(stop, Stop::At(3));
        assert!(matches!(frame[2], Value::Int(7)), "{}", frame[2].repr());
        // A stop the body does not expect (an error, a call) is
        // returned as it is, with nothing run after it.
        let mut frame = vec![Value::Null, Value::Null, Value::Null];
        host.run_calls.clear();
        host.run_returns = vec![Stop::Raised(1)];
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!(stop, Stop::Raised(1));
        assert!(matches!(frame[2], Value::Null));
    }

    /// `fn(a, b) { return a / b }`.
    fn div_args() -> Module {
        module(function(
            3,
            2,
            vec![Instr::abc(Op::DIV, 2, 0, 1), Instr::abc(Op::RET, 2, 0, 0)],
        ))
    }

    /// The frame of `work_and_call` at the loop's start, turn `i` with
    /// `total` so far.
    fn working(total: i64, i: i64) -> Vec<Value> {
        let mut frame = ints(&[total, i, 3, 1, i]);
        frame.extend([Value::Null, Value::Null]);
        frame
    }

    #[test]
    fn a_call_in_a_native_loop_is_one_run_of_the_interpreter_a_turn() {
        let (code, rows) = load(&work_and_call(), Rule::Loops, Mode::Promoted);
        let mut frame = working(0, 0);
        let mut host = Recording {
            // The runtime made the list, carried the call to its return
            // and stands after it, three turns running.
            run_returns: vec![Stop::At(28); 3],
            ..Recording::default()
        };
        let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!(
            host.run_calls,
            vec![(26, 28); 3],
            "the list and the call, in one run a turn"
        );
        assert!(host.again_calls.is_empty());
        assert_eq!(stop, Stop::At(29), "the return is the bytecode's");
        assert_eq!(ctx.steps_left, 997);
        // Twenty adds of 0, of 1 and of 2.
        assert!(matches!(frame[0], Value::Int(60)), "{}", frame[0].repr());
        // The runtime could not carry the call and stands at it: the
        // body returns that stop, with the frame whole (the turn's
        // adds are in it), and the VM's own loop makes the call.
        let mut frame = working(5, 2);
        host.run_calls.clear();
        host.run_returns = vec![Stop::At(27)];
        let (stop, _) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(27));
        assert_eq!(host.run_calls, vec![(26, 28)]);
        assert!(matches!(frame[0], Value::Int(45)), "{}", frame[0].repr());
        // An error the callee raised and nobody under the body caught
        // is returned as it is.
        let mut frame = working(0, 0);
        host.run_returns = vec![Stop::Raised(27)];
        let (stop, _) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::Raised(27));
    }

    /// The frame of `work_and_callf` at the loop's start, turn `i` with
    /// `total` so far, and `r5` where the result goes.
    fn calling(total: i64, i: i64, r5: Value) -> Vec<Value> {
        let mut frame = ints(&[total, i, 3, 1, i]);
        frame.extend([r5, Value::Null]);
        frame
    }

    #[test]
    fn a_call_of_a_function_nobody_opened_is_carried_by_the_runtime_or_left_at() {
        let (code, rows) = load(&work_and_callf(), Rule::Loops, Mode::Promoted);
        // What nobody reads before the `callf` writes it: a string, as
        // an earlier statement left it.
        let mut frame = calling(0, 0, Value::Str("old".into()));
        let mut host = Recording {
            // The callee's row is shut: the runtime carried the call to its
            // return three turns running, and the callee answered 100, 200 and
            // 300.
            run_returns: vec![Stop::At(28); 3],
            run_writes: vec![
                vec![(5, Value::Int(100))],
                vec![(5, Value::Int(200))],
                vec![(5, Value::Int(300))],
            ],
            ..Recording::default()
        };
        let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!(
            host.run_calls,
            vec![(27, 28); 3],
            "the `callf` alone, one run a turn"
        );
        assert!(host.again_calls.is_empty() && host.clear_calls.is_empty());
        assert_eq!(stop, Stop::At(30), "the return is the bytecode's");
        assert_eq!(ctx.steps_left, 997);
        // Twenty adds of 0, of 1 and of 2, and the three results.
        assert!(matches!(frame[0], Value::Int(660)), "{}", frame[0].repr());
        // When the callee runs, what machine code held is in the frame:
        // the total so far below the result's register, and the
        // argument above it. The result's register is what it was: the
        // body neither reads it nor frees it, and the VM writes over it.
        let saw = |turn: usize, reg: usize| host.run_frames[turn][reg].as_str();
        assert_eq!((saw(0, 0), saw(0, 6)), ("0", "0"));
        assert_eq!((saw(1, 0), saw(1, 6)), ("120", "1"));
        assert_eq!((saw(2, 0), saw(2, 6)), ("360", "2"));
        assert_eq!(saw(0, 5), Value::Str("old".into()).repr());
        assert_eq!((saw(1, 5), saw(2, 5)), ("100", "200"));
        // No room on the stack for the callee's frame: the runtime
        // stands at the `callf` with nothing run. The body returns that
        // stop with the frame whole (the turn's adds and the argument
        // are in it), and the VM's own loop makes the call.
        let mut frame = calling(5, 1, Value::Null);
        host.run_calls.clear();
        host.run_writes.clear();
        host.run_returns = vec![Stop::At(27)];
        let (stop, _) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(27));
        assert_eq!(host.run_calls, vec![(27, 28)]);
        assert!(matches!(frame[0], Value::Int(25)), "{}", frame[0].repr());
        assert!(matches!(frame[6], Value::Int(1)), "{}", frame[6].repr());
        // The VM made the call and the rest of the turn, and is at the loop's
        // start again: the body is entered there for the last one.
        let mut frame = calling(1_025, 2, Value::Int(1_000));
        frame[6] = Value::Str("the callee's".into());
        host.run_calls.clear();
        host.run_returns = vec![Stop::At(28)];
        host.run_writes = vec![vec![(5, Value::Int(7))]];
        let (stop, _) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(30));
        assert_eq!(host.run_calls, vec![(27, 28)]);
        assert!(matches!(frame[0], Value::Int(1_072)), "{}", frame[0].repr());
        host.run_writes.clear();
        // An error the callee raised and nobody under the body caught
        // is returned as it is.
        let mut frame = calling(0, 0, Value::Null);
        host.run_returns = vec![Stop::Raised(27)];
        let (stop, _) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::Raised(27));
    }

    #[test]
    fn the_checked_build_leaves_a_callf_to_the_vm_and_the_others_carry_it() {
        let (code, rows) = load(&work_and_callf(), Rule::Every, Mode::Checked);
        assert!(rows[0].resumes.contains(&28), "{:?}", rows[0].resumes);
        let mut frame = calling(0, 1, Value::Null);
        let mut host = Recording::default();
        let (stop, _) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert!(host.run_calls.is_empty(), "nothing is asked of the runtime");
        assert_eq!(stop, Stop::At(27), "the body is left at the `callf`");
        assert!(
            matches!(frame[6], Value::Int(1)),
            "the argument is in the frame"
        );
        for mode in [
            Mode::Promoted,
            Mode::Frame,
            Mode::Walked,
            Mode::WalkedAudited,
        ] {
            let (code, rows) = load(&work_and_callf(), Rule::Every, mode);
            let mut frame = calling(0, 1, Value::Null);
            let mut host = Recording {
                run_returns: vec![Stop::At(27)],
                ..Recording::default()
            };
            let (stop, _) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
            assert_eq!(host.run_calls, vec![(27, 28)], "{mode:?}");
            assert_eq!(stop, Stop::At(27), "{mode:?}");
        }
    }

    /// What a run of `work_and_callf` saw: both operands of the add of
    /// the result as ints, and the `callf`'s callee, the module's
    /// function 1.
    fn callf_seen(result_at: u32) -> Profile {
        profile_of(
            0,
            vec![
                (
                    result_at - 1,
                    Seen::Call {
                        callees: vec![1],
                        more: false,
                    },
                ),
                (result_at, operands(TagSet::INT, TagSet::INT)),
            ],
        )
    }

    #[test]
    fn a_profile_that_saw_a_callfs_callee_holds_the_result_on_what_its_reader_saw() {
        use cig_native::value;
        let m = work_and_callf();
        let seen = callf_seen(28);
        // The record at the `callf` names its callee and is of no
        // register: the result (R5), which the add after it read as an
        // int, is held on that. (A `call`'s record keeps the web of the
        // callee it read from being held; a `callf` reads none.)
        let held: Vec<(u32, u32, u8)> = cig_codegen::held_guesses(&m, &seen)
            .into_iter()
            .map(|g| (g.func, g.reg, g.tag))
            .collect();
        assert_eq!(held, vec![(0, 5, value::INT)]);
        // The call's record alone gives nothing a guess: the bytes are
        // the ones made with no profile.
        let arch = Arch::host().expect("a machine with a loader");
        let alone = profile_of(
            0,
            vec![(
                27,
                Seen::Call {
                    callees: vec![1],
                    more: false,
                },
            )],
        );
        let plain = bodies_from(&m, Rule::Loops, arch, Mode::Promoted, None).expect("bodies");
        let with =
            bodies_from(&m, Rule::Loops, arch, Mode::Promoted, Some(&alone)).expect("bodies");
        assert_eq!(with.code, plain.code);

        let (code, rows) = load_from(&m, Rule::Loops, Mode::Promoted, Some(&seen));
        assert_eq!(rows[0].resumes, vec![5]);
        let mut frame = calling(0, 0, Value::Null);
        let mut host = Recording {
            run_returns: vec![Stop::At(28); 3],
            run_writes: vec![
                vec![(5, Value::Int(100))],
                vec![(5, Value::Int(200))],
                vec![(5, Value::Int(300))],
            ],
            ..Recording::default()
        };
        // The callee answers ints: the result is read back from the
        // frame after each run, its tag compared, and added.
        let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(30));
        assert_eq!(host.run_calls, vec![(27, 28); 3]);
        assert!(ctx.flags & Context::LEFT_ON_A_GUESS == 0);
        assert!(matches!(frame[0], Value::Int(660)), "{}", frame[0].repr());
        // The total is in the frame when the callee runs, and so is
        // the argument.
        assert_eq!(host.run_frames[1][0], "120");
        assert_eq!(host.run_frames[1][6], "1");
        // The callee answers a string: the guess's leave, at the pc
        // after the `callf` with nothing run there, the total written
        // back and the result as the callee left it.
        let mut frame = calling(7, 1, Value::Null);
        host.run_calls.clear();
        host.run_returns = vec![Stop::At(28)];
        host.run_writes = vec![vec![(5, Value::Str("text".into()))]];
        let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(28));
        assert!(ctx.flags & Context::LEFT_ON_A_GUESS != 0);
        assert!(matches!(frame[0], Value::Int(27)), "{}", frame[0].repr());
        assert!(matches!(&frame[5], Value::Str(s) if &**s == "text"));
    }

    #[test]
    fn a_value_in_a_callfs_result_register_that_nobody_reads_is_not_stored_for_it() {
        // `R5 = i - step` just before the `callf` that writes R5: an
        // int machine code holds, read by nobody.
        let m = work_and_callf_after(vec![Instr::abc(Op::SUB, 5, 4, 3)]);
        let run = |profile: Option<&Profile>| {
            let (code, rows) = load_from(&m, Rule::Loops, Mode::Promoted, profile);
            let mut frame = calling(0, 0, Value::Str("old".into()));
            let mut host = Recording {
                run_returns: vec![Stop::At(29); 3],
                run_writes: vec![
                    vec![(5, Value::Int(100))],
                    vec![(5, Value::Int(200))],
                    vec![(5, Value::Int(300))],
                ],
                ..Recording::default()
            };
            let (stop, _) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
            assert_eq!(stop, Stop::At(31));
            assert_eq!(host.run_calls, vec![(28, 29); 3]);
            assert!(matches!(frame[0], Value::Int(660)), "{}", frame[0].repr());
            let found: Vec<String> = host.run_frames.iter().map(|f| f[5].clone()).collect();
            let args: Vec<String> = host.run_frames.iter().map(|f| f[6].clone()).collect();
            assert_eq!(args, ["0", "1", "2"], "the argument is in the frame");
            found
        };
        // A body stores only what is read again, and a `callf` does not
        // read the register it writes: the difference never reaches the
        // frame. Its place holds null in the first turn (the string
        // found there was freed where the body took the frame: nobody
        // reads it, and the body holds the register as a number), and
        // then the result of the turn before. (A `call` reads its callee
        // there, so nothing else could be in it.) A guess changes
        // nothing about it.
        assert_eq!(run(None), ["null", "100", "200"]);
        assert_eq!(run(Some(&callf_seen(29))), ["null", "100", "200"]);
    }

    #[test]
    fn the_checked_build_leaves_every_call_to_the_vm() {
        // So the tests' two builds of a script make its calls both
        // ways: carried under the body, and by the VM's own loop.
        let (code, rows) = load(&work_and_call(), Rule::Every, Mode::Checked);
        assert!(rows[0].resumes.contains(&28), "{:?}", rows[0].resumes);
        let mut frame = working(0, 1);
        let mut host = Recording {
            // The interpreter printed and stands at the call.
            run_returns: vec![Stop::At(27)],
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!(host.run_calls, vec![(26, 27)], "the print alone");
        assert_eq!(stop, Stop::At(27), "the body is left at the call");
        // The same function with its registers held carries the call.
        let (code, rows) = load(&work_and_call(), Rule::Every, Mode::Promoted);
        let mut frame = working(0, 1);
        let mut host = Recording {
            run_returns: vec![Stop::At(27)],
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!(host.run_calls, vec![(26, 28)], "the print and the call");
        assert_eq!(stop, Stop::At(27));
    }

    #[test]
    fn an_int_divided_by_an_int_is_an_int_when_it_divides_and_a_float_when_not() {
        for mode in [Mode::Promoted, Mode::Frame, Mode::Checked] {
            let (code, rows) = load(&div_args(), Rule::Every, mode);
            let mut host = Recording::default();
            let pairs = [
                (6, 3),
                (7, 2),
                (-7, 2),
                (0, 5),
                (6, -3),
                (1, 3),
                (i64::MIN, 2),
                (i64::MIN, 3),
                (i64::MAX, -1),
                (i64::MAX, i64::MAX),
                (-1, i64::MIN),
            ];
            for (a, b) in pairs {
                let mut frame = vec![Value::Int(a), Value::Int(b), Value::Null];
                let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
                assert_eq!(stop, Stop::At(1), "{mode:?}: {a} / {b}");
                // The interpreter's rule: what divides exactly is an
                // int, anything else the two as floats.
                match a % b == 0 {
                    true => assert!(
                        matches!(frame[2], Value::Int(q) if q == a / b),
                        "{mode:?}: {a} / {b} = {}",
                        frame[2].repr()
                    ),
                    false => assert!(
                        matches!(frame[2], Value::Float(q) if q.get().to_bits() == (a as f64 / b as f64).to_bits()),
                        "{mode:?}: {a} / {b} = {}",
                        frame[2].repr()
                    ),
                }
            }
            assert!(host.again_calls.is_empty(), "{mode:?}");
            // By zero, and the least int by -1 (the one quotient that
            // does not fit): the interpreter's errors, with nothing
            // written.
            for (a, b) in [(1, 0), (0, 0), (i64::MIN, -1)] {
                let mut frame = vec![Value::Int(a), Value::Int(b), Value::Null];
                host.again_calls.clear();
                host.again_returns = vec![Stop::Raised(0)];
                let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
                assert_eq!(stop, Stop::Raised(0), "{mode:?}: {a} / {b}");
                assert_eq!(host.again_calls, vec![0], "{mode:?}: {a} / {b}");
                assert!(matches!(frame[2], Value::Null), "{mode:?}: {a} / {b}");
            }
            // An int by a float and a float by an int are floats, and
            // a float by zero is the interpreter's.
            let mut frame = vec![Value::Int(7), Value::float(2.0), Value::Null];
            let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            assert_eq!(stop, Stop::At(1));
            assert!(matches!(frame[2], Value::Float(q) if q.get() == 3.5));
            let mut frame = vec![Value::float(7.0), Value::Int(0), Value::Null];
            host.again_calls.clear();
            host.again_returns = vec![Stop::Raised(0)];
            let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            assert_eq!(stop, Stop::Raised(0));
            assert_eq!(host.again_calls, vec![0]);
        }
    }

    /// `fn(a) { b = a; return b }`.
    fn move_arg() -> Module {
        module(function(
            2,
            1,
            vec![Instr::abc(Op::MOV, 1, 0, 0), Instr::abc(Op::RET, 1, 0, 0)],
        ))
    }

    /// The frame of `count_true` at the loop's start: `items` is what
    /// `iterprep` made, `at` the count of those taken, `c` the count so
    /// far.
    fn counting(items: Value, at: i64, c: i64) -> Vec<Value> {
        vec![
            Value::Null,
            Value::Int(c),
            Value::Null,
            items,
            Value::Int(at),
            Value::Null,
            Value::Int(1),
        ]
    }

    #[test]
    fn a_loops_items_are_read_where_they_lie() {
        for mode in [
            Mode::Promoted,
            Mode::Frame,
            Mode::Checked,
            Mode::Walked,
            Mode::WalkedAudited,
        ] {
            let (code, rows) = load(&count_true(), Rule::Loops, mode);
            let items = list_of(vec![
                Value::bool(true),
                Value::bool(false),
                Value::Int(7),
                Value::Null,
                Value::float(0.5),
            ]);
            let mut frame = counting(items, 0, 0);
            let mut host = Recording::default();
            let (stop, ctx) = enter(&code, &rows, 4, &mut frame, 1_000, &mut host);
            assert_eq!(stop, Stop::At(9), "{mode:?}: the loop ran out of items");
            assert!(host.list_calls.is_empty(), "{mode:?}: it looks itself");
            assert!(host.again_calls.is_empty() && host.run_calls.is_empty());
            // True, 7 and 0.5 are truthy.
            assert!(
                matches!(frame[1], Value::Int(3)),
                "{mode:?}: {}",
                frame[1].repr()
            );
            // The walk's place is not read once the loop has run out of
            // items: a body that holds it does not store it.
            let place = match mode {
                Mode::Promoted | Mode::Walked | Mode::WalkedAudited => "0",
                _ => "5",
            };
            assert_eq!(frame[4].repr(), place, "{mode:?}");
            // Nor is the last item, which a body made from a picture never had there.
            if !matches!(mode, Mode::Walked | Mode::WalkedAudited) {
                assert_eq!(frame[5].repr(), "0.5", "{mode:?}: the last item");
            }
            assert_eq!(ctx.steps_left, 995, "{mode:?}: a step a turn");
        }
    }

    #[test]
    fn an_item_that_owns_memory_is_shared_and_a_window_that_is_no_list_the_interpreters() {
        let (code, rows) = load(&count_true(), Rule::Loops, Mode::Promoted);
        // A list among the items: it is shared, and the item's register is
        // one more that has it. The loop goes on to the `testn` of it, which is
        // the interpreter's (scripted to leave the loop).
        let one = list_of(ints(&[5]));
        let items = list_of(vec![Value::bool(true), one.clone()]);
        let mut frame = counting(items, 0, 0);
        let mut host = Recording {
            again_returns: vec![Stop::At(9)],
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 4, &mut frame, 1_000, &mut host);
        assert_eq!(host.again_calls, vec![6], "the `testn`, at the list");
        assert_eq!(stop, Stop::At(9));
        assert!(matches!(frame[1], Value::Int(1)), "{}", frame[1].repr());
        assert_eq!(frame[5].repr(), "[5]");
        assert_eq!(holders(&one), 3, "this test, the items and the register");
        assert!(
            matches!(frame[4], Value::Int(2)),
            "the count was the frame's when the interpreter was asked: {}",
            frame[4].repr()
        );
        // A count below zero is no item: the loop is over, with nothing
        // written.
        let mut frame = counting(list_of(vec![Value::bool(true)]), -1, 0);
        let mut host = Recording::default();
        let (stop, _) = enter(&code, &rows, 4, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(9));
        assert!(matches!(frame[1], Value::Int(0)) && matches!(frame[5], Value::Null));
        // No list where `iterprep` left one: the interpreter's error.
        let mut frame = counting(Value::Int(3), 0, 0);
        let mut host = Recording {
            again_returns: vec![Stop::Raised(4)],
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 4, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::Raised(4));
        assert_eq!(host.again_calls, vec![4]);
        // The item's register holds a string from a turn the
        // interpreter ran: the runtime frees it before the next item is
        // stored there.
        let mut frame = counting(list_of(vec![Value::Int(2)]), 0, 0);
        frame[5] = Value::Str("old".into());
        let mut host = Recording::default();
        let (stop, _) = enter(&code, &rows, 4, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(9));
        assert_eq!(host.clear_calls, vec![5]);
        assert!(matches!(frame[5], Value::Int(2)), "{}", frame[5].repr());
    }

    /// A list has room for four when the first value came. What there is no room
    /// for is the runtime's to add: it moves the list.
    #[test]
    fn a_push_is_machine_codes_where_the_list_has_room() {
        let (code, rows) = load(&push_all(), Rule::Loops, Mode::Promoted);
        let xs = list_of(vec![]);
        let mut frame = vec![
            xs.clone(),
            Value::Int(0),
            Value::Int(4),
            Value::Int(1),
            Value::Int(0),
            Value::Null,
            Value::Null,
        ];
        let mut host = Recording::default();
        let (stop, _) = enter(&code, &rows, 4, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(9));
        assert_eq!(elements(&xs), ["0", "1", "2", "3"]);
        // The list is added to where it is: nobody reads the call's
        // register, and nothing puts it there. The value, an int, is put
        // in the call's other register by machine code.
        assert!(host.copy_calls.is_empty(), "{:?}", host.copy_calls);
        assert_eq!(host.push_calls, vec![(0, 6, PUSH_NOWHERE)], "the first");
        assert!(host.again_calls.is_empty() && host.run_calls.is_empty());
        assert!(matches!(&frame[5], Value::Null), "{}", frame[5].repr());
        // Where the runtime cannot (a register carries a cell, the list
        // is being walked), the interpreter runs each instruction.
        let xs = list_of(vec![]);
        let mut frame = vec![
            xs.clone(),
            Value::Int(0),
            Value::Int(2),
            Value::Int(1),
            Value::Int(0),
            Value::Null,
            Value::Null,
        ];
        let mut host = Recording {
            refuses: true,
            again_returns: vec![Stop::At(8); 2],
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 4, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(9));
        assert_eq!(host.again_calls, vec![7, 7]);
        assert!(
            elements(&xs).is_empty(),
            "the scripted interpreter does nothing"
        );
    }

    /// [`push_all`]'s loop with `load`, which puts what is pushed into the
    /// call's second register `R6`: from `R7`, a list in `R8`, or constant 1.
    fn push_what(load: Instr) -> Module {
        let mut m = push_all();
        m.main.reg_count = 9;
        m.main.instrs[6] = load;
        m.main.constants.push(Constant::Str("text".into()));
        m
    }

    /// The frame of [`push_what`] at the loop's start, with `turns` to go.
    fn about_to_push(xs: &Value, turns: i64) -> Vec<Value> {
        let mut frame = vec![xs.clone()];
        frame.extend(ints(&[0, turns, 1, 0]));
        frame.extend([Value::Null, Value::Null, Value::str("held")]);
        frame.push(list_of(["a", "b", "c"].map(Value::str).to_vec()));
        frame
    }

    /// What is pushed is shared from the register that goes on holding it, taken
    /// from the function's constants, or moved out of the call's own register,
    /// where an instruction put it. Nothing else is asked of the runtime.
    #[test]
    fn what_a_push_adds_is_taken_from_where_it_is() {
        let held = Instr::abc(Op::MOV, 6, 7, 0);
        let constant = Instr::abx(Op::LOADK, 6, 1);
        let element = Instr::abc(Op::GETINDEX, 6, 8, 4);
        for (load, value, want) in [
            (held, 7 | PUSH_SHARED, ["\"held\""; 3]),
            (constant, 1 | PUSH_CONSTANT, ["\"text\""; 3]),
            (element, 6, ["\"a\"", "\"b\"", "\"c\""]),
        ] {
            for mode in [Mode::Promoted, Mode::Audited] {
                let (code, rows) = load_as(&push_what(load), mode);
                let xs = list_of(vec![]);
                let mut frame = about_to_push(&xs, 3);
                let mut host = Recording {
                    constants: vec![Value::Null, Value::str("text")],
                    ..Recording::default()
                };
                let (stop, _) = enter(&code, &rows, 4, &mut frame, 1_000, &mut host);
                assert_eq!(stop, Stop::At(9), "{want:?} {mode:?} {:?}", host.push_calls);
                assert_eq!(elements(&xs), want);
                // Two of the three have room. A text among the constants lies
                // where only the runtime knows.
                let asked = if load == constant { 3 } else { 1 };
                let pushes = vec![(0, value, PUSH_NOWHERE); asked];
                assert_eq!(host.push_calls, pushes, "{want:?}");
                assert!(host.copy_calls.is_empty() && host.quick_calls.is_empty());
                assert!(host.clear_calls.is_empty() && host.again_calls.is_empty());
                assert_eq!(frame[7].repr(), "\"held\"");
                assert!(matches!(&frame[5..7], [Value::Null, Value::Null]));
            }
        }
        // The checked build runs every instruction as it stands.
        let (code, rows) = load_as(&push_what(held), Mode::Checked);
        let mut frame = about_to_push(&list_of(vec![]), 1);
        let mut host = Recording::default();
        enter(&code, &rows, 4, &mut frame, 1_000, &mut host);
        let held: Vec<_> = frame[5..7].iter().map(Value::repr).collect();
        assert_eq!(held, ["[\"held\"]", "null"], "the list was put there");
        assert_eq!(host.push_calls, [(5, 6, 5)]);
    }

    /// A list or a map is one more holder's when it is pushed from a register
    /// that goes on holding it, and nobody's more when it moves in.
    #[test]
    fn what_a_push_shares_is_counted_once() {
        for (load, more) in [
            (Instr::abc(Op::MOV, 6, 7, 0), 3),
            (Instr::abc(Op::GETINDEX, 6, 8, 4), 1),
        ] {
            for mode in [Mode::Promoted, Mode::Audited, Mode::Checked] {
                let (code, rows) = load_as(&push_what(load), mode);
                let (xs, row) = (list_of(vec![]), list_of(ints(&[1])));
                let mut frame = about_to_push(&xs, 3);
                frame[7] = row.clone();
                let rows_of = [row.clone(), list_of(vec![]), list_of(vec![])];
                frame[8] = list_of(rows_of.to_vec());
                drop(rows_of);
                let mut host = Recording::default();
                let (stop, _) = enter(&code, &rows, 4, &mut frame, 1_000, &mut host);
                assert_eq!(stop, Stop::At(9), "{mode:?}");
                assert_eq!(elements(&xs)[0], "[1]");
                // This test, a register, and the list of rows have it too.
                assert_eq!(holders(&row), 3 + more, "{mode:?}");
                drop((frame, xs));
                assert_eq!(holders(&row), 1, "{mode:?}");
            }
        }
    }

    /// The call leaves its value where it is. One that something reads after it,
    /// as far as the bytecode says, is shared with the list, and its register
    /// goes on holding it: machine code takes it from there no later than the
    /// bytecode does.
    #[test]
    fn a_push_leaves_a_value_that_is_read_again() {
        let number = Instr::abc(Op::MOV, 6, 4, 0);
        let element = Instr::abc(Op::GETINDEX, 6, 8, 4);
        for (load, last) in [(number, "2"), (element, "\"c\"")] {
            // The function gives what it pushed last.
            let mut m = push_what(load);
            m.main.instrs[9] = Instr::abc(Op::RET, 6, 0, 0);
            for mode in [Mode::Promoted, Mode::Audited, Mode::Checked] {
                let (code, rows) = load_as(&m, mode);
                let xs = list_of(vec![]);
                let mut frame = about_to_push(&xs, 3);
                let mut host = Recording::default();
                let (stop, _) = enter(&code, &rows, 4, &mut frame, 1_000, &mut host);
                assert_eq!(stop, Stop::At(9), "{mode:?}, {last} last");
                assert_eq!(elements(&xs).len(), 3);
                assert_eq!(host.push_calls, [(5, 6 | PUSH_SHARED, 5)], "the first");
                assert_eq!(frame[6].repr(), last, "{mode:?}");
            }
        }
    }

    /// A sum that is held on a guess and that nobody reads after the push is in
    /// a machine register alone: machine code puts it where the call has it, and
    /// the runtime reads no older value in the sum's own place.
    #[test]
    fn a_number_held_on_a_guess_is_pushed_out_of_its_machine_register() {
        // [`scale`]'s loop, and `R9.push(R2)`.
        let mut m = scale();
        m.main.reg_count = 12;
        m.main.constants.push(Constant::Str("push".into()));
        m.main.instrs.splice(
            11..,
            [
                Instr::abc(Op::MOV, 11, 2, 0),
                Instr::abc(Op::MOV, 10, 9, 0),
                Instr::abc(Op::CALLM, 10, 1, 1),
                Instr::abc(Op::RET, 0, 0, 0),
            ],
        );
        for mode in [Mode::Promoted, Mode::Audited] {
            let (code, rows) = load_from(&m, Rule::Every, mode, Some(&scale_seen()));
            let out = list_of(vec![]);
            let xs = list_of(floats_of(&[1.0, 2.0, 3.0]));
            let mut frame = scaling(xs, Value::float(2.0));
            frame.extend([out.clone(), Value::Null, Value::Null]);
            let mut host = Recording::default();
            let (stop, _) = enter(&code, &rows, 0, &mut frame, 1_000, &mut host);
            assert_eq!(stop, Stop::At(14), "{mode:?}");
            assert_eq!(elements(&out), ["12.0"], "{mode:?} {:?}", host.push_calls);
            assert_eq!(host.push_calls, [(9, 11, PUSH_NOWHERE)]);
            assert!(host.copy_calls.is_empty() && host.again_calls.is_empty());
        }
    }

    fn load_as(m: &Module, mode: Mode) -> (cig_native::Code, Vec<cig_native::Body>) {
        load(m, Rule::Every, mode)
    }

    /// Where the bytecode goes on between the copies that were left out and the
    /// call, or the interpreter runs the call, they are made.
    #[test]
    fn what_a_push_left_out_is_made_where_the_bytecode_goes_on() {
        // No list the runtime can add to: the interpreter has the call, with the
        // list and the value in its registers.
        for (load, copied, loaded) in [
            (Instr::abc(Op::MOV, 6, 7, 0), &[(5, 0), (6, 7)][..], &[][..]),
            (Instr::abx(Op::LOADK, 6, 1), &[(5, 0)], &[6]),
        ] {
            let (code, rows) = load_as(&push_what(load), Mode::Promoted);
            let mut frame = about_to_push(&list_of(vec![]), 1);
            let mut host = Recording {
                no_push: true,
                quick_returns: vec![(1, Some((6, Value::str("text"))))],
                again_returns: vec![Stop::At(8)],
                ..Recording::default()
            };
            let (stop, _) = enter(&code, &rows, 4, &mut frame, 1_000, &mut host);
            assert_eq!(stop, Stop::At(9));
            assert_eq!(host.again_calls, [7]);
            assert_eq!(host.copy_calls, copied, "the value first or the list");
            assert_eq!(host.quick_calls, loaded, "the load's own pc");
            assert_eq!(frame[5].repr(), "[]");
            assert!(matches!(&frame[6], Value::Str(_)));
        }
        // The value cannot be had: the body stops there, with the list copied.
        let element = Instr::abc(Op::GETINDEX, 6, 8, 4);
        let (code, rows) = load_as(&push_what(element), Mode::Promoted);
        let xs = list_of(vec![]);
        let mut frame = about_to_push(&xs, 9);
        let mut host = Recording {
            again_returns: vec![Stop::At(6)],
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 4, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(6), "past the end of the list");
        assert_eq!(elements(&xs).len(), 3);
        assert_eq!(host.copy_calls, [(5, 0)]);
        assert_eq!(frame[5].repr(), xs.repr());
        // The same with a constant that was to be loaded first, and the list
        // copied after what stops.
        let mut m = push_what(Instr::abc(Op::GETINDEX, 9, 8, 4));
        m.main.reg_count = 10;
        m.main.instrs.splice(
            3..9,
            [
                Instr::asbx(Op::FORPREP, 1, 6),
                steps(1, 1),
                Instr::abx(Op::LOADK, 6, 1),
                Instr::abc(Op::GETINDEX, 9, 8, 4),
                Instr::abc(Op::MOV, 5, 0, 0),
                Instr::abc(Op::CALLM, 5, 0, 1),
                Instr::asbx(Op::FORLOOP, 1, -6),
            ],
        );
        let (code, rows) = load_as(&m, Mode::Promoted);
        let xs = list_of(vec![]);
        let mut frame = about_to_push(&xs, 9);
        frame.push(Value::Null);
        let loads = (1, Some((6, Value::str("text"))));
        let mut host = Recording {
            constants: vec![Value::Null, Value::str("text")],
            // The element cannot be had this way, and the constant can.
            quick_returns: vec![(0, None), loads],
            again_returns: vec![Stop::At(6)],
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 4, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(6));
        assert_eq!(elements(&xs), ["\"text\""; 3]);
        assert_eq!(host.quick_calls, [6, 5], "the element, then the load");
        assert_eq!(frame[6].repr(), "\"text\"");
        assert!(host.copy_calls.is_empty(), "the list is copied behind it");
    }

    #[test]
    fn a_value_is_shared_with_a_register_and_the_one_there_is_let_go_of() {
        let (code, rows) = load(&move_arg(), Rule::Every, Mode::Promoted);
        // A number over null: two stores.
        let mut frame = vec![Value::Int(5), Value::Null];
        let mut host = Recording::default();
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!(stop, Stop::At(1));
        assert!(matches!(frame[1], Value::Int(5)));
        assert!(host.copy_calls.is_empty() && host.again_calls.is_empty());
        // A list that nobody reads there again: it goes over, and is counted
        // for no one more.
        let list = list_of(ints(&[7]));
        let mut frame = vec![list.clone(), Value::Null];
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!(stop, Stop::At(1));
        assert_eq!((frame[1].repr(), holders(&list)), ("[7]".to_string(), 2));
        assert!(matches!(frame[0], Value::Null), "{}", frame[0].repr());
        // A number over a list that somebody else has: one less does.
        frame[0] = Value::Int(5);
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!(stop, Stop::At(1));
        assert_eq!((frame[1].repr(), holders(&list)), ("5".to_string(), 1));
        assert!(host.clear_calls.is_empty(), "{:?}", host.clear_calls);
        // Over one that nobody else has: the runtime frees it.
        let mut frame = vec![Value::Int(5), Value::Str("old".into())];
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!(stop, Stop::At(1));
        assert_eq!(host.clear_calls, vec![1]);
        assert!(matches!(frame[1], Value::Int(5)));
        assert!(host.copy_calls.is_empty(), "{:?}", host.copy_calls);
        assert!(host.again_calls.is_empty(), "no guess failed");
    }

    /// A list that has these as values, whatever they are. One that lies as it likes is
    /// [`Value::list`]'s.
    fn list_of(values: Vec<Value>) -> Value {
        let list = Value::list(values);
        if let Value::List(of) = &list {
            // Who changes one himself finds values in it from then on.
            drop(of.borrow_mut());
        }
        list
    }

    fn elements(v: &Value) -> Vec<String> {
        match v {
            Value::List(l) => l.borrow().iter().map(Value::repr).collect(),
            other => panic!("not a list: {}", other.repr()),
        }
    }

    /// The frame of `sum_list` at the loop's start, turn `i`.
    fn summing(xs: Value, total: i64, i: i64) -> Vec<Value> {
        vec![
            xs,
            Value::Int(total),
            Value::Int(i),
            Value::Int(4),
            Value::Int(1),
            Value::Int(i),
            Value::Null,
        ]
    }

    #[test]
    fn a_list_of_numbers_is_read_where_it_lies() {
        for mode in [
            Mode::Promoted,
            Mode::Frame,
            Mode::Checked,
            Mode::Walked,
            Mode::WalkedAudited,
        ] {
            let (code, rows) = load(&sum_list(), Rule::Loops, mode);
            let mut frame = summing(list_of(ints(&[10, 20, 30, 40])), 0, 0);
            let mut host = Recording::default();
            let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
            assert_eq!(stop, Stop::At(10), "{mode:?}");
            assert!(
                matches!(frame[1], Value::Int(100)),
                "{mode:?}: {}",
                frame[1].repr()
            );
            assert_eq!(ctx.steps_left, 996, "{mode:?}");
            // Four reads, and nothing was asked.
            assert!(host.list_calls.is_empty(), "{mode:?}");
            assert!(host.again_calls.is_empty() && host.run_calls.is_empty());
        }
        // Floats come out as floats, and the add takes them.
        let (code, rows) = load(&sum_list(), Rule::Loops, Mode::Promoted);
        let floats = vec![
            Value::float(0.5),
            Value::float(1.5),
            Value::Int(2),
            Value::float(4.0),
        ];
        let mut frame = summing(list_of(floats), 0, 0);
        let mut host = Recording::default();
        let (stop, _) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        // The total is anything once an element of unknown type is
        // added to it, so the add reads both tags: an int and a float
        // are two floats.
        assert_eq!(stop, Stop::At(10));
        assert!(host.again_calls.is_empty());
        assert!(
            matches!(frame[1], Value::Float(v) if v.get() == 8.0),
            "{}",
            frame[1].repr()
        );
    }

    #[test]
    fn an_element_that_owns_memory_is_shared() {
        let (code, rows) = load(&sum_list(), Rule::Loops, Mode::Promoted);
        // The third element is a list: one more has it, the read's register.
        // The add of it is the interpreter's (scripted to write nothing and go
        // on after it), and the next element's read lets go of it.
        let three = list_of(ints(&[3]));
        let xs = list_of(vec![
            Value::Int(1),
            Value::Int(2),
            three.clone(),
            Value::Int(4),
        ]);
        let mut frame = summing(xs, 0, 0);
        let mut host = Recording {
            again_returns: vec![Stop::At(9)],
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!(host.again_calls, vec![8], "the add of the list");
        assert_eq!(stop, Stop::At(10));
        assert!(matches!(frame[1], Value::Int(7)), "{}", frame[1].repr());
        assert_eq!(holders(&three), 2, "this test and the list it is in");
    }

    #[test]
    fn a_register_can_take_what_lies_in_the_list_it_held_last() {
        // `x = x[i]`, and nobody else has the list: the element is shared
        // before the list is let go of, which frees all that is in it.
        let read = vec![
            Instr::abc(Op::GETINDEX, 0, 0, 1),
            Instr::abc(Op::RET, 0, 0, 0),
        ];
        let m = module(function(3, 2, read));
        for mode in [
            Mode::Promoted,
            Mode::Audited,
            Mode::Frame,
            Mode::Walked,
            Mode::WalkedAudited,
        ] {
            let (code, rows) = load(&m, Rule::Every, mode);
            let inner = list_of(ints(&[7, 8]));
            let outer = list_of(vec![Value::Int(1), inner.clone()]);
            let mut frame = vec![outer, Value::Int(1), Value::Null];
            let mut host = Recording {
                watched: Some(inner.clone()),
                ..Recording::default()
            };
            let (stop, _) = enter(&code, &rows, 0, &mut frame, 1_000, &mut host);
            assert_eq!(stop, Stop::At(1), "{mode:?}");
            assert_eq!(frame[0].repr(), "[7, 8]", "{mode:?}");
            // The last holder is the runtime's to take away. By then the
            // element has the register's share: this test, the host, the list
            // it was in, and that. A body made from a picture says where the list
            // lies, and no host hears of it.
            let asked = match is_walked(mode) {
                true => (vec![], vec![]),
                false => (vec![0], vec![4]),
            };
            assert_eq!((host.clear_calls, host.held_at_clear), asked, "{mode:?}");
            host.watched = None;
            assert_eq!(holders(&inner), 2, "{mode:?}: this test and the register");
        }
    }

    #[test]
    fn a_list_somebody_has_open_is_the_runtimes_to_read_and_to_add_to() {
        // What a builtin walks while it calls the script's function back.
        let (code, rows) = load(&sum_list(), Rule::Loops, Mode::Promoted);
        let xs = list_of(ints(&[1, 2, 3, 4]));
        let Value::List(list) = &xs else {
            panic!("a list");
        };
        let asked = |frame: &mut Vec<Value>| {
            let mut host = Recording {
                again_returns: vec![Stop::At(6)],
                ..Recording::default()
            };
            let (stop, _) = enter(&code, &rows, 5, frame, 1_000, &mut host);
            (stop, host.again_calls)
        };
        let reading = list.borrow();
        let mut frame = summing(xs.clone(), 0, 0);
        assert_eq!(asked(&mut frame), (Stop::At(6), vec![6]));
        assert!(matches!(frame[1], Value::Int(0)), "{}", frame[1].repr());
        drop(reading);
        let mut frame = summing(xs.clone(), 0, 0);
        assert_eq!(asked(&mut frame), (Stop::At(10), vec![]), "the control");
        // A push onto it finds no list it can add to, and is the interpreter's.
        let held = Instr::abc(Op::MOV, 6, 7, 0);
        let (code, rows) = load_as(&push_what(held), Mode::Promoted);
        let _reading = list.borrow();
        let mut frame = about_to_push(&xs, 3);
        let mut host = Recording {
            again_returns: vec![Stop::Raised(6)],
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 4, &mut frame, 1_000, &mut host);
        assert_eq!((stop, host.push_calls.len()), (Stop::Raised(6), 1));
        assert_eq!(list.borrow().len(), 4, "nothing was added");
    }

    #[test]
    fn an_index_the_list_has_no_element_at_is_the_interpreters() {
        let (code, rows) = load(&sum_list(), Rule::Loops, Mode::Promoted);
        // Three elements, four turns: the last read is past the end.
        let mut frame = summing(list_of(ints(&[1, 2, 3])), 0, 0);
        let mut host = Recording {
            again_returns: vec![Stop::Raised(6)],
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!(host.again_calls, vec![6]);
        assert_eq!(stop, Stop::Raised(6), "the interpreter's error");
        assert!(matches!(frame[1], Value::Int(6)), "{}", frame[1].repr());
        // A register that holds no list at all.
        let mut frame = summing(Value::Str("abcd".into()), 0, 0);
        host.again_calls.clear();
        host.again_returns = vec![Stop::At(6)];
        let (stop, _) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!(
            (stop, host.again_calls.as_slice()),
            (Stop::At(6), [6].as_slice())
        );
    }

    #[test]
    fn a_list_is_written_where_it_lies_when_nothing_has_to_be_freed() {
        let filling = |xs: Value| {
            vec![
                xs,
                Value::Int(0),
                Value::Int(4),
                Value::Int(1),
                Value::Int(0),
                Value::Null,
            ]
        };
        for mode in [
            Mode::Promoted,
            Mode::Frame,
            Mode::Checked,
            Mode::Walked,
            Mode::WalkedAudited,
        ] {
            let (code, rows) = load(&fill_list(), Rule::Loops, mode);
            let mut frame = filling(list_of(vec![
                Value::Null,
                Value::bool(true),
                Value::float(2.5),
                Value::Int(-1),
            ]));
            let mut host = Recording::default();
            let (stop, _) = enter(&code, &rows, 4, &mut frame, 1_000, &mut host);
            assert_eq!(stop, Stop::At(9), "{mode:?}");
            assert_eq!(elements(&frame[0]), ["0", "1", "2", "3"], "{mode:?}");
            assert!(host.list_calls.is_empty(), "{mode:?}");
            assert!(host.again_calls.is_empty());
        }
        // An element that is a string is not written over inline: the
        // interpreter frees it. It stands past the write's two `nop`s
        // after, and the loop goes on from there, asking for the list
        // again.
        let (code, rows) = load(&fill_list(), Rule::Loops, Mode::Promoted);
        let mut frame = filling(list_of(vec![
            Value::Int(9),
            Value::Str("old".into()),
            Value::Int(9),
            Value::Int(9),
        ]));
        let mut host = Recording {
            again_returns: vec![Stop::At(8)],
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 4, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(9));
        assert_eq!(host.again_calls, vec![5]);
        assert_eq!(elements(&frame[0]), ["0", "\"old\"", "2", "3"]);
        // An element that somebody else holds as well is let go of.
        let old = list_of(ints(&[5]));
        let mut frame = filling(list_of(vec![Value::Int(9), old.clone()]));
        frame[2] = Value::Int(2);
        let mut host = Recording::default();
        let (stop, _) = enter(&code, &rows, 4, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(9));
        assert_eq!(elements(&frame[0]), ["0", "1"]);
        assert_eq!(holders(&old), 1, "this test alone");
        assert!(host.quick_calls.is_empty() && host.again_calls.is_empty());
    }

    /// The place of the builtin called `name` in the catalogue: `B` of
    /// a `callb` and of a `callb.l`.
    fn builtin(name: &str) -> u8 {
        let all = cigscript::stdlib::builtin_catalogue();
        let at = all.iter().position(|b| b.name == name);
        u8::try_from(at.expect("a builtin")).expect("a byte")
    }

    /// `total = 0; for i in 0..4 { total = total + i; FORM }; return total`
    /// where FORM writes R5 and reads list 0: two strings, the loop's
    /// variable and the running total, which a body holds in machine
    /// registers.
    ///
    /// ```text
    /// 0 loadint R0, 0      total
    /// 1..3                 the window: 0, 4, 1
    /// 4 forprep R1 -> 9
    /// 5 steps 1, 1         <- the loop
    /// 6 add R0, R0, R4
    /// 7 FORM R5, "k", R4, "w", R0
    /// 8 forloop R1 -> 5
    /// 9 ret R0
    /// ```
    fn list_form_loop(form: Instr) -> Module {
        let mut f = function(
            6,
            0,
            vec![
                Instr::asbx(Op::LOADINT, 0, 0),
                Instr::asbx(Op::LOADINT, 1, 0),
                Instr::asbx(Op::LOADINT, 2, 4),
                Instr::asbx(Op::LOADINT, 3, 1),
                Instr::asbx(Op::FORPREP, 1, 4),
                steps(1, 1),
                Instr::abc(Op::ADD, 0, 0, 4),
                form,
                Instr::asbx(Op::FORLOOP, 1, -4),
                Instr::abc(Op::RET, 0, 0, 0),
            ],
        );
        f.constants = ["k", "w", "has"].map(|s| Constant::Str(s.into())).into();
        f.lists = vec![vec![
            Operand::Const(0),
            Operand::Reg(4),
            Operand::Const(1),
            Operand::Reg(0),
        ]];
        module(f)
    }

    /// The five instructions that name their operands in a list are one
    /// question of the runtime each, and it finds every register of the
    /// list as the bytecode would have left it: what a body holds in a
    /// machine register is in the frame before it is asked. A body made from a
    /// picture fills a list by itself, and a map once its place has a shape, which
    /// it never gets from this host.
    #[test]
    fn a_list_form_is_the_runtimes_and_finds_its_operands_in_the_frame() {
        for form in [
            Instr::abc(Op::CALLB_L, 5, builtin("range"), 0),
            Instr::abc(Op::CALLM_L, 5, 2, 0),
            Instr::abc(Op::INTERP_L, 5, 0, 0),
            Instr::abc(Op::LISTOF, 5, 0, 0),
            Instr::abc(Op::MAPOF, 5, 0, 0),
        ] {
            let said = form.op().expect("an opcode");
            for mode in [
                Mode::Promoted,
                Mode::Audited,
                Mode::Frame,
                Mode::Checked,
                Mode::Walked,
                Mode::WalkedAudited,
            ] {
                // A text with so few registers in it is made with no frame (`runs/alone.rs`).
                if is_walked(mode) && said == Op::INTERP_L {
                    continue;
                }
                let (code, rows) = load(&list_form_loop(form), Rule::Every, mode);
                let mut frame = vec![Value::Null; 6];
                // A map is what the literal makes, and the runtime makes it with room for
                // all: the body goes by that.
                let made = |n: i64| match said {
                    Op::MAPOF => {
                        let map = [("k", Value::Int(n)), ("w", Value::Int(n * (n + 1) / 2))];
                        whole(&record(&map))
                    }
                    _ => Value::Str(format!("made {n}").into()),
                };
                let mut host = Recording {
                    quick_returns: (0..4).map(|n| (1, Some((5, made(n))))).collect(),
                    ..Recording::default()
                };
                let (stop, _) = enter(&code, &rows, 0, &mut frame, 1_000, &mut host);
                assert!(matches!(stop, Stop::At(9)), "{said:?} {mode:?}: {stop:?}");
                assert!(host.again_calls.is_empty() && host.run_calls.is_empty());
                if is_walked(mode) && said == Op::LISTOF {
                    assert!(host.quick_calls.is_empty(), "{mode:?}");
                    assert_eq!(frame[0].repr(), "6", "{mode:?}");
                    // Nobody reads the last one again.
                    assert_eq!(frame[5].repr(), "null", "{mode:?}");
                    continue;
                }
                assert_eq!(host.quick_calls, [7, 7, 7, 7], "{said:?} {mode:?}");
                let mut total = 0;
                for (i, found) in host.quick_frames.iter().enumerate() {
                    total += i;
                    assert_eq!(found[4], i.to_string(), "{said:?} {mode:?}: i");
                    assert_eq!(found[0], total.to_string(), "{said:?} {mode:?}: total");
                }
                assert_eq!(frame[0].repr(), "6", "{said:?} {mode:?}");
                // Nobody reads the last one again. Of a map a body made from a picture
                // knows it, and lets go of it.
                let left = match is_walked(mode) && said == Op::MAPOF {
                    true => Value::Null,
                    false => made(3),
                };
                assert_eq!(frame[5].repr(), left.repr(), "{said:?} {mode:?}");
            }
        }
    }

    /// A held register is written to the frame once for each value it
    /// has: the loop's limit in R2 is there from the first question on,
    /// and no later one writes it again. The host shows it: it puts
    /// another number in R2's place, which a runtime never does, and the
    /// place still has that number at every question after it, while the
    /// loop goes by its machine register. An audited body compares the
    /// place where it leaves the store out, and stops at the first
    /// question after the change.
    #[test]
    fn a_register_a_turn_does_not_change_is_stored_once() {
        let form = Instr::abc(Op::INTERP_L, 5, 0, 0);
        let scribbling = || Recording {
            quick_returns: vec![
                (1, Some((2, Value::Int(99)))),
                (1, None),
                (1, None),
                (1, None),
            ],
            ..Recording::default()
        };
        let (code, rows) = load(&list_form_loop(form), Rule::Every, Mode::Promoted);
        let mut frame = vec![Value::Null; 6];
        let mut host = scribbling();
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(9), "four turns, by the limit it holds");
        let limits: Vec<&str> = host.quick_frames.iter().map(|f| f[2].as_str()).collect();
        assert_eq!(limits, ["4", "99", "99", "99"]);
        // What each turn changes is stored at each.
        let totals: Vec<&str> = host.quick_frames.iter().map(|f| f[0].as_str()).collect();
        assert_eq!(totals, ["0", "1", "3", "6"]);

        let (code, rows) = load(&list_form_loop(form), Rule::Every, Mode::Audited);
        let mut frame = vec![Value::Null; 6];
        let mut host = scribbling();
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::Defect(7));
        assert_eq!(host.quick_calls, [7], "the second question is not asked");
        // The limit's own bits under another tag are another value.
        let mut frame = vec![Value::Null; 6];
        let mut host = scribbling();
        host.quick_returns[0] = (1, Some((2, Value::float(f64::from_bits(4)))));
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::Defect(7));
    }

    /// The same in a checked body, for a register the instruction only
    /// writes: `x = 1`, something the runtime runs, `x = 5`. The loop puts a
    /// field in it too, so it is no scratch register, which has a look of
    /// its own.
    #[test]
    fn a_store_over_an_owner_of_memory_is_a_defect_of_a_checked_body() {
        let work = vec![
            Instr::asbx(Op::LOADINT, 8, 1),
            Instr::abc(Op::GETFIELD, 9, 1, 0),
            Instr::asbx(Op::LOADINT, 8, 5),
            Instr::abc(Op::GETFIELD, 8, 1, 0),
        ];
        let (m, _) = over_rows(work, names(&["x"]));
        let (code, bodies) = load(&m, Rule::Every, Mode::Checked);
        let mut frame = at_rows(&Value::Null, 0, 0);
        let mut host = Recording {
            quick_returns: vec![(1, Some((8, Value::str("kept"))))],
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &bodies, 5, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::Defect(8));
        assert_eq!(frame[8].repr(), "\"kept\"");
    }

    /// A body never stores a number over a value that owns memory: what a
    /// register held is freed when machine code first writes a number to
    /// it. The host breaks that here, which a runtime never does: at the
    /// first question it leaves a string in the place of the loop's sum.
    /// An audited body looks before each store, and stops at the next.
    #[test]
    fn a_store_over_an_owner_of_memory_is_a_defect_of_an_audited_body() {
        let form = Instr::abc(Op::INTERP_L, 5, 0, 0);
        let (code, rows) = load(&list_form_loop(form), Rule::Every, Mode::Audited);
        let mut frame = vec![Value::Null; 6];
        let mut host = Recording {
            quick_returns: vec![(1, Some((0, Value::str("kept")))), (1, None)],
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::Defect(7));
        assert_eq!(host.quick_calls, [7], "the second question is not asked");
        assert!(matches!(&frame[0], Value::Str(s) if &**s == "kept"));
    }

    /// Where an instruction's jump goes to the pc after it, its two ways
    /// on are one, and what it writes on one of them is written or not at
    /// that pc. Machine code cannot say which, so the interpreter runs
    /// it, on a whole frame, and what is held after it is read from
    /// there. Nothing of cig's lowering reads such a register after such
    /// an instruction; a module written by hand may.
    #[test]
    fn an_instruction_whose_two_ways_are_one_is_the_interpreters() {
        let run = |instrs: Vec<Instr>, writes: Vec<(u32, Value)>, mode: Mode| {
            let (pc, end) = (instrs.len() as u32 - 2, instrs.len() as u32 - 1);
            let mut f = function(5, 0, instrs);
            f.constants = vec![Constant::Str("s".into()), Constant::Float(2.5)];
            let (code, rows) = load(&module(f), Rule::Every, mode);
            let mut frame = vec![Value::Null; 5];
            let mut host = Recording {
                run_returns: vec![Stop::At(end)],
                run_writes: vec![writes],
                quick_returns: vec![(1, Some((4, Value::str("s"))))],
                ..Recording::default()
            };
            let (stop, _) = enter(&code, &rows, 0, &mut frame, 1_000, &mut host);
            assert_eq!(stop, Stop::At(end));
            assert_eq!(host.run_calls, [(pc, end)]);
            (host.run_frames.remove(0), frame[3].repr())
        };
        let window = |from: i16| {
            vec![
                Instr::asbx(Op::LOADINT, 0, from),
                Instr::asbx(Op::LOADINT, 1, 5),
                Instr::asbx(Op::LOADINT, 2, 1),
            ]
        };
        for mode in [
            Mode::Promoted,
            Mode::Audited,
            Mode::Walked,
            Mode::WalkedAudited,
        ] {
            // A turn is taken: the loop's variable R3 is 0 after it, and
            // its place had 99 from the question before.
            let mut turn = window(0);
            turn.extend([
                Instr::asbx(Op::LOADINT, 3, 99),
                Instr::abx(Op::LOADK, 4, 0),
                Instr::asbx(Op::FORPREP, 0, 0),
                Instr::abc(Op::RET, 3, 0, 0),
            ]);
            let (_, after) = run(turn, vec![(3, Value::Int(0))], mode);
            assert_eq!(after, "0");
            // None is: R3 is the float it was, which no place had yet.
            let mut none = window(5);
            none.extend([
                Instr::abx(Op::LOADK, 3, 1),
                Instr::asbx(Op::FORPREP, 0, 0),
                Instr::abc(Op::RET, 3, 0, 0),
            ]);
            let (asked, after) = run(none, Vec::new(), mode);
            assert_eq!((asked[3].as_str(), after.as_str()), ("2.5", "2.5"));
            // And each of the others that write on one way alone.
            for form in [
                Instr::asbx(Op::FORLOOP, 0, 0),
                Instr::abc(Op::TESTSET, 3, 0, 0),
            ] {
                let mut instrs = window(5);
                instrs.extend([
                    Instr::abx(Op::LOADK, 3, 1),
                    form,
                    Instr::abc(Op::RET, 3, 0, 0),
                ]);
                let (asked, after) = run(instrs, Vec::new(), mode);
                assert_eq!((asked[3].as_str(), after.as_str()), ("2.5", "2.5"));
            }
        }
    }

    /// A register held on a guess and read by nothing but a list form is
    /// in the frame when the runtime reads it. A body that holds a guess
    /// stores only what is read again, so this rests on the list being
    /// part of what the instruction reads.
    #[test]
    fn a_guessed_register_only_a_list_names_is_stored_for_it() {
        // for i in 0..3 { t = x * i; made = "${t}" }; return made
        // 0..2                 the window: 0, 3, 1
        // 3 forprep R1 -> 8
        // 4 steps 1, 1         <- the loop
        // 5 mul R5, R0, R4
        // 6 interp.l R6, R5
        // 7 forloop R1 -> 4
        // 8 ret R6
        let mut f = function(
            7,
            1,
            vec![
                Instr::asbx(Op::LOADINT, 1, 0),
                Instr::asbx(Op::LOADINT, 2, 3),
                Instr::asbx(Op::LOADINT, 3, 1),
                Instr::asbx(Op::FORPREP, 1, 4),
                steps(1, 1),
                Instr::abc(Op::MUL, 5, 0, 4),
                Instr::abc(Op::INTERP_L, 6, 0, 0),
                Instr::asbx(Op::FORLOOP, 1, -4),
                Instr::abc(Op::RET, 6, 0, 0),
            ],
        );
        f.lists = vec![vec![Operand::Reg(5)]];
        let p = profile_of(0, vec![(5, operands(TagSet::INT, TagSet::INT))]);
        let (code, rows) = load_from(&module(f), Rule::Every, Mode::Promoted, Some(&p));
        let mut frame = vec![Value::Null; 7];
        frame[0] = Value::Int(7);
        let mut host = Recording {
            quick_returns: vec![(1, Some((6, Value::Null))); 3],
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(8));
        assert_eq!(host.quick_calls, [6, 6, 6]);
        let products: Vec<&str> = host.quick_frames.iter().map(|f| f[5].as_str()).collect();
        assert_eq!(products, ["0", "7", "14"]);
    }

    /// What a list form leaves in `R(A)` is what the runtime wrote
    /// there, whatever the register held before: a number a body kept in
    /// a machine register is that number no longer.
    #[test]
    fn a_list_forms_result_is_read_from_the_frame() {
        // for i in 0..4 { n = 1; n = len(xs); total = total + n }
        //  0 loadint R0, 0      total
        //  1..3                 the window: 0, 4, 1
        //  4 forprep R1 -> 10
        //  5 steps 1, 1         <- the loop
        //  6 loadint R5, 1
        //  7 callb.l R5, len, R6
        //  8 add R0, R0, R5
        //  9 forloop R1 -> 5
        // 10 ret R0
        let mut f = function(
            7,
            0,
            vec![
                Instr::asbx(Op::LOADINT, 0, 0),
                Instr::asbx(Op::LOADINT, 1, 0),
                Instr::asbx(Op::LOADINT, 2, 4),
                Instr::asbx(Op::LOADINT, 3, 1),
                Instr::asbx(Op::FORPREP, 1, 5),
                steps(1, 1),
                Instr::asbx(Op::LOADINT, 5, 1),
                Instr::abc(Op::CALLB_L, 5, builtin("len"), 0),
                Instr::abc(Op::ADD, 0, 0, 5),
                Instr::asbx(Op::FORLOOP, 1, -5),
                Instr::abc(Op::RET, 0, 0, 0),
            ],
        );
        f.lists = vec![vec![Operand::Reg(6)]];
        let m = module(f);
        for mode in [
            Mode::Promoted,
            Mode::Frame,
            Mode::Checked,
            Mode::Walked,
            Mode::WalkedAudited,
        ] {
            let (code, rows) = load(&m, Rule::Every, mode);
            let mut frame = vec![Value::Null; 7];
            let mut host = Recording {
                quick_returns: vec![(1, Some((5, Value::Int(3)))); 4],
                ..Recording::default()
            };
            let (stop, _) = enter(&code, &rows, 0, &mut frame, 1_000, &mut host);
            assert_eq!(stop, Stop::At(10), "{mode:?}");
            assert_eq!(host.quick_calls, [7, 7, 7, 7], "{mode:?}");
            assert_eq!(frame[0].repr(), "12", "{mode:?}");
        }
    }

    /// The square root of one number is a machine instruction, whether
    /// the number lies after the result, in a register a list names or
    /// in the constants; a number below zero and what is no number are
    /// the runtime's.
    #[test]
    fn a_square_root_is_machine_code_wherever_its_number_lies() {
        // 0 <the call> R1; 1 ret R1
        let root = |call: Instr, list: Vec<Operand>| {
            let code = vec![call, Instr::abc(Op::RET, 1, 0, 0)];
            let mut f = function(4, 0, code);
            f.constants = vec![Constant::Float(6.25), Constant::Str("x".into())];
            f.lists = vec![list];
            module(f)
        };
        let sqrt = builtin("math.sqrt");
        let by_list = Instr::abc(Op::CALLB_L, 1, sqrt, 0);
        let in_window = root(Instr::abc(Op::CALLB, 1, sqrt, 1), vec![Operand::Reg(0)]);
        let named = root(by_list, vec![Operand::Reg(3)]);
        let constant = root(by_list, vec![Operand::Const(0)]);
        let host = || Recording {
            again_returns: vec![Stop::At(1)],
            ..Recording::default()
        };
        for mode in [Mode::Promoted, Mode::Frame, Mode::Checked] {
            for (said, m, at) in [("window", &in_window, 2), ("list", &named, 3)] {
                let (code, rows) = load(m, Rule::Every, mode);
                for (x, want) in [(Value::Int(16), "4.0"), (Value::float(2.25), "1.5")] {
                    let mut frame = vec![Value::Null; 4];
                    frame[at] = x;
                    let mut asked = host();
                    let (stop, _) = enter(&code, &rows, 0, &mut frame, 1_000, &mut asked);
                    assert_eq!(stop, Stop::At(1), "{said} {mode:?}");
                    assert_eq!(frame[1].repr(), want, "{said} {mode:?}");
                    assert!(asked.quick_calls.is_empty() && asked.again_calls.is_empty());
                }
                for x in [Value::Int(-1), Value::Str("4".into())] {
                    let mut frame = vec![Value::Null; 4];
                    frame[at] = x;
                    let mut asked = host();
                    enter(&code, &rows, 0, &mut frame, 1_000, &mut asked);
                    assert_eq!(
                        (asked.quick_calls, asked.again_calls),
                        (vec![0], vec![0]),
                        "{said} {mode:?}"
                    );
                }
            }
            let (code, rows) = load(&constant, Rule::Every, mode);
            let mut frame = vec![Value::Null; 4];
            let mut asked = host();
            let (stop, _) = enter(&code, &rows, 0, &mut frame, 1_000, &mut asked);
            assert_eq!(stop, Stop::At(1), "{mode:?}");
            assert_eq!(frame[1].repr(), "2.5", "{mode:?}");
            assert!(asked.quick_calls.is_empty() && asked.again_calls.is_empty());
        }
        // Another builtin of one number is no root, and a root of two
        // numbers is the builtin's error: the runtime is asked for each.
        let one = Instr::abc(Op::CALLB_L, 1, builtin("bool"), 0);
        let two = Instr::abc(Op::CALLB, 1, sqrt, 2);
        for (said, call, list) in [
            ("bool", one, vec![Operand::Reg(3)]),
            (
                "two listed",
                by_list,
                vec![Operand::Reg(3), Operand::Reg(2)],
            ),
            ("two in a window", two, vec![Operand::Reg(3)]),
        ] {
            let (code, rows) = load(&root(call, list), Rule::Every, Mode::Promoted);
            let mut frame = vec![Value::Null, Value::Null, Value::Int(9), Value::Int(16)];
            let mut asked = Recording {
                quick_returns: vec![(1, Some((1, Value::bool(true))))],
                ..Recording::default()
            };
            enter(&code, &rows, 0, &mut frame, 1_000, &mut asked);
            assert_eq!(asked.quick_calls, [0], "{said}");
        }
        // The root of a constant string is the builtin's error: there is no
        // number to take it of.
        let text = root(by_list, vec![Operand::Const(1)]);
        let (code, rows) = load(&text, Rule::Every, Mode::Promoted);
        let mut frame = vec![Value::Null; 4];
        let mut asked = Recording {
            quick_returns: vec![(2, None)],
            ..Recording::default()
        };
        enter(&code, &rows, 0, &mut frame, 1_000, &mut asked);
        assert_eq!((asked.quick_calls, asked.run_calls.len()), (vec![0], 0));
    }

    /// The names a kind of value has for `type_of`, and names that none has.
    const NAMES: [&str; 16] = [
        "null", "bool", "int", "float", "string", "list", "map", "function", "module", "chain",
        "builtin", "str", "Int", "number", "", "int ",
    ];

    /// A value of each kind a test can make.
    fn of_each_kind() -> Vec<Value> {
        vec![
            Value::Null,
            Value::bool(false),
            Value::Int(0),
            Value::float(2.5),
            Value::str("int"),
            Value::list(vec![Value::Int(1)]),
            record(&[("k", Value::Int(1))]),
            of_the_prelude("len"),
            of_the_prelude("math"),
        ]
    }

    /// What the name `name` is in every script: a builtin (a `function` to
    /// `type_of`, by a tag of its own) or a module.
    fn of_the_prelude(name: &str) -> Value {
        let all = cigscript::stdlib::prelude();
        let found = all.into_iter().find(|(known, _)| *known == name);
        found.expect("a name of the prelude").1
    }

    /// `type_of(R0) == name`, written in each shape a check has. A comparison
    /// that leaves a bool has it in the register named; one that jumps
    /// returns at pc 6 where it jumped and at pc 4 where it did not, which
    /// it does for a value of that name or for any other, and `R3` has
    /// whether the value is of that name either way.
    fn checks_of(name: &str) -> Vec<(&'static str, Module, Result<bool, u32>)> {
        let type_of = builtin("type_of");
        let make = |instrs: Vec<Instr>| {
            let mut f = function(4, 1, instrs);
            f.constants = vec![Constant::Str(name.into())];
            f.lists = vec![vec![Operand::Reg(0)]];
            module(f)
        };
        let call = Instr::abc(Op::CALLB_L, 1, type_of, 0);
        let ways = |test: Instr, yes: u8| {
            vec![
                test,
                Instr::abc(Op::LOADBOOL, 3, 1 - yes, 0),
                Instr::abc(Op::RET, 3, 0, 0),
                Instr::abc(Op::LOADBOOL, 3, yes, 0),
                Instr::abc(Op::RET, 3, 0, 0),
            ]
        };
        let load = Instr::abx(Op::LOADK, 2, 0);
        let as_value = vec![
            call,
            Instr::abc(Op::EQK, 2, 1, 0),
            Instr::abc(Op::RET, 2, 0, 0),
        ];
        let in_a_window = vec![
            Instr::abc(Op::MOV, 2, 0, 0),
            Instr::abc(Op::CALLB, 1, type_of, 1),
            Instr::abc(Op::EQK, 3, 1, 0),
            Instr::abc(Op::RET, 3, 0, 0),
        ];
        let equal = [vec![call, load], ways(Instr::abc(Op::EQJ, 1, 2, 2), 1)].concat();
        let unequal = [vec![call, load], ways(Instr::abc(Op::NEJ, 2, 1, 2), 0)].concat();
        let loaded_ahead = [vec![load, call], ways(Instr::abc(Op::EQJ, 2, 1, 2), 1)].concat();
        vec![
            ("as a value", make(as_value), Err(2)),
            ("in a window", make(in_a_window), Err(3)),
            ("equal", make(equal), Ok(true)),
            ("unequal", make(unequal), Ok(false)),
            ("loaded ahead", make(loaded_ahead), Ok(true)),
        ]
    }

    /// A check of a value's type by its name is the answer cig's own table
    /// gives, for every kind of value and every name, and the runtime is
    /// asked for nothing: no `type_of`, no text loaded, no texts compared.
    /// (A text that was loaded ahead of the check is no part of it.)
    #[test]
    fn a_check_of_a_type_by_its_name_is_a_compare_of_the_tag() {
        for name in NAMES {
            for (shape, m, said) in checks_of(name) {
                for mode in [
                    Mode::Promoted,
                    Mode::Audited,
                    Mode::Frame,
                    Mode::Checked,
                    Mode::Walked,
                    Mode::WalkedAudited,
                ] {
                    let (code, rows) = load(&m, Rule::Every, mode);
                    for v in of_each_kind() {
                        let is = v.type_name() == name;
                        let at = format!("{} as {name:?}, {shape}, {mode:?}", v.repr());
                        let mut frame = vec![v, Value::Null, Value::Null, Value::Null];
                        let mut host = Recording::default();
                        let (stop, _) = enter(&code, &rows, 0, &mut frame, 1_000, &mut host);
                        match said {
                            Ok(jumps_for_it) => {
                                let jumped = is == jumps_for_it;
                                assert_eq!(stop, Stop::At(if jumped { 6 } else { 4 }), "{at}");
                                assert_eq!(frame[3].repr(), is.to_string(), "{at}");
                            }
                            Err(register) => {
                                let gave = frame[register as usize].repr();
                                assert_eq!(gave, is.to_string(), "{at}");
                            }
                        }
                        assert!(host.quick_calls.is_empty(), "{at}");
                        assert!(host.again_calls.is_empty() && host.run_calls.is_empty());
                        // The name was never made.
                        assert_eq!(frame[1].repr(), "null", "{at}");
                    }
                }
            }
        }
    }

    /// Where the type of what is checked is known, the check is a constant:
    /// a number, a bool and null that machine code made itself.
    #[test]
    fn a_check_of_a_known_type_asks_nobody_and_reads_no_tag() {
        let type_of = builtin("type_of");
        let made = [
            (Instr::asbx(Op::LOADINT, 0, 5), "int"),
            (Instr::abx(Op::LOADK, 0, 1), "float"),
            (Instr::abc(Op::LOADBOOL, 0, 1, 0), "bool"),
            (Instr::abc(Op::LOADNULL, 0, 0, 0), "null"),
        ];
        for (make, its) in made {
            for name in NAMES {
                let mut f = function(
                    4,
                    0,
                    vec![
                        make,
                        Instr::abc(Op::CALLB_L, 1, type_of, 0),
                        Instr::abc(Op::EQK, 2, 1, 0),
                        Instr::abc(Op::RET, 2, 0, 0),
                    ],
                );
                f.constants = vec![Constant::Str(name.into()), Constant::Float(1.5)];
                f.lists = vec![vec![Operand::Reg(0)]];
                let m = module(f);
                for mode in [
                    Mode::Promoted,
                    Mode::Audited,
                    Mode::Frame,
                    Mode::Checked,
                    Mode::Walked,
                    Mode::WalkedAudited,
                ] {
                    let (code, rows) = load(&m, Rule::Every, mode);
                    let mut frame = vec![Value::Null; 4];
                    let mut host = Recording::default();
                    let (stop, _) = enter(&code, &rows, 0, &mut frame, 1_000, &mut host);
                    assert_eq!(stop, Stop::At(3), "{its} as {name:?}, {mode:?}");
                    let is = (its == name).to_string();
                    assert_eq!(frame[2].repr(), is, "{its} as {name:?}, {mode:?}");
                    assert!(host.quick_calls.is_empty() && host.again_calls.is_empty());
                }
            }
        }
    }

    /// The bool of a check goes over what its register held: a text there is
    /// the runtime's to free, and where it cannot the body leaves in front
    /// of the check with nothing of it written, so that the bytecode runs
    /// all of it.
    #[test]
    fn a_check_that_cannot_write_its_bool_leaves_in_front_of_itself() {
        let (_, m, _) = checks_of("int").remove(0);
        for mode in [Mode::Promoted, Mode::Audited, Mode::Frame, Mode::Checked] {
            let (code, rows) = load(&m, Rule::Every, mode);
            let frame = || vec![Value::Int(1), Value::Null, Value::str("held"), Value::Null];
            let mut freed = frame();
            let mut host = Recording::default();
            let (stop, _) = enter(&code, &rows, 0, &mut freed, 1_000, &mut host);
            assert_eq!(stop, Stop::At(2), "{mode:?}");
            assert_eq!(host.clear_calls, [2], "{mode:?}");
            assert_eq!(freed[2].repr(), "true", "{mode:?}");
            let mut kept = frame();
            let mut host = Recording {
                refuses: true,
                ..Recording::default()
            };
            let (stop, _) = enter(&code, &rows, 0, &mut kept, 1_000, &mut host);
            assert_eq!(stop, Stop::At(0), "{mode:?}");
            assert_eq!(kept[1].repr(), "null", "{mode:?}");
            assert_eq!(kept[2].repr(), "\"held\"", "{mode:?}");
            assert!(host.quick_calls.is_empty() && host.again_calls.is_empty());
        }
    }

    /// A check as a value in a function that a loop calls: the bool is a
    /// constant where the call is written, by the argument's type and the
    /// name asked for.
    #[test]
    fn a_check_as_a_value_is_a_constant_in_a_call_in_place() {
        // `pull f(a, b) { if type_of(b) == NAME { snuff a + b }; snuff a }`:
        // 0 steps; 1 callb.l R2, type_of, [R1]; 2 eqk R3, R2, NAME;
        // 3 testn R3 -> 6; 4 add R2, R0, R1; 5 ret R2; 6 ret R0
        let callee = |name: &str| {
            let mut f = function(
                4,
                2,
                vec![
                    steps(0, 1),
                    Instr::abc(Op::CALLB_L, 2, builtin("type_of"), 0),
                    Instr::abc(Op::EQK, 3, 2, 0),
                    Instr::asbx(Op::TESTN, 3, 2),
                    Instr::abc(Op::ADD, 2, 0, 1),
                    Instr::abc(Op::RET, 2, 0, 0),
                    Instr::abc(Op::RET, 0, 0, 0),
                ],
            );
            f.kind = FuncKind::Pull;
            f.constants = vec![Constant::Str(name.into())];
            f.lists = vec![vec![Operand::Reg(1)]];
            f
        };
        for (name, total) in [("int", 45), ("float", 0), ("number", 0)] {
            let m = loop_that_calls(callee(name));
            for mode in [
                Mode::Promoted,
                Mode::Audited,
                Mode::Frame,
                Mode::Walked,
                Mode::WalkedAudited,
            ] {
                let (code, rows) = load(&m, Rule::Loops, mode);
                let mut frame = at_the_call(0, 0);
                let mut host = Recording::default();
                let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
                assert_eq!(stop, Stop::At(11), "{name} {mode:?}");
                assert_eq!(ctx.steps_left, 980, "{name} {mode:?}");
                assert!(host.run_calls.is_empty() && host.again_calls.is_empty());
                assert!(host.quick_calls.is_empty(), "{name} {mode:?}");
                assert_eq!(frame[0].repr(), total.to_string(), "{name} {mode:?}");
            }
        }
    }

    /// A check asks nobody, so a number that machine code holds is not
    /// stored for it: the next instruction that does ask finds it in the
    /// frame all the same.
    #[test]
    fn a_held_register_is_stored_for_what_asks_behind_a_check() {
        // 0 loadint R0, 5; 1 callb.l R1, type_of, [R2]; 2 eqk R3, R1, "int";
        // 3 callb.l R1, range, [R2]; 4 add R0, R0, R1; 5 ret R0
        let mut f = function(
            4,
            0,
            vec![
                Instr::asbx(Op::LOADINT, 0, 5),
                Instr::abc(Op::CALLB_L, 1, builtin("type_of"), 0),
                Instr::abc(Op::EQK, 3, 1, 0),
                Instr::abc(Op::CALLB_L, 1, builtin("range"), 0),
                Instr::abc(Op::ADD, 0, 0, 1),
                Instr::abc(Op::RET, 0, 0, 0),
            ],
        );
        f.constants = vec![Constant::Str("int".into())];
        f.lists = vec![vec![Operand::Reg(2)]];
        let m = module(f);
        for mode in [Mode::Promoted, Mode::Audited, Mode::Frame, Mode::Checked] {
            let (code, rows) = load(&m, Rule::Every, mode);
            let list = Value::list(vec![Value::Int(1); 3]);
            let mut frame = vec![Value::Null, Value::Null, list, Value::Null];
            let mut host = Recording {
                quick_returns: vec![(1, Some((1, Value::Int(3))))],
                ..Recording::default()
            };
            let (stop, _) = enter(&code, &rows, 0, &mut frame, 1_000, &mut host);
            assert_eq!(stop, Stop::At(5), "{mode:?}");
            assert_eq!(host.quick_calls, [3], "{mode:?}");
            assert_eq!(host.quick_frames[0][0], "5", "{mode:?}");
            assert_eq!(frame[0].repr(), "8", "{mode:?}");
        }
    }

    /// `pull f(a, b) { if not (type_of(b) == NAME) { cough "no" }; snuff a + b }`.
    fn checked_add(name: &str) -> Function {
        let mut f = function(
            4,
            2,
            vec![
                steps(0, 1),
                Instr::abc(Op::CALLB_L, 2, builtin("type_of"), 0),
                Instr::abx(Op::LOADK, 3, 0),
                Instr::abc(Op::EQJ, 2, 3, 3), // pc 3 -> 7
                steps(0, 1),
                Instr::abx(Op::LOADK, 3, 1),
                Instr::abc(Op::THROW, 3, 0, 0),
                steps(0, 1),
                Instr::abc(Op::ADD, 2, 0, 1),
                Instr::abc(Op::RET, 2, 0, 0),
            ],
        );
        f.kind = FuncKind::Pull;
        f.constants = vec![Constant::Str(name.into()), Constant::Str("no".into())];
        f.lists = vec![vec![Operand::Reg(1)]];
        f
    }

    /// A small function with a check in front is written where a loop calls
    /// it, with nothing left of the check: the argument is the loop's
    /// number. The steps are those of the way the check lets through.
    #[test]
    fn a_function_with_a_check_is_written_where_a_loop_calls_it() {
        let m = loop_that_calls(checked_add("int"));
        for mode in [
            Mode::Promoted,
            Mode::Audited,
            Mode::Frame,
            Mode::Walked,
            Mode::WalkedAudited,
        ] {
            for rule in [Rule::Loops, Rule::Every] {
                let (code, rows) = load(&m, rule, mode);
                let mut frame = at_the_call(0, 0);
                // The registers of the call in place are above the caller's.
                frame.resize(16, Value::Null);
                let mut host = Recording::default();
                let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
                assert_eq!(stop, Stop::At(11), "{mode:?}");
                // Ten turns: a step of the loop's and two of the function's.
                assert_eq!(ctx.steps_left, 970, "{mode:?}");
                assert!(host.run_calls.is_empty() && host.again_calls.is_empty());
                assert!(host.quick_calls.is_empty(), "{mode:?}");
                assert!(matches!(frame[0], Value::Int(45)), "{}", frame[0].repr());
            }
        }
        // A check that the argument's type fails is not passed: the call is
        // the VM's, or the `cough` behind the check is the interpreter's to
        // raise, and nothing was added.
        let m = loop_that_calls(checked_add("float"));
        for rule in [Rule::Loops, Rule::Every] {
            let (code, rows) = load(&m, rule, Mode::Promoted);
            let mut frame = at_the_call(0, 3);
            frame.resize(16, Value::Null);
            let mut host = Recording {
                run_returns: vec![Stop::Raised(5)],
                again_returns: vec![Stop::Raised(5)],
                ..Recording::default()
            };
            let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
            // The body leaves at the `throw` (pc 6), in the call's frame.
            let raises = (stop, ctx.within) == (Stop::At(6), 1);
            let is_the_vms = matches!(stop, Stop::At(8) | Stop::Raised(5));
            assert!(raises || is_the_vms, "{stop:?} within {}", ctx.within);
            assert!(matches!(frame[0], Value::Int(0)), "{}", frame[0].repr());
        }
    }

    /// A list form that names a register with a cell is the
    /// interpreter's: the runtime does not follow a cell where the frame
    /// stands. One that names none, beside it, is the runtime's.
    #[test]
    fn a_list_form_that_names_a_cell_is_the_interpreters() {
        // 0 loadint R0, 1; 1 cellnew R0; 2 interp.l R1, L; 3 ret R1
        let with = |list: Vec<Operand>| {
            let code = vec![
                Instr::asbx(Op::LOADINT, 0, 1),
                Instr::abc(Op::CELLNEW, 0, 0, 0),
                Instr::abc(Op::INTERP_L, 1, 0, 0),
                Instr::abc(Op::RET, 1, 0, 0),
            ];
            let mut f = function(3, 0, code);
            f.constants = vec![Constant::Str("k".into())];
            f.lists = vec![list];
            module(f)
        };
        // The pcs the interpreter's stretch covers, and what the
        // runtime was asked to run where the frame stands.
        let asked_of = |list: Vec<Operand>, stretch: (u32, u32)| {
            let (code, rows) = load(&with(list), Rule::Every, Mode::Promoted);
            let mut frame = vec![Value::Null; 3];
            let mut host = Recording {
                run_returns: vec![Stop::At(stretch.1)],
                quick_returns: vec![(1, None)],
                ..Recording::default()
            };
            let (stop, _) = enter(&code, &rows, 0, &mut frame, 1_000, &mut host);
            assert_eq!(stop, Stop::At(3));
            assert_eq!(host.run_calls, [stretch]);
            host.quick_calls
        };
        let beside = vec![Operand::Const(0), Operand::Reg(2)];
        assert_eq!(asked_of(beside, (0, 2)), [2]);
        let none: [u32; 0] = [];
        let named = vec![Operand::Reg(2), Operand::Reg(0)];
        assert_eq!(asked_of(named, (0, 3)), none);
    }

    /// A builtin or a method that names its operands may add to the list
    /// a loop reads or take from it, as a window form may: the list is
    /// asked for again after it. What builds a string, a list or a map
    /// of its operands moves nothing.
    #[test]
    fn a_list_in_view_is_asked_for_again_after_a_call_that_names_its_operands() {
        // for i in 0..3 { total = total + xs[i]; FORM R7 }
        //  0 loadint R1, 0      total
        //  1..3                 the window: 0, 3, 1
        //  4 forprep R2 -> 11
        //  5 steps 1, 1         <- the loop
        //  6 getindex R6, R0, R5
        //  7 nop
        //  8 add R1, R1, R6
        //  9 FORM R7, R0
        // 10 forloop R2 -> 5
        // 11 ret R1
        for (form, moves) in [
            (Instr::abc(Op::CALLM_L, 7, 0, 0), true),
            (Instr::abc(Op::CALLB_L, 7, builtin("range"), 0), true),
            (Instr::abc(Op::INTERP_L, 7, 0, 0), false),
            (Instr::abc(Op::LISTOF, 7, 0, 0), false),
            (Instr::abc(Op::MAPOF, 7, 1, 0), false),
        ] {
            let mut f = function(
                8,
                1,
                vec![
                    Instr::asbx(Op::LOADINT, 1, 0),
                    Instr::asbx(Op::LOADINT, 2, 0),
                    Instr::asbx(Op::LOADINT, 3, 3),
                    Instr::asbx(Op::LOADINT, 4, 1),
                    Instr::asbx(Op::FORPREP, 2, 6),
                    steps(1, 1),
                    Instr::abc(Op::GETINDEX, 6, 0, 5),
                    Instr::abc(Op::NOP, 0, 0, 0),
                    Instr::abc(Op::ADD, 1, 1, 6),
                    form,
                    Instr::asbx(Op::FORLOOP, 2, -6),
                    Instr::abc(Op::RET, 1, 0, 0),
                ],
            );
            f.constants = vec![Constant::Str("pop".into())];
            f.lists = vec![
                vec![Operand::Reg(0)],
                vec![Operand::Const(0), Operand::Reg(0)],
            ];
            let (code, rows) = load(&module(f), Rule::Every, Mode::Promoted);
            let mut frame = vec![Value::Null; 8];
            frame[0] = list_of(ints(&[5, 6, 7]));
            // What is asked for may move the list's items: they lie somewhere
            // else after it, and are others. A view that was kept would find
            // the old ones, which are kept too.
            let mut host = Recording {
                quick_returns: vec![(1, Some((7, Value::Int(3)))); 3],
                moves_list: moves.then_some(0),
                ..Recording::default()
            };
            let (stop, _) = enter(&code, &rows, 0, &mut frame, 1_000, &mut host);
            let said = form.op().expect("an opcode");
            assert_eq!(stop, Stop::At(11), "{said:?}");
            assert_eq!(host.quick_calls, [9, 9, 9], "{said:?}");
            // 5 + 106 + 207, or 5 + 6 + 7.
            let total = if moves { "318" } else { "18" };
            assert_eq!(frame[1].repr(), total, "{said:?}");
        }
    }

    /// A map with these fields, in this order, as a script's literal
    /// makes it: it has their shape.
    fn record(fields: &[(&str, Value)]) -> Value {
        let mut entries = cigscript::shape::Entries::new();
        for (name, value) in fields {
            entries.add_field(name, value.clone());
        }
        Value::record(entries)
    }

    /// The same map with its values behind its head, as one that is made with room for all
    /// of them has them. (Those of a [`record`] lie elsewhere: it had room for none.)
    fn whole(map: &Value) -> Value {
        let Value::Map(map) = map else {
            panic!("not a map: {}", map.repr())
        };
        Value::record(map.borrow().copied())
    }

    fn shape_of(v: &Value) -> u32 {
        match v {
            Value::Map(m) => m.borrow().shape(),
            other => panic!("not a map: {}", other.repr()),
        }
    }

    fn field(v: &Value, name: &str) -> String {
        match v {
            Value::Map(m) => m.borrow().get(name).map_or("none".to_string(), Value::repr),
            other => panic!("not a map: {}", other.repr()),
        }
    }

    /// The frame of `sum_fields` at the loop's start, turn `i`.
    fn summing_fields(m: Value, total: Value, i: i64) -> Vec<Value> {
        vec![
            m,
            total,
            Value::Int(i),
            Value::Int(4),
            Value::Int(1),
            Value::Int(i),
            Value::Null,
        ]
    }

    /// The cell of a field instruction that found its field at `place` of a
    /// map of shape `shape`, as the runtime writes it: the field's value is
    /// `place` entries from the map's first. It says nothing of a map without the field.
    fn found(shape: u32, place: u16) -> u64 {
        let entry = cig_native::block::ENTRY as u16;
        cig_native::layout::field_cell(shape, place * entry, 0)
    }

    /// What the runtime doesn't do that way is the bytecode's, and counts as a guess
    /// that failed: a body that comes to one in every turn is given up for it. An error
    /// doesn't count.
    #[test]
    fn what_the_runtime_leaves_to_the_bytecode_counts_against_the_body() {
        for mode in [Mode::Walked, Mode::WalkedAudited] {
            let (code, rows) = load(&sum_fields(), Rule::Loops, mode);
            for (answer, stops) in [(0, Stop::At(8)), (2, Stop::Raised(8))] {
                // A map without a `y`.
                let m = record(&[("x", Value::float(2.5))]);
                let mut sites = vec![0; 256];
                sites[6] = found(shape_of(&m), 0);
                let mut host = Recording {
                    sites,
                    quick_returns: vec![(answer, None)],
                    ..Recording::default()
                };
                let mut frame = summing_fields(m, Value::Int(0), 0);
                let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
                assert_eq!(stop, stops, "{mode:?}");
                assert_eq!(host.quick_calls, [8], "{mode:?}: the `setfield`");
                let counts = ctx.flags & Context::LEFT_ON_A_GUESS != 0;
                assert_eq!(counts, answer == 0, "{mode:?}");
            }
        }
    }

    /// `fn(a, b) { m = {x: a, y: b, z: 3}; l = [m.x, m, b]; m = [a]; return l }`.
    ///
    /// ```text
    /// 0 mapof R2, ["x", R0, "y", R1, "z", 3]
    /// 1 getfield R3, R2, "x"
    /// 2 listof R4, [R3, R2, R1]
    /// 3 listof R2, [R0]
    /// 4 ret R4
    /// ```
    fn makes() -> Module {
        let mut f = function(
            5,
            2,
            vec![
                Instr::abc(Op::MAPOF, 2, 0, 0),
                Instr::abc(Op::GETFIELD, 3, 2, 0),
                Instr::abc(Op::LISTOF, 4, 1, 0),
                Instr::abc(Op::LISTOF, 2, 2, 0),
                Instr::abc(Op::RET, 4, 0, 0),
            ],
        );
        f.constants = ["x", "y", "z"].map(|k| Constant::Str(k.into())).to_vec();
        f.constants.push(Constant::Int(3));
        let (reg, konst) = (Operand::Reg, Operand::Const);
        f.lists = vec![
            vec![konst(0), reg(0), konst(1), reg(1), konst(2), konst(3)],
            vec![reg(3), reg(2), reg(1)],
            vec![reg(0)],
        ];
        module(f)
    }

    /// The body fills lists and maps by itself, once the literal's place has a shape: the
    /// runtime gives the blocks and is asked for nothing else. Each value has as many
    /// holders as there are places that have it. One that nobody reads again gave its
    /// own: the register is empty.
    #[test]
    fn what_a_literal_has_is_put_there_by_the_body() {
        for mode in [Mode::Walked, Mode::WalkedAudited] {
            let (code, rows) = load(&makes(), Rule::Every, mode);
            // As the runtime makes it: with room for all.
            let first = |a: &Value, b: &Value| {
                whole(&record(&[
                    ("x", a.clone()),
                    ("y", b.clone()),
                    ("z", Value::Int(3)),
                ]))
            };
            let shape = shape_of(&first(&Value::Null, &Value::Null));
            for known in [true, false] {
                let (a, b) = (list_of(ints(&[1])), list_of(ints(&[2])));
                let mut frame = vec![a.clone(), b.clone(), Value::Null, Value::Null, Value::Null];
                let mut host = Recording::default();
                if known {
                    host.sites = vec![u64::from(shape)];
                } else {
                    // The first map of a literal is the runtime's.
                    host.quick_returns = vec![(1, Some((2, first(&a, &b))))];
                }
                let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
                assert_eq!(stop, Stop::At(4), "{mode:?} {known}");
                let asked: &[u32] = if known { &[] } else { &[0] };
                assert_eq!(host.quick_calls, asked, "{mode:?} {known}");
                assert!(host.stood.is_empty() && host.clear_calls.is_empty());
                assert_eq!(frame[4].repr(), "[[1], {x: [1], y: [2], z: 3}, [2]]");
                assert_eq!(frame[2].repr(), "[[1]]", "{mode:?} {known}");
                // `a` is held here, by the map, by both lists; `b` here, by the map and
                // by one. Nobody reads either register after that.
                assert_eq!((holders(&a), holders(&b)), (4, 3), "{mode:?} {known}");
                assert_eq!([0, 1, 3].map(|r: usize| frame[r].repr()), ["null"; 3]);
                let Value::List(made) = &frame[4] else {
                    panic!("a list");
                };
                let Value::Map(map) = &made.borrow()[1] else {
                    panic!("a map");
                };
                // The literal's shape, and one holder: the list. Its register went on.
                assert_eq!(
                    (
                        map.borrow().shape(),
                        cigscript::held::Held::strong_count(map)
                    ),
                    (shape, 1)
                );
            }
        }
    }

    /// The first map of a literal is the runtime's, and what is known of it rests on its word
    /// and on nothing else. One without a shape, or with its values elsewhere, is left to the
    /// bytecode. (Today's runtime makes it with room for all, so the second never comes.)
    #[test]
    fn a_literals_first_map_is_taken_by_its_word() {
        for mode in [Mode::Walked, Mode::WalkedAudited] {
            let (code, rows) = load(&makes(), Rule::Every, mode);
            let grown = record(&[
                ("x", Value::Int(1)),
                ("y", Value::Int(2)),
                ("z", Value::Int(3)),
            ]);
            let mut shapeless = cigscript::shape::Entries::unshaped(3);
            for (n, name) in (1..).zip(["x", "y", "z"]) {
                shapeless.insert(name.into(), Value::Int(n));
            }
            for (what, map, taken) in [
                ("whole", whole(&grown), true),
                ("elsewhere", grown.clone(), false),
                ("no shape", Value::record(shapeless), false),
            ] {
                let mut frame = vec![Value::Null; 5];
                (frame[0], frame[1]) = (Value::Int(1), Value::Int(2));
                let mut host = Recording {
                    quick_returns: vec![(1, Some((2, map)))],
                    ..Recording::default()
                };
                let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
                let guessed = ctx.flags & Context::LEFT_ON_A_GUESS != 0;
                assert_eq!(guessed, !taken, "{mode:?}, {what}");
                assert_eq!(stop == Stop::At(4), taken, "{mode:?}, {what}: {stop:?}");
                assert_eq!(host.quick_calls, [0], "{mode:?}, {what}");
            }
        }
    }

    /// What only the register of an argument held goes where nobody reads it, and no
    /// frame is asked for: nobody has to know which register that was.
    #[test]
    fn the_last_holder_goes_with_no_word_of_a_register() {
        let mut m = makes();
        m.main.arity = 3;
        for mode in [Mode::Walked, Mode::WalkedAudited] {
            let (code, rows) = load(&m, Rule::Every, mode);
            let shape = shape_of(&record(&["x", "y", "z"].map(|k| (k, Value::Null))));
            let inner = list_of(ints(&[7]));
            let old = list_of(vec![inner.clone(), inner.clone()]);
            let mut frame = vec![Value::Int(1), Value::Int(2), old, Value::Null, Value::Null];
            let mut host = Recording {
                sites: vec![u64::from(shape)],
                ..Recording::default()
            };
            let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            assert_eq!(stop, Stop::At(4), "{mode:?}");
            assert_eq!(
                holders(&inner),
                1,
                "{mode:?}: the list that held it is gone"
            );
            assert!(host.clear_calls.is_empty() && host.quick_calls.is_empty());
            assert_eq!(frame[4].repr(), "[1, {x: 1, y: 2, z: 3}, 2]");
        }
    }

    /// `fn(n) { m = {x: n}; t = 0; for i in 0..3 { for j in 0..2 { t += m.x }; t += m.x };
    /// return t }`. A field that the outer loop knows is found again behind the inner one,
    /// where nothing of the map is known any more: by the literal that made it. No
    /// instruction asks its own place in the code, and no such place knows a shape.
    #[test]
    fn a_field_is_found_again_behind_an_inner_loop() {
        let mut f = function(
            12,
            1,
            vec![
                Instr::abc(Op::MAPOF, 1, 0, 0),
                Instr::asbx(Op::LOADINT, 2, 0),
                Instr::asbx(Op::LOADINT, 3, 0),
                Instr::asbx(Op::LOADINT, 4, 3),
                Instr::asbx(Op::LOADINT, 5, 1),
                Instr::asbx(Op::FORPREP, 3, 12),
                steps(1, 1),
                Instr::asbx(Op::LOADINT, 7, 0),
                Instr::asbx(Op::LOADINT, 8, 2),
                Instr::asbx(Op::LOADINT, 9, 1),
                Instr::asbx(Op::FORPREP, 7, 4),
                steps(2, 1),
                Instr::abc(Op::GETFIELD, 11, 1, 0),
                Instr::abc(Op::ADD, 2, 2, 11),
                Instr::asbx(Op::FORLOOP, 7, -4),
                Instr::abc(Op::GETFIELD, 11, 1, 0),
                Instr::abc(Op::ADD, 2, 2, 11),
                Instr::asbx(Op::FORLOOP, 3, -12),
                Instr::abc(Op::RET, 2, 0, 0),
            ],
        );
        f.constants = vec![Constant::Str("x".into())];
        f.lists = vec![vec![Operand::Const(0), Operand::Reg(0)]];
        for mode in [Mode::Walked, Mode::WalkedAudited] {
            let (code, rows) = load(&module(f.clone()), Rule::Every, mode);
            let mut frame = vec![Value::Null; 12];
            frame[0] = Value::Int(5);
            let shape = shape_of(&record(&[("x", Value::Null)]));
            let mut host = Recording {
                sites: vec![u64::from(shape)],
                ..Recording::default()
            };
            let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            assert_eq!(stop, Stop::At(18), "{mode:?}");
            assert_eq!(ctx.flags & Context::LEFT_ON_A_GUESS, 0, "{mode:?}");
            assert_eq!(frame[2].repr(), "45", "{mode:?}");
            assert!(
                host.quick_calls.is_empty(),
                "{mode:?}: {:?}",
                host.quick_calls
            );
        }
    }

    /// `fn(n) { m = {x: n}; t = 0; for i in 0..4 { t += m.x; m.y = i }; return t }`. The map
    /// has another shape than its literal's from the first turn on. A loop that went on
    /// knowing it for one of the literal's would be left at each turn's end.
    #[test]
    fn a_loop_that_gives_a_map_a_key_waits_for_no_literals_shape() {
        let mut f = function(
            8,
            1,
            vec![
                Instr::abc(Op::MAPOF, 1, 0, 0),
                Instr::asbx(Op::LOADINT, 2, 0),
                Instr::asbx(Op::LOADINT, 3, 0),
                Instr::asbx(Op::LOADINT, 4, 4),
                Instr::asbx(Op::LOADINT, 5, 1),
                Instr::asbx(Op::FORPREP, 3, 5),
                steps(1, 1),
                Instr::abc(Op::GETFIELD, 7, 1, 0),
                Instr::abc(Op::ADD, 2, 2, 7),
                Instr::abc(Op::SETFIELD, 1, 1, 6),
                Instr::asbx(Op::FORLOOP, 3, -5),
                Instr::abc(Op::LISTOF, 2, 1, 0),
                Instr::abc(Op::RET, 2, 0, 0),
            ],
        );
        f.constants = vec![Constant::Str("x".into()), Constant::Str("y".into())];
        f.lists = vec![
            vec![Operand::Const(0), Operand::Reg(0)],
            vec![Operand::Reg(2), Operand::Reg(1)],
        ];
        let one = shape_of(&record(&[("x", Value::Null)]));
        let two = shape_of(&record(&[("x", Value::Null), ("y", Value::Null)]));
        let mut sites = vec![0; 12];
        (sites[0], sites[7], sites[9]) = (u64::from(one), found(two, 0), found(two, 1));
        for mode in [Mode::Walked, Mode::WalkedAudited] {
            let (code, rows) = load(&module(f.clone()), Rule::Every, mode);
            let mut frame = vec![Value::Null; 8];
            frame[0] = Value::Int(5);
            let mut host = Recording {
                sites: sites.clone(),
                // Both fields once, in the turn that the map is the literal's in.
                quick_returns: vec![(1, Some((7, Value::Int(5)))), (1, None)],
                quick_adds: Some((9, 1, "y")),
                ..Recording::default()
            };
            let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            assert_eq!(host.quick_calls, [7, 9], "{mode:?}");
            assert_eq!(ctx.flags & Context::LEFT_ON_A_GUESS, 0, "{mode:?}");
            assert_eq!(stop, Stop::At(12), "{mode:?}");
            assert_eq!(frame[2].repr(), "[20, {x: 5, y: 3}]", "{mode:?}");
        }
    }

    /// `fn(n) { m = {x: n}; m.y = n; t = 0; for i in 0..4 { t += m.x }; return t }`. The
    /// first version of a body has the way that asks the runtime for `m.y = n` in it, and
    /// nobody ran that yet. What it leaves is a map of another shape than the literal's,
    /// so the loop's head, which is made from that way, may not wait for the literal's.
    #[test]
    fn a_map_with_a_key_more_is_not_its_literals_in_the_loop_behind_it() {
        let mut f = function(
            8,
            1,
            vec![
                Instr::abc(Op::MAPOF, 1, 0, 0),
                Instr::abc(Op::SETFIELD, 1, 1, 0),
                Instr::asbx(Op::LOADINT, 2, 0),
                Instr::asbx(Op::LOADINT, 3, 0),
                Instr::asbx(Op::LOADINT, 4, 4),
                Instr::asbx(Op::LOADINT, 5, 1),
                Instr::asbx(Op::FORPREP, 3, 4),
                steps(1, 1),
                Instr::abc(Op::GETFIELD, 7, 1, 0),
                Instr::abc(Op::ADD, 2, 2, 7),
                Instr::asbx(Op::FORLOOP, 3, -4),
                Instr::abc(Op::LISTOF, 2, 1, 0),
                Instr::abc(Op::RET, 2, 0, 0),
            ],
        );
        f.constants = vec![Constant::Str("x".into()), Constant::Str("y".into())];
        f.lists = vec![
            vec![Operand::Const(0), Operand::Reg(0)],
            vec![Operand::Reg(2), Operand::Reg(1)],
        ];
        let one = shape_of(&record(&[("x", Value::Null)]));
        let two = shape_of(&record(&[("x", Value::Null), ("y", Value::Null)]));
        let mut sites = vec![0; 12];
        (sites[0], sites[1], sites[8]) = (u64::from(one), found(two, 1), found(two, 0));
        for mode in [Mode::Walked, Mode::WalkedAudited] {
            let (code, rows) = load(&module(f.clone()), Rule::Every, mode);
            let mut frame = vec![Value::Null; 8];
            frame[0] = Value::Int(5);
            let mut host = Recording {
                sites: sites.clone(),
                quick_returns: vec![(1, None)],
                quick_adds: Some((1, 1, "y")),
                ..Recording::default()
            };
            let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            assert_eq!(ctx.flags & Context::LEFT_ON_A_GUESS, 0, "{mode:?}");
            assert_eq!(stop, Stop::At(12), "{mode:?}");
            assert_eq!(host.quick_calls, [1], "{mode:?}: the key, and no field");
            // This host gives a new key 0, whatever is written.
            assert_eq!(frame[2].repr(), "[20, {x: 5, y: 0}]", "{mode:?}");
        }
    }

    /// `fn(l, n) { o = {v: l, w: [n]}; y = o.w; o = [n]; return y }`. The map goes when its
    /// register gets the list, and it was all that held what `y` is lent. So `y` holds it
    /// before that: a body that let it go would have to leave there, in every call.
    #[test]
    fn what_is_read_out_of_a_map_outlives_it() {
        let mut f = function(
            5,
            2,
            vec![
                Instr::abc(Op::LISTOF, 4, 1, 0),
                Instr::abc(Op::MAPOF, 2, 0, 0),
                Instr::abc(Op::GETFIELD, 3, 2, 1),
                Instr::abc(Op::LISTOF, 2, 1, 0),
                Instr::abc(Op::RET, 3, 0, 0),
            ],
        );
        f.constants = vec![Constant::Str("v".into()), Constant::Str("w".into())];
        let (reg, konst) = (Operand::Reg, Operand::Const);
        f.lists = vec![vec![konst(0), reg(0), konst(1), reg(4)], vec![reg(1)]];
        let shape = shape_of(&record(&[("v", Value::Null), ("w", Value::Null)]));
        for mode in [Mode::Walked, Mode::WalkedAudited] {
            let (code, rows) = load(&module(f.clone()), Rule::Every, mode);
            let l = list_of(ints(&[1]));
            let mut frame = vec![Value::Null; 5];
            (frame[0], frame[1]) = (l.clone(), Value::Int(7));
            let mut host = Recording {
                sites: vec![0, u64::from(shape), 0, 0, 0],
                ..Recording::default()
            };
            let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            assert_eq!(ctx.flags & Context::LEFT_ON_A_GUESS, 0, "{mode:?}");
            assert_eq!((stop, &*frame[3].repr()), (Stop::At(4), "[7]"), "{mode:?}");
            assert_eq!(holders(&frame[3]), 1, "{mode:?}: the map is gone");
            assert_eq!(frame[2].repr(), "[7]", "{mode:?}");
            assert!(host.quick_calls.is_empty() && host.clear_calls.is_empty());
        }
    }

    /// `fn(o, i) { x = o.l; if i { t = x[i] }; y = o.l; return y }`. The runtime finds the
    /// field the first time, and doesn't say where it lies. Only the way through the `if`
    /// asks what the value is. Behind both it is that value still, so the second read asks
    /// nobody: it has it.
    #[test]
    fn what_one_of_two_ways_asked_for_its_kind_is_the_same_value_behind_both() {
        let mut f = function(
            5,
            2,
            vec![
                Instr::abc(Op::GETFIELD, 2, 0, 0),
                Instr::asbx(Op::TESTN, 1, 2),
                Instr::abc(Op::GETINDEX, 3, 2, 1),
                Instr::abc(Op::NOP, 0, 0, 0),
                Instr::abc(Op::GETFIELD, 4, 0, 0),
                Instr::abc(Op::RET, 4, 0, 0),
            ],
        );
        f.constants = vec![Constant::Str("l".into())];
        for mode in [Mode::Walked, Mode::WalkedAudited] {
            let (code, rows) = load(&module(f.clone()), Rule::Every, mode);
            for i in [Value::Null, Value::Int(1)] {
                let l = list_of(ints(&[4, 5]));
                let o = record(&[("l", l.clone())]);
                let mut frame = vec![o, i.clone(), Value::Null, Value::Null, Value::Null];
                let mut host = Recording {
                    quick_returns: vec![(1, Some((2, l.clone())))],
                    ..Recording::default()
                };
                let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
                let said = format!("{mode:?}, {}", i.repr());
                assert_eq!(ctx.flags & Context::LEFT_ON_A_GUESS, 0, "{said}");
                assert_eq!((stop, &*frame[4].repr()), (Stop::At(5), "[4, 5]"), "{said}");
                assert_eq!(
                    host.quick_calls,
                    [0],
                    "{said}: the first read, and no other"
                );
            }
        }
    }

    #[test]
    fn a_field_is_read_and_written_where_it_lies_once_its_site_knows_the_maps_shape() {
        for mode in [
            Mode::Promoted,
            Mode::Frame,
            Mode::Checked,
            Mode::Walked,
            Mode::WalkedAudited,
        ] {
            let (code, rows) = load(&sum_fields(), Rule::Loops, mode);
            for in_its_block in [false, true] {
                let m = record(&[("x", Value::float(2.5)), ("y", Value::Int(0))]);
                let m = if in_its_block { whole(&m) } else { m };
                let shape = shape_of(&m);
                assert_ne!(shape, cigscript::shape::NONE);
                let mut frame = summing_fields(m.clone(), Value::Int(0), 0);
                // The `getfield` found `x` at place 0 of this shape before,
                // and the `setfield` found `y` at place 1.
                let mut sites = vec![0; 256];
                sites[6] = found(shape, 0);
                sites[8] = found(shape, 1);
                let mut host = Recording {
                    sites,
                    ..Recording::default()
                };
                let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
                assert_eq!(stop, Stop::At(10), "{mode:?}");
                assert!(
                    matches!(frame[1], Value::Float(v) if v.get() == 10.0),
                    "{mode:?}: {}",
                    frame[1].repr()
                );
                assert_eq!(field(&m, "y"), "10.0", "{mode:?}: the last total, in place");
                assert_eq!(field(&m, "x"), "2.5", "{mode:?}");
                assert_eq!(ctx.steps_left, 996, "{mode:?}");
                // Four reads and four writes, and nothing was asked.
                assert!(host.fields_calls.is_empty(), "{mode:?}");
                assert!(
                    host.quick_calls.is_empty(),
                    "{mode:?}: {:?}",
                    host.quick_calls
                );
                assert!(host.again_calls.is_empty() && host.run_calls.is_empty());
            }
        }
    }

    /// `fn(n) { m = {x: n, y: n}; t = 0; for i in 0..4 { t += m.x; m.y = t }; return t }`,
    /// entered at the loop with a map that somebody else made. Nobody but the literal gives
    /// that register a map as far as anybody can say, so the body holds it to the literal's
    /// shape. Whoever made it, it's read and written where that one's fields lie if its
    /// values are there. One that has them elsewhere says so by its word, which is another
    /// one then. The body leaves it to the bytecode, as it does one of another shape.
    #[test]
    fn a_map_with_a_literals_shape_and_its_values_elsewhere_is_none_of_the_literals() {
        let mut f = function(
            8,
            1,
            vec![
                Instr::abc(Op::MAPOF, 1, 0, 0),
                Instr::asbx(Op::LOADINT, 2, 0),
                Instr::asbx(Op::LOADINT, 3, 0),
                Instr::asbx(Op::LOADINT, 4, 4),
                Instr::asbx(Op::LOADINT, 5, 1),
                Instr::asbx(Op::FORPREP, 3, 5),
                steps(1, 1),
                Instr::abc(Op::GETFIELD, 7, 1, 0),
                Instr::abc(Op::ADD, 2, 2, 7),
                Instr::abc(Op::SETFIELD, 1, 1, 2),
                Instr::asbx(Op::FORLOOP, 3, -5),
                Instr::abc(Op::RET, 2, 0, 0),
            ],
        );
        f.constants = vec![Constant::Str("x".into()), Constant::Str("y".into())];
        let (reg, konst) = (Operand::Reg, Operand::Const);
        f.lists = vec![vec![konst(0), reg(0), konst(1), reg(0)]];
        let grown = || record(&[("x", Value::Int(5)), ("y", Value::Null)]);
        let another = || record(&[("y", Value::Int(5)), ("x", Value::Int(6))]);
        for mode in [Mode::Walked, Mode::WalkedAudited] {
            let (code, rows) = load(&module(f.clone()), Rule::Every, mode);
            for (what, m, goes_on) in [
                ("elsewhere", grown(), false),
                ("behind its head", whole(&grown()), true),
                ("of another shape", another(), false),
                (
                    "of another shape, behind its head",
                    whole(&another()),
                    false,
                ),
            ] {
                let mut frame = vec![Value::Null; 8];
                (frame[1], frame[2]) = (m.clone(), Value::Int(0));
                for (r, n) in [(3, 0), (4, 4), (5, 1), (6, 0)] {
                    frame[r] = Value::Int(n);
                }
                let mut host = Recording {
                    sites: vec![u64::from(shape_of(&grown()))],
                    ..Recording::default()
                };
                let (stop, ctx) = enter(&code, &rows, 6, &mut frame, 100, &mut host);
                let guessed = ctx.flags & Context::LEFT_ON_A_GUESS != 0;
                assert_eq!(guessed, !goes_on, "{mode:?}, {what}");
                assert!(host.quick_calls.is_empty(), "{mode:?}, {what}");
                if goes_on {
                    assert_eq!(stop, Stop::At(11), "{mode:?}, {what}");
                    assert_eq!(frame[2].repr(), "20", "{mode:?}, {what}");
                    assert_eq!(m.repr(), "{x: 5, y: 20}", "{mode:?}, {what}");
                } else {
                    // Where the loop begins.
                    assert_eq!(stop, Stop::At(6), "{mode:?}, {what}");
                    assert_eq!(frame[2].repr(), "0", "{mode:?}, {what}");
                }
            }
        }
    }

    /// `fn(n) { m = {x: n, y: n}; l = [m, m]; t = 0; for i in 0..2 { o = l[i]; o?.q; t += o.x };
    /// return t }`, entered at the loop with a list of somebody else's maps. They have the
    /// literal's shape and their values elsewhere. The question for `q` looks into the map
    /// and says nothing of its shape. The one for `x` finds it known, and holds it to the
    /// literal's by its whole word too: where its values lay the old ones are still.
    #[test]
    fn a_map_that_was_looked_into_is_held_to_a_literal_by_its_whole_word() {
        let mut f = function(
            10,
            1,
            vec![
                Instr::abc(Op::MAPOF, 1, 0, 0),
                Instr::abc(Op::LISTOF, 2, 1, 0),
                Instr::asbx(Op::LOADINT, 3, 0),
                Instr::asbx(Op::LOADINT, 4, 0),
                Instr::asbx(Op::LOADINT, 5, 2),
                Instr::asbx(Op::LOADINT, 6, 1),
                Instr::asbx(Op::FORPREP, 4, 7),
                steps(1, 1),
                Instr::abc(Op::GETINDEX, 8, 2, 7),
                Instr::abc(Op::GETFIELD, 9, 8, 2),
                Instr::abc(Op::NOP, 1, 0, 0),
                Instr::abc(Op::GETFIELD, 9, 8, 0),
                Instr::abc(Op::ADD, 3, 3, 9),
                Instr::asbx(Op::FORLOOP, 4, -7),
                Instr::abc(Op::RET, 3, 0, 0),
            ],
        );
        f.constants = ["x", "y", "q"].map(|k| Constant::Str(k.into())).into();
        let (reg, konst) = (Operand::Reg, Operand::Const);
        f.lists = vec![
            vec![konst(0), reg(0), konst(1), reg(0)],
            vec![reg(1), reg(1)],
        ];
        // Its first value lay in the block until the second came.
        let grown = || {
            let mut map = cigscript::shape::Entries::with_capacity(1);
            map.add_field("x", Value::Int(5));
            map.add_field("y", Value::Null);
            map.add_field("x", Value::Int(6));
            Value::record(map)
        };
        for mode in [Mode::Walked, Mode::WalkedAudited] {
            let (code, rows) = load(&module(f.clone()), Rule::Every, mode);
            for (m, goes_on) in [(grown(), false), (whole(&grown()), true)] {
                let mut frame = vec![Value::Null; 10];
                frame[2] = list_of(vec![m.clone(), m.clone()]);
                for (r, n) in [(3, 0), (4, 0), (5, 2), (6, 1), (7, 0)] {
                    frame[r] = Value::Int(n);
                }
                let mut host = Recording {
                    sites: std::iter::once(u64::from(shape_of(&m)))
                        .chain([0; 14])
                        .collect(),
                    quick_returns: vec![(1, Some((9, Value::Null))); 2],
                    ..Recording::default()
                };
                let (stop, ctx) = enter(&code, &rows, 7, &mut frame, 100, &mut host);
                let guessed = ctx.flags & Context::LEFT_ON_A_GUESS != 0;
                assert_eq!(guessed, !goes_on, "{mode:?} {goes_on}: {stop:?}");
                let (at, total) = if goes_on { (14, "12") } else { (11, "0") };
                assert_eq!(stop, Stop::At(at), "{mode:?} {goes_on}");
                assert_eq!(frame[3].repr(), total, "{mode:?} {goes_on}");
            }
        }
    }

    /// `fn(m) { t = m.x; m.x = t; return m }`. The site met maps of other shapes, and the
    /// row of the table where this map's would be is the site's, but another shape's: two
    /// shapes can have one row. The runtime reads the field and learns nothing. So nobody
    /// knows where it lies, and the body may not write there.
    #[test]
    fn a_row_of_another_shape_says_nothing_of_where_a_field_lies() {
        let mut f = function(
            2,
            1,
            vec![
                Instr::abc(Op::GETFIELD, 1, 0, 0),
                Instr::abc(Op::SETFIELD, 0, 0, 1),
                Instr::abc(Op::RET, 0, 0, 0),
            ],
        );
        f.constants = vec![Constant::Str("x".into())];
        for mode in [Mode::Walked, Mode::WalkedAudited] {
            let (code, rows) = load(&module(f.clone()), Rule::Every, mode);
            let m = record(&[("x", Value::Int(1)), ("y", Value::Int(7))]);
            let shape = shape_of(&m);
            let mut host = Recording {
                sites: vec![found(shape + 1, 1); 256],
                ways: vec![0; 2 * WAYS],
                quick_returns: vec![(1, Some((1, Value::Int(1))))],
                ..Recording::default()
            };
            let site = std::ptr::from_ref(&host.sites[0]) as u64;
            let row = way_at(shape, site) / 8;
            host.ways[row..row + 2].copy_from_slice(&[site, found(shape + 2, 1)]);
            let mut frame = vec![m.clone(), Value::Null];
            let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            // The row was this site's: the cells lie where they lay.
            assert_eq!(std::ptr::from_ref(&host.sites[0]) as u64, site);
            assert_eq!(host.quick_calls, [0], "{mode:?}");
            assert_ne!(ctx.flags & Context::LEFT_ON_A_GUESS, 0, "{mode:?}");
            assert_eq!(stop, Stop::At(1), "{mode:?}");
            assert_eq!(m.repr(), "{x: 1, y: 7}", "{mode:?}");
        }
    }

    /// `fn(m) { return m.x }`, whose site has met no map: it keeps a zero. A map of data that
    /// nobody asked for its shape has none, and that is no zero in its word. Else the two
    /// would be one, and the body would take the map's first value for the field.
    #[test]
    fn a_site_that_has_met_no_map_knows_none_without_a_shape() {
        let mut f = function(
            2,
            1,
            vec![
                Instr::abc(Op::GETFIELD, 1, 0, 0),
                Instr::abc(Op::RET, 1, 0, 0),
            ],
        );
        f.constants = vec![Constant::Str("x".into())];
        for mode in [Mode::Walked, Mode::WalkedAudited] {
            let (code, rows) = load(&module(f.clone()), Rule::Every, mode);
            // With its values behind its head, and elsewhere.
            for room in [2, 0] {
                let mut map = cigscript::shape::Entries::unshaped(room);
                map.insert("y".into(), Value::Int(1));
                map.insert("x".into(), Value::Int(2));
                assert_eq!(map.shape(), cigscript::shape::NONE);
                let mut frame = vec![Value::record(map), Value::Null];
                let mut host = Recording {
                    quick_returns: vec![(1, Some((1, Value::Int(2))))],
                    ..Recording::default()
                };
                let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
                assert_eq!(
                    host.quick_calls,
                    [0],
                    "{mode:?} {room}: the runtime is asked"
                );
                assert_eq!(frame[1].repr(), "2", "{mode:?} {room}: {stop:?}");
            }
        }
    }

    #[test]
    fn a_field_whose_site_has_not_seen_the_maps_shape_is_the_runtimes_to_find() {
        let (code, rows) = load(&sum_fields(), Rule::Loops, Mode::Promoted);
        let m = record(&[("x", Value::float(2.5)), ("y", Value::Int(0))]);
        let shape = shape_of(&m);
        let mut frame = summing_fields(m.clone(), Value::Int(0), 0);
        // The cells are zero: no shape. The runtime runs each field
        // instruction where the frame stands (scripted: the read puts
        // 2.5 in `R6`; the write is said to be done), and that is no
        // failed guess.
        let turn = |n: usize| -> Vec<(u32, Option<(u32, Value)>)> {
            (0..n)
                .flat_map(|_| [(1, Some((6, Value::float(2.5)))), (1, None)])
                .collect()
        };
        let mut host = Recording {
            quick_returns: turn(4),
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(10));
        assert_eq!(host.quick_calls, vec![6, 8, 6, 8, 6, 8, 6, 8]);
        assert!(host.again_calls.is_empty(), "{:?}", host.again_calls);
        assert!(matches!(frame[1], Value::Float(v) if v.get() == 10.0));
        // A site that knows another shape is no better off: the same
        // fields in another order are another map to it.
        let other = record(&[("y", Value::Int(0)), ("x", Value::float(2.5))]);
        assert_ne!(shape_of(&other), shape);
        let mut frame = summing_fields(other, Value::Int(0), 3);
        let mut sites = vec![0; 256];
        sites[6] = found(shape, 0);
        sites[8] = found(shape, 1);
        let mut host = Recording {
            quick_returns: turn(1),
            sites,
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(10));
        assert_eq!(host.quick_calls, vec![6, 8]);
    }

    /// What the runtime keeps when the cell at `site` is written over that knew
    /// the field at `place` of maps of `shape`.
    fn kept_of(ways: &mut Vec<u64>, site: &u64, shape: u32, place: u16) {
        ways.resize(2 * WAYS, 0);
        let site = std::ptr::from_ref(site) as u64;
        let row = way_at(shape, site) / 8;
        ways[row..row + 2].copy_from_slice(&[site, found(shape, place)]);
    }

    /// A site that met a map of another shape last looks for this one's in the
    /// table of those it met before, unless a run saw it meet one shape alone.
    #[test]
    fn a_field_is_found_where_it_was_in_a_map_of_a_shape_met_before() {
        let m = sum_fields();
        let of_x = record(&[("x", Value::float(2.5)), ("y", Value::Int(0))]);
        let shape = shape_of(&of_x);
        let saw = |several: bool| {
            let keys = |names: [&str; 2]| names.map(str::to_string).to_vec();
            let mut shapes = vec![keys(["x", "y"])];
            shapes.extend(several.then(|| keys(["y", "x"])));
            let field = Seen::Field {
                shapes,
                more: false,
            };
            profile_of(0, vec![(6, field.clone()), (8, field)])
        };
        let (several, one) = (saw(true), saw(false));
        for (seen, looks) in [(Some(&several), true), (None, true), (Some(&one), false)] {
            for mode in [Mode::Promoted, Mode::Audited] {
                let (code, rows) = load_from(&m, Rule::Loops, mode, seen);
                // Both sites met maps of another shape last.
                let sites = vec![found(shape + 1, 1); 256];
                let mut ways = Vec::new();
                for (pc, place) in [(6, 0), (8, 1)] {
                    kept_of(&mut ways, &sites[pc], shape, place);
                }
                let turn = [(1, Some((6, Value::float(2.5)))), (1, None)];
                let mut host = Recording {
                    sites,
                    ways,
                    quick_returns: if looks { Vec::new() } else { turn.to_vec() },
                    ..Recording::default()
                };
                let mut frame = summing_fields(of_x.clone(), Value::Int(0), 3);
                let (stop, _) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
                assert_eq!(stop, Stop::At(10), "{mode:?}");
                assert_eq!(frame[1].repr(), "2.5", "{mode:?}");
                let asked: &[u32] = if looks { &[] } else { &[6, 8] };
                assert_eq!(host.quick_calls, asked, "{mode:?} {looks}");
            }
        }
        // A row of another site, or for another shape, is nobody's here.
        let (code, rows) = load_from(&m, Rule::Loops, Mode::Promoted, Some(&several));
        for (what, off_by, for_shape) in [("site", 8, shape), ("shape", 0, shape + 1)] {
            let mut host = Recording {
                sites: vec![0; 256],
                ways: vec![0; 2 * WAYS],
                quick_returns: vec![(1, Some((6, Value::float(2.5)))), (1, None)],
                ..Recording::default()
            };
            for (pc, place) in [(6, 0), (8, 1)] {
                let site = std::ptr::from_ref(&host.sites[pc]) as u64;
                let row = way_at(shape, site) / 8;
                host.ways[row] = site + off_by;
                host.ways[row + 1] = found(for_shape, place);
            }
            let mut frame = summing_fields(of_x.clone(), Value::Int(0), 3);
            let (stop, _) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
            assert_eq!(stop, Stop::At(10), "{what}");
            assert_eq!(host.quick_calls, [6, 8], "{what}");
        }
    }

    /// An object with no field has a shape, which machine code finds, and no
    /// place a field lies at for the runtime to give. No site knows a field of
    /// it, so each one is the runtime's, and an audited body goes on.
    #[test]
    fn an_object_with_no_field_is_no_defect() {
        for mode in ONE_BY_ONE {
            let (code, rows) = load(&sum_fields(), Rule::Loops, mode);
            let empty = Value::record(cigscript::shape::Entries::new());
            assert_ne!(shape_of(&empty), cigscript::shape::NONE);
            // Two turns: the second finds it in view, where a mode keeps views.
            let mut frame = summing_fields(empty, Value::Int(0), 2);
            let read = (1, Some((6, Value::Int(3))));
            let mut host = Recording {
                quick_returns: vec![read.clone(), (1, None), read, (1, None)],
                ..Recording::default()
            };
            let (stop, _) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
            assert_eq!(stop, Stop::At(10), "{mode:?}");
            assert_eq!(host.quick_calls, [6, 8, 6, 8], "{mode:?}");
        }
    }

    #[test]
    fn what_a_field_form_does_not_cover_is_the_runtimes_and_then_the_interpreters() {
        let (code, rows) = load(&sum_fields(), Rule::Loops, Mode::Promoted);
        let sites = |shape: u32| {
            let mut cells = vec![0; 256];
            cells[6] = found(shape, 0);
            cells[8] = found(shape, 1);
            cells
        };
        // A list in the field: it is shared. The add of it is the
        // interpreter's, scripted to leave the loop.
        let list = list_of(ints(&[4]));
        let m = record(&[("x", list.clone()), ("y", Value::Int(0))]);
        let mut frame = summing_fields(m.clone(), Value::Int(0), 3);
        let mut host = Recording {
            again_returns: vec![Stop::At(10)],
            sites: sites(shape_of(&m)),
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(10));
        assert_eq!(holders(&list), 3, "this test, the map and the register");
        assert_eq!((host.quick_calls, host.again_calls), (vec![7], vec![7]));
        // A string where the write goes: the runtime frees it.
        let m = record(&[("x", Value::float(1.0)), ("y", Value::Str("old".into()))]);
        let mut frame = summing_fields(m.clone(), Value::Int(0), 3);
        let mut host = Recording {
            quick_returns: vec![(1, None)],
            sites: sites(shape_of(&m)),
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(10));
        assert_eq!(
            host.quick_calls,
            vec![8],
            "the write alone: the read was inline"
        );
        // No shape (a key was taken out of the map): nothing is in
        // view, and each field is the runtime's.
        let mut entries = cigscript::shape::Entries::new();
        for (name, value) in [
            ("z", Value::Null),
            ("x", Value::float(1.0)),
            ("y", Value::Int(0)),
        ] {
            entries.add_field(name, value);
        }
        entries.shift_remove("z");
        assert_eq!(entries.shape(), cigscript::shape::NONE);
        let mut frame = summing_fields(Value::record(entries), Value::Int(0), 3);
        let mut host = Recording {
            quick_returns: vec![(1, Some((6, Value::float(1.0)))), (1, None)],
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(10));
        assert_eq!(host.quick_calls, vec![6, 8]);
        // What is no map at all: the runtime does nothing, and the
        // interpreter raises its error.
        let mut frame = summing_fields(Value::Int(3), Value::Int(0), 3);
        let mut host = Recording {
            again_returns: vec![Stop::Raised(6)],
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::Raised(6));
        assert_eq!((host.quick_calls, host.again_calls), (vec![6], vec![6]));
    }

    /// `for i in 0..4 { work }` over a function's registers: `R0` holds
    /// rows, `R1` a number, `R2` what the work leaves, and `R6` is `i`;
    /// `R7` to `R9` are the work's own. The work starts at pc 6, and the
    /// loop goes on at the return, whose pc comes with it.
    fn over_rows(work: Vec<Instr>, constants: Vec<Constant>) -> (Module, u32) {
        let mut code = vec![
            Instr::asbx(Op::LOADINT, 2, 0),
            Instr::asbx(Op::LOADINT, 3, 0),
            Instr::asbx(Op::LOADINT, 4, 4),
            Instr::asbx(Op::LOADINT, 5, 1),
        ];
        let n = work.len() as i16;
        code.push(Instr::asbx(Op::FORPREP, 3, n + 2));
        code.push(steps(1, 1));
        code.extend(work);
        code.push(Instr::asbx(Op::FORLOOP, 3, -(n + 2)));
        let end = code.len() as u32;
        code.push(Instr::abc(Op::RET, 2, 0, 0));
        let mut f = function(10, 2, code);
        f.constants = constants;
        (module(f), end)
    }

    fn names(names: &[&str]) -> Vec<Constant> {
        let name = |n: &&str| Constant::Str(n.to_string());
        names.iter().map(name).collect()
    }

    /// `R(a) = R(b)[R(c)]`, and the `nop` that carries a position.
    fn index(a: u8, b: u8, c: u8) -> [Instr; 2] {
        [
            Instr::abc(Op::GETINDEX, a, b, c),
            Instr::abc(Op::NOP, 0, 0, 0),
        ]
    }

    /// The frame of [`over_rows`] at the loop's start, turn `i`, with a
    /// mark in each register that is the work's own.
    fn at_rows(rows: &Value, k: i64, i: i64) -> Vec<Value> {
        let mut frame = vec![rows.clone(), Value::Int(k), Value::Int(0)];
        frame.extend(ints(&[i, 4, 1, i, 77, 88, 99]));
        frame
    }

    /// Site cells, with each field instruction in `at` having found its
    /// field at that place of `map`'s shape.
    fn knowing(map: &Value, at: &[(usize, u16)]) -> Vec<u64> {
        let mut cells = vec![0; 256];
        for (pc, place) in at {
            cells[*pc] = found(shape_of(map), *place);
        }
        cells
    }

    /// Machine code found the views by itself: the runtime was asked for none,
    /// but by an audited body, which asks at every use. For so many of a list,
    /// of a map, and of one inside another.
    fn views_asked(host: &Recording, mode: Mode, audited: (usize, usize, usize), said: &str) {
        let want = match mode {
            Mode::Audited => audited,
            _ => (0, 0, 0),
        };
        assert_eq!(views(host, said), want, "{said}, {mode:?}");
    }

    /// The same, where it is no matter how often an audited body asks.
    fn found_by_itself(host: &Recording, mode: Mode, said: &str) {
        let asked = views(host, said);
        assert!(
            mode == Mode::Audited || asked == (0, 0, 0),
            "{said}: {asked:?}"
        );
    }

    /// How often the runtime was asked for a view of a list, of a map, and of
    /// one inside another. It was asked for nothing else.
    fn views(host: &Recording, said: &str) -> (usize, usize, usize) {
        assert!(
            host.quick_calls.is_empty(),
            "{said}: {:?}",
            host.quick_calls
        );
        assert!(host.again_calls.is_empty() && host.run_calls.is_empty());
        (
            host.list_calls.len(),
            host.fields_calls.len(),
            host.look_calls.len(),
        )
    }

    /// The modes that make a body one instruction after the other. How often one asks
    /// the runtime, for what, and what a register has that nobody reads any more is
    /// said of these: a body made from a picture ([`Mode::Walked`]) does either
    /// where it has to.
    const ONE_BY_ONE: [Mode; 4] = [Mode::Promoted, Mode::Audited, Mode::Frame, Mode::Checked];

    /// The others. They ask the runtime to do an instruction in place where the old
    /// ones have it run that one again.
    fn is_walked(mode: Mode) -> bool {
        matches!(mode, Mode::Walked | Mode::WalkedAudited)
    }

    /// Those of them that call a function by its body.
    const ONE_BY_ONE_CALLING: [Mode; 3] = [Mode::Promoted, Mode::Audited, Mode::Frame];

    const EACH: [Mode; 6] = [
        Mode::Promoted,
        Mode::Audited,
        Mode::Frame,
        Mode::Checked,
        Mode::Walked,
        Mode::WalkedAudited,
    ];

    #[test]
    fn a_row_is_read_and_written_where_it_lies() {
        // `total = total + rows[k].x; rows[k].y = total`.
        let mut work = index(7, 0, 1).to_vec();
        work.push(Instr::abc(Op::GETFIELD, 8, 7, 0));
        work.push(Instr::abc(Op::ADD, 2, 2, 8));
        work.extend(index(7, 0, 1));
        work.push(Instr::abc(Op::SETFIELD, 7, 1, 2));
        let (m, end) = over_rows(work, names(&["x", "y"]));
        for mode in EACH {
            let said = format!("{mode:?}");
            let (code, bodies) = load(&m, Rule::Every, mode);
            let row = record(&[("x", Value::Int(3)), ("y", Value::Null)]);
            let rows = list_of(vec![Value::Int(1), row.clone()]);
            let mut frame = at_rows(&rows, 1, 0);
            let mut host = Recording {
                sites: knowing(&row, &[(8, 0), (12, 1)]),
                ..Recording::default()
            };
            let (stop, _) = enter(&code, &bodies, 5, &mut frame, 1_000, &mut host);
            assert_eq!(stop, Stop::At(end), "{said}");
            assert_eq!(frame[2].repr(), "12", "{said}");
            assert_eq!(field(&row, "y"), "12", "{said}: written in the list");
            views_asked(&host, mode, (8, 0, 8), "eight uses");
            // No register took the row, so nobody holds it but the list
            // and this test.
            assert_eq!(frame[7].repr(), "77", "{said}");
            let Value::Map(held) = &row else {
                panic!("a map");
            };
            assert_eq!(cigscript::held::Held::strong_count(held), 2, "{said}");
        }
    }

    #[test]
    fn a_row_of_another_index_or_after_a_list_moved_is_looked_for_again() {
        // `total = total + rows[i].x`: each turn another row.
        let sum = |at: u8| {
            let mut work = index(7, 0, at).to_vec();
            work.push(Instr::abc(Op::GETFIELD, 8, 7, 0));
            work.push(Instr::abc(Op::ADD, 2, 2, 8));
            work
        };
        let rows = || -> Vec<Value> { (1..5).map(|x| record(&[("x", Value::Int(x))])).collect() };
        let (m, end) = over_rows(sum(6), names(&["x"]));
        for mode in ONE_BY_ONE {
            let (code, bodies) = load(&m, Rule::Every, mode);
            let rows = rows();
            let mut host = Recording {
                sites: knowing(&rows[0], &[(8, 0)]),
                ..Recording::default()
            };
            let mut frame = at_rows(&list_of(rows), 0, 0);
            let (stop, _) = enter(&code, &bodies, 5, &mut frame, 1_000, &mut host);
            assert_eq!((stop, frame[2].repr().as_str()), (Stop::At(end), "10"));
            views_asked(&host, mode, (4, 0, 4), "each");
        }
        // `rows[k].x`, and `rows.push(total)` in each turn: the first time the
        // runtime adds to the list, after which nothing is where it was.
        let mut work = sum(1);
        work.push(Instr::abc(Op::MOV, 8, 0, 0));
        work.push(Instr::abc(Op::MOV, 9, 2, 0));
        work.push(Instr::abc(Op::CALLM, 8, 1, 1));
        let (m, end) = over_rows(work, names(&["x", "push"]));
        for mode in ONE_BY_ONE {
            let (code, bodies) = load(&m, Rule::Every, mode);
            let rows = rows();
            let mut host = Recording {
                sites: knowing(&rows[0], &[(8, 0)]),
                ..Recording::default()
            };
            let list = list_of(rows);
            let mut frame = at_rows(&list, 2, 0);
            let (stop, _) = enter(&code, &bodies, 5, &mut frame, 1_000, &mut host);
            assert_eq!((stop, frame[2].repr().as_str()), (Stop::At(end), "12"));
            assert_eq!(host.push_calls.len(), 1);
            views_asked(&host, mode, (4, 0, 4), "pushed");
            assert_eq!(elements(&list)[4..], ["3", "6", "9", "12"]);
        }
    }

    #[test]
    fn a_walk_from_row_to_row_looks_for_each_by_what_the_last_one_said() {
        // `k = rows[k].next`: the index's register is the one written.
        let mut work = index(7, 0, 1).to_vec();
        work.push(Instr::abc(Op::GETFIELD, 1, 7, 0));
        let (m, end) = over_rows(work, names(&["next"]));
        for mode in EACH {
            let (code, bodies) = load(&m, Rule::Every, mode);
            let rows: Vec<Value> = [2, 3, 1, 0]
                .map(|n| record(&[("next", Value::Int(n))]))
                .to_vec();
            let mut host = Recording {
                sites: knowing(&rows[0], &[(8, 0)]),
                ..Recording::default()
            };
            let mut frame = at_rows(&list_of(rows), 0, 0);
            let (stop, _) = enter(&code, &bodies, 5, &mut frame, 1_000, &mut host);
            assert_eq!((stop, frame[1].repr().as_str()), (Stop::At(end), "0"));
            views_asked(&host, mode, (4, 0, 4), "a walk");
        }
    }

    #[test]
    fn a_list_in_a_list_is_read_and_written_where_it_lies() {
        // `total = total + grid[k][i]; grid[k][i] = total`.
        let mut work = index(7, 0, 1).to_vec();
        work.extend(index(8, 7, 6));
        work.push(Instr::abc(Op::ADD, 2, 2, 8));
        work.extend(index(7, 0, 1));
        work.extend([
            Instr::abc(Op::SETINDEX, 7, 6, 2),
            Instr::abc(Op::NOP, 0, 0, 0),
            Instr::abc(Op::NOP, 0, 0, 0),
        ]);
        let (m, end) = over_rows(work, vec![]);
        for mode in ONE_BY_ONE {
            let said = format!("{mode:?}");
            let (code, bodies) = load(&m, Rule::Every, mode);
            let row = list_of(ints(&[1, 2, 3, 4]));
            let grid = list_of(vec![list_of(ints(&[9])), row.clone()]);
            let mut frame = at_rows(&grid, 1, 0);
            let mut host = Recording::default();
            let (stop, _) = enter(&code, &bodies, 5, &mut frame, 1_000, &mut host);
            assert_eq!(stop, Stop::At(end), "{said}");
            assert_eq!(frame[2].repr(), "10", "{said}");
            assert_eq!(elements(&row), ["1", "3", "6", "10"], "{said}");
            views_asked(&host, mode, (8, 0, 8), "eight uses");
            // An index the row has no element at: the row is found, and the
            // two instructions run by themselves. The first gives the row
            // to a register, and the second's error is the interpreter's.
            let short = list_of(vec![Value::Null, list_of(ints(&[1, 2, 3]))]);
            let mut frame = at_rows(&short, 1, 3);
            let mut host = Recording {
                again_returns: vec![Stop::Raised(8)],
                ..Recording::default()
            };
            let (stop, _) = enter(&code, &bodies, 5, &mut frame, 1_000, &mut host);
            assert_eq!(stop, Stop::Raised(8), "{said}");
            assert_eq!(frame[7].repr(), "[1, 2, 3]", "{said}");
            assert_eq!((host.quick_calls, host.again_calls), (vec![8], vec![8]));
        }
    }

    #[test]
    fn a_value_of_a_row_that_owns_memory_is_shared() {
        // `last = rows[i].name`, then `last = grid[i][k]`.
        let mut named = index(7, 0, 6).to_vec();
        named.push(Instr::abc(Op::GETFIELD, 2, 7, 0));
        let mut celled = index(7, 0, 6).to_vec();
        celled.extend(index(2, 7, 1));
        let texts = ["a", "b", "c", "d"].map(text);
        let maps = texts
            .clone()
            .map(|t| record(&[("n", Value::Int(0)), ("name", t)]));
        let lists = texts.map(|t| list_of(vec![Value::Null, t]));
        let cells = knowing(&maps[0], &[(8, 1)]);
        for (work, rows) in [(named, maps.to_vec()), (celled, lists.to_vec())] {
            let (m, end) = over_rows(work, names(&["name"]));
            for mode in EACH {
                let (code, bodies) = load(&m, Rule::Every, mode);
                let mut frame = at_rows(&list_of(rows.clone()), 1, 0);
                let mut host = Recording {
                    sites: cells.clone(),
                    ..Recording::default()
                };
                let (stop, _) = enter(&code, &bodies, 5, &mut frame, 1_000, &mut host);
                assert_eq!((stop, frame[2].repr().as_str()), (Stop::At(end), "\"d\""));
                views_asked(&host, mode, (4, 0, 4), "shared");
                assert_eq!(frame[7].repr(), "77", "{mode:?}: no register took the row");
            }
        }
        // Into the list's own register: the value is shared before the list
        // goes, and the row with it.
        let mut work = index(7, 0, 1).to_vec();
        work.push(Instr::abc(Op::GETFIELD, 0, 7, 0));
        let (m, end) = over_rows(work, names(&["name"]));
        let (code, bodies) = load(&m, Rule::Every, Mode::Promoted);
        let mut frame = at_rows(&list_of(maps.to_vec()), 1, 3);
        drop(maps);
        let mut host = Recording {
            sites: cells,
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &bodies, 5, &mut frame, 1_000, &mut host);
        assert_eq!((stop, frame[0].repr().as_str()), (Stop::At(end), "\"b\""));
        assert_eq!(host.clear_calls, [0], "nobody else has the list");
    }

    #[test]
    fn what_an_access_does_not_cover_runs_as_the_instructions_by_themselves() {
        // `total = rows[k].x`, and `rows[k].x = total`.
        let mut read = index(7, 0, 1).to_vec();
        read.push(Instr::abc(Op::GETFIELD, 2, 7, 0));
        let mut write = index(7, 0, 1).to_vec();
        write.push(Instr::abc(Op::SETFIELD, 7, 0, 2));
        let row = |x: Value| record(&[("x", x), ("y", Value::Int(0))]);
        let other = record(&[("y", Value::Int(0)), ("x", Value::Int(5))]);
        let known = knowing(&row(Value::Int(1)), &[(8, 0)]);
        // As long as the number of the shape the site knows.
        let list = list_of(ints(&vec![7; shape_of(&row(Value::Null)) as usize]));
        for (why, work, rows, at) in [
            // The site knows another shape: the row goes to its register,
            // and the field is the runtime's to find.
            ("a shape", &read, vec![other], 8),
            // No row there, and what is there is no map.
            ("no row", &read, vec![], 6),
            ("a number", &read, vec![Value::Int(5)], 8),
            ("a list", &read, vec![list], 8),
            // The runtime frees what a write goes over.
            ("a text", &write, vec![row(text("old"))], 8),
        ] {
            let (m, end) = over_rows(work.clone(), names(&["x"]));
            let (code, bodies) = load(&m, Rule::Every, Mode::Promoted);
            let mut frame = at_rows(&list_of(rows), 0, 3);
            // What the runtime is left with it leaves to the interpreter,
            // which is scripted to end the loop.
            let mut host = Recording {
                sites: known.clone(),
                again_returns: vec![Stop::At(end)],
                ..Recording::default()
            };
            let (stop, _) = enter(&code, &bodies, 5, &mut frame, 1_000, &mut host);
            assert_eq!(stop, Stop::At(end), "{why}");
            let took = frame[7].repr() != "77";
            assert_eq!(took, why != "no row", "{why}: {}", frame[7].repr());
            assert_eq!(
                (host.quick_calls, host.again_calls),
                (vec![at], vec![at]),
                "{why}"
            );
        }
        // `total = rows[k][at[k]]`, with `at` in `R9`: a map where a list is
        // looked for, and an index on the way that is no int but has the
        // bits of one.
        let mut read_by = index(7, 0, 1).to_vec();
        read_by.extend(index(8, 9, 1));
        read_by.extend(index(2, 7, 8));
        for (why, what, at) in [
            ("a map", row(Value::Int(1)), Value::Int(0)),
            ("a float", list_of(ints(&[5])), Value::float(0.0)),
        ] {
            let (m, end) = over_rows(read_by.clone(), vec![]);
            let (code, bodies) = load(&m, Rule::Every, Mode::Promoted);
            let mut frame = at_rows(&list_of(vec![what.clone()]), 0, 3);
            frame[9] = list_of(vec![at]);
            let mut host = Recording {
                again_returns: vec![Stop::At(end)],
                ..Recording::default()
            };
            let (stop, _) = enter(&code, &bodies, 5, &mut frame, 1_000, &mut host);
            assert_eq!(stop, Stop::At(end), "{why}");
            assert_eq!(frame[7].repr(), what.repr(), "{why}");
            assert_eq!((host.quick_calls, host.again_calls), (vec![10], vec![10]));
        }
        // An index that is no int asks for nothing.
        let (m, end) = over_rows(read, names(&["x"]));
        let (code, bodies) = load(&m, Rule::Every, Mode::Promoted);
        let mut frame = at_rows(&list_of(vec![row(Value::Int(1))]), 0, 3);
        frame[1] = text("x");
        let mut host = Recording {
            again_returns: vec![Stop::At(end)],
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &bodies, 5, &mut frame, 1_000, &mut host);
        assert_eq!((stop, &host.quick_calls[..]), (Stop::At(end), &[6][..]));
        assert!(host.look_calls.is_empty(), "{:?}", host.look_calls);
    }

    /// `rows` as `(x)` one after another, each a record of its own.
    fn rows_of_x(xs: std::ops::Range<i64>) -> (Value, Vec<Value>) {
        let row = |x| record(&[("x", Value::Int(x)), ("y", Value::Null)]);
        let rows: Vec<Value> = xs.map(row).collect();
        (list_of(rows.clone()), rows)
    }

    /// How often `captured` is asked for: once a variable, and in an audited
    /// body once more at each of `uses`.
    fn asked_for(host: &Recording, variables: &[u32], uses: usize, mode: Mode, said: &str) {
        let want = match mode {
            Mode::Audited => variables.len() + uses,
            _ => variables.len(),
        };
        assert_eq!(
            host.captured_calls.len(),
            want,
            "{said}: {:?}",
            host.captured_calls
        );
        for up in variables {
            assert!(host.captured_calls.contains(up), "{said}: {up}");
        }
    }

    #[test]
    fn what_is_in_machine_registers_stays_there_over_a_call_that_is_seldom_made() {
        // In every turn of the loop outside ten floats start at `R1`. In
        // every turn of the loop inside each has a number of its own added,
        // and `a * i`, with an `a` that is a text, asks the runtime, by
        // `quick` or by `again`: all ten live over that. Then they are added
        // up. Nothing but calls that are seldom made lies between.
        let ten: Vec<u8> = (3..13).collect();
        let window = |at: u8, turns: i16| {
            [(at, 0), (at + 1, turns), (at + 2, 1)].map(|(r, n)| Instr::asbx(Op::LOADINT, r, n))
        };
        let mut code = vec![Instr::abx(Op::LOADK, 1, 0), Instr::abx(Op::LOADK, 2, 1)];
        code.extend(window(13, 2));
        code.push(Instr::asbx(Op::FORPREP, 13, 39));
        code.push(steps(1, 1));
        code.extend(window(17, 3));
        code.extend(ten.iter().map(|r| Instr::abc(Op::MUL, *r, 1, 1)));
        code.push(Instr::asbx(Op::FORPREP, 17, 13));
        code.push(steps(2, 1));
        code.extend(ten.iter().map(|r| Instr::abc(Op::ADDK, *r, *r, *r)));
        let times = code.len() as u32;
        code.push(Instr::abc(Op::MUL, 21, 0, 20));
        code.push(Instr::asbx(Op::FORLOOP, 17, -13));
        code.push(steps(1, 1));
        code.extend(ten.iter().map(|r| Instr::abc(Op::ADD, 2, 2, *r)));
        code.push(Instr::asbx(Op::FORLOOP, 13, -39));
        let end = code.len() as u32;
        code.push(Instr::abc(Op::RET, 2, 0, 0));
        let mut f = function(22, 1, code);
        // `R1` is a half, and the sum begins at nothing.
        let k = |i: u8| if i == 0 { 0.5 } else { f64::from(i) - 1.0 };
        f.constants = (0..13).map(|i| Constant::Float(k(i))).collect();
        let m = module(f);
        let one: f64 = ten.iter().map(|r| 0.25 + 3.0 * k(*r)).sum();
        let want = Value::float(2.0 * one).repr();
        for mode in EACH {
            for by_again in [false, true] {
                if by_again && is_walked(mode) {
                    // Where the runtime does nothing in place the body leaves there,
                    // with the ten in the frame: the first turn has added each once.
                    let (code, bodies) = load(&m, Rule::Every, mode);
                    let (mut frame, mut host) = (vec![Value::Null; 22], Recording::default());
                    frame[0] = Value::str("a");
                    let (stop, _) = enter(&code, &bodies, 0, &mut frame, 1_000, &mut host);
                    assert_eq!(stop, Stop::At(times), "{mode:?}");
                    assert_eq!(host.quick_calls, [times], "{mode:?}");
                    for r in &ten {
                        let has = Value::float(0.25 + k(*r)).repr();
                        assert_eq!(frame[usize::from(*r)].repr(), has, "{mode:?}: R{r}");
                    }
                    continue;
                }
                let said = format!("{mode:?}, {by_again}");
                let (code, bodies) = load(&m, Rule::Every, mode);
                let mut host = Recording::default();
                match by_again {
                    true => {
                        host.again_returns = vec![Stop::At(times + 1); 6];
                        host.again_writes = vec![(21, Value::Int(7)); 6];
                    }
                    false => host.quick_returns = vec![(1, Some((21, Value::Int(7)))); 6],
                }
                let mut frame = vec![Value::Null; 22];
                frame[0] = Value::str("a");
                let (stop, _) = enter(&code, &bodies, 0, &mut frame, 1_000, &mut host);
                assert_eq!(
                    (stop, frame[2].repr()),
                    (Stop::At(end), want.clone()),
                    "{said}"
                );
                let asked = (host.quick_calls.len(), host.again_calls.len());
                assert_eq!(asked, (6, if by_again { 6 } else { 0 }), "{said}");
                assert!(host.run_calls.is_empty(), "{said}");
            }
        }
    }

    #[test]
    fn a_captured_number_is_read_and_written_where_it_lies() {
        // `n = n + i; total = n`.
        let work = vec![
            Instr::abc(Op::GETUP, 7, 0, 0),
            Instr::abc(Op::ADD, 7, 7, 6),
            Instr::abc(Op::SETUP, 0, 7, 0),
            Instr::abc(Op::MOV, 2, 7, 0),
        ];
        let (m, end) = over_rows(work, vec![]);
        for mode in ONE_BY_ONE {
            for (n, want) in [(Value::Int(5), "11"), (Value::float(0.5), "6.5")] {
                let said = format!("{mode:?}, {}", n.repr());
                let (code, bodies) = load(&m, Rule::Every, mode);
                let mut frame = at_rows(&Value::Null, 0, 0);
                let mut host = Recording {
                    captures: vec![n],
                    ..Recording::default()
                };
                let (stop, _) = enter(&code, &bodies, 5, &mut frame, 1_000, &mut host);
                assert_eq!((stop, &*frame[2].repr()), (Stop::At(end), want), "{said}");
                assert_eq!(host.captures[0].repr(), want, "{said}");
                assert_eq!(views(&host, &said), (0, 0, 0), "{said}");
                asked_for(&host, &[0], 8, mode, &said);
            }
        }
    }

    #[test]
    fn a_captured_value_that_owns_memory_is_shared_and_written_from_a_picture() {
        // `s = text`, both captured: the register is shared the text. The write is
        // the runtime's, which has to know of a variable that gets something that
        // can hold others. A body made from a picture knows that a text can't.
        let (m, end) = over_rows(
            vec![
                Instr::abc(Op::GETUP, 7, 0, 0),
                Instr::abc(Op::SETUP, 1, 7, 0),
            ],
            vec![],
        );
        // `text = i`: what the variable holds has to be freed.
        let (over, over_end) = over_rows(vec![Instr::abc(Op::SETUP, 0, 6, 0)], vec![]);
        for mode in EACH {
            let said = format!("{mode:?}");
            let ran = |n| vec![(1, None); n];
            let (code, bodies) = load(&m, Rule::Every, mode);
            let mut host = Recording {
                captures: vec![Value::str("a"), Value::Null],
                quick_returns: ran(4),
                ..Recording::default()
            };
            let mut frame = at_rows(&Value::Null, 0, 0);
            let (stop, _) = enter(&code, &bodies, 5, &mut frame, 1_000, &mut host);
            let text = Value::str("a").repr().to_string();
            // A body made from a picture doesn't write a register that nobody reads.
            let left = match is_walked(mode) {
                true => "77",
                false => &text,
            };
            assert_eq!((stop, &*frame[7].repr()), (Stop::At(end), left), "{said}");
            assert_eq!(host.captures[0].repr(), text, "{said}");
            if is_walked(mode) {
                assert!(host.quick_calls.is_empty(), "{said}");
                assert_eq!(host.captures[1].repr(), text, "{said}");
                assert_eq!(holders(&host.captures[1]), 2, "{said}: the two variables'");
            } else {
                assert_eq!(host.quick_calls, [7; 4], "{said}");
            }
            assert!(host.again_calls.is_empty() && host.copy_calls.is_empty());

            let (code, bodies) = load(&over, Rule::Every, mode);
            let mut host = Recording {
                captures: vec![Value::str("a")],
                quick_returns: ran(4),
                ..Recording::default()
            };
            let mut frame = at_rows(&Value::Null, 0, 0);
            let (stop, _) = enter(&code, &bodies, 5, &mut frame, 1_000, &mut host);
            assert_eq!(stop, Stop::At(over_end), "{said}");
            if is_walked(mode) {
                assert!(host.quick_calls.is_empty(), "{said}");
                assert_eq!(host.captures[0].repr(), "3", "{said}: the last turn's");
                continue;
            }
            assert_eq!(host.quick_calls, [6; 4], "{said}");
            assert_eq!(host.captures[0].repr(), text, "{said}: not written over");
        }
    }

    /// `total = total + rows[INDEX].x` with `rows` the captured variable 0,
    /// where `index` puts INDEX in `R8`, and `after`.
    fn of_a_captured_list(index_in_r8: &[Instr], after: &[Instr]) -> (Module, u32, usize) {
        let mut work = vec![Instr::abc(Op::GETUP, 7, 0, 0)];
        work.extend(index_in_r8);
        work.extend(index(7, 7, 8));
        // The pc of the field's site: the work starts at 6.
        let field = 6 + work.len();
        work.push(Instr::abc(Op::GETFIELD, 8, 7, 0));
        work.push(Instr::abc(Op::ADD, 2, 2, 8));
        work.extend(after);
        let (m, end) = over_rows(work, names(&["x", "y"]));
        (m, end, field)
    }

    #[test]
    fn what_lies_in_a_captured_list_is_reached_from_the_variable() {
        // `rows[i].x`: no register takes the list or a row.
        let (m, end, site) = of_a_captured_list(&[Instr::abc(Op::MOV, 8, 6, 0)], &[]);
        for mode in ONE_BY_ONE {
            let said = format!("{mode:?}");
            let (code, bodies) = load(&m, Rule::Every, mode);
            let (list, rows) = rows_of_x(1..5);
            let mut host = Recording {
                captures: vec![list.clone()],
                sites: knowing(&rows[0], &[(site, 0)]),
                ..Recording::default()
            };
            let mut frame = at_rows(&Value::Null, 0, 0);
            let (stop, _) = enter(&code, &bodies, 5, &mut frame, 1_000, &mut host);
            assert_eq!((stop, &*frame[2].repr()), (Stop::At(end), "10"), "{said}");
            assert_eq!(frame[7].repr(), "77", "{said}");
            found_by_itself(&host, mode, &said);
            if mode != Mode::Audited {
                asked_for(&host, &[0], 0, mode, &said);
            }
        }
    }

    #[test]
    fn a_way_by_a_captured_index_ends_when_the_variable_is_written() {
        let by = [Instr::abc(Op::GETUP, 8, 1, 0)];
        // `n = n + 1` after the read: another row in each turn.
        let on = [
            Instr::abc(Op::GETUP, 8, 1, 0),
            Instr::asbx(Op::LOADINT, 9, 1),
            Instr::abc(Op::ADD, 8, 8, 9),
            Instr::abc(Op::SETUP, 1, 8, 0),
        ];
        for (after, want, n) in [(&on[..], "10", "4"), (&[], "4", "0")] {
            let (m, end, site) = of_a_captured_list(&by, after);
            for mode in EACH {
                let said = format!("{mode:?}, {want}");
                let (code, bodies) = load(&m, Rule::Every, mode);
                let (list, rows) = rows_of_x(1..5);
                let mut host = Recording {
                    captures: vec![list, Value::Int(0)],
                    sites: knowing(&rows[0], &[(site, 0)]),
                    ..Recording::default()
                };
                let mut frame = at_rows(&Value::Null, 0, 0);
                let (stop, _) = enter(&code, &bodies, 5, &mut frame, 1_000, &mut host);
                assert_eq!((stop, &*frame[2].repr()), (Stop::At(end), want), "{said}");
                assert_eq!(host.captures[1].repr(), n, "{said}");
                found_by_itself(&host, mode, &said);
            }
        }
    }

    #[test]
    fn a_function_that_is_called_may_write_a_captured_variable() {
        // `total = total + rows[k].x; f()`, and `f` puts another list in
        // `rows` in the second turn.
        let by = [Instr::abc(Op::MOV, 8, 1, 0)];
        let (m, end, site) = of_a_captured_list(&by, &[Instr::abc(Op::CALL, 9, 0, 0)]);
        // The checked build leaves a call to the VM.
        for mode in [Mode::Promoted, Mode::Audited, Mode::Frame] {
            let said = format!("{mode:?}");
            let (code, bodies) = load(&m, Rule::Every, mode);
            let ((list, rows), (other, _)) = (rows_of_x(1..5), rows_of_x(100..104));
            let call = site as u32 + 2;
            let mut host = Recording {
                captures: vec![list.clone()],
                sites: knowing(&rows[0], &[(site, 0)]),
                run_returns: vec![Stop::At(call + 1); 4],
                run_captures: vec![(0, list), (0, other)],
                ..Recording::default()
            };
            let mut frame = at_rows(&Value::Null, 2, 0);
            let (stop, _) = enter(&code, &bodies, 5, &mut frame, 1_000, &mut host);
            let total = (3 + 3 + 102 + 102).to_string();
            assert_eq!((stop, &frame[2].repr()), (Stop::At(end), &total), "{said}");
            assert_eq!(host.run_calls, [(call, call + 1); 4], "{said}");
            if mode != Mode::Audited {
                assert!(host.look_calls.is_empty(), "{said}: {:?}", host.look_calls);
                assert_eq!(host.captured_calls, [0], "{said}: the variable stays");
            }
        }
    }

    #[test]
    fn a_row_of_a_captured_list_stays_where_it_lies() {
        // `r = rows[i]; total = total + r.x; r.y = total`.
        let by = [Instr::abc(Op::MOV, 8, 6, 0)];
        let (m, end, site) = of_a_captured_list(&by, &[Instr::abc(Op::SETFIELD, 7, 1, 2)]);
        for mode in EACH {
            let said = format!("{mode:?}");
            let (code, bodies) = load(&m, Rule::Every, mode);
            let (list, rows) = rows_of_x(1..5);
            let mut host = Recording {
                captures: vec![list],
                sites: knowing(&rows[0], &[(site, 0), (site + 2, 1)]),
                ..Recording::default()
            };
            let mut frame = at_rows(&Value::Null, 0, 0);
            let (stop, _) = enter(&code, &bodies, 5, &mut frame, 1_000, &mut host);
            assert_eq!((stop, &*frame[2].repr()), (Stop::At(end), "10"), "{said}");
            let written: Vec<String> = rows.iter().map(|row| field(row, "y")).collect();
            assert_eq!(written, ["1", "3", "6", "10"], "{said}");
            assert_eq!(frame[7].repr(), "77", "{said}");
            found_by_itself(&host, mode, &said);
        }
    }

    #[test]
    fn a_captured_variable_that_has_moved_is_a_defect_of_an_audited_body() {
        let work = vec![Instr::abc(Op::GETUP, 7, 0, 0), Instr::abc(Op::ADD, 2, 2, 7)];
        let (m, end) = over_rows(work, vec![]);
        for (mode, want) in [
            (Mode::Promoted, Stop::At(end)),
            (Mode::Audited, Stop::Defect(6)),
        ] {
            let (code, bodies) = load(&m, Rule::Every, mode);
            let mut host = Recording {
                captures: vec![Value::Int(1), Value::Int(2)],
                captured_moves_at: Some(3),
                ..Recording::default()
            };
            let mut frame = at_rows(&Value::Null, 0, 0);
            let (stop, _) = enter(&code, &bodies, 5, &mut frame, 1_000, &mut host);
            assert_eq!(stop, want, "{mode:?}");
        }
    }

    #[test]
    fn a_captured_variable_nobody_knows_is_the_runtimes_question() {
        let work = vec![Instr::abc(Op::GETUP, 7, 0, 0), Instr::abc(Op::ADD, 2, 2, 7)];
        let (m, end) = over_rows(work, vec![]);
        for mode in ONE_BY_ONE {
            let (code, bodies) = load(&m, Rule::Every, mode);
            let mut host = Recording {
                quick_returns: vec![(1, Some((7, Value::Int(3)))); 4],
                ..Recording::default()
            };
            let mut frame = at_rows(&Value::Null, 0, 0);
            let (stop, _) = enter(&code, &bodies, 5, &mut frame, 1_000, &mut host);
            assert_eq!((stop, &*frame[2].repr()), (Stop::At(end), "12"), "{mode:?}");
            assert_eq!(host.quick_calls, [6; 4], "{mode:?}");
            assert_eq!(host.captured_calls, [0; 4], "{mode:?}: asked each time");
        }
    }

    #[test]
    fn a_row_that_is_read_again_stays_where_it_lies() {
        // `r = rows[i]; total = total + r.x; r.y = total`: another row in
        // each turn, and the register takes none.
        let mut work = index(7, 0, 6).to_vec();
        work.push(Instr::abc(Op::GETFIELD, 8, 7, 0));
        work.push(Instr::abc(Op::ADD, 2, 2, 8));
        work.push(Instr::abc(Op::SETFIELD, 7, 1, 2));
        let (m, end) = over_rows(work, names(&["x", "y"]));
        for mode in EACH {
            let said = format!("{mode:?}");
            let (code, bodies) = load(&m, Rule::Every, mode);
            let row = |x| record(&[("x", Value::Int(x)), ("y", Value::Null)]);
            let rows: Vec<Value> = (1..5).map(row).collect();
            let mut frame = at_rows(&list_of(rows.clone()), 0, 0);
            let mut host = Recording {
                sites: knowing(&rows[0], &[(8, 0), (10, 1)]),
                ..Recording::default()
            };
            let (stop, _) = enter(&code, &bodies, 5, &mut frame, 1_000, &mut host);
            assert_eq!((stop, &*frame[2].repr()), (Stop::At(end), "10"), "{said}");
            let written: Vec<String> = rows.iter().map(|row| field(row, "y")).collect();
            assert_eq!(written, ["1", "3", "6", "10"], "{said}");
            found_by_itself(&host, mode, &said);
            assert_eq!(frame[7].repr(), "77", "{said}");
        }
    }

    #[test]
    fn a_row_is_given_to_its_register_before_anything_wants_it_there() {
        // `r = rows[k]; total = total + r.x; WANT; total = total + r.y`.
        let row = record(&[("x", Value::Int(3)), ("y", Value::Int(4))]);
        let copy = Instr::abc(Op::MOV, 9, 7, 0);
        for (why, want, others, ran) in [
            // `other = r`, twice: the list has it, and the two registers.
            ("read for itself", [copy, copy], 3, vec![]),
            // `k = 1` and `rows = null`: it would lie somewhere else by the
            // same way, or nowhere, so nobody lends it.
            ("its index", [Instr::asbx(Op::LOADINT, 1, 1); 2], 2, vec![]),
            (
                "its list",
                [Instr::abc(Op::LOADNULL, 0, 0, 0); 2],
                1,
                vec![],
            ),
            // A field of a number: the runtime reads the frame.
            (
                "the runtime",
                [Instr::abc(Op::GETFIELD, 9, 1, 0); 2],
                2,
                vec![10, 11],
            ),
        ] {
            let mut work = index(7, 0, 1).to_vec();
            work.push(Instr::abc(Op::GETFIELD, 8, 7, 0));
            work.push(Instr::abc(Op::ADD, 2, 2, 8));
            work.extend(want);
            work.push(Instr::abc(Op::GETFIELD, 8, 7, 1));
            work.push(Instr::abc(Op::ADD, 2, 2, 8));
            let (m, end) = over_rows(work, names(&["x", "y"]));
            for mode in ONE_BY_ONE {
                let said = format!("{why}, {mode:?}");
                let (code, bodies) = load(&m, Rule::Every, mode);
                let mut frame = at_rows(&list_of(vec![row.clone(), Value::Null]), 0, 3);
                let mut host = Recording {
                    sites: knowing(&row, &[(8, 0), (12, 1)]),
                    quick_returns: vec![(1, Some((9, Value::Null))); 2],
                    ..Recording::default()
                };
                let (stop, _) = enter(&code, &bodies, 5, &mut frame, 1_000, &mut host);
                assert_eq!((stop, &*frame[2].repr()), (Stop::At(end), "7"), "{said}");
                assert_eq!(holders(&row), 1 + others, "{said}: given once");
                assert_eq!(host.quick_calls, ran, "{said}");
                assert!(host.copy_calls.is_empty(), "{said}: {:?}", host.copy_calls);
                for found in &host.quick_frames {
                    assert_eq!(found[7], row.repr(), "{said}");
                }
                assert_eq!(frame[7].repr(), row.repr(), "{said}");
                // From there on it is known by its register alone.
                if mode == Mode::Audited {
                    assert!(host.fields_calls.iter().all(|r| *r == 7), "{said}");
                    assert!(!host.fields_calls.is_empty(), "{said}");
                }
            }
        }
    }

    #[test]
    fn a_loan_ends_with_the_turn_it_was_made_in() {
        // `r = m.p; total = total + r.x; total = total + r.y; m = k.p`, which
        // the runtime runs, and which leaves another map in `m`: its `p` is a
        // number. And the same with `rows[i]`, whose second row is one.
        let row = record(&[("x", Value::Int(3)), ("y", Value::Int(4))]);
        let whole = record(&[("p", row.clone())]);
        let other = record(&[("p", Value::Int(5))]);
        let read_twice = [
            Instr::abc(Op::GETFIELD, 8, 7, 1),
            Instr::abc(Op::ADD, 2, 2, 8),
            Instr::abc(Op::GETFIELD, 8, 7, 2),
            Instr::abc(Op::ADD, 2, 2, 8),
        ];
        let mut by_field = vec![Instr::abc(Op::GETFIELD, 7, 0, 0)];
        by_field.extend(read_twice);
        by_field.push(Instr::abc(Op::GETFIELD, 0, 1, 0));
        let mut by_index = index(7, 0, 6).to_vec();
        by_index.extend(read_twice);
        by_index.push(Instr::abc(Op::GETFIELD, 0, 1, 0));
        let rows = list_of(vec![row.clone(), Value::Int(5)]);
        for (work, root, first) in [(by_field, whole.clone(), 7), (by_index, rows.clone(), 8)] {
            let (m, end) = over_rows(work, names(&["p", "x", "y"]));
            for mode in ONE_BY_ONE {
                let said = format!("{mode:?} from pc {first}");
                let (code, bodies) = load(&m, Rule::Every, mode);
                let mut sites = knowing(&row, &[(first, 0), (first + 2, 1)]);
                sites[6] = match first {
                    7 => found(shape_of(&whole), 0),
                    _ => 0,
                };
                let next = match first {
                    7 => other.clone(),
                    _ => rows.clone(),
                };
                let mut frame = at_rows(&root, 0, 0);
                let mut host = Recording {
                    sites,
                    quick_returns: vec![(1, Some((0, next)))],
                    again_returns: vec![Stop::At(end)],
                    ..Recording::default()
                };
                let (stop, _) = enter(&code, &bodies, 5, &mut frame, 1_000, &mut host);
                assert_eq!((stop, &*frame[2].repr()), (Stop::At(end), "7"), "{said}");
                // The runtime's own, and the number's field.
                let first = first as u32;
                assert_eq!(host.quick_calls, [first + 4, first], "{said}");
                assert_eq!(host.again_calls, [first], "{said}");
                assert_eq!(frame[7].repr(), "5", "{said}");
            }
        }
    }

    #[test]
    fn what_lies_in_a_list_that_is_lent_is_looked_at_anew_in_every_turn() {
        // `g = rows[i].g; total = total + g[k][0]; total = total + g[k][1]`:
        // `g` is lent from the end of a way, which writes no register on it,
        // and two accesses start at it.
        let mut work = index(8, 0, 6).to_vec();
        work.push(Instr::abc(Op::GETFIELD, 7, 8, 0));
        for at in 0..2 {
            work.extend(index(8, 7, 1));
            work.push(Instr::asbx(Op::LOADINT, 9, at));
            work.extend(index(8, 8, 9));
            work.push(Instr::abc(Op::ADD, 2, 2, 8));
        }
        let (m, end) = over_rows(work, names(&["g"]));
        for mode in EACH {
            let (code, bodies) = load(&m, Rule::Every, mode);
            let row = |n: i64| {
                let cells = list_of(ints(&[n, 10 * n]));
                record(&[("g", list_of(vec![Value::Null, cells]))])
            };
            let rows: Vec<Value> = (1..5).map(row).collect();
            let mut host = Recording {
                sites: knowing(&rows[0], &[(8, 0)]),
                ..Recording::default()
            };
            let mut frame = at_rows(&list_of(rows), 1, 0);
            let (stop, _) = enter(&code, &bodies, 5, &mut frame, 1_000, &mut host);
            let total = frame[2].repr();
            assert_eq!((stop, &*total), (Stop::At(end), "110"), "{mode:?}");
            found_by_itself(&host, mode, "lent lists");
            assert_eq!(frame[7].repr(), "77", "{mode:?}");
        }
    }

    #[test]
    fn a_loan_that_does_not_hold_is_a_defect_of_an_audited_body() {
        // `r = rows[k]; total = r.x; last = r.y`, with a runtime that says
        // the row lies somewhere else when it is asked again.
        let mut work = index(7, 0, 1).to_vec();
        work.push(Instr::abc(Op::GETFIELD, 2, 7, 0));
        work.push(Instr::abc(Op::GETFIELD, 8, 7, 1));
        let (m, end) = over_rows(work, names(&["x", "y"]));
        let row = record(&[("x", Value::Int(3)), ("y", Value::Int(4))]);
        for (mode, want) in [
            (Mode::Audited, Stop::Defect(8)),
            (Mode::Promoted, Stop::At(end)),
        ] {
            let (code, bodies) = load(&m, Rule::Every, mode);
            let mut frame = at_rows(&list_of(vec![row.clone()]), 0, 3);
            let mut host = Recording {
                sites: knowing(&row, &[(8, 0), (9, 1)]),
                moves_at: Some(1),
                ..Recording::default()
            };
            let (stop, _) = enter(&code, &bodies, 5, &mut frame, 1_000, &mut host);
            assert_eq!(stop, want, "{mode:?}");
        }
    }

    #[test]
    fn a_leave_on_a_guess_gives_the_register_what_it_was_lent() {
        // `r = rows[i]; total = total + r.x; last = r.y`, in a body that
        // holds the total and `r.x` as ints. The second row's is a float.
        let mut work = index(7, 0, 6).to_vec();
        work.push(Instr::abc(Op::GETFIELD, 8, 7, 0));
        work.push(Instr::abc(Op::ADD, 2, 2, 8));
        work.push(Instr::abc(Op::GETFIELD, 9, 7, 1));
        let (m, _) = over_rows(work, names(&["x", "y"]));
        let seen = profile_of(0, vec![(9, operands(TagSet::INT, TagSet::INT))]);
        let (code, bodies) = load_from(&m, Rule::Every, Mode::Promoted, Some(&seen));
        let row = |x| record(&[("x", x), ("y", Value::Int(0))]);
        let rows = vec![row(Value::Int(3)), row(Value::float(2.5))];
        let mut host = Recording {
            sites: knowing(&rows[0], &[(8, 0), (10, 1)]),
            ..Recording::default()
        };
        let mut frame = at_rows(&list_of(rows.clone()), 0, 0);
        let (stop, ctx) = enter(&code, &bodies, 5, &mut frame, 1_000, &mut host);
        assert_eq!((stop, marked(&ctx)), (Stop::At(9), true));
        let found = [2, 7, 8].map(|r: usize| frame[r].repr());
        assert_eq!(found, ["3".to_string(), rows[1].repr(), "2.5".to_string()]);
        // This test has each and the list, and the register the second.
        assert_eq!([&rows[0], &rows[1]].map(holders), [2, 3]);
    }

    #[test]
    fn a_walk_that_reads_a_row_twice_gives_none_to_the_register() {
        // `r = rows[k]; total = total + r.x; k = r.next`: the last to read
        // the row writes the index that led to it.
        let mut work = index(7, 0, 1).to_vec();
        work.push(Instr::abc(Op::GETFIELD, 8, 7, 0));
        work.push(Instr::abc(Op::ADD, 2, 2, 8));
        work.push(Instr::abc(Op::GETFIELD, 1, 7, 1));
        let (m, end) = over_rows(work, names(&["x", "next"]));
        for mode in EACH {
            let said = format!("{mode:?}");
            let (code, bodies) = load(&m, Rule::Every, mode);
            let row = |(x, n)| record(&[("x", Value::Int(x)), ("next", Value::Int(n))]);
            let rows: Vec<Value> = [(1, 2), (20, 3), (300, 1), (4000, 0)].map(row).to_vec();
            let mut host = Recording {
                sites: knowing(&rows[0], &[(8, 0), (10, 1)]),
                ..Recording::default()
            };
            let mut frame = at_rows(&list_of(rows), 0, 0);
            let (stop, _) = enter(&code, &bodies, 5, &mut frame, 1_000, &mut host);
            assert_eq!((stop, &*frame[2].repr()), (Stop::At(end), "4321"), "{said}");
            found_by_itself(&host, mode, &said);
            assert_eq!(frame[7].repr(), "77", "{said}");
        }
    }

    #[test]
    fn a_row_that_is_no_map_goes_to_its_register_to_begin_with() {
        // `r = rows[k]; total = r.x; last = r.y`, with a number there.
        let mut work = index(7, 0, 1).to_vec();
        work.push(Instr::abc(Op::GETFIELD, 2, 7, 0));
        work.push(Instr::abc(Op::GETFIELD, 8, 7, 1));
        let (m, end) = over_rows(work, names(&["x", "y"]));
        for mode in ONE_BY_ONE {
            let (code, bodies) = load(&m, Rule::Every, mode);
            let mut frame = at_rows(&list_of(vec![Value::Int(5)]), 0, 3);
            let mut host = Recording {
                again_returns: vec![Stop::At(end)],
                ..Recording::default()
            };
            let (stop, _) = enter(&code, &bodies, 5, &mut frame, 1_000, &mut host);
            assert_eq!((stop, &*frame[7].repr()), (Stop::At(end), "5"), "{mode:?}");
            assert_eq!((host.quick_calls, host.again_calls), (vec![8], vec![8]));
        }
    }

    #[test]
    fn a_row_is_lent_from_the_end_of_a_way_of_its_own() {
        // `r = m.rows[(i + 1) % 4]; total = total + r.x; r.x = total`, and
        // in every other turn `last = r`, which puts it in its register.
        let work = vec![
            Instr::abc(Op::GETFIELD, 7, 0, 0),
            Instr::abc(Op::ADDK, 8, 6, 1),
            Instr::abc(Op::MODK, 8, 8, 2),
            Instr::abc(Op::GETINDEX, 7, 7, 8),
            Instr::abc(Op::NOP, 0, 0, 0),
            Instr::abc(Op::GETFIELD, 8, 7, 3),
            Instr::abc(Op::ADD, 2, 2, 8),
            Instr::abc(Op::MODK, 8, 6, 4),
            Instr::asbx(Op::TEST, 8, 1),
            Instr::abc(Op::MOV, 9, 7, 0),
            Instr::abc(Op::SETFIELD, 7, 3, 2),
        ];
        let mut constants = names(&["rows"]);
        constants.extend([Constant::Int(1), Constant::Int(4)]);
        constants.extend(names(&["x"]));
        constants.push(Constant::Int(2));
        let (m, end) = over_rows(work, constants);
        for mode in ONE_BY_ONE {
            let (code, bodies) = load(&m, Rule::Every, mode);
            let rows = [1, 20, 300, 4000].map(|n| record(&[("x", Value::Int(n))]));
            let whole = record(&[("rows", list_of(rows.to_vec()))]);
            let mut sites = knowing(&whole, &[(6, 0)]);
            for pc in [11, 16] {
                sites[pc] = found(shape_of(&rows[0]), 0);
            }
            let mut frame = at_rows(&whole, 0, 0);
            let mut host = Recording {
                sites,
                ..Recording::default()
            };
            let (stop, _) = enter(&code, &bodies, 5, &mut frame, 1_000, &mut host);
            assert_eq!(
                (stop, &*frame[2].repr()),
                (Stop::At(end), "4321"),
                "{mode:?}"
            );
            let now: Vec<String> = rows.iter().map(|row| field(row, "x")).collect();
            assert_eq!(now, ["4321", "20", "320", "4320"], "{mode:?}");
            // `i % 2` is 0, false, in turns 0 and 2: the second and the
            // fourth row, and what the register has after the last turn is the
            // fourth. This test has each row and the list.
            assert_eq!(frame[7].repr(), rows[3].repr(), "{mode:?}");
            let held: Vec<usize> = rows.iter().map(holders).collect();
            assert_eq!(held, [2, 2, 2, 4], "{mode:?}");
            assert!(host.copy_calls.is_empty(), "{:?}", host.copy_calls);
        }
    }

    #[test]
    fn an_index_computed_on_the_way_names_the_same_row_in_every_turn() {
        // `total = total + grid[k - 1][i % 2 + 1]`: the difference is put in
        // a register in each turn, and so are the two parts of the second
        // index, after the row was named.
        let mut work = vec![Instr::abc(Op::SUBK, 8, 1, 0)];
        work.extend(index(7, 0, 8));
        work.push(Instr::abc(Op::MODK, 8, 6, 1));
        work.push(Instr::abc(Op::ADDK, 9, 8, 0));
        work.extend(index(8, 7, 9));
        work.push(Instr::abc(Op::ADD, 2, 2, 8));
        let (m, end) = over_rows(work, vec![Constant::Int(1), Constant::Int(2)]);
        for mode in ONE_BY_ONE {
            let said = format!("{mode:?}");
            let (code, bodies) = load(&m, Rule::Every, mode);
            let grid = list_of(vec![Value::Null, list_of(ints(&[100, 20, 3]))]);
            let mut frame = at_rows(&grid, 2, 0);
            // What the registers of the work held owns memory: an inline
            // write to one it leaves a number in counts on that being freed.
            frame[9] = text("old");
            let mut host = Recording::default();
            let (stop, _) = enter(&code, &bodies, 5, &mut frame, 1_000, &mut host);
            assert_eq!(stop, Stop::At(end), "{said}");
            assert_eq!(frame[2].repr(), "46", "{said}: 20 + 3 + 20 + 3");
            views_asked(&host, mode, (4, 0, 4), "one row");
            assert_ne!(frame[9].repr(), "\"old\"", "{said}");
        }
        // An index computed from what a register holds that the loop writes:
        // `k = k - 1; total = total + grid[k][0]`, another row each turn.
        let mut work = vec![Instr::abc(Op::SUBK, 1, 1, 0)];
        work.extend(index(7, 0, 1));
        work.push(Instr::asbx(Op::LOADINT, 8, 0));
        work.extend(index(8, 7, 8));
        work.push(Instr::abc(Op::ADD, 2, 2, 8));
        let (m, end) = over_rows(work, vec![Constant::Int(1)]);
        for mode in ONE_BY_ONE {
            let (code, bodies) = load(&m, Rule::Every, mode);
            let grid = list_of([1, 20, 300, 4000].map(|n| list_of(ints(&[n]))).to_vec());
            let mut frame = at_rows(&grid, 4, 0);
            let mut host = Recording::default();
            let (stop, _) = enter(&code, &bodies, 5, &mut frame, 1_000, &mut host);
            assert_eq!((stop, frame[2].repr().as_str()), (Stop::At(end), "4321"));
            views_asked(&host, mode, (4, 0, 4), "another row each turn");
        }
    }

    #[test]
    fn an_index_computed_on_the_way_from_another_is_the_one_of_this_turn() {
        // `total = total + m.rows[(i + k) % 3].a`: both parts of the index
        // are computed after `m.rows` was read, so the access writes neither
        // register, and the sum's is what the index was computed from. A
        // view kept by that register's name was the first turn's row in
        // every turn.
        let work = vec![
            Instr::abc(Op::GETFIELD, 7, 0, 0),
            Instr::abc(Op::ADD, 8, 6, 1),
            Instr::abc(Op::MODK, 9, 8, 1),
            Instr::abc(Op::GETINDEX, 8, 7, 9),
            Instr::abc(Op::NOP, 0, 0, 0),
            Instr::abc(Op::GETFIELD, 7, 8, 2),
            Instr::abc(Op::ADD, 2, 2, 7),
        ];
        let constants = vec![
            Constant::Str("rows".to_string()),
            Constant::Int(3),
            Constant::Str("a".to_string()),
        ];
        let (m, end) = over_rows(work, constants);
        for mode in EACH {
            let (code, bodies) = load(&m, Rule::Every, mode);
            let rows = [1, 20, 300].map(|n| record(&[("a", Value::Int(n))]));
            let whole = record(&[("rows", list_of(rows.to_vec()))]);
            let mut sites = knowing(&whole, &[(6, 0)]);
            sites[11] = found(shape_of(&rows[0]), 0);
            let mut frame = at_rows(&whole, 1, 0);
            let mut host = Recording {
                sites,
                ..Recording::default()
            };
            let (stop, _) = enter(&code, &bodies, 5, &mut frame, 1_000, &mut host);
            // 20, 300, 1 and 20 again.
            assert_eq!((stop, frame[2].repr().as_str()), (Stop::At(end), "341"));
            found_by_itself(&host, mode, "another row each turn");
        }
    }

    #[test]
    fn an_index_read_on_the_way_is_the_one_of_this_turn() {
        // `total = total + grid[k][cols[i]][0]`, with `cols` in `R9`: the
        // cell is named by the register its index was read into, which the
        // access leaves as it was.
        let mut work = index(7, 0, 1).to_vec();
        work.extend(index(8, 9, 6));
        work.extend(index(7, 7, 8));
        work.push(Instr::asbx(Op::LOADINT, 8, 0));
        work.extend(index(7, 7, 8));
        work.push(Instr::abc(Op::ADD, 2, 2, 7));
        let (m, end) = over_rows(work, vec![]);
        for mode in EACH {
            let (code, bodies) = load(&m, Rule::Every, mode);
            let cells = [1, 20, 300].map(|n| list_of(ints(&[n])));
            let grid = list_of(vec![Value::Null, list_of(cells.to_vec())]);
            let mut frame = at_rows(&grid, 1, 0);
            frame[9] = list_of(ints(&[1, 2, 0, 1]));
            let mut host = Recording::default();
            let (stop, _) = enter(&code, &bodies, 5, &mut frame, 1_000, &mut host);
            let total = frame[2].repr();
            assert_eq!((stop, &*total), (Stop::At(end), "341"), "{mode:?}");
            found_by_itself(&host, mode, "read on the way");
        }
    }

    #[test]
    fn what_a_register_left_out_held_is_freed_before_a_number_goes_over_it() {
        // `total = total + rows[k][i % 2]`, with the remainder in `R8`. That
        // takes a number then, which is stored with no look at what is there:
        // the pass proved it a number since the remainder. After it, it takes
        // a row, which the next turn finds in it.
        let mut work = index(7, 0, 1).to_vec();
        work.push(Instr::abc(Op::MODK, 8, 6, 0));
        work.extend(index(9, 7, 8));
        work.push(Instr::asbx(Op::LOADINT, 8, 5));
        work.push(Instr::abc(Op::ADD, 2, 2, 9));
        work.extend(index(8, 0, 6));
        let (m, end) = over_rows(work, vec![Constant::Int(2)]);
        for mode in EACH {
            let (code, bodies) = load(&m, Rule::Every, mode);
            let rows: Vec<Value> = (0..4).map(|n| list_of(ints(&[n, 10 * n]))).collect();
            let mut frame = at_rows(&list_of(rows.clone()), 1, 0);
            // A number of another type than the remainder's owns nothing, and
            // is no defect where the register is only written.
            frame[8] = Value::float(1.5);
            let mut host = Recording::default();
            let (stop, _) = enter(&code, &bodies, 5, &mut frame, 1_000, &mut host);
            let total = frame[2].repr();
            assert_eq!((stop, &*total), (Stop::At(end), "22"), "{mode:?}");
            drop(frame);
            for row in &rows {
                let Value::List(held) = row else {
                    panic!("a list");
                };
                assert_eq!(cigscript::held::Held::strong_count(held), 1, "{mode:?}");
            }
        }
    }

    #[test]
    fn a_row_put_in_a_register_is_looked_into_anew() {
        // `r = rows[i]; total = total + r[0]; total = total + r[1]`.
        let mut work = index(7, 0, 6).to_vec();
        for at in 0..2 {
            work.push(Instr::asbx(Op::LOADINT, 9, at));
            work.extend(index(8, 7, 9));
            work.push(Instr::abc(Op::ADD, 2, 2, 8));
        }
        let (m, end) = over_rows(work, vec![]);
        for mode in EACH {
            let (code, bodies) = load(&m, Rule::Every, mode);
            let rows = (1..5).map(|n| list_of(ints(&[n, 10 * n]))).collect();
            let mut frame = at_rows(&list_of(rows), 0, 0);
            let mut host = Recording::default();
            let (stop, _) = enter(&code, &bodies, 5, &mut frame, 1_000, &mut host);
            let total = frame[2].repr();
            assert_eq!((stop, &*total), (Stop::At(end), "110"), "{mode:?}");
        }
    }

    #[test]
    fn a_row_is_viewed_as_what_each_instruction_looks_for() {
        // `total = total + rows[k].x`, and then `rows[k][0]`, which a map
        // has not: what was seen of the map says nothing of a list.
        let mut work = index(7, 0, 1).to_vec();
        work.push(Instr::abc(Op::GETFIELD, 8, 7, 0));
        work.push(Instr::abc(Op::ADD, 2, 2, 8));
        work.extend(index(7, 0, 1));
        work.push(Instr::asbx(Op::LOADINT, 8, 0));
        work.extend(index(8, 7, 8));
        let (m, end) = over_rows(work, names(&["x"]));
        for mode in ONE_BY_ONE {
            let (code, bodies) = load(&m, Rule::Every, mode);
            let row = record(&[("x", Value::Int(3))]);
            let mut frame = at_rows(&list_of(vec![row.clone()]), 0, 0);
            let mut host = Recording {
                sites: knowing(&row, &[(8, 0)]),
                again_returns: vec![Stop::At(end)],
                ..Recording::default()
            };
            let (stop, _) = enter(&code, &bodies, 5, &mut frame, 1_000, &mut host);
            assert_eq!(stop, Stop::At(end), "{mode:?}");
            // By its tag it is no list, so nobody is asked for one.
            assert_eq!(host.look_calls.len(), if_audited(mode, 1), "{mode:?}");
            assert_eq!((host.quick_calls, host.again_calls), (vec![13], vec![13]));
        }
    }

    #[test]
    fn a_site_that_has_not_run_says_nothing_of_a_view_another_made() {
        // `total = m.p.x` in every turn, and `last = m.p.y` from the third
        // on, by instructions that have not found their fields yet: they go
        // the same way as the first two, whose view holds. An audited body
        // cannot go that way again by their sites, and is no defect for it.
        let work = vec![
            Instr::abc(Op::GETFIELD, 7, 0, 0),
            Instr::abc(Op::GETFIELD, 2, 7, 1),
            Instr::asbx(Op::LOADINT, 8, 2),
            Instr::abc(Op::LTJ, 6, 8, 2),
            Instr::abc(Op::GETFIELD, 7, 0, 0),
            Instr::abc(Op::GETFIELD, 9, 7, 2),
        ];
        let (m, end) = over_rows(work, names(&["p", "x", "y"]));
        let p = record(&[("x", Value::Int(3)), ("y", Value::Int(4))]);
        let whole = record(&[("p", p.clone())]);
        let mut sites = knowing(&whole, &[(6, 0)]);
        sites[7] = found(shape_of(&p), 0);
        sites[11] = found(shape_of(&p), 1);
        for mode in ONE_BY_ONE {
            let (code, bodies) = load(&m, Rule::Every, mode);
            let mut frame = at_rows(&whole, 0, 0);
            let mut host = Recording {
                sites: sites.clone(),
                ..Recording::default()
            };
            let (stop, _) = enter(&code, &bodies, 5, &mut frame, 1_000, &mut host);
            assert_eq!((stop, frame[2].repr().as_str()), (Stop::At(end), "3"));
            assert_eq!(frame[9].repr(), "4", "{mode:?}");
            assert!(host.quick_calls.is_empty());
        }
    }

    #[test]
    fn a_list_in_a_map_is_looked_into_at_any_depth() {
        // `total = total + m.grid[k][p.x]`, with `p` in `R9`.
        let mut work = vec![Instr::abc(Op::GETFIELD, 7, 0, 0)];
        work.extend(index(7, 7, 1));
        work.push(Instr::abc(Op::GETFIELD, 8, 9, 1));
        work.extend(index(8, 7, 8));
        work.push(Instr::abc(Op::ADD, 2, 2, 8));
        let (m, end) = over_rows(work, names(&["grid", "x"]));
        for mode in EACH {
            let said = format!("{mode:?}");
            let (code, bodies) = load(&m, Rule::Every, mode);
            let grid = list_of(vec![list_of(ints(&[5, 6])), list_of(ints(&[7, 8]))]);
            let whole = record(&[("n", Value::Int(0)), ("grid", grid)]);
            let p = record(&[("x", Value::Int(1))]);
            let mut frame = at_rows(&whole, 1, 0);
            frame[9] = p.clone();
            let mut sites = knowing(&whole, &[(6, 1)]);
            sites[9] = found(shape_of(&p), 0);
            let mut host = Recording {
                sites,
                ..Recording::default()
            };
            let (stop, _) = enter(&code, &bodies, 5, &mut frame, 1_000, &mut host);
            assert_eq!((stop, frame[2].repr().as_str()), (Stop::At(end), "32"));
            found_by_itself(&host, mode, &said);
        }
    }

    #[test]
    fn a_list_put_in_the_place_of_another_is_looked_for_again() {
        // `total = total + m.xs[k]; m.xs = other`, with `other` in `R9`. The
        // first store has the last holder of a list, which the runtime frees
        // (here it does nothing, and the list stays). This test holds the
        // second one, so the next stores are machine code's. A body made from a
        // picture does the first one too.
        let mut work = vec![Instr::abc(Op::GETFIELD, 7, 0, 0)];
        work.extend(index(8, 7, 1));
        work.push(Instr::abc(Op::ADD, 2, 2, 8));
        work.push(Instr::abc(Op::SETFIELD, 0, 0, 9));
        let (m, end) = over_rows(work, names(&["xs"]));
        for mode in EACH {
            let (code, bodies) = load(&m, Rule::Every, mode);
            let by_the_runtime = match is_walked(mode) {
                true => ("62", 0),
                false => ("8", 4),
            };
            for (kept, (total, asked)) in [(false, by_the_runtime), (true, ("62", 0))] {
                let (first, other) = (list_of(ints(&[1, 2])), list_of(ints(&[10, 20])));
                let whole = record(&[("xs", first.clone())]);
                let mut frame = at_rows(&whole, 1, 0);
                frame[9] = other.clone();
                let first = kept.then_some(first);
                let mut host = Recording {
                    sites: knowing(&whole, &[(6, 0), (10, 0)]),
                    quick_returns: (0..4).map(|_| (1, None)).collect(),
                    ..Recording::default()
                };
                let (stop, _) = enter(&code, &bodies, 5, &mut frame, 1_000, &mut host);
                assert_eq!(
                    (stop, &*frame[2].repr()),
                    (Stop::At(end), total),
                    "{mode:?}"
                );
                assert_eq!(host.quick_calls, vec![10; asked], "{mode:?}");
                if let Some(first) = first {
                    assert_eq!(holders(&first), 1, "{mode:?}: this test alone");
                    // A body made from a picture lets go of the register.
                    let held = if is_walked(mode) { 2 } else { 3 };
                    assert_eq!(holders(&other), held, "{mode:?}: a register and the map");
                }
            }
        }
    }

    /// A value that owns memory has one holder more where it is stored, and the
    /// one that was there has one less.
    #[test]
    fn what_a_store_puts_in_is_shared_and_what_it_takes_out_let_go_of() {
        // `rows[i] = v`, and `rows[k].x = v`, with `v` in `R7`.
        let nop = Instr::abc(Op::NOP, 0, 0, 0);
        let into_the_list = vec![Instr::abc(Op::SETINDEX, 0, 6, 7), nop, nop];
        let mut into_a_row = index(8, 0, 1).to_vec();
        into_a_row.push(Instr::abc(Op::SETFIELD, 8, 0, 7));
        for (work, row_too) in [(into_the_list, false), (into_a_row, true)] {
            let (m, end) = over_rows(work, names(&["x"]));
            for mode in EACH {
                let said = format!("{mode:?}, {row_too}");
                let (code, bodies) = load(&m, Rule::Every, mode);
                let old: Vec<Value> = (0..4).map(|n| list_of(ints(&[n]))).collect();
                let v = list_of(ints(&[77]));
                let row = record(&[("x", old[0].clone())]);
                let rows = match row_too {
                    true => vec![row.clone()],
                    false => old.clone(),
                };
                let rows = list_of(rows);
                let mut frame = at_rows(&rows, 0, 0);
                frame[7] = v.clone();
                let mut host = Recording {
                    sites: knowing(&row, &[(8, 0)]),
                    ..Recording::default()
                };
                let (stop, _) = enter(&code, &bodies, 5, &mut frame, 1_000, &mut host);
                assert_eq!(stop, Stop::At(end), "{said}");
                assert!(host.quick_calls.is_empty() && host.again_calls.is_empty());
                // This test and the register have it, and each place it was put. A body
                // made from a picture lets go of the register.
                let puts = if row_too { 1 } else { 4 };
                let held = if is_walked(mode) { 1 } else { 2 };
                assert_eq!(holders(&v), held + puts, "{said}");
                if !row_too {
                    assert_eq!(elements(&rows), ["[77]"; 4], "{said}");
                    drop(row);
                }
                for (n, old) in old.iter().enumerate() {
                    assert_eq!(holders(old), 1, "{said}: {n}");
                }
            }
        }
    }

    /// A row that is lent lies where it was read. A store that may put another
    /// one there comes after the register has the row.
    #[test]
    fn a_store_over_a_row_that_is_lent_waits_for_the_register_to_have_it() {
        // `r = rows[k]; total = total + r.x; rows[k] = v; total = total + r.y`,
        // with `v` in `R9`.
        let nop = Instr::abc(Op::NOP, 0, 0, 0);
        let mut work = index(7, 0, 1).to_vec();
        work.push(Instr::abc(Op::GETFIELD, 8, 7, 0));
        work.push(Instr::abc(Op::ADD, 2, 2, 8));
        work.extend([Instr::abc(Op::SETINDEX, 0, 1, 9), nop, nop]);
        work.push(Instr::abc(Op::GETFIELD, 8, 7, 1));
        work.push(Instr::abc(Op::ADD, 2, 2, 8));
        let (m, end) = over_rows(work, names(&["x", "y"]));
        let row = record(&[("x", Value::Int(3)), ("y", Value::Int(4))]);
        for v in [list_of(ints(&[1])), Value::Int(1)] {
            for mode in EACH {
                let said = format!("{mode:?}, {}", v.repr());
                let (code, bodies) = load(&m, Rule::Every, mode);
                let rows = list_of(vec![row.clone()]);
                let mut frame = at_rows(&rows, 0, 3);
                frame[9] = v.clone();
                let mut host = Recording {
                    sites: knowing(&row, &[(8, 0), (13, 1)]),
                    ..Recording::default()
                };
                let (stop, _) = enter(&code, &bodies, 5, &mut frame, 1_000, &mut host);
                assert_eq!((stop, &*frame[2].repr()), (Stop::At(end), "7"), "{said}");
                assert!(host.quick_calls.is_empty() && host.again_calls.is_empty());
                assert_eq!(elements(&rows), [v.repr()], "{said}");
                // This test has it and the register, and the list no more. A body made
                // from a picture lets go of it when nobody reads it again.
                let (left, held) = match is_walked(mode) {
                    true => ("null".to_string(), 1),
                    false => (row.repr(), 2),
                };
                assert_eq!(frame[7].repr(), left, "{said}");
                assert_eq!(holders(&row), held, "{said}");
            }
        }
    }

    #[test]
    fn a_view_that_does_not_hold_is_a_defect_of_an_audited_body() {
        // `total = rows[k].x`, with a runtime that says the row lies
        // somewhere else when it is asked again: what machine code would
        // have gone on with.
        let mut work = index(7, 0, 1).to_vec();
        work.push(Instr::abc(Op::GETFIELD, 2, 7, 0));
        let (m, end) = over_rows(work, names(&["x"]));
        let row = record(&[("x", Value::Int(3)), ("y", Value::Int(4))]);
        for (mode, want) in [
            (Mode::Audited, Stop::Defect(8)),
            (Mode::Promoted, Stop::At(end)),
        ] {
            let (code, bodies) = load(&m, Rule::Every, mode);
            let mut frame = at_rows(&list_of(vec![row.clone()]), 0, 0);
            let mut host = Recording {
                sites: knowing(&row, &[(8, 0)]),
                moves_at: Some(1),
                ..Recording::default()
            };
            let (stop, _) = enter(&code, &bodies, 5, &mut frame, 1_000, &mut host);
            assert_eq!(stop, want, "{mode:?}");
        }
    }

    #[test]
    fn an_instruction_the_runtime_raised_in_ends_the_body_with_its_error() {
        let (code, rows) = load(&sum_fields(), Rule::Loops, Mode::Promoted);
        let m = record(&[("x", Value::float(2.5)), ("y", Value::Int(0))]);
        let mut frame = summing_fields(m, Value::Int(7), 1);
        let mut host = Recording {
            quick_returns: vec![(2, None)],
            ..Recording::default()
        };
        let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        // The read at pc 6 raised: the body returns that, with the
        // frame whole and the steps it took counted.
        assert_eq!(stop, Stop::Raised(6));
        assert!(host.again_calls.is_empty());
        assert!(matches!(frame[1], Value::Int(7)), "{}", frame[1].repr());
        assert_eq!(ctx.steps_left, 999);
    }

    // ----- a loop's scratch registers ---------------------------------------

    /// Two loops, one inside the other, each with a value it computes
    /// and uses in the same turn:
    ///
    /// ```text
    ///  0 loadint R0, 0       total
    ///  1 loadint R1, 0       the outer window: start,
    ///  2 loadint R2, 3         limit,
    ///  3 loadint R3, 1         step
    ///  4 forprep R1 -> 17
    ///  5 steps 1, 1          <- the outer loop, i in R4
    ///  6 sub R5, R4, R3      R5 = i - 1, read after the inner loop
    ///  7 loadint R6, 0       the inner window
    ///  8 loadint R7, 2
    ///  9 loadint R8, 1
    /// 10 forprep R6 -> 15
    /// 11 steps 2, 1          <- the inner loop, j in R9
    /// 12 sub R10, R9, R4     R10 = j - i
    /// 13 add R0, R0, R10
    /// 14 forloop R6 -> 11
    /// 15 add R0, R0, R5
    /// 16 forloop R1 -> 5
    /// 17 ret R0
    /// ```
    ///
    /// R5 and R10 are written before they are read in every turn, by
    /// an instruction that only writes numbers: whatever they held
    /// when the loops are entered is nobody's to read.
    fn two_loops() -> Module {
        module(function(
            11,
            0,
            vec![
                Instr::asbx(Op::LOADINT, 0, 0),
                Instr::asbx(Op::LOADINT, 1, 0),
                Instr::asbx(Op::LOADINT, 2, 3),
                Instr::asbx(Op::LOADINT, 3, 1),
                Instr::asbx(Op::FORPREP, 1, 12),
                steps(1, 1),
                Instr::abc(Op::SUB, 5, 4, 3),
                Instr::asbx(Op::LOADINT, 6, 0),
                Instr::asbx(Op::LOADINT, 7, 2),
                Instr::asbx(Op::LOADINT, 8, 1),
                Instr::asbx(Op::FORPREP, 6, 4),
                steps(2, 1),
                Instr::abc(Op::SUB, 10, 9, 4),
                Instr::abc(Op::ADD, 0, 0, 10),
                Instr::asbx(Op::FORLOOP, 6, -4),
                Instr::abc(Op::ADD, 0, 0, 5),
                Instr::asbx(Op::FORLOOP, 1, -12),
                Instr::abc(Op::RET, 0, 0, 0),
            ],
        ))
    }

    /// The frame of `two_loops` where the outer loop starts its first
    /// turn, with `r5` and `r10` in its two scratch registers and what
    /// an earlier use left in the inner loop's window.
    fn entering(r5: Value, r10: Value) -> Vec<Value> {
        let mut frame = ints(&[0, 0, 3, 1, 0]);
        frame.push(r5);
        frame.extend([Value::str("x"), Value::Null, Value::bool(true)]);
        frame.push(Value::Int(0));
        frame.push(r10);
        frame
    }

    #[test]
    fn a_loops_scratch_registers_are_freed_once_where_it_is_entered() {
        for mode in [
            Mode::Promoted,
            Mode::Frame,
            Mode::Checked,
            Mode::Walked,
            Mode::WalkedAudited,
        ] {
            let (code, rows) = load(&two_loops(), Rule::Loops, mode);
            // A string in each scratch register, and one in the inner
            // loop's window, which the outer loop sets before the inner
            // one reads it.
            let mut frame = entering(Value::str("five"), Value::str("ten"));
            let mut host = Recording::default();
            let (stop, _) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
            assert_eq!(stop, Stop::At(17), "{mode:?}");
            // i = 0: (0 + 1) - 1; i = 1: (-1 + 0) + 0; i = 2: (-2 - 1) + 1.
            assert!(
                matches!(frame[0], Value::Int(-3)),
                "{mode:?}: {}",
                frame[0].repr()
            );
            // Each register that owned memory was freed by the runtime,
            // once, where the outer loop was entered: three turns of
            // it and six of the inner one asked for nothing more.
            // A body made from a picture lets go of them by where they lie.
            let walked = is_walked(mode);
            let freed: &[u32] = if walked { &[] } else { &[5, 6, 10] };
            assert_eq!(host.clear_calls, freed, "{mode:?}");
            assert!(
                host.run_calls.is_empty()
                    && host.again_calls.is_empty()
                    && host.quick_calls.is_empty(),
                "{mode:?}"
            );
            // What the last turn left in them nobody reads: a body that
            // holds them leaves the null they were freed to.
            let left = [frame[5].repr(), frame[10].repr()];
            match mode {
                Mode::Promoted => assert_eq!(left, ["null", "null"]),
                _ if walked => assert_eq!(left, ["null", "null"], "{mode:?}"),
                _ => assert_eq!(left, ["1", "-1"], "{mode:?}"),
            }
        }
    }

    #[test]
    fn a_scratch_register_that_owns_nothing_asks_the_runtime_for_nothing() {
        let (code, rows) = load(&two_loops(), Rule::Loops, Mode::Promoted);
        let mut frame = entering(Value::Int(77), Value::float(1.5));
        frame[6] = Value::Null;
        let mut host = Recording::default();
        let (stop, _) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(17));
        assert!(matches!(frame[0], Value::Int(-3)), "{}", frame[0].repr());
        assert!(host.clear_calls.is_empty(), "{:?}", host.clear_calls);
    }

    #[test]
    fn a_register_the_runtime_cannot_free_leaves_the_loop_to_the_interpreter() {
        let (code, rows) = load(&two_loops(), Rule::Loops, Mode::Promoted);
        let mut frame = entering(Value::str("five"), Value::Int(0));
        let mut host = Recording {
            refuses: true,
            ..Recording::default()
        };
        // Nothing ran: the bytecode goes on where the body was entered,
        // with the frame as it was.
        let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(5));
        assert_eq!(ctx.steps_left, 1_000);
        assert_eq!(host.clear_calls, [5]);
        assert_eq!(frame[5].repr(), "\"five\"");
        assert!(matches!(frame[0], Value::Int(0)));
    }

    /// The frame of `two_loops` as the interpreter leaves it where the
    /// inner loop starts in the outer loop's second turn (i = 1), with
    /// `r5` where that turn's `i - 1` is and `r10` in the inner loop's
    /// scratch register.
    fn inside(r5: Value, r10: Value) -> Vec<Value> {
        let mut frame = ints(&[0, 1, 3, 1, 1]);
        frame.push(r5);
        frame.extend(ints(&[0, 2, 1, 0]));
        frame.push(r10);
        frame
    }

    #[test]
    fn a_body_entered_inside_a_loop_makes_its_scratch_registers_ready_there() {
        for mode in [
            Mode::Promoted,
            Mode::Frame,
            Mode::Checked,
            Mode::Walked,
            Mode::WalkedAudited,
        ] {
            // With a body for every function the inner loop's start is
            // a place the VM enters at: the interpreter may have run
            // the outer loop up to there, and made nothing ready.
            let (code, rows) = load(&two_loops(), Rule::Every, mode);
            let mut frame = inside(Value::Int(0), Value::str("ten"));
            let mut host = Recording::default();
            let (stop, _) = enter(&code, &rows, 11, &mut frame, 1_000, &mut host);
            assert_eq!(stop, Stop::At(17), "{mode:?}");
            // The first turn gave 0; i = 1 gives -1 and i = 2 gives -2.
            assert!(
                matches!(frame[0], Value::Int(-3)),
                "{mode:?}: {}",
                frame[0].repr()
            );
            // The inner loop's scratch register, which nobody reads
            // again there, was freed where the body was entered. The
            // outer loop's holds this turn's number and is read after
            // the inner loop: it was left alone.
            // A body made from a picture lets go of it there too, by where it lies.
            let walked = is_walked(mode);
            let freed: &[u32] = if walked { &[] } else { &[10] };
            assert_eq!(host.clear_calls, freed, "{mode:?}");
            if walked {
                assert_eq!(frame[10].repr(), "null", "{mode:?}");
            }
        }
    }

    #[test]
    fn a_scratch_register_that_owns_memory_where_it_is_read_again_is_a_defect() {
        // R5 is read after the inner loop, so in a real run the outer
        // loop's `sub` wrote it in this turn, and that writes a number
        // or raises. A string there is a frame no run makes: the body
        // says so and runs nothing on it.
        let (code, rows) = load(&two_loops(), Rule::Every, Mode::Promoted);
        let mut frame = inside(Value::str("five"), Value::Int(0));
        let mut host = Recording::default();
        let (stop, _) = enter(&code, &rows, 11, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::Defect(11));
        assert!(host.clear_calls.is_empty());
        assert_eq!(frame[5].repr(), "\"five\"");
    }

    #[test]
    fn a_register_that_is_not_of_its_proven_type_is_a_defect() {
        // The pass proved `total` an int at the loop's start. A frame
        // that holds a float there is one no run of the bytecode makes:
        // a body that held it would compute with the wrong bits.
        for mode in [
            Mode::Promoted,
            Mode::Checked,
            Mode::Walked,
            Mode::WalkedAudited,
        ] {
            let (code, rows) = load(&sum_loop(), Rule::Loops, mode);
            let mut frame = at_the_loop(0, 0);
            frame[0] = Value::float(1.5);
            let mut host = Recording::default();
            let (stop, _) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
            // A body made from a picture holds what the VM brings to what it expects,
            // proven or not, and leaves it to the VM.
            let is_walked = matches!(mode, Mode::Walked | Mode::WalkedAudited);
            assert!(
                match stop {
                    Stop::At(5) => is_walked,
                    stop => matches!(stop, Stop::Defect(5) | Stop::Defect(6)),
                },
                "{mode:?}: {stop:?}"
            );
            assert!(
                matches!(frame[0], Value::Float(v) if v.get() == 1.5),
                "untouched"
            );
        }
        // Read with its tag at every instruction, the same frame is no
        // defect: the add's inline form takes two numbers.
        let (code, rows) = load(&sum_loop(), Rule::Loops, Mode::Frame);
        let mut frame = at_the_loop(0, 9);
        frame[0] = Value::float(1.5);
        let mut host = Recording::default();
        let (stop, _) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(8));
        assert!(
            matches!(frame[0], Value::Float(v) if v.get() == 10.5),
            "{}",
            frame[0].repr()
        );
    }

    // ----- guesses from a profile (decision 0010) ---------------------------

    /// One run of a function of one instruction, entered at pc 0 with
    /// every function given a body: the stop, the frame after, and what
    /// was asked of the runtime. A scripted `again` stands at `after`.
    fn once(
        m: &Module,
        mode: Mode,
        profile: Option<&Profile>,
        mut frame: Vec<Value>,
        after: u32,
    ) -> (Stop, Vec<Value>, Recording) {
        let (code, rows) = load_from(m, Rule::Every, mode, profile);
        let mut host = Recording {
            again_returns: vec![Stop::At(after)],
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        (stop, frame, host)
    }

    fn guess(left: TagSet, right: TagSet) -> Profile {
        profile_of(0, vec![(0, operands(left, right))])
    }

    fn text(s: &str) -> Value {
        Value::Str(s.into())
    }

    /// An arithmetic site that saw two ints: the int form runs behind
    /// the two tests, the result is stored in the frame, and whatever
    /// is not two ints is the interpreter's at once, with no `quick`
    /// before it. With no profile, and with a record past the cap, the
    /// same operands ask `quick` first, as they did.
    #[test]
    fn a_guessed_add_runs_its_one_form_and_its_miss_is_the_interpreters_at_once() {
        let m = two_args(Op::ADD);
        let ints = guess(TagSet::INT, TagSet::INT);
        for mode in [Mode::Promoted, Mode::Frame, Mode::Checked] {
            // The guess holds: nothing is asked of the runtime.
            let frame = vec![Value::Int(2), Value::Int(3), Value::Null];
            let (stop, frame, host) = once(&m, mode, Some(&ints), frame, 1);
            assert_eq!(stop, Stop::At(1), "{mode:?}");
            assert!(
                matches!(frame[2], Value::Int(5)),
                "{mode:?}: {}",
                frame[2].repr()
            );
            assert!(host.again_calls.is_empty() && host.quick_calls.is_empty());
            // A miss on either side: a float where an int was guessed
            // (which the form compiled with no profile adds inline), and
            // a string.
            for (a, b) in [
                (Value::Int(2), Value::float(0.5)),
                (Value::float(0.5), Value::Int(2)),
                (text("a"), Value::Int(3)),
                (Value::Int(3), text("a")),
            ] {
                let said = format!("{mode:?}: {} + {}", a.repr(), b.repr());
                let (stop, frame, host) = once(&m, mode, Some(&ints), vec![a, b, Value::Null], 1);
                if mode == Mode::Promoted {
                    // Both arguments are held as ints from the landing
                    // on: the body leaves there, with nothing run.
                    assert_eq!(stop, Stop::At(0), "{said}");
                    assert!(
                        host.again_calls.is_empty() && host.quick_calls.is_empty(),
                        "{said}: nothing is asked of the runtime"
                    );
                    assert!(matches!(frame[2], Value::Null), "{said}");
                    continue;
                }
                assert_eq!(stop, Stop::At(1), "{said}");
                assert_eq!(host.again_calls, vec![0], "{said}: the interpreter runs it");
                assert!(
                    host.quick_calls.is_empty(),
                    "{said}: and `quick` is not asked"
                );
                assert!(
                    matches!(frame[2], Value::Null),
                    "{said}: nothing was written"
                );
            }
            // What the int form does not cover is the interpreter's at
            // once too: an overflow.
            let frame = vec![Value::Int(i64::MAX), Value::Int(1), Value::Null];
            let (_, frame, host) = once(&m, mode, Some(&ints), frame, 1);
            // With registers held the two ints are known as proven
            // ones are, and the form asks `quick` first as a proven
            // form with an unknown destination does: no guess failed.
            assert_eq!(
                (host.again_calls.as_slice(), host.quick_calls.len()),
                ([0].as_slice(), usize::from(mode == Mode::Promoted)),
                "{mode:?}"
            );
            assert!(matches!(frame[2], Value::Null), "{mode:?}: no wrapped sum");
        }
        // With no profile, and with a set of two tags, a string asks
        // `quick` first and then the interpreter: today's code.
        let wide = guess(
            TagSet::INT.join(TagSet::STR),
            TagSet::INT.join(TagSet::FLOAT),
        );
        for profile in [None, Some(&wide)] {
            let frame = vec![text("a"), Value::Int(3), Value::Null];
            let (stop, _, host) = once(&m, Mode::Promoted, profile, frame, 1);
            assert_eq!(stop, Stop::At(1));
            assert_eq!(
                (host.quick_calls.as_slice(), host.again_calls.as_slice()),
                ([0].as_slice(), [0].as_slice())
            );
            // And two numbers of either kind are added inline.
            let frame = vec![Value::Int(2), Value::float(0.5), Value::Null];
            let (_, frame, host) = once(&m, Mode::Promoted, profile, frame, 1);
            assert!(
                matches!(frame[2], Value::Float(v) if v.get() == 2.5),
                "{}",
                frame[2].repr()
            );
            assert!(host.again_calls.is_empty() && host.quick_calls.is_empty());
        }
    }

    /// Each pair of numbers has its own form: two floats are added as
    /// they lie, an int and a float with the int converted, and the
    /// pair the other way round is a miss.
    ///
    /// This test and the three after it run with every register in the
    /// frame: an operand guess is the same code in every mode, and with
    /// registers held an argument one site reads is held on its guess
    /// from the landing on, so a value of another type never reaches
    /// the site (`held`, below).
    #[test]
    fn a_guess_of_floats_and_a_guess_of_an_int_and_a_float_run_their_own_forms() {
        let m = two_args(Op::SUB);
        let run = |p: &Profile, a: Value, b: Value| {
            once(&m, Mode::Frame, Some(p), vec![a, b, Value::Null], 1)
        };
        let floats = guess(TagSet::FLOAT, TagSet::FLOAT);
        let (_, frame, host) = run(&floats, Value::float(2.5), Value::float(0.5));
        assert!(
            matches!(frame[2], Value::Float(v) if v.get() == 2.0),
            "{}",
            frame[2].repr()
        );
        assert!(host.again_calls.is_empty() && host.quick_calls.is_empty());
        let (_, frame, host) = run(&floats, Value::Int(2), Value::Int(1));
        assert_eq!(
            (host.again_calls.as_slice(), host.quick_calls.len()),
            ([0].as_slice(), 0)
        );
        assert!(matches!(frame[2], Value::Null));
        let mixed = guess(TagSet::INT, TagSet::FLOAT);
        let (_, frame, host) = run(&mixed, Value::Int(2), Value::float(0.5));
        assert!(
            matches!(frame[2], Value::Float(v) if v.get() == 1.5),
            "{}",
            frame[2].repr()
        );
        assert!(host.again_calls.is_empty());
        let (_, _, host) = run(&mixed, Value::float(0.5), Value::Int(2));
        assert_eq!(
            (host.again_calls.as_slice(), host.quick_calls.len()),
            ([0].as_slice(), 0)
        );
        // A division of floats by zero is the interpreter's error.
        let m = two_args(Op::DIV);
        let (_, _, host) = once(
            &m,
            Mode::Frame,
            Some(&floats),
            vec![Value::float(1.0), Value::float(0.0), Value::Null],
            1,
        );
        assert_eq!(
            (host.again_calls.as_slice(), host.quick_calls.len()),
            ([0].as_slice(), 0)
        );
        // An int's remainder, and a zero divisor.
        let m = two_args(Op::MOD);
        let ints = guess(TagSet::INT, TagSet::INT);
        let (_, frame, host) = once(&m, Mode::Frame, Some(&ints), ints_of(&[7, 4]), 1);
        assert!(matches!(frame[2], Value::Int(3)), "{}", frame[2].repr());
        assert!(host.again_calls.is_empty());
        let (_, _, host) = once(&m, Mode::Frame, Some(&ints), ints_of(&[7, 0]), 1);
        assert_eq!(
            (host.again_calls.as_slice(), host.quick_calls.len()),
            ([0].as_slice(), 0)
        );
    }

    /// Two ints and a place for a result.
    fn ints_of(values: &[i64]) -> Vec<Value> {
        let mut frame = ints(values);
        frame.push(Value::Null);
        frame
    }

    /// A constant is known and only the register is guessed; a negation
    /// has one operand.
    #[test]
    fn a_guess_beside_a_constant_and_a_guessed_negation() {
        let m = arg_and_constant(Op::ADDK, Constant::Int(1));
        // The record's set for the constant is not read past the cap:
        // the constant is an int whatever it says.
        for right in [TagSet::INT, TagSet::STR] {
            let p = guess(TagSet::FLOAT, right);
            let (_, frame, host) = once(
                &m,
                Mode::Frame,
                Some(&p),
                vec![Value::float(0.5), Value::Null],
                1,
            );
            assert!(
                matches!(frame[1], Value::Float(v) if v.get() == 1.5),
                "{}",
                frame[1].repr()
            );
            assert!(host.again_calls.is_empty() && host.quick_calls.is_empty());
            let (_, frame, host) = once(
                &m,
                Mode::Frame,
                Some(&p),
                vec![Value::Int(2), Value::Null],
                1,
            );
            assert_eq!(
                (host.again_calls.as_slice(), host.quick_calls.len()),
                ([0].as_slice(), 0)
            );
            assert!(matches!(frame[1], Value::Null));
        }
        let m = module(function(
            2,
            1,
            vec![Instr::abc(Op::NEG, 1, 0, 0), Instr::abc(Op::RET, 1, 0, 0)],
        ));
        let p = guess(TagSet::INT, TagSet::NONE);
        let (_, frame, host) = once(
            &m,
            Mode::Frame,
            Some(&p),
            vec![Value::Int(7), Value::Null],
            1,
        );
        assert!(matches!(frame[1], Value::Int(-7)), "{}", frame[1].repr());
        assert!(host.again_calls.is_empty());
        for miss in [Value::float(1.5), Value::Int(i64::MIN), text("a")] {
            let (_, frame, host) = once(&m, Mode::Frame, Some(&p), vec![miss, Value::Null], 1);
            assert_eq!(
                (host.again_calls.as_slice(), host.quick_calls.len()),
                ([0].as_slice(), 0)
            );
            assert!(matches!(frame[1], Value::Null));
        }
    }

    /// A comparison that stores its answer, and one that jumps on it.
    #[test]
    fn a_guessed_comparison_answers_inline_and_its_miss_is_the_interpreters() {
        let ints = guess(TagSet::INT, TagSet::INT);
        for (op, a, b, want) in [
            (Op::LT, 2, 3, true),
            (Op::LT, 3, 3, false),
            (Op::LE, 3, 3, true),
            (Op::EQ, 3, 3, true),
            (Op::EQ, 2, 3, false),
        ] {
            let m = two_args(op);
            let (stop, frame, host) = once(&m, Mode::Frame, Some(&ints), ints_of(&[a, b]), 1);
            assert_eq!(stop, Stop::At(1), "{op:?}");
            assert!(
                matches!(frame[2], Value::Bool(v) if v.get() == want),
                "{op:?} {a} {b}: {}",
                frame[2].repr()
            );
            assert!(
                host.again_calls.is_empty() && host.quick_calls.is_empty(),
                "{op:?}"
            );
            // Two floats miss, where the form compiled with no profile
            // compares them inline; so do two strings, which that form
            // hands to `quick`.
            for (x, y) in [
                (Value::float(1.0), Value::float(2.0)),
                (text("a"), text("b")),
            ] {
                let said = format!("{op:?}: {} and {}", x.repr(), y.repr());
                let (_, frame, host) =
                    once(&m, Mode::Frame, Some(&ints), vec![x, y, Value::Null], 1);
                assert_eq!(host.again_calls, vec![0], "{said}");
                assert!(host.quick_calls.is_empty(), "{said}");
                assert!(matches!(frame[2], Value::Null), "{said}");
            }
            // With no profile two texts are compared for equality without
            // the runtime, and two lists are not.
            let (x, y) = match op {
                Op::EQ => (list_of(vec![Value::Int(1)]), list_of(vec![Value::Int(2)])),
                _ => (text("a"), text("b")),
            };
            let (_, _, host) = once(&m, Mode::Promoted, None, vec![x, y, Value::Null], 1);
            assert_eq!(
                host.quick_calls,
                vec![0],
                "{op:?}: no profile asks `quick` first"
            );
        }
        // A NaN is the interpreter's error under a guess of floats.
        let floats = guess(TagSet::FLOAT, TagSet::FLOAT);
        let m = two_args(Op::LT);
        let (_, _, host) = once(
            &m,
            Mode::Frame,
            Some(&floats),
            vec![Value::float(f64::NAN), Value::float(1.0), Value::Null],
            1,
        );
        assert_eq!(
            (host.again_calls.as_slice(), host.quick_calls.len()),
            ([0].as_slice(), 0)
        );
        // Jumping: the body goes to the target or on, and a miss hands
        // the instruction to the interpreter, which here says the
        // bytecode stands at the target.
        for (op, a, b, jumps) in [
            (Op::LTJ, 2, 3, true),
            (Op::LTJ, 3, 2, false),
            (Op::LEJ, 3, 3, true),
            (Op::EQJ, 3, 3, true),
            (Op::EQJ, 2, 3, false),
            (Op::NEJ, 2, 3, true),
            (Op::NEJ, 3, 3, false),
        ] {
            let m = jump_on(op);
            let (stop, frame, host) = once(&m, Mode::Frame, Some(&ints), ints_of(&[a, b]), 3);
            let (at, wrote) = if jumps { (4, 1) } else { (2, 0) };
            assert_eq!(stop, Stop::At(at), "{op:?} {a} {b}");
            assert!(
                matches!(frame[2], Value::Int(v) if v == wrote),
                "{op:?} {a} {b}"
            );
            assert!(host.again_calls.is_empty(), "{op:?}");
            let (stop, frame, host) = once(
                &m,
                Mode::Frame,
                Some(&ints),
                vec![Value::float(1.0), Value::float(2.0), Value::Null],
                3,
            );
            assert_eq!(host.again_calls, vec![0], "{op:?}: floats miss");
            assert_eq!(
                stop,
                Stop::At(4),
                "{op:?}: on from where the interpreter stands"
            );
            assert!(matches!(frame[2], Value::Int(1)), "{op:?}");
        }
    }

    /// An index site that saw a list and an int. The index's test and
    /// the object's are the guess: either miss is the interpreter's at
    /// once, and the object's tag is tested before the runtime is asked
    /// for its elements. An element that owns memory is no failed guess:
    /// the runtime shares it. Nor is what else the form does not cover, an
    /// index past the end, which keeps `quick` first.
    #[test]
    fn a_guessed_index_misses_on_its_tags_alone() {
        let m = read_at();
        let p = guess(TagSet::LIST, TagSet::INT);
        let numbers = || list_of(ints(&[10, 20, 30]));
        let reading = |xs: Value, i: Value| vec![xs, i, Value::Null];
        for mode in [Mode::Promoted, Mode::Frame, Mode::Checked] {
            // The guess holds: the element is read where it lies.
            let (stop, frame, host) =
                once(&m, mode, Some(&p), reading(numbers(), Value::Int(1)), 2);
            assert_eq!(stop, Stop::At(2), "{mode:?}");
            assert!(
                matches!(frame[2], Value::Int(20)),
                "{mode:?}: {}",
                frame[2].repr()
            );
            assert!(host.list_calls.is_empty(), "{mode:?}");
            assert!(host.again_calls.is_empty() && host.quick_calls.is_empty());
            // An index that is no int: the interpreter's, and the
            // runtime was asked for nothing first. With registers held
            // the index is held as an int from the landing on, and the
            // body leaves there.
            let (stop, _, host) = once(&m, mode, Some(&p), reading(numbers(), text("k")), 2);
            let held = mode == Mode::Promoted;
            assert_eq!(stop, Stop::At(if held { 0 } else { 2 }), "{mode:?}");
            assert_eq!(host.again_calls.len(), usize::from(!held), "{mode:?}");
            assert!(
                host.quick_calls.is_empty() && host.list_calls.is_empty(),
                "{mode:?}"
            );
            // An object that is no list: its tag says so before `list`
            // is asked.
            let (_, _, host) = once(&m, mode, Some(&p), reading(text("abc"), Value::Int(1)), 2);
            assert_eq!(host.again_calls, vec![0], "{mode:?}");
            assert!(
                host.quick_calls.is_empty() && host.list_calls.is_empty(),
                "{mode:?}"
            );
            // An element that owns memory is shared.
            let strings = list_of(vec![text("a"), text("b")]);
            let (stop, frame, host) = once(&m, mode, Some(&p), reading(strings, Value::Int(1)), 2);
            assert_eq!((stop, frame[2].repr().as_str()), (Stop::At(2), "\"b\""));
            assert!(host.again_calls.is_empty() && host.quick_calls.is_empty());
            // An index past the end: `quick` is asked first, as with no
            // profile.
            let (_, _, host) = once(&m, mode, Some(&p), reading(numbers(), Value::Int(9)), 2);
            assert!(host.list_calls.is_empty(), "{mode:?}");
            assert_eq!(
                (host.quick_calls.as_slice(), host.again_calls.as_slice()),
                ([0].as_slice(), [0].as_slice()),
                "{mode:?}"
            );
        }
        // With no profile every one of them asks `quick` first. An object
        // that is no list is found by its tag there too.
        for (xs, i) in [(numbers(), text("k")), (text("abc"), Value::Int(1))] {
            let (_, _, host) = once(&m, Mode::Promoted, None, reading(xs, i), 2);
            assert_eq!(
                (host.quick_calls.as_slice(), host.again_calls.as_slice()),
                ([0].as_slice(), [0].as_slice())
            );
            assert!(host.list_calls.is_empty(), "{:?}", host.list_calls);
        }
        // A write: the same two tests, and a value that owns memory is
        // no failed guess.
        let m = write_at();
        let writing = |xs: Value, i: Value, v: Value| vec![xs, i, v];
        let xs = numbers();
        let (stop, frame, host) = once(
            &m,
            Mode::Frame,
            Some(&p),
            writing(xs, Value::Int(1), Value::Int(7)),
            3,
        );
        assert_eq!(stop, Stop::At(3));
        assert_eq!(elements(&frame[0]), ["10", "7", "30"]);
        assert!(host.again_calls.is_empty() && host.quick_calls.is_empty());
        let (_, frame, host) = once(
            &m,
            Mode::Frame,
            Some(&p),
            writing(numbers(), text("k"), Value::Int(7)),
            3,
        );
        assert_eq!(
            (
                host.again_calls.as_slice(),
                host.quick_calls.len(),
                host.list_calls.len()
            ),
            ([0].as_slice(), 0, 0)
        );
        assert_eq!(elements(&frame[0]), ["10", "20", "30"]);
        let (_, _, host) = once(
            &m,
            Mode::Frame,
            Some(&p),
            writing(text("abc"), Value::Int(1), Value::Int(7)),
            3,
        );
        assert_eq!(
            (
                host.again_calls.as_slice(),
                host.quick_calls.len(),
                host.list_calls.len()
            ),
            ([0].as_slice(), 0, 0)
        );
        // A value that owns memory is no failed guess either.
        let (_, frame, host) = once(
            &m,
            Mode::Frame,
            Some(&p),
            writing(numbers(), Value::Int(1), text("v")),
            3,
        );
        assert_eq!(elements(&frame[0]), ["10", "\"v\"", "30"]);
        assert!(host.quick_calls.is_empty() && host.again_calls.is_empty());
        // Over one that nobody else has, which the runtime frees.
        let (_, _, host) = once(
            &m,
            Mode::Frame,
            Some(&p),
            writing(list_of(vec![text("old")]), Value::Int(0), text("v")),
            3,
        );
        assert_eq!(
            (host.quick_calls.as_slice(), host.again_calls.as_slice()),
            ([0].as_slice(), [0].as_slice())
        );
    }

    /// In a loop a guessed read keeps the list in view from turn to
    /// turn: the object's tag is tested where it is looked into first, and
    /// nowhere else.
    #[test]
    fn a_guessed_read_in_a_loop_asks_for_nothing() {
        let p = profile_of(
            0,
            vec![
                (6, operands(TagSet::LIST, TagSet::INT)),
                (8, operands(TagSet::INT, TagSet::INT)),
            ],
        );
        let (code, rows) = load_from(&sum_list(), Rule::Loops, Mode::Promoted, Some(&p));
        let mut frame = summing(list_of(ints(&[10, 20, 30, 40])), 0, 0);
        let mut host = Recording::default();
        let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(10));
        assert!(matches!(frame[1], Value::Int(100)), "{}", frame[1].repr());
        assert_eq!(ctx.steps_left, 996);
        assert!(host.list_calls.is_empty());
        assert!(host.again_calls.is_empty() && host.quick_calls.is_empty());
        // The add saw two ints, so the element is held as an int from
        // the read on. A float among the elements is then no miss of
        // the add: the body leaves after the read that gave it, and
        // nothing is asked of the interpreter.
        let floats = || {
            list_of(vec![
                Value::Int(1),
                Value::float(0.5),
                Value::Int(2),
                Value::Int(3),
            ])
        };
        let mut frame = summing(floats(), 0, 0);
        let mut host = Recording::default();
        let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(7), "the pc after the read");
        assert!(ctx.flags & Context::LEFT_ON_A_GUESS != 0);
        assert!(host.again_calls.is_empty() && host.quick_calls.is_empty());
        assert!(matches!(frame[1], Value::Int(1)), "{}", frame[1].repr());
        assert_eq!(frame[6].repr(), "0.5");
        // With every register in the frame nothing is held: the float
        // is the miss of the add's operand guess, and the
        // interpreter's.
        let (code, rows) = load_from(&sum_list(), Rule::Loops, Mode::Frame, Some(&p));
        let mut frame = summing(floats(), 0, 0);
        let mut host = Recording {
            again_returns: vec![Stop::At(9)],
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(10));
        assert_eq!(host.again_calls, vec![8], "the add of the float");
        assert!(host.quick_calls.is_empty());
        assert!(matches!(frame[1], Value::Int(6)), "{}", frame[1].repr());
    }

    /// A result of proven type that the runtime wrote, just before a pc
    /// two ways meet at where the register is no longer held (#140).
    /// The inline form leaves the bool in a machine register and the
    /// way on to the meeting stores it; where the runtime ran the
    /// instruction instead, what it wrote is in the frame, and that is
    /// what goes on to the meeting.
    ///
    /// ```text
    /// 0 mov R1, R0         anything
    /// 1 testn R2 -> 3
    /// 2 not R1, R3         a bool on this way
    /// 3 ret R1             <- two ways meet: R1 is anything
    /// ```
    #[test]
    fn a_proven_result_the_runtime_wrote_goes_on_to_where_two_ways_meet() {
        let m = module(function(
            4,
            4,
            vec![
                Instr::abc(Op::MOV, 1, 0, 0),
                Instr::asbx(Op::TESTN, 2, 1),
                Instr::abc(Op::NOT, 1, 3, 0),
                Instr::abc(Op::RET, 1, 0, 0),
            ],
        ));
        for wrote in [true, false] {
            let mut after = Vec::new();
            for mode in [Mode::Frame, Mode::Promoted, Mode::Checked] {
                let (code, rows) = load(&m, Rule::Every, mode);
                // A string machine code has no `not` for: the runtime
                // runs the instruction and writes its answer.
                let mut frame = vec![text("s"), Value::Null, Value::bool(true), text("t")];
                let mut host = Recording {
                    quick_returns: vec![(1, Some((1, Value::bool(wrote))))],
                    ..Recording::default()
                };
                let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
                assert_eq!(stop, Stop::At(3), "{mode:?}");
                assert_eq!(host.quick_calls, vec![2], "{mode:?}");
                assert!(host.again_calls.is_empty(), "{mode:?}");
                assert_eq!(
                    frame[1].repr(),
                    wrote.to_string(),
                    "{mode:?}: what the runtime wrote"
                );
                after.push(frame[1].repr());
            }
            assert!(after.iter().all(|r| *r == after[0]), "{after:?}");
            // The same where the runtime does not run the instruction
            // where the frame stands and the interpreter does.
            for mode in [Mode::Frame, Mode::Promoted, Mode::Checked] {
                let (code, rows) = load(&m, Rule::Every, mode);
                let mut frame = vec![text("s"), Value::Null, Value::bool(true), text("t")];
                let mut host = Recording {
                    again_returns: vec![Stop::At(3)],
                    again_writes: vec![(1, Value::bool(wrote))],
                    ..Recording::default()
                };
                let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
                assert_eq!(stop, Stop::At(3), "{mode:?}");
                assert_eq!(
                    (host.quick_calls.as_slice(), host.again_calls.as_slice()),
                    ([2].as_slice(), [2].as_slice()),
                    "{mode:?}"
                );
                assert_eq!(
                    frame[1].repr(),
                    wrote.to_string(),
                    "{mode:?}: what the interpreter wrote"
                );
            }
        }
        // An inline answer still goes on in the machine register and is
        // stored on the way: `not` of a bool.
        for mode in [Mode::Frame, Mode::Promoted] {
            let (code, rows) = load(&m, Rule::Every, mode);
            let mut frame = vec![
                text("s"),
                Value::Null,
                Value::bool(true),
                Value::bool(false),
            ];
            let mut host = Recording::default();
            let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            assert_eq!(stop, Stop::At(3), "{mode:?}");
            assert!(host.quick_calls.is_empty(), "{mode:?}");
            assert_eq!(frame[1].repr(), "true", "{mode:?}");
        }
    }

    /// Every mode's answer when the runtime runs the one instruction
    /// that writes `reg` in `m` (at `pc`, the last before a pc two ways
    /// meet at), for the answer `true` and for `false`: once with
    /// `quick` writing it, and once with `quick` declining and `again`
    /// writing it. The body is entered at pc 0 on `frame()` and stops
    /// at `stop`.
    fn the_runtimes_answer_goes_on(
        m: &Module,
        frame: &dyn Fn() -> Vec<Value>,
        (pc, reg, stop): (u32, u32, u32),
        said: &str,
    ) {
        for wrote in [true, false] {
            for by_again in [false, true] {
                for mode in ONE_BY_ONE {
                    let said = format!("{said}, {mode:?}, {wrote}, again: {by_again}");
                    let (code, rows) = load(m, Rule::Every, mode);
                    let mut frame = frame();
                    let mut host = match by_again {
                        false => Recording {
                            quick_returns: vec![(1, Some((reg, Value::bool(wrote))))],
                            ..Recording::default()
                        },
                        true => Recording {
                            again_returns: vec![Stop::At(pc + 1)],
                            again_writes: vec![(reg, Value::bool(wrote))],
                            ..Recording::default()
                        },
                    };
                    let (at, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
                    assert_eq!(at, Stop::At(stop), "{said}");
                    assert_eq!(host.quick_calls, vec![pc], "{said}");
                    assert_eq!(host.again_calls.len(), usize::from(by_again), "{said}");
                    assert_eq!(
                        frame[reg as usize].repr(),
                        wrote.to_string(),
                        "{said}: what the runtime wrote"
                    );
                }
            }
        }
    }

    /// #140 for a comparison: `==` of two lists, and `<` and `<=` of two
    /// strings, give a proven bool that the runtime writes, as the last
    /// instruction before a pc two ways meet at where the register is anything.
    ///
    /// ```text
    /// 0 mov R1, R0         anything
    /// 1 testn R2 -> 3
    /// 2 eq R1, R3, R4      a bool on this way (or lt, le)
    /// 3 ret R1             <- two ways meet
    /// ```
    #[test]
    fn a_comparison_the_runtime_ran_goes_on_to_where_two_ways_meet() {
        for op in [Op::EQ, Op::LT, Op::LE] {
            let m = module(function(
                5,
                5,
                vec![
                    Instr::abc(Op::MOV, 1, 0, 0),
                    Instr::asbx(Op::TESTN, 2, 1),
                    Instr::abc(op, 1, 3, 4),
                    Instr::abc(Op::RET, 1, 0, 0),
                ],
            ));
            // Two texts are equal or not without the runtime's word.
            let (x, y) = match op {
                Op::EQ => (list_of(ints(&[1])), list_of(ints(&[2]))),
                _ => (text("a"), text("b")),
            };
            let of_the_runtime = [text("s"), Value::Null, Value::bool(true), x, y];
            let frame = || of_the_runtime.to_vec();
            the_runtimes_answer_goes_on(&m, &frame, (2, 1, 3), &format!("{op:?}"));
            // Two ints are compared inline, and that answer is stored
            // on the way as it was.
            for mode in [Mode::Frame, Mode::Promoted] {
                let (code, rows) = load(&m, Rule::Every, mode);
                let mut frame = frame();
                frame[3] = Value::Int(1);
                frame[4] = Value::Int(2);
                let mut host = Recording::default();
                let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
                assert_eq!(stop, Stop::At(3), "{op:?} {mode:?}");
                assert!(host.quick_calls.is_empty(), "{op:?} {mode:?}");
                assert_eq!(
                    frame[1].repr(),
                    (op != Op::EQ).to_string(),
                    "{op:?} {mode:?}: 1 and 2"
                );
            }
        }
    }

    /// #140 where the two ways meet at a `forloop`: the turn that ran
    /// the comparison and the turn that skipped it, as the lowering
    /// writes `if c { y = s <= t }` in a counted loop. The first turn's
    /// answer is `false` and the second's `true`, so a register that
    /// was never loaded shows.
    ///
    /// ```text
    /// 0 mov R7, R0         y: anything
    /// 1 loadint R3, 0      the window: start,
    /// 2 loadint R4, 2        limit,
    /// 3 loadint R5, 1        step
    /// 4 forprep R3 -> 9
    /// 5 steps 1, 1         <- the loop
    /// 6 testn R1 -> 8
    /// 7 le R7, R0, R2      a bool on this way
    /// 8 forloop R3 -> 5    <- two ways meet
    /// 9 ret R7
    /// ```
    #[test]
    fn a_comparison_the_runtime_ran_goes_on_to_a_forloop_two_ways_meet_at() {
        let m = module(function(
            8,
            3,
            vec![
                Instr::abc(Op::MOV, 7, 0, 0),
                Instr::asbx(Op::LOADINT, 3, 0),
                Instr::asbx(Op::LOADINT, 4, 2),
                Instr::asbx(Op::LOADINT, 5, 1),
                Instr::asbx(Op::FORPREP, 3, 4),
                steps(1, 1),
                Instr::asbx(Op::TESTN, 1, 1),
                Instr::abc(Op::LE, 7, 0, 2),
                Instr::asbx(Op::FORLOOP, 3, -4),
                Instr::abc(Op::RET, 7, 0, 0),
            ],
        ));
        for by_again in [false, true] {
            for mode in [Mode::Frame, Mode::Promoted, Mode::Checked] {
                let said = format!("{mode:?}, again: {by_again}");
                let (code, rows) = load(&m, Rule::Every, mode);
                let mut frame = vec![text("a"), Value::bool(true), text("a")];
                frame.resize(8, Value::Null);
                let answers = [(7, Value::bool(false)), (7, Value::bool(true))];
                let mut host = match by_again {
                    false => Recording {
                        quick_returns: answers.iter().cloned().map(|w| (1, Some(w))).collect(),
                        ..Recording::default()
                    },
                    true => Recording {
                        again_returns: vec![Stop::At(8), Stop::At(8)],
                        again_writes: answers.to_vec(),
                        ..Recording::default()
                    },
                };
                let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
                assert_eq!(stop, Stop::At(9), "{said}");
                assert_eq!(host.quick_calls, vec![7, 7], "{said}: once a turn");
                assert_eq!(host.again_calls.len(), 2 * usize::from(by_again), "{said}");
                assert_eq!(frame[7].repr(), "true", "{said}: the last turn's answer");
                assert_eq!(ctx.steps_left, 98, "{said}");
            }
        }
    }

    /// #140 for a register the instruction does not write and that has
    /// its type only from it on: a counted loop's window, which
    /// `forprep` checks. Bytecode the lowering does not write: the pc
    /// after the `forprep` is also reached without it, so the window
    /// is anything there. A step of 2 is the interpreter's, which
    /// leaves the window in the frame; those three registers go on to
    /// the meeting as they are, with the loop's variable.
    ///
    /// ```text
    /// 0 testn R0 -> 2
    /// 1 forprep R1 -> 3    R1, R2, R3 are ints from here on; R4 = R1
    /// 2 ret R4             <- two ways meet: all four are anything
    /// 3 ret R4
    /// ```
    #[test]
    fn a_window_the_interpreter_checked_goes_on_to_where_two_ways_meet() {
        let m = module(function(
            5,
            4,
            vec![
                Instr::asbx(Op::TESTN, 0, 1),
                Instr::asbx(Op::FORPREP, 1, 1),
                Instr::abc(Op::RET, 4, 0, 0),
                Instr::abc(Op::RET, 4, 0, 0),
            ],
        ));
        let window = |step: i64| {
            vec![
                Value::bool(true),
                Value::Int(5),
                Value::Int(20),
                Value::Int(step),
                Value::Null,
            ]
        };
        for mode in [Mode::Frame, Mode::Promoted, Mode::Checked] {
            let (code, rows) = load(&m, Rule::Every, mode);
            // A step of 1 is machine code's.
            let mut frame = window(1);
            let mut host = Recording::default();
            let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            assert_eq!(stop, Stop::At(2), "{mode:?}");
            assert!(host.again_calls.is_empty(), "{mode:?}");
            let after: Vec<String> = frame.iter().map(Value::repr).collect();
            assert_eq!(after[1..], ["5", "20", "1", "5"], "{mode:?}");
            // A step of 2 is the interpreter's: it writes the loop's
            // variable and stands at the next pc.
            let mut frame = window(2);
            let mut host = Recording {
                again_returns: vec![Stop::At(2)],
                again_writes: vec![(4, Value::Int(5))],
                ..Recording::default()
            };
            let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            assert_eq!(stop, Stop::At(2), "{mode:?}");
            assert_eq!(host.again_calls, vec![1], "{mode:?}");
            assert!(host.quick_calls.is_empty(), "{mode:?}");
            let after: Vec<String> = frame.iter().map(Value::repr).collect();
            assert_eq!(
                after[1..],
                ["5", "20", "2", "5"],
                "{mode:?}: the window and the variable as the interpreter left them"
            );
        }
    }

    /// #140 for a register that was held as the same type before the
    /// instruction wrote it again: the machine register has the old
    /// bool, and what the runtime wrote is what goes on.
    ///
    /// ```text
    /// 0 testn R2 -> 3
    /// 1 loadbool R1, 0     a bool, held
    /// 2 not R1, R3         a bool again
    /// 3 ret R1             <- two ways meet: R1 is anything
    /// ```
    #[test]
    fn a_result_over_a_register_held_as_its_type_goes_on_to_where_two_ways_meet() {
        let m = module(function(
            4,
            4,
            vec![
                Instr::asbx(Op::TESTN, 2, 2),
                Instr::abx(Op::LOADBOOL, 1, 0),
                Instr::abc(Op::NOT, 1, 3, 0),
                Instr::abc(Op::RET, 1, 0, 0),
            ],
        ));
        let frame = || vec![Value::Null, Value::Int(7), Value::bool(true), text("t")];
        the_runtimes_answer_goes_on(&m, &frame, (2, 1, 3), "not over a held bool");
    }

    // ----- held guesses (decision 0010, sections 1 to 4) --------------------

    /// Whether the body set the mark of a guess's leave before it
    /// returned.
    fn marked(ctx: &Context) -> bool {
        ctx.flags & Context::LEFT_ON_A_GUESS != 0
    }

    fn floats_of(values: &[f64]) -> Vec<Value> {
        values.iter().map(|v| Value::float(*v)).collect()
    }

    /// The frame of `scale` as the call makes it.
    fn scaling(xs: Value, k: Value) -> Vec<Value> {
        let mut frame = vec![xs, k];
        frame.resize(9, Value::Null);
        frame
    }

    fn reprs(frame: &[Value]) -> Vec<String> {
        frame.iter().map(Value::repr).collect()
    }

    /// A held guess that holds: the argument is read once at the
    /// landing, each element is compared once where the read wrote it,
    /// and the loop runs to its end with nothing asked of the runtime
    /// but the list's elements, once. No mark is set.
    #[test]
    fn a_held_guess_that_holds_runs_in_machine_code_to_the_end() {
        let (code, rows) = load_from(&scale(), Rule::Every, Mode::Promoted, Some(&scale_seen()));
        let mut frame = scaling(list_of(floats_of(&[1.0, 2.0, 3.0])), Value::float(2.0));
        let mut host = Recording::default();
        let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(11), "the return is the VM's");
        assert!(
            matches!(frame[2], Value::Float(v) if v.get() == 12.0),
            "{}",
            frame[2].repr()
        );
        assert_eq!(ctx.steps_left, 997, "a step a turn");
        assert!(host.list_calls.is_empty(), "nothing is asked");
        assert!(host.again_calls.is_empty() && host.quick_calls.is_empty());
        assert!(host.run_calls.is_empty());
        assert!(!marked(&ctx), "no guess failed");
    }

    /// A landing that finds another tag in a register held on a guess
    /// leaves at its own pc: nothing was run and nothing is written,
    /// the steps are the ones it was given, and the mark is set. At the
    /// function's entry and at the loop's first pc alike.
    #[test]
    fn a_landing_that_finds_another_tag_leaves_there_with_nothing_written() {
        let (code, rows) = load_from(&scale(), Rule::Every, Mode::Promoted, Some(&scale_seen()));
        for k in [Value::Int(2), text("two"), Value::Null] {
            let mut frame = scaling(list_of(floats_of(&[1.0, 2.0, 3.0])), k);
            let before = reprs(&frame);
            let mut host = Recording::default();
            let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 1_000, &mut host);
            assert_eq!(stop, Stop::At(0), "{}", before[1]);
            assert!(marked(&ctx), "{}: the leave is a guess's", before[1]);
            assert_eq!(reprs(&frame), before, "nothing was written");
            assert_eq!(ctx.steps_left, 1_000);
            assert!(host.again_calls.is_empty() && host.quick_calls.is_empty());
            assert!(host.list_calls.is_empty() && host.clear_calls.is_empty());
        }
        // The loop's landing reads the argument, the sum and the
        // window: turn 1, with a string where the float was.
        let mut frame = scaling(list_of(floats_of(&[1.0, 2.0, 3.0])), text("two"));
        frame[2] = Value::float(2.0);
        for (r, v) in [(3, 1), (4, 3), (5, 1), (6, 1)] {
            frame[r] = Value::Int(v);
        }
        let before = reprs(&frame);
        let mut host = Recording::default();
        let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(5));
        assert!(marked(&ctx));
        assert_eq!(reprs(&frame), before);
        assert_eq!(ctx.steps_left, 1_000, "the mark at pc 5 was not counted");
        // A sum that is no float there is a fact that rests on the
        // guesses (the pass derived it from them): a leave too, and no
        // defect.
        let mut frame = scaling(list_of(floats_of(&[1.0, 2.0, 3.0])), Value::float(2.0));
        frame[2] = Value::Int(2);
        for (r, v) in [(3, 1), (4, 3), (5, 1), (6, 1)] {
            frame[r] = Value::Int(v);
        }
        let mut host = Recording::default();
        let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(5));
        assert!(marked(&ctx));
    }

    /// An instruction whose result is held on a guess and comes out
    /// another type: the body leaves at the next pc with the
    /// instruction complete. The result is in the frame as the
    /// instruction left it, every other register held there is written
    /// back, the steps counted so far are in the context, and the mark
    /// is set. The interpreter finishes the turn, and the body is
    /// entered again at the loop's first pc, where every register it
    /// holds is of its type again: that turn is machine code.
    #[test]
    fn a_result_of_another_type_leaves_at_the_next_pc_and_the_next_turn_comes_back() {
        let (code, rows) = load_from(&scale(), Rule::Every, Mode::Promoted, Some(&scale_seen()));
        let xs = list_of(vec![Value::float(1.0), Value::Int(7), Value::float(3.0)]);
        let mut frame = scaling(xs, Value::float(2.0));
        let mut host = Recording::default();
        let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(7), "the pc after the read");
        assert!(marked(&ctx));
        assert_eq!(ctx.steps_left, 998, "two marks were counted");
        assert!(host.again_calls.is_empty() && host.quick_calls.is_empty());
        // The frame the bytecode has at pc 7 of turn 1: the sum of
        // turn 0, the window and the loop's variable at 1, and the int
        // the read left. Turn 0's product is not in it: the turn's own
        // product writes that register before anybody reads it.
        assert_eq!(
            reprs(&frame)[1..],
            ["2.0", "2.0", "1", "3", "1", "1", "7", "null"],
            "written back, and the element as it was read; turn 0's product, which nobody reads again, was stored at no turn"
        );
        // The interpreter runs the rest of the turn: the product, the
        // sum, the `forloop`.
        frame[8] = Value::float(14.0);
        frame[2] = Value::float(16.0);
        frame[3] = Value::Int(2);
        frame[6] = Value::Int(2);
        let mut host = Recording::default();
        let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 998, &mut host);
        assert_eq!(stop, Stop::At(11), "the last turn ran in machine code");
        assert!(!marked(&ctx));
        assert!(
            matches!(frame[2], Value::Float(v) if v.get() == 22.0),
            "{}",
            frame[2].repr()
        );
        assert_eq!(ctx.steps_left, 997);
    }

    /// `fn(xs) { t = 0; for x in xs { t = t + x }; return t }`.
    ///
    /// ```text
    /// 0 loadint R1, 0      t
    /// 1 mov R2, R0         what the loop walks
    /// 2 iterprep R2        R3 = its items, R4 = 0
    /// 3 iternext R2 -> 7   <- the loop: R5 = the next item, R4 = R4 + 1
    /// 4 steps 1, 1
    /// 5 add R1, R1, R5
    /// 6 loop -> 3
    /// 7 ret R1
    /// ```
    fn sum_items() -> Module {
        module(function(
            6,
            1,
            vec![
                Instr::asbx(Op::LOADINT, 1, 0),
                Instr::abc(Op::MOV, 2, 0, 0),
                Instr::abc(Op::ITERPREP, 2, 0, 0),
                Instr::asbx(Op::ITERNEXT, 2, 3),
                steps(1, 1),
                Instr::abc(Op::ADD, 1, 1, 5),
                Instr::asbx(Op::LOOP, 0, -4),
                Instr::abc(Op::RET, 1, 0, 0),
            ],
        ))
    }

    /// The frame of `sum_items` at the loop's start: `items` is what
    /// `iterprep` made, `at` the count of those taken, `t` the sum.
    fn walking(items: Value, at: i64, t: i64) -> Vec<Value> {
        vec![
            Value::Null,
            Value::Int(t),
            Value::Null,
            items,
            Value::Int(at),
            Value::Null,
        ]
    }

    /// `iternext` writes two registers: the item, held on a guess, and
    /// its count, a proven int it leaves in a machine register. When
    /// the item is of another type the count is written back with the
    /// sum, or the interpreter would take the same item again; the item
    /// keeps what the instruction left, a value that owns memory
    /// included. The mark of the turn is not counted: the leave is
    /// before it.
    #[test]
    fn a_leave_writes_back_what_the_guarded_instruction_left_in_machine_registers() {
        let p = profile_of(0, vec![(5, operands(TagSet::INT, TagSet::INT))]);
        let (code, rows) = load_from(&sum_items(), Rule::Every, Mode::Promoted, Some(&p));
        // All ints: to the end.
        let mut frame = walking(list_of(ints(&[1, 2, 3])), 0, 0);
        let mut host = Recording::default();
        let (stop, ctx) = enter(&code, &rows, 3, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(7));
        assert!(matches!(frame[1], Value::Int(6)), "{}", frame[1].repr());
        assert!(!marked(&ctx));
        // A float, which machine code copies, and a string, which the
        // runtime puts in the item's register.
        for odd in [Value::float(0.5), text("s")] {
            let said = odd.repr();
            let items = list_of(vec![Value::Int(1), odd, Value::Int(2)]);
            let mut frame = walking(items, 0, 0);
            let mut host = Recording::default();
            let (stop, ctx) = enter(&code, &rows, 3, &mut frame, 1_000, &mut host);
            assert_eq!(stop, Stop::At(4), "{said}: the pc after the `iternext`");
            assert!(marked(&ctx), "{said}");
            assert_eq!(frame[5].repr(), said, "the item as it was taken");
            assert!(
                matches!(frame[4], Value::Int(2)),
                "{said}: the count of items taken is {}",
                frame[4].repr()
            );
            assert!(
                matches!(frame[1], Value::Int(1)),
                "{said}: the sum is {}",
                frame[1].repr()
            );
            assert_eq!(ctx.steps_left, 999, "{said}: one turn's mark");
            assert!(host.again_calls.is_empty(), "{said}");
        }
    }

    /// A function with a burn holds no register on a guess: a value of
    /// another type meets the site's operand guess, whose miss is the
    /// interpreter's, and the body does not leave.
    #[test]
    fn a_function_with_a_burn_holds_no_guess() {
        let mut m = scale();
        m.main.requires_burn = true;
        let (code, rows) = load_from(&m, Rule::Every, Mode::Promoted, Some(&scale_seen()));
        let mut frame = scaling(list_of(floats_of(&[1.0, 2.0, 3.0])), Value::Int(2));
        // The interpreter is scripted to raise at the product, which
        // ends the body with that stop.
        let mut host = Recording {
            again_returns: vec![Stop::Raised(8)],
            ..Recording::default()
        };
        let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 1_000, &mut host);
        assert_eq!(host.again_calls, vec![8], "the product's operand guess");
        assert_eq!(stop, Stop::Raised(8));
        assert!(!marked(&ctx), "no guess is held, so none leaves");
    }

    /// The modes that keep every register in the frame hold no guess:
    /// from the profile that holds two registers of `scale` when
    /// registers are held, a value of another type meets the site's
    /// operand guess there, and nothing leaves. The checked build
    /// compares only what the pass proved.
    #[test]
    fn the_modes_that_hold_no_register_hold_no_guess() {
        let seen = scale_seen();
        assert_eq!(cig_codegen::held_guesses(&scale(), &seen).len(), 2);
        for mode in [Mode::Frame, Mode::Checked] {
            let (code, rows) = load_from(&scale(), Rule::Every, mode, Some(&seen));
            let mut frame = scaling(list_of(floats_of(&[1.0, 2.0, 3.0])), Value::Int(2));
            let mut host = Recording {
                again_returns: vec![Stop::Raised(8)],
                ..Recording::default()
            };
            let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 1_000, &mut host);
            assert_eq!(host.again_calls, vec![8], "{mode:?}: the product's guess");
            assert_eq!(stop, Stop::Raised(8), "{mode:?}");
            assert!(!marked(&ctx), "{mode:?}");
        }
    }

    /// A register two sites saw two types of is not held, and each site
    /// keeps its operand guess: the body does not leave.
    #[test]
    fn a_register_two_sites_saw_two_types_of_keeps_its_operand_guesses() {
        let m = module(function(
            4,
            2,
            vec![
                Instr::abc(Op::ADD, 2, 0, 1),
                Instr::abc(Op::MUL, 3, 0, 1),
                Instr::abc(Op::RET, 3, 0, 0),
            ],
        ));
        let p = profile_of(
            0,
            vec![
                (0, operands(TagSet::INT, TagSet::INT)),
                (1, operands(TagSet::FLOAT, TagSet::FLOAT)),
            ],
        );
        let (code, rows) = load_from(&m, Rule::Every, Mode::Promoted, Some(&p));
        let mut frame = vec![Value::Int(2), Value::Int(3), Value::Null, Value::Null];
        let mut host = Recording {
            again_returns: vec![Stop::At(2)],
            ..Recording::default()
        };
        let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(2));
        assert!(matches!(frame[2], Value::Int(5)), "the sum, inline");
        assert_eq!(host.again_calls, vec![1], "the product's guess of floats");
        assert!(host.quick_calls.is_empty());
        assert!(!marked(&ctx));
    }

    /// Under the rule a build uses: the loop's first pc is a resume
    /// point of a body that holds a guess, and a body entered there
    /// runs the loop's turns in machine code.
    #[test]
    fn a_body_that_holds_a_guess_is_entered_at_its_loops_first_pc() {
        let p = profile_of(1, vec![(46, operands(TagSet::FLOAT, TagSet::FLOAT))]);
        let (code, rows) = load_from(&work_then_a_loop(), Rule::Loops, Mode::Promoted, Some(&p));
        assert_eq!(rows[0].resumes, vec![0, 45]);
        // Turn 1, as the interpreter leaves the frame at pc 45.
        let mut frame = vec![
            Value::Null,
            Value::float(1.5),
            Value::Int(10),
            Value::Int(1),
            Value::Int(3),
            Value::Int(1),
            Value::Int(1),
            Value::Null,
        ];
        let mut host = Recording::default();
        let (stop, gave, ctx) = comes_back(&code, &rows, 45, &mut frame, (1_000, 10), &mut host);
        assert_eq!(stop, None, "it gets to its return");
        assert!(matches!(gave, Value::Int(13)), "{}", gave.repr());
        assert!(!marked(&ctx));
        // And with another type in the argument it leaves there.
        frame[1] = text("k");
        frame[3] = Value::Int(1);
        frame[6] = Value::Int(1);
        let mut host = Recording::default();
        let (stop, ctx) = enter(&code, &rows, 45, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(45));
        assert!(marked(&ctx));
    }

    /// A guarded result just before a pc two ways meet at, where the
    /// register is no longer held: the guard is run on both paths, the
    /// inline one and the one where the runtime ran the instruction,
    /// and what goes on to the meeting is what the instruction wrote.
    ///
    /// ```text
    /// 0 loadint R1, 5
    /// 1 testn R2 -> 3
    /// 2 neg R1, R3         a float by the guess; an int on the other way
    /// 3 add R4, R1, R1
    /// 4 ret R4
    /// ```
    #[test]
    fn a_guarded_result_is_compared_on_both_paths_before_two_ways_meet() {
        let m = module(function(
            5,
            4,
            vec![
                Instr::asbx(Op::LOADINT, 1, 5),
                Instr::asbx(Op::TESTN, 2, 1),
                Instr::abc(Op::NEG, 1, 3, 0),
                Instr::abc(Op::ADD, 4, 1, 1),
                Instr::abc(Op::RET, 4, 0, 0),
            ],
        ));
        let p = profile_of(0, vec![(3, operands(TagSet::FLOAT, TagSet::FLOAT))]);
        assert_eq!(
            cig_codegen::held_guesses(&m, &p)
                .iter()
                .map(|g| g.reg)
                .collect::<Vec<_>>(),
            vec![1]
        );
        let (code, rows) = load_from(&m, Rule::Every, Mode::Promoted, Some(&p));
        let framed = |r3: Value| vec![Value::Null, Value::Null, Value::bool(true), r3, Value::Null];
        // Inline, and a float: on to the sum.
        let mut frame = framed(Value::float(1.5));
        let mut host = Recording::default();
        let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!(stop, Stop::At(4));
        assert_eq!(reprs(&frame)[1], "-1.5");
        assert_eq!(reprs(&frame)[4], "-3.0");
        assert!(!marked(&ctx));
        // Inline, and an int: the leave, with the int in the frame.
        let mut frame = framed(Value::Int(4));
        let mut host = Recording::default();
        let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!(stop, Stop::At(3));
        assert!(marked(&ctx));
        assert_eq!(reprs(&frame)[1], "-4");
        // The runtime ran the negation (of what machine code has no
        // form for) and wrote a float: that float goes on to the sum.
        let mut frame = framed(text("x"));
        let mut host = Recording {
            quick_returns: vec![(1, Some((1, Value::float(2.5))))],
            ..Recording::default()
        };
        let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!(host.quick_calls, vec![2]);
        assert_eq!(stop, Stop::At(4));
        assert_eq!(reprs(&frame)[1], "2.5", "what the runtime wrote");
        assert_eq!(reprs(&frame)[4], "5.0");
        assert!(!marked(&ctx));
        // And when it wrote a value of another type: the leave, with
        // that value in the frame.
        let mut frame = framed(text("x"));
        let mut host = Recording {
            quick_returns: vec![(1, Some((1, text("s"))))],
            ..Recording::default()
        };
        let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!(stop, Stop::At(3));
        assert!(marked(&ctx));
        assert_eq!(reprs(&frame)[1], "\"s\"");
    }

    /// A loop whose turn does twenty proven adds, then either calls,
    /// adds the result to an unknown and prints, or skips that; then
    /// twelve more adds, and a read of the sum by the loop's variable.
    /// The plan leaves the call, the sum and the print to the
    /// interpreter as one stretch, and the rest of the turn is machine
    /// code.
    ///
    /// ```text
    /// 0 loadint R1, 0
    /// 1..=3 the window: 0, 2, 1
    /// 4 forprep R8 -> 48
    /// 5 steps 1, 1         <- the loop
    /// 6..=25 add R1, R1, R11
    /// 26 loadint R5, 0
    /// 27 testn R2 -> 32
    /// 28 mov R12, R0       the callee
    /// 29 call R12          a float, by the profile
    /// 30 add R5, R12, R6
    /// 31 exhale R3
    /// 32..=43 add R1, R1, R11
    /// 44 getindex R7, R5, R11
    /// 45 nop
    /// 46 loadbool R2, 0    the next turn skips the call
    /// 47 forloop R8 -> 5
    /// 48 ret R7
    /// ```
    fn call_then_sum() -> Module {
        let mut code = vec![
            Instr::asbx(Op::LOADINT, 1, 0),
            Instr::asbx(Op::LOADINT, 8, 0),
            Instr::asbx(Op::LOADINT, 9, 2),
            Instr::asbx(Op::LOADINT, 10, 1),
            Instr::asbx(Op::FORPREP, 8, 43),
            steps(1, 1),
        ];
        code.extend(std::iter::repeat_n(Instr::abc(Op::ADD, 1, 1, 11), 20));
        code.extend([
            Instr::asbx(Op::LOADINT, 5, 0),
            Instr::asbx(Op::TESTN, 2, 4),
            Instr::abc(Op::MOV, 12, 0, 0),
            Instr::abc(Op::CALL, 12, 0, 0),
            Instr::abc(Op::ADD, 5, 12, 6),
            Instr::abc(Op::EXHALE, 3, 1, 0),
        ]);
        code.extend(std::iter::repeat_n(Instr::abc(Op::ADD, 1, 1, 11), 12));
        code.extend([
            Instr::abc(Op::GETINDEX, 7, 5, 11),
            Instr::abc(Op::NOP, 0, 0, 0),
            Instr::abx(Op::LOADBOOL, 2, 0),
            Instr::asbx(Op::FORLOOP, 8, -43),
            Instr::abc(Op::RET, 7, 0, 0),
        ]);
        module(function(13, 7, code))
    }

    /// A guess does not make a register a loop's scratch register. The
    /// profile saw the call give a float, so `R5 = R12 + R6` would be a
    /// number; this run's call gives a list, and the interpreter, which
    /// runs the call and the sum in one stretch and compares no tag,
    /// leaves a list in `R5` (the stretch's end holds neither register
    /// in a machine register, so nothing is compared there either).
    /// The next turn's `R5 = 0` is then the runtime's to make room for
    /// (the list is freed, not stored over),
    /// and the read of `R5` after it asks for its elements again and is
    /// the interpreter's, which raises: no element of the list that was
    /// there is read.
    #[test]
    fn a_register_the_interpreter_wrote_from_a_guessed_one_is_not_stored_over() {
        let p = profile_of(0, vec![(30, operands(TagSet::FLOAT, TagSet::LIST))]);
        let m = call_then_sum();
        assert_eq!(
            cig_codegen::held_guesses(&m, &p)
                .iter()
                .map(|g| g.reg)
                .collect::<Vec<_>>(),
            vec![12],
            "the call's result is held on the guess"
        );
        let (code, rows) = load_from(&m, Rule::Loops, Mode::Promoted, Some(&p));
        assert_eq!(
            rows[0].resumes,
            vec![5, 32],
            "the loop, and after the stretch"
        );
        let sum = list_of(ints(&[10, 20]));
        let Value::List(kept) = &sum else {
            unreachable!()
        };
        let kept = kept.clone();
        let mut frame = vec![Value::Null; 13];
        frame[1] = Value::Int(0);
        frame[2] = Value::bool(true);
        frame[6] = list_of(ints(&[20]));
        for (r, v) in [(8, 0), (9, 2), (10, 1), (11, 0)] {
            frame[r] = Value::Int(v);
        }
        let mut host = Recording {
            // The call gave a list, and the sum of two lists is one.
            run_returns: vec![Stop::At(32)],
            run_writes: vec![vec![(12, list_of(ints(&[10]))), (5, sum)]],
            // The read of an int by an int is the interpreter's error.
            again_returns: vec![Stop::Raised(44)],
            ..Recording::default()
        };
        assert_eq!(
            cigscript::held::Held::strong_count(&kept),
            2,
            "the test's and the host's"
        );
        let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!(
            host.run_calls,
            vec![(29, 32)],
            "the call and the sum, one stretch"
        );
        assert!(
            host.clear_calls.is_empty(),
            "this test has the list too: machine code lets go of it before the \
             second turn's `R5 = 0`"
        );
        assert_eq!(
            cigscript::held::Held::strong_count(&kept),
            1,
            "nothing holds the list the interpreter left: it is not leaked"
        );
        assert_eq!(
            host.again_calls,
            vec![44],
            "no view of the list it held is kept: the second read is the interpreter's"
        );
        assert_eq!(stop, Stop::Raised(44), "which raises, as the bytecode does");
        assert_eq!(frame[7].repr(), "10", "the first turn's read, and no other");
        assert_eq!(frame[5].repr(), "0");
        assert!(ctx.flags & Context::LEFT_ON_A_GUESS == 0);
    }

    /// [`scale`], with the product's register a float before the loop
    /// too: `p = k * k` ahead of it. So the register is held as a float
    /// at the loop's first pc, and nobody reads it there before the
    /// loop's own product writes it.
    ///
    /// ```text
    ///  0 loadk R2, 0.0      t
    ///  1 mul R8, R1, R1     p
    ///  2..=4 loadint        the window
    ///  5 forprep R3 -> 12
    ///  6 steps 1, 1         <- the loop
    ///  7 getindex R7, R0, R6
    ///  8 nop
    ///  9 mul R8, R7, R1
    /// 10 add R2, R2, R8
    /// 11 forloop R3 -> 6
    /// 12 ret R2
    /// ```
    fn scale_twice() -> Module {
        let mut f = function(
            9,
            2,
            vec![
                Instr::abx(Op::LOADK, 2, 0),
                Instr::abc(Op::MUL, 8, 1, 1),
                Instr::asbx(Op::LOADINT, 3, 0),
                Instr::asbx(Op::LOADINT, 4, 3),
                Instr::asbx(Op::LOADINT, 5, 1),
                Instr::asbx(Op::FORPREP, 3, 6),
                steps(1, 1),
                Instr::abc(Op::GETINDEX, 7, 0, 6),
                Instr::abc(Op::NOP, 0, 0, 0),
                Instr::abc(Op::MUL, 8, 7, 1),
                Instr::abc(Op::ADD, 2, 2, 8),
                Instr::asbx(Op::FORLOOP, 3, -6),
                Instr::abc(Op::RET, 2, 0, 0),
            ],
        );
        f.constants = vec![Constant::Float(0.0)];
        module(f)
    }

    fn scale_twice_seen() -> Profile {
        let floats = || operands(TagSet::FLOAT, TagSet::FLOAT);
        profile_of(
            0,
            vec![
                (1, floats()),
                (7, operands(TagSet::LIST, TagSet::INT)),
                (9, floats()),
                (10, floats()),
            ],
        )
    }

    /// The frame of [`scale_twice`] where its second turn starts, with
    /// `p` in the product's register.
    fn second_turn(p: Value) -> Vec<Value> {
        let mut frame = scaling(list_of(floats_of(&[1.0, 2.0, 3.0])), Value::float(2.0));
        frame[2] = Value::float(2.0);
        for (r, v) in [(3, 1), (4, 3), (5, 1), (6, 1)] {
            frame[r] = Value::Int(v);
        }
        frame[8] = p;
        frame
    }

    /// A landing compares the registers that are read again, and no
    /// other. The product's register is held as a float at the loop's
    /// first pc and written there before anybody reads it: whatever
    /// the interpreter left in it (the value a guess failed on, in the
    /// turn the interpreter finished) is no leave. A value that owns
    /// memory is freed, once, since the body's own write to it is a
    /// plain store; a number is left where it is. The turn is machine
    /// code.
    #[test]
    fn a_landing_does_not_compare_a_register_nobody_reads_again() {
        let (code, rows) = load_from(
            &scale_twice(),
            Rule::Every,
            Mode::Promoted,
            Some(&scale_twice_seen()),
        );
        for (left, freed) in [
            (text("left"), vec![8]),
            (Value::Int(5), vec![]),
            (Value::Null, vec![]),
            (Value::float(4.0), vec![]),
        ] {
            let was = left.repr();
            let mut frame = second_turn(left);
            let mut host = Recording::default();
            let (stop, ctx) = enter(&code, &rows, 6, &mut frame, 1_000, &mut host);
            assert_eq!(stop, Stop::At(12), "{was}: both turns ran");
            assert!(!marked(&ctx), "{was}: no leave");
            assert_eq!(host.clear_calls, freed, "{was}");
            assert!(
                matches!(frame[2], Value::Float(v) if v.get() == 12.0),
                "{was}: {}",
                frame[2].repr()
            );
            assert_eq!(ctx.steps_left, 998, "{was}");
            assert!(host.again_calls.is_empty() && host.quick_calls.is_empty());
        }
        // A register that is read again is compared as it was: the sum
        // as an int is the leave at the landing, with nothing written
        // and nothing freed.
        let mut frame = second_turn(text("left"));
        frame[2] = Value::Int(2);
        let before = reprs(&frame);
        let mut host = Recording::default();
        let (stop, ctx) = enter(&code, &rows, 6, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(6));
        assert!(marked(&ctx));
        assert_eq!(reprs(&frame), before, "nothing was written");
        assert!(host.clear_calls.is_empty(), "nothing was freed");
    }

    /// A way out stores the registers that are read again, and no
    /// other. At the return of [`scale`] that is the sum: the window,
    /// the loop's variable and the product stay in machine registers,
    /// and their places in the frame keep what they had (the element
    /// is in the frame because its guard read it there). The product,
    /// dead at the loop's first pc, was stored at no turn either.
    #[test]
    fn a_way_out_stores_the_registers_that_are_read_again_and_no_other() {
        let (code, rows) = load_from(&scale(), Rule::Every, Mode::Promoted, Some(&scale_seen()));
        let mut frame = scaling(list_of(floats_of(&[1.0, 2.0, 3.0])), Value::float(2.0));
        let mut host = Recording::default();
        let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(11));
        assert!(!marked(&ctx));
        assert_eq!(
            reprs(&frame)[1..],
            ["2.0", "12.0", "null", "null", "null", "null", "3.0", "null"],
            "the sum, and nothing nobody reads"
        );
        // With no profile the same: what is stored is what is read
        // again, whatever the types rest on.
        let (code, rows) = load(&scale(), Rule::Every, Mode::Promoted);
        let mut frame = scaling(list_of(floats_of(&[1.0, 2.0, 3.0])), Value::float(2.0));
        let mut host = Recording::default();
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(11));
        assert_eq!(
            reprs(&frame)[2..=6],
            ["12.0", "null", "null", "null", "null"],
            "no profile: the sum alone"
        );
    }

    /// The same where the interpreter is called in the middle of a
    /// loop. [`scale_twice`] over a list of two reads past its end in
    /// the third turn, and the read is the interpreter's: the frame it
    /// is handed has the sum, the window and the index, which it or a
    /// later instruction reads, and not the product of the turn
    /// before, which the turn's own product writes over.
    #[test]
    fn a_call_of_the_interpreter_is_handed_the_registers_that_are_read_again() {
        let (code, rows) = load_from(
            &scale_twice(),
            Rule::Every,
            Mode::Promoted,
            Some(&scale_twice_seen()),
        );
        let mut frame = scaling(list_of(floats_of(&[1.0, 2.0])), Value::float(2.0));
        let mut host = Recording {
            again_returns: vec![Stop::Raised(7)],
            ..Recording::default()
        };
        let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::Raised(7), "the read past the end");
        assert!(!marked(&ctx));
        assert_eq!(host.again_calls, vec![7]);
        assert_eq!(
            reprs(&frame)[1..],
            ["2.0", "6.0", "2", "3", "1", "2", "2.0", "null"],
            "the sum, the window and the index; the product was never stored"
        );
    }

    /// [`sum_if`] over strings with the test false at every turn: the
    /// add never runs, no item is compared with the float the add saw,
    /// and the walk ends in machine code with no leave.
    #[test]
    fn items_a_test_sends_past_the_recorded_read_are_no_leave() {
        let seen = profile_of(0, vec![(6, operands(TagSet::FLOAT, TagSet::FLOAT))]);
        let (code, rows) = load_from(&sum_if(), Rule::Every, Mode::Promoted, Some(&seen));
        // The frame where the walk starts: what `iterprep` made of
        // the list, none taken yet, the sum at 0.0.
        let mut frame = vec![
            Value::Null,
            Value::bool(false),
            Value::float(0.0),
            Value::Null,
            list_of(vec![text("a"), text("b"), text("c")]),
            Value::Int(0),
            Value::Null,
            Value::Null,
        ];
        let mut host = Recording::default();
        let (stop, ctx) = enter(&code, &rows, 3, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(8), "the walk ran to its end");
        assert!(!marked(&ctx), "no guess was held to fail");
        assert_eq!(ctx.steps_left, 997);
        assert!(host.again_calls.is_empty() && host.run_calls.is_empty());
    }

    /// A product nobody reads, in a register that is an int wherever
    /// the loop stands: `k * k` is put there before the loop too.
    ///
    /// ```text
    ///  0 loadint R2, 0      t
    ///  1 mul R8, R1, R1
    ///  2..=4 loadint        the window: 0, 2, 1
    ///  5 forprep R3 -> 12
    ///  6 steps 1, 1         <- the loop
    ///  7 getindex R7, R0, R6
    ///  8 nop
    ///  9 mul R8, R7, R1     nobody reads R8
    /// 10 add R2, R2, R7
    /// 11 forloop R3 -> 6
    /// 12 ret R2
    /// ```
    fn product_unread() -> Module {
        module(function(
            9,
            2,
            vec![
                Instr::asbx(Op::LOADINT, 2, 0),
                Instr::abc(Op::MUL, 8, 1, 1),
                Instr::asbx(Op::LOADINT, 3, 0),
                Instr::asbx(Op::LOADINT, 4, 2),
                Instr::asbx(Op::LOADINT, 5, 1),
                Instr::asbx(Op::FORPREP, 3, 6),
                steps(1, 1),
                Instr::abc(Op::GETINDEX, 7, 0, 6),
                Instr::abc(Op::NOP, 0, 0, 0),
                Instr::abc(Op::MUL, 8, 7, 1),
                Instr::abc(Op::ADD, 2, 2, 7),
                Instr::asbx(Op::FORLOOP, 3, -6),
                Instr::abc(Op::RET, 2, 0, 0),
            ],
        ))
    }

    /// After the runtime ran an instruction, a register it wrote that
    /// is held as a type and that nobody reads again is not compared:
    /// what it left there is freed where it owns memory, and the body
    /// goes on. The product overflows in the first turn, the
    /// interpreter is asked, and (as a test's host can) leaves a string. The
    /// register is an int at the product of the next turn too, whose
    /// write is therefore a plain store that tests nothing: the free
    /// after the runtime's call is the only one there is.
    #[test]
    fn what_the_runtime_left_in_a_register_nobody_reads_is_freed_and_no_leave() {
        let ints = || operands(TagSet::INT, TagSet::INT);
        let seen = profile_of(
            0,
            vec![
                (1, ints()),
                (7, operands(TagSet::LIST, TagSet::INT)),
                (9, ints()),
                (10, ints()),
            ],
        );
        let (code, rows) = load_from(&product_unread(), Rule::Every, Mode::Promoted, Some(&seen));
        let big = 1i64 << 62;
        let mut frame = scaling(list_of(ints_of(&[big, 3])), Value::Int(2));
        // The register is an int before the product too, so the form
        // is a proven one and its overflow is the interpreter's at
        // once.
        let mut host = Recording {
            again_returns: vec![Stop::At(10)],
            again_writes: vec![(8, text("left"))],
            ..Recording::default()
        };
        let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 1_000, &mut host);
        assert_eq!(host.again_calls, vec![9], "the product that overflowed");
        assert_eq!(host.clear_calls, vec![8], "the string is freed, once");
        assert_eq!(stop, Stop::At(12), "and both turns ran");
        assert!(!marked(&ctx));
        assert!(
            matches!(frame[2], Value::Int(v) if v == big + 3),
            "{}",
            frame[2].repr()
        );
        assert!(matches!(frame[8], Value::Null), "{}", frame[8].repr());
        assert!(host.quick_calls.is_empty());
    }

    /// On the way into a place two ways meet, a register the runtime
    /// wrote that is held on that way, not held past it and read by
    /// nobody is neither read back nor stored: its place keeps what the
    /// runtime wrote, whatever that is.
    ///
    /// ```text
    /// 0 testn R2 -> 2
    /// 1 sub R4, R0, R1     an int on this way; nobody reads R4
    /// 2 add R3, R0, R1     <- two ways meet
    /// 3 ret R3
    /// ```
    #[test]
    fn a_register_nobody_reads_is_not_read_back_where_two_ways_meet() {
        let m = module(function(
            5,
            3,
            vec![
                Instr::asbx(Op::TESTN, 2, 1),
                Instr::abc(Op::SUB, 4, 0, 1),
                Instr::abc(Op::ADD, 3, 0, 1),
                Instr::abc(Op::RET, 3, 0, 0),
            ],
        ));
        let ints = || operands(TagSet::INT, TagSet::INT);
        let seen = profile_of(0, vec![(1, ints()), (2, ints())]);
        let (code, rows) = load_from(&m, Rule::Every, Mode::Promoted, Some(&seen));
        let mut frame = vec![
            Value::Int(i64::MIN),
            Value::Int(1),
            Value::bool(true),
            Value::Null,
            Value::Null,
        ];
        let mut host = Recording {
            quick_returns: vec![(1, Some((4, text("left"))))],
            ..Recording::default()
        };
        let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 1_000, &mut host);
        assert_eq!(host.quick_calls, vec![1], "the difference that overflowed");
        assert_eq!(stop, Stop::At(3), "no leave where the ways meet");
        assert!(!marked(&ctx));
        assert!(
            matches!(frame[3], Value::Int(v) if v == i64::MIN + 1),
            "{}",
            frame[3].repr()
        );
        assert_eq!(
            frame[4].repr(),
            text("left").repr(),
            "as the runtime left it"
        );
        assert!(host.clear_calls.is_empty());
    }
}

// ----- what earlier builds lost (decision 0010, section 5) -------------------

/// [`scale_seen`] with marks on the one function: the pcs a guess left
/// at, the closed resume points, and how many builds lost.
fn scale_marked(left: &[u32], closed: &[u32], lost: u8) -> Profile {
    marked(scale_seen(), left, closed, lost)
}

/// `profile` with marks on its first function.
fn marked(mut profile: Profile, left: &[u32], closed: &[u32], lost: u8) -> Profile {
    let f = &mut profile.functions[0];
    f.left = left
        .iter()
        .map(|pc| profile::Left { pc: *pc, count: 1 })
        .collect();
    f.closed = closed.to_vec();
    f.lost = lost;
    profile
}

/// What [`cig_codegen::built_from`] says of [`scale`]'s one function
/// under the plan's rule.
fn scale_built(p: &Profile) -> cig_codegen::Built {
    cig_codegen::built_from(&scale(), Rule::Loops, Mode::Promoted, Some(p)).remove(0)
}

/// The registers a build holds on a guess.
fn held_regs(built: &cig_codegen::Built) -> Vec<u32> {
    built.held.iter().map(|held| held.reg).collect()
}

/// [`scale`]'s bodies from `p` under `rule`.
fn scale_from(rule: Rule, p: Option<&Profile>) -> cig_codegen::Bodies {
    bodies_from(&scale(), rule, Arch::X86_64, Mode::Promoted, p).expect("bodies")
}

/// A `left` at a pc: no register is held on a guess across that pc.
/// [`scale`] holds `k` (R1, what the call left), the sum (R2), the
/// loop's variable (R6), the element (R7) and the product (R8).
#[test]
fn a_left_mark_takes_every_register_held_across_its_pc() {
    let seen = scale_built(&scale_seen());
    assert_eq!(held_regs(&seen), [1, 2, 6, 7, 8], "the control: no mark");
    assert_eq!(seen.guessed, [6]);
    // At pc 0 only `k` is held and read again: the landing there
    // compares it, and nothing else.
    let at_the_call = scale_built(&scale_marked(&[0], &[], 0));
    assert_eq!(held_regs(&at_the_call), [2, 6, 7, 8]);
    // The product then reads `k` from the frame, behind a test.
    assert_eq!(at_the_call.guessed, [6, 8]);
    // At pc 8, the pc after the read that is guarded: the element, `k`
    // and the sum are held across it. The product is written there.
    // What it was made of is in doubt, so what the sum saw of it is too.
    // That leaves no guess to hold a register on.
    let after_the_read = scale_built(&scale_marked(&[8], &[], 0));
    assert_eq!(held_regs(&after_the_read), Vec::<u32>::new());
    // It reads both from the frame now, and what runs met there is no
    // guess either: that's what left.
    assert_eq!(after_the_read.guessed, [6]);
    // The count is not read: one window is the threshold.
    let mut often = scale_marked(&[8], &[], 0);
    often.functions[0].left[0].count = u8::MAX;
    assert_eq!(scale_built(&often), after_the_read);
    // A mark takes nothing but guesses: the same machine code's pcs,
    // and other bytes.
    for built in [&at_the_call, &after_the_read] {
        assert_eq!(built.native, seen.native);
        assert_eq!(built.resumes, seen.resumes);
        assert!(built.interp.is_empty() && built.closed.is_empty());
    }
    let code = |p: &Profile| scale_from(Rule::Loops, Some(p)).code;
    assert_ne!(code(&scale_marked(&[8], &[], 0)), code(&scale_seen()));
    // And `held_guesses` says the same of the build.
    let held = cig_codegen::held_guesses(&scale(), &scale_marked(&[8], &[], 0));
    assert!(held.is_empty(), "{held:?}");
}

/// A `closed` resume point whose region the records give a guess in:
/// the region is compiled with no guess. [`scale`]'s loop is pcs 5 to
/// 10, and its body under the plan's rule is that loop.
#[test]
fn a_closed_point_with_a_guess_in_its_region_is_compiled_without_it() {
    let seen = scale_built(&scale_seen());
    assert_eq!(
        (seen.native.clone(), seen.resumes.clone()),
        (vec![5, 6, 7, 8, 9, 10], vec![5])
    );
    let closed = scale_built(&scale_marked(&[], &[5], 0));
    // No register is held in the region and no site of it is guessed.
    assert_eq!(closed.held, []);
    assert_eq!(closed.guessed, Vec::<u32>::new());
    assert_eq!(closed.closed, [5, 6, 7, 8, 9, 10]);
    // It keeps its machine code and its way in.
    assert_eq!(closed.interp, Vec::<u32>::new());
    assert_eq!((closed.native, closed.resumes), (seen.native, seen.resumes));
    // The loop is all of the body, so the body is the one a build
    // from no profile makes, byte for byte, and not the profile's.
    let made = scale_from(Rule::Loops, Some(&scale_marked(&[], &[5], 0)));
    assert_eq!(made.code, scale_from(Rule::Loops, None).code);
    assert_ne!(made.code, scale_from(Rule::Loops, Some(&scale_seen())).code);
    // A guess that fails at every turn leaves a `left` and a `closed`
    // in the same run. Here the records hold registers in the loop and
    // guess no operand, and a `left` at pcs 8 and 9 takes every one of
    // them. The region still had a guess to drop, by the records: it
    // keeps its machine code for the one build without it, and is not
    // the interpreter's as a region with no guess would be.
    let floats = || operands(TagSet::FLOAT, TagSet::FLOAT);
    let held_alone = || profile_of(0, vec![(8, floats()), (9, floats())]);
    let alone = scale_built(&held_alone());
    assert_eq!(held_regs(&alone), [1, 2, 7, 8], "the control");
    assert_eq!(alone.guessed, Vec::<u32>::new(), "the control");
    let both = scale_built(&marked(held_alone(), &[8, 9], &[5], 0));
    assert_eq!(both.held, []);
    assert_eq!(both.interp, Vec::<u32>::new());
    assert_eq!(both.native, [5, 6, 7, 8, 9, 10]);
    // A point inside the loop has the same region: the innermost loop
    // that holds it, whole.
    assert_eq!(
        scale_built(&scale_marked(&[], &[9], 0)).closed,
        [5, 6, 7, 8, 9, 10]
    );
    // One before the loop reaches through it.
    let before = scale_built(&scale_marked(&[], &[3], 0));
    assert_eq!(before.closed, [3, 4, 5, 6, 7, 8, 9, 10]);
}

/// A `closed` resume point with no guess in its region: the body that lost
/// there may have been lean, or have believed the program's text, whatever is
/// recorded there. So the region is compiled once more, for whatever comes.
/// The second loss takes it.
#[test]
fn a_closed_point_with_no_guess_in_its_region_is_compiled_for_whatever_comes() {
    // The product met ints and floats, which is no guess: neither a
    // register nor an operand is held to a kind.
    let numbers = || TagSet::INT.join(TagSet::FLOAT);
    let product = || profile_of(0, vec![(8, operands(numbers(), numbers()))]);
    // A guess the records give elsewhere is no guess in the region: the
    // sites of pc 0 to 4 are none of the loop's.
    let ints = || operands(TagSet::INT, TagSet::INT);
    let elsewhere = || profile_of(0, vec![(2, ints())]);
    let nothing = || profile_of(0, Vec::new());
    for seen in [&product as &dyn Fn() -> Profile, &elsewhere, &nothing] {
        let open = scale_built(&seen());
        assert_eq!((&open.held[..], &open.guessed[..]), (&[][..], &[][..]));
        for lost in [0, 1] {
            let closed = scale_built(&marked(seen(), &[], &[5], lost));
            assert_eq!(closed.interp, Vec::<u32>::new(), "{lost}");
            assert_eq!(closed.closed, [5, 6, 7, 8, 9, 10], "{lost}");
            assert_eq!(
                (&closed.native, &closed.resumes),
                (&open.native, &open.resumes)
            );
        }
        let twice = scale_built(&marked(seen(), &[], &[5], 2));
        assert_eq!(twice.interp, [5, 6, 7, 8, 9, 10]);
        assert_eq!((twice.native, twice.resumes), (vec![], vec![]));
    }
}

/// The region of a `closed` resume point is the interpreter's once two builds
/// have lost, with no machine code and no resume point, and where nothing else
/// pays the plan's own rule gives no body.
#[test]
fn a_closed_point_is_the_interpreters_once_two_builds_have_lost() {
    let nothing_seen = || profile_of(0, Vec::new());
    // The control: with no mark the loop is machine code.
    let open = scale_built(&nothing_seen());
    assert_eq!(
        (open.native, open.resumes),
        (vec![5, 6, 7, 8, 9, 10], vec![5])
    );
    let p = marked(nothing_seen(), &[], &[5], 2);
    let closed = scale_built(&p);
    assert_eq!(closed.interp, [5, 6, 7, 8, 9, 10]);
    assert_eq!((closed.native, closed.resumes), (vec![], vec![]));
    let made = scale_from(Rule::Loops, Some(&p));
    assert!(made.bodies.is_empty() && made.code.is_empty());
    let o = &made.report[0];
    assert!(!o.compiled && o.weighed, "{o:?}");
    assert_eq!(o.why, "none of its loops would run faster as machine code");
    // With a body for every function the region is a stretch, the VM
    // enters nowhere in it, and the rest is machine code as it was.
    let every = cig_codegen::built_from(&scale(), Rule::Every, Mode::Promoted, Some(&p)).remove(0);
    assert_eq!(
        (every.native, every.resumes),
        (vec![0, 1, 2, 3, 4], vec![0])
    );
    let made = scale_from(Rule::Every, Some(&p));
    assert_eq!(made.bodies.len(), 1);
    assert_eq!(made.bodies[0].resumes, [0]);
    assert_eq!(made.report[0].native, [0, 1, 2, 3, 4]);
}

/// A call written in place is a guess as an operand's is, whatever its
/// arguments are proven: in a closed point's region there is none, and none
/// after two lost builds. A `left` where the bytecode goes on after one takes
/// what the callee's records or the caller's own say of its result.
#[test]
fn a_mark_takes_a_call_that_is_written_in_place() {
    let built = |m: &Module, seen: &Profile| {
        cig_codegen::built_from(m, Rule::Every, Mode::Promoted, Some(seen)).remove(0)
    };
    let nothing_seen = || profile_of(0, Vec::new());
    let m = loop_that_calls(add());
    let open = built(&m, &nothing_seen());
    assert_eq!(open.in_place, [8], "the control");
    // The loop's head, and a point in it: the region is the loop, which has a
    // guess to drop and so keeps its machine code for one more build.
    for closed in [5, 9] {
        let once = built(&m, &marked(nothing_seen(), &[], &[closed], 0));
        assert_eq!(once.in_place, Vec::<u32>::new(), "{closed}");
        assert_eq!(once.interp, Vec::<u32>::new(), "{closed}");
        assert!(once.native.contains(&9), "{closed}");
    }
    // One before the loop goes through it, one behind it does not.
    let before = built(&m, &marked(nothing_seen(), &[], &[0], 0));
    assert_eq!(before.in_place, Vec::<u32>::new());
    let lost = built(&m, &marked(nothing_seen(), &[], &[], 2));
    assert_eq!(lost.in_place, Vec::<u32>::new());
    // A `left` after the call takes nothing of a sum, whose type is proven.
    let left = built(&m, &marked(nothing_seen(), &[9], &[], 0));
    assert_eq!(left.in_place, [8]);
    // A quotient's type is a guess: the caller's, by the sum after the call,
    // or the callee's, by the sum that reads it there.
    let ints = || operands(TagSet::INT, TagSet::INT);
    let halved = Instr::abc(Op::DIVK, 2, 1, 0);
    let mut by_the_caller = loop_that_calls(small(vec![halved], vec![Constant::Int(2)]));
    by_the_caller.main.instrs[9] = Instr::abc(Op::ADD, 0, 0, 5);
    let and_one = Instr::abc(Op::ADDK, 2, 2, 1);
    let constants = vec![Constant::Int(2), Constant::Int(1)];
    let by_the_callee = loop_that_calls(small(vec![halved, and_one], constants));
    for (m, func, pc) in [(&by_the_caller, 0, 9), (&by_the_callee, 1, 2)] {
        let seen = || {
            let mut seen = profile_of(0, Vec::new());
            let sites = profile_of(func, vec![(pc, ints())]).functions;
            seen.functions.retain(|f| f.index != func);
            seen.functions.extend(sites);
            seen
        };
        assert_eq!(built(m, &nothing_seen()).in_place, Vec::<u32>::new());
        assert_eq!(built(m, &seen()).in_place, [8], "fn{func}");
        let mut marks = seen();
        if marks.functions.iter().all(|f| f.index != 0) {
            marks.functions.extend(nothing_seen().functions);
        }
        let of_the_caller = marks.functions.iter_mut().find(|f| f.index == 0);
        let of_the_caller = of_the_caller.expect("a record of the caller");
        of_the_caller.left = vec![profile::Left { pc: 9, count: 1 }];
        assert_eq!(built(m, &marks).in_place, Vec::<u32>::new(), "fn{func}");
    }
}

/// A call that no loop holds is in place where a run was seen to come to the
/// function it is in, or something says that it is called over and over: a loop
/// here. Elsewhere it is a call of the other one's body.
#[test]
fn a_call_in_a_line_is_in_place_where_the_function_is_called_again() {
    // `g(xs, i) { f(xs, i); f(xs, i) ... }`, eight times.
    let mut work = vec![steps(0, 1)];
    for _ in 0..8 {
        work.extend([
            Instr::abc(Op::MOV, 3, 0, 0),
            Instr::abc(Op::MOV, 4, 1, 0),
            Instr::abc(Op::CALLF, 2, 2, 0),
        ]);
    }
    work.push(Instr::abc(Op::RET, 2, 0, 0));
    let mut g = function(6, 2, work);
    g.kind = FuncKind::Pull;
    g.callees = vec![2];
    let mut m = loop_that_calls(g);
    let element = small(vec![Instr::abc(Op::GETINDEX, 2, 0, 1)], Vec::new());
    m.main.children.push(element);
    let calls = |seen: Option<&Profile>| {
        let built = cig_codegen::built_from(&m, Rule::Loops, Mode::Promoted, seen);
        [0, 1].map(|func: usize| built[func].placed.len())
    };
    // In the loop it is `g`, and the eight in it.
    assert_eq!(calls(Some(&profile_of(0, Vec::new()))), [9, 8]);
    assert_eq!(calls(None), [9, 8]);
    // With `g` called once, and by no loop, the eight are calls.
    let mut once = m.clone();
    once.main = function(
        4,
        0,
        vec![Instr::abc(Op::CALLF, 0, 2, 0), Instr::abc(Op::RET, 0, 0, 0)],
    );
    once.main.callees = vec![1];
    once.main.children = m.main.children.clone();
    let built = |seen| cig_codegen::built_from(&once, Rule::Loops, Mode::Promoted, seen);
    let seen = profile_of(1, Vec::new());
    assert_eq!(built(Some(&seen))[1].placed.len(), 8);
    assert_eq!(built(None)[1].placed.len(), 0);
}

/// A function that is compiled with its caller goes by its own records: by what
/// a run saw at its instructions, and by the guesses that left there.
#[test]
fn a_call_in_place_goes_by_the_records_of_its_function() {
    // `f(xs, i) { snuff xs[i] + 1 }`.
    let work = vec![
        Instr::abc(Op::GETINDEX, 2, 0, 1),
        Instr::abc(Op::ADDK, 2, 2, 0),
    ];
    let m = loop_that_calls(small(work, vec![Constant::Int(1)]));
    let arch = Arch::host().unwrap_or(Arch::X86_64);
    let of_the_loop = |seen: &Profile| {
        let made = bodies_from(&m, Rule::Every, arch, Mode::Promoted, Some(seen));
        let made = made.expect("bodies");
        assert_eq!(made.bodies[0].calls.len(), 1, "the call is in place");
        made.code[..made.bodies[1].offset as usize].to_vec()
    };
    let sum = || vec![(2, operands(TagSet::INT, TagSet::INT))];
    let nothing_seen = of_the_loop(&profile_of(0, Vec::new()));
    let seen = of_the_loop(&profile_of(1, sum()));
    assert!(seen != nothing_seen, "its record is a guess in the loop");
    // The caller's own at the same pc is of another instruction.
    assert!(of_the_loop(&profile_of(0, sum())) == nothing_seen);
    // The element is held on that guess. Where it left, it is not.
    let left = marked(profile_of(1, sum()), &[2], &[], 0);
    assert!(of_the_loop(&left) != seen, "a guess that left is made");
}

/// So does one that is compiled with its caller, whatever it works on.
#[test]
fn a_mark_takes_a_call_that_is_compiled_with_its_caller() {
    let mut m = loop_that_calls(small(vec![Instr::abc(Op::GETINDEX, 2, 0, 1)], Vec::new()));
    // `total = f(R7, i)`: what R7 holds is nobody's to know.
    m.main.instrs[6] = Instr::abc(Op::MOV, 6, 7, 0);
    let built = |seen: &Profile| {
        cig_codegen::built_from(&m, Rule::Every, Mode::Promoted, Some(seen)).remove(0)
    };
    let nothing_seen = || profile_of(0, Vec::new());
    let calls = |seen: &Profile| built(seen).placed.len();
    assert_eq!(calls(&nothing_seen()), 1, "the control");
    for closed in [0, 5, 9] {
        let marks = marked(nothing_seen(), &[], &[closed], 0);
        assert_eq!(calls(&marks), 0, "{closed}");
    }
    assert_eq!(calls(&marked(nothing_seen(), &[], &[], 2)), 0);
}

/// A value that is copied counts as read by whoever reads the copy: a
/// quotient's type is what a sum saw of the variable it went into.
#[test]
fn a_copy_is_read_for_what_it_is_of() {
    // `R2 = R0 / 2; R3 = R2; snuff R3 + 1`.
    let mut f = function(
        5,
        1,
        vec![
            Instr::abc(Op::DIVK, 2, 0, 0),
            Instr::abc(Op::MOV, 3, 2, 0),
            Instr::abc(Op::ADDK, 4, 3, 1),
            Instr::abc(Op::RET, 4, 0, 0),
        ],
    );
    f.constants = vec![Constant::Int(2), Constant::Int(1)];
    let m = module(f);
    let ints = || operands(TagSet::INT, TagSet::INT);
    let held = |sites| {
        let guesses = cig_codegen::held_guesses(&m, &profile_of(0, sites));
        guesses.iter().map(|g| (g.reg, g.tag)).collect::<Vec<_>>()
    };
    let int = cig_native::value::INT;
    assert_eq!(
        held(vec![(0, ints()), (2, ints())]),
        [(0, int), (2, int)],
        "the argument, and the quotient"
    );
    // Nobody saw what the copy is read as.
    assert_eq!(held(vec![(0, ints())]), [(0, int)]);
}

/// `lost` 2: no guess anywhere in the function, and every closed
/// region is the interpreter's, a guess in it or none.
#[test]
fn two_lost_builds_take_every_guess_and_give_closed_regions_to_the_interpreter() {
    // The control: one lost build takes nothing by itself.
    assert_eq!(
        scale_built(&scale_marked(&[], &[], 1)),
        scale_built(&scale_seen())
    );
    let bare = scale_built(&scale_marked(&[], &[], 2));
    assert_eq!(bare.held, []);
    assert_eq!(bare.guessed, Vec::<u32>::new());
    assert_eq!(bare.native, [5, 6, 7, 8, 9, 10]);
    // The body is the one from no profile, byte for byte.
    for rule in [Rule::Loops, Rule::Every] {
        let made = scale_from(rule, Some(&scale_marked(&[], &[], 2)));
        assert_eq!(made.code, scale_from(rule, None).code, "{rule:?}");
        assert_ne!(
            made.code,
            scale_from(rule, Some(&scale_seen())).code,
            "{rule:?}"
        );
    }
    // The closed region had a guess, and one lost build leaves it its
    // machine code; two do not.
    assert_eq!(
        scale_built(&scale_marked(&[], &[5], 1)).interp,
        Vec::<u32>::new()
    );
    let both = scale_built(&scale_marked(&[], &[5], 2));
    assert_eq!(both.interp, [5, 6, 7, 8, 9, 10]);
    assert_eq!((both.native, both.resumes), (vec![], vec![]));
}

/// `lost` 3: no body, under either rule, and no guess to report.
#[test]
fn three_lost_builds_take_the_body() {
    let p = scale_marked(&[], &[], 3);
    for rule in [Rule::Loops, Rule::Every] {
        // The control: two lost builds keep a body.
        assert_eq!(
            scale_from(rule, Some(&scale_marked(&[], &[], 2)))
                .bodies
                .len(),
            1
        );
        let made = scale_from(rule, Some(&p));
        assert!(made.bodies.is_empty() && made.code.is_empty(), "{rule:?}");
        let o = &made.report[0];
        assert!(!o.compiled && !o.weighed, "{o:?}");
        assert_eq!(o.why, "3 builds of it lost, so it gets no body");
        let built = cig_codegen::built_from(&scale(), rule, Mode::Promoted, Some(&p)).remove(0);
        assert!(!built.asked && built.native.is_empty(), "{built:?}");
    }
    assert_eq!(cig_codegen::held_guesses(&scale(), &p), []);
}

/// [`scale`] with an instruction of two words in its loop: a `wide`
/// at pc 8 before the `loadint` at pc 9, which writes a register
/// nothing reads.
fn scale_wide() -> Module {
    use cigscript::cig_bytecode::instr::wide_prefix;
    let mut f = function(
        10,
        2,
        vec![
            Instr::abx(Op::LOADK, 2, 0),
            Instr::asbx(Op::LOADINT, 3, 0),
            Instr::asbx(Op::LOADINT, 4, 3),
            Instr::asbx(Op::LOADINT, 5, 1),
            Instr::asbx(Op::FORPREP, 3, 8),
            steps(1, 1),
            Instr::abc(Op::GETINDEX, 7, 0, 6),
            Instr::abc(Op::NOP, 0, 0, 0),
            wide_prefix(0, 0),
            Instr::asbx(Op::LOADINT, 9, 0),
            Instr::abc(Op::MUL, 8, 7, 1),
            Instr::abc(Op::ADD, 2, 2, 8),
            Instr::asbx(Op::FORLOOP, 3, -8),
            Instr::abc(Op::RET, 2, 0, 0),
        ],
    );
    f.constants = vec![Constant::Float(0.0)];
    module(f)
}

/// A mark at a pc the function does not have, or that starts no
/// instruction, is nothing: the build is the one with no mark.
#[test]
fn a_mark_at_no_instruction_is_nothing() {
    let m = scale_wide();
    let floats = || operands(TagSet::FLOAT, TagSet::FLOAT);
    let seen = || {
        profile_of(
            0,
            vec![
                (6, operands(TagSet::LIST, TagSet::INT)),
                (10, floats()),
                (11, floats()),
            ],
        )
    };
    let built = |p: &Profile| cig_codegen::built_from(&m, Rule::Every, Mode::Promoted, Some(p));
    let code = |p: &Profile| {
        bodies_from(&m, Rule::Every, Arch::X86_64, Mode::Promoted, Some(p))
            .expect("bodies")
            .code
    };
    let plain = built(&seen());
    assert!(!plain[0].held.is_empty(), "the control holds a guess");
    // The control: a mark at the first word of the pair takes what a
    // mark in the loop takes.
    assert_ne!(built(&marked(seen(), &[], &[8], 0)), plain);
    assert_ne!(built(&marked(seen(), &[8], &[], 0)), plain);
    // At its second word, past the function's end, and at the largest
    // pc there is: nothing, in what is laid out and in the bytes.
    for pc in [9, 14, 900, u32::MAX] {
        for p in [
            marked(seen(), &[pc], &[], 0),
            marked(seen(), &[], &[pc], 0),
            marked(seen(), &[pc], &[pc], 1),
        ] {
            assert_eq!(built(&p), plain, "pc {pc}");
            assert_eq!(code(&p), code(&seen()), "pc {pc}");
            let made = bodies_from(&m, Rule::Every, Arch::X86_64, Mode::Promoted, Some(&p));
            assert_eq!(made.unwrap().report[0].narrowed, Vec::<String>::new());
        }
    }
}

/// A function a mark narrowed, or left with no body, says which mark
/// and where ([`BodyOutcome::narrowed`]), in the report's words.
#[test]
fn what_a_mark_took_is_said_with_the_mark_and_its_pc() {
    let said = |p: &Profile| scale_from(Rule::Loops, Some(p)).report[0].narrowed.clone();
    assert_eq!(
        said(&scale_seen()),
        Vec::<String>::new(),
        "no mark, no word"
    );
    assert_eq!(
        said(&scale_marked(&[0], &[], 0)),
        ["R1 is held on no guess: a guess left at pc 0"]
    );
    assert_eq!(
        said(&scale_marked(&[8], &[], 0)),
        [
            "R1, R2 and R7 are held on no guess: a guess left at pc 8",
            "pc 8 is compiled with no guess: a guess left there",
            "pc 9 is compiled with no guess: what is read there comes from where a guess left",
        ]
    );
    // A `left` no held register is across took nothing, and says
    // nothing.
    let none_held = marked(profile_of(0, Vec::new()), &[8], &[], 0);
    assert_eq!(said(&none_held), Vec::<String>::new());
    assert_eq!(
        said(&scale_marked(&[], &[5], 0)),
        ["pcs 5 to 10 are compiled with no guess: the resume point at pc 5 was closed"]
    );
    assert_eq!(
        said(&scale_marked(&[], &[11], 0)),
        ["pc 11 is compiled with no guess: the resume point at pc 11 was closed"]
    );
    // The body that lost there may have been lean.
    let numbers = || TagSet::INT.join(TagSet::FLOAT);
    let records = profile_of(0, vec![(8, operands(numbers(), numbers()))]);
    assert_eq!(
        said(&marked(records, &[], &[5], 1)),
        ["pcs 5 to 10 are compiled for whatever comes: the resume point at pc 5 was closed"]
    );
    // Or have believed the program's text, where nobody has seen anything.
    let nothing_seen = marked(profile_of(0, Vec::new()), &[], &[5], 0);
    assert_eq!(
        said(&nothing_seen),
        ["pcs 5 to 10 are compiled for whatever comes: the resume point at pc 5 was closed"]
    );
    assert_eq!(
        said(&scale_marked(&[8], &[5], 2)),
        [
            "2 builds of it lost, so it is compiled with no guess",
            "pcs 5 to 10 are the interpreter's: the resume point at pc 5 was closed",
        ]
    );
}

// ----- what a profile says a site's operands are (decision 0010, "Sites the plan is told of") -----

/// `fn(a, b) { t = 0; for i in 0..3 { SITE; t = t + i }; return t }`:
/// a loop of one site on the two arguments, whose types nothing
/// proves, beside one add of proven ints.
///
/// ```text
/// 0 loadint R2, 0
/// 1 loadint R3, 0      the window: start,
/// 2 loadint R4, 3        limit,
/// 3 loadint R5, 1        step
/// 4 forprep R3 -> the ret
/// 5 steps 1, 1         <- the loop
/// 6 SITE               its first instruction
/// . add R2, R2, R6
/// . forloop R3 -> 5
/// . ret R2
/// ```
fn told_loop(site: Vec<Instr>) -> Module {
    let turn = site.len() as i16 + 3;
    let mut instrs = vec![
        Instr::asbx(Op::LOADINT, 2, 0),
        Instr::asbx(Op::LOADINT, 3, 0),
        Instr::asbx(Op::LOADINT, 4, 3),
        Instr::asbx(Op::LOADINT, 5, 1),
        Instr::asbx(Op::FORPREP, 3, turn),
        steps(1, 1),
    ];
    instrs.extend(site);
    instrs.extend([
        Instr::abc(Op::ADD, 2, 2, 6),
        Instr::asbx(Op::FORLOOP, 3, -turn),
        Instr::abc(Op::RET, 2, 0, 0),
    ]);
    let mut f = function(10, 2, instrs);
    f.constants = vec![Constant::Str("len".to_string())];
    f.lists = vec![vec![Operand::Reg(0)]];
    module(f)
}

/// Each form the plan can be told of: its name, the loop's site, the
/// pc of the instruction the record is of, and the record that tells
/// it.
fn told_forms() -> Vec<(&'static str, Vec<Instr>, u32, Seen)> {
    let strings = || operands(TagSet::STR, TagSet::STR);
    vec![
        (
            "+ on two strings",
            vec![Instr::abc(Op::ADD, 7, 0, 1)],
            6,
            strings(),
        ),
        (
            "+ on two lists",
            vec![Instr::abc(Op::ADD, 7, 0, 1)],
            6,
            operands(TagSet::LIST, TagSet::LIST),
        ),
    ]
}

/// A loop that reads a map by a string has a body with a record that says so,
/// as it has with none: it runs in less time than its bytecode.
#[test]
fn a_loop_that_reads_a_map_by_a_string_has_a_body_with_such_a_record_too() {
    let m = told_loop(vec![
        Instr::abc(Op::GETINDEX, 7, 0, 1),
        Instr::abc(Op::NOP, 0, 0, 0),
    ]);
    let told = profile_of(0, vec![(6, operands(TagSet::MAP, TagSet::STR))]);
    for record in [None, Some(&told)] {
        let made =
            bodies_from(&m, Rule::Loops, Arch::X86_64, Mode::Promoted, record).expect("bodies");
        let (is_told, why) = (record.is_some(), &made.report[0].why);
        assert_eq!(made.bodies.len(), 1, "with a record: {is_told}: {why}");
        assert!(made.report[0].native.contains(&6), "{is_told}");
    }
}

/// With no profile the plan takes a loop's inline forms on an estimate
/// of how often they cover their operands. A profile that says a site's
/// operands are ones its form never covers (two strings that are joined, two
/// lists that are) gives the site its own figures, and a loop that would run
/// slower than its bytecode is left: cig-compile #139's loops get no body in
/// the first build made with their profile. A loop that puts two strings in
/// order isn't one of them any more, for the runtime is asked with the two
/// values alone, and neither is one that reads a map by a string, since
/// machine code looks for keys by itself.
#[test]
fn a_loop_whose_site_the_profile_says_no_form_covers_is_left_to_the_vm() {
    for (name, site, at, seen) in told_forms() {
        let m = told_loop(site);
        // With no profile: a body, entered at the loop, the site in it.
        let plain =
            bodies_from(&m, Rule::Loops, Arch::X86_64, Mode::Promoted, None).expect("bodies");
        assert_eq!(plain.bodies.len(), 1, "{name}: {}", plain.report[0].why);
        assert!(plain.report[0].native.contains(&at), "{name}");
        // With the record: no body, and the report says the plan
        // weighed it.
        let told = profile_of(0, vec![(at, seen.clone())]);
        let left = bodies_from(&m, Rule::Loops, Arch::X86_64, Mode::Promoted, Some(&told))
            .expect("bodies");
        assert!(left.bodies.is_empty(), "{name}");
        assert!(left.report[0].weighed, "{name}");
        assert_eq!(
            left.report[0].why, "none of its loops would run faster as machine code",
            "{name}"
        );
        // A record of two tags tells nothing: the plan with no profile.
        // The second tag is one above the told one, so a reading that
        // took a set's lowest tag would still be told.
        let two = match &seen {
            Seen::Operands { left, right, .. } => operands(left.join(TagSet::CHAIN), *right),
            Seen::Method { receiver, lists } => Seen::Method {
                lists: *lists,
                receiver: receiver.join(TagSet::CHAIN),
            },
            other => other.clone(),
        };
        let mixed = profile_of(0, vec![(at, two)]);
        assert_eq!(
            planned_from(&m, Some(&mixed)),
            planned_from(&m, None),
            "{name}"
        );
        // A record of another pc, and of another function, tell
        // nothing of this site.
        let elsewhere = profile_of(0, vec![(at + 40, seen.clone())]);
        assert_eq!(
            planned_from(&m, Some(&elsewhere)),
            planned_from(&m, None),
            "{name}"
        );
        let other = profile_of(3, vec![(at, seen.clone())]);
        assert_eq!(
            planned_from(&m, Some(&other)),
            planned_from(&m, None),
            "{name}"
        );
        // The rule the tests build with weighs nothing: the same code
        // with the record and without.
        for arch in [Arch::X86_64, Arch::Aarch64] {
            assert_eq!(
                every(&m, arch, Some(&told)).code,
                every(&m, arch, None).code,
                "{name}"
            );
        }
    }
    let ordered = told_loop(vec![Instr::abc(Op::LTJ, 0, 1, 1)]);
    let told = profile_of(0, vec![(6, operands(TagSet::STR, TagSet::STR))]);
    let out = bodies_from(
        &ordered,
        Rule::Loops,
        Arch::X86_64,
        Mode::Promoted,
        Some(&told),
    );
    let out = out.expect("bodies");
    assert_eq!(out.bodies.len(), 1, "{}", out.report[0].why);
    assert!(
        out.report[0].native.contains(&6),
        "{:?}",
        out.report[0].native
    );
}

/// A told site among enough proven work does not take the loop's
/// machine code with it: the site is weighed, not barred.
#[test]
fn a_told_site_among_enough_native_work_stays_in_a_body() {
    let mut site = vec![Instr::abc(Op::ADD, 7, 0, 1)];
    site.extend(std::iter::repeat_n(Instr::abc(Op::ADD, 2, 2, 6), 30));
    let m = told_loop(site);
    let told = profile_of(0, vec![(6, operands(TagSet::STR, TagSet::STR))]);
    let out =
        bodies_from(&m, Rule::Loops, Arch::X86_64, Mode::Promoted, Some(&told)).expect("bodies");
    assert_eq!(out.bodies.len(), 1, "{}", out.report[0].why);
    assert!(
        out.report[0].native.contains(&7),
        "the adds are machine code"
    );
}
