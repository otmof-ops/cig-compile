// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

use super::*;
use crate::often::Often;
use cigscript::cig_bytecode::instr::decode_table;

/// The lines of `src` with a store that may close a ring, and those with one that can't.
fn lines(src: &str) -> (Vec<u32>, Vec<u32>) {
    let ast = cigscript::syntax::parse(src).expect("parses");
    let bytes = cigscript::lower::module_bytes(&ast, "").expect("lowers");
    let module = cigscript::cig_bytecode::parse_module(&bytes).expect("reads");
    let functions = crate::body::functions(&module);
    let reach = Often::guessed(&functions).reach;
    let (mut may, mut never) = (BTreeSet::new(), BTreeSet::new());
    for (func, f) in (0u32..).zip(functions.iter()) {
        let (_, code) = decode_table(&f.instrs).expect("decodes");
        for d in code.iter().flatten() {
            let is_push = || {
                let name = f.constants.get(d.b_u as usize);
                let of = crate::methods::call_of(f, d);
                matches!(name, Some(cigscript::cig_bytecode::module::Constant::Str(name))
                    if name == "push" && of.is_none())
            };
            let is_store = match d.op {
                Op::SETFIELD | Op::SETINDEX => true,
                Op::CALLM | Op::CALLM_L => is_push(),
                _ => false,
            };
            if is_store {
                let row = f.lines.iter().take_while(|row| row.pc <= d.pc).last();
                let line = f.span_base.line + row.map_or(0, |row| row.line_off);
                match reach.closes_nothing(func, d.pc) {
                    true => never.insert(line),
                    false => may.insert(line),
                };
            }
        }
    }
    (may.into_iter().collect(), never.into_iter().collect())
}

/// The lines of each of these with an `!` at their end are the ones that may close a ring.
fn each_says(those: &[&str]) {
    for src in those {
        let marked = (1u32..).zip(src.lines());
        let want: Vec<u32> = marked
            .filter(|(_, line)| line.ends_with('!'))
            .map(|(n, _)| n)
            .collect();
        let (may, _) = lines(&src.replace('!', ""));
        assert_eq!(may, want, "{src}");
    }
}

#[test]
fn a_row_that_goes_into_a_table_closes_nothing() {
    each_says(&[
        "roll rows = []\nfor i in 0..9 {\n  rows.push({n: i, name: \"a\"})\n}",
        "roll rows = [null].repeat(9)\nfor i in 0..9 {\n  rows[i] = {n: i}\n  rows[i].n = 2\n}",
        // By way of a function, a variable that one captured, and what a call gives.
        "pull put(to, what) {\n  to.push(what)\n}\nroll rows = []\nput(rows, {n: 1})",
        "roll rows = []\npull put(what) {\n  rows.push(what)\n}\nput({n: 1})",
        "pull row(n) {\n  snuff {n: n}\n}\nroll rows = []\nrows.push(row(1))",
        // Rows by a key, as they're put into groups.
        "roll rows = [{k: \"a\"}]\nroll by = {}\nfor row in rows {\n  if not by.has(row.k) {\n    by[row.k] = []\n  }\n  by[row.k].push(row)\n}",
        // A heap moves what it has.
        "roll heap = [{d: 1}, {d: 2}]\nheap[0] = heap[1]\nroll last = heap.pop()\nheap[0] = last",
    ]);
}

#[test]
fn what_leads_back_may_close_a_ring() {
    each_says(&[
        "roll a = {to: null}\na.to = a!",
        "roll a = []\na.push(a)!",
        // A node and its parent: one of the two stores is the last one, and nobody says which.
        "roll a = {kids: [], up: null}\nroll b = {kids: [], up: null}\nb.up = a!\na.kids.push(b)!",
        // All that one literal makes are one.
        "pull node(n) {\n  snuff {n: n, next: null}\n}\nroll a = node(1)\na.next = node(2)!",
        // And the piles they lie on lead to them, and they to no pile.
        "pull disk(n) {\n  snuff {n: n, next: null}\n}\nroll piles = [null, null]\nroll d = disk(1)\nd.next = piles[0]!\npiles[0] = d",
        // By a key that nobody knows, and by one that the code says.
        "roll by = {}\nby[args[0]] = by!",
        "roll by = {}\nby[\"me\"] = by!",
        "roll by = {}\nroll of = {by: by}\nby[args[0]] = of!",
    ]);
}

