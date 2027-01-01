// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Random programs whose lists and maps lead back to themselves.
//!
//! A tree whose nodes name their parent, a list that is walked both ways, a graph, a table whose
//! rows name the table: whoever holds one holds all of it, and it holds itself. No count of holders
//! ever says that such a thing is gone. The runtime writes down who may close a ring, when something
//! is put into it, and looks from time to time who of those is held by nothing but itself
//! (cig-script's decision 0050). Native code asks the two blocks by itself whether it has to say
//! so.
//!
//! Two things can go wrong. A ring that nobody wrote down stays, which a build that counts its
//! values sees ([`super::alive`]). And something can go that the script still has: by one name, in
//! a list, in the middle of a call, by a part of it alone. So these programs make such things in a
//! loop, keep some of them by a part, take them apart and close them again, tie two of them
//! together, and read all of what they have through the links.
//!
//! `DIFF_LINKED_RANDOM=<seed>:<count>` adds `count` of them from seed `seed`, shrunk like
//! `DIFF_RANDOM`'s when one differs.

use super::gen::Rng;
use super::placed;
use super::Case;

const CAUGHT: &str = "ashtray e {\nexhale e.kind, e.message, e.line\n}";

/// Follows the links from `x` for a few steps and reads a number at each: whatever is let go of too
/// early shows here, whichever kind of thing it is.
const SUM: &str = "pull sum(x) {
roll s = x.n
roll at = x
for j in 0..7 {
at = at?.other ?? at?.next ?? at?.up ?? at?.of ?? (at?.to ?? [null])[0]
if at == null {
snuff s
}
s = (s * 3 + at.n + j) % 10007
}
snuff s
}";

/// Ties two things together: whoever has the one has the other.
const TIE: &str = "pull tie(a, b) {
a.peer = b
b.peer = a
snuff a.n + b.n
}";

/// A thing that goes into itself, after which nobody reads it again: its register gives away the only
/// holder that it has, and the ring is closed by the store that does so. By a field that it has and
/// one that it hasn't, by an item, by a key, and by what the runtime does to a list.
const ALONE: &str = "pull either(n) {
if n % 2 == 0 {
snuff [n, n]
}
snuff {n: n, x: null}
}
pull alone(n, how) {
if how == 0 {
stick m = {n: n, x: null}
m.x = m
} else if how == 1 {
stick m = {n: n}
m.y = m
} else if how == 2 {
stick l = [n, n]
l[1] = l
} else if how == 3 {
stick l = [n]
l.push(l)
} else if how == 4 {
stick l = [n]
l.insert(0, l)
} else if how == 5 {
stick l = [n]
l.extend([l])
} else if how == 6 {
stick m = {n: n, l: []}
m.l.insert(0, m)
} else if how == 7 {
stick m = {n: n, l: []}
m.l.push(m)
} else if how == 8 {
stick m = {n: n}
m[\"k${n % 3}\"] = m
} else if how == 9 {
stick a = either(n)
if n % 2 == 0 {
a[0] = a
} else {
a[\"x\"] = a
}
} else if how == 10 {
stick first = {n: n, x: null}
stick l = [first]
first.x = l
} else {
stick m = {n: n, x: null}
stick too = m
too.x = m
}
snuff n + how
}";

/// Something is read on by a part of it, when the last store through its own name has made it hold
/// itself and nothing else has it. Meanwhile the runtime is told of another ring, and of a function,
/// and may look for what nobody can ask for any more.
const READS: &str = "pull reads(n, how) {
roll x = {n: n, v: {n: n % 9, back: null, l: [n]}, k: [[n], {n: 2}]}
stick r = x.v
stick l = r.l
stick k = x.k
if how == 0 {
r.back = x
} else if how == 1 {
k[0] = x
} else if how == 2 {
k.push(x)
} else {
l.insert(0, x)
}
x = null
stick o = {n: n, me: null}
o.me = o
stick f = pack(y) => y + n
stick two = {n: 1, of: [r]}
r.two = two
snuff r.n + l.len() + k.len() + k[1].n + f(1) + r.two.of[0].n
}";

/// What `leaves` puts something into on the way that is seldom taken, and where it lies there.
const KEEPS: [(&str, &str); 2] = [("[null]", "keep[0]"), ("{at: null}", "keep.at")];

/// A part of something is read on that holds itself, after it was taken out of the one thing that had
/// it. On another way, which ends by itself, it was read out of `keep` as well: on the usual one it
/// doesn't hang on that. What `keep` is, which way comes first and what goes is the seed's to choose.
fn leaves(seed: u64) -> String {
    let at = KEEPS[(seed % 2) as usize].1;
    let seldom = format!("{at} = y\nstick w = {at}\nsnuff w.n\n");
    let goes = ["z.f = null", "z.f = {n: 4, g: null}", "z.remove(\"f\")"][(seed / 4 % 3) as usize];
    let usual = format!(
        "{goes}
stick o = {{n: 2, me: null}}
o.me = o
stick others = [{{n: 1000, l: [1, 2]}}, {{n: 2000, l: [3, 4]}}]
snuff x.n + x.l[0] + others[0].n + z.n
"
    );
    let ways = match seed / 2 % 2 {
        0 => format!("if rare {{\n{seldom}}}\n{usual}"),
        _ => format!("if not rare {{\n{usual}}}\n{seldom}"),
    };
    format!(
        "pull inside(n) {{
stick y = {{n: n, g: {{n: n % 7, l: [n]}}, me: null}}
y.me = y
snuff {{n: 1, f: y}}
}}
pull leaves(z, keep, rare) {{
stick y = z.f
stick x = y.g
{ways}}}"
    )
}

