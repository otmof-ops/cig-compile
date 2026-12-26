// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! The last pass on aarch64: the finished code is laid down, and every jump
//! is told how far it goes (decision 0011, section 5).
//!
//! The pass makes a function's words in the order they lie in: what runs,
//! and behind it what hardly ever does. A jump is a word that does not say
//! yet how far away its place is. Here it does:
//!
//! - **A jump that reaches is one word.** One that asks nothing reaches 128
//!   megabytes to either side. One that asks the flags or a register reaches
//!   one megabyte, and one that asks a bit 32 kilobytes.
//! - **One that does not reach is turned round** and goes past a jump that
//!   does: `b.eq there` is `b.ne` over a `b there`. That is a word more, so
//!   what lies behind it moves, and another jump may not reach any more. It
//!   is looked at again until nothing changes.
//! - **A table of jumps** lies behind the jump that reads it, a word for each
//!   way: how far that is from the table.
//! - **A call** says where it is now, for whoever tells it its function
//!   ([`crate::backend::join`]).
//!
//! Sharing what cold code has more than once, as x86-64's last pass does, is
//! not done here yet.

use super::reaches;
use crate::backend::Call;

/// A place that is jumped to, by its number.
pub(super) type Label = usize;

/// A function's code before it is laid down.
#[derive(Default)]
pub(super) struct Loose {
    /// What the function begins with. Nothing in it jumps, and nothing jumps
    /// into it.
    pub head: Vec<u32>,
    /// The rest.
    pub words: Vec<u32>,
    /// Where each label is: before the word with that number. `usize::MAX`
    /// for one that nothing jumps to.
    pub labels: Vec<usize>,
    /// In the order they lie in: the number of the word that jumps, and
    /// where to. The word says how, and has zeros for how far.
    pub jumps: Vec<(usize, Label)>,
    /// The number of a table's first word, and what it has a word each for.
    pub tables: Vec<(usize, Vec<Label>)>,
    /// The calls of functions by name, each by the number of its word.
    pub calls: Vec<Call>,
}

/// A jump that asks nothing, to where it is.
const ON: u32 = 0x1400_0000;

/// How a jump says how far: so many bits, from that bit on.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Field {
    bits: u32,
    from: u32,
    /// The bit that turns what it asks round, where it asks something.
    turns: Option<u32>,
}

/// The field of the word of a jump.
fn field(word: u32) -> Result<Field, String> {
    let (bits, from, turns) = match word {
        _ if word >> 26 == ON >> 26 => (26, 0, None),
        // The flags, a register, a bit.
        _ if word & 0xff00_0010 == 0x5400_0000 => (19, 5, Some(1)),
        _ if word & 0x7e00_0000 == 0x3400_0000 => (19, 5, Some(1 << 24)),
        _ if word & 0x7e00_0000 == 0x3600_0000 => (14, 5, Some(1 << 24)),
        _ => return Err(format!("{word:08x} is no jump")),
    };
    Ok(Field { bits, from, turns })
}

/// The word with its distance: so many bytes.
fn told(word: u32, field: Field, away: i64) -> u32 {
    let all = (1u32 << field.bits) - 1;
    word & !(all << field.from) | ((away / 4) as u32 & all) << field.from
}

