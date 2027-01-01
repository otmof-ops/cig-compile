// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2
//! No build is less careful than the last (decision 0010, section 5).
//!
//! A kept profile only grows: a site's sets join by OR, a count of
//! leaves by maximum, the closed points by union, and `lost` by
//! maximum. The code generator reads it as a function, so what it makes
//! of a profile that says more must be at least as careful as what it
//! made of one that says less. This test holds that over random
//! profiles that grow, for the suite's own scripts (`tests/corpus`, and
//! `$CIGSCRIPT_SRC/examples` where the variable is set) and for the
//! differential suite's generated programs:
//!
//! - a function with no body gets none;
//! - no value of a register is held on a guess that was not held, no
//!   instruction reads a register typed by a guess, or by what rests on
//!   one, that did not, and no operand guess is new, **but where a value
//!   held before is held no longer** (a guess left while it was held, or
//!   its site's set got wider). What had taken its type from that value
//!   takes it from its own record then: a value written while it was held
//!   is held itself, an instruction that read it rests on the next guess
//!   below, or tests the operand it took as known. Never in a closed
//!   region;
//! - a region with no guess, and a region that is the interpreter's,
//!   stays one;
//! - nothing in a region that is the interpreter's is machine code or
//!   a resume point, and nothing held is across a `left` or in a closed
//!   region. (A `nop` is no machine code: the one after an instruction
//!   that has some is counted with it.)
//!
//! What is laid out is read with `cig_codegen::built_from`, which
//! decides what `bodies_from` decides and makes no code.
//!
//! **What the property does not hold, counted here and not asserted:**
//! the pcs that are machine code. The plan is asked again of what the
//! marks left, and where it made a body smaller it may find that
//! another one pays (an outer loop around a region that is now the
//! interpreter's). The last lines of the test's output say how often,
//! and what the marks cost that new machine code: the guesses and held
//! values it would have had from the same records with no mark.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use cig_codegen::{bodies_from, built_from, Built, HeldValue, Mode};
use cig_native::profile::{Bucket, Function, Left, Profile, Seen, Site};
use cig_native::tagset::{Lists, TagSet};
use cig_native::{value, Arch, Rule};
use cigscript::cig_bytecode as bc;

#[allow(dead_code)]
#[path = "differential/gen.rs"]
mod gen;

/// The fewest pairs of a profile and one grown from it the property is
/// held over.
const PAIRS: usize = 2_000;

/// A module of more instruction words than this is large: the property
/// is held over fewer profiles of it.
const LARGE: usize = 4_000;

/// A module's own seed: FNV-1a of its name. Its place in the list would
/// give it other profiles whenever a script joined the corpus or
/// `$CIGSCRIPT_SRC` was set, and a pair that fails would come and go.
fn named(name: &str) -> u64 {
    name.bytes().fold(0xCBF2_9CE4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01B3)
    })
}

/// xorshift64*: the same numbers everywhere.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }

    fn pick<T: Copy>(&mut self, of: &[T]) -> Option<T> {
        match of.is_empty() {
            true => None,
            false => Some(of[self.below(of.len())]),
        }
    }
}

/// A script as `cig run` lowers it, or `None` for one that does not
/// parse, check or lower: the corpus holds scripts that are refused.
fn module_of(source: &str) -> Option<bc::Module> {
    let program = cigscript::syntax::parse(source).ok()?;
    if !cigscript::check::check(&program, &[]).errors.is_empty() {
        return None;
    }
    let bytes = cigscript::lower::module_bytes(&program, "").ok()?;
    bc::parse_module(&bytes).ok()
}

/// Every `.cig` file under `dir`, in the order of their paths.
fn scripts_under(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            scripts_under(&path, out);
        } else if path.extension().is_some_and(|e| e == "cig") {
            out.push(path);
        }
    }
}

/// A module's functions in the order a profile's records name them.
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

