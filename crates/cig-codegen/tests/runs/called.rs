// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Calls that a body makes by itself (decision 0026): real bodies that enter
//! each other on one stretch of registers, with a host that is asked for
//! nothing but where a test says so. What the runtime makes of the records is
//! for its own tests (cig-script, `src/vm/tests/called.rs`). Here it is what
//! machine code leaves in them, in the registers and in the context.

use super::*;
use cig_native::frames::IN_PLACE;
use cig_native::layout::{returned, ARGUMENTS, REFUSED};
use cig_native::{block, value, Frame, Record};

/// The modes in which a body makes its calls.
pub(super) const CALLING: [Mode; 5] = [
    Mode::Promoted,
    Mode::Audited,
    Mode::Frame,
    Mode::Walked,
    Mode::WalkedAudited,
];

/// A module's bodies, each open to the others.
pub(super) struct Bodies {
    code: cig_native::Code,
    pub(super) rows: Vec<cig_native::Body>,
    pub(super) functions: Functions,
}

/// Where a run starts from: how many steps are left, and how many calls there is
/// room for.
#[derive(Clone, Copy)]
pub(super) struct Room {
    pub(super) steps: i64,
    pub(super) calls: usize,
}

pub(super) const PLENTY: Room = Room {
    steps: 1_000,
    calls: 20,
};

/// How many registers a run has: enough for all that a test calls.
pub(super) const REGISTERS: usize = 60;

impl Bodies {
    /// Those of `m`, whose functions take so many arguments each.
    pub(super) fn of(m: &Module, mode: Mode, arities: &[u32]) -> Bodies {
        Bodies::from_a_record(m, mode, arities, None)
    }

    /// The same of a program of whose runs there is a record, if there is.
    pub(super) fn from_a_record(
        m: &Module,
        mode: Mode,
        arities: &[u32],
        record: Option<&Profile>,
    ) -> Bodies {
        Bodies::made(load_from(m, Rule::Every, mode, record), arities)
    }

    /// Those that a build ships. The runtime comes into a loop of the top level, and into a
    /// function that machine code calls by way of its beginning alone.
    pub(super) fn as_it_ships(m: &Module, mode: Mode, arities: &[u32]) -> Bodies {
        Bodies::made(load(m, Rule::Loops, mode), arities)
    }

    /// The same of a program of whose runs there is a record.
    pub(super) fn as_it_ships_from(
        m: &Module,
        mode: Mode,
        arities: &[u32],
        record: &Profile,
    ) -> Bodies {
        Bodies::made(load_from(m, Rule::Loops, mode, Some(record)), arities)
    }

    fn made((code, rows): (cig_native::Code, Vec<cig_native::Body>), arities: &[u32]) -> Bodies {
        let functions = Functions::of(arities.iter().copied());
        for (body, row) in rows.iter().enumerate() {
            let at = code.address(body).expect("a body");
            functions.open(row.func as usize, at);
        }
        Bodies {
            code,
            rows,
            functions,
        }
    }

    /// Enter the top level at `pc`, on `regs`.
    pub(super) fn enter(
        &self,
        pc: u32,
        regs: &mut [Value],
        room: Room,
        host: &mut Recording,
    ) -> Came {
        let at = self.rows[0].resumes.iter().position(|p| *p == pc);
        let at = at.unwrap_or_else(|| panic!("pc {pc} of {:?}", self.rows[0].resumes));
        let (mut ctx, _records) = self.context(regs, room, host);
        let own = ctx.top;
        let stop = self.code.enter(0, at as u32, &mut ctx, host);
        assert_eq!(ctx.top, own, "the body stands at its own record");
        let calls = self.rows.iter().map(|row| row.func as usize);
        Came {
            stop: stop.expect("a body and a resume point it has"),
            steps: ctx.steps_left,
            calls: calls.map(|func| self.functions.take_calls(func)).collect(),
        }
    }

    /// Call function `func` as the runtime does, on a record of the runtime's own: what
    /// the body gives back, and what the function gave.
    pub(super) fn call(
        &self,
        (func, closure): (u32, Option<*const u8>),
        args: &[Value; ARGUMENTS],
        (regs, room): (&mut [Value], Room),
        host: &mut Recording,
    ) -> (u64, Value) {
        let (mut ctx, _records) = self.context(regs, room, host);
        let own = ctx.top;
        let body = self.rows.iter().position(|row| row.func == func);
        let (body, on) = (body.expect("its body"), Record::Ours(closure));
        let mut gave = Value::Null;
        let what = self
            .code
            .enter_called(body, on, (args, &mut gave), &mut ctx, host);
        assert_eq!(ctx.top, own, "the runtime's record is on top again");
        (what.expect("a body"), gave)
    }

    /// The context that a run on `regs` finds, and its records: the runtime's own is the
    /// first.
    fn context(
        &self,
        regs: &mut [Value],
        room: Room,
        host: &mut Recording,
    ) -> (Context, Vec<Frame>) {
        let mut ctx = Context::new(room.steps, room.calls as i64);
        ctx.frame = regs.as_mut_ptr().cast();
        host.frame = Some((regs.as_mut_ptr(), regs.len()));
        host.sites.resize(256, 0);
        host.ways.resize(2 * WAYS, 0);
        ctx.ways = host.ways.as_ptr();
        for row in &self.rows {
            let cells = host.sites.as_ptr();
            let func = row.func as usize;
            let constants = constants_at(&self.rows, func).cast();
            self.functions.know(func, cells, constants);
        }
        ctx.functions = self.functions.first();
        // One behind the last: that of a call that is one too many is written before anybody
        // looks.
        let mut records = vec![Frame::default(); 2 + room.calls];
        records[0].marks = HERE;
        let all = records.as_mut_ptr_range();
        (ctx.top, ctx.top_end) = (all.start, all.end.wrapping_sub(1));
        host.own = Some((ctx.top, ctx.frame));
        (ctx, records)
    }
}

/// How a run ended: the stop, what the context says, and how many calls machine
/// code made of each function.
#[derive(Debug, PartialEq)]
pub(super) struct Came {
    pub(super) stop: Stop,
    pub(super) steps: i64,
    pub(super) calls: Vec<u64>,
}

/// `f`, never compiled into its caller because it is too long: behind its last return is
/// what nobody gets to.
pub(super) fn too_long(mut f: Function) -> Function {
    let last = *f.instrs.last().expect("a return");
    f.instrs.extend([Instr::abc(Op::NOP, 0, 0, 0); 80]);
    f.instrs.push(last);
    f
}

/// A function that is never compiled into its caller ([`too_long`]): a step, `work`, a loop of
/// no turns with its window from `spare` on, and the return of `result`.
pub(super) fn apart(arity: u16, work: Vec<Instr>, (spare, result): (u8, u8)) -> Function {
    let mut instrs = vec![steps(0, 1)];
    instrs.extend(work);
    let window = u32::from(spare);
    instrs.extend([
        Instr::asbx(Op::LOADINT, spare, 0),
        Instr::asbx(Op::LOADINT, spare + 1, 0),
        Instr::asbx(Op::LOADINT, spare + 2, 1),
        Instr::asbx(Op::FORPREP, spare, 2),
        steps(1, 1),
        Instr::asbx(Op::FORLOOP, spare, -2),
        Instr::abc(Op::RET, result, 0, 0),
    ]);
    let mut f = function(window + 4, arity, instrs);
    f.kind = FuncKind::Pull;
    too_long(f)
}

