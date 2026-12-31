// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! `type_of(x) == "int"` as a compare of a tag (decision 0022).
//!
//! A check of a value's type is written out as CigScript: `if not
//! (type_of(n) == "int") { cough ... }`, with an `or` for a float and for a
//! value that may be null. As bytecode that is a `callb` of `type_of`, which
//! makes a text, then a comparison of that text with a constant one: an `eqk`
//! where the answer is a value, a `loadk` and an `eqj` or a `nej` where it is
//! a condition. The runtime runs each, and a body stores every register it
//! holds for the first two.
//!
//! What `type_of` gives is a function of the value's tag alone, one text for
//! each kind of value ([`named`]). So the comparison is a compare of the
//! argument's tag, and where the argument's type is known it is a constant.
//! This module says which instructions are such a check ([`names`]); it emits
//! nothing. [`crate::body`] writes the compare, and [`crate::calls`] takes
//! a small function with a check for what it is at a call whose argument has
//! a type.
//!
//! ## What a check is
//!
//! Instructions that stand one after the other in one block, with nothing
//! between them:
//!
//! - a `callb` or a `callb.l` of cig's `type_of` with one argument, a
//!   register or a constant;
//! - the comparison of its result with a text: an `eqk` that names the
//!   constant, or an `eqj` or a `nej` with a register that holds one.
//!
//! The register of an `eqj` or a `nej` holds a text in one of two ways. A
//! `loadk` stands between the two instructions and loads it, into a register
//! nobody reads afterwards: the load is part of the check. Or every write of
//! the register that reaches the comparison is a `loadk` of a text with the
//! same name ([`texts`]): a loop's constants are loaded once in front of it,
//! and a check in the loop compares with that register. It is no part of the
//! check then.
//!
//! And nothing reads the name afterwards ([`crate::live`]), the argument is
//! not the name's register nor that of a load between the two, and none of
//! the registers carries a cell.
//!
//! ## What machine code does with one
//!
//! The comparison reads the argument's tag, and neither the name nor the
//! text. It is the bytecode's answer whoever ran the two instructions before
//! it, since nothing wrote the argument between them. [`crate::live`] counts
//! the argument as read there, so a register held on a guess is compared at
//! every way into the body that lies before the comparison.
//!
//! The `callb` and the `loadk` are left out where the whole check is machine
//! code in one block: their registers keep what they held, and nobody reads
//! them. The bytecode is what it was. A body is entered and left at an
//! instruction, never inside one, so the one way out of a check is in front of
//! its first instruction, with nothing written, and the bytecode runs all of
//! it from there. No `steps` lies inside a check: what is counted is what was.
//!
//! ## Whose `type_of`
//!
//! A `callb` names a builtin by its place in cig's catalogue, and the
//! lowering writes one only for a name that no scope of the script has: a
//! script's own `type_of`, a function or a variable, is called by `callf` or
//! `call`. So the catalogue's entry is cig's, and its name is asked here.

use std::collections::BTreeMap;

use cig_native::tagset::TagSet;
use cig_native::value;
use cigscript::cig_bytecode::instr::DecodedInstr;
use cigscript::cig_bytecode::module::{Constant, Function as BcFunction};
use cigscript::cig_bytecode::opcode::Op;
use cigscript::cig_bytecode::Operand;

use crate::flow::Flow;
use crate::live;
use crate::types as typed;

/// The tags of the values `type_of` gives `text` for: cig's own table
/// (`Value::type_name`). A function of a script and a builtin have one
/// name. No tag for a text that is no kind's name.
pub(crate) fn named(text: &str) -> TagSet {
    match text {
        "null" => TagSet::NULL,
        "bool" => TagSet::BOOL,
        "int" => TagSet::INT,
        "float" => TagSet::FLOAT,
        "string" => TagSet::STR,
        "list" => TagSet::LIST,
        "map" => TagSet::MAP,
        "function" => TagSet::FUNC.join(TagSet::BUILTIN),
        "module" => TagSet::MODULE,
        "chain" => TagSet::CHAIN,
        _ => TagSet::NONE,
    }
}