/// The instructions that leave an operands record, each with whether
/// it reads a list by an index and whether it has a right operand.
fn operand_sites(f: &bc::Function) -> Vec<(u32, bool, bool)> {
    let Ok((_, code)) = bc::instr::decode_table(&f.instrs) else {
        return Vec::new();
    };
    code.iter()
        .flatten()
        .filter_map(|d| {
            use bc::Op;
            match d.op {
                Op::GETINDEX | Op::SETINDEX => Some((d.pc, true, true)),
                Op::NEG => Some((d.pc, false, false)),
                Op::ADD
                | Op::SUB
                | Op::MUL
                | Op::DIV
                | Op::MOD
                | Op::POW
                | Op::EQ
                | Op::LT
                | Op::LE
                | Op::ADDK
                | Op::SUBK
                | Op::MULK
                | Op::DIVK
                | Op::MODK
                | Op::POWK
                | Op::EQK
                | Op::LTK
                | Op::LEK
                | Op::EQJ
                | Op::NEJ
                | Op::LTJ
                | Op::LEJ => Some((d.pc, false, true)),
                _ => None,
            }
        })
        .collect()
}

/// Every pc that starts an instruction of `f`.
fn starts(f: &bc::Function) -> Vec<u32> {
    bc::instr::decode_table(&f.instrs)
        .map(|(_, code)| code.iter().flatten().map(|d| d.pc).collect())
        .unwrap_or_default()
}

/// The pcs of `f` that hold a `nop`.
fn nops_of(f: &bc::Function) -> BTreeSet<u32> {
    let code = bc::instr::decode_table(&f.instrs).map(|(_, code)| code);
    let code = code.unwrap_or_default();
    let nops = code.iter().flatten().filter(|d| d.op == bc::Op::NOP);
    nops.map(|d| d.pc).collect()
}

const TAGS: [u8; 6] = [
    value::INT,
    value::FLOAT,
    value::BOOL,
    value::NULL,
    value::STR,
    value::LIST,
];

/// One tag, a number four times in five.
fn a_tag(rng: &mut Rng) -> TagSet {
    let tag = match rng.below(10) {
        0..=4 => value::INT,
        5..=7 => value::FLOAT,
        _ => TAGS[rng.below(TAGS.len())],
    };
    TagSet::of(tag).expect("a tag")
}

/// How the lists of a site lay that saw these on its left: one way as a rule, or two, or nothing is
/// said.
fn how_they_lay(rng: &mut Rng, left: TagSet) -> Lists {
    let all = [Lists::VALUES, Lists::INTS, Lists::FLOATS, Lists::BOOLS];
    let mut lists = Lists::NONE;
    let n = match left.has(value::LIST) {
        true => [0, 1, 1, 1, 2][rng.below(5)],
        false => 0,
    };
    for _ in 0..n {
        lists = lists.join(all[rng.below(all.len())]);
    }
    lists
}

/// A random profile of `module` with no mark: most operand sites have
/// a record, most of one tag a side.
fn recorded(module: &bc::Module, rng: &mut Rng) -> Profile {
    let mut profile = Profile::new([0; 32], 0, 0, 0);
    for (index, f) in (0u32..).zip(in_order(module)) {
        let mut record = Function::new(index, Bucket::Reached);
        for (pc, index_site, two) in operand_sites(f) {
            if rng.chance(25) {
                continue;
            }
            let mut left = match index_site && rng.chance(85) {
                true => TagSet::LIST,
                false => a_tag(rng),
            };
            let mut right = match (two, index_site && rng.chance(85)) {
                (false, _) => TagSet::NONE,
                (true, true) => TagSet::INT,
                (true, false) => a_tag(rng),
            };
            if rng.chance(8) {
                left = left.join(a_tag(rng));
            }
            if two && rng.chance(8) {
                right = right.join(a_tag(rng));
            }
            let lists = how_they_lay(rng, left);
            record.sites.push(Site {
                pc,
                seen: Seen::Operands { left, right, lists },
            });
        }
        profile.functions.push(record);
    }
    profile
}