/// `main(x, y) { snuff f(x, y) }`: the arguments go to `R3` and `R4`, the
/// result to `R2`, and the call is at pc 3.
pub(super) fn calls_once(f: Function) -> Module {
    let mut main = function(
        5,
        2,
        vec![
            steps(0, 1),
            Instr::abc(Op::MOV, 3, 0, 0),
            Instr::abc(Op::MOV, 4, 1, 0),
            Instr::abc(Op::CALLF, 2, 2, 0),
            Instr::abc(Op::RET, 2, 0, 0),
        ],
    );
    main.children = vec![f];
    main.callees = vec![1];
    module(main)
}

/// The registers of a run: `own` first, and nobody has left anything in the others.
pub(super) fn regs(own: Vec<Value>) -> Vec<Value> {
    let mut regs = own;
    regs.resize(REGISTERS, Value::Null);
    regs
}

/// None of these registers holds a list: what a call leaves above its result.
pub(super) fn have_nothing(regs: &[Value], said: &str) {
    for (r, v) in regs.iter().enumerate() {
        assert!(!matches!(v, Value::List(_)), "{said}: {r}: {}", v.repr());
    }
}

/// Nobody has `v` but this test and the registers it can be seen in, and
/// `others`.
pub(super) fn is_accounted_for(v: &Value, regs: &[Value], others: usize, said: &str) {
    let is_it = |r: &&Value| match (r, v) {
        (Value::List(r), Value::List(v)) => cigscript::held::Held::ptr_eq(r, v),
        _ => false,
    };
    let seen = regs.iter().filter(is_it).count();
    assert_eq!(holders(v), 1 + seen + others, "{said}: {}", v.repr());
}

/// The host was asked for nothing.
pub(super) fn was_left_alone(host: &Recording, said: &str) {
    let asked = [&host.again_calls, &host.quick_calls, &host.clear_calls];
    assert!(asked.iter().all(|calls| calls.is_empty()), "{said}");
    assert!(host.run_calls.is_empty(), "{said}: {:?}", host.run_calls);
    assert!(host.stood.is_empty(), "{said}: {:?}", host.stood);
    assert!(host.carry_calls.is_empty(), "{said}");
}

#[test]
fn bodies_enter_each_other_and_each_result_is_where_the_call_wants_it() {
    // `f(a, b) { t = g(b, a); snuff t }` and `g(p, q) { snuff q }`: what comes
    // back is the first argument, through two calls.
    let g = apart(2, vec![Instr::abc(Op::NOP, 0, 0, 0)], (2, 1));
    let work = vec![
        Instr::abc(Op::MOV, 3, 1, 0),
        Instr::abc(Op::MOV, 4, 0, 0),
        Instr::abc(Op::CALLF, 2, 2, 0),
    ];
    let mut f = apart(2, work, (5, 2));
    f.children = vec![g];
    f.callees = vec![2];
    let m = calls_once(f);
    for mode in CALLING {
        let said = format!("{mode:?}");
        let bodies = Bodies::of(&m, mode, &[0, 2, 2]);
        let (x, y) = (list_of(ints(&[1])), list_of(ints(&[2])));
        let mut regs = regs(vec![x.clone(), y.clone()]);
        let mut host = Recording::default();
        let came = bodies.enter(0, &mut regs, PLENTY, &mut host);
        let want = Came {
            stop: Stop::At(4),
            // One of each function's.
            steps: 997,
            calls: vec![0, 1, 1],
        };
        assert_eq!(came, want, "{said}");
        assert_eq!(regs[2].repr(), "[1]", "{said}");
        was_left_alone(&host, &said);
        for v in [&x, &y] {
            is_accounted_for(v, &regs, 0, &said);
        }
        // `f` has nine registers from R3 on, `g` six from R6 on, their arguments
        // among them.
        have_nothing(&regs[3..], &said);
    }
}

/// A function value as machine code finds one: a block with the function's row
/// and what it captured. Its count starts so high that nobody ever frees it.
pub(super) struct Closure {
    block: Box<[u64; 16]>,
    /// The variables it captured, where they are several.
    several: Vec<[u64; 2]>,
}

const COUNTS: u64 = 1 << 20;

/// The sixteen bytes of a value, which goes on owning what it has.
pub(super) fn words(v: &Value) -> [u64; 2] {
    // SAFETY: a value is sixteen bytes, and these are read as numbers alone.
    unsafe { std::ptr::read(std::ptr::from_ref(v).cast()) }
}

/// The tag of a capture that says where a variable is that others have too.
const ELSEWHERE: u64 = 255;

/// Such a variable, holding `v`: a block with the value in it, and the capture
/// that says where the block is.
pub(super) fn shared(v: &Value) -> (Box<[u64; 5]>, [u64; 2]) {
    let [tag, payload] = words(v);
    let block = Box::new([COUNTS, COUNTS, 0, tag, payload]);
    let at = std::ptr::from_ref(&*block) as u64;
    (block, [ELSEWHERE, at])
}

impl Closure {
    /// Of function `func`, with these captures.
    pub(super) fn of(bodies: &Bodies, func: usize, captures: Vec<[u64; 2]>) -> Closure {
        let mut made = Closure {
            block: Box::new([0; 16]),
            several: captures,
        };
        (made.block[0], made.block[1]) = (COUNTS, COUNTS);
        made.block[block::ROW / 8] = bodies.functions.row(func) as u64;
        let captured = block::CAPTURED / 8;
        match &made.several[..] {
            [one] => (made.block[captured], made.block[captured + 1]) = (one[0], one[1]),
            several => made.block[captured] = several.as_ptr() as u64,
        }
        made
    }

    /// Where the variables lie that it captured, as the runtime says it.
    pub(super) fn variables(&self) -> Vec<usize> {
        let several = self
            .several
            .iter()
            .map(|up| std::ptr::from_ref(up) as usize);
        let mut each: Vec<usize> = several.collect();
        if let [one] = &mut each[..] {
            *one = std::ptr::from_ref(&self.block[block::CAPTURED / 8]) as usize;
        }
        let here = each.iter().zip(&self.several);
        here.map(|(at, up)| match up[0] {
            ELSEWHERE => up[1] as usize + block::SHARED_VALUE,
            _ => *at,
        })
        .collect()
    }

    /// One more value that holds it.
    pub(super) fn value(&mut self) -> Value {
        self.block[0] += 1;
        let at = std::ptr::from_ref(&*self.block) as u64;
        // SAFETY: the tag of a function and an address. The count at that
        // address is never the last one, so nobody looks further than it.
        unsafe { std::mem::transmute([u64::from(value::FUNC), at]) }
    }

    /// Whether `v` is one of the values that hold it.
    fn is_in(&self, v: &Value) -> bool {
        let [tag, payload] = words(v);
        tag as u8 == value::FUNC && payload == std::ptr::from_ref(&*self.block) as u64
    }

    /// How many values hold it.
    pub(super) fn holders(&self) -> u64 {
        // Machine code writes the count.
        // SAFETY: a word of this block.
        let count = unsafe { std::ptr::read_volatile(self.block.as_ptr()) };
        count - COUNTS
    }
}

/// `main(f, x) { snuff f(x) }`: the function goes to `R2` and its argument to
/// `R3`, and the call is at pc 3.
fn calls_a_value(f: Function) -> Module {
    let mut main = function(
        4,
        2,
        vec![
            steps(0, 1),
            Instr::abc(Op::MOV, 2, 0, 0),
            Instr::abc(Op::MOV, 3, 1, 0),
            Instr::abc(Op::CALL, 2, 1, 0),
            Instr::abc(Op::RET, 2, 0, 0),
        ],
    );
    main.children = vec![f];
    module(main)
}