/// The tag of a constant of a function's pool.
pub(crate) fn tag_of_constant(k: &Constant) -> u8 {
    match k {
        Constant::Bool(_) => value::BOOL,
        Constant::Int(_) => value::INT,
        Constant::Float(_) => value::FLOAT,
        Constant::Str(_) => value::STR,
    }
}

/// The argument of `d`, where `d` calls cig's `type_of` with one: after the
/// result in a `callb`'s window, and where its list says in a `callb.l`.
pub(crate) fn asked_of(f: &BcFunction, d: &DecodedInstr) -> Option<Operand> {
    let argument = match d.op {
        Op::CALLB if d.c == 1 => u16::try_from(d.a + 1).ok().map(Operand::Reg)?,
        Op::CALLB_L => match typed::operands(d, f) {
            [only] => *only,
            _ => return None,
        },
        _ => return None,
    };
    let builtin = cigscript::stdlib::builtin_catalogue().get(d.b_u as usize)?;
    (builtin.name == "type_of").then_some(argument)
}

/// One check of a value's type by its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Named {
    /// The `callb` of `type_of`.
    pub(crate) first: u32,
    /// The `loadk` of the text, where one stands between the two and is the
    /// check's own.
    pub(crate) load: Option<u32>,
    /// The comparison: an `eqk`, an `eqj` or a `nej`.
    pub(crate) last: u32,
    /// What `type_of` is asked about.
    pub(crate) of: Operand,
    /// The tags of the values the text names: none for a text that names no
    /// kind of value.
    pub(crate) tags: TagSet,
}

impl Named {
    /// The pcs of the instructions in front of the comparison.
    pub(crate) fn ahead(&self) -> impl Iterator<Item = u32> {
        [Some(self.first), self.load].into_iter().flatten()
    }

    /// Whether a value of the tag `tag` has the name the check compares with.
    pub(crate) fn holds_for(&self, tag: u8) -> bool {
        self.tags.has(tag)
    }

    /// The first and the last of the tags the text names, which follow one
    /// another for every name there is ([`named`]): `None` for a text that
    /// names no kind of value.
    pub(crate) fn run(&self) -> Option<(u8, u8)> {
        let has = |tag: &u8| self.tags.has(*tag);
        let first = (0..value::TAG_COUNT).find(has)?;
        let last = (first..value::TAG_COUNT).take_while(has).last()?;
        Some((first, last))
    }

    /// Whether the comparison `d` jumps where the name is the text's
    /// (`holds`): `None` for an `eqk`, which goes one way.
    pub(crate) fn jumps(&self, d: &DecodedInstr, holds: bool) -> Option<bool> {
        match d.op {
            Op::EQJ => Some(holds),
            Op::NEJ => Some(!holds),
            _ => None,
        }
    }
}

/// The checks of a function.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Names {
    /// Each by the pc of its comparison.
    by_last: BTreeMap<u32, Named>,
    /// The pc of the comparison of each instruction in front of one.
    ahead: BTreeMap<u32, u32>,
}

impl Names {
    pub(crate) fn is_empty(&self) -> bool {
        self.by_last.is_empty()
    }

    /// The check the comparison at `pc` ends.
    pub(crate) fn ended_at(&self, pc: u32) -> Option<&Named> {
        self.by_last.get(&pc)
    }

    /// The check whose `callb` or `loadk` the instruction at `pc` is.
    pub(crate) fn ahead_at(&self, pc: u32) -> Option<&Named> {
        self.by_last.get(self.ahead.get(&pc)?)
    }

    /// The check the instruction at `pc` is part of.
    pub(crate) fn at(&self, pc: u32) -> Option<&Named> {
        self.ended_at(pc).or_else(|| self.ahead_at(pc))
    }

    /// Every check, by the pc of its comparison.
    pub(crate) fn all(&self) -> impl Iterator<Item = &Named> {
        self.by_last.values()
    }
}

/// What a register holds before an instruction, as far as [`texts`] asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Holds {
    /// A text constant with the name of the values of these tags.
    Text(TagSet),
    /// Anything.
    Other,
}