/// `profile` grown as a kept profile grows: a closed point more, a
/// `left` more, a lost build more, or a tag more in a site's set. The
/// closed points are mostly ways in a build has (`ways`), and the
/// `left` mostly at the sites; some are anywhere, a pc that starts no
/// instruction among them.
fn grown(profile: &Profile, module: &bc::Module, ways: &[Vec<u32>], rng: &mut Rng) -> Profile {
    let mut more = profile.clone();
    let functions = in_order(module);
    for _ in 0..1 + rng.below(3) {
        let at = rng.below(more.functions.len());
        let record = &mut more.functions[at];
        let Some(f) = functions.get(record.index as usize) else {
            continue;
        };
        let pcs = starts(f);
        let anywhere = |rng: &mut Rng| match rng.chance(5) {
            true => rng.below(f.instrs.len() + 3) as u32,
            false => rng.pick(&pcs).unwrap_or(0),
        };
        match rng.below(10) {
            0..=3 => {
                let ways = ways
                    .get(record.index as usize)
                    .map_or(&[][..], Vec::as_slice);
                let pc = match rng.chance(70) {
                    true => rng.pick(ways).unwrap_or_else(|| anywhere(rng)),
                    false => anywhere(rng),
                };
                if !record.closed.contains(&pc) {
                    record.closed.push(pc);
                }
            }
            4..=6 => {
                let sites: Vec<u32> = record.sites.iter().map(|s| s.pc).collect();
                let pc = match rng.chance(70) {
                    true => rng.pick(&sites).unwrap_or_else(|| anywhere(rng)),
                    false => anywhere(rng),
                };
                match record.left.iter_mut().find(|left| left.pc == pc) {
                    Some(left) => left.count = left.count.saturating_add(1),
                    None => record.left.push(Left { pc, count: 1 }),
                }
            }
            7 => record.lost = (record.lost + 1).min(3),
            _ => {
                let count = record.sites.len();
                if let Some(site) = record.sites.get_mut(rng.below(count)) {
                    if let Seen::Operands { left, right, lists } = &mut site.seen {
                        match right.is_empty() || rng.chance(50) {
                            true => *left = left.join(a_tag(rng)),
                            false => *right = right.join(a_tag(rng)),
                        }
                        *lists = lists.join(how_they_lay(rng, *left));
                    }
                }
            }
        }
    }
    more
}

fn set(pcs: &[u32]) -> BTreeSet<u32> {
    pcs.iter().copied().collect()
}

/// One value of a register, without the pcs it is held across: the
/// same value under any profile.
fn value_of(held: &HeldValue) -> (u32, bool, &[u32]) {
    (held.reg, held.entry, &held.defs)
}