/// The code, and its calls by where their four bytes start.
pub(super) fn laid(loose: &Loose) -> Result<(Vec<u8>, Vec<Call>), String> {
    let jumps = &loose.jumps;
    debug_assert!(jumps.is_sorted_by_key(|(at, _)| *at));
    let place = |label: Label| match loose.labels.get(label) {
        Some(at) if *at <= loose.words.len() => Ok(*at),
        _ => Err("a way to a block that was not made".to_string()),
    };
    // The jumps that take two words, and how many of them lie before each.
    let mut long = vec![false; jumps.len()];
    let mut before = vec![0; jumps.len() + 1];
    loop {
        for (n, is) in long.iter().enumerate() {
            before[n + 1] = before[n] + usize::from(*is);
        }
        // Where a word is now.
        let now = |at: usize| at + before[jumps.partition_point(|(jump, _)| *jump < at)];
        let mut changed = false;
        for (n, (at, to)) in jumps.iter().enumerate() {
            let field = field(loose.words[*at])?;
            let from = now(*at) + usize::from(long[n]);
            let away = 4 * (now(place(*to)?) as i64 - from as i64);
            let bits = if long[n] { 26 } else { field.bits };
            if reaches(away, bits) {
                continue;
            }
            if long[n] || field.turns.is_none() {
                return Err("a block is too far away".to_string());
            }
            long[n] = true;
            changed = true;
        }
        if !changed {
            break;
        }
    }
    let now = |at: usize| at + before[jumps.partition_point(|(jump, _)| *jump < at)];

    let head = loose.head.len();
    let mut words = loose.head.clone();
    words.reserve(loose.words.len() + before[jumps.len()]);
    let mut next = jumps.iter().zip(&long).peekable();
    for (at, word) in loose.words.iter().enumerate() {
        let Some(((_, to), long)) = next.next_if(|((jump, _), _)| *jump == at) else {
            words.push(*word);
            continue;
        };
        let field = field(*word)?;
        let away = 4 * (now(place(*to)?) as i64 - (words.len() - head) as i64);
        match (long, field.turns) {
            (true, Some(turns)) => {
                words.push(told(word ^ turns, field, 8));
                words.push(told(ON, self::field(ON)?, away - 4));
            }
            _ => words.push(told(*word, field, away)),
        }
    }
    for (at, to) in &loose.tables {
        for (n, label) in to.iter().enumerate() {
            let away = 4 * (now(place(*label)?) as i64 - now(*at) as i64);
            let away = i32::try_from(away).map_err(|_| "a block is too far away")?;
            let word = words.get_mut(head + now(*at) + n);
            *word.ok_or("a table outside of the code")? = away as u32;
        }
    }
    let calls = loose.calls.iter().map(|call| Call {
        offset: 4 * (head + now(call.offset as usize)) as u32,
        to: call.to,
    });
    let calls = calls.collect();
    Ok((words.iter().flat_map(|w| w.to_le_bytes()).collect(), calls))
}

#[cfg(test)]
mod tests {
    use super::super::{Asm, Cc, Reg, Size};
    use super::*;
    use crate::ir::random::Random;
    use crate::ir::Callee;

    /// A word that does nothing, and one that says which label it is.
    const NOTHING: u32 = 0xd503_201f;

    fn mark(label: Label) -> u32 {
        0xd280_0000 | (label as u32) << 5
    }

    /// Where a jump that lies at `at` goes, in words from there, and how many
    /// words it is.
    fn goes(words: &[u32], at: usize, was: u32) -> (i64, usize) {
        let far = |word: u32| {
            let field = field(word).expect("a jump");
            let above = 32 - field.bits;
            i64::from((word >> field.from << above) as i32 >> above)
        };
        let turned = field(was).unwrap().turns.map(|turns| was ^ turns);
        let known = field(was).unwrap();
        let over = Some(told(words[at], known, 0)) == turned && far(words[at]) == 2;
        match over && words[at + 1] >> 26 == ON >> 26 {
            true => (1 + far(words[at + 1]), 2),
            false => {
                assert_eq!(told(words[at], known, 0), was, "the same jump");
                (far(words[at]), 1)
            }
        }
    }

    /// Code of `long` words with jumps of every kind among labels that lie
    /// `near` to each other, or anywhere.
    fn loose(random: &mut Random, long: usize, near: usize) -> Loose {
        let mut words = vec![NOTHING; long];
        // Jumps and labels never lie side by side, and a label marks its
        // word, which is its alone.
        let mut labels: Vec<usize> = Vec::new();
        while labels.len() < (long / 6).min(200) {
            let at = 3 * random.below(long / 3) + 1;
            if !labels.contains(&at) {
                words[at] = mark(labels.len());
                labels.push(at);
            }
        }
        let mut jumps = Vec::new();
        for _ in 0..600 {
            let to = random.below(labels.len());
            let away = 3 * random.below(near);
            let at = match (random.percent(70), random.percent(50)) {
                (true, true) => (labels[to] + away).min(long - 1) / 3 * 3,
                (true, false) => labels[to].saturating_sub(away) / 3 * 3,
                (false, _) => 3 * random.below(long / 3),
            };
            if jumps.iter().any(|(jump, _)| *jump == at) {
                continue;
            }
            let mut asm = Asm::default();
            let r = Reg(random.below(31) as u8);
            match random.below(6) {
                0 => asm.b(0),
                1 => asm.b_if(
                    random.of(&[Cc::Eq, Cc::Ne, Cc::Vs, Cc::Lt, Cc::Hi, Cc::Mi]),
                    0,
                ),
                2 => asm.cb(random.percent(50), random.of(&[Size::W, Size::X]), r, 0),
                _ => asm.tb(random.percent(50), r, random.below(64) as u8, 0),
            }
            words[at] = asm.words[0];
            jumps.push((at, to));
        }
        jumps.sort_unstable();
        Loose {
            head: vec![NOTHING; random.below(5)],
            words,
            labels,
            jumps,
            ..Loose::default()
        }
    }

