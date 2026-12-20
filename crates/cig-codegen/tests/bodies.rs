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

use cig_codegen::{bodies, bodies_as, bodies_from, Mode, Profile, Rule};
use cig_native::profile::{self, Seen};
use cig_native::tagset::TagSet;
use cig_native::Arch;
use cigscript::cig_bytecode::instr::Instr;
use cigscript::cig_bytecode::module::{Constant, FuncKind, Function, Module, SpanBase};
use cigscript::cig_bytecode::opcode::Op;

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
        Instr::abc(Op::INTERP, 6, 7, 1),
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
    // `m["k${i}"] = i`: the write by a string meets no list, and its
    // two `nop`s are nobody's work. What is left for machine code is
    // the two marks, a move and the loop's own instruction
    // (cig-compile#117: the first loop of `maps`).
    let write = vec![
        Instr::abc(Op::SETINDEX, 0, 6, 4),
        Instr::abc(Op::NOP, 0, 0, 0),
        Instr::abc(Op::NOP, 0, 0, 0),
    ];
    assert_eq!(weighed(&built_string_loop(write)), (false, no.to_string()));
    // `xs.push("k${i}")`: the push is the runtime's own function, at
    // half the interpreter's method call, and the loop keeps its body
    // (`strings`).
    let push = vec![Instr::abc(Op::MOV, 5, 0, 0), Instr::abc(Op::CALLM, 5, 1, 1)];
    assert_eq!(weighed(&built_string_loop(push)), (true, String::new()));
}

/// `fn(m) { hits = 0; for i in 0..4 { if m.has("k${i * 2}") { hits += 1 } }; return hits }`
/// as the lowering has the second loop of `maps` (cig-script's
/// `bench/compute`).
///
/// ```text
/// 0 loadint R1, 0      hits
/// 1..3                 the window: 0, 4, 1
/// 4 forprep R2 -> 17
/// 5 steps 1, 1         <- the loop
/// 6 steps 1, 1
/// 7 mulk R6, R5, 2
/// 8 loadk R9, "k"
/// 9 mov R10, R6
/// 10 interp R8, R9, x1
/// 11 mov R7, R0        the map
/// 12 callm R7, "has", 1
/// 13 testn R7 -> 16
/// 14 steps 1, 1
/// 15 addk R1, R1, 1
/// 16 forloop R2 -> 5
/// 17 ret R1
/// ```
fn has_loop() -> Module {
    has_loop_then(Vec::new())
}

/// [`has_loop`] with `after` between its loop and its return.
fn has_loop_then(after: Vec<Instr>) -> Module {
    let mut instrs = vec![
        Instr::asbx(Op::LOADINT, 1, 0),
        Instr::asbx(Op::LOADINT, 2, 0),
        Instr::asbx(Op::LOADINT, 3, 4),
        Instr::asbx(Op::LOADINT, 4, 1),
        Instr::asbx(Op::FORPREP, 2, 12),
        steps(1, 1),
        steps(1, 1),
        Instr::abc(Op::MULK, 6, 5, 0),
        Instr::abx(Op::LOADK, 9, 1),
        Instr::abc(Op::MOV, 10, 6, 0),
        Instr::abc(Op::INTERP, 8, 9, 1),
        Instr::abc(Op::MOV, 7, 0, 0),
        Instr::abc(Op::CALLM, 7, 2, 1),
        Instr::asbx(Op::TESTN, 7, 2),
        steps(1, 1),
        Instr::abc(Op::ADDK, 1, 1, 3),
        Instr::asbx(Op::FORLOOP, 2, -12),
    ];
    instrs.extend(after);
    instrs.push(Instr::abc(Op::RET, 1, 0, 0));
    let mut f = function(11, 1, instrs);
    f.constants = vec![
        Constant::Int(2),
        Constant::Str("k".to_string()),
        Constant::Str("has".to_string()),
        Constant::Int(1),
    ];
    module(f)
}

