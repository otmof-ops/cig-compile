// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Literals with the same keys in the same order. Their maps have one shape, and a field that may
//! be in a map of either goes by that.

use super::*;

const MODES: [Mode; 2] = [Mode::Walked, Mode::WalkedAudited];

/// The literals' pcs in [`either`], and its last one.
const FIRST: u32 = 1;
const SECOND: u32 = 3;
const END: u32 = 8;

/// `m = if R0 { {a: 1, b: 2} } else { {a: 3, b: 4} }; return [m][0].b`. What comes out of the list
/// is asked whether it's one of them.
fn either() -> Module {
    let mut f = function(
        6,
        1,
        vec![
            Instr::asbx(Op::TESTN, 0, 2),
            Instr::abc(Op::MAPOF, 1, 0, 0),
            Instr::asbx(Op::JMP, 0, 1),
            Instr::abc(Op::MAPOF, 1, 1, 0),
            Instr::abc(Op::LISTOF, 2, 2, 0),
            Instr::asbx(Op::LOADINT, 3, 0),
            Instr::abc(Op::GETINDEX, 4, 2, 3),
            Instr::abc(Op::GETFIELD, 5, 4, 1),
            Instr::abc(Op::RET, 5, 0, 0),
        ],
    );
    let ints = (1..=4).map(Constant::Int);
    let names = ["a", "b"].map(|name| Constant::Str(name.to_string()));
    f.constants = names.into_iter().chain(ints).collect();
    let pairs = |x, y| [0, x, 1, y].map(Operand::Const).to_vec();
    f.lists = vec![pairs(2, 3), pairs(4, 5), vec![Operand::Reg(1)]];
    module(f)
}

/// The first literal stands for both, and its place may have no shape yet: from the other one's
/// place, or from the map that was made a moment ago, the body has it all the same.
#[test]
fn a_field_goes_by_the_shape_of_whichever_literal_ran() {
    let m = either();
    let map = |a, b| whole(&record(&[("a", Value::Int(a)), ("b", Value::Int(b))]));
    let shape = u64::from(shape_of(&map(0, 0)));
    for mode in MODES {
        let (code, rows) = load(&m, Rule::Every, mode);
        let runs: [(bool, &[u32], Option<u32>); 6] = [
            (true, &[FIRST, SECOND], None),
            (false, &[FIRST, SECOND], None),
            (false, &[FIRST], Some(SECOND)),
            (false, &[SECOND], None),
            (true, &[], Some(FIRST)),
            (false, &[], Some(SECOND)),
        ];
        for (is_first, ran, made) in runs {
            let said = format!("{mode:?} {is_first}, {ran:?} ran");
            let (a, b) = if is_first { (1, 2) } else { (3, 4) };
            let mut frame = vec![Value::Null; 6];
            frame[0] = Value::bool(is_first);
            let mut host = Recording {
                sites: vec![0; 9],
                ..Recording::default()
            };
            for pc in ran {
                host.sites[*pc as usize] = shape;
            }
            // The first map of a literal is the runtime's.
            host.quick_returns = made.iter().map(|_| (1, Some((1, map(a, b))))).collect();
            let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            let guessed = ctx.flags & Context::LEFT_ON_A_GUESS != 0;
            assert_eq!((stop, guessed), (Stop::At(END), false), "{said}");
            assert_eq!(frame[5].repr(), b.to_string(), "{said}");
            assert_eq!(host.quick_calls, Vec::from_iter(made), "{said}");
            // The one that stands for both has the shape from there on.
            let has = host.sites[FIRST as usize] == shape;
            assert_eq!(has, !ran.is_empty(), "{said}");
        }
    }
}
