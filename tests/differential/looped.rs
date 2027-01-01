// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Programs of the other random modes in a loop: the random cases of `DIFF_LOOPED_RANDOM`.
//!
//! A generated program runs from its first line to its last and is over. It calls each of
//! its functions a few times, and most of its machine code never comes back to a loop's
//! head. In a loop all ways in and out of it meet there, with what the turn before has left
//! in the registers. So here each of the others' programs has its functions in front and the
//! rest of it in a loop.
//!
//! What a turn leaves is mostly right to look at, though nobody holds it any more. So these
//! programs are for the heap with a fence above all ([`super::fenced`]). Two of the mixed
//! mode's read a value there that a call had let go of, and print what they should when they
//! run once.
//!
//! `DIFF_LOOPED_RANDOM=<seed>:<count>` adds `count` of them from seed `seed`, shrunk as the
//! other random cases are when one differs: it loses statements, and never the loop.

use std::collections::BTreeSet;

use super::{
    called, fields, flat, grids, held, lenders, mixed, moved, nested, objects, placed, shared,
    through, told, trees, turning, wrapped, Case,
};

/// So many turns: the runtime gives machine code up after 64 guesses that failed, and a loop
/// in there has turns of its own.
const TURNS: u32 = 25;

/// The statements of program `seed`, which another mode has written.
pub fn program(seed: u64) -> Vec<String> {
    const OTHERS: [fn(u64) -> Vec<String>; 17] = [
        mixed::program,
        trees::program,
        turning::program,
        held::program,
        shared::program,
        wrapped::program,
        objects::program,
        through::program,
        placed::program,
        called::program,
        fields::program,
        nested::program,
        lenders::program,
        grids::program,
        moved::program,
        told::program,
        flat::program,
    ];
    OTHERS[(seed % OTHERS.len() as u64) as usize](seed)
}

/// A random program as a case of the suite.
pub fn random_case(seed: u64, stmts: &[String]) -> Case {
    placed::case(format!("looped-random/{seed}"), &in_a_loop(stmts))
}

/// The statements with a loop around all but what lies outside of functions anyway: these, the
/// variables that they name, and what those are made of.
fn in_a_loop(stmts: &[String]) -> Vec<String> {
    let is_function = |stmt: &&String| stmt.trim_start().starts_with("pull ");
    let functions = stmts.iter().filter(is_function);
    let mut named: BTreeSet<&str> = functions.flat_map(|stmt| words(stmt)).collect();
    let mut in_front: Vec<bool> = stmts.iter().map(|stmt| is_function(&stmt)).collect();
    // Until nothing more is named.
    while let Some(n) = (0..stmts.len())
        .find(|n| !in_front[*n] && declared(&stmts[*n]).is_some_and(|name| named.contains(name)))
    {
        in_front[n] = true;
        named.extend(words(&stmts[n]));
    }
    let of = |front: bool| {
        let all = stmts.iter().zip(&in_front);
        all.filter(move |(_, is)| **is == front)
            .map(|(stmt, _)| stmt.clone())
    };
    let turned = of(false).collect::<Vec<_>>().join("\n");
    let around = format!("for turn_ in 0..{TURNS} {{\n{turned}\n}}");
    of(true).chain([around]).collect()
}

/// The words of a statement, whatever they are.
fn words(stmt: &str) -> impl Iterator<Item = &str> {
    stmt.split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|word| !word.is_empty())
}

/// The variable that a statement declares.
fn declared(stmt: &str) -> Option<&str> {
    let mut words = stmt.split_whitespace();
    let is_one = matches!(words.next(), Some("roll" | "stick"));
    words.next().filter(|_| is_one)
}
