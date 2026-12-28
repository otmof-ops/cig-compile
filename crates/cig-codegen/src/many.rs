// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Work on many things that know nothing of each other, by several threads.
//!
//! What a function's machine code is made from is settled before the first of a
//! module's functions is made, so they can be made side by side. What came of them
//! is given back in their own order, and nobody can tell from it how many threads
//! there were.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

/// More than these never pay: what goes before and after is made by one.
const MOST: usize = 8;

/// The stack that a thread makes a function on, as large as a program's first one.
const STACK: usize = 8 << 20;

/// How many may be used ([`use_threads`]).
static ALLOWED: AtomicUsize = AtomicUsize::new(1);

/// Lets this process make a module's functions with up to `most` threads, and never more
/// than eight. The bytes that come out are the same with any number.
///
/// Until somebody says so it is one. Whoever runs the generator knows whether there are
/// processors to spare. To ask the system opens files of it, and `cig-cherry` promises to
/// open none.
pub fn use_threads(most: usize) {
    ALLOWED.store(most, Ordering::Relaxed);
}

/// How many threads to make functions with that have so many instructions of bytecode
/// together: one for each hundred, which take some ten milliseconds and a thread a
/// twentieth of one to start; and no more than there may be.
pub(crate) fn threads(instructions: usize) -> usize {
    let allowed = ALLOWED.load(Ordering::Relaxed).clamp(1, MOST);
    (1 + instructions / 100).min(allowed)
}

/// What `make` makes of each of `all`, in their order, by so many threads.
pub(crate) fn each<T: Send, R: Send>(
    all: Vec<T>,
    threads: usize,
    make: impl Fn(usize, T) -> R + Sync,
) -> Vec<R> {
    let next = Mutex::new(all.into_iter().enumerate());
    let take = || {
        let mut made = Vec::new();
        loop {
            // The lock is held to take the next one, and nothing panics there.
            let one = next.lock().unwrap_or_else(PoisonError::into_inner).next();
            let Some((n, one)) = one else {
                return made;
            };
            made.push((n, make(n, one)));
        }
    };
    let mut made = std::thread::scope(|scope| {
        // A thread that the system doesn't give is work for the others.
        let more = (1..threads).map_while(|_| {
            let thread = std::thread::Builder::new().stack_size(STACK);
            thread.spawn_scoped(scope, take).ok()
        });
        let more: Vec<_> = more.collect();
        let mut made = take();
        for thread in more {
            match thread.join() {
                Ok(some) => made.extend(some),
                Err(panic) => std::panic::resume_unwind(panic),
            }
        }
        made
    });
    made.sort_unstable_by_key(|(n, _)| *n);
    made.into_iter().map(|(_, one)| one).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_comes_back_is_in_order_whoever_made_it() {
        for threads in [0, 1, 2, 3, 8, 40] {
            let made = each((0..200).collect(), threads, |n, one: usize| {
                assert_eq!(n, one);
                if one.is_multiple_of(7) {
                    std::thread::yield_now();
                }
                one * one
            });
            let want: Vec<usize> = (0..200).map(|n| n * n).collect();
            assert_eq!(made, want, "{threads} threads");
        }
        assert_eq!(each(Vec::<u8>::new(), 4, |_, one| one), Vec::<u8>::new());
    }

    #[test]
    fn a_panic_is_the_callers() {
        let made = std::panic::catch_unwind(|| {
            each((0..64).collect(), 4, |_, one: usize| {
                assert!(one != 40, "that one");
                one
            })
        });
        assert!(made.is_err());
    }

    #[test]
    fn there_are_as_many_threads_as_pay_and_no_more_than_somebody_allows() {
        assert_eq!(threads(1_000_000), 1, "nobody has said anything");
        for (allowed, want) in [(0, 1), (1, 1), (3, 3), (8, MOST), (64, MOST)] {
            use_threads(allowed);
            assert_eq!((threads(0), threads(99)), (1, 1), "a small module");
            assert_eq!(threads(1_000_000), want, "{allowed} allowed");
        }
        use_threads(1);
    }
}
