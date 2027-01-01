// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2
//! What a `.cigar` file declares, as a profile (decision 0022;
//! otmof-ops/cig-script#339, step C3).
//!
//! A program that a build makes has no runs behind it, so its machine code
//! does not know what a list's element or a record's field is and asks at
//! each use. A `.cigar` file says those types, and cigar's checker knows
//! more of them: `cigarscript::prepare::Prepared::types` holds a row for
//! each expression and each declared name it has a type for, by its place
//! in the text that is compiled.
//!
//! **A declared type is a guess, and it is checked.** The generator has
//! one way to take a type it did not prove: an operand record of a
//! [`Profile`], which says what tags the two operands of an arithmetic,
//! comparison or index instruction had (`cig_codegen`'s `guess`). From
//! such records it compiles a site for those tags behind a compare, and
//! holds a register on a tag once its value was compared where it is made;
//! a value of another tag goes on in the bytecode at that instruction. So
//! this module writes what is declared as those records and nothing else,
//! and the generator learns no new thing. A row that is wrong (mild code
//! that put a text into a `List<Int>` through an `Any`, a checker that
//! erred) costs a compare that fails, never an answer.
//!
//! **From rows to records**, for each function of the module:
//!
//! 1. An instruction's place in the text is its row of the line table
//!    (the last row at or before its pc, against the function's base).
//!    An instruction that makes a value nobody proved (`getindex`,
//!    `getfield`, `getup`, a call, `iternext`) is given a row's tag where
//!    the row's place is exactly its own: an expression's row, the value
//!    of a `stick` or `roll` with a row, and for `iternext` the row of
//!    the variable of the `for` at its place. A parameter's row is of one
//!    of the first registers of the function that starts at the row's
//!    function.
//! 2. The generator's own type pass says what follows for numbers and
//!    booleans (`cig_codegen::types::infer_with`, with those as seeds):
//!    two floats added are a float. A small pass here follows texts, lists
//!    and maps, which that pass does not tell apart, through copies.
//! 3. Each operand site both of whose operands have a tag, at least one
//!    of them from a declaration, gets a record of those two tags.
//!
//! A row that matches nothing is not used, and a place that is not sure is
//! left without a record: a missing record costs speed only. One case is
//! known to match by accident: an instruction made from a piece of an
//! interpolated string counts its place from that string, so it can lie
//! exactly on another expression's row. Its guess is checked like the
//! rest.

use std::collections::{BTreeMap, HashMap};

use cig_codegen::flow::{self, Flow};
use cig_codegen::types::{self, Seeds, Ty, Types};
use cig_native::profile::{Bucket, Function, Profile, Seen, Site};
use cig_native::tagset::{Lists, TagSet};
use cig_native::value;
use cigarscript::prepare::{Tag, TypeRow, What};
use cigscript::cig_bytecode as bc;
use cigscript::cig_bytecode::instr::{decode_table, DecodedInstr};
use cigscript::cig_bytecode::opcode::Op;

/// The tag of a declared type whose values own memory. `None` for a
/// number or a boolean: the type pass follows those ([`scalar`]).
fn owning(tag: Tag) -> Option<u8> {
    match tag {
        Tag::Text => Some(value::STR),
        Tag::List => Some(value::LIST),
        Tag::Map => Some(value::MAP),
        Tag::Int | Tag::Float | Tag::Bool => None,
    }
}

/// The type pass's own type for a declared one, where it has one: it
/// tells numbers and booleans apart and nothing that owns memory.
fn scalar(tag: Tag) -> Option<Ty> {
    match tag {
        Tag::Int => Some(Ty::Int),
        Tag::Float => Some(Ty::Float),
        Tag::Bool => Some(Ty::Bool),
        Tag::Text | Tag::List | Tag::Map => None,
    }
}

/// The rows, by what an instruction is matched with.
#[derive(Default)]
struct Rows {
    /// A value's tag by its place: an expression's, and the value of a
    /// `stick` or `roll`. A place two rows give two tags has none.
    values: HashMap<(usize, usize), Option<Tag>>,
    /// A loop variable's tag, by where its `for` starts.
    loops: HashMap<usize, Option<Tag>>,
    /// A function's parameters' tags, by where the function starts.
    params: HashMap<usize, BTreeMap<usize, Option<Tag>>>,
}

