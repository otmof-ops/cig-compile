// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Random programs whose objects have functions that hold them.
//!
//! `self.get = pack() => self.n` makes a ring: the object holds the function, and that holds the
//! object. The runtime counts such holders by themselves, and lets go of the ring as soon as
//! nobody else has the object or one of its functions. So somebody has to have it for as long as
//! any of them runs. Where a function runs in the place of its call it has no frame that would
//! hold it, and only the machine code knows that it isn't through yet.
//!
//! So makers give objects two to five functions that read them, change them, loop over them, make
//! others, call each other, fail, put another function in their own place, or let go of the
//! variable that the object was called through and go on. The objects are used straight from the
//! maker, out of a variable, a list or another object. Their functions are kept when the object
//! is gone, handed on, replaced and taken out, and two objects know each other.
//!
//! `DIFF_RINGS_RANDOM=<seed>:<count>` adds `count` of them from seed `seed`, shrunk like
//! `DIFF_RANDOM`'s when one differs.

use super::gen::Rng;
use super::placed;
use super::Case;

const CAUGHT: &str = "ashtray e {\nexhale e.kind, e.message, e.line\n}";

/// The functions that an object may have beside `get` and `add`, and what they do. `K` is the
/// number of the maker.
const OTHERS: [(&str, &str); 13] = [
    (
        "run",
        "pack(k) {\nroll u = 0\nfor j in 0..k % 9 {\nu += self.n + j\n}\nsnuff u\n}",
    ),
    (
        "pile",
        "pack(k) {\nroll l = []\nfor j in 0..k % 7 {\nl.push([self.n, \"x${j}\"])\n}\nsnuff len(l) + self.n\n}",
    ),
    ("next", "pack(k) => makeK(self.n + k)"),
    ("twice", "pack(k) => self.get() + self.add(k).n"),
    ("own", "pack(k) => self.get"),
    (
        "turns",
        "pack(k) {\nself.get = pack() => k + self.n\nsnuff self.get()\n}",
    ),
    (
        "sheds",
        "pack(k) {\nself.remove(\"turns\")\nself.sheds = null\nsnuff self.n + k\n}",
    ),
    (
        "fails",
        "pack(k) {\nif k % 3 == 1 {\ncough \"no ${self.n}\"\n}\nsnuff self.n\n}",
    ),
    (
        "leaves",
        "pack(k) {\ncur = null\nroll u = 0\nfor j in 0..k % 5 {\nu += self.n * j\n}\nsnuff u + self.n\n}",
    ),
    (
        "swaps",
        "pack(k) {\nstick had = cur\ncur = makeK(k)\nroll u = self.get()\nif had != null {\nu += had.n\n}\nsnuff u\n}",
    ),
    (
        "asks",
        "pack(k) {\nif self?.friend == null {\nsnuff self.n\n}\nsnuff self.friend.n + k\n}",
    ),
    ("size", "pack(k) => [k, k + 1].map(pack(x) => x + self.n)[1]"),
    ("text", "pack(k) => len(\"${self.n} of ${k}\")"),
];

/// The statements of program `seed`: dropping any of the last ones leaves a program.
pub fn program(seed: u64) -> Vec<String> {
    let mut g = Gen {
        rng: Rng::new(seed ^ 0x51C6_0F1E),
        has: Vec::new(),
    };
    let mut out = vec!["roll cur = null".to_string()];
    let makers = 1 + g.rng.below(2);
    for k in 0..makers {
        let maker = g.maker(k);
        out.push(maker);
    }
    for k in 0..1 + g.rng.below(3) {
        out.push(g.work(k));
        for _ in 0..1 + g.rng.below(3) {
            let n = [2, 7, 40, 150][g.rng.below(4) as usize];
            out.push(format!("try {{\nexhale repr(work{k}({n}))\n}} {CAUGHT}"));
        }
        // What is left in the variable that all of them share.
        out.push("exhale cur?.n".to_string());
        if g.rng.chance(60) {
            out.push("cur = null".to_string());
        }
    }
    out
}

/// A random program as a case of the suite.
pub fn random_case(seed: u64, stmts: &[String]) -> Case {
    placed::case(format!("rings-random/{seed}"), stmts)
}

struct Gen {
    rng: Rng,
    /// What the objects of each maker have beside `get` and `add`.
    has: Vec<Vec<&'static str>>,
}

