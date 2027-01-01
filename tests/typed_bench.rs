// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2
//! The typed ports of `bench/typed/`, built for a measurement the product
//! has no command for (decision 0022, "What it gives"): each port's
//! lowered text **with the typed functions' own checks taken out**, built
//! without the declared types and with them.
//!
//! CigarScript lowers a typed function to CigScript that checks each typed
//! parameter, result and binding where it is (`if not _cg_fits(...) { cough
//! _cg_why(...) }`). Those checks are moving to where an untyped value
//! meets a type. What the declared types give the back end once they have
//! moved is measured here by taking them out by hand: each such statement
//! is blanked, space for character, so every place in the text stays where
//! the checker's rows say it is.
//!
//! `TYPED_BENCH_OUT=<folder> cargo test --release --test typed_bench --
//! --ignored` writes `<port>.noguard.plain` and `<port>.noguard.typed`
//! there and prints, for each, how many functions were compiled from a
//! guess. Without the variable the test does nothing. The programs are for
//! measuring: with the checks gone they are not the `.cigar` file's
//! program any more.

use std::fs;
use std::path::Path;

use cigarscript::prepare::{prepare, Render, TypeRow};
use cigscript::program::{self, Build, Encoding, Section, Stage};

const RT: &str = env!("CARGO_BIN_EXE_cig-runtime");

/// `text` with every check the lowering wrote blanked: from `if not
/// _cg_fits(` to the `}` that ends its `cough _cg_why(..., "...")`, and
/// the `;` after it. The text keeps its length.
fn without_guards(text: &str) -> (String, usize) {
    let mut out = text.as_bytes().to_vec();
    let (mut from, mut taken) = (0, 0);
    while let Some(at) = text[from..].find("if not _cg_fits(").map(|i| from + i) {
        let Some(end) = text[at..].find("\") }").map(|i| at + i + "\") }".len()) else {
            break;
        };
        // Only a check that is one statement on one line.
        if text[at..end].contains('\n') || !text[at..end].contains("{ cough _cg_why(") {
            from = at + 1;
            continue;
        }
        let end = end + usize::from(text[end..].starts_with(';'));
        out[at..end].fill(b' ');
        taken += 1;
        from = end;
    }
    (String::from_utf8(out).expect("blanks for ASCII"), taken)
}

/// A program of `text` on this build's runtime, its native code compiled
/// as a build compiles it, from `rows` as guesses where there are some.
/// With the program: how many functions have a body the guesses reach.
fn program_of(name: &str, file: &str, text: &str, rows: Option<&[TypeRow]>) -> (Vec<u8>, usize) {
    let parsed = cigscript::syntax::parse(text).expect("the text parses");
    let level = cigscript::lower::DEFAULT_LEVEL;
    let lowered = cigscript::lower::lowered_with_cir(&parsed, file, level)
        .unwrap_or_else(|stop| panic!("{file} is not lowered: {}", stop.what));
    let profile = rows.and_then(|rows| cigcompile::declared::profile(rows, &lowered.bytes));
    let arch = if cfg!(target_arch = "aarch64") {
        cig_native::Arch::Aarch64
    } else {
        cig_native::Arch::X86_64
    };
    let by = cig_codegen::BackEnd::auto(arch);
    let made = cig_codegen::script_section_declared(
        &lowered,
        cig_codegen::For { arch, by },
        cig_native::Rule::Loops,
        cig_codegen::Mode::SHIPS,
        profile.as_ref(),
    )
    .unwrap_or_else(|e| panic!("{file} is not compiled: {e}"));
    let with_body: std::collections::BTreeSet<u32> =
        made.section.bodies.iter().map(|b| b.func).collect();
    let guessed = profile.as_ref().map_or(0, |p| {
        let recorded = p.functions.iter();
        recorded.filter(|f| with_body.contains(&f.index)).count()
    });
    let target = format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS);
    let mut b = Build::new(name, file, text, "cigcompile typed-bench", &target);
    b.opt = level.to_string();
    b.stage = Stage::B;
    b.sections.push(Section {
        id: "bytecode".to_string(),
        version: cigscript::cig_bytecode::FORMAT_VERSION,
        encoding: Encoding::Stored,
        required: true,
        bytes: lowered.bytes.clone(),
    });
    if !made.section.entries.is_empty() || !made.section.bodies.is_empty() {
        b.stage = Stage::C;
        b.backend = Some(by.name().to_string());
        if let Some(p) = profile.as_ref().filter(|_| guessed > 0) {
            b.guessed = Some(guessed as u32);
            b.sections.push(Section {
                id: program::GUESSES_SECTION.to_string(),
                version: cig_native::profile::FORMAT,
                encoding: Encoding::Stored,
                required: false,
                bytes: p.to_bytes().expect("a profile has bytes"),
            });
        }
        b.sections.push(Section {
            id: program::NATIVE_SECTION.to_string(),
            version: cig_native::VERSION as u16,
            encoding: Encoding::Stored,
            required: false,
            bytes: made.section.to_bytes().expect("a section has bytes"),
        });
    }
    let runtime = fs::read(RT).expect("this build's runtime");
    (program::append2(&runtime, &b).expect("a program"), guessed)
}