/// Whether `more`, a function's build from a profile that grew, is as
/// careful as `less`, its build from the profile before: the first
/// thing that is not, in words. `left` is the pcs the grown profile
/// says a guess left at, and `nops` those of the function that hold a
/// `nop`.
fn as_careful(
    less: &Built,
    more: &Built,
    left: &BTreeSet<u32>,
    nops: &BTreeSet<u32>,
) -> Result<(), String> {
    if !less.asked && more.asked {
        return Err("a function that got no body is asked for one".to_string());
    }
    if !more.asked {
        return Ok(());
    }
    let (closed, interp) = (set(&more.closed), set(&more.interp));
    if let Some(pc) = less.closed.iter().find(|pc| !closed.contains(pc)) {
        return Err(format!("pc {pc} was in a closed region and is in none"));
    }
    if let Some(pc) = less.interp.iter().find(|pc| !interp.contains(pc)) {
        return Err(format!("pc {pc} was the interpreter's and is not"));
    }
    // A value held before is held no longer: what took its type from it,
    // straight or through others, takes it from a record of its own now.
    let went = |was: &HeldValue| !more.held.iter().any(|is| value_of(is) == value_of(was));
    let went = less.held.iter().any(went);
    for held in &more.held {
        if !went && !less.held.iter().any(|was| value_of(was) == value_of(held)) {
            return Err(format!(
                "R{} (written at {:?}) is held and was not",
                held.reg, held.defs
            ));
        }
        if let Some(pc) = held.across.iter().find(|pc| left.contains(pc)) {
            return Err(format!(
                "R{} is held across pc {pc}, where a guess left",
                held.reg
            ));
        }
        let within = held.across.iter().chain(&held.defs);
        if let Some(pc) = within.into_iter().find(|pc| closed.contains(pc)) {
            return Err(format!(
                "R{} is held at pc {pc}, in a closed region",
                held.reg
            ));
        }
    }
    let rests = |pc: &&u32| !went && !less.rests.contains(pc);
    if let Some(pc) = more.rests.iter().find(rests) {
        return Err(format!(
            "the instruction at pc {pc} reads a register typed by a guess, and did not"
        ));
    }
    for pc in &more.guessed {
        if closed.contains(pc) {
            return Err(format!("an operand guess at pc {pc}, in a closed region"));
        }
        // New only where the instruction read a register whose type
        // was a guess or rested on one: that guess went, and the
        // operand is tested where it was taken as known.
        if !less.guessed.contains(pc) && !less.rests.contains(pc) {
            return Err(format!("an operand guess at pc {pc} that was not there"));
        }
    }
    let ran = |pc: &&u32| interp.contains(pc) && !nops.contains(pc);
    if let Some(pc) = more.native.iter().find(ran) {
        return Err(format!("pc {pc} is the interpreter's and is machine code"));
    }
    if let Some(pc) = more.resumes.iter().find(|pc| interp.contains(pc)) {
        return Err(format!(
            "pc {pc} is the interpreter's and is a resume point"
        ));
    }
    Ok(())
}

/// What the plan's second answer cost, summed over the pairs.
#[derive(Default)]
struct Cost {
    /// The pairs of builds of one function compared, and those in
    /// which the grown profile's build differs.
    compared: usize,
    changed: usize,
    /// The builds whose machine code has a pc the build before had
    /// not: the plan found another body paid.
    another: usize,
    /// Those pcs, and of them the ones in a closed region.
    new_pcs: usize,
    new_closed: usize,
    /// What the same records give with no mark, that this machine code
    /// is made without: values held across one of the new pcs, and
    /// operand guesses at one.
    held_not_had: usize,
    guesses_not_had: usize,
}

impl Cost {
    fn count(&mut self, less: &Built, more: &Built, unmarked: &Built) {
        self.compared += 1;
        self.changed += usize::from(less != more);
        let was = set(&less.native);
        let new: BTreeSet<u32> = more
            .native
            .iter()
            .copied()
            .filter(|pc| !was.contains(pc))
            .collect();
        if new.is_empty() {
            return;
        }
        self.another += 1;
        self.new_pcs += new.len();
        self.new_closed += new.iter().filter(|pc| more.closed.contains(pc)).count();
        self.held_not_had += unmarked
            .held
            .iter()
            .filter(|held| !more.held.iter().any(|has| value_of(has) == value_of(held)))
            .filter(|held| held.across.iter().any(|pc| new.contains(pc)))
            .count();
        self.guesses_not_had += unmarked
            .guessed
            .iter()
            .filter(|pc| new.contains(pc) && !more.guessed.contains(pc))
            .count();
    }
}

/// The modules the property is held over, each with what it is.
fn modules() -> Vec<(String, bc::Module)> {
    let mut out = Vec::new();
    let mut paths = Vec::new();
    scripts_under(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/corpus"),
        &mut paths,
    );
    if let Some(src) = std::env::var_os("CIGSCRIPT_SRC") {
        scripts_under(&Path::new(&src).join("examples"), &mut paths);
    }
    // Named from their own tree, so that a name (and the seed made of it)
    // is the same wherever the trees lie.
    let roots = [
        Some(PathBuf::from(env!("CARGO_MANIFEST_DIR"))),
        std::env::var_os("CIGSCRIPT_SRC").map(PathBuf::from),
    ];
    for path in paths {
        let Ok(source) = std::fs::read_to_string(&path) else {
            continue;
        };
        let own = roots
            .iter()
            .flatten()
            .find_map(|r| path.strip_prefix(r).ok());
        let name = own.unwrap_or(&path).display().to_string();
        if let Some(module) = module_of(&source) {
            out.push((name.replace('\\', "/"), module));
        }
    }
    for seed in 1..=40u64 {
        if let Some(module) = module_of(&gen::program(seed).join("\n")) {
            out.push((format!("generated program {seed}"), module));
        }
        if let Some(module) = module_of(&gen::typed_program(seed).join("\n")) {
            out.push((format!("generated typed program {seed}"), module));
        }
    }
    out
}