    #[test]
    fn every_jump_goes_where_it_went_however_far() {
        let mut random = Random::new(64);
        let (mut turned, mut all) = (0, 0);
        // Short code, code longer than a bit's jump reaches, and code longer
        // than any jump that asks something does.
        for (long, near) in [(300, 20), (3000, 200), (60_000, 12_000), (700_000, 90_000)] {
            for _ in 0..if long > 60_000 { 3 } else { 20 } {
                let loose = loose(&mut random, long, near);
                let (code, _) = laid(&loose).expect("laid");
                let made: Vec<u32> = code
                    .as_chunks()
                    .0
                    .iter()
                    .map(|w| u32::from_le_bytes(*w))
                    .collect();
                let head = loose.head.len();
                assert_eq!(made[..head], loose.head);
                // Side by side: where each word is now, and where each jump
                // goes.
                let (mut now, mut ways) = (Vec::new(), Vec::new());
                let mut at = head;
                let mut jumps = loose.jumps.iter().peekable();
                for (n, word) in loose.words.iter().enumerate() {
                    now.push(at);
                    match jumps.next_if(|(jump, _)| *jump == n) {
                        Some((_, to)) => {
                            let (away, long) = goes(&made, at, *word);
                            ways.push((at as i64 + away, *to));
                            turned += long - 1;
                            at += long;
                        }
                        None => {
                            assert_eq!(made[at], *word, "word {n}");
                            at += 1;
                        }
                    }
                }
                assert_eq!(at, made.len());
                for (goes, to) in ways {
                    assert_eq!(goes, now[loose.labels[to]] as i64);
                    assert_eq!(made[goes as usize], mark(to));
                    all += 1;
                }
            }
        }
        println!("{all} jumps, {turned} turned round");
        assert!(turned > 100 && all > 10_000, "{turned} of {all}");
    }

    #[test]
    fn a_table_and_a_call_are_told_where_things_are_now() {
        // A jump by a bit over 40,000 words, then a call, then a table of
        // two: the word of the jump itself, and the last one.
        let mut words = vec![NOTHING; 40_010];
        let mut asm = Asm::default();
        asm.tb(true, Reg(3), 63, 0);
        asm.bl(0);
        (words[2], words[40_004]) = (asm.words[0], asm.words[1]);
        let loose = Loose {
            head: vec![NOTHING; 3],
            words,
            labels: vec![2, 40_009, usize::MAX],
            jumps: vec![(2, 1)],
            tables: vec![(40_006, vec![0, 1])],
            calls: vec![Call {
                offset: 40_004,
                to: Callee::Unit(7),
            }],
        };
        let (code, calls) = laid(&loose).expect("laid");
        let word = |n: usize| u32::from_le_bytes(*code[4 * n..].first_chunk().unwrap());
        // Three words of the head and one of the jump more before it.
        assert_eq!(code.len(), 4 * (3 + 40_010 + 1));
        assert_eq!(word(5), 0xb7f8_0043, "tbnz x3, #63, over the next");
        assert_eq!(word(6), ON | 40_007, "to the last word");
        let call = Call {
            offset: 4 * (40_004 + 4),
            to: Callee::Unit(7),
        };
        assert_eq!((calls, word(40_008)), (vec![call], 0x9400_0000));
        // The table, 40,006 + 4 words in: its ways lie before and behind.
        assert_eq!(word(40_010) as i32, -4 * 40_005);
        assert_eq!(word(40_011) as i32, 4 * 3);
        // A way to a label that nothing made, and a jump that reaches no
        // further when it is turned round.
        let nowhere = Loose {
            jumps: vec![(2, 2)],
            ..clone(&loose)
        };
        assert!(laid(&nowhere).is_err());
        let mut far = clone(&loose);
        far.words.resize((1 << 25) + 16, NOTHING);
        far.labels[1] = far.words.len() - 1;
        far.tables.clear();
        assert_eq!(laid(&far).err().as_deref(), Some("a block is too far away"));
    }

    fn clone(loose: &Loose) -> Loose {
        Loose {
            head: loose.head.clone(),
            words: loose.words.clone(),
            labels: loose.labels.clone(),
            jumps: loose.jumps.clone(),
            tables: loose.tables.clone(),
            calls: loose.calls.clone(),
        }
    }
}