/// What makes a thing that holds itself, or leads to many others. `K` is its number, which all of its
/// functions have in their names. What comes back has an `n`, and so has everything that it leads to
/// by a link.
const MAKERS: [&str; 17] = [
    // Two that name each other.
    "pull makeK(n) {
stick a = {n: n % 1000, other: null}
stick b = {n: n % 7, other: a}
a.other = b
snuff a
}",
    // One that names itself, by a field that it didn't have.
    "pull makeK(n) {
stick a = {n: n % 100}
a.next = a
a.all = [a, a]
snuff a
}",
    // A tree whose nodes name their parent when they are made.
    "pull makeK(n) {
stick top = {n: n % 100, up: null, to: []}
for j in 0..2 + n % 4 {
stick one = {n: j, up: top, to: []}
top.to.push(one)
if j % 2 == 0 {
one.to.push({n: n % 5, up: one, to: []})
}
}
snuff top
}",
    // And one whose nodes are told so later. What comes back is a leaf.
    "pull makeK(n) {
stick top = {n: n % 90, to: []}
roll last = top
for j in 0..1 + n % 4 {
stick one = {n: j + 1, to: []}
last.to = last.to + [one]
one.up = last
last = one
}
snuff last
}",
    // A list that is walked both ways.
    "pull makeK(n) {
stick first = {n: n % 50, next: null, back: null}
roll last = first
for j in 0..1 + n % 6 {
stick one = {n: j, next: null, back: last}
last.next = one
last = one
}
snuff first
}",
    // The same, closed: its last one is behind the first.
    "pull makeK(n) {
roll first = null
roll last = null
for j in 0..2 + n % 5 {
stick one = {n: j + n % 11, next: first, back: last}
if last == null {
first = one
one.next = one
} else {
last.next = one
}
first.back = one
last = one
}
snuff last
}",
    // A graph whose nodes know the list that has them all.
    "pull makeK(n) {
stick all = []
for j in 0..2 + n % 5 {
all.push({n: j + n % 9, to: [], of: null})
}
for j in 0..len(all) {
all[j].to.push(all[(j * 3 + 1) % len(all)])
all[j].all = all
}
snuff all[n % len(all)]
}",
    // A table by name whose rows name the table.
    "pull makeK(n) {