/// `f(a) { snuff [ups] }`, of a closure with so many variables: the last one is
/// what comes back.
pub(super) fn gives_what_it_captured(ups: u8) -> Function {
    let read = |up: u8| Instr::abc(Op::GETUP, 1, up, 0);
    let mut f = apart(1, (0..ups).map(read).collect(), (2, 1));
    f.upvalues = (0..ups)
        .map(|index| UpvalDesc {
            kind: UpvalKind::ParentLocal,
            index: index.into(),
        })
        .collect();
    f
}

#[test]
fn a_function_value_is_entered_with_what_it_captured() {
    // One variable lies in the closure's own block, several in one of theirs,
    // and one that others have too in one of its own.
    for (ups, is_shared) in [(1, false), (1, true), (3, false), (3, true)] {
        let m = calls_a_value(gives_what_it_captured(ups));
        for mode in ONE_BY_ONE_CALLING {
            let said = format!("{ups} captured, {is_shared}, {mode:?}");
            let bodies = Bodies::of(&m, mode, &[0, 1]);
            let kept = list_of(ints(&[7]));
            let (block, there) = shared(&kept);
            let last = if is_shared { there } else { words(&kept) };
            let mut captures = vec![words(&Value::Int(1)); usize::from(ups) - 1];
            captures.push(last);
            let mut f = Closure::of(&bodies, 1, captures);
            let mut regs = regs(vec![f.value(), Value::Int(3)]);
            // The audited build asks the runtime where each variable is.
            let mut host = Recording {
                captured_at: f.variables(),
                called_at: 3,
                ..Recording::default()
            };
            let came = bodies.enter(0, &mut regs, PLENTY, &mut host);
            let want = Came {
                stop: Stop::At(4),
                steps: 998,
                calls: vec![0, 1],
            };
            assert_eq!(came, want, "{said}");
            assert_eq!(regs[2].repr(), "[7]", "{said}");
            if mode == Mode::Audited {
                assert_eq!(host.captured_calls.len(), usize::from(ups), "{said}");
            } else {
                was_left_alone(&host, &said);
                assert!(host.captured_calls.is_empty(), "{said}");
            }
            is_accounted_for(&kept, &regs, 0, &said);
            // The call's register had the function, and the return let go of it.
            let seen = regs.iter().filter(|r| f.is_in(r)).count();
            assert_eq!((seen, f.holders()), (0, 0), "{said}");
            drop(block);
        }
    }
}

#[test]
fn a_value_nobody_can_enter_is_the_runtimes_to_call() {
    let m = calls_a_value(gives_what_it_captured(1));
    let nothing = vec![words(&Value::Null)];
    for mode in CALLING {
        let bodies = Bodies::of(&m, mode, &[0, 1]);
        let elsewhere = Bodies::of(&m, mode, &[0, 1]);
        let of_two = Bodies::of(&m, mode, &[0, 2]);
        let shut = Bodies::of(&m, mode, &[0, 1]);
        shut.functions.shut(1);
        let mut of_no_row = Closure::of(&bodies, 1, nothing.clone());
        of_no_row.block[block::ROW / 8] = 0;
        for (why, run, mut f) in [
            (
                "another program's",
                &bodies,
                Closure::of(&elsewhere, 1, nothing.clone()),
            ),
            (
                "takes two",
                &of_two,
                Closure::of(&of_two, 1, nothing.clone()),
            ),
            ("shut", &shut, Closure::of(&shut, 1, nothing.clone())),
            ("of no row", &bodies, of_no_row),
        ] {
            let said = format!("{why}, {mode:?}");
            let mut regs = regs(vec![f.value(), Value::Int(3)]);
            let mut host = Recording {
                run_returns: vec![Stop::At(4)],
                run_writes: vec![vec![(2, Value::Int(5))]],
                ..Recording::default()
            };
            let came = run.enter(0, &mut regs, PLENTY, &mut host);
            assert_eq!((came.stop, came.calls), (Stop::At(4), vec![0, 0]), "{said}");
            assert_eq!(host.run_calls, [(3, 4)], "{said}: the call");
            assert_eq!(regs[2].repr(), "5", "{said}");
            regs.clear();
            assert_eq!(f.holders(), 0, "{said}");
        }
        // What is no function at all.
        let mut regs = regs(vec![Value::Int(1)]);
        let mut host = Recording {
            run_returns: vec![Stop::Raised(3)],
            ..Recording::default()
        };
        let came = bodies.enter(0, &mut regs, PLENTY, &mut host);
        assert_eq!((came.stop, came.calls), (Stop::Raised(3), vec![0, 0]));
    }
}

/// `f(a, b) { snuff a + b }`, whose sum the runtime makes where the two are no
/// numbers.
pub(super) fn sum() -> Function {
    apart(2, vec![Instr::abc(Op::ADD, 2, 0, 1)], (3, 2))
}

/// What a call gave lies where the next one puts its result, and nobody reads it any
/// more. It goes before the next function is called, which may make something as large.
#[test]
fn what_the_last_call_gave_is_gone_while_the_next_one_runs() {
    // `r = same(x); r[0]; r = sum(a, b); snuff r`: the runtime makes the sum of two
    // texts. A result that nobody reads goes at once, so somebody has to.
    let same = apart(1, vec![Instr::abc(Op::NOP, 0, 0, 0)], (1, 0));
    let copy = |to: u8, from: u8| Instr::abc(Op::MOV, to, from, 0);
    let mut main = function(
        6,
        3,
        vec![
            steps(0, 1),
            copy(4, 0),
            Instr::abc(Op::CALLF, 3, 1, 0),
            Instr::asbx(Op::LOADINT, 4, 0),
            Instr::abc(Op::GETINDEX, 4, 3, 4),
            copy(4, 1),
            copy(5, 2),
            Instr::abc(Op::CALLF, 3, 2, 1),
            Instr::abc(Op::RET, 3, 0, 0),
        ],
    );
    main.children = vec![same, sum()];
    main.callees = vec![1, 2];
    let m = module(main);
    for mode in [Mode::Walked, Mode::WalkedAudited] {
        let said = format!("{mode:?}");
        let bodies = Bodies::of(&m, mode, &[0, 1, 2]);
        let x = list_of(ints(&[1]));
        let mut regs = regs(vec![x.clone(), Value::str("a"), Value::str("b")]);
        let mut host = Recording {
            called_at: 4,
            quick_returns: vec![(1, Some((2, Value::str("ab"))))],
            watched: Some(x.clone()),
            ..Recording::default()
        };
        let came = bodies.enter(0, &mut regs, PLENTY, &mut host);
        let calls = vec![0, 1, 1];
        assert_eq!((came.stop, came.calls), (Stop::At(8), calls), "{said}");
        // This test has it twice, and no register any more.
        assert_eq!(host.held_at_quick, [2], "{said}");
        assert_eq!(regs[3].repr(), "\"ab\"", "{said}");
    }
}

