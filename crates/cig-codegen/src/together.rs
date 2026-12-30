// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Which functions begin in their machine code when they are called: one
//! decision for a whole module (decision 0026, "The plan").
//!
//! A call from one body into another is cheap, and one on the bytecode is what
//! it always was. A call that crosses from one to the other costs more than
//! either: the VM makes its way into a body and out of it again, or a body has
//! the runtime make the call. So whether a function pays as machine code hangs
//! on who calls it, and on what it calls.
//!
//! It is found by taking away. At first every function that a body could enter
//! is taken to begin in its machine code. Each is planned with that
//! ([`crate::plan`]), and with how many of its calls come from code that is
//! left to the VM. The ones whose plan does not begin in machine code are out,
//! and whoever calls them or is called by them is planned again. A function that
//! is out stays out, so this comes to an end, and what is left at the end is a
//! set in which each function pays because of the others.

use std::collections::{BTreeMap, BTreeSet};

use crate::plan::WHOLE;

/// A place where one function calls another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Site {
    /// The pc of the call.
    pub(crate) pc: u32,
    /// The function it calls there.
    pub(crate) callee: u32,
    /// How often, as far as anybody knows.
    pub(crate) times: u64,
    /// What becomes of it where it is machine code.
    pub(crate) then: Then,
}

/// What a call is where machine code comes to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Then {
    /// A call: of the function's body, or by the runtime.
    Call,
    /// The function's instructions are there. The calls among them are made
    /// from there.
    Written,
    /// The function runs as a typed entry, or as a few numbers of the caller's,
    /// and so does all it calls.
    Gone,
}

/// What is known of a module's calls before anything is planned.
#[derive(Debug, Clone, Default)]
pub(crate) struct Calls {
    /// The sites of each function.
    pub(crate) sites: BTreeMap<u32, Vec<Site>>,
    /// The calls of each function beside those: a builtin's, or of a value.
    /// They are the VM's.
    pub(crate) others: BTreeMap<u32, u64>,
}

/// What a function's plan is told of the others.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Together {
    /// The functions that begin in their machine code when they are called.
    opened: BTreeSet<u32>,
    /// Of the calls of each function, how many the VM makes, in [`WHOLE`]ths.
    /// Not there: all of them.
    by_vm: BTreeMap<u32, u32>,
    /// And how many of those come from no place that is known to call it: a builtin
    /// calls what it was given, on a frame. Not there: none.
    framed: BTreeMap<u32, u32>,
    /// Once it is settled: the functions each one's machine code enters by
    /// itself ([`enters`]).
    pub(crate) enters: BTreeMap<u32, BTreeSet<u32>>,
}

impl Together {
    /// Whether a call of function `func` enters its machine code.
    pub(crate) fn is_opened(&self, func: u32) -> bool {
        self.opened.contains(&func)
    }

    /// How many of [`WHOLE`] calls of function `func` the VM makes.
    pub(crate) fn by_vm(&self, func: u32) -> u32 {
        self.by_vm.get(&func).copied().unwrap_or(WHOLE)
    }

    /// How many of [`WHOLE`] calls of function `func` a builtin makes.
    pub(crate) fn framed(&self, func: u32) -> u32 {
        self.framed.get(&func).copied().unwrap_or(0)
    }

    /// Note who calls `func`. Whether that is anything new.
    fn says(&mut self, func: u32, (by_vm, framed): (u32, u32)) -> bool {
        let framed = self.framed.insert(func, framed) != Some(framed);
        self.by_vm.insert(func, by_vm) != Some(by_vm) || framed
    }
}

/// What came of planning one function.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Planned {
    /// It begins in its machine code.
    pub(crate) begins: bool,
    /// The pcs of its calls that its machine code makes.
    pub(crate) calls: BTreeSet<u32>,
}

