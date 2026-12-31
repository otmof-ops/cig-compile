// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! A list for each of many things, and one piece of memory for all of them.
//!
//! Most blocks are entered from one other or from two, and most values are used once. A `Vec` for
//! each is asked for, grown and given back, and that takes longer than whatever is done with it.

use std::ops::Index;

/// Lists that are made all at once, and stay as they are.
#[derive(Clone, Debug)]
pub(super) struct Lists<T> {
    /// Where each one begins in `all`, and last where all of them end.
    from: Vec<u32>,
    all: Vec<T>,
}

impl<T: Copy> Lists<T> {
    /// So many of them. `each` says what goes into which one, and is asked twice: it has to say
    /// the same both times. A list has its own in the order they're said in. `any` is what fills
    /// the memory before that.
    pub fn of(count: usize, any: T, each: impl Fn(&mut dyn FnMut(usize, T))) -> Lists<T> {
        let mut from = vec![0; count + 1];
        each(&mut |list, _| from[list] += 1);
        let mut end = 0;
        for one in &mut from {
            end += std::mem::replace(one, end);
        }
        let mut all = vec![any; end as usize];
        let mut next = from.clone();
        each(&mut |list, one| {
            all[next[list] as usize] = one;
            next[list] += 1;
        });
        Lists { from, all }
    }

    /// How many lists there are.
    pub fn len(&self) -> usize {
        self.from.len() - 1
    }
}

impl<T> Index<usize> for Lists<T> {
    type Output = [T];

    fn index(&self, list: usize) -> &[T] {
        &self.all[self.from[list] as usize..self.from[list + 1] as usize]
    }
}

/// The lists, one after another.
pub(super) struct Each<'a, T> {
    lists: &'a Lists<T>,
    next: usize,
}

impl<'a, T: Copy> Iterator for Each<'a, T> {
    type Item = &'a [T];

    fn next(&mut self) -> Option<&'a [T]> {
        let own = self.next;
        if own == self.lists.len() {
            return None;
        }
        self.next += 1;
        Some(&self.lists[own])
    }
}

impl<'a, T: Copy> IntoIterator for &'a Lists<T> {
    type Item = &'a [T];
    type IntoIter = Each<'a, T>;

    fn into_iter(self) -> Each<'a, T> {
        Each {
            lists: self,
            next: 0,
        }
    }
}

/// Lists that are made one after another, in any order, each of them at once.
#[derive(Clone, Debug)]
pub(super) struct Made<T> {
    of: Vec<(u32, u32)>,
    all: Vec<T>,
}

impl<T: Copy + PartialEq> Made<T> {
    /// So many of them, with nothing in any.
    pub fn new(count: usize) -> Made<T> {
        Made {
            of: vec![(0, 0); count],
            all: Vec::new(),
        }
    }

    /// Make one. `each` says what may go into it, and is given the lists that are there. What is in
    /// it already isn't put into it again.
    pub fn make(&mut self, list: usize, each: impl FnOnce(&mut Making<'_, T>)) {
        let from = self.all.len();
        let mut making = Making {
            of: &self.of,
            all: &mut self.all,
            from,
        };
        each(&mut making);
        self.of[list] = (from as u32, self.all.len() as u32);
    }
}

impl<T> Index<usize> for Made<T> {
    type Output = [T];

    fn index(&self, list: usize) -> &[T] {
        let (from, to) = self.of[list];
        &self.all[from as usize..to as usize]
    }
}

/// The list that is being made.
pub(super) struct Making<'a, T> {
    of: &'a [(u32, u32)],
    all: &'a mut Vec<T>,
    from: usize,
}

impl<T: Copy + PartialEq> Making<'_, T> {
    pub fn add(&mut self, one: T) {
        if !self.all[self.from..].contains(&one) {
            self.all.push(one);
        }
    }

    /// Add those of a list that is there and that `is` says yes to.
    pub fn add_from(&mut self, list: usize, is: impl Fn(T) -> bool) {
        let (from, to) = self.of[list];
        for at in from..to {
            let one = self.all[at as usize];
            if is(one) {
                self.add(one);
            }
        }
    }
}

/// Lists that grow and change. What is in one of them has no order.
#[derive(Clone, Debug)]
pub(super) struct Chains<T> {
    /// For each list what was put into it last, by its number in `all`.
    last: Vec<u32>,
    /// Each with the one that was put into the same list before.
    all: Vec<(T, u32)>,
}

/// There is no other.
const NONE: u32 = u32::MAX;

impl<T: Copy> Chains<T> {
    /// So many of them, with nothing in any.
    pub fn new(count: usize) -> Chains<T> {
        Chains {
            last: vec![NONE; count],
            all: Vec::new(),
        }
    }

    /// One list more.
    pub fn another(&mut self) {
        self.last.push(NONE);
    }

    pub fn put(&mut self, list: usize, one: T) {
        let before = std::mem::replace(&mut self.last[list], self.all.len() as u32);
        self.all.push((one, before));
    }

    pub fn each(&self, list: usize) -> impl Iterator<Item = T> + '_ {
        let at = |at: u32| self.all.get(at as usize).copied();
        std::iter::successors(at(self.last[list]), move |(_, before)| at(*before)).map(|one| one.0)
    }

    /// What is in the list, which has nothing in it from here on.
    pub fn take(&mut self, list: usize) -> Vec<T> {
        let all = self.each(list).collect();
        self.last[list] = NONE;
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_list_has_its_own_in_the_order_they_were_said_in() {
        let said = [(2, 'a'), (0, 'b'), (2, 'c'), (3, 'd'), (2, 'e')];
        let lists = Lists::of(5, ' ', |say| said.iter().for_each(|(n, c)| say(*n, *c)));
        let own: Vec<String> = lists
            .into_iter()
            .map(|list| list.iter().collect())
            .collect();
        assert_eq!(own, ["b", "", "ace", "d", ""]);
        assert_eq!(lists[2], ['a', 'c', 'e']);
        assert_eq!(Lists::of(0, 0, |_| ()).into_iter().count(), 0);
    }

    #[test]
    fn a_list_that_is_made_has_each_once() {
        let mut lists = Made::new(3);
        lists.make(1, |list| [5, 7, 5].into_iter().for_each(|n| list.add(n)));
        lists.make(0, |list| {
            list.add(7);
            list.add_from(1, |n| n != 6);
            list.add(6);
        });
        lists.make(2, |list| list.add_from(0, |n| n != 7));
        assert_eq!(
            (&lists[0], &lists[1], &lists[2]),
            (&[7, 5, 6][..], &[5, 7][..], &[5, 6][..])
        );
    }

    #[test]
    fn a_chain_grows_and_is_taken() {
        let mut chains = Chains::new(2);
        [(0, 1), (1, 2), (0, 3)]
            .into_iter()
            .for_each(|(n, one)| chains.put(n, one));
        chains.another();
        chains.put(2, 9);
        let all = |chains: &Chains<i32>, n| {
            let mut all: Vec<i32> = chains.each(n).collect();
            all.sort_unstable();
            all
        };
        assert_eq!(
            (all(&chains, 0), all(&chains, 1), all(&chains, 2)),
            (vec![1, 3], vec![2], vec![9])
        );
        assert_eq!(chains.take(0).len(), 2);
        assert_eq!(chains.each(0).count(), 0);
        chains.put(0, 4);
        assert_eq!((all(&chains, 0), all(&chains, 1)), (vec![4], vec![2]));
    }
}