/// The body has no steps left behind the call, and nobody reads the register again that has
/// the result in its place and another list since. The bytecode, which goes on, has written
/// that over the result, so nothing of it is left there.
#[test]
fn what_a_call_gave_is_gone_where_the_body_leaves_after_it_was_written_over() {
    // `r = same(x); i = r[0]; r = y; if i < r[0] {}`, and a statement for which there is no
    // step.
    let same = apart(1, vec![Instr::abc(Op::NOP, 0, 0, 0)], (1, 0));
    let mut main = function(
        7,
        2,
        vec![
            steps(0, 1),
            Instr::abc(Op::MOV, 4, 0, 0),
            Instr::abc(Op::CALLF, 3, 1, 0),
            Instr::asbx(Op::LOADINT, 4, 0),
            Instr::abc(Op::GETINDEX, 5, 3, 4),
            Instr::abc(Op::MOV, 3, 1, 0),
            Instr::abc(Op::GETINDEX, 6, 3, 4),
            Instr::abc(Op::LTJ, 5, 6, 1),
            Instr::asbx(Op::JMP, 0, 0),
            steps(0, 1),
            Instr::abc(Op::RET, 5, 0, 0),
        ],
    );
    main.children = vec![same];
    main.callees = vec![1];
    let m = module(main);
    for mode in [Mode::Walked, Mode::WalkedAudited] {
        let said = format!("{mode:?}");
        let bodies = Bodies::of(&m, mode, &[0, 1]);
        let (x, y) = (list_of(ints(&[1])), list_of(ints(&[2])));
        let mut regs = regs(vec![x.clone(), y.clone()]);
        let mut host = Recording {
            called_at: 4,
            ..Recording::default()
        };
        // One for each function's beginning.
        let two = Room { steps: 2, ..PLENTY };
        let came = bodies.enter(0, &mut regs, two, &mut host);
        let calls = vec![0, 1];
        assert_eq!((came.stop, came.calls), (Stop::At(9), calls), "{said}");
        assert_eq!(regs[5].repr(), "1", "{said}");
        assert_ne!(regs[3].repr(), x.repr(), "{said}");
        is_accounted_for(&x, &regs, 0, &said);
        is_accounted_for(&y, &regs, 0, &said);
    }
}

/// A register was lent its value by another one, which a loop writes over. Where the loop is
/// left at its head nothing says so any more. The call that follows takes the value out of
/// the list that has it too, so it has to be held for that long. The register had something
/// older once, so what lies in its place goes in front of the call.
#[test]
fn who_lent_a_value_and_has_another_now_holds_it_for_no_call() {
    // `r = [0]; r[0]; r = q; while i < 2 { r[i]; q[0]; q = [i]; i += 1 }; t = r; r = 0;
    // g(xs, s); snuff t[0]`,
    // and `g(xs, s) { xs[0] = null; snuff s + s }`, whose sum the runtime makes.
    let g = apart(
        2,
        vec![
            Instr::asbx(Op::LOADINT, 2, 0),
            Instr::abc(Op::LOADNULL, 3, 0, 0),
            Instr::abc(Op::SETINDEX, 0, 2, 3),
            Instr::abc(Op::ADD, 4, 1, 1),
        ],
        (5, 4),
    );
    let copy = |to: u8, from: u8| Instr::abc(Op::MOV, to, from, 0);
    // The loop reads the lender and makes a list for it, or it gets a number and nobody
    // reads it.
    let of_a_list = [
        Instr::abc(Op::GETINDEX, 6, 1, 11),
        Instr::abc(Op::LISTOF, 1, 0, 0),
    ];
    let of_a_number = [Instr::abc(Op::NOP, 0, 0, 0), copy(1, 4)];
    for ([reads, writes], what) in [(of_a_list, "a list"), (of_a_number, "a number")] {
        let mut main = function(
            12,
            3,
            vec![
                steps(0, 1),
                Instr::asbx(Op::LOADINT, 4, 0),
                Instr::abc(Op::LISTOF, 3, 0, 0),
                Instr::abc(Op::GETINDEX, 6, 3, 4),
                copy(3, 1),
                Instr::asbx(Op::LOADINT, 5, 2),
                Instr::asbx(Op::LOADINT, 11, 0),
                Instr::abc(Op::LTJ, 4, 5, 1),
                Instr::asbx(Op::JMP, 0, 6),
                steps(1, 1),
                Instr::abc(Op::GETINDEX, 6, 3, 4),
                reads,
                writes,
                Instr::abc(Op::ADDK, 4, 4, 0),
                Instr::asbx(Op::LOOP, 0, -8),
                steps(0, 1),
                copy(7, 3),
                Instr::asbx(Op::LOADINT, 3, 0),
                copy(9, 0),
                copy(10, 2),
                Instr::abc(Op::CALLF, 8, 2, 0),
                Instr::abc(Op::GETINDEX, 6, 7, 3),
                Instr::abc(Op::RET, 6, 0, 0),
            ],
        );
        main.constants = vec![Constant::Int(1)];
        main.lists = vec![vec![Operand::Reg(4)]];
        main.children = vec![g.clone()];
        main.callees = vec![1];
        let m = module(main);
        for mode in [Mode::Walked, Mode::WalkedAudited] {
            let said = format!("{what}, {mode:?}");
            let bodies = Bodies::of(&m, mode, &[0, 2]);
            let v = list_of(ints(&[7, 8]));
            let mut regs = regs(vec![list_of(vec![v.clone()]), v.clone(), Value::str("a")]);
            let mut host = Recording {
                called_at: 9,
                quick_returns: vec![(1, Some((4, Value::str("aa"))))],
                watched: Some(v.clone()),
                ..Recording::default()
            };
            let came = bodies.enter(0, &mut regs, PLENTY, &mut host);
            let calls = vec![0, 1];
            assert_eq!((came.stop, came.calls), (Stop::At(22), calls), "{said}");
            assert_eq!(regs[6].repr(), "7", "{said}");
            host.watched = None;
            is_accounted_for(&v, &regs, 0, &said);
            // This test has it twice, and whoever holds it for the call.
            assert_eq!(host.held_at_quick, [3], "{said}");
        }
    }
}

#[test]
fn a_call_with_no_room_is_the_runtimes_to_make() {
    let m = calls_once(sum());
    for mode in CALLING {
        let bodies = Bodies::of(&m, mode, &[0, 2]);
        for (calls, direct) in [(1, 1), (0, 0)] {
            let said = format!("{calls} calls, {mode:?}");
            let mut regs = regs(vec![Value::Int(40), Value::Int(2)]);
            let mut host = Recording::default();
            if direct == 0 {
                host.run_returns = vec![Stop::At(4)];
                host.run_writes = vec![vec![(2, Value::Int(42))]];
            }
            let room = Room { calls, ..PLENTY };
            let came = bodies.enter(0, &mut regs, room, &mut host);
            assert_eq!(
                (came.stop, came.calls),
                (Stop::At(4), vec![0, direct]),
                "{said}"
            );
            assert_eq!(regs[2].repr(), "42", "{said}");
            assert_eq!(host.run_calls.len() as u64, 1 - direct, "{said}");
            // Nothing was done where it did not begin.
            assert!(host.stood.is_empty(), "{said}");
        }
    }
}