stick by = {n: n % 30}
for j in 0..1 + n % 3 {
by[\"k${j}\"] = {n: n % 30 + j, of: by}
}
snuff by.k0
}",
    // The same with about as many names as an object has room for without a table of its own.
    "pull makeK(n) {
stick by = {n: n % 30}
for j in 0..28 + n % 9 {
by[\"k${j}\"] = {n: n % 30 + j, of: by, next: null}
}
for j in 0..3 {
by[\"k${j * 2}\"].next = by[\"k${j * 7 + 3}\"]
by.remove(\"k${j * 6 + 1}\")
}
snuff by.k0
}",
    // A list in itself, with an object beside it.
    "pull makeK(n) {
stick l = [n % 13]
l.push(l)
stick a = {n: n % 13, l: l}
l.push(a)
l[0] = {n: n, next: a}
snuff l[0]
}",
    // An order whose lines name it, with lists of texts and numbers in it.
    "pull makeK(n) {
stick a = {n: n % 70, id: \"o${n}\", lines: [], tags: [\"x\", \"y${n % 3}\"]}
for j in 0..n % 4 {
a.lines.push({n: j, of: a, at: [j, j * 2]})
}
a.next = a.lines.pop() ?? a
snuff a
}",
    // A function between them.
    "pull makeK(n) {
stick a = {n: n % 60}
stick b = {n: n % 8, other: a}
a.asks = pack() => b.n
a.next = b
snuff a
}",
    // One that was read from a text, tied up afterwards.
    "pull makeK(n) {
stick a = json.parse(\"{\\\"n\\\": ${n % 40}, \\\"to\\\": [{\\\"n\\\": 2}, {\\\"n\\\": 3}]}\")
for it in a.to {
it.up = a
}
a.to[0].next = a.to[1]
snuff a
}",
    // A tree that is made from its leaves upward, with no ring in it.
    "pull grownK(n, d) {
stick node = {n: n % 10, to: []}
if d > 0 {
for j in 0..1 + n % 3 {
node.to.push(grownK(n + j, d - 1))
}
}
snuff node
}
pull makeK(n) {
snuff grownK(n, 1 + n % 3)
}",
    // The same, where each names the one it's made for, or hears of it when it's there.
    "pull grownK(n, d, up) {
stick node = {n: n % 10, to: [], up: up}
for j in 0..d {
node.to.push(grownK(n + j, d - 1, node))
}
snuff node
}
pull makeK(n) {
snuff grownK(n, 1 + n % 3, null).to[0]
}",
    "pull grownK(n, d) {
stick node = {n: n % 10, to: []}
for j in 0..d {
stick one = grownK(n + j, d - 1)
node.to.push(one)
one.up = node
}
snuff node
}
pull makeK(n) {
snuff grownK(n, 1 + n % 3).to[0]
}",
    // A list is read out of an object that is being put together, and something is put into it that
    // took it out of there meanwhile, and leads back to it.
    "pull takesK(n, how) {
stick was = cur?.to
if how == 0 and cur != null {
cur.to = [{n: n % 4}]
}
cur = null
snuff {n: n % 20, to: was ?? [], l: [n]}
}
pull makeK(n) {
stick node = {n: n % 10, to: [{n: 3}]}
cur = node
node.to.push(takesK(n, n % 2))
stick last = node.to[node.to.len() - 1]
snuff {n: 5, to: [last, node]}
}",
];