/// What register `r` holds before each instruction of `code` that some way
/// reaches: a text constant where every write of it on every way there is a
/// `loadk` of a text, and all of them name the same kinds of value. A
/// forward pass to a fixed point. The register holds anything where the
/// function is entered and where an error is caught, after any other write,
/// after a call that leaves it undefined, and everywhere in a function with a
/// `finally` or with a cell in that register.
fn texts(
    f: &BcFunction,
    code: &[Option<DecodedInstr>],
    flow: &Flow,
    r: u32,
) -> BTreeMap<u32, Holds> {
    let mut before: BTreeMap<u32, Holds> = BTreeMap::new();
    if flow.goes_on_unseen() || flow.cells.contains(&r) {
        return before;
    }
    let Some(first) = flow.pcs.first() else {
        return before;
    };
    let caught = flow.handler_entries.iter();
    let caught = caught.flat_map(|h| [h.handler_pc, h.finally_pc]);
    let mut work: Vec<u32> = caught.chain([*first]).collect();
    before.extend(work.iter().map(|pc| (*pc, Holds::Other)));
    while let Some(pc) = work.pop() {
        let (Some(d), Some(held)) = (code.get(pc as usize).copied().flatten(), before.get(&pc))
        else {
            continue;
        };
        let writes = typed::writes(&d);
        let written = writes.regs.iter().any(|(w, _)| *w == r)
            || writes.above.is_some_and(|above| r >= above);
        let after = match (written, d.op, f.constants.get(d.b_u as usize)) {
            (false, _, _) => *held,
            (true, Op::LOADK, Some(Constant::Str(text))) if d.a == r => Holds::Text(named(text)),
            (true, _, _) => Holds::Other,
        };
        for to in flow.succs.get(&pc).into_iter().flatten() {
            let joined = match before.get(to) {
                None => after,
                Some(there) if *there == after => continue,
                Some(_) => Holds::Other,
            };
            if before.get(to) != Some(&joined) {
                before.insert(*to, joined);
                work.push(*to);
            }
        }
    }
    before
}