/// Decide it for the functions `can`, which a body could enter. `plan` plans one
/// of the module's functions with what it is told of the others.
pub(crate) fn settle(
    can: BTreeSet<u32>,
    calls: &Calls,
    mut plan: impl FnMut(u32, &Together) -> Planned,
) -> Together {
    // Who calls each.
    let mut callers: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
    for (caller, sites) in &calls.sites {
        for site in sites {
            callers.entry(site.callee).or_default().insert(*caller);
        }
    }
    // To begin with, all of the calls at sites are machine code's.
    let mut made: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
    for (caller, sites) in &calls.sites {
        made.insert(*caller, sites.iter().map(|site| site.pc).collect());
    }
    let mut now = Together {
        by_vm: BTreeMap::new(),
        framed: BTreeMap::new(),
        opened: can,
        enters: BTreeMap::new(),
    };
    // Everybody is planned once: who may begin in machine code, and who calls.
    let mut again: BTreeSet<u32> = now.opened.clone();
    again.extend(calls.sites.keys());
    for func in &again {
        now.says(*func, share_of_the_vm(*func, calls, &callers, &made));
    }
    while let Some(func) = again.pop_first() {
        let came = plan(func, &now);
        // Who has to look again: the callers of one that is out, and the
        // functions it calls from fewer places than before.
        if !came.begins && now.opened.remove(&func) {
            again.extend(callers.get(&func).into_iter().flatten());
        }
        let had = made.entry(func).or_default();
        let lost: BTreeSet<u32> = had.difference(&came.calls).copied().collect();
        if lost.is_empty() {
            continue;
        }
        had.retain(|pc| !lost.contains(pc));
        // And what those call, where their code was a part of this one's.
        let sites = |func: u32| calls.sites.get(&func).into_iter().flatten();
        let mut fewer = BTreeSet::new();
        for site in sites(func).filter(|site| lost.contains(&site.pc)) {
            fewer.insert(site.callee);
            if site.then != Then::Call {
                fewer.extend(sites(site.callee).map(|site| site.callee));
            }
        }
        for callee in fewer {
            let share = share_of_the_vm(callee, calls, &callers, &made);
            if now.says(callee, share) && now.is_opened(callee) {
                again.insert(callee);
            }
        }
    }
    now.enters = enters(calls, &made, &now.opened);
    now
}

/// The functions that each one's machine code enters by itself: those that begin
/// in theirs, at a site it has as machine code, or at one of a function that is
/// written there.
fn enters(
    calls: &Calls,
    made: &BTreeMap<u32, BTreeSet<u32>>,
    opened: &BTreeSet<u32>,
) -> BTreeMap<u32, BTreeSet<u32>> {
    let sites = |func: u32| calls.sites.get(&func).into_iter().flatten();
    let of = |(caller, pcs): (&u32, &BTreeSet<u32>)| {
        let mut to = BTreeSet::new();
        for site in sites(*caller).filter(|site| pcs.contains(&site.pc)) {
            match site.then {
                Then::Call => to.extend(Some(site.callee)),
                Then::Written => to.extend(sites(site.callee).map(|site| site.callee)),
                Then::Gone => {}
            }
        }
        to.retain(|callee| opened.contains(callee));
        (*caller, to)
    };
    made.iter().map(of).collect()
}

/// Where the code of a function runs, in calls of it.
#[derive(Debug, Clone, Copy, Default)]
struct Runs {
    /// All of them.
    all: u128,
    /// The ones where it is written in the caller's body.
    written: u128,
    /// The ones that are gone ([`Then::Gone`]).
    gone: u128,
}

