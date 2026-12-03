// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2
//! The suite's log while cases are compared side by side (`DIFF_JOBS`):
//! it reads as it does when they are compared one after another. Each
//! case has a place, its number in the order the suite runs the cases.
//! The lines of the first place that has not finished print as they are
//! said; a later place's lines are held, and print together once every
//! place before it has finished. So a long run shows its progress, a
//! case's lines are never mixed with another's, and with one case at a
//! time every line prints the moment it is said.

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

/// Which lines may print now, and the lines that wait. Nothing is
/// printed here: each call hands back the text to print, so the order is
/// checked without a log ([`keeps_the_order`]).
#[derive(Default)]
struct Order {
    /// The place whose lines print as they are said: every place before
    /// it has finished and is printed.
    printing: usize,
    /// What each later place has said so far, and whether it has
    /// finished.
    held: BTreeMap<usize, (String, bool)>,
}

impl Order {
    /// `place` says `text`, a line or several: what prints now.
    fn say(&mut self, place: usize, text: &str) -> String {
        let lines = format!("{text}\n");
        if place == self.printing {
            return lines;
        }
        self.held.entry(place).or_default().0.push_str(&lines);
        String::new()
    }

    /// `place` has said all it will: what prints now. That is nothing
    /// unless `place` was the one printing. Then it is what each place
    /// after it held, up to and with the first one still unfinished,
    /// which prints as it speaks from here on.
    fn finish(&mut self, place: usize) -> String {
        self.held.entry(place).or_default().1 = true;
        let mut now = String::new();
        while let Some((lines, finished)) = self.held.remove(&self.printing) {
            now.push_str(&lines);
            if !finished {
                break;
            }
            self.printing += 1;
        }
        now
    }
}

/// The log every case prints through. The order is settled before a
/// line is printed and the lock is kept while it prints, so two places
/// never print at once, and a worker that panics while printing (a
/// closed pipe) leaves the order sound for the others.
#[derive(Default)]
pub struct Log {
    order: Mutex<Order>,
}

impl Log {
    /// A line, or several, of the case at `place`.
    pub fn say(&self, place: usize, text: &str) {
        let mut order = self.order.lock().unwrap_or_else(PoisonError::into_inner);
        let now = order.say(place, text);
        print!("{now}");
    }

    /// The case at `place` has said all it will.
    pub fn finish(&self, place: usize) {
        let mut order = self.order.lock().unwrap_or_else(PoisonError::into_inner);
        let now = order.finish(place);
        print!("{now}");
    }
}

/// The suite's own check, before it compares anything, that cases which
/// speak and finish out of turn print as they would one after another:
/// the log is what a reader holds a run to, so its order is not left to
/// a run that happens to show it.
pub fn keeps_the_order() {
    let mut order = Order::default();
    let mut printed = String::new();
    // A later place speaks first and is held; the first prints at once.
    printed += &order.say(1, "b1");
    printed += &order.say(0, "a1");
    assert_eq!(printed, "a1\n", "the log printed a later case first");
    // A place that finishes before its turn is still held.
    printed += &order.say(2, "c1\nc2");
    printed += &order.finish(2);
    printed += &order.say(0, "a2");
    assert_eq!(printed, "a1\na2\n", "the log printed a case out of turn");
    // The first finishes: the next one's held lines print, and it prints
    // as it speaks from here on.
    printed += &order.finish(0);
    printed += &order.say(1, "b2");
    assert_eq!(
        printed, "a1\na2\nb1\nb2\n",
        "the log did not move on to the next case"
    );
    // A place that says nothing (5) is passed over, and the places behind
    // a finished one print together, each one's lines kept together.
    printed += &order.say(4, "e1");
    printed += &order.finish(5);
    printed += &order.say(6, "g1");
    printed += &order.say(4, "e2");
    printed += &order.finish(4);
    printed += &order.finish(3);
    assert_eq!(
        printed, "a1\na2\nb1\nb2\n",
        "the log printed past a case that has not finished"
    );
    printed += &order.finish(1);
    assert_eq!(
        printed, "a1\na2\nb1\nb2\nc1\nc2\ne1\ne2\ng1\n",
        "the log did not print the finished cases in their order"
    );
    printed += &order.say(6, "g2");
    printed += &order.finish(6);
    assert_eq!(
        printed, "a1\na2\nb1\nb2\nc1\nc2\ne1\ne2\ng1\ng2\n",
        "the log lost the last case's lines"
    );
    assert!(order.held.is_empty(), "the log still holds lines");
}