#[test]
fn the_has_loop_of_maps_gets_no_body_alone_and_is_native_beside_a_body() {
    // Twelve instructions a turn. Where the function has no body the
    // VM counts the two marks in one, so eight of them are the
    // interpreter's work by the figures (120), and machine code with
    // three calls of the runtime and a guess that fails comes to more:
    // left, and the function has no body. As machine code it measured
    // 1.6% slower than its bytecode in `maps` (cig-compile#117).
    assert_eq!(
        weighed(&has_loop()),
        (
            false,
            "none of its loops would run faster as machine code".to_string()
        )
    );
    // Beside a loop that keeps its machine code (`for i in 0..4 { hits
    // += 1 }`) the VM reads the function one instruction at a time,
    // nine of the has loop's the interpreter's work (135): native too,
    // each entered at its loop.
    let small = vec![
        Instr::asbx(Op::LOADINT, 2, 0),
        Instr::asbx(Op::LOADINT, 3, 4),
        Instr::asbx(Op::LOADINT, 4, 1),
        Instr::asbx(Op::FORPREP, 2, 4),
        steps(1, 1),
        steps(1, 1),
        Instr::abc(Op::ADDK, 1, 1, 3),
        Instr::asbx(Op::FORLOOP, 2, -4),
    ];
    let out = bodies(&has_loop_then(small), Rule::Loops, Arch::X86_64).expect("bodies");
    assert_eq!(out.bodies[0].resumes, vec![5, 21]);
    assert_eq!(out.report[0].inline, (16, 26), "the two loops whole");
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

/// A loop the plan leaves to the interpreter with no profile, by three
/// units: three strings loaded (the runtime's, a call each as machine
/// code) and three differences of the function's two arguments, whose
/// types nothing proves.
///
/// ```text
///  0..=2 loadint       the window in R2..R4
///  3 forprep R2 -> 13
///  4 steps 1, 1        <- the loop
///  5 steps 1, 1
///  6..=8 loadk R6, "k"
///  9 sub R7, R0, R1
/// 10 sub R8, R0, R1
/// 11 sub R9, R0, R1
/// 12 forloop R2 -> 4
/// 13 ret R7
/// ```
fn three_differences() -> Module {
    let mut f = function(
        10,
        2,
        vec![
            Instr::asbx(Op::LOADINT, 2, 0),
            Instr::asbx(Op::LOADINT, 3, 4),
            Instr::asbx(Op::LOADINT, 4, 1),
            Instr::asbx(Op::FORPREP, 2, 9),
            steps(1, 1),
            steps(1, 1),
            Instr::abx(Op::LOADK, 6, 0),
            Instr::abx(Op::LOADK, 6, 0),
            Instr::abx(Op::LOADK, 6, 0),
            Instr::abc(Op::SUB, 7, 0, 1),
            Instr::abc(Op::SUB, 8, 0, 1),
            Instr::abc(Op::SUB, 9, 0, 1),
            Instr::asbx(Op::FORLOOP, 2, -9),
            Instr::abc(Op::RET, 7, 0, 0),
        ],
    );
    f.constants = vec![Constant::Str("k".to_string())];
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
    let seen = profile_of(0, vec![(9, ints()), (10, ints()), (11, ints())]);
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
        vec![(9, ints()), (10, operands(both, TagSet::INT)), (11, ints())],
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
///  3 forprep R2 -> 27
///  4 steps 1, 1          <- the outer loop
///  5..=7 loadint         a window in R6..R8
///  8 forprep R6 -> 13
///  9 steps 2, 1          <- the loop of calls
/// 10 newlist R11
/// 11 call R11
/// 12 forloop R6 -> 9
/// 13..=15 loadint       a window in R12..R14
/// 16 forprep R12 -> 26
/// 17 steps 2, 1          <- the loop of differences
/// 18 steps 2, 1
/// 19..=21 loadk R16, "k"
/// 22 sub R17, R0, R1
/// 23 sub R18, R0, R1
/// 24 sub R19, R0, R1
/// 25 forloop R12 -> 17
/// 26 forloop R2 -> 4
/// 27 ret R0
/// ```
fn calls_beside_differences() -> Module {
    let mut f = function(
        20,
        2,
        vec![
            Instr::asbx(Op::LOADINT, 2, 0),
            Instr::asbx(Op::LOADINT, 3, 4),
            Instr::asbx(Op::LOADINT, 4, 1),
            Instr::asbx(Op::FORPREP, 2, 23),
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
            Instr::asbx(Op::FORPREP, 12, 9),
            steps(2, 1),
            steps(2, 1),
            Instr::abx(Op::LOADK, 16, 0),
            Instr::abx(Op::LOADK, 16, 0),
            Instr::abx(Op::LOADK, 16, 0),
            Instr::abc(Op::SUB, 17, 0, 1),
            Instr::abc(Op::SUB, 18, 0, 1),
            Instr::abc(Op::SUB, 19, 0, 1),
            Instr::asbx(Op::FORLOOP, 12, -9),
            Instr::asbx(Op::FORLOOP, 2, -23),
            Instr::abc(Op::RET, 0, 0, 0),
        ],
    );
    f.constants = vec![Constant::Str("k".to_string())];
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

/// A nest of loops that holds a loop left to the interpreter is planned
/// as with no profile, all of it: its other loops too. Held guesses
/// make the loop of differences worth machine code where it stands
/// alone; beside the loop of calls that would draw the outer loop in
/// around both, with the calls in a stretch, which the ring weighs at
/// no more than leaving them to the VM and which runs slower than the
/// bytecode (`spectral`).
#[test]
fn a_profile_does_not_move_a_nest_that_holds_a_loop_the_interpreter_keeps() {
    let m = calls_beside_differences();
    let ints = || operands(TagSet::INT, TagSet::INT);
    let seen = profile_of(0, vec![(22, ints()), (23, ints()), (24, ints())]);
    assert_eq!(
        cig_codegen::held_guesses(&m, &seen)
            .iter()
            .map(|g| g.reg)
            .collect::<Vec<_>>(),
        vec![0, 1],
        "both arguments are held"
    );
    assert_eq!(
        planned_from(&m, Some(&seen)),
        planned_from(&m, None),
        "the plan from the profile is the plan from none"
    );
    assert_eq!(planned_from(&m, None), Vec::new(), "which leaves the nest");
    // The loop of differences alone is taken from the same records.
    let alone = profile_of(0, vec![(9, ints()), (10, ints()), (11, ints())]);
    assert_eq!(
        planned_from(&three_differences(), Some(&alone)),
        vec![(0, vec![4])]
    );
}

/// [`three_differences`] with the minuend moved to a register of its
/// own first, and `differences` of them: the moved value is held on a
/// guess that is guarded after the `mov`, every turn.
///
/// ```text
///  0..=2 loadint       the window in R2..R4
///  3 forprep R2 -> ..
///  4 steps 1, 1        <- the loop
///  5 steps 1, 1
///  6..=8 loadk R6, "k"
///  9 mov R7, R0
/// 10.. sub R8.., R7, R1
///  .. forloop R2 -> 4
///  .. ret R0
/// ```
fn moved_differences(differences: u32) -> Module {
    let turn = 7 + differences as i16;
    let mut instrs = vec![
        Instr::asbx(Op::LOADINT, 2, 0),
        Instr::asbx(Op::LOADINT, 3, 4),
        Instr::asbx(Op::LOADINT, 4, 1),
        Instr::asbx(Op::FORPREP, 2, turn),
        steps(1, 1),
        steps(1, 1),
        Instr::abx(Op::LOADK, 6, 0),
        Instr::abx(Op::LOADK, 6, 0),
        Instr::abx(Op::LOADK, 6, 0),
        Instr::abc(Op::MOV, 7, 0, 0),
    ];
    for n in 0..differences as u8 {
        instrs.push(Instr::abc(Op::SUB, 8 + n, 7, 1));
    }
    instrs.push(Instr::asbx(Op::FORLOOP, 2, -turn));
    instrs.push(Instr::abc(Op::RET, 0, 0, 0));
    let mut f = function(8 + differences, 2, instrs);
    f.constants = vec![Constant::Str("k".to_string())];
    module(f)
}

/// The guard of a result held on a guess is weighed where the body is
/// compiled. With three differences the loop is one unit short of
/// paying as machine code once the moved value's guard is counted (91
/// against the bytecode's 90; 89 without the guard), and is left; with
/// four it pays (95 against 105) and is entered at its first pc.
#[test]
fn the_guard_of_a_held_result_is_weighed_where_the_body_is_compiled() {
    let ints = || operands(TagSet::INT, TagSet::INT);
    let seen =
        |differences: u32| profile_of(0, (0..differences).map(|n| (10 + n, ints())).collect());
    for differences in [3, 4] {
        let m = moved_differences(differences);
        assert_eq!(
            cig_codegen::held_guesses(&m, &seen(differences))
                .iter()
                .map(|g| g.reg)
                .collect::<Vec<_>>(),
            vec![1, 7],
            "{differences}: the subtrahend from the call, the moved value from the `mov`"
        );
        assert_eq!(planned_from(&m, None), Vec::new(), "{differences}");
    }
    assert_eq!(
        planned_from(&moved_differences(3), Some(&seen(3))),
        Vec::new(),
        "the guard takes the loop past what it saves"
    );
    assert_eq!(
        planned_from(&moved_differences(4), Some(&seen(4))),
        vec![(0, vec![4])]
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
    assert_eq!(r.code_bytes as usize, out.code.len());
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
    let out = bodies(&m, Rule::Loops, Arch::X86_64).expect("bodies");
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
    assert_eq!(section.rule, Rule::Loops);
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
    for (arch, len, print) in [
        (Arch::X86_64, X86_64_SUM_LOOP.0, X86_64_SUM_LOOP.1),
        (Arch::Aarch64, AARCH64_SUM_LOOP.0, AARCH64_SUM_LOOP.1),
    ] {
        let a = bodies(&m, Rule::Loops, arch).expect("bodies");
        let b = bodies(&m, Rule::Loops, arch).expect("bodies");
        assert_eq!(a.code, b.code, "{arch:?}: twice the same");
        assert_eq!(a.bodies, b.bodies);
        assert_eq!(
            (a.code.len(), fnv(&a.code)),
            (len, print),
            "{arch:?}: the generator's bytes changed"
        );
    }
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

/// A profile of one function's sites: `(pc, what it saw)`.
fn profile_of(func: u32, sites: Vec<(u32, Seen)>) -> Profile {
    Profile {
        module: [0; 32],
        quantum: 0,
        window: 0,
        warm: 0,
        functions: vec![profile::Function {
            index: func,
            bucket: profile::Bucket::Reached,
            started: true,
            sites: sites
                .into_iter()
                .map(|(pc, seen)| profile::Site { pc, seen })
                .collect(),
        }],
    }
}

/// An operands record: one set a side.
fn operands(left: TagSet, right: TagSet) -> Seen {
    Seen::Operands { left, right }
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
fn every(m: &Module, arch: Arch, profile: Option<&Profile>) -> cig_codegen::Bodies {
    bodies_from(m, Rule::Every, arch, Mode::Promoted, profile).expect("bodies")
}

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
                callee: Some(0),
                more: false,
            },
            false,
        ),
        (
            "a method's record",
            two_args(Op::ADD),
            Seen::Method { receiver: int },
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
            for mode in [Mode::Promoted, Mode::Frame, Mode::Checked] {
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
    let plain = bodies(&m, Rule::Loops, Arch::X86_64).expect("bodies");
    for seen in [operands(int, int), operands(float, float)] {
        let p = profile_of(0, vec![(6, seen)]);
        let from = bodies_from(&m, Rule::Loops, Arch::X86_64, Mode::Promoted, Some(&p)).unwrap();
        assert_eq!(from.code, plain.code);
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
    let plain = bodies(&m, Rule::Loops, Arch::X86_64).expect("bodies");
    assert_eq!(plain.bodies.len(), 1);
    assert_eq!(plain.bodies[0].func, 1);
    assert_eq!(
        plain.bodies[0].resumes,
        vec![0],
        "native from its first instruction into the loop: no way back in"
    );
    let floats = profile_of(1, vec![(46, operands(TagSet::FLOAT, TagSet::FLOAT))]);
    let held =
        bodies_from(&m, Rule::Loops, Arch::X86_64, Mode::Promoted, Some(&floats)).expect("bodies");
    assert_eq!(held.bodies[0].resumes, vec![0, 45], "the loop's first pc");
    assert_eq!(
        held.report[1].inline, plain.report[1].inline,
        "the same plan"
    );
    // A record that holds nothing (two strings were multiplied: no
    // machine register holds one) leaves the resume points alone, and
    // so do the modes that hold no register.
    let strings = profile_of(1, vec![(46, operands(TagSet::STR, TagSet::STR))]);
    let from = bodies_from(
        &m,
        Rule::Loops,
        Arch::X86_64,
        Mode::Promoted,
        Some(&strings),
    )
    .expect("bodies");
    assert_eq!(from.bodies[0].resumes, vec![0]);
    assert_eq!(from.code, plain.code);
    for mode in [Mode::Frame, Mode::Checked] {
        let from = bodies_from(&m, Rule::Loops, Arch::X86_64, mode, Some(&floats)).expect("bodies");
        assert_eq!(from.bodies[0].resumes, vec![0], "{mode:?}");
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
/// and these are the sites a profile can change.
const WITH_NO_PROFILE: [(&str, Print, Print); 10] = [
    (
        "add",
        (634, 1_329_709_227_079_192_622),
        (544, 17_927_778_093_317_445_856),
    ),
    (
        "mod",
        (448, 14_764_895_089_317_169_008),
        (376, 6_900_889_998_067_703_964),
    ),
    (
        "eq",
        (676, 11_949_508_448_077_748_391),
        (600, 30_839_540_325_792_731),
    ),
    (
        "lt",
        (663, 10_908_774_180_052_599_034),
        (568, 17_525_997_240_049_565_610),
    ),
    (
        "addk",
        (528, 16_522_017_487_938_352_507),
        (448, 732_764_025_198_081_917),
    ),
    (
        "neg",
        (496, 11_641_206_310_187_584_452),
        (424, 313_652_273_721_647_297),
    ),
    (
        "ltj",
        (1025, 5_217_087_618_541_970_558),
        (916, 6_472_419_326_750_324_978),
    ),
    (
        "nej",
        (1138, 4_156_266_206_194_717_039),
        (976, 2_931_305_544_799_432_632),
    ),
    (
        "read",
        (464, 4_403_250_059_479_496_108),
        (400, 3_543_557_180_212_629_070),
    ),
    (
        "write",
        (441, 10_839_457_483_848_177_840),
        (384, 12_633_388_645_416_824_652),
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
    for (name, x86_64, aarch64) in WITH_NO_PROFILE {
        let m = unknown_operands(name);
        for (arch, want) in [(Arch::X86_64, x86_64), (Arch::Aarch64, aarch64)] {
            let none = every(&m, arch, None).code;
            assert_eq!(
                (none.len(), fingerprint(&none)),
                want,
                "{name} for {arch:?}: with no profile the body changed"
            );
            let plain = bodies_as(&m, Rule::Every, arch, Mode::Promoted).expect("bodies");
            assert_eq!(plain.code, none, "{name} for {arch:?}");
        }
    }
}

/// The generator's version when a profile's guesses compile to
/// [`GUESSED_ADD`]: a section kept from one version of the generator is
/// told from another's by it (decision 0010, section 6), so the two
/// move together. A change to what a guess compiles to changes the
/// fingerprints below, and is made with a new version here and in the
/// crate's manifest.
const GENERATOR: &str = "0.2.0";

/// `fn(a, b) { return a + b }` from a profile that saw two ints, with a
/// body for every function: the length and fingerprint for x86-64 and
/// for aarch64. Both arguments are held as ints from the landing on
/// (decision 0010, section 1), and a way out stores the ones that are
/// read again. No generator that reads a profile was
/// released before it held a register on one, so the version is the
/// one the operand guesses came with.
const GUESSED_ADD: [(usize, u64); 2] = [
    (709, 4_556_349_721_763_293_686),
    (596, 837_221_452_070_155_021),
];

#[test]
fn the_generators_version_moved_with_the_guesses_it_compiles() {
    assert_eq!(
        cig_codegen::VERSION,
        GENERATOR,
        "the generator's version is the one its guesses were compiled at"
    );
    assert!(
        cig_codegen::generator().starts_with(&format!("cig-codegen-{GENERATOR}+cranelift-")),
        "{}",
        cig_codegen::generator()
    );
    // The version before the generator read a profile names other code.
    assert_ne!(GENERATOR, "0.1.0");
    let m = two_args(Op::ADD);
    let p = profile_of(0, vec![(0, operands(TagSet::INT, TagSet::INT))]);
    for (arch, want) in [Arch::X86_64, Arch::Aarch64].into_iter().zip(GUESSED_ADD) {
        let code = every(&m, arch, Some(&p)).code;
        assert_eq!(
            (code.len(), fingerprint(&code)),
            want,
            "{arch:?}: what a guess compiles to changed, and the generator's version moves with it"
        );
    }
}

/// `sum_loop` under `Rule::Loops`: the body's length and fingerprint.
const X86_64_SUM_LOOP: (usize, u64) = (1479, 18_395_959_923_850_581_249);
const AARCH64_SUM_LOOP: (usize, u64) = (1224, 17_820_732_550_131_740_509);

/// On Linux x86-64 and aarch64 a body is mapped and entered on a real
/// frame, with a host that records what the body asks of the runtime.
#[cfg(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
mod runs {
    use super::*;
    use cig_native::{Context, Host, Mapped, Section, Stop, Tables};
    use cigscript::value::Value;
    use std::io::Write;

    /// A host that answers from a script and records how it was asked.
    #[derive(Default)]
    struct Recording {
        /// What `run` returns, one a call, in order.
        run_returns: Vec<Stop>,
        run_calls: Vec<(u32, u32)>,
        /// The registers `run` writes before it returns, and what it
        /// writes there, one list a call, in order; none when none is
        /// left.
        run_writes: Vec<Vec<(u32, Value)>>,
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
        /// `push`, `copy` and `clear` say they cannot, and do nothing.
        refuses: bool,
        /// The pcs `quick` was asked to run, in order.
        quick_calls: Vec<u32>,
        /// What `quick` answers, one a call, in order, and the register
        /// it writes first when it says it ran. When none is left it
        /// answers 0, having done nothing: the interpreter is asked.
        quick_returns: Vec<(u32, Option<(u32, Value)>)>,
        /// The registers `fields` was asked for, in order. It answers
        /// as the runtime does, from the map on the frame.
        fields_calls: Vec<u32>,
        /// What `elem` was asked for, in order. It does what the
        /// runtime's does, on the frame.
        elem_calls: Vec<(u32, u32, u32)>,
        /// The function's site cells, one a pc: what its field
        /// instructions last found, as the runtime keeps them.
        sites: Vec<u64>,
        /// The frame the body runs on: where `list` finds a register.
        frame: Option<(*mut Value, usize)>,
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
    }

    impl Host for Recording {
        fn run(&mut self, _ctx: &mut Context, from: u32, to: u32) -> Stop {
            self.run_calls.push((from, to));
            assert!(!self.run_returns.is_empty(), "run was not expected");
            if !self.run_writes.is_empty() {
                for (reg, value) in self.run_writes.remove(0) {
                    self.regs()[reg as usize] = value;
                }
            }
            self.run_returns.remove(0)
        }
        fn list(&mut self, ctx: &mut Context, reg: u32) -> bool {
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
            self.again_calls.push(pc);
            assert!(!self.again_returns.is_empty(), "again was not expected");
            if !self.again_writes.is_empty() {
                let (reg, value) = self.again_writes.remove(0);
                self.regs()[reg as usize] = value;
            }
            self.again_returns.remove(0)
        }
        fn push(&mut self, _ctx: &mut Context, list: u32, value: u32, dst: u32) -> bool {
            self.push_calls.push((list, value, dst));
            if self.refuses {
                return false;
            }
            let regs = self.regs();
            let Value::List(items) = &regs[list as usize] else {
                return false;
            };
            let items = items.clone();
            let v = regs[value as usize].clone();
            items.borrow_mut().push(v);
            regs[dst as usize] = Value::List(items);
            true
        }
        fn copy(&mut self, _ctx: &mut Context, dst: u32, src: u32) -> bool {
            self.copy_calls.push((dst, src));
            if self.refuses {
                return false;
            }
            let regs = self.regs();
            regs[dst as usize] = regs[src as usize].clone();
            true
        }
        fn clear(&mut self, _ctx: &mut Context, reg: u32) -> bool {
            self.clear_calls.push(reg);
            if self.refuses {
                return false;
            }
            self.regs()[reg as usize] = Value::Null;
            true
        }
        fn fields(&mut self, ctx: &mut Context, reg: u32) -> bool {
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
            let mut values = entries.values_mut();
            let Some(first) = values.next() else {
                return false;
            };
            let first = first as *mut Value as u64;
            let step = values
                .next()
                .map_or(0, |second| second as *mut Value as u64 - first);
            ctx.left = first;
            ctx.right = u64::from(shape) | step << 32;
            true
        }
        fn quick(&mut self, _ctx: &mut Context, pc: u32) -> u32 {
            self.quick_calls.push(pc);
            if self.quick_returns.is_empty() {
                return 0;
            }
            let (answer, write) = self.quick_returns.remove(0);
            if let (1, Some((reg, value))) = (answer, write) {
                self.regs()[reg as usize] = value;
            }
            answer
        }
        fn elem(&mut self, _ctx: &mut Context, dst: u32, list: u32, index: u32) -> bool {
            self.elem_calls.push((dst, list, index));
            let regs = self.regs();
            let (Value::List(items), Value::Int(n)) = (&regs[list as usize], &regs[index as usize])
            else {
                return false;
            };
            let Some(v) = usize::try_from(*n)
                .ok()
                .and_then(|n| items.borrow().get(n).cloned())
            else {
                return false;
            };
            regs[dst as usize] = v;
            true
        }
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
        let code = unsafe { mapped.arm(&body[..code_len], &tables) }.expect("armed");
        (code, rows)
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
        let at = rows[0]
            .resumes
            .iter()
            .position(|p| *p == pc)
            .unwrap_or_else(|| panic!("pc {pc} is no resume point of {:?}", rows[0].resumes));
        let mut ctx = Context::new(steps, 10);
        ctx.frame = frame.as_mut_ptr().cast();
        host.frame = Some((frame.as_mut_ptr(), frame.len()));
        // A cell for every pc a test's function can have.
        if host.sites.len() < 256 {
            host.sites.resize(256, 0);
        }
        ctx.sites = host.sites.as_ptr();
        let stop = code
            .enter(0, at as u32, &mut ctx, host)
            .expect("a body and a resume point it has");
        (stop, ctx)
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
    fn a_loop_runs_to_its_end_in_machine_code_and_the_frame_is_whole_after() {
        for mode in [Mode::Promoted, Mode::Frame, Mode::Checked] {
            let (code, rows) = load(&sum_loop(), Rule::Loops, mode);
            let mut frame = at_the_loop(0, 0);
            let mut host = Recording::default();
            let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
            // The bytecode goes on at the return, with ten turns' steps
            // spent and nothing asked of the runtime.
            assert_eq!(stop, Stop::At(8), "{mode:?}");
            assert_eq!(ctx.steps_left, 990, "{mode:?}");
            assert_eq!(ctx.nest, 1, "{mode:?}: the last `steps` set the nesting");
            assert!(host.run_calls.is_empty() && host.again_calls.is_empty());
            assert!(
                matches!(frame[0], Value::Int(45)),
                "{mode:?}: {}",
                frame[0].repr()
            );
            assert!(
                matches!(frame[4], Value::Int(9)),
                "{mode:?}: {}",
                frame[4].repr()
            );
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
        let mut frame = vec![Value::Int(2), Value::Float(0.5), Value::Null];
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!(stop, Stop::At(1));
        assert!(
            matches!(frame[2], Value::Float(v) if v == 2.5),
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
                        matches!(frame[2], Value::Float(q) if q.to_bits() == (a as f64 / b as f64).to_bits()),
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
            let mut frame = vec![Value::Int(7), Value::Float(2.0), Value::Null];
            let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            assert_eq!(stop, Stop::At(1));
            assert!(matches!(frame[2], Value::Float(q) if q == 3.5));
            let mut frame = vec![Value::Float(7.0), Value::Int(0), Value::Null];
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
    fn a_loops_items_are_read_where_they_lie_and_the_list_is_asked_for_once() {
        for mode in [Mode::Promoted, Mode::Frame, Mode::Checked] {
            let (code, rows) = load(&count_true(), Rule::Loops, mode);
            let items = list_of(vec![
                Value::Bool(true),
                Value::Bool(false),
                Value::Int(7),
                Value::Null,
                Value::Float(0.5),
            ]);
            let mut frame = counting(items, 0, 0);
            let mut host = Recording::default();
            let (stop, ctx) = enter(&code, &rows, 4, &mut frame, 1_000, &mut host);
            assert_eq!(stop, Stop::At(9), "{mode:?}: the loop ran out of items");
            assert_eq!(host.list_calls, vec![3], "{mode:?}: asked once");
            assert!(host.again_calls.is_empty() && host.run_calls.is_empty());
            // True, 7 and 0.5 are truthy.
            assert!(
                matches!(frame[1], Value::Int(3)),
                "{mode:?}: {}",
                frame[1].repr()
            );
            assert!(
                matches!(frame[4], Value::Int(5)),
                "{mode:?}: {}",
                frame[4].repr()
            );
            assert_eq!(frame[5].repr(), "0.5", "{mode:?}: the last item");
            assert_eq!(ctx.steps_left, 995, "{mode:?}: a step a turn");
        }
    }

    #[test]
    fn an_item_that_owns_memory_is_the_runtimes_and_a_window_that_is_no_list_the_interpreters() {
        let (code, rows) = load(&count_true(), Rule::Loops, Mode::Promoted);
        // A string among the items: only the runtime shares it, and it
        // puts it in the item's register. The loop goes on in machine
        // code, to the `testn` of the string, which is the
        // interpreter's (scripted to leave the loop).
        let items = list_of(vec![Value::Bool(true), Value::Str("s".into())]);
        let mut frame = counting(items, 0, 0);
        let mut host = Recording {
            again_returns: vec![Stop::At(9)],
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 4, &mut frame, 1_000, &mut host);
        assert_eq!(host.elem_calls, vec![(5, 3, 4)], "the string, by `elem`");
        assert_eq!(host.again_calls, vec![6], "the `testn`, at the string");
        assert_eq!(stop, Stop::At(9));
        assert!(matches!(frame[1], Value::Int(1)), "{}", frame[1].repr());
        assert!(
            matches!(&frame[5], Value::Str(s) if &**s == "s"),
            "{}",
            frame[5].repr()
        );
        assert!(
            matches!(frame[4], Value::Int(2)),
            "the count was the frame's when the interpreter was asked: {}",
            frame[4].repr()
        );
        // A count below zero is no item: the loop is over, with nothing
        // written.
        let mut frame = counting(list_of(vec![Value::Bool(true)]), -1, 0);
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

    #[test]
    fn a_push_is_the_runtimes_and_a_list_is_moved_by_it() {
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
        // The list is moved to the call's register by the runtime (it
        // is shared, and what the register held is freed), and pushed
        // to by it; the value, an int, is moved by machine code.
        assert_eq!(host.copy_calls, vec![(5, 0); 4]);
        assert_eq!(host.push_calls, vec![(5, 6, 5); 4]);
        assert!(host.again_calls.is_empty() && host.run_calls.is_empty());
        assert!(matches!(&frame[5], Value::List(_)), "{}", frame[5].repr());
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
            again_returns: vec![Stop::At(6), Stop::At(8), Stop::At(6), Stop::At(8)],
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 4, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(9));
        assert_eq!(host.again_calls, vec![5, 7, 5, 7]);
        assert!(
            elements(&xs).is_empty(),
            "the scripted interpreter does nothing"
        );
    }

    #[test]
    fn a_value_that_owns_memory_is_moved_by_the_runtime_and_a_number_by_machine_code() {
        let (code, rows) = load(&move_arg(), Rule::Every, Mode::Promoted);
        // A number over null: two stores.
        let mut frame = vec![Value::Int(5), Value::Null];
        let mut host = Recording::default();
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!(stop, Stop::At(1));
        assert!(matches!(frame[1], Value::Int(5)));
        assert!(host.copy_calls.is_empty() && host.again_calls.is_empty());
        // A string: the runtime shares it.
        let mut frame = vec![Value::Str("s".into()), Value::Null];
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!(stop, Stop::At(1));
        assert_eq!(host.copy_calls, vec![(1, 0)]);
        assert!(matches!(&frame[1], Value::Str(s) if &**s == "s"));
        // A number over a string: the runtime frees the string.
        let mut frame = vec![Value::Int(5), Value::Str("old".into())];
        host.copy_calls.clear();
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!(stop, Stop::At(1));
        assert_eq!(host.copy_calls, vec![(1, 0)]);
        assert!(matches!(frame[1], Value::Int(5)));
        assert!(host.again_calls.is_empty(), "no guess failed");
    }

    fn list_of(values: Vec<Value>) -> Value {
        Value::List(std::rc::Rc::new(std::cell::RefCell::new(values)))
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
    fn a_list_of_numbers_is_read_where_it_lies_and_asked_for_once() {
        for mode in [Mode::Promoted, Mode::Frame, Mode::Checked] {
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
            // Four reads, one question: nothing called the runtime in
            // between, so the list stayed in view.
            assert_eq!(host.list_calls, vec![0], "{mode:?}");
            assert!(host.again_calls.is_empty() && host.run_calls.is_empty());
        }
        // Floats come out as floats, and the add takes them.
        let (code, rows) = load(&sum_list(), Rule::Loops, Mode::Promoted);
        let floats = vec![
            Value::Float(0.5),
            Value::Float(1.5),
            Value::Int(2),
            Value::Float(4.0),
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
            matches!(frame[1], Value::Float(v) if v == 8.0),
            "{}",
            frame[1].repr()
        );
    }

    #[test]
    fn an_element_machine_code_may_not_copy_is_the_interpreters() {
        let (code, rows) = load(&sum_list(), Rule::Loops, Mode::Promoted);
        // The third element is a string: it is shared, and only the
        // interpreter counts shares.
        let xs = list_of(vec![
            Value::Int(1),
            Value::Int(2),
            Value::Str("three".into()),
            Value::Int(4),
        ]);
        let mut frame = summing(xs, 0, 0);
        let mut host = Recording {
            // The interpreter ran the read and stands past its `nop`.
            again_returns: vec![Stop::At(8)],
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!(host.again_calls, vec![6], "the read of the string");
        // The body went on from past the `nop`, to the loop's end. (The
        // scripted interpreter wrote nothing, so the add saw the second
        // element again: 1 + 2 + 2 + 4.)
        assert_eq!(stop, Stop::At(10));
        assert!(matches!(frame[1], Value::Int(9)), "{}", frame[1].repr());
        // No list is in view once the interpreter has run: the fourth
        // read asked for it again.
        assert_eq!(host.list_calls, vec![0, 0]);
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
        for mode in [Mode::Promoted, Mode::Frame, Mode::Checked] {
            let (code, rows) = load(&fill_list(), Rule::Loops, mode);
            let mut frame = filling(list_of(vec![
                Value::Null,
                Value::Bool(true),
                Value::Float(2.5),
                Value::Int(-1),
            ]));
            let mut host = Recording::default();
            let (stop, _) = enter(&code, &rows, 4, &mut frame, 1_000, &mut host);
            assert_eq!(stop, Stop::At(9), "{mode:?}");
            assert_eq!(elements(&frame[0]), ["0", "1", "2", "3"], "{mode:?}");
            assert_eq!(host.list_calls, vec![0], "{mode:?}");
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
        assert_eq!(
            host.list_calls,
            vec![0, 0],
            "asked again after the interpreter ran"
        );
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

    /// What the runtime keeps at a field instruction that found its
    /// field at `place` of a map of shape `shape`.
    fn found(shape: u32, place: u32) -> u64 {
        u64::from(shape) << 32 | u64::from(place)
    }

    #[test]
    fn a_field_is_read_and_written_where_it_lies_once_its_site_knows_the_maps_shape() {
        for mode in [Mode::Promoted, Mode::Frame, Mode::Checked] {
            let (code, rows) = load(&sum_fields(), Rule::Loops, mode);
            let m = record(&[("x", Value::Float(2.5)), ("y", Value::Int(0))]);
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
                matches!(frame[1], Value::Float(v) if v == 10.0),
                "{mode:?}: {}",
                frame[1].repr()
            );
            assert_eq!(field(&m, "y"), "10.0", "{mode:?}: the last total, in place");
            assert_eq!(field(&m, "x"), "2.5", "{mode:?}");
            assert_eq!(ctx.steps_left, 996, "{mode:?}");
            // Four reads and four writes, one question: nothing moved
            // the map's values in between, so they stayed in view.
            assert_eq!(host.fields_calls, vec![0], "{mode:?}");
            assert!(
                host.quick_calls.is_empty(),
                "{mode:?}: {:?}",
                host.quick_calls
            );
            assert!(host.again_calls.is_empty() && host.run_calls.is_empty());
        }
    }

    #[test]
    fn a_field_whose_site_has_not_seen_the_maps_shape_is_the_runtimes_to_find() {
        let (code, rows) = load(&sum_fields(), Rule::Loops, Mode::Promoted);
        let m = record(&[("x", Value::Float(2.5)), ("y", Value::Int(0))]);
        let shape = shape_of(&m);
        let mut frame = summing_fields(m.clone(), Value::Int(0), 0);
        // The cells are zero: no shape. The runtime runs each field
        // instruction where the frame stands (scripted: the read puts
        // 2.5 in `R6`; the write is said to be done), and that is no
        // failed guess.
        let turn = |n: usize| -> Vec<(u32, Option<(u32, Value)>)> {
            (0..n)
                .flat_map(|_| [(1, Some((6, Value::Float(2.5)))), (1, None)])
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
        assert!(matches!(frame[1], Value::Float(v) if v == 10.0));
        // The map stayed in view through all of it: the runtime wrote
        // a register and a value, and moved nothing.
        assert_eq!(host.fields_calls, vec![0]);
        // A site that knows another shape is no better off: the same
        // fields in another order are another map to it.
        let other = record(&[("y", Value::Int(0)), ("x", Value::Float(2.5))]);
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

    #[test]
    fn what_a_field_form_does_not_cover_is_the_runtimes_and_then_the_interpreters() {
        let (code, rows) = load(&sum_fields(), Rule::Loops, Mode::Promoted);
        let sites = |shape: u32| {
            let mut cells = vec![0; 256];
            cells[6] = found(shape, 0);
            cells[8] = found(shape, 1);
            cells
        };
        // A string in the field: shared by a count only the runtime
        // keeps. It is asked; scripted to do nothing, so the
        // interpreter runs the read, and is scripted to leave the loop.
        let m = record(&[("x", Value::Str("s".into())), ("y", Value::Int(0))]);
        let mut frame = summing_fields(m.clone(), Value::Int(0), 3);
        let mut host = Recording {
            again_returns: vec![Stop::At(10)],
            sites: sites(shape_of(&m)),
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(10));
        assert_eq!((host.quick_calls, host.again_calls), (vec![6], vec![6]));
        // A string where the write goes: the runtime frees it.
        let m = record(&[("x", Value::Float(1.0)), ("y", Value::Str("old".into()))]);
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
            ("x", Value::Float(1.0)),
            ("y", Value::Int(0)),
        ] {
            entries.add_field(name, value);
        }
        entries.shift_remove("z");
        assert_eq!(entries.shape(), cigscript::shape::NONE);
        let mut frame = summing_fields(Value::record(entries), Value::Int(0), 3);
        let mut host = Recording {
            quick_returns: vec![(1, Some((6, Value::Float(1.0)))), (1, None)],
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(10));
        assert_eq!(host.quick_calls, vec![6, 8]);
        assert_eq!(host.fields_calls, vec![0, 0], "asked at each, and refused");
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

    #[test]
    fn an_instruction_the_runtime_raised_in_ends_the_body_with_its_error() {
        let (code, rows) = load(&sum_fields(), Rule::Loops, Mode::Promoted);
        let m = record(&[("x", Value::Float(2.5)), ("y", Value::Int(0))]);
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
        frame.extend([Value::str("x"), Value::Null, Value::Bool(true)]);
        frame.push(Value::Int(0));
        frame.push(r10);
        frame
    }

    #[test]
    fn a_loops_scratch_registers_are_freed_once_where_it_is_entered() {
        for mode in [Mode::Promoted, Mode::Frame, Mode::Checked] {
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
            assert_eq!(host.clear_calls, [5, 6, 10], "{mode:?}");
            assert!(
                host.run_calls.is_empty()
                    && host.again_calls.is_empty()
                    && host.quick_calls.is_empty(),
                "{mode:?}"
            );
            assert!(matches!(frame[5], Value::Int(1)), "{mode:?}");
            assert!(matches!(frame[10], Value::Int(-1)), "{mode:?}");
        }
    }

    #[test]
    fn a_scratch_register_that_owns_nothing_asks_the_runtime_for_nothing() {
        let (code, rows) = load(&two_loops(), Rule::Loops, Mode::Promoted);
        let mut frame = entering(Value::Int(77), Value::Float(1.5));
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
        for mode in [Mode::Promoted, Mode::Frame, Mode::Checked] {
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
            assert_eq!(host.clear_calls, [10], "{mode:?}");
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
        for mode in [Mode::Promoted, Mode::Checked] {
            let (code, rows) = load(&sum_loop(), Rule::Loops, mode);
            let mut frame = at_the_loop(0, 0);
            frame[0] = Value::Float(1.5);
            let mut host = Recording::default();
            let (stop, _) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
            assert!(
                matches!(stop, Stop::Defect(5) | Stop::Defect(6)),
                "{mode:?}: {stop:?}"
            );
            assert!(matches!(frame[0], Value::Float(v) if v == 1.5), "untouched");
        }
        // Read with its tag at every instruction, the same frame is no
        // defect: the add's inline form takes two numbers.
        let (code, rows) = load(&sum_loop(), Rule::Loops, Mode::Frame);
        let mut frame = at_the_loop(0, 9);
        frame[0] = Value::Float(1.5);
        let mut host = Recording::default();
        let (stop, _) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(8));
        assert!(
            matches!(frame[0], Value::Float(v) if v == 10.5),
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
                (Value::Int(2), Value::Float(0.5)),
                (Value::Float(0.5), Value::Int(2)),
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
            let frame = vec![Value::Int(2), Value::Float(0.5), Value::Null];
            let (_, frame, host) = once(&m, Mode::Promoted, profile, frame, 1);
            assert!(
                matches!(frame[2], Value::Float(v) if v == 2.5),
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
        let (_, frame, host) = run(&floats, Value::Float(2.5), Value::Float(0.5));
        assert!(
            matches!(frame[2], Value::Float(v) if v == 2.0),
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
        let (_, frame, host) = run(&mixed, Value::Int(2), Value::Float(0.5));
        assert!(
            matches!(frame[2], Value::Float(v) if v == 1.5),
            "{}",
            frame[2].repr()
        );
        assert!(host.again_calls.is_empty());
        let (_, _, host) = run(&mixed, Value::Float(0.5), Value::Int(2));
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
            vec![Value::Float(1.0), Value::Float(0.0), Value::Null],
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
                vec![Value::Float(0.5), Value::Null],
                1,
            );
            assert!(
                matches!(frame[1], Value::Float(v) if v == 1.5),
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
        for miss in [Value::Float(1.5), Value::Int(i64::MIN), text("a")] {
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
                matches!(frame[2], Value::Bool(v) if v == want),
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
                (Value::Float(1.0), Value::Float(2.0)),
                (text("a"), text("b")),
            ] {
                let said = format!("{op:?}: {} and {}", x.repr(), y.repr());
                let (_, frame, host) =
                    once(&m, Mode::Frame, Some(&ints), vec![x, y, Value::Null], 1);
                assert_eq!(host.again_calls, vec![0], "{said}");
                assert!(host.quick_calls.is_empty(), "{said}");
                assert!(matches!(frame[2], Value::Null), "{said}");
            }
            let (_, _, host) = once(
                &m,
                Mode::Promoted,
                None,
                vec![text("a"), text("b"), Value::Null],
                1,
            );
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
            vec![Value::Float(f64::NAN), Value::Float(1.0), Value::Null],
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
                vec![Value::Float(1.0), Value::Float(2.0), Value::Null],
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
    /// for its elements. What else the form does not cover is no failed
    /// guess, and keeps `quick` first: an element that owns memory, an
    /// index past the end.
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
            assert_eq!(host.list_calls, vec![0], "{mode:?}");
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
            // An element that owns memory, and an index past the end:
            // `quick` is asked first, as with no profile.
            let strings = list_of(vec![text("a"), text("b")]);
            for (xs, i) in [(strings, 1), (numbers(), 9)] {
                let (_, _, host) = once(&m, mode, Some(&p), reading(xs, Value::Int(i)), 2);
                assert_eq!(host.list_calls, vec![0], "{mode:?}");
                assert_eq!(
                    (host.quick_calls.as_slice(), host.again_calls.as_slice()),
                    ([0].as_slice(), [0].as_slice()),
                    "{mode:?}"
                );
            }
        }
        // With no profile every one of them asks `quick` first, and an
        // object that is no list is found by asking for its elements.
        for (xs, i) in [(numbers(), text("k")), (text("abc"), Value::Int(1))] {
            let asked = matches!(i, Value::Int(_));
            let (_, _, host) = once(&m, Mode::Promoted, None, reading(xs, i), 2);
            assert_eq!(
                (host.quick_calls.as_slice(), host.again_calls.as_slice()),
                ([0].as_slice(), [0].as_slice())
            );
            assert_eq!(host.list_calls.len(), usize::from(asked));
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
        let (_, _, host) = once(
            &m,
            Mode::Frame,
            Some(&p),
            writing(numbers(), Value::Int(1), text("v")),
            3,
        );
        assert_eq!(
            (host.quick_calls.as_slice(), host.again_calls.as_slice()),
            ([0].as_slice(), [0].as_slice())
        );
    }

    /// In a loop a guessed read keeps the list in view from turn to
    /// turn: the object's tag is tested where the runtime is asked, and
    /// nowhere else.
    #[test]
    fn a_guessed_read_in_a_loop_asks_for_its_list_once() {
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
        assert_eq!(host.list_calls, vec![0]);
        assert!(host.again_calls.is_empty() && host.quick_calls.is_empty());
        // The add saw two ints, so the element is held as an int from
        // the read on. A float among the elements is then no miss of
        // the add: the body leaves after the read that gave it, and
        // nothing is asked of the interpreter.
        let floats = || {
            list_of(vec![
                Value::Int(1),
                Value::Float(0.5),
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
                let mut frame = vec![text("s"), Value::Null, Value::Bool(true), text("t")];
                let mut host = Recording {
                    quick_returns: vec![(1, Some((1, Value::Bool(wrote))))],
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
                let mut frame = vec![text("s"), Value::Null, Value::Bool(true), text("t")];
                let mut host = Recording {
                    again_returns: vec![Stop::At(3)],
                    again_writes: vec![(1, Value::Bool(wrote))],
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
                Value::Bool(true),
                Value::Bool(false),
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
                for mode in [Mode::Frame, Mode::Promoted, Mode::Checked] {
                    let said = format!("{said}, {mode:?}, {wrote}, again: {by_again}");
                    let (code, rows) = load(m, Rule::Every, mode);
                    let mut frame = frame();
                    let mut host = match by_again {
                        false => Recording {
                            quick_returns: vec![(1, Some((reg, Value::Bool(wrote))))],
                            ..Recording::default()
                        },
                        true => Recording {
                            again_returns: vec![Stop::At(pc + 1)],
                            again_writes: vec![(reg, Value::Bool(wrote))],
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

    /// #140 for a comparison: `==`, `<` and `<=` of two strings give a
    /// proven bool that the runtime writes, as the last instruction
    /// before a pc two ways meet at where the register is anything.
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
            let frame = || {
                vec![
                    text("s"),
                    Value::Null,
                    Value::Bool(true),
                    text("a"),
                    text("b"),
                ]
            };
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
                let mut frame = vec![text("a"), Value::Bool(true), text("a")];
                frame.resize(8, Value::Null);
                let answers = [(7, Value::Bool(false)), (7, Value::Bool(true))];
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
                Value::Bool(true),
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
        let frame = || vec![Value::Null, Value::Int(7), Value::Bool(true), text("t")];
        the_runtimes_answer_goes_on(&m, &frame, (2, 1, 3), "not over a held bool");
    }

    // ----- held guesses (decision 0010, sections 1 to 4) --------------------

    /// Whether the body set the mark of a guess's leave before it
    /// returned.
    fn marked(ctx: &Context) -> bool {
        ctx.flags & Context::LEFT_ON_A_GUESS != 0
    }

    fn floats_of(values: &[f64]) -> Vec<Value> {
        values.iter().map(|v| Value::Float(*v)).collect()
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
        let mut frame = scaling(list_of(floats_of(&[1.0, 2.0, 3.0])), Value::Float(2.0));
        let mut host = Recording::default();
        let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(11), "the return is the VM's");
        assert!(
            matches!(frame[2], Value::Float(v) if v == 12.0),
            "{}",
            frame[2].repr()
        );
        assert_eq!(ctx.steps_left, 997, "a step a turn");
        assert_eq!(host.list_calls, vec![0], "asked once");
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
        frame[2] = Value::Float(2.0);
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
        let mut frame = scaling(list_of(floats_of(&[1.0, 2.0, 3.0])), Value::Float(2.0));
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
        let xs = list_of(vec![Value::Float(1.0), Value::Int(7), Value::Float(3.0)]);
        let mut frame = scaling(xs, Value::Float(2.0));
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
        frame[8] = Value::Float(14.0);
        frame[2] = Value::Float(16.0);
        frame[3] = Value::Int(2);
        frame[6] = Value::Int(2);
        let mut host = Recording::default();
        let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 998, &mut host);
        assert_eq!(stop, Stop::At(11), "the last turn ran in machine code");
        assert!(!marked(&ctx));
        assert!(
            matches!(frame[2], Value::Float(v) if v == 22.0),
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
        for odd in [Value::Float(0.5), text("s")] {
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
            Value::Float(1.5),
            Value::Int(10),
            Value::Int(1),
            Value::Int(3),
            Value::Int(1),
            Value::Int(1),
            Value::Null,
        ];
        let mut host = Recording::default();
        let (stop, ctx) = enter(&code, &rows, 45, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(49));
        assert!(matches!(frame[2], Value::Int(13)), "{}", frame[2].repr());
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
        let framed = |r3: Value| vec![Value::Null, Value::Null, Value::Bool(true), r3, Value::Null];
        // Inline, and a float: on to the sum.
        let mut frame = framed(Value::Float(1.5));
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
            quick_returns: vec![(1, Some((1, Value::Float(2.5))))],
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
        frame[2] = Value::Bool(true);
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
            std::rc::Rc::strong_count(&kept),
            2,
            "the test's and the host's"
        );
        let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!(
            host.run_calls,
            vec![(28, 32)],
            "the call and the sum, one stretch"
        );
        assert_eq!(
            host.clear_calls,
            vec![5],
            "the runtime frees the list before the second turn's `R5 = 0`"
        );
        assert_eq!(
            std::rc::Rc::strong_count(&kept),
            1,
            "nothing holds the list the interpreter left: it is not leaked"
        );
        assert_eq!(host.list_calls, vec![5, 5], "asked again: no view is kept");
        assert_eq!(
            host.again_calls,
            vec![44],
            "the second read is the interpreter's"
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
        let mut frame = scaling(list_of(floats_of(&[1.0, 2.0, 3.0])), Value::Float(2.0));
        frame[2] = Value::Float(2.0);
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
            (Value::Float(4.0), vec![]),
        ] {
            let was = left.repr();
            let mut frame = second_turn(left);
            let mut host = Recording::default();
            let (stop, ctx) = enter(&code, &rows, 6, &mut frame, 1_000, &mut host);
            assert_eq!(stop, Stop::At(12), "{was}: both turns ran");
            assert!(!marked(&ctx), "{was}: no leave");
            assert_eq!(host.clear_calls, freed, "{was}");
            assert!(
                matches!(frame[2], Value::Float(v) if v == 12.0),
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
        let mut frame = scaling(list_of(floats_of(&[1.0, 2.0, 3.0])), Value::Float(2.0));
        let mut host = Recording::default();
        let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(11));
        assert!(!marked(&ctx));
        assert_eq!(
            reprs(&frame)[1..],
            ["2.0", "12.0", "null", "null", "null", "null", "3.0", "null"],
            "the sum, and nothing nobody reads"
        );
        // With no profile the same run stores what it stored: every
        // register the body holds.
        let (code, rows) = load(&scale(), Rule::Every, Mode::Promoted);
        let mut frame = scaling(list_of(floats_of(&[1.0, 2.0, 3.0])), Value::Float(2.0));
        let mut host = Recording::default();
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(11));
        assert_eq!(
            reprs(&frame)[2..=6],
            ["12.0", "2", "3", "1", "2"],
            "no profile: the window and the variable are written back"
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
        let mut frame = scaling(list_of(floats_of(&[1.0, 2.0])), Value::Float(2.0));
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
            Value::Bool(false),
            Value::Float(0.0),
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
            Value::Bool(true),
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