#[test]
fn a_call_that_stops_part_way_is_carried_on_from_where_it_did() {
    let m = calls_once(sum());
    for mode in CALLING {
        let said = format!("{mode:?}");
        let bodies = Bodies::of(&m, mode, &[0, 2]);
        let texts = || vec![Value::str("a"), Value::str("b"), Value::Null];
        // The budget ends before the function's first step: it stops there,
        // and the caller goes on when the runtime has run it to its return.
        let mut host = Recording {
            called_at: 3,
            carry_returns: vec![(Stop::At(4), Some((2, Value::Int(9))))],
            ..Recording::default()
        };
        let one_step = Room { steps: 1, ..PLENTY };
        let mut its = regs(texts());
        let came = bodies.enter(0, &mut its, one_step, &mut host);
        assert_eq!((came.stop, came.steps), (Stop::At(4), 0), "{said}");
        assert_eq!(host.carry_calls, [(Stop::At(0), 1)], "{said}");
        // The host was told of the call before it was asked, and what was left
        // of the budget when it was made: the caller's step was taken then.
        assert_eq!(host.stood, [[NEW | 3]], "{said}");
        assert_eq!(host.stood_steps, [0], "{said}");
        assert_eq!(its[2].repr(), "9", "{said}");
        // The runtime makes the sum, and the function goes on to its return. A
        // body made from a picture has it made in place.
        let walked = is_walked(mode);
        let ab = || (2, Value::str("ab"));
        let mut host = match walked {
            true => Recording {
                quick_returns: vec![(1, Some(ab()))],
                ..Recording::default()
            },
            false => Recording {
                again_returns: vec![Stop::At(2)],
                again_writes: vec![ab()],
                ..Recording::default()
            },
        };
        host.called_at = 3;
        let mut its = regs(texts());
        let came = bodies.enter(0, &mut its, PLENTY, &mut host);
        assert_eq!((came.stop, came.calls), (Stop::At(4), vec![0, 1]), "{said}");
        let asked = match walked {
            true => &host.quick_calls,
            false => &host.again_calls,
        };
        assert_eq!((asked, &host.stood), (&vec![1], &vec![vec![NEW | 3]]));
        assert_eq!(host.stood_steps, [999], "{said}");
        assert!(host.carry_calls.is_empty(), "{said}");
        assert_eq!(its[2].repr(), "\"ab\"", "{said}");
        // An error in it goes to the runtime with the call's record on top, and
        // what that says of it is the caller's stop.
        for (says, ends) in [
            (Stop::Raised(3), Stop::Raised(3)),
            // Caught further down: the caller goes on after the call.
            (Stop::At(4), Stop::At(4)),
            // The caller's own frame goes on somewhere else.
            (Stop::At(3), Stop::At(3)),
        ] {
            let mut host = Recording {
                called_at: 3,
                again_returns: vec![Stop::Raised(1)],
                // It says there that there is an error.
                quick_returns: vec![(2, None)],
                carry_returns: vec![(says, None)],
                ..Recording::default()
            };
            let mut its = regs(texts());
            let came = bodies.enter(0, &mut its, PLENTY, &mut host);
            assert_eq!(came.stop, ends, "{said}");
            assert_eq!(host.carry_calls, [(Stop::Raised(1), 1)], "{said}");
        }
    }
}

/// Nobody moves the record on top where a function is called or returns. So a body says that it's
/// its own when it asks for something: also when a function that it called has said so of its own
/// since, and in each turn of a loop that calls one.
#[test]
fn whoever_asks_the_runtime_for_something_says_whose_record_is_the_innermost() {
    // `main(x, y) { r = 0; for i in 0..2 { sum(x, y); r = x + y }; r = x + y; snuff r }`: the
    // runtime makes each sum, here and in the function.
    let own = Instr::abc(Op::ADD, 2, 0, 1);
    let mut main = function(
        10,
        2,
        vec![
            steps(0, 1),
            Instr::asbx(Op::LOADINT, 2, 0),
            Instr::asbx(Op::LOADINT, 3, 0),
            Instr::asbx(Op::LOADINT, 4, 2),
            Instr::asbx(Op::LOADINT, 5, 1),
            Instr::asbx(Op::FORPREP, 3, 6),
            steps(1, 1),
            Instr::abc(Op::MOV, 8, 0, 0),
            Instr::abc(Op::MOV, 9, 1, 0),
            Instr::abc(Op::CALLF, 7, 2, 0),
            own,
            Instr::asbx(Op::FORLOOP, 3, -6),
            own,
            Instr::abc(Op::RET, 2, 0, 0),
        ],
    );
    main.children = vec![sum()];
    main.callees = vec![1];
    let m = module(main);
    for mode in [Mode::Walked, Mode::WalkedAudited] {
        let said = format!("{mode:?}");
        let bodies = Bodies::of(&m, mode, &[0, 2]);
        let mut host = Recording {
            called_at: 8,
            quick_returns: vec![(1, Some((2, Value::Int(0)))); 6],
            ..Recording::default()
        };
        let mut its = regs(vec![Value::str("a"), Value::str("b")]);
        let came = bodies.enter(0, &mut its, PLENTY, &mut host);
        assert_eq!(
            (came.stop, came.calls),
            (Stop::At(13), vec![0, 2]),
            "{said}"
        );
        assert_eq!(host.quick_calls, [1, 10, 1, 10, 12], "{said}");
        assert_eq!(host.quick_records, [1, 0, 1, 0, 0], "{said}");
    }
}

/// A loop that calls nothing and has the runtime make something in each turn says it once, in front
/// of its first turn. Whoever comes there from a call has to see to that: an audited build asks
/// behind each thing that is made.
#[test]
fn a_loop_that_makes_something_says_once_whose_record_is_the_innermost() {
    // `main(x, y) { sum(x, y); for i in 0..2 { r = "a ${x}" }; snuff r }`
    let mut main = function(
        10,
        2,
        vec![
            steps(0, 1),
            Instr::abc(Op::MOV, 8, 0, 0),
            Instr::abc(Op::MOV, 9, 1, 0),
            Instr::abc(Op::CALLF, 7, 2, 0),
            Instr::asbx(Op::LOADINT, 2, 0),
            Instr::asbx(Op::LOADINT, 3, 0),
            Instr::asbx(Op::LOADINT, 4, 2),
            Instr::asbx(Op::LOADINT, 5, 1),
            Instr::asbx(Op::FORPREP, 3, 3),
            steps(1, 1),
            Instr::abc(Op::INTERP_L, 2, 1, 0),
            Instr::asbx(Op::FORLOOP, 3, -3),
            Instr::abc(Op::RET, 2, 0, 0),
        ],
    );
    main.constants = vec![Constant::Str("a ".into())];
    main.lists = vec![
        vec![Operand::Reg(0)],
        vec![Operand::Const(0), Operand::Reg(0)],
    ];
    main.children = vec![sum()];
    main.callees = vec![1];
    let m = module(main);
    for mode in [Mode::Walked, Mode::WalkedAudited] {
        let said = format!("{mode:?}");
        let bodies = Bodies::of(&m, mode, &[0, 2]);
        let mut host = Recording {
            called_at: 8,
            quick_returns: vec![(1, Some((2, Value::Int(0))))],
            builtin_returns: vec![cig_native::Came::Back(Value::str("a b")); 2],
            ..Recording::default()
        };
        let mut its = regs(vec![Value::str("a"), Value::str("b")]);
        let came = bodies.enter(0, &mut its, PLENTY, &mut host);
        assert_eq!(
            (came.stop, came.calls),
            (Stop::At(12), vec![0, 1]),
            "{said}"
        );
        assert_eq!(
            (host.quick_records, host.builtin_calls.len()),
            (vec![1], 2),
            "{said}"
        );
    }
}

/// A function that has too many values for the walk is made the other way, and its body says nothing
/// of the calls that it makes. What was said of its own is still there then, and is no word on them.
#[test]
fn a_body_that_says_nothing_may_stand_between_two_that_do() {
    // `long(x, y) { ...; r = sum(z, y); snuff r }`, called once.
    let mut code = vec![steps(0, 1)];
    code.extend(sums_of_each_other(2, 10, 100));
    code.extend([
        Instr::abc(Op::MOV, 12, 2, 0),
        Instr::abc(Op::MOV, 13, 1, 0),
        Instr::abc(Op::CALLF, 11, 2, 0),
        Instr::abc(Op::RET, 11, 0, 0),
    ]);
    let mut long = function(14, 2, code);
    long.kind = FuncKind::Pull;
    long.constants = vec![Constant::Int(3)];
    long.children = vec![sum()];
    long.callees = vec![2];
    let m = calls_once(long);
    let code_of = |mode: Mode| {
        let made = bodies_as(&m, Rule::Every, Arch::X86_64, mode).unwrap();
        let of = |func| made.report.iter().find(|f| f.func == func).expect("one");
        [0, 1, 2].map(|func| of(func).code_bytes)
    };
    let [walks, not] = [Mode::WalkedAudited, Mode::Audited].map(code_of);
    assert!(walks[1] == not[1] && walks[1] != 0, "{walks:?}, {not:?}");
    assert!(
        walks[0] != not[0] && walks[2] != not[2],
        "{walks:?}, {not:?}"
    );
    for mode in [Mode::Walked, Mode::WalkedAudited] {
        let bodies = Bodies::of(&m, mode, &[0, 2, 2]);
        let mut its = regs(vec![Value::Int(0), Value::Int(7)]);
        let mut host = Recording::default();
        let came = bodies.enter(0, &mut its, PLENTY, &mut host);
        assert_eq!(
            (came.stop, came.calls, its[2].repr().as_str()),
            (Stop::At(4), vec![0, 1, 1], "7"),
            "{mode:?}"
        );
    }
}