impl Gen {
    fn one_of<'s>(&mut self, of: &[&'s str]) -> &'s str {
        of[self.rng.below(of.len() as u64) as usize]
    }

    fn maker(&mut self, k: u64) -> String {
        let mut out = vec![format!("pull make{k}(n) {{")];
        out.push(
            self.one_of(&[
                "roll self = {}",
                "stick self = {}",
                "stick self = {friend: null}",
            ])
            .to_string(),
        );
        out.push("self.n = n % 1000".to_string());
        if self.rng.chance(30) {
            out.push("self.l = [n]".to_string());
        }
        let get = self.one_of(&[
            "self.get = pack() => self.n",
            "pull get() {\nsnuff self.n\n}\nself.get = get",
        ]);
        out.push(get.to_string());
        let add = self.one_of(&[
            "self.add = pack(k) {\nself.n += k\nsnuff self\n}",
            "pull add(k) {\nself.n = get_it() + k\nsnuff self\n}\nself.add = add",
        ]);
        // One that has captured another function, which has the object.
        if add.contains("get_it") {
            out.push("stick get_it = self.get".to_string());
        }
        out.push(add.to_string());
        let mut has = Vec::new();
        for _ in 0..self.rng.below(4) {
            let (name, does) = OTHERS[self.rng.below(OTHERS.len() as u64) as usize];
            if !has.contains(&name) {
                has.push(name);
                out.push(format!(
                    "self.{name} = {}",
                    does.replace('K', &k.to_string())
                ));
            }
        }
        if self.rng.chance(20) {
            // The functions lie in a map of their own.
            out.push("self.does = {get: self.get, n: n}".to_string());
        }
        out.push("snuff self\n}".to_string());
        self.has.push(has);
        out.join("\n")
    }

    /// An object that is made here, by a maker whose number is given back too.
    fn made(&mut self) -> (usize, String) {
        let k = self.rng.below(self.has.len() as u64) as usize;
        (
            k,
            format!("make{k}({})", self.one_of(&["i", "i + 1", "t", "7"])),
        )
    }

    /// One of the object's functions, called on `on`: what it gives is a number. Of an object
    /// whose maker nobody knows it's one of the two that all of them have.
    fn call(&mut self, on: &str, of: Option<usize>) -> String {
        let k = self.one_of(&["i", "3", "i % 5", "2"]);
        let has = of.map_or(&[][..], |of| &self.has[of]);
        let which = self.rng.below(3 + 2 * has.len() as u64) as usize;
        match (which, which.checked_sub(3).map(|at| has[at / 2])) {
            (0, _) => format!("{on}.get()"),
            (1, _) => format!("{on}.add({k}).n"),
            (_, None) => format!("{on}.add({k}).get()"),
            (_, Some("next")) => format!("{on}.next({k}).get()"),
            (_, Some("own")) => format!("{on}.own({k})()"),
            (_, Some(name)) => format!("{on}.{name}({k})"),
        }
    }

    /// A function with a loop, in which objects come and go.
    fn work(&mut self, k: u64) -> String {
        let (_, first) = self.made();
        let mut out = vec![
            format!("pull work{k}(n) {{\nroll t = 0\nroll i = 0\nroll o = {first}"),
            "roll last = null\nstick kept = []\nstick all = []".to_string(),
            "for turn in 0..n {\ni = turn".to_string(),
        ];
        for n in 0..2 + self.rng.below(4) {
            // (Each statement has names of its own.)
            out.push(self.statement().replace('$', &n.to_string()));
        }
        out.push("t = t % 100000\n}".to_string());
        out.push("snuff [t, o?.n, last?.n, len(kept), len(all)]\n}".to_string());
        out.join("\n")
    }

    /// One statement of the loop. A `$` in a name stands for the statement's number.
    fn statement(&mut self) -> String {
        let (k, made) = self.made();
        let k = Some(k);
        match self.rng.below(23) {
            0..=2 => format!("t += {}", self.call(&made, k)),
            3 | 4 => {
                let (one, two) = (self.call("p$", k), self.call("p$", k));
                format!("stick p$ = {made}\nt += {one}\nt += {two}")
            }
            5 | 6 => format!("o = {made}\nt += {}", self.call("o", k)),
            7 => "o = o.add(1)".to_string(),
            8 => format!("stick f$ = {made}.get\nt += f$() + f$()"),
            9 => {
                let which = self.one_of(&["get", "get", "add"]);
                format!("kept.push({made}.{which})")
            }
            // Long after its object was let go of.
            10 | 11 => "if len(kept) > 3 {\nstick had = kept.remove(i % 3)\ntry {\nt += had()\n} ashtray e {\nt += had(2).n\n}\n}".to_string(),
            12 => format!("stick a$ = {made}\nstick b$ = o\na$.friend = b$\nb$.friend = a$\nt += a$.friend.n + b$.friend.n\nif i % 3 == 0 {{\nb$.friend = null\n}}"),
            13 => {
                let call = self.call("all.pop()", None);
                format!("all.push({made})\nif len(all) > 2 {{\nt += {call}\n}}")
            }
            14 => {
                let call = self.call("all[0]", None);
                format!("all.push({made})\nif len(all) > 4 {{\nall.remove(i % 4)\n}}\nt += {call}")
            }
            15 => "o.get = pack() => i".to_string(),
            16 => "stick at$ = i\nstick it$ = o\nit$.more = pack() => it$.n + at$\nt += it$.more()".to_string(),
            17 => "stick has$ = o\nt += [1, 2].map(pack(x) => x + has$.n)[1]".to_string(),
            18 => format!("last = o\no = {made}\nt += last.n"),
            19 => {
                let call = self.call(&made, k);
                format!("try {{\nt += {call}\n}} ashtray e {{\nt += len(e.message)\n}}")
            }
            20 => {
                let call = self.call("m$.inside", k);
                format!("stick m$ = {{inside: {made}}}\nt += {call}\nm$.inside = null")
            }
            _ => {
                let call = self.call("cur", k);
                format!("cur = {made}\nt += {call}")
            }
        }
    }
}
