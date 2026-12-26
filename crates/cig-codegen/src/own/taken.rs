// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! What a block takes is a variable's.
//!
//! Where two ways meet and each brings its own value, the block takes one:
//! each way's jump names what it brings. The generator says so wherever a
//! way aside has made what the way that runs has read: a record's fields and
//! its shape, at every use of a field.
//!
//! A value that is taken had a home, and nothing else: each way stored it
//! there and the block loaded it. A variable has a home too, and where a
//! loop is, it can have one of the loop's registers ([`super::loops`]): it is
//! written by a move and read for nothing. So each way writes a variable in
//! the place of naming a value, and the block begins by reading it. The
//! value keeps its number, and whoever used it uses what was read.
//!
//! The first block's are the function's own parameters and stay what they
//! are.

use super::ways::Ways;
use crate::ir::{Block, End, Function, Said, Step, Variable};

/// Do so for every block but the first, and say how many values that were.
/// `steps` has each block's steps, its end last.
pub(super) fn taken(f: &mut Function, ways: &Ways, steps: &mut [Vec<Said>]) -> usize {
    let first = ways.order[0];
    let (mut blocks, mut count) = (Vec::new(), 0);
    for block in ways.order.iter().copied().filter(|block| *block != first) {
        let takes = f.takes(block).to_vec();
        if takes.is_empty() || steps[block.index()].is_empty() {
            continue;
        }
        let mut from: Vec<Block> = Vec::new();
        for way in &ways.into[block.index()] {
            if !from.contains(way) {
                from.push(*way);
            }
        }
        // Every way to it is a jump that names as many values as it takes.
        // The checker holds a function to that; one that is not so is left
        // as it is.
        let brings = |from: &Block| match steps[from.index()].last() {
            Some((Step::End(End::Jump(to, with)), _)) => *to == block && with.len() == takes.len(),
            _ => false,
        };
        if !from.iter().all(brings) {
            continue;
        }
        let variables: Vec<Variable> = takes
            .iter()
            .map(|v| f.add_variable(f.type_of(*v)))
            .collect();
        for from in from {
            let own = &mut steps[from.index()];
            let Some((Step::End(End::Jump(to, with)), makes)) = own.pop() else {
                continue;
            };
            // Each is a value: writing one variable changes none of the
            // others that are written behind it.
            for (var, v) in variables.iter().zip(with) {
                own.push((Step::Write(*var, v), 0..0));
            }
            own.push((Step::End(End::Jump(to, Vec::new())), makes));
        }
        let reads = takes.iter().zip(&variables).map(|(v, var)| {
            let number = v.index() as u32;
            (Step::Read(*var), number..number + 1)
        });
        steps[block.index()].splice(0..0, reads);
        count += takes.len();
        blocks.push(block);
    }
    f.take_by_variables(&blocks);
    count
}