fn put<K: std::hash::Hash + Eq>(into: &mut HashMap<K, Option<Tag>>, key: K, tag: Tag) {
    into.entry(key)
        .and_modify(|seen| {
            if *seen != Some(tag) {
                *seen = None;
            }
        })
        .or_insert(Some(tag));
}

impl Rows {
    fn of(rows: &[TypeRow]) -> Rows {
        let mut by = Rows::default();
        for row in rows {
            match row.what {
                What::Expr => put(&mut by.values, (row.start, row.end), row.tag),
                What::Stick { value, .. } | What::Roll { value, .. } => {
                    put(&mut by.values, value, row.tag);
                }
                What::Loop { at } => put(&mut by.loops, at, row.tag),
                What::Param { function, index } => {
                    by.params
                        .entry(function)
                        .or_default()
                        .entry(index)
                        .and_modify(|seen| {
                            if *seen != Some(row.tag) {
                                *seen = None;
                            }
                        })
                        .or_insert(Some(row.tag));
                }
            }
        }
        by
    }
}

/// A module's functions in the order the VM numbers them, which is the
/// order a profile names them in: the top level, then each function's
/// children after it.
fn in_order(module: &bc::Module) -> Vec<&bc::Function> {
    fn push<'a>(f: &'a bc::Function, out: &mut Vec<&'a bc::Function>) {
        out.push(f);
        for child in &f.children {
            push(child, out);
        }
    }
    let mut out = Vec::new();
    push(&module.main, &mut out);
    out
}

/// Where the instruction at `pc` came from in the text: the last row of
/// the line table at or before it, against the function's base.
fn place_of(f: &bc::Function, pc: u32) -> Option<(usize, usize)> {
    let at = f.lines.partition_point(|row| row.pc <= pc);
    let row = f.lines.get(at.checked_sub(1)?)?;
    let start = (f.span_base.byte_offset as usize).checked_add(row.span_off as usize)?;
    Some((start, start.checked_add(row.span_len as usize)?))
}

/// The register an instruction leaves a value in that nobody proved,
/// with the tag a row gives that value; `None` for every other
/// instruction and where no row is exactly its place.
fn made(f: &bc::Function, d: &DecodedInstr, rows: &Rows) -> Option<(u32, Tag)> {
    let place = place_of(f, d.pc)?;
    match d.op {
        Op::GETINDEX | Op::GETFIELD | Op::GETUP => {
            Some((d.a, rows.values.get(&place).copied().flatten()?))
        }
        Op::CALL | Op::CALLF | Op::CALLM | Op::CALLM_L => {
            let (to, _) = *types::writes(d).regs.first()?;
            Some((to, rows.values.get(&place).copied().flatten()?))
        }
        // The item of a `for` over a value is `R(A + 3)`, and the
        // instruction is at the `for`.
        Op::ITERNEXT => Some((
            d.a.checked_add(3)?,
            rows.loops.get(&place.0).copied().flatten()?,
        )),
        _ => None,
    }
}

/// What a register holds that owns memory, as far as the rows say, in the
/// small pass of [`owned`]: something unknown, or a value of one tag.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Held {
    Unknown,
    Is(u8),
}

impl Held {
    /// What is so on both of two ways that meet.
    fn join(self, other: Held) -> Held {
        if self == other {
            self
        } else {
            Held::Unknown
        }
    }
}