/// What the caller took for the steps behind its call is spent on nothing yet where the function
/// stops: the runtime goes on with it.
#[test]
fn a_call_that_is_carried_on_has_the_steps_that_its_caller_took_ahead() {
    // `main(x, y) { r = sum(x, y); snuff r }`, with two steps behind the call.
    let mut main = function(
        5,
        2,
        vec![
            steps(0, 1),
            Instr::abc(Op::MOV, 3, 0, 0),
            Instr::abc(Op::MOV, 4, 1, 0),
            Instr::abc(Op::CALLF, 2, 2, 0),
            steps(0, 2),
            Instr::abc(Op::RET, 2, 0, 0),
        ],
    );
    main.children = vec![sum()];
    main.callees = vec![1];
    let m = module(main);
    for mode in CALLING {
        let said = format!("{mode:?}");
        let bodies = Bodies::of(&m, mode, &[0, 2]);
        let mut host = Recording {
            called_at: 3,
            again_returns: vec![Stop::Raised(1)],
            quick_returns: vec![(2, None)],
            carry_returns: vec![(Stop::At(4), Some((2, Value::Int(9))))],
            ..Recording::default()
        };
        let mut its = regs(vec![Value::str("a"), Value::str("b"), Value::Null]);
        let came = bodies.enter(0, &mut its, PLENTY, &mut host);
        assert_eq!(host.carry_calls, [(Stop::Raised(1), 1)], "{said}");
        // One was the caller's and one the function's.
        assert_eq!(host.carry_steps, [998], "{said}");
        assert_eq!((came.stop, came.steps), (Stop::At(5), 996), "{said}");
        assert_eq!(its[2].repr(), "9", "{said}");
    }
}

/// Nobody holds what the register of a call's result was lent before: the function that is
/// called may put something else where that came from, and then it's gone. So the body
/// doesn't look there again when the call comes back with an error.
#[test]
fn what_the_results_register_was_lent_is_left_alone_behind_an_error() {
    // `r = o.n; i = r[i]; r = sum(x, y); snuff r + i`, and there is no such sum.
    let copy = |to: u8, from: u8| Instr::abc(Op::MOV, to, from, 0);
    let mut main = function(
        7,
        4,
        vec![
            steps(0, 1),
            Instr::abc(Op::GETFIELD, 4, 0, 0),
            Instr::abc(Op::GETINDEX, 3, 4, 3),
            copy(5, 1),
            copy(6, 2),
            Instr::abc(Op::CALLF, 4, 2, 0),
            Instr::abc(Op::ADD, 4, 4, 3),
            Instr::abc(Op::RET, 4, 0, 0),
        ],
    );
    main.constants = vec![Constant::Str("n".into())];
    main.children = vec![sum()];
    main.callees = vec![1];
    let m = module(main);
    for mode in [Mode::Walked, Mode::WalkedAudited] {
        let said = format!("{mode:?}");
        let bodies = Bodies::of(&m, mode, &[0, 2]);
        let n = list_of(ints(&[7]));
        let o = record(&[("n", n.clone())]);
        let mut its = regs(vec![o.clone(), Value::str("a"), Value::Null, Value::Int(0)]);
        let mut host = Recording {
            called_at: 5,
            again_returns: vec![Stop::Raised(1)],
            quick_returns: vec![(2, None)],
            carry_returns: vec![(Stop::Raised(5), None)],
            ..Recording::default()
        };
        host.sites.resize(256, 0);
        host.sites[1] = found(shape_of(&o), 0);
        let came = bodies.enter(0, &mut its, PLENTY, &mut host);
        assert_eq!(
            (came.stop, came.calls),
            (Stop::Raised(5), vec![0, 1]),
            "{said}"
        );
        assert_eq!(
            its[3].repr(),
            "7",
            "{said}: it read the field's list by itself"
        );
        assert_eq!(its[4].repr(), "null", "{said}");
        is_accounted_for(&n, &its, 1, &said);
    }
}

#[test]
fn a_call_inside_one_in_place_leaves_a_word_for_each() {
    // `for i in 0..10 { total = f(total, i) }`, where `f(a, b) { snuff g(a, b) }`
    // is written in the loop and `g` is entered.
    let work = vec![
        Instr::abc(Op::MOV, 4, 0, 0),
        Instr::abc(Op::MOV, 5, 1, 0),
        Instr::abc(Op::CALLF, 3, 2, 0),
        Instr::abc(Op::MOV, 2, 3, 0),
    ];
    let mut f = small(work, Vec::new());
    f.reg_count = 6;
    f.children = vec![sum()];
    f.callees = vec![2];
    let m = loop_that_calls(f);
    for mode in ONE_BY_ONE_CALLING {
        let said = format!("{mode:?}");
        let bodies = Bodies::of(&m, mode, &[0, 2, 2]);
        assert_eq!(bodies.rows[0].calls.len(), 1, "{said}: `f` is in place");
        let mut its = regs(at_the_call(0, 0));
        let mut host = Recording::default();
        let came = bodies.enter(5, &mut its, PLENTY, &mut host);
        let want = Came {
            stop: Stop::At(11),
            // A turn is a step, and so are `f` and `g`.
            steps: 970,
            calls: vec![0, 0, 10],
        };
        assert_eq!(came, want, "{said}");
        assert_eq!(its[0].repr(), "45", "{said}");
        was_left_alone(&host, &said);
        // Where `g` asks for something the host finds both: the call of `f`,
        // which has no body, and the one in it. `f`'s registers start at R6, and
        // `g`'s at its fifth.
        let mut its = regs(at_the_call(0, 9));
        its[0] = Value::str("a");
        let mut host = Recording {
            called_at: 10,
            again_returns: vec![Stop::At(2)],
            again_writes: vec![(2, Value::str("a9"))],
            ..Recording::default()
        };
        let came = bodies.enter(5, &mut its, PLENTY, &mut host);
        assert_eq!(came.stop, Stop::At(11), "{said}");
        assert_eq!(host.stood, [[NEW | IN_PLACE | 8, NEW | 3]], "{said}");
        assert_eq!(its[0].repr(), "\"a9\"", "{said}");
        // There is room for the one and not for the other: neither is there
        // when the runtime is asked to make the call, inside `f`.
        let mut its = regs(at_the_call(1, 9));
        let mut host = Recording {
            called_at: 6,
            run_returns: vec![Stop::At(4)],
            ..Recording::default()
        };
        let room = Room { calls: 1, ..PLENTY };
        let came = bodies.enter(5, &mut its, room, &mut host);
        assert_eq!(
            (came.stop, came.calls),
            (Stop::At(11), vec![0, 0, 0]),
            "{said}"
        );
        assert_eq!(
            (host.run_calls, host.within),
            (vec![(3, 4)], vec![1]),
            "{said}"
        );
        assert!(host.stood.is_empty(), "{said}: {:?}", host.stood);
        // And one that stops part way takes both away.
        let mut its = regs(at_the_call(0, 9));
        its[0] = Value::str("a");
        let mut host = Recording {
            called_at: 10,
            again_returns: vec![Stop::Raised(1)],
            carry_returns: vec![(Stop::Raised(3), None)],
            ..Recording::default()
        };
        let came = bodies.enter(5, &mut its, PLENTY, &mut host);
        assert_eq!(came.stop, Stop::Raised(3), "{said}");
        assert_eq!(host.carry_calls, [(Stop::Raised(1), 2)], "{said}");
    }
}