/// A profile with every mark dropped: what the records alone give.
fn unmarked(profile: &Profile) -> Profile {
    let mut bare = profile.clone();
    bare.drop_marks();
    bare
}

/// A profile is data from outside. It may be another program's, or nobody's, and have
/// any record at any instruction. A function gets its body all the same, and what the
/// picture of its frame says still holds together.
#[test]
fn any_record_at_any_instruction_makes_a_body() {
    let any = |module: &bc::Module, rng: &mut Rng| {
        let functions = in_order(module);
        let mut profile = Profile::new([0; 32], 0, 0, 0);
        for (index, f) in (0u32..).zip(&functions) {
            let mut record = Function::new(index, Bucket::Reached);
            for pc in starts(f) {
                let of = a_tag(rng);
                let lists = how_they_lay(rng, of);
                let seen = match rng.below(5) {
                    0 => Seen::Method {
                        receiver: of,
                        lists,
                    },
                    1 => Seen::Field {
                        shapes: vec![vec!["x".to_string()]; 1 + rng.below(2)],
                        more: rng.chance(50),
                    },
                    2 => Seen::Call {
                        callees: vec![rng.below(functions.len() + 1) as u32],
                        more: rng.chance(50),
                    },
                    _ => Seen::Operands {
                        left: of,
                        right: a_tag(rng),
                        lists,
                    },
                };
                record.sites.push(Site { pc, seen });
            }
            profile.functions.push(record);
        }
        profile
    };
    // Every script that isn't long, and a few of them in a build that isn't optimized.
    let of = if cfg!(debug_assertions) { 6 } else { 1 };
    let mut bodies = 0;
    for (name, module) in modules().iter().step_by(of) {
        let functions = in_order(module);
        let words: usize = functions.iter().map(|f| f.instrs.len()).sum();
        if words > LARGE / 8 {
            continue;
        }
        let made = |profile: Option<&Profile>| {
            let mode = Mode::WalkedAudited;
            let made = bodies_from(module, Rule::Every, Arch::X86_64, mode, profile);
            let report = made.expect("the generator").report;
            let said = report.into_iter().map(|o| (o.func, o.compiled, o.why));
            said.collect::<Vec<_>>()
        };
        let plain = made(None);
        let profile = any(module, &mut Rng::new(named(name)));
        assert_eq!(plain, made(Some(&profile)), "{name}");
        bodies += plain.iter().filter(|(_, compiled, _)| *compiled).count();
    }
    assert!(bodies >= 300 / of, "{bodies} bodies");
}

/// The scripts that are there for lists of numbers have some, and machine code knows it. What gets to
/// one function from everywhere makes all such lists ones of values (decision 0057, section 2), and
/// then a script holds nothing of what it's there for. So each has this many instructions that make
/// such a list or expect one, in a build with no record.
#[test]
fn the_scripts_for_lists_of_numbers_have_some() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/corpus/walk");
    for (name, at_least) in [
        ("a-list-of-one-kind", 40),
        ("quotients-in-lists-of-their-own", 18),
        ("quotients-that-come-out-whole", 14),
        ("numbers-that-a-function-holds", 10),
    ] {
        let source = std::fs::read_to_string(folder.join(name).with_extension("cig"));
        let module = module_of(&source.expect("a script")).expect("it compiles");
        let built = built_from(&module, Rule::Loops, Mode::Walked, None);
        let some: usize = built.iter().map(|of| of.flat.len()).sum();
        assert!(some >= at_least, "{name}: {some}");
    }
}