/// How many of [`WHOLE`] calls of `func` the VM makes, with machine code making
/// the ones at the pcs `made` has for each caller, and how many of those a builtin.
/// All of them, and none, where nobody knows of any.
fn share_of_the_vm(
    func: u32,
    calls: &Calls,
    callers: &BTreeMap<u32, BTreeSet<u32>>,
    made: &BTreeMap<u32, BTreeSet<u32>>,
) -> (u32, u32) {
    // The sites that call a function, each with its caller and whether machine
    // code comes to it there.
    let sites_of = |callee: u32| {
        let callers = callers.get(&callee).into_iter().flatten();
        callers.flat_map(move |caller| {
            let by_a_body = |pc: u32| made.get(caller).is_some_and(|pcs| pcs.contains(&pc));
            let sites = calls.sites.get(caller).into_iter().flatten();
            let sites = sites.filter(move |site| site.callee == callee);
            sites.map(move |site| (*caller, site, by_a_body(site.pc)))
        })
    };
    let others = |func: u32| u128::from(calls.others.get(&func).copied().unwrap_or(0));
    let runs_of = |func: u32| {
        let mut runs = Runs {
            all: others(func),
            ..Runs::default()
        };
        for (_, site, native) in sites_of(func) {
            let times = u128::from(site.times);
            runs.all += times;
            match site.then {
                Then::Written if native => runs.written += times,
                Then::Gone if native => runs.gone += times,
                _ => {}
            }
        }
        runs
    };
    let (mut all, mut theirs) = (others(func), others(func));
    for (caller, site, native) in sites_of(func) {
        let runs = runs_of(caller);
        let part = |of: u128| {
            (u128::from(site.times) * of)
                .checked_div(runs.all)
                .unwrap_or(0)
        };
        let written = part(runs.written);
        // Where the caller's code is written into another body, that one makes
        // the call.
        all += written;
        let own = u128::from(site.times).saturating_sub(written + part(runs.gone));
        match (native, site.then) {
            (true, Then::Call) => all += own,
            (true, _) => {}
            (false, _) => {
                all += own;
                theirs += own;
            }
        }
    }
    match all {
        0 => (WHOLE, 0),
        // Any at all is not none.
        _ => (
            (theirs * u128::from(WHOLE)).div_ceil(all) as u32,
            (others(func) * u128::from(WHOLE) / all) as u32,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sites with nothing but where they go, all as often.
    fn calls(of: &[(u32, &[u32])]) -> Calls {
        let sites = of.iter().map(|(caller, callees)| {
            let sites = (10u32..).zip(*callees).map(|(pc, callee)| Site {
                pc,
                callee: *callee,
                times: 1,
                then: Then::Call,
            });
            (*caller, sites.collect())
        });
        Calls {
            sites: sites.collect(),
            others: BTreeMap::new(),
        }
    }

    /// A plan by what a function costs a call as machine code (`native`) and on
    /// the bytecode, a call that crosses costing 100 and any other 10.
    fn weighed(costs: &BTreeMap<u32, (u32, u32)>, all: &Calls, func: u32, t: &Together) -> Planned {
        let (native, interp) = costs[&func];
        let sites = all.sites.get(&func).map_or(&[][..], Vec::as_slice);
        let step = |crosses: bool| if crosses { 100 } else { 10 };
        let cost = |native: bool| -> u32 {
            let calls = sites.iter().map(|s| step(t.is_opened(s.callee) != native));
            let from_vm = t.by_vm(func);
            let came = if native {
                (from_vm * 100 + (WHOLE - from_vm) * 10) / WHOLE
            } else {
                (from_vm * 10 + (WHOLE - from_vm) * 100) / WHOLE
            };
            calls.sum::<u32>() + came
        };
        let begins = func != 0 && native + cost(true) < interp + cost(false);
        let loops = func == 0;
        Planned {
            begins,
            calls: match begins || loops {
                true => sites.iter().map(|s| s.pc).collect(),
                false => BTreeSet::new(),
            },
        }
    }

    fn opened(costs: &[(u32, (u32, u32))], all: &Calls) -> Vec<u32> {
        let costs: BTreeMap<u32, (u32, u32)> = costs.iter().copied().collect();
        let can = costs.keys().copied().filter(|func| *func != 0).collect();
        let settled = settle(can, all, |func, t| weighed(&costs, all, func, t));
        settled.opened.into_iter().collect()
    }

    #[test]
    fn functions_that_pay_a_little_do_so_together() {
        // The top level's loop calls 1, that calls 2, and that calls 3. Each
        // saves less by itself than a crossing costs.
        let chain = calls(&[(0, &[1]), (1, &[2]), (2, &[3])]);
        let costs = [(0, (0, 0)), (1, (20, 40)), (2, (20, 40)), (3, (20, 40))];
        assert_eq!(opened(&costs, &chain), [1, 2, 3]);
        // One that loses a little stays for the sake of the two it is between,
        // and one that loses more than two crossings cost is out. So is the one
        // it calls, which only the VM comes to then. The one that calls it is
        // called from machine code whatever it is itself.
        let dear = |native| [(0, (0, 0)), (1, (20, 40)), (2, (native, 40)), (3, (20, 40))];
        assert_eq!(opened(&dear(150), &chain), [1, 2, 3]);
        assert_eq!(opened(&dear(400), &chain), [1]);
    }

    #[test]
    fn a_function_that_calls_itself_is_mostly_called_by_itself() {
        // Called once from the top level, which has no loop that is machine
        // code, and twice by itself.
        let itself = calls(&[(0, &[1]), (1, &[1, 1])]);
        let costs = BTreeMap::from([(0, (0, 0)), (1, (20, 40))]);
        let plan = |func: u32, t: &Together| match func {
            0 => Planned::default(),
            _ => weighed(&costs, &itself, func, t),
        };
        let settled = settle(BTreeSet::from([1]), &itself, plan);
        assert!(settled.is_opened(1));
        assert_eq!(settled.by_vm(1), WHOLE.div_ceil(3));
    }

    #[test]
    fn whoever_nobody_is_known_to_call_is_called_by_the_vm() {
        let none = calls(&[(1, &[])]);
        let settled = settle(BTreeSet::from([1]), &none, |_, t| {
            assert_eq!(t.by_vm(1), WHOLE);
            Planned {
                begins: true,
                calls: BTreeSet::new(),
            }
        });
        assert!(settled.is_opened(1) && !settled.is_opened(2));
        // Of ten calls six are a builtin's.
        let mut some = calls(&[(0, &[1, 1, 1, 1])]);
        some.others.insert(1, 6);
        let settled = settle(BTreeSet::from([1]), &some, |func, _| Planned {
            begins: true,
            calls: match func {
                0 => (10..14).collect(),
                _ => BTreeSet::new(),
            },
        });
        assert_eq!(settled.by_vm(1), (6 * WHOLE).div_ceil(10));
        assert_eq!(settled.framed(1), 6 * WHOLE / 10);
        // With the four on the bytecode the VM makes all of them, still six on a frame.
        let settled = settle(BTreeSet::from([1]), &some, |func, _| Planned {
            begins: func == 1,
            calls: BTreeSet::new(),
        });
        assert_eq!(
            (settled.by_vm(1), settled.framed(1)),
            (WHOLE, 6 * WHOLE / 10)
        );
    }

    #[test]
    fn a_call_that_is_written_in_place_leaves_the_calls_in_it() {
        // 1 calls 2, which calls 3; and 2 is written into 1. What 2 calls is
        // called from there, by 1's body.
        let mut all = calls(&[(0, &[1]), (1, &[2]), (2, &[3])]);
        let then = |all: &mut Calls, how: Then| {
            all.sites.get_mut(&1).expect("a caller")[0].then = how;
        };
        then(&mut all, Then::Written);
        // 2 has no machine code of its own.
        let plan = |all: &Calls| {
            settle(BTreeSet::from([1, 2, 3]), all, |func, _| Planned {
                begins: func != 2,
                calls: match func {
                    2 => BTreeSet::new(),
                    _ => (10..12).collect(),
                },
            })
        };
        let settled = plan(&all);
        assert_eq!(settled.by_vm(3), 0, "from where 2 is written");
        assert_eq!(settled.by_vm(2), WHOLE, "nobody calls it");
        // One that is gone makes no call at all.
        then(&mut all, Then::Gone);
        assert_eq!(plan(&all).by_vm(3), WHOLE);
        // And with a call of 2 as a call, what it calls is the VM's.
        then(&mut all, Then::Call);
        assert_eq!(plan(&all).by_vm(3), WHOLE);
    }

    #[test]
    fn a_call_of_itself_that_is_written_in_place_is_a_call_in_there() {
        // It is called once from outside, and nine times by itself: at first
        // where its own code stands once more.
        let mut itself = calls(&[(0, &[1]), (1, &[1])]);
        let own = &mut itself.sites.get_mut(&1).expect("its own")[0];
        (own.times, own.then) = (9, Then::Written);
        let settled = settle(BTreeSet::from([1]), &itself, |func, _| Planned {
            begins: true,
            calls: match func {
                0 => BTreeSet::new(),
                _ => BTreeSet::from([10]),
            },
        });
        // Nine tenths of its runs are in that place, and the calls from there
        // are 8.1 of its own body's; one is the VM's.
        assert_eq!(settled.by_vm(1), WHOLE.div_ceil(9));
    }

    #[test]
    fn what_a_plan_gives_back_is_looked_at_once_more_where_it_matters() {
        // 1 calls 2 and 3; 2 is out, so 1 is planned again and 3 is not.
        let all = calls(&[(0, &[1]), (1, &[2, 3])]);
        let mut asked = Vec::new();
        let settled = settle(BTreeSet::from([1, 2, 3]), &all, |func, _| {
            asked.push(func);
            Planned {
                begins: func != 2,
                calls: match func {
                    0 => BTreeSet::from([10]),
                    1 => BTreeSet::from([10, 11]),
                    _ => BTreeSet::new(),
                },
            }
        });
        assert_eq!(asked, [0, 1, 2, 1, 3]);
        let left: Vec<bool> = (1..4).map(|func| settled.is_opened(func)).collect();
        assert_eq!(left, [true, false, true]);
    }
}