/// For texts, lists and maps: what each register holds before each
/// instruction, from the rows alone. A value is known where an
/// instruction made it with a row ([`made`]) or the call left it in a
/// parameter with one, and it is followed through `mov`; any other write
/// makes the register unknown, and two ways that meet with two answers
/// are unknown. An instruction that writes on one of its ways only (a
/// loop's head) is taken to write on both: the register is then said to
/// hold the item after the loop too, which is a guess like the others.
fn owned(
    f: &bc::Function,
    flow: &Flow,
    code: &[Option<DecodedInstr>],
    entry: &BTreeMap<u32, Tag>,
    makes: &BTreeMap<u32, (u32, Tag)>,
) -> BTreeMap<u32, Vec<Held>> {
    let regs = f.reg_count as usize;
    let mut before: BTreeMap<u32, Vec<Held>> = BTreeMap::new();
    let mut first = vec![Held::Unknown; regs];
    for (r, tag) in entry {
        if let (Some(slot), Some(tag)) = (first.get_mut(*r as usize), owning(*tag)) {
            *slot = Held::Is(tag);
        }
    }
    let Some(start) = flow.pcs.first().copied() else {
        return before;
    };
    before.insert(start, first);
    let mut work = vec![start];
    while let Some(pc) = work.pop() {
        let Some(d) = code.get(pc as usize).copied().flatten() else {
            continue;
        };
        let mut after = before[&pc].clone();
        let writes = types::writes(&d);
        for (r, _) in &writes.regs {
            let now = match d.op {
                Op::MOV => after.get(d.b_u as usize).copied().unwrap_or(Held::Unknown),
                _ => Held::Unknown,
            };
            if let Some(slot) = after.get_mut(*r as usize) {
                *slot = now;
            }
        }
        if let Some(from) = writes.above {
            for slot in after.iter_mut().skip(from as usize) {
                *slot = Held::Unknown;
            }
        }
        if let Some((r, tag)) = makes.get(&pc) {
            if let Some(slot) = after.get_mut(*r as usize) {
                *slot = owning(*tag).map_or(Held::Unknown, Held::Is);
            }
        }
        for next in flow.succs.get(&pc).into_iter().flatten() {
            let joined: Vec<Held> = match before.get(next) {
                Some(old) => old.iter().zip(&after).map(|(a, b)| a.join(*b)).collect(),
                None => after.clone(),
            };
            if before.get(next) != Some(&joined) {
                before.insert(*next, joined);
                work.push(*next);
            }
        }
    }
    before
}

/// The registers an operand record's two sets are of at `d`, as the
/// generator reads a record: the left's and the right's. `None` for a
/// side that is a constant or that the instruction does not have.
fn operand_registers(d: &DecodedInstr) -> Option<(u32, Option<u32>)> {
    match d.op {
        Op::ADD
        | Op::SUB
        | Op::MUL
        | Op::DIV
        | Op::MOD
        | Op::POW
        | Op::EQ
        | Op::LT
        | Op::LE
        | Op::GETINDEX => Some((d.b_u, Some(d.c))),
        Op::ADDK
        | Op::SUBK
        | Op::MULK
        | Op::DIVK
        | Op::MODK
        | Op::POWK
        | Op::EQK
        | Op::LTK
        | Op::LEK
        | Op::NEG => Some((d.b_u, None)),
        Op::EQJ | Op::NEJ | Op::LTJ | Op::LEJ | Op::SETINDEX => Some((d.a, Some(d.b_u))),
        _ => None,
    }
}

/// The tag of a type the type pass holds a register on.
fn tag_of_ty(ty: Ty) -> Option<u8> {
    match ty {
        Ty::Null => Some(value::NULL),
        Ty::Bool => Some(value::BOOL),
        Ty::Int => Some(value::INT),
        Ty::Float => Some(value::FLOAT),
        Ty::Any | Ty::None => None,
    }
}

/// One function's operand records from the rows; none where the function
/// does not read, or no declared type reaches an operand site.
fn sites_of(f: &bc::Function, rows: &Rows) -> Vec<Site> {
    let Ok((_, code)) = decode_table(&f.instrs) else {
        return Vec::new();
    };
    let Ok(flow) = flow::flow(f) else {
        return Vec::new();
    };
    // What the rows say of the frame at pc 0 and of what instructions make.
    let mut entry: BTreeMap<u32, Tag> = BTreeMap::new();
    if let Some(params) = rows.params.get(&(f.span_base.byte_offset as usize)) {
        for (index, tag) in params {
            if let (true, Some(tag)) = (*index < usize::from(f.arity), tag) {
                entry.insert(*index as u32, *tag);
            }
        }
    }
    let makes: BTreeMap<u32, (u32, Tag)> = code
        .iter()
        .flatten()
        .filter_map(|d| made(f, d, rows).map(|m| (d.pc, m)))
        .collect();
    if entry.is_empty() && makes.is_empty() {
        return Vec::new();
    }
    let mut seeds = Seeds::default();
    for (r, tag) in &entry {
        if let Some(ty) = scalar(*tag) {
            seeds.entry.insert(*r, ty);
        }
    }
    for (pc, (r, tag)) in &makes {
        if let Some(ty) = scalar(*tag) {
            seeds.after.insert((*pc, *r), ty);
        }
    }
    let typed: Types = types::infer_with(f, &flow, &seeds);
    let held = owned(f, &flow, &code, &entry, &makes);
    // A register's tag before `pc`, and whether a declaration is where
    // it comes from: a proof of the generator's own needs no record.
    let tag_at = |pc: u32, r: u32| -> Option<(u8, bool)> {
        let r = r as usize;
        if let Some(tag) = typed.before(pc).get(r).copied().and_then(tag_of_ty) {
            let proven = typed.proven_before(pc).get(r).copied().and_then(tag_of_ty);
            return Some((tag, proven != Some(tag)));
        }
        match held.get(&pc)?.get(r)? {
            Held::Is(tag) => Some((*tag, true)),
            _ => None,
        }
    };
    let mut sites = Vec::new();
    for d in code.iter().flatten() {
        let Some((left, right)) = operand_registers(d) else {
            continue;
        };
        let Some((left, left_declared)) = tag_at(d.pc, left) else {
            continue;
        };
        let (right, right_declared) = match (right, d.op) {
            (Some(r), _) => match tag_at(d.pc, r) {
                Some(found) => (TagSet::of(found.0), found.1),
                None => continue,
            },
            // A negation has no right side.
            (None, Op::NEG) => (Some(TagSet::NONE), false),
            // The right side is a constant: its own tag.
            (None, _) => (tag_of_ty(typed.konst(d.c)).and_then(TagSet::of), false),
        };
        let (Some(left), Some(right)) = (TagSet::of(left), right) else {
            continue;
        };
        if left_declared || right_declared {
            sites.push(Site {
                pc: d.pc,
                seen: Seen::Operands {
                    left,
                    right,
                    // What is declared says nothing of how a list lies.
                    lists: Lists::NONE,
                },
            });
        }
    }
    sites
}