#[test]
fn no_build_is_less_careful_than_the_last() {
    let modules = modules();
    assert!(
        modules.len() >= 60,
        "{} modules lowered: the corpus and the generated programs give more",
        modules.len()
    );
    let (mut pairs, mut cost) = (0usize, Cost::default());
    for (name, module) in &modules {
        let functions = in_order(module);
        // A module of thousands of instructions (the orchestrator's
        // commands) is laid out a few times, and the rest often.
        let words: usize = functions.iter().map(|f| f.instrs.len()).sum();
        let nops: Vec<BTreeSet<u32>> = functions.iter().map(|f| nops_of(f)).collect();
        let (bases, steps) = match words > LARGE {
            true => (1, 2),
            false => (3, 8),
        };
        for base in 0..bases {
            let mut rng = Rng::new(named(name) + base);
            let mut profile = recorded(module, &mut rng);
            let built = |rule: Rule, p: &Profile| built_from(module, rule, Mode::SHIPS, Some(p));
            let mut was = [built(Rule::Loops, &profile), built(Rule::Every, &profile)];
            for step in 0..steps {
                // The ways in a build of the profile so far has: where
                // a run of it could close a point.
                let ways: Vec<Vec<u32>> = was[0]
                    .iter()
                    .zip(&was[1])
                    .map(|(plan, every)| {
                        plan.resumes.iter().chain(&every.resumes).copied().collect()
                    })
                    .collect();
                let more = grown(&profile, module, &ways, &mut rng);
                // What grew is a profile its reader takes.
                more.check().unwrap_or_else(|refused| {
                    panic!("{name}, base {base}, step {step}: the grown profile: {refused}")
                });
                let is = [built(Rule::Loops, &more), built(Rule::Every, &more)];
                // What the same records give with no mark, for what
                // the marks cost the plan's second answer.
                let bare = built(Rule::Loops, &unmarked(&more));
                for (rule, (was, is)) in [Rule::Loops, Rule::Every]
                    .into_iter()
                    .zip(was.iter().zip(&is))
                {
                    assert_eq!(was.len(), functions.len());
                    for ((less, grew), bare) in was.iter().zip(is).zip(&bare) {
                        let left: BTreeSet<u32> = more
                            .functions
                            .iter()
                            .filter(|f| f.index == grew.func)
                            .flat_map(|f| f.left.iter().map(|left| left.pc))
                            .collect();
                        let nops = &nops[grew.func as usize];
                        if let Err(what) = as_careful(less, grew, &left, nops) {
                            panic!(
                                "{name}, base {base}, step {step}, {rule:?}, fn{}: {what}\nfrom {:?}\nto {:?}\nwas {less:?}\nis {grew:?}",
                                grew.func,
                                profile.functions.iter().find(|f| f.index == grew.func),
                                more.functions.iter().find(|f| f.index == grew.func),
                            );
                        }
                        if rule == Rule::Loops {
                            cost.count(less, grew, bare);
                        }
                    }
                }
                pairs += 1;
                profile = more;
                was = is;
            }
        }
    }
    println!(
        "{pairs} pairs of a profile and one grown from it, over {} modules; under the plan's rule {} pairs of builds of one function, {} of them changed by what grew",
        modules.len(),
        cost.compared,
        cost.changed
    );
    println!(
        "the plan found another body paid in {} of them: {} pcs that were not machine code, {} of them in a closed region; that machine code is made without {} held values and {} operand guesses the same records give with no mark",
        cost.another, cost.new_pcs, cost.new_closed, cost.held_not_had, cost.guesses_not_had
    );
    assert!(pairs >= PAIRS, "{pairs} pairs, and {PAIRS} are asked for");
    // The marks took something, often: a test of profiles whose marks
    // change no build holds nothing.
    assert!(
        cost.changed * 20 >= cost.compared,
        "{} of {} pairs of builds differ",
        cost.changed,
        cost.compared
    );
}