/// What is guessed of `text`, a line a record: the function, the
/// instruction's pc and name, and the tags said of its two operands.
fn guesses_of(file: &str, text: &str, rows: &[TypeRow]) -> String {
    use cig_native::profile::Seen;
    use cigscript::cig_bytecode as bc;
    let parsed = cigscript::syntax::parse(text).expect("the text parses");
    let lowered =
        cigscript::lower::lowered_with_cir(&parsed, file, cigscript::lower::DEFAULT_LEVEL)
            .unwrap_or_else(|stop| panic!("{file} is not lowered: {}", stop.what));
    let Some(profile) = cigcompile::declared::profile(rows, &lowered.bytes) else {
        return String::new();
    };
    let module = bc::parse_module(&lowered.bytes).expect("the module reads");
    fn push<'a>(f: &'a bc::Function, out: &mut Vec<&'a bc::Function>) {
        out.push(f);
        for child in &f.children {
            push(child, out);
        }
    }
    let mut functions = Vec::new();
    push(&module.main, &mut functions);
    let tags = |set: cig_native::tagset::TagSet| {
        let names = ["null", "bool", "int", "float", "str", "list", "map"];
        let held: Vec<&str> = (0u8..7)
            .filter(|t| set.has(*t))
            .map(|t| names[t as usize])
            .collect();
        if held.is_empty() {
            "-".to_string()
        } else {
            held.join("|")
        }
    };
    let mut out = String::new();
    for f in &profile.functions {
        let function = functions[f.index as usize];
        let (_, code) = bc::instr::decode_table(&function.instrs).expect("it decodes");
        for site in &f.sites {
            let Seen::Operands { left, right, .. } = &site.seen else {
                continue;
            };
            let op = code[site.pc as usize].map(|d| format!("{:?}", d.op));
            out.push_str(&format!(
                "  fn{} `{}` pc {} {}: {} {}\n",
                f.index,
                function.name,
                site.pc,
                op.unwrap_or_default(),
                tags(*left),
                tags(*right)
            ));
        }
    }
    out
}

fn place(path: &Path, bytes: &[u8]) {
    let _ = fs::remove_file(path);
    fs::write(path, bytes).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }
}

#[test]
fn blanking_a_check_keeps_every_place() {
    let text = "pull f(a) { if not _cg_fits(a, {k: \"list\", of: {k: \"int\"}}) { cough _cg_why(a, {k: \"int\"}, \"f: a\") };\n  stick __cg_v1 = a[0]; if not _cg_fits(__cg_v1, {k: \"int\"}) { cough _cg_why(__cg_v1, {k: \"int\"}, \"f returns\") }; snuff __cg_v1\n}\n";
    let (out, taken) = without_guards(text);
    assert_eq!(taken, 2);
    assert_eq!(out.len(), text.len());
    assert!(!out.contains("_cg_fits"), "{out}");
    assert_eq!(out.find("snuff __cg_v1"), text.find("snuff __cg_v1"));
    assert!(out.starts_with("pull f(a) { "), "{out}");
    assert!(cigscript::syntax::parse(&out).is_ok(), "{out}");
}

#[test]
#[ignore = "builds programs for a measurement; set TYPED_BENCH_OUT"]
fn builds_the_typed_ports_without_their_checks() {
    let Some(out) = std::env::var_os("TYPED_BENCH_OUT").map(std::path::PathBuf::from) else {
        return;
    };
    fs::create_dir_all(&out).unwrap();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("bench/typed");
    let mut ports: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "cigar"))
        .collect();
    ports.sort();
    assert!(!ports.is_empty(), "no port in {}", dir.display());
    for path in ports {
        let name = path.file_stem().unwrap().to_string_lossy().to_string();
        let file = format!("{name}.cigar");
        let text = fs::read_to_string(&path).unwrap();
        let render = Render {
            json: false,
            plain: true,
            color: false,
        };
        let p = prepare(&path, &file, &text, None, render).expect("the port checks");
        let (bare, taken) = without_guards(&p.source);
        let (plain, _) = program_of(&name, &file, &bare, None);
        let (typed, guessed) = program_of(&name, &file, &bare, Some(&p.types));
        place(&out.join(format!("{name}.noguard.plain")), &plain);
        place(&out.join(format!("{name}.noguard.typed")), &typed);
        println!(
            "{name}: {} rows, {taken} checks taken out, {guessed} functions compiled from a guess",
            p.types.len()
        );
        print!("{}", guesses_of(&file, &bare, &p.types));
    }
}