/// What the rows say, as a profile of `module` (a module's bytes): an
/// operand record at each site a declared type reaches. `None` where the
/// module does not read or no guess comes of the rows: there is then
/// nothing to compile with and nothing to keep.
///
/// The profile was measured by no run: its quantum, window and warm
/// count are zero, every function in it is only reached, and it holds no
/// loop, no mark and no record of a field or a call.
pub fn profile(rows: &[TypeRow], module: &[u8]) -> Option<Profile> {
    if rows.is_empty() {
        return None;
    }
    let hash = bc::module_hash(module)?;
    let parsed = bc::parse_module(module).ok()?;
    let rows = Rows::of(rows);
    let mut profile = Profile::new(hash, 0, 0, 0);
    for (f, index) in in_order(&parsed).into_iter().zip(0u32..) {
        let sites = sites_of(f, &rows);
        if !sites.is_empty() {
            let mut function = Function::new(index, Bucket::Reached);
            function.sites = sites;
            profile.functions.push(function);
        }
    }
    (!profile.functions.is_empty()).then_some(profile)
}

/// Rows that all lie: each row's type turned into another one, a number
/// into the other number, a boolean into an int, and what owns memory
/// into something else that does. The compiler's own tests build from
/// these to show that a declared type that lies changes no answer.
pub fn lying(rows: &[TypeRow]) -> Vec<TypeRow> {
    rows.iter()
        .map(|row| TypeRow {
            tag: match row.tag {
                Tag::Int => Tag::Float,
                Tag::Float | Tag::Bool => Tag::Int,
                Tag::Text => Tag::List,
                Tag::List => Tag::Map,
                Tag::Map => Tag::List,
            },
            ..*row
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use cigarscript::prepare::{prepare, Prepared, Render};

    /// A `.cigar` file as the build prepares it, and the module it lowers
    /// to.
    fn built(text: &str) -> (Prepared, Vec<u8>) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.cigar");
        std::fs::write(&path, text).unwrap();
        let render = Render {
            json: false,
            plain: true,
            color: false,
        };
        let p = prepare(&path, "t.cigar", text, None, render).expect("the file checks");
        let program = cigscript::syntax::parse(&p.source).expect("what it lowers to parses");
        let lowered =
            cigscript::lower::lowered_with_cir(&program, "", cigscript::lower::DEFAULT_LEVEL)
                .unwrap_or_else(|stop| panic!("it is not lowered: {}", stop.what));
        (p, lowered.bytes)
    }

    /// A declared profile is not a run's. Where its records reach no
    /// function that is compiled, the section is the one no profile gives,
    /// byte for byte. Read as a run's profile, the same records change the
    /// code of functions they say nothing of: a run's profile has a record
    /// wherever a run came, and the generator reads things from one that
    /// is missing (a call in a function's straight code is written in
    /// place, a field with no record met one shape).
    #[test]
    fn a_declared_profile_says_nothing_where_it_has_no_record() {
        use cig_codegen::{script_section, script_section_declared, script_section_from};
        let text = "strength medium\n\
            \n\
            pull helper(t) { snuff t + 1 }\n\
            pull walk(ps) {\n\
            \x20 roll t = 0\n\
            \x20 for p in ps {\n\
            \x20   t = t + p.n\n\
            \x20 }\n\
            \x20 snuff helper(t)\n\
            }\n\
            stick xs: List<Int> = [4, 5]\n\
            exhale xs[0] + 1\n\
            exhale walk([{n: 1}, {n: 2}])\n";
        let (p, module) = built(text);
        let profile = profile(&p.types, &module).expect("the top level has a guess");
        // Every record is the top level's, which has no loop and no body.
        assert!(
            profile.functions.iter().all(|f| f.index == 0),
            "{profile:?}"
        );
        let program = cigscript::syntax::parse(&p.source).unwrap();
        let lowered =
            cigscript::lower::lowered_with_cir(&program, "", cigscript::lower::DEFAULT_LEVEL)
                .unwrap_or_else(|stop| panic!("it is not lowered: {}", stop.what));
        assert_eq!(lowered.bytes, module);
        let arch = if cfg!(target_arch = "aarch64") {
            cig_native::Arch::Aarch64
        } else {
            cig_native::Arch::X86_64
        };
        let to = || cig_codegen::For {
            arch,
            by: cig_codegen::BackEnd::auto(arch),
        };
        let (rule, mode) = (cig_native::Rule::Loops, cig_codegen::Mode::SHIPS);
        let code = |made: cig_codegen::ScriptSection| {
            let bodies: Vec<u32> = made.section.bodies.iter().map(|b| b.func).collect();
            (
                made.section.to_bytes().expect("a section has bytes"),
                bodies,
            )
        };
        let none = code(script_section(&lowered, to(), rule, mode).unwrap());
        let declared =
            code(script_section_declared(&lowered, to(), rule, mode, Some(&profile)).unwrap());
        let as_a_runs =
            code(script_section_from(&lowered, to(), rule, mode, Some(&profile)).unwrap());
        assert!(
            !none.1.contains(&0),
            "the top level has no body: {:?}",
            none.1
        );
        assert_eq!(declared.1, none.1, "the same functions have a body");
        assert!(declared.0 == none.0, "and the same code");
        assert!(
            as_a_runs.0 != none.0,
            "read as a run's, the profile changes code it has no record of: bodies {:?} and {:?}",
            as_a_runs.1,
            none.1
        );
    }

    /// The records of the function named `name`: each site's instruction
    /// with the one tag of its left and of its right set (`None` for a set
    /// that is empty).
    fn records(profile: &Profile, module: &[u8], name: &str) -> Vec<(Op, u8, Option<u8>)> {
        let parsed = bc::parse_module(module).unwrap();
        let functions = in_order(&parsed);
        let index = functions
            .iter()
            .position(|f| f.name == name)
            .unwrap_or_else(|| panic!("no function `{name}`"));
        let (_, code) = decode_table(&functions[index].instrs).unwrap();
        let one = |set: TagSet| (0..value::TAG_COUNT).find(|t| set.has(*t));
        profile
            .functions
            .iter()
            .filter(|f| f.index == index as u32)
            .flat_map(|f| &f.sites)
            .map(|site| {
                let Seen::Operands { left, right, .. } = &site.seen else {
                    panic!("a record that is not of operands: {site:?}");
                };
                assert!(left.len() == 1 && right.len() <= 1, "{site:?}");
                let d = code[site.pc as usize].expect("a record at an instruction");
                (d.op, one(*left).unwrap(), one(*right))
            })
            .collect()
    }

    const TOTAL: &str = "strength medium\n\
        \n\
        pull total(xs: List<Float>, k: Float) -> Float {\n\
        \x20 roll sum: Float = 0.0\n\
        \x20 roll i = 0\n\
        \x20 while i < xs.len() {\n\
        \x20   sum = sum + xs[i] * k\n\
        \x20   i = i + 1\n\
        \x20 }\n\
        \x20 snuff sum\n\
        }\n\
        exhale total([1.5, 2.5], 2.0)\n";

    /// A loop over a typed list: the element read is of a list by an int,
    /// and what is computed from the element is of floats.
    #[test]
    fn a_typed_loop_gets_records_of_what_is_declared() {
        let (p, module) = built(TOTAL);
        let profile = profile(&p.types, &module).expect("a guess comes of it");
        assert_eq!(profile.module, bc::module_hash(&module).unwrap());
        let seen = records(&profile, &module, "total");
        assert!(
            seen.contains(&(Op::GETINDEX, value::LIST, Some(value::INT))),
            "{seen:?}"
        );
        assert!(
            seen.contains(&(Op::MUL, value::FLOAT, Some(value::FLOAT))),
            "{seen:?}"
        );
        assert!(
            seen.contains(&(Op::ADD, value::FLOAT, Some(value::FLOAT))),
            "{seen:?}"
        );
        // It is a profile as any other: it has bytes, and they read back.
        let bytes = profile.to_bytes().expect("it has bytes");
        assert_eq!(Profile::from_bytes(&bytes).unwrap(), profile);
        // The same rows and module give the same profile.
        assert_eq!(super::profile(&p.types, &module), Some(profile));
    }

    /// A body made from what runs met leaves with anything else (decision 0047). What a file
    /// declares says nothing of a run: that body has code for whatever comes.
    #[test]
    fn a_body_made_from_what_is_declared_is_not_lean() {
        use cig_codegen::{script_section_declared, script_section_from};
        let (p, module) = built(TOTAL);
        let profile = profile(&p.types, &module).expect("a guess comes of it");
        let program = cigscript::syntax::parse(&p.source).unwrap();
        let level = cigscript::lower::DEFAULT_LEVEL;
        let lowered = cigscript::lower::lowered_with_cir(&program, "", level)
            .unwrap_or_else(|stop| panic!("it is not lowered: {}", stop.what));
        let (rule, mode) = (cig_native::Rule::Every, cig_codegen::Mode::SHIPS);
        for arch in [cig_native::Arch::X86_64, cig_native::Arch::Aarch64] {
            let lean_at = |made: cig_codegen::ScriptSection| {
                let compiled = made.bodies.iter().filter(|o| o.compiled);
                let lean = compiled.map(|o| o.lean.len()).collect::<Vec<usize>>();
                assert!(!lean.is_empty(), "no body: {:?}", made.bodies);
                lean.iter().sum::<usize>()
            };
            let declared = script_section_declared(&lowered, arch, rule, mode, Some(&profile));
            assert_eq!(lean_at(declared.unwrap()), 0, "{arch:?}");
            let as_a_runs = script_section_from(&lowered, arch, rule, mode, Some(&profile));
            assert!(lean_at(as_a_runs.unwrap()) > 0, "{arch:?}: the control");
        }
    }

    /// A loop's variable and a field of a record.
    #[test]
    fn a_loops_variable_and_a_field_are_declared_too() {
        let (p, module) = built(
            "strength medium\n\
             \n\
             record P { x: Float, n: Int }\n\
             pull sum(ps: List<P>, ws: List<Float>) -> Float {\n\
             \x20 roll t: Float = 0.0\n\
             \x20 for w in ws {\n\
             \x20   t = t + w\n\
             \x20 }\n\
             \x20 for p in ps {\n\
             \x20   t = t + p.x * 2.0\n\
             \x20 }\n\
             \x20 snuff t\n\
             }\n\
             exhale sum([P { x: 1.5, n: 2 }], [0.5])\n",
        );
        let profile = profile(&p.types, &module).expect("a guess comes of it");
        let seen = records(&profile, &module, "sum");
        assert!(
            seen.contains(&(Op::ADD, value::FLOAT, Some(value::FLOAT))),
            "{seen:?}"
        );
        assert!(
            seen.contains(&(Op::MULK, value::FLOAT, Some(value::FLOAT))),
            "{seen:?}"
        );
    }

    /// Texts and maps: two texts compared, and a map read by a text.
    #[test]
    fn texts_and_maps_are_declared_too() {
        let (p, module) = built(
            "strength medium\n\
             \n\
             pull same(a: Text, b: Text) -> Bool {\n\
             \x20 snuff a == b\n\
             }\n\
             pull count(m: Map<Int>, key: Text) -> Int {\n\
             \x20 snuff m[key] + 1\n\
             }\n\
             exhale same(\"a\", \"b\"), count({\"a\": 1}, \"a\")\n",
        );
        let profile = profile(&p.types, &module).expect("a guess comes of it");
        let seen = records(&profile, &module, "same");
        assert_eq!(seen, [(Op::EQ, value::STR, Some(value::STR))]);
        let seen = records(&profile, &module, "count");
        assert!(
            seen.contains(&(Op::GETINDEX, value::MAP, Some(value::STR))),
            "{seen:?}"
        );
        assert!(
            seen.contains(&(Op::ADDK, value::INT, Some(value::INT))),
            "{seen:?}"
        );
    }

    /// Rows that lie give records that lie, at the same sites.
    #[test]
    fn rows_that_lie_give_records_that_lie() {
        let (p, module) = built(TOTAL);
        let lies = profile(&lying(&p.types), &module).expect("a guess comes of it");
        let seen = records(&lies, &module, "total");
        // The list is said to be a map. The index is an int all the same:
        // the generator proves that of `i` itself, and a proof stands over
        // what is declared.
        assert!(
            seen.contains(&(Op::GETINDEX, value::MAP, Some(value::INT))),
            "{seen:?}"
        );
        // The element and `k`, both floats, are said to be ints.
        assert!(
            seen.contains(&(Op::MUL, value::INT, Some(value::INT))),
            "{seen:?}"
        );
        assert!(
            !seen.iter().any(|s| s.1 == value::LIST),
            "nothing is said to be what it is declared as: {seen:?}"
        );
    }

    /// A row is used where its place is exactly an instruction's: every
    /// row moved by one character matches nothing.
    #[test]
    fn rows_one_character_off_give_no_guess() {
        let (p, module) = built(TOTAL);
        let off: Vec<TypeRow> = p
            .types
            .iter()
            .map(|row| TypeRow {
                start: row.start + 1,
                end: row.end + 1,
                what: match row.what {
                    What::Expr => What::Expr,
                    What::Param { function, index } => What::Param {
                        function: function + 1,
                        index,
                    },
                    What::Stick { at, value } => What::Stick {
                        at: at + 1,
                        value: (value.0 + 1, value.1 + 1),
                    },
                    What::Roll { at, value } => What::Roll {
                        at: at + 1,
                        value: (value.0 + 1, value.1 + 1),
                    },
                    What::Loop { at } => What::Loop { at: at + 1 },
                },
                tag: row.tag,
            })
            .collect();
        assert_eq!(profile(&off, &module), None);
        // And each kind of row alone carries something: without the
        // parameters' rows the element read has no record.
        let no_params: Vec<TypeRow> = p
            .types
            .iter()
            .filter(|r| !matches!(r.what, What::Param { .. }))
            .copied()
            .collect();
        // The product has none either, since `k` is a parameter. What is
        // left is the loop's test, from the row of `xs.len()`, and the sum:
        // it begins as a float, and stays one whatever is added to it.
        let without = profile(&no_params, &module).expect("the call still has its row");
        let seen = records(&without, &module, "total");
        let sum = (Op::ADD, value::FLOAT, Some(value::FLOAT));
        assert_eq!(seen, [(Op::LTJ, value::INT, Some(value::INT)), sum]);
    }

    /// No rows, a module that does not read, and a file with nothing
    /// declared: no profile.
    #[test]
    fn nothing_declared_is_no_profile() {
        let (p, module) = built(TOTAL);
        assert_eq!(profile(&[], &module), None);
        assert_eq!(profile(&p.types, b"not a module"), None);
        let (p, module) = built("strength medium\n\npull id(x) { snuff x }\nexhale id(1)\n");
        assert_eq!(profile(&p.types, &module), None);
    }

    /// A `stick` whose value the lowering wrapped in a check: the name's
    /// row is of that value, and what reads the name is guessed from it.
    #[test]
    fn a_checked_binding_is_declared_by_its_name() {
        let (p, module) = built(
            "strength medium\n\npull load() { snuff \"7\" }\n\npull run() -> Int {\n\x20 stick n: Int = int(load())\n\x20 stick m: Int = load()\n\x20 snuff m * 2 + n\n}\nexhale 1\n",
        );
        // The file checks, and fails when `run` is called: nothing calls it.
        let profile = profile(&p.types, &module).expect("a guess comes of it");
        let seen = records(&profile, &module, "run");
        assert!(
            seen.contains(&(Op::MULK, value::INT, Some(value::INT))),
            "{seen:?}"
        );
    }
}
