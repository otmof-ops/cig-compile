// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Which steps are taken where.
//!
//! The interpreter counts its steps and stops at the first one that it hasn't got. Machine
//! code asks once for many: where a block begins, it takes the steps of all its
//! instructions. Those that it took and hasn't run are *ahead* ([`Picture::ahead`]), and
//! whoever leaves gives them back.
//!
//! **A block also takes the steps of what is sure to run behind it.** Where two ways come
//! together again nobody asks then, and an `if` costs a question only where something is
//! done in it. A loop asks once a turn, where it begins.
//!
//! How many are ahead where a block begins is one number for each block, whichever way
//! leads there ([`Walk::comes_to`]): a way that has more gives some back, and one that has
//! fewer takes them and asks. So whatever is chosen here is right. It's about the price
//! alone.

use super::*;

/// A block, as its steps go.
#[derive(Clone, Debug, Default)]
pub(super) struct Part {
    /// The steps of its instructions. The interpreter takes its own by itself.
    pub(super) own: i64,
    /// The blocks that it goes on to.
    pub(super) to: Vec<u32>,
    /// Nothing is ahead where it begins. A loop may begin there, which each turn comes back
    /// to, or the VM comes in, or the interpreter runs it.
    pub(super) is_bare: bool,
    /// Hardly any run comes there.
    pub(super) is_seldom: bool,
    /// Something is called in it that takes steps, and it has none of its own behind that.
    /// Whatever were ahead there would have to be asked about once more.
    pub(super) is_spent: bool,
    /// The innermost loop that it's in: from where to where.
    pub(super) within: Option<(u32, u32)>,
}

/// How many steps are ahead at the beginning and at the end of a block.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Ahead {
    pub(super) begins: i64,
    pub(super) ends: i64,
}

/// How often what is chosen is looked at again.
const ROUNDS: usize = 4;

/// What is ahead in each of `parts`, by the pc that it begins at.
///
/// A block that only one leads to begins with what it takes itself, and so does one where
/// ways come together, if most of them can bring that. Where two would have to ask for it
/// there, the block asks for itself: that is one question in the code.
pub(super) fn ahead(parts: &BTreeMap<u32, Part>) -> BTreeMap<u32, Ahead> {
    let mut from: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for (pc, part) in parts {
        for to in &part.to {
            from.entry(*to).or_default().push(*pc);
        }
    }
    let leads = |pc: &u32| from.get(pc).map(Vec::as_slice).unwrap_or_default();
    // The blocks of each loop from which it goes on. The code of one that ends the function lies
    // among them too.
    let mut turns: BTreeMap<(u32, u32), BTreeSet<u32>> = BTreeMap::new();
    for within in parts.values().filter_map(|part| part.within) {
        turns.entry(within).or_insert_with(|| {
            let (start, end) = within;
            let (mut seen, mut open) = (BTreeSet::from([start]), vec![start]);
            while let Some(pc) = open.pop() {
                let own = leads(&pc)
                    .iter()
                    .filter(|from| (start..end).contains(*from));
                open.extend(own.copied().filter(|from| seen.insert(*from)));
            }
            seen
        });
    }
    // The blocks that somebody asks for in any case: they have steps, or whoever comes there
    // has asked.
    let mut asks: BTreeSet<u32> = BTreeSet::new();
    for (pc, part) in parts {
        let all = leads(pc);
        let is_led = !part.is_bare && !all.is_empty() && all.iter().all(|pc| asks.contains(pc));
        if part.own > 0 || is_led {
            asks.insert(*pc);
        }
    }
    let mut bare: BTreeSet<u32> = parts
        .iter()
        .filter(|(_, part)| part.is_bare)
        .map(|(pc, _)| *pc)
        .collect();
    let mut all: BTreeMap<u32, Ahead> = BTreeMap::new();
    for _ in 0..ROUNDS {
        all.clear();
        for (pc, part) in parts.iter().rev() {
            let ends = match asks.contains(pc) && !part.is_spent {
                true => behind(parts, &all, (&leads, &turns), (pc, part)),
                false => 0,
            };
            let begins = match bare.contains(pc) {
                true => 0,
                false => part.own + ends,
            };
            all.insert(*pc, Ahead { begins, ends });
        }
        // Where more than one way has to ask, the block does.
        let ends = |pc: &u32| all.get(pc).map_or(0, |of| of.ends);
        let asked_twice = |(pc, of): &(&u32, &Ahead)| {
            let short = leads(pc).iter().filter(|from| ends(from) < of.begins);
            of.begins > 0 && short.count() > 1
        };
        let again: Vec<u32> = all.iter().filter(asked_twice).map(|(pc, _)| *pc).collect();
        if again.is_empty() {
            break;
        }
        bare.extend(again);
    }
    all
}

