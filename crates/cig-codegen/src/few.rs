// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! A list that mostly has one entry or two, and asks for no memory then.
//!
//! What an instruction writes is asked for again and again in one compile, by nearly everybody
//! who looks at one. It's one register mostly.

use std::fmt;
use std::ops::Deref;

/// How many entries lie in the list itself.
const MOST: usize = 4;

/// Entries in the order they were put in.
#[derive(Clone)]
pub struct Few<T> {
    first: [T; MOST],
    count: usize,
    /// All of them, where there are more than [`MOST`], and none otherwise.
    all: Vec<T>,
}

impl<T: Copy + Default> Default for Few<T> {
    fn default() -> Few<T> {
        Few {
            first: [T::default(); MOST],
            count: 0,
            all: Vec::new(),
        }
    }
}

impl<T: Copy + Default> Few<T> {
    /// One more, behind the others.
    pub fn push(&mut self, entry: T) {
        match self.first.get_mut(self.count) {
            Some(slot) => *slot = entry,
            None => {
                if self.all.is_empty() {
                    self.all.extend(self.first);
                }
                self.all.push(entry);
            }
        }
        self.count += 1;
    }
}

impl<T> Deref for Few<T> {
    type Target = [T];

    fn deref(&self) -> &[T] {
        match self.all.is_empty() {
            true => &self.first[..self.count],
            false => &self.all,
        }
    }
}

impl<T: Copy + Default> FromIterator<T> for Few<T> {
    fn from_iter<I: IntoIterator<Item = T>>(all: I) -> Few<T> {
        let mut few = Few::default();
        all.into_iter().for_each(|entry| few.push(entry));
        few
    }
}

impl<'a, T> IntoIterator for &'a Few<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<T: Copy> IntoIterator for Few<T> {
    type Item = T;
    type IntoIter = Entries<T>;

    fn into_iter(self) -> Entries<T> {
        Entries { of: self, at: 0 }
    }
}

/// The entries of a [`Few`], one after the other.
pub struct Entries<T> {
    of: Few<T>,
    at: usize,
}

impl<T: Copy> Iterator for Entries<T> {
    type Item = T;

    fn next(&mut self) -> Option<T> {
        let entry = self.of.get(self.at).copied()?;
        self.at += 1;
        Some(entry)
    }
}

impl<T: fmt::Debug> fmt::Debug for Few<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As long as it may be, it says what a `Vec` of the same entries says.
    #[test]
    fn it_has_what_was_put_in_however_much_that_is() {
        for count in 0..3 * MOST as u32 {
            let all: Vec<u32> = (0..count).map(|n| n * 7).collect();
            let few: Few<u32> = all.iter().copied().collect();
            assert_eq!(few[..], all[..], "{count}");
            assert_eq!(format!("{few:?}"), format!("{all:?}"));
            let in_the_list = few.all.capacity() == 0;
            assert_eq!(in_the_list, count as usize <= MOST, "{count}");
            assert_eq!(few.clone().into_iter().collect::<Vec<_>>(), all, "{count}");
            assert_eq!(few.iter().rev().count(), all.len());
        }
    }
}