/// The checks of `f`, whose instructions are `code` and whose flow is `flow`
/// (its own checks are not looked at: this fills them in).
pub(crate) fn names(f: &BcFunction, code: &[Option<DecodedInstr>], flow: &Flow) -> Names {
    let mut out = Names::default();
    let mut live = None;
    let mut held_texts: BTreeMap<u32, BTreeMap<u32, Holds>> = BTreeMap::new();
    let at = |pc: u32| code.get(pc as usize).copied().flatten();
    let text = |k: u32| match f.constants.get(k as usize) {
        Some(Constant::Str(text)) => Some(named(text)),
        _ => None,
    };
    let leads = |pc: u32| flow.leaders.binary_search(&pc).is_ok();
    for first in code.iter().flatten() {
        let Some(of) = asked_of(f, first) else {
            continue;
        };
        let name = first.a;
        let Some(second) = at(first.pc + first.width).filter(|d| !leads(d.pc)) else {
            continue;
        };
        // The register an `eqj` or a `nej` compares the name with.
        let with = |d: &DecodedInstr| match (d.op, d.a == name, d.b_u == name) {
            (Op::EQJ | Op::NEJ, true, false) => Some(d.b_u),
            (Op::EQJ | Op::NEJ, false, true) => Some(d.a),
            _ => None,
        };
        // The text, the load of it that is the check's, and the comparison.
        let (tags, loaded, last) = match second.op {
            Op::EQK if second.b_u == name => match text(second.c) {
                Some(tags) => (tags, None, second),
                None => continue,
            },
            Op::LOADK if second.a != name => {
                let third = at(second.pc + second.width).filter(|d| !leads(d.pc));
                let third = third.filter(|d| with(d) == Some(second.a));
                match (text(second.b_u), third) {
                    (Some(tags), Some(third)) => (tags, Some(second), third),
                    _ => continue,
                }
            }
            Op::EQJ | Op::NEJ => {
                let Some(register) = with(&second) else {
                    continue;
                };
                let held = held_texts
                    .entry(register)
                    .or_insert_with(|| texts(f, code, flow, register));
                match held.get(&second.pc) {
                    Some(Holds::Text(tags)) => (*tags, None, second),
                    _ => continue,
                }
            }
            _ => continue,
        };
        // A load that is the check's own is left out with it, so nobody may
        // read what it loads afterwards.
        let text_in = loaded.map(|d| d.a);
        // The argument is still what `type_of` was given where the
        // comparison stands.
        let argument = of.reg();
        if argument.is_some_and(|r| r == name || Some(r) == text_in) {
            continue;
        }
        let writes = match last.op {
            Op::EQK => Some(last.a),
            _ => None,
        };
        let registers = [Some(name), text_in, argument, writes];
        if registers.iter().flatten().any(|r| flow.cells.contains(r)) {
            continue;
        }
        // Nobody reads the name or the text again, whichever way the
        // comparison goes on.
        let live = live.get_or_insert_with(|| live::live(f, flow));
        let ways = flow.succs.get(&last.pc).map_or(&[][..], Vec::as_slice);
        let read_again = |r: u32| writes != Some(r) && ways.iter().any(|to| live.before(*to, r));
        if ways.is_empty() || read_again(name) || text_in.is_some_and(read_again) {
            continue;
        }
        let named = Named {
            first: first.pc,
            load: loaded.map(|d| d.pc),
            last: last.pc,
            of,
            tags,
        };
        for pc in named.ahead() {
            out.ahead.insert(pc, last.pc);
        }
        out.by_last.insert(last.pc, named);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flow;
    use cigscript::cig_bytecode::instr::{decode_table, Instr};
    use cigscript::cig_bytecode::module::{FuncKind, HandlerEntry, Module, SpanBase, RESERVED_U32};
    use cigscript::value::Value;

    fn module(text: &str) -> Module {
        let program = cigscript::syntax::parse(text).map_err(|d| d.message);
        let program = program.expect("it parses");
        let bytes = cigscript::lower::module_bytes(&program, "").expect("it is lowered");
        cigscript::cig_bytecode::parse_module(&bytes).expect("its module reads")
    }

    /// The checks of each function of a script, by the function's name: the
    /// opcode of each one's comparison, how many instructions stand in front
    /// of it, and the tags it asks for.
    fn checks(text: &str) -> BTreeMap<String, Vec<(Op, usize, TagSet)>> {
        let module = module(text);
        let functions = crate::body::functions(&module);
        let mut out = BTreeMap::new();
        for f in functions.iter() {
            let (_, code) = decode_table(&f.instrs).expect("it decodes");
            let flow = flow::flow(f).expect("it flows");
            let found = flow.names.all().map(|named| {
                let last = code[named.last as usize].expect("an instruction");
                (last.op, named.ahead().count(), named.tags)
            });
            out.insert(f.name.clone(), found.collect());
        }
        out
    }

    /// What the name `name` is in every script: a builtin or a module.
    fn of_the_prelude(name: &str) -> Value {
        let all = cigscript::stdlib::prelude();
        let found = all.into_iter().find(|(known, _)| *known == name);
        found.expect("a name of the prelude").1
    }

    /// The table is cig's: a value's name is asked of the value itself, and
    /// its tag is among the tags of that name and of no other.
    #[test]
    fn a_name_has_the_tags_of_the_values_cig_gives_it_for() {
        let names = [
            "null", "bool", "int", "float", "string", "list", "map", "function", "module", "chain",
        ];
        let values = [
            Value::Null,
            Value::bool(true),
            Value::Int(3),
            Value::float(1.5),
            Value::str("int"),
            Value::list(vec![Value::Int(1)]),
            Value::record(cigscript::shape::Entries::new()),
            of_the_prelude("len"),
            of_the_prelude("math"),
        ];
        // A builtin and a module among them: the two tags of `function`.
        let tags: Vec<u8> = values.iter().map(Value::tag).collect();
        assert!(tags.contains(&value::BUILTIN) && tags.contains(&value::MODULE));
        for v in &values {
            for name in names {
                let is = v.type_name() == name;
                assert_eq!(named(name).has(v.tag()), is, "{} as {name}", v.repr());
            }
        }
        // Every tag has one name, and the tags no value above has are the
        // ones the runtime's own table gives the names of: a builtin is a
        // function to `type_of`.
        let mut all = TagSet::NONE;
        for name in names {
            assert!(!named(name).is_empty(), "{name}");
            assert!(named(name).bits() & all.bits() == 0, "{name} shares a tag");
            all = all.join(named(name));
        }
        assert_eq!(all, TagSet::ALL);
        assert_eq!(named("function"), TagSet::FUNC.join(TagSet::BUILTIN));
        // The tags of a name follow one another: a check is one compare.
        for name in names {
            let check = Named {
                first: 0,
                load: None,
                last: 1,
                of: Operand::Reg(0),
                tags: named(name),
            };
            let (first, last) = check.run().expect("a name has a tag");
            let run = (first..=last).filter_map(TagSet::of);
            let run = run.fold(TagSet::NONE, TagSet::join);
            assert_eq!(run, named(name), "{name}");
        }
        assert_eq!(named("module"), TagSet::MODULE);
        assert_eq!(named("chain"), TagSet::CHAIN);
        for none in ["builtin", "str", "Int", "", "number", "int "] {
            assert!(named(none).is_empty(), "{none:?}");
        }
    }

    const SHAPES: &str = "
pull value(x) { snuff type_of(x) == \"int\" }
pull condition(x) {
  if not (type_of(x) == \"float\" or type_of(x) == \"int\") { cough \"no\" }
  snuff x
}
pull unequal(x) {
  if type_of(x) != \"function\" { snuff 0 }
  snuff 1
}
pull turns(xs) {
  roll n = 0
  for x in xs {
    if type_of(x) == \"string\" { n += 1 }
    if type_of(x) == \"nothing\" { n += 1 }
  }
  snuff n
}
pull kept(x) {
  stick t = type_of(x)
  if t == \"int\" { snuff 1 }
  snuff t
}
pull other(x) { snuff str(x) == \"int\" }
pull texts(a, b) { snuff a == \"int\" and type_of(a) == b }
exhale value(1), condition(1), unequal(1), turns([1]), kept(1), other(1), texts(1, 2)
";

    #[test]
    fn a_check_is_found_in_each_shape_it_is_written_in() {
        let found = checks(SHAPES);
        let int = TagSet::INT;
        assert_eq!(found["value"], [(Op::EQK, 1, int)]);
        // Each with its own load of the text in front of the comparison.
        assert_eq!(
            found["condition"],
            [(Op::EQJ, 2, TagSet::FLOAT), (Op::EQJ, 2, int)]
        );
        let function = TagSet::FUNC.join(TagSet::BUILTIN);
        assert_eq!(found["unequal"].len(), 1);
        assert_eq!(
            (found["unequal"][0].1, found["unequal"][0].2),
            (2, function)
        );
        // In a loop the texts are loaded in front of it: the call alone
        // stands in front of the comparison.
        let in_loop: Vec<(usize, TagSet)> = found["turns"].iter().map(|c| (c.1, c.2)).collect();
        assert_eq!(in_loop, [(1, TagSet::STR), (1, TagSet::NONE)]);
        // A name that is read again, another builtin's text, and a text
        // compared with what is no constant: none is a check.
        assert_eq!(found["kept"], []);
        assert_eq!(found["other"], []);
        assert_eq!(found["texts"], []);
    }

    /// A script that has a `type_of` of its own calls that: the lowering
    /// writes no `callb` for a name one of the script's scopes has, so no
    /// instruction of it is a check.
    #[test]
    fn a_type_of_of_the_scripts_own_is_no_check() {
        let own = "
pull type_of(x) { snuff \"int\" }
pull f(x) {
  if type_of(x) == \"int\" { snuff 1 }
  snuff type_of(x) == \"float\"
}
exhale f(1.5)
";
        assert!(checks(own).values().all(Vec::is_empty), "{:?}", checks(own));
        let local = "
pull f(x) {
  stick type_of = pack(v) => \"int\"
  if type_of(x) == \"int\" { snuff 1 }
  snuff type_of(x) == \"float\"
}
exhale f(1.5)
";
        assert!(checks(local).values().all(Vec::is_empty));
        // The same function with cig's has both.
        let cigs = "
pull f(x) {
  if type_of(x) == \"int\" { snuff 1 }
  snuff type_of(x) == \"float\"
}
exhale f(1.5)
";
        assert_eq!(checks(cigs)["f"].len(), 2);
    }

    /// A function of hand-written instructions: two arguments, five
    /// registers, the texts `int` and `float` and the int 7 as constants,
    /// and one operand list that names `listed`.
    fn function(instrs: Vec<Instr>, listed: Operand) -> BcFunction {
        BcFunction {
            name: String::new(),
            kind: FuncKind::Pull,
            reg_count: 5,
            arity: 2,
            requires_burn: false,
            upvalues: Vec::new(),
            constants: vec![
                Constant::Str("int".into()),
                Constant::Str("float".into()),
                Constant::Int(7),
            ],
            children: Vec::new(),
            callees: Vec::new(),
            lists: vec![vec![listed]],
            regions: Vec::new(),
            handlers: Vec::new(),
            instrs,
            span_base: SpanBase::default(),
            lines: Vec::new(),
            region_rows: Vec::new(),
        }
    }

    fn type_of() -> u8 {
        cigscript::stdlib::builtin_index("type_of").expect("a builtin") as u8
    }

    /// The checks of a function: the pc of each one's comparison and its tags.
    fn found(f: &BcFunction) -> Vec<(u32, TagSet)> {
        let flow = flow::flow(f).expect("it flows");
        flow.names.all().map(|n| (n.last, n.tags)).collect()
    }

    /// A register holds a text for a comparison only where every write of it
    /// that reaches the comparison loads one with the same name.
    #[test]
    fn a_register_holds_a_text_where_every_way_loads_the_same_name() {
        // 0 test R1 -> 3; 1 loadk R2, A; 2 jmp -> 4; 3 loadk R2, B;
        // 4 callb.l R3, type_of, [R0]; 5 eqj R3, R2 -> 7; 6 ret R1; 7 ret R0
        let two_ways = |a: u16, b: u16| {
            let instrs = vec![
                Instr::asbx(Op::TEST, 1, 2),
                Instr::abx(Op::LOADK, 2, a),
                Instr::asbx(Op::JMP, 0, 1),
                Instr::abx(Op::LOADK, 2, b),
                Instr::abc(Op::CALLB_L, 3, type_of(), 0),
                Instr::abc(Op::EQJ, 3, 2, 1),
                Instr::abc(Op::RET, 1, 0, 0),
                Instr::abc(Op::RET, 0, 0, 0),
            ];
            function(instrs, Operand::Reg(0))
        };
        assert_eq!(found(&two_ways(0, 0)), [(5, TagSet::INT)]);
        // Two names, or a constant that is no text on one way: no check.
        assert_eq!(found(&two_ways(0, 1)), []);
        assert_eq!(found(&two_ways(0, 2)), []);
    }

    /// A `loadk` where an error is caught comes to whatever stands behind the `try`.
    #[test]
    fn a_register_holds_another_text_where_a_catch_loads_one() {
        // 0 loadk R2, "int"; 1 add R1, R1, R0, which may raise; 2 jmp -> 4;
        // 3 loadk R2, caught; 4 callb.l R3, type_of, [R0]; 5 eqj R3, R2 -> 7;
        // 6 ret R1; 7 ret R0
        let caught = |k: u16| {
            let instrs = vec![
                Instr::abx(Op::LOADK, 2, 0),
                Instr::abc(Op::ADD, 1, 1, 0),
                Instr::asbx(Op::JMP, 0, 1),
                Instr::abx(Op::LOADK, 2, k),
                Instr::abc(Op::CALLB_L, 3, type_of(), 0),
                Instr::abc(Op::EQJ, 3, 2, 1),
                Instr::abc(Op::RET, 1, 0, 0),
                Instr::abc(Op::RET, 0, 0, 0),
            ];
            let mut f = function(instrs, Operand::Reg(0));
            f.handlers = vec![HandlerEntry {
                pc_start: 1,
                pc_end: 2,
                handler_pc: 3,
                catch_reg: 4,
                finally_pc: RESERVED_U32,
            }];
            f
        };
        assert_eq!(found(&caught(0)), [(5, TagSet::INT)]);
        assert_eq!(found(&caught(1)), []);
    }

    /// The name is the check's alone: one that is read after the comparison
    /// has to be made, and one that takes the place of what was asked about
    /// leaves no tag to read.
    #[test]
    fn a_name_that_is_read_again_or_written_over_its_argument_is_no_check() {
        // 0 callb.l R1, type_of, [L]; 1 eqk R2, R1, "int"; 2 ret R
        let with = |listed: u16, returned: u8| {
            let instrs = vec![
                Instr::abc(Op::CALLB_L, 1, type_of(), 0),
                Instr::abc(Op::EQK, 2, 1, 0),
                Instr::abc(Op::RET, returned, 0, 0),
            ];
            function(instrs, Operand::Reg(listed))
        };
        assert_eq!(found(&with(0, 2)), [(1, TagSet::INT)]);
        // `ret R1` reads the name.
        assert_eq!(found(&with(0, 1)), []);
        // `type_of(R1)` into R1.
        assert_eq!(found(&with(1, 2)), []);
        // A constant is asked about as a register is.
        let constant = {
            let mut f = with(0, 2);
            f.lists = vec![vec![Operand::Const(2)]];
            f
        };
        assert_eq!(found(&constant), [(1, TagSet::INT)]);
    }

    /// The comparison reads the tag of what was asked about, which no
    /// instruction of the bytecode reads after the `callb`: it is read again
    /// up to the comparison, and not after it.
    #[test]
    fn what_is_asked_about_is_read_by_the_comparison() {
        // 0 callb.l R3, type_of, [R0]; 1 loadk R2, "int"; 2 eqj R3, R2 -> 4;
        // 3 ret R1; 4 ret R1
        let instrs = vec![
            Instr::abc(Op::CALLB_L, 3, type_of(), 0),
            Instr::abx(Op::LOADK, 2, 0),
            Instr::abc(Op::EQJ, 3, 2, 1),
            Instr::abc(Op::RET, 1, 0, 0),
            Instr::abc(Op::RET, 1, 0, 0),
        ];
        let f = function(instrs, Operand::Reg(0));
        let flow = flow::flow(&f).expect("it flows");
        assert_eq!(found(&f), [(2, TagSet::INT)]);
        let live = live::live(&f, &flow);
        let read_again: Vec<bool> = (0..5).map(|pc| live.before(pc, 0)).collect();
        assert_eq!(read_again, [true, true, true, false, false]);
    }

    /// No guess is taken of what the `callb` or the `loadk` of a check
    /// leaves, whatever a profile's records say of who read it: the
    /// instruction is left out, and a guard of its result with it.
    #[test]
    fn no_guess_is_taken_of_a_name() {
        // 0 callb.l R3, type_of, [R0]; 1 loadk R2, "int"; 2 eqj R3, R2 -> 4;
        // 3 ret R1; 4 ret R1
        let instrs = vec![
            Instr::abc(Op::CALLB_L, 3, type_of(), 0),
            Instr::abx(Op::LOADK, 2, 0),
            Instr::abc(Op::EQJ, 3, 2, 1),
            Instr::abc(Op::RET, 1, 0, 0),
            Instr::abc(Op::RET, 1, 0, 0),
        ];
        let f = function(instrs, Operand::Reg(0));
        let flow = flow::flow(&f).expect("it flows");
        let mut seeds = typed::Seeds::default();
        seeds.after.insert((0, 3), typed::Ty::Int);
        seeds.after.insert((1, 2), typed::Ty::Int);
        let types = typed::infer_with(&f, &flow, &seeds);
        assert!(!types.guessed());
        assert_eq!(types.guarded_on(0, 1), []);
        assert_eq!(types.guarded_on(1, 2), []);
        // The same guesses of a `callb` that is of no check are taken.
        let mut alone = f.clone();
        alone.instrs[2] = Instr::abc(Op::EQJ, 1, 2, 1);
        let flow = flow::flow(&alone).expect("it flows");
        assert_eq!(found(&alone), []);
        let types = typed::infer_with(&alone, &flow, &seeds);
        assert_eq!(types.guarded_on(0, 1), [(3, typed::Ty::Int)]);
    }
}