/// How many steps are ahead where the block at `pc` ends: those that are taken where each of
/// the blocks behind it begins. Where they differ it's the fewest, and another block asks for
/// the rest, which an `if` does whose condition holds. But where all of them do something and
/// nobody else leads there it's the most, and the others give back.
///
/// A way that hardly any run takes isn't looked at, nor one that ends a loop, or the function in
/// the middle of it: a loop's turns are what counts.
fn behind<'a>(
    parts: &BTreeMap<u32, Part>,
    all: &BTreeMap<u32, Ahead>,
    (leads, turns): (
        &impl Fn(&u32) -> &'a [u32],
        &BTreeMap<(u32, u32), BTreeSet<u32>>,
    ),
    (pc, part): (&u32, &Part),
) -> i64 {
    let is_seldom = |to: &&u32| parts.get(to).is_some_and(|part| part.is_seldom);
    let mut to: Vec<&u32> = part.to.iter().filter(|to| !is_seldom(to)).collect();
    if to.is_empty() {
        to = part.to.iter().collect();
    }
    if let Some(own) = part.within.and_then(|within| turns.get(&within)) {
        let stays = |to: &&u32| own.contains(*to);
        if to.iter().any(stays) {
            to.retain(stays);
        }
    }
    // A way back to a loop's beginning brings nothing.
    let begins = |to: &&u32| all.get(to).filter(|_| *to > pc).map_or(0, |of| of.begins);
    let each = to.iter().map(begins);
    let fewest = each.clone().min().unwrap_or(0);
    let does_some = |to: &&u32| {
        let has = parts.get(to).is_some_and(|part| part.own > 0);
        has && leads(to).len() == 1
    };
    match fewest > 0 && to.iter().all(does_some) {
        true => each.max().unwrap_or(0),
        false => fewest,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The blocks of these: from where, how many steps, and where each goes on. `!` in front
    /// of one's steps says that it's bare, `~` that hardly any run comes there, and `*` that
    /// something is called at its end. `loops` are from where to where.
    fn ends_and_begins(blocks: &[(u32, &str, &[u32])], loops: &[(u32, u32)]) -> Vec<(i64, i64)> {
        let part = |(pc, own, to): &(u32, &str, &[u32])| {
            let part = Part {
                own: own
                    .trim_start_matches(['!', '~', '*'])
                    .parse()
                    .expect("a number"),
                to: to.to_vec(),
                is_bare: own.starts_with('!'),
                is_seldom: own.starts_with('~'),
                is_spent: own.starts_with('*'),
                within: loops
                    .iter()
                    .rev()
                    .find(|(a, z)| (*a..*z).contains(pc))
                    .copied(),
            };
            (*pc, part)
        };
        let all = ahead(&blocks.iter().map(part).collect());
        all.values().map(|of| (of.begins, of.ends)).collect()
    }

    #[test]
    fn what_is_sure_to_run_is_taken_where_nothing_is_sure_to_run_in_front_of_it() {
        // 0 asks for its own and for 3; 2 for its own.
        let one_if = [(0, "!5", &[2, 3][..]), (2, "4", &[3]), (3, "1", &[])];
        assert_eq!(ends_and_begins(&one_if, &[]), [(0, 1), (5, 1), (1, 0)]);
        // Two ways that nobody else leads to: the most is taken, and the other gives back.
        let two = [
            (0, "!5", &[2, 3][..]),
            (2, "4", &[4]),
            (3, "7", &[4]),
            (4, "1", &[]),
        ];
        assert_eq!(ends_and_begins(&two, &[]), [(0, 8), (5, 1), (8, 1), (1, 0)]);
        // An `else` that does nothing: the other one asks for itself.
        let none = [
            (0, "!5", &[2, 3][..]),
            (2, "4", &[4]),
            (3, "0", &[4]),
            (4, "1", &[]),
        ];
        assert_eq!(
            ends_and_begins(&none, &[]),
            [(0, 1), (5, 1), (1, 1), (1, 0)]
        );
    }

    #[test]
    fn nothing_is_ahead_where_something_was_called() {
        let blocks = [(0, "!5", &[2][..]), (2, "*4", &[3]), (3, "1", &[])];
        assert_eq!(ends_and_begins(&blocks, &[]), [(0, 4), (4, 0), (1, 0)]);
    }

    #[test]
    fn a_loop_asks_once_a_turn_and_brings_nothing_back() {
        // A question at the top, an `if` and what is behind it.
        let blocks = [
            (0, "!2", &[1][..]),
            (1, "!0", &[2, 9]),
            (2, "6", &[3, 4]),
            (3, "2", &[4]),
            (4, "1", &[1]),
            (9, "3", &[]),
        ];
        let said = ends_and_begins(&blocks, &[(1, 5)]);
        assert_eq!(said, [(0, 0), (0, 0), (7, 1), (3, 1), (1, 0), (3, 0)]);
        // With steps of its own in front of the question it takes the turn's, and the way out
        // gives back what is more than what stands behind.
        let blocks = [(1, "!1", &[2, 9][..]), (2, "6", &[1]), (9, "3", &[])];
        assert_eq!(
            ends_and_begins(&blocks, &[(1, 5)]),
            [(0, 6), (6, 0), (3, 0)]
        );
    }

    #[test]
    fn a_turn_takes_what_it_needs_and_a_return_in_the_middle_asks_for_itself() {
        // The question at the top, and one in the turn whose answer returns.
        let blocks = [
            (1, "!1", &[2, 9][..]),
            (2, "2", &[3, 4]),
            (3, "7", &[]),
            (4, "4", &[1]),
            (9, "3", &[]),
        ];
        assert_eq!(
            ends_and_begins(&blocks, &[(1, 5)]),
            [(0, 6), (6, 4), (7, 0), (4, 0), (3, 0)]
        );
        // In no loop it's the most of the two, and the other way gives back.
        assert_eq!(
            ends_and_begins(&blocks, &[]),
            [(0, 9), (9, 7), (7, 0), (4, 0), (3, 0)]
        );
    }

    #[test]
    fn where_several_would_ask_the_block_does() {
        let blocks = [
            (0, "!0", &[1, 2][..]),
            (1, "!2", &[3]),
            (2, "!2", &[3]),
            (3, "4", &[]),
        ];
        // Both come with what it takes.
        assert_eq!(ends_and_begins(&blocks, &[])[3], (4, 0));
        let blocks = [
            (0, "!0", &[1, 2, 3][..]),
            (1, "!0", &[3]),
            (2, "!2", &[3]),
            (3, "4", &[]),
        ];
        // Two of three don't.
        assert_eq!(ends_and_begins(&blocks, &[])[3], (0, 0));
    }

    #[test]
    fn a_way_that_hardly_any_run_takes_is_not_looked_at() {
        let blocks = [
            (0, "!5", &[1, 2][..]),
            (1, "3", &[4]),
            (2, "~0", &[4]),
            (4, "1", &[]),
        ];
        assert_eq!(
            ends_and_begins(&blocks, &[]),
            [(0, 4), (4, 1), (1, 1), (1, 0)]
        );
    }
}