#[test]
fn a_way_back_is_found_wherever_it_goes() {
    // `t` is what comes out of `a` by this, if that is in a list.
    let each = [
        "[a].map(pack(x) => x)[0]",
        "[a].filter(pack(x) => true)[0]",
        "[a].find(pack(x) => true)",
        "[[a]].reduce(pack(all, x) => x, null)",
        "[1].reduce(pack(all, x) => all, a)",
        "[1].map(pack(x) => a)[0]",
        "[[a]].flatten()[0]",
        "[a].slice(0, 1)[0]",
        "[a].copy()[0]",
        "[a].reverse()[0]",
        "([1] + [a])[1]",
        "[a].pop()",
        "[a].get(0)",
        "[].get(0, a)",
        "[a].first()",
        "[[a]].zip([1])[0][0]",
        "[a].enumerate()[0][1]",
        "[a].chunks(1)[0][0]",
        "[1].insert(0, a)[0]",
        "[1].extend([a])[1]",
        "{x: a}.values()[0]",
        "values({x: a})[0]",
        "{x: a}.entries()[0][1]",
        "{x: a}.copy().x",
        "{}.merge({x: a}).x",
        "{x: a}.get(\"x\")",
        "{}.get(\"x\", a)",
        "{}.set(\"x\", a)[\"x\"]",
        "{x: a}.remove(\"x\")",
        "{x: a}[args[0]]",
        "env.get(\"x\", a)",
        "(null ?? a)",
        "[pack() => a][0]()",
        "{go: pack() => a}.go()",
        "{push: pack(x) => a}.push(1)",
    ];
    // And so it is where some map has a function under the name of a method.
    let names = [
        "map",
        "filter",
        "find",
        "reduce",
        "flatten",
        "slice",
        "copy",
        "reverse",
        "pop",
        "get",
        "first",
        "zip",
        "enumerate",
        "chunks",
        "insert",
        "extend",
        "values",
        "entries",
        "merge",
        "set",
        "remove",
    ];
    let own: Vec<String> = names.iter().map(|name| format!("{name}: 1")).collect();
    for first in ["".to_string(), format!("{{{}}}", own.join(", "))] {
        for way in each {
            for store in ["a.to = [t]", "a.to = t"] {
                let src =
                    format!("roll a = {{to: null}}\nroll o = [{first}]\nroll t = {way}\n{store}");
                assert_eq!(lines(&src).0, [4], "{store} with {way}, beside {first}");
            }
        }
    }
}

#[test]
fn what_somebody_unknown_was_given_may_come_back_from_anybody_unknown() {
    each_says(&[
        "roll a = {to: null}\ntry {\n  cough a\n} ashtray e {\n  a.to = e!\n}",
        "roll a = {to: null}\ntry {\n  cough {of: a}\n} ashtray e {\n  a.to = e.of!\n}",
        // It has been in many places before it's given to them, and is theirs in each of those then.
        "roll a = {to: null}\nroll b = a\nroll c = [b]\nroll d = c[0]\nroll e = {of: d}\nroll f = e.of\ntry {\n  cough f\n} ashtray x {\n  x.to = a!\n  a.to = x!\n  b.to = x!\n  c[0].to = x!\n  roll g = a.to\n  g.to = x!\n}",
        // Who was given to nobody doesn't.
        "roll a = {to: null}\ntry {\n  cough {of: 1}\n} ashtray e {\n  a.to = e\n}",
    ]);
}

#[test]
fn whoever_gets_a_list_may_call_what_is_in_it_and_fill_it() {
    each_says(&[
        // The second step gets what the first one gives.
        "roll a = {to: null}\nroll c = {of: a}\npull fill(x) {\n  x.to = c!\n  snuff x\n}\nfill({to: null})\nlight([pack() => a, fill])",
        "roll a = {to: null}\nroll c = {of: a}\npull fill(x) {\n  x.to = c\n  snuff x\n}\nfill({to: null})\nlight([pack() => 1, pack(x) => a])",
        // What comes out at the end is one of those.
        "roll a = {to: null}\nroll r = light([pack() => a]).result\nr.to = {of: a}!",
        // And whoever else has that gets what is put into it.
        "roll a = {to: null}\nroll r = light([pack() => 1, pack(x) => {of: x}]).result\nr.to = a!",
    ]);
}

#[test]
fn whatever_nobody_knows_is_one_thing_however_much_it_is() {
    // Each of these maps is given to somebody unknown, and each of the functions gets something from
    // there. A maker for each map at each of those places would be more than this bears.
    let mut src = String::from("roll rows = []\nrows.push({n: 1})\nroll all = []\n");
    for n in 0..1500 {
        src += &format!("pull f{n}(x) {{\n  cough {{n: x.a}}\n}}\nall.push(f{n})\n");
    }
    src += "light(all)";
    let (may, never) = lines(&src);
    assert!(
        may.is_empty() && never.contains(&2),
        "{} {}",
        may.len(),
        never.len()
    );
}

#[test]
fn data_leads_to_data_and_to_what_was_put_there() {
    each_says(&[
        "roll rows = json.parse(\"[]\")\nroll all = []\nfor row in rows {\n  all.push(row)\n}",
        "roll row = json.parse(\"{}\")\nrow.up = row!",
        "roll row = json.parse(\"{}\")\nroll all = []\nrow.up = all!\nall.push(row)!",
    ]);
}

#[test]
fn an_object_whose_functions_know_it_is_on_a_ring_with_them() {
    each_says(&[
        "pull new() {\n  roll self = {items: [], add: null}\n  self.add = pack(x) {!\n    self.items.push(x)\n  }\n  snuff self\n}\nnew().add({n: 1})",
        "pull new() {\n  roll self = {items: [], add: null}\n  self.add = pack(x) {!\n    self.items.push(x)!\n  }\n  snuff self\n}\nroll o = new()\no.add(o)",
    ]);
}