/// The runtime makes a frame of the call in place where the function inside asks for
/// something, and reads in the register below that one's which function it is of.
#[test]
fn a_call_inside_one_through_a_value_is_machine_codes_too() {
    // `for i in 0..10 { total += f(x, i) }`, where `f(a, b) { snuff g(a, b) }` is a value
    // that a run saw there: it's written in the loop, and `g` is entered.
    let work = vec![
        Instr::abc(Op::MOV, 4, 0, 0),
        Instr::abc(Op::MOV, 5, 1, 0),
        Instr::abc(Op::CALLF, 3, 2, 0),
        Instr::abc(Op::MOV, 2, 3, 0),
    ];
    let mut f = small(work, Vec::new());
    f.reg_count = 6;
    f.children = vec![sum()];
    f.callees = vec![2];
    let m = loop_through_a_value(vec![f]);
    for mode in [Mode::Walked, Mode::WalkedAudited] {
        let said = format!("{mode:?}");
        let seen = seen_there(&[1], false);
        let bodies = Bodies::from_a_record(&m, mode, &[0, 2, 2], Some(&seen));
        let row = cig_native::Placed {
            within: 0,
            pc: 9,
            func: 1,
        };
        assert_eq!(bodies.rows[0].calls, [row], "{said}");
        let mut f = Closure::of(&bodies, 1, Vec::new());
        let mut its = regs(about_to_call(f.value(), Value::Int(1)));
        let mut host = Recording::default();
        let came = bodies.enter(5, &mut its, PLENTY, &mut host);
        let want = Came {
            stop: Stop::At(12),
            // A turn is a step, and so are `f` and `g`.
            steps: 970,
            calls: vec![0, 0, 10],
        };
        assert_eq!(came, want, "{said}");
        assert_eq!(its[0].repr(), "55", "{said}");
        was_left_alone(&host, &said);
        // The runtime makes the sum of a text and a number, which is an error here. The
        // registers of `f` begin at R8, and those of `g` at its fifth.
        let mut its = regs(about_to_call(f.value(), Value::str("a")));
        let mut host = Recording {
            called_at: 12,
            quick_returns: vec![(2, None)],
            carry_returns: vec![(Stop::Raised(3), None)],
            looks_in: Some(7),
            ..Recording::default()
        };
        let came = bodies.enter(5, &mut its, PLENTY, &mut host);
        assert_eq!(came.stop, Stop::Raised(3), "{said}");
        assert_eq!(host.stood, [[NEW | IN_PLACE | 9, NEW | 3]], "{said}");
        assert_eq!(host.carry_calls, [(Stop::Raised(1), 2)], "{said}");
        // A tag is one byte, and those beside it say nothing.
        let its_own = |[tag, at]: [u64; 2]| (tag as u8, at);
        let there: Vec<(u8, u64)> = host.was_there.iter().copied().map(its_own).collect();
        assert_eq!(there, [its_own(words(&its[5]))], "{said}: the function");
        its.clear();
        assert_eq!(f.holders(), 0, "{said}");
    }
}

#[test]
fn a_call_in_a_loop_of_a_function_with_a_loop_keeps_both_depths() {
    // `for i in 0..10 { total = f(total, i) }` where `f` has a loop of one turn:
    // it returns with one loop on its count, and the caller is in its own.
    let mut f = sum();
    f.instrs[3] = Instr::asbx(Op::LOADINT, 4, 1);
    let m = loop_that_calls(f);
    for mode in CALLING {
        let bodies = Bodies::of(&m, mode, &[0, 2]);
        let mut its = regs(at_the_call(0, 0));
        let mut host = Recording::default();
        let came = bodies.enter(5, &mut its, PLENTY, &mut host);
        let want = Came {
            stop: Stop::At(11),
            // A turn, the function, and its own turn.
            steps: 970,
            calls: vec![0, 10],
        };
        assert_eq!(came, want, "{mode:?}");
        assert_eq!(its[0].repr(), "45", "{mode:?}");
    }
}

/// What the caller has seen of a list says nothing of it once the function it
/// was given to has run: that one may have put others in its place.
#[test]
fn a_list_is_looked_at_again_after_a_call() {
    // `main(xs) { for i in 0..1 { a = xs[0]; f(xs, xs); b = xs[0] }; snuff b }`,
    // where the runtime does the sum in `f`, and changes the list on the way. In
    // the loop the body keeps what it saw of the list.
    let mut main = function(
        12,
        1,
        vec![
            steps(0, 1),
            Instr::asbx(Op::LOADINT, 1, 0),
            Instr::asbx(Op::LOADINT, 2, 1),
            Instr::asbx(Op::LOADINT, 3, 1),
            Instr::asbx(Op::LOADINT, 5, 0),
            Instr::asbx(Op::FORPREP, 1, 7),
            steps(1, 1),
            Instr::abc(Op::GETINDEX, 6, 0, 5),
            Instr::abc(Op::MOV, 9, 0, 0),
            Instr::abc(Op::MOV, 10, 0, 0),
            Instr::abc(Op::CALLF, 8, 2, 0),
            Instr::abc(Op::GETINDEX, 7, 0, 5),
            Instr::asbx(Op::FORLOOP, 1, -7),
            Instr::abc(Op::RET, 7, 0, 0),
        ],
    );
    main.children = vec![sum()];
    main.callees = vec![1];
    let m = module(main);
    for mode in CALLING {
        let bodies = Bodies::of(&m, mode, &[0, 2]);
        let mut its = regs(vec![list_of(ints(&[1, 2]))]);
        let mut host = Recording {
            called_at: 9,
            moves_list: Some(0),
            again_returns: vec![Stop::At(2)],
            again_writes: vec![(2, Value::Int(0))],
            quick_returns: vec![(1, Some((2, Value::Int(0))))],
            ..Recording::default()
        };
        let came = bodies.enter(0, &mut its, PLENTY, &mut host);
        assert_eq!((came.stop, came.calls), (Stop::At(13), vec![0, 1]));
        // What it read first nobody reads again, and a body made from a picture
        // doesn't write that to the frame.
        let first = if is_walked(mode) { "null" } else { "1" };
        let read = [6, 7].map(|r: usize| its[r].repr());
        assert_eq!(read, [first, "101"], "{mode:?}");
    }
}