/// The statements of program `seed`: dropping any of the last ones leaves a program.
pub fn program(seed: u64) -> Vec<String> {
    let mut g = Gen {
        rng: Rng::new(seed ^ 0x11_4B_ED),
        makers: 0,
        keep: KEEPS[(seed % 2) as usize].0,
    };
    let mut out = vec![
        "roll cur = null".to_string(),
        SUM.to_string(),
        TIE.to_string(),
        ALONE.to_string(),
        READS.to_string(),
        leaves(seed),
    ];
    g.makers = 1 + g.rng.below(3);
    for k in 0..g.makers {
        let of = g.rng.below(MAKERS.len() as u64) as usize;
        out.push(MAKERS[of].replace("K(", &format!("{k}(")));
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
    placed::case(format!("linked-random/{seed}"), stmts)
}

struct Gen {
    rng: Rng,
    makers: u64,
    /// What `leaves` is given to put something into.
    keep: &'static str,
}

impl Gen {
    fn one_of<'s>(&mut self, of: &[&'s str]) -> &'s str {
        of[self.rng.below(of.len() as u64) as usize]
    }

    /// Something that is made here.
    fn made(&mut self) -> String {
        let k = self.rng.below(self.makers);
        format!("make{k}({})", self.one_of(&["i", "i + 1", "t", "7"]))
    }

    /// A part of `of`, which has all the rest as well.
    fn part(&mut self, of: &str) -> String {
        let (one, two) = match self.rng.below(5) {
            0 => ("next", "other"),
            1 => ("other", "up"),
            2 => ("up", "of"),
            3 => ("of", "next"),
            _ => return format!("({of}?.to ?? [null])[0]"),
        };
        format!("{of}?.{one} ?? {of}?.{two}")
    }

    /// A function with a loop, in which such things come and go.
    fn work(&mut self, k: u64) -> String {
        let first = self.made();
        let mut out = vec![
            format!("pull work{k}(n) {{\nroll t = 0\nroll i = 0\nroll o = {first}"),
            "roll last = null\nstick kept = []\nstick by = {}\nstick pile = [null, null]"
                .to_string(),
            "for turn in 0..n {\ni = turn".to_string(),
        ];
        for n in 0..2 + self.rng.below(5) {
            // (Each statement has names of its own.)
            out.push(self.statement().replace('$', &n.to_string()));
        }
        out.push("t = t % 100000\n}".to_string());
        let tail = self.one_of(&[
            "snuff [t, o?.n, last?.n, len(kept), len(by)]\n}",
            "for it in kept {\nt += sum(it)\n}\nsnuff [t % 100000, sum(o), last?.n]\n}",
        ]);
        out.push(tail.to_string());
        out.join("\n")
    }

    /// One statement of the loop. A `$` in a name stands for the statement's number.
    fn statement(&mut self) -> String {
        let made = self.made();
        match self.rng.below(37) {
            0 | 1 => format!("t += sum({made})"),
            2 | 3 => format!("stick p$ = {made}\nt += p$.n + sum(p$)"),
            4 | 5 => format!("o = {made}\nt += sum(o)"),
            6 => {
                let part = self.part("p$");
                format!("stick p$ = {made}\nlast = {part}\nt += last?.n ?? 1")
            }
            // A part of one that is gone, some turns later.
            7 | 8 => {
                let part = self.part("p$");
                format!("stick p$ = {made}\nstick q$ = {part}\nif q$ != null {{\nkept.push(q$)\n}}\nif len(kept) > 5 {{\nt += sum(kept.remove(i % 4))\n}}")
            }
            9 => format!("kept.push({made})\nif len(kept) > 3 {{\nt += sum(kept.pop()) + sum(kept[0])\n}}"),
            // Two that are tied together, and taken apart now and then.
            10 | 11 => {
                let apart = self.one_of(&["o.peer = null", "p$.peer = null", "o = p$"]);
                format!("stick p$ = {made}\nt += tie(p$, o)\nif i % 3 == 0 {{\n{apart}\n}}")
            }
            12 => format!("stick p$ = {made}\np$.peer = o\nt += p$.peer.n\no.peer = p$\nt += o.peer.n\no.peer = null"),
            // By an index, a key, a place in front, and a list that is made longer.
            13 => "stick l$ = [i, null]\nl$[1] = l$\nt += l$[1][1][0]".to_string(),
            14 => "stick m$ = {n: i}\nm$[\"k${i % 3}\"] = {n: 2, of: m$}\nt += sum(m$[\"k${i % 3}\"])".to_string(),
            15 => "stick c$ = {n: i, l: []}\nc$.l.insert(0, c$)\nc$.l = c$.l + [c$, {n: 1, of: c$}]\nt += len(c$.l) + c$.l[2].of.n".to_string(),
            16 => "stick r$ = {n: i, items: []}\nfor j in 0..3 {\nr$.items.push({n: j, of: r$})\n}\nfor it in r$.items {\nt += it.of.n + it.n\n}".to_string(),
            // Something that fails between the one half and the other.
            17 => format!("stick p$ = {made}\ntry {{\np$.half = o\nif i % 3 == 1 {{\ncough \"no\"\n}}\no.half = p$\nt += sum(o.half)\n}} ashtray e {{\nt += len(e.message)\n}}"),
            // One that all of them lead to.
            18 | 19 => {
                let part = self.one_of(&["cur = p$", "cur = {n: i}", "cur.seen = [p$]"]);
                format!("stick p$ = {made}\nif cur == null {{\ncur = {{n: 0}}\n}}\np$.world = cur\ncur.last = p$\nt += cur.last.world.n\nif i % 7 == 0 {{\n{part}\n}}")
            }
            20 => format!("by[\"b${{i % 4}}\"] = {made}\nby[\"b${{i % 4}}\"].in = by\nt += sum(by[\"b${{i % 4}}\"])"),
            21 => "if by.has(\"b1\") {\nby.b1.next = by.b1\nby.remove(\"b1\")\n}".to_string(),
            22 => format!("stick p$ = {made}\nstick f$ = pack(x) => p$.n + x\np$.does = f$\nt += p$.does(1)"),
            23 => "for it in kept {\nit.near = kept\nt += it.near[0].n\n}".to_string(),
            24 => "if i % 9 == 8 {\nwhile len(kept) > 0 {\nt += kept.pop().n\n}\n}".to_string(),
            // Into itself, and never read again.
            25 | 26 => format!("t += alone(i, {})", self.rng.below(12)),
            27 => format!("t += alone(i, i % 12) + alone(t, {})", self.rng.below(12)),
            28 => {
                let store = self.one_of(&[
                    "m$.x = m$",
                    "m$.x = [m$]",
                    "m$.l.push(m$)",
                    "m$.l.insert(0, m$)",
                    "m$.l = m$.l + [m$]",
                    "m$.y = {n: 1, of: m$}",
                ]);
                format!("stick m$ = {{n: i, x: null, l: []}}\nt += m$.n\n{store}")
            }
            // The first of a chain goes over to another one, and two of them change places.
            29 | 30 => format!("stick p$ = {made}\np$.next = pile[0]\npile[0] = p$\nif i % 3 == 0 {{\nstick top$ = pile[0]\npile[0] = top$.next\ntop$.next = pile[1]\npile[1] = top$\nt += top$.n\n}}"),
            31 => "stick was$ = pile[0]\npile[0] = pile[1]\npile[1] = was$\nt += pile[0]?.n ?? 2".to_string(),
            32 => "stick was$ = pile[i % 2]\npile[i % 2] = null\nif was$ != null {\nwas$.next = null\nt += was$.n\n}".to_string(),
            33 => format!("t += reads(i, {})", self.rng.below(4)),
            34 => format!("stick z$ = inside(i)\nstick k$ = {}\nt += leaves(z$, k$, (i + {}) % 5 == 4) + z$.n + len(k$)", self.keep, self.rng.below(4)),
            35 => format!("last = o\no = {made}\no.was = last\nlast.now = o\nt += o.was.now.n\nif i % 5 == 4 {{\no.was = null\n}}"),
            _ => format!("stick p$ = {made}\nstick c$ = p$.copy()\nc$.next = c$\nt += sum(c$) + sum(p$)"),
        }
    }
}
