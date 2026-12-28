// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Moves that happen all at once, in an order in which one after the other does
//! the same.
//!
//! Where ways meet and where a call is made, several words go to registers of
//! their own, and what one of them is moved from may be what another is moved to.

use super::loops::Any;

/// `moves` one after the other. `from` is the register that a place is, if it is
/// one, and `register` the place that a register is. Where registers wait for each
/// other in a circle one of them steps aside, to `aside`: that one is of the same
/// kind and in none of the moves.
///
/// Two values that share a register have one word, wherever each of them lies now:
/// both are what one variable held. So a register is moved to once, and not at all
/// where one of its values is there already. It has to be so: a register that waits
/// for two words can stand in two circles, and the second of them would step aside
/// over what the first left there.
pub(super) fn in_order<P: Copy>(
    moves: Vec<(Any, P)>,
    from: impl Fn(&P) -> Option<Any>,
    register: impl Fn(Any) -> P,
    aside: impl Fn(Any) -> Any,
) -> Vec<(Any, P)> {
    // Best where it is already, and a register is better than a word of memory.
    let far = |to: Any, place: &P| match from(place) {
        Some(r) => u8::from(r != to),
        None => 2,
    };
    let mut left: Vec<(Any, P)> = Vec::with_capacity(moves.len());
    for (to, place) in moves {
        match left.iter_mut().find(|(other, _)| *other == to) {
            Some((_, other)) if far(to, &place) < far(to, other) => *other = place,
            Some(_) => {}
            None => left.push((to, place)),
        }
    }
    left.retain(|(to, place)| far(*to, place) != 0);
    let mut order = Vec::with_capacity(left.len() + 1);
    loop {
        // One whose register nobody waits for.
        let waited = |to: Any| left.iter().any(|(_, place)| from(place) == Some(to));
        let one = left
            .iter()
            .position(|(to, place)| from(place).is_some() && !waited(*to));
        if let Some(n) = one {
            order.push(left.swap_remove(n));
            continue;
        }
        // They wait for each other: one of them steps aside.
        let Some((to, _)) = left.iter().find(|(_, place)| from(place).is_some()) else {
            break;
        };
        let to = *to;
        order.push((aside(to), register(to)));
        for (_, place) in &mut left {
            if from(place) == Some(to) {
                *place = register(aside(to));
            }
        }
    }
    // What comes from elsewhere waits for nobody.
    order.append(&mut left);
    order
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A register, or a word of memory.
    #[derive(Clone, Copy, PartialEq, Debug)]
    enum At {
        Register(Any),
        Memory(u8),
    }

    const ASIDE: Any = 4;

    fn order(moves: &[(Any, At)]) -> Vec<(Any, At)> {
        let from = |place: &At| match place {
            At::Register(r) => Some(*r),
            At::Memory(_) => None,
        };
        in_order(moves.to_vec(), from, At::Register, |_| ASIDE)
    }

    /// What four registers have, by the word each begins with: each way to give
    /// four registers words, whichever of them have the same one.
    fn beginnings() -> Vec<[u8; 4]> {
        let mut all = Vec::new();
        for n in 0..256_u32 {
            let words = [0, 1, 2, 3].map(|r| (n >> (2 * r) & 3) as u8);
            // Each new word is the next number: 15 ways are left.
            let mut most = 0;
            let is_next = words.iter().all(|word| {
                let fits = *word <= most;
                most = most.max(word + 1);
                fits
            });
            if is_next {
                all.push(words);
            }
        }
        all
    }

    /// Every set of moves to four registers, from each other and from memory, with
    /// up to two values for each of them.
    #[test]
    fn one_after_the_other_does_what_all_at_once_do() {
        let beginnings = beginnings();
        assert_eq!(beginnings.len(), 15);
        let mut sets = 0;
        for has in &beginnings {
            // Memory has a word that no register has, and one that the first has.
            let word = |place: At| match place {
                At::Register(r) => has[usize::from(r)],
                At::Memory(0) => 9,
                At::Memory(_) => has[0],
            };
            let places = [0, 1, 2, 3]
                .map(At::Register)
                .into_iter()
                .chain([0, 1].map(At::Memory));
            let places: Vec<At> = places.collect();
            // Nothing, one value, or two that have the same word.
            let mut choices: Vec<Vec<At>> = vec![Vec::new()];
            for (n, one) in places.iter().enumerate() {
                choices.push(vec![*one]);
                for two in &places[n + 1..] {
                    if word(*one) == word(*two) {
                        choices.push(vec![*one, *two]);
                    }
                }
            }
            let many = choices.len();
            for n in 0..many.pow(4) {
                let chosen = [0, 1, 2, 3].map(|r| &choices[n / many.pow(r) % many]);
                let mut moves: Vec<(Any, At)> = Vec::new();
                for (to, places) in (0..).zip(chosen) {
                    moves.extend(places.iter().map(|place| (to, *place)));
                }
                // Which one steps aside goes by their order.
                if n % 2 == 1 {
                    moves.reverse();
                }
                let mut now = [has[0], has[1], has[2], has[3], 77];
                let made = order(&moves);
                for (to, place) in &made {
                    now[usize::from(*to)] = match place {
                        At::Register(r) => now[usize::from(*r)],
                        memory => word(*memory),
                    };
                }
                for (to, places) in chosen.iter().enumerate() {
                    let want = places.first().map_or(has[to], |place| word(*place));
                    assert_eq!(
                        now[to], want,
                        "register {to} of {has:?}: {moves:?}, {made:?}"
                    );
                }
                sets += 1;
            }
        }
        assert_eq!(sets, 281_547);
    }

    /// Dense unit 10190681 of the random functions, made small: two circles that
    /// hang together at register 6, which two values go to. The word that waited
    /// aside for register 0 was written over.
    #[test]
    fn a_register_that_two_values_share_is_moved_to_once() {
        let moves = [(0, 2), (2, 7), (6, 1), (1, 6), (6, 0)];
        let moves = moves.map(|(to, from)| (to, At::Register(from)));
        // Registers 0 and 1 have the same word, since both go to register 6.
        let mut now = [10, 10, 12, 13, 0, 15, 16, 17];
        let made = order(&moves);
        for (to, place) in &made {
            let At::Register(r) = place else {
                unreachable!()
            };
            now[usize::from(*to)] = now[usize::from(*r)];
        }
        assert_eq!(
            (now[0], now[1], now[2], now[6]),
            (12, 16, 17, 10),
            "{made:?}"
        );
        assert_eq!(made.len(), 5, "four moves, and one word aside");
    }
}