/// The registers may lie elsewhere when a call comes back than when it was made:
/// the caller goes on where they are now.
/// `main(x, y) { t = f(x, y); t = f(y, x); snuff t }`: the second return lets go of
/// what the first one gave. Where nobody else has it the runtime frees it, by where it
/// lies.
#[test]
fn a_return_lets_go_of_what_the_callers_register_held() {
    // `f(a, b) { snuff b }`, and `f(a, b) { snuff [b] }`.
    let gives = apart(2, vec![Instr::abc(Op::NOP, 0, 0, 0)], (2, 1));
    let mut makes = apart(2, vec![Instr::abc(Op::LISTOF, 2, 0, 0)], (3, 2));
    makes.lists = vec![vec![Operand::Reg(1)]];
    for (f, is_new) in [(gives, false), (makes, true)] {
        let mut m = calls_once(f);
        let copy = |to: u8, from: u8| Instr::abc(Op::MOV, to, from, 0);
        let call = Instr::abc(Op::CALLF, 2, 2, 0);
        m.main.instrs = vec![steps(0, 1), copy(3, 0), copy(4, 1), call];
        m.main.instrs.extend([copy(3, 1), copy(4, 0), call]);
        m.main.instrs.push(Instr::abc(Op::RET, 2, 0, 0));
        for mode in CALLING {
            let said = format!("{mode:?}, {is_new}");
            let bodies = Bodies::of(&m, mode, &[0, 2]);
            let (x, y) = (list_of(ints(&[1])), list_of(ints(&[2])));
            let mut its = regs(vec![x.clone(), y.clone()]);
            // A body made from a picture fills the new list by itself.
            let list = |v: &Value| (1, Some((2, list_of(vec![v.clone()]))));
            let mut host = Recording {
                called_at: 3,
                quick_returns: match is_new && !is_walked(mode) {
                    true => vec![list(&y), list(&x)],
                    false => Vec::new(),
                },
                ..Recording::default()
            };
            let came = bodies.enter(0, &mut its, PLENTY, &mut host);
            assert_eq!((came.stop, came.calls), (Stop::At(7), vec![0, 2]));
            assert!(host.quick_returns.is_empty(), "{said}");
            assert!(
                host.clear_calls.is_empty(),
                "{said}: it is told no register"
            );
            let result = if is_new { "[[1]]" } else { "[1]" };
            assert_eq!(its[2].repr(), result, "{said}");
            // The test has both and so have their registers, and the result has `x`.
            let of =
                |v: &Value| holders(v) - its[..2].iter().filter(|r| r.repr() == v.repr()).count();
            assert_eq!((of(&x), of(&y)), (2, 1), "{said}");
            have_nothing(&its[3..], &said);
        }
    }
}

/// `f(x, y) { snuff y }`, as the runtime calls it: on the record that the runtime has, with
/// the arguments in no register. They stay the runtime's, and what the function gives has a
/// holder more.
#[test]
fn the_runtime_lends_a_body_what_it_calls_it_with() {
    let m = calls_once(apart(2, vec![Instr::abc(Op::NOP, 0, 0, 0)], (2, 1)));
    for mode in CALLING {
        let said = format!("{mode:?}");
        let bodies = Bodies::of(&m, mode, &[0, 2]);
        let (x, y) = (list_of(ints(&[1])), list_of(ints(&[2])));
        let args = [x.clone(), y.clone(), Value::Null, Value::Null];
        let mut host = Recording::default();
        let mut regs = regs(Vec::new());
        let (what, gave) = bodies.call((1, None), &args, (&mut regs, PLENTY), &mut host);
        assert_eq!(returned(what), Some(value::LIST), "{said}");
        assert_eq!(gave.repr(), "[2]", "{said}");
        // This test, the arguments and what came back.
        assert_eq!((holders(&x), holders(&y)), (2, 3), "{said}");
        have_nothing(&regs, &said);
        assert_eq!(bodies.functions.take_calls(1), 1, "{said}");
        was_left_alone(&host, &said);
    }
}

/// A body that every call gives two numbers is called with a text. One that is made from a
/// picture refuses it, and where the runtime comes in at the first instruction after that it
/// stops there, on a guess. The older ones take what comes.
#[test]
fn a_body_refuses_what_no_call_gives_it() {
    let mut m = calls_once(apart(2, vec![Instr::abc(Op::NOP, 0, 0, 0)], (2, 1)));
    m.main.instrs[1] = Instr::asbx(Op::LOADINT, 3, 1);
    m.main.instrs[2] = Instr::asbx(Op::LOADINT, 4, 2);
    for mode in CALLING {
        let bodies = Bodies::of(&m, mode, &[0, 2]);
        let y = Value::str("text");
        let args = [Value::Int(1), y.clone(), Value::Null, Value::Null];
        let mut host = Recording::default();
        let mut regs = regs(Vec::new());
        let (what, gave) = bodies.call((1, None), &args, (&mut regs, PLENTY), &mut host);
        match is_walked(mode) {
            true => {
                assert_eq!((what, gave.repr()), (REFUSED, "null".into()), "{mode:?}");
                assert_eq!(bodies.functions.take_calls(1), 0, "{mode:?}");
                let at = bodies.rows.iter().position(|row| row.func == 1);
                let (mut ctx, _records) = bodies.context(&mut regs, PLENTY, &mut host);
                let stop = bodies
                    .code
                    .enter(at.expect("a body"), 0, &mut ctx, &mut host);
                assert_eq!(stop, Some(Stop::At(0)), "{mode:?}");
                assert_eq!(ctx.flags, Context::LEFT_ON_A_GUESS, "{mode:?}");
            }
            false => assert_eq!(gave.repr(), "\"text\"", "{mode:?}"),
        }
        was_left_alone(&host, "nothing to ask for");
    }
}

/// `main() { snuff f(3) }`, of a closure `f` that it makes over so many variables of its
/// own: ints, and a list as the last one.
fn makes_a_closure(f: Function) -> Module {
    let last = f.upvalues.len() as u8 - 1;
    let own = last + 1;
    let mut code = vec![steps(0, 1)];
    code.extend((0..last).map(|r| Instr::asbx(Op::LOADINT, r, 1)));
    code.extend([
        Instr::abc(Op::NEWLIST, last, 0, 0),
        Instr::abx(Op::CLOSURE, own, 0),
        Instr::asbx(Op::LOADINT, own + 1, 3),
        Instr::abc(Op::CALL, own, 1, 0),
        Instr::abc(Op::RET, own, 0, 0),
    ]);
    let mut main = function(u32::from(own) + 2, 0, code);
    main.children = vec![f];
    module(main)
}

/// A function whose value lies in no register: the runtime says where its block is.
#[test]
fn a_function_that_the_runtime_calls_finds_what_it_captured() {
    for (ups, mode) in [1, 2]
        .iter()
        .flat_map(|ups| CALLING.map(|mode| (*ups, mode)))
    {
        let said = format!("{ups} captured, {mode:?}");
        let m = makes_a_closure(gives_what_it_captured(ups));
        let bodies = Bodies::of(&m, mode, &[0, 1]);
        let kept = list_of(ints(&[7]));
        let (_block, apart) = shared(&kept);
        // The walk knows that nobody shares it in this module.
        let each = [Some(words(&kept)), (!is_walked(mode)).then_some(apart)];
        for captured in each.into_iter().flatten() {
            let mut captures = vec![words(&Value::Int(1)); usize::from(ups) - 1];
            captures.push(captured);
            let of = Closure::of(&bodies, 1, captures);
            let at = std::ptr::from_ref(&*of.block).cast::<u8>();
            let args = [const { Value::Null }; ARGUMENTS];
            let mut host = Recording {
                captured_at: of.variables(),
                ..Recording::default()
            };
            let mut regs = regs(Vec::new());
            let (what, gave) = bodies.call((1, Some(at)), &args, (&mut regs, PLENTY), &mut host);
            assert_eq!(returned(what), Some(value::LIST), "{said}: {what:#x}");
            assert_eq!(gave.repr(), "[7]", "{said}");
            drop(gave);
            assert_eq!(holders(&kept), 1, "{said}");
            have_nothing(&regs, &said);
            was_left_alone(&host, &said);
            // The audited body asks where each one is, and holds what it found to it.
            let asked = if mode == Mode::Audited { ups } else { 0 };
            assert_eq!(host.captured_calls.len(), usize::from(asked), "{said}");
        }
    }
}
