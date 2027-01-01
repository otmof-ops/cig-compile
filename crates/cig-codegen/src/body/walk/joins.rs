// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Where ways come together: the picture that all of them can be made to fit, and what
//! each does for that.

use super::*;

/// What `what` was before somebody asked what it is ([`Walk::unasked`]).
fn before(unasked: &BTreeMap<usize, What>, what: What) -> What {
    let was = payload(what).and_then(|v| unasked.get(&v.index()));
    was.copied().unwrap_or(what)
}

/// What a way brings to the variables of the head that it comes to.
type Gives = Vec<(Variable, Value)>;

/// The lists of which a way says last where their items lie.
type Last = Vec<(Value, Inside)>;

impl Walk<'_> {
    /// How what the ways to `pc` bring is kept from there on. In a loop's first
    /// block it is also what every turn has to bring back.
    pub(super) fn meet(&mut self, b: &mut Builder, pc: u32, ways: &[Way], turns: bool) -> Head {
        // What the VM brings nobody looked at: it is made what the others are. So is
        // what a second version brings to a loop, and what the short way of a call brings to
        // whatever is behind that: what the call left in its registers' places is there then,
        // and nobody has to ask.
        let of_the_first = |way: &&Way| !way.unseen && !(turns && way.aside) && !way.short;
        let mut own: Vec<&Way> = ways.iter().filter(of_the_first).collect();
        // Another value may come to the same place, so it is a variable's.
        let apart = turns || own.len() < ways.len();
        if own.is_empty() {
            own = ways.iter().filter(|way| !way.unseen).collect();
        }
        if own.is_empty() {
            own = ways.iter().collect();
        }
        let mut writes: BTreeMap<u32, Kinds> = BTreeMap::new();
        let mut reads: BTreeSet<u32> = BTreeSet::new();
        // The registers that a turn makes something for.
        let mut anew: BTreeSet<u32> = BTreeSet::new();
        // And those that it writes more than once: what the first one put there may wait
        // behind the last one. So may what a register had in front of the loop, once a turn
        // has written it.
        let mut twice: BTreeSet<u32> = BTreeSet::new();
        if turns {
            for d in self.turn(pc) {
                let its = typed::writes(d);
                if makes_one(d) {
                    anew.insert(d.a);
                }
                // Of a text or a map the runtime makes a list for the loop, and fills the one
                // of the walk before this one again if that is there.
                if d.op == Op::ITERPREP {
                    anew.insert(d.a + 1);
                }
                for (r, _) in its.regs {
                    if writes.contains_key(&r) {
                        twice.insert(r);
                    }
                    let all = writes.entry(r).or_default();
                    *all = all.or(written_by(self.g, d, r));
                }
                if let Some(above) = its.above {
                    writes.extend((above..self.g.flow.reg_count).map(|r| (r, Kinds::ANY)));
                }
                reads.extend(typed::reads(d, self.g.f));
            }
        }
        // What nobody has looked at yet lies in the frame, and some of it is a constant that
        // the bytecode loaded in front of the loop.
        let unseen = |way: &&Way| way.picture.regs.iter().any(|reg| reg.what == What::Unseen);
        // Between two calls of a builtin's no body leaves. So nothing is guessed there: the head
        // has what the way into the loop is sure of, and the end of a turn asks for that while it
        // still can ([`Walk::asks_for_the_head`]).
        let is_sealed = self.g.is_sealed(pc);
        // Nor may the end of a turn have to leave there to let go of what lies in a place that nobody
        // reads. That nothing does is a guess, and the walk before this one has seen whether it's
        // right ([`Walk::fit`]).
        let was_left = |r: u32| match self.g.seen {
            Some(seen) => seen.left.contains(&(pc, r)),
            None => true,
        };
        let loaded = match turns && !is_sealed && own.iter().any(unseen) {
            true => self.loaded_before(pc),
            false => loaded::Known::new(),
        };
        // Registers that hold the same value have one variable. It is of one kind, the
        // first one's, whatever the guesses say of the others.
        let mut same: Vec<(What, What, Kept)> = Vec::new();
        let mut regs = Vec::with_capacity(self.picture.regs.len());
        // The registers that nobody reads, and whose places may own something; whether a
        // turn may put that there; and whether it writes the register at all.
        let mut left: Vec<(u32, bool, bool)> = Vec::new();
        // Whether each way into a loop can empty the place of a register: what lies there isn't
        // the value itself, if that owns memory and is `read` as this says, nor does the way have
        // to put it there, and nothing that is read was lent it. Then the head has it for empty,
        // if no turn is known to leave anything there, and no turn has to ask.
        //
        // The general version of a loop has none: no walk before this one has seen its turns. And
        // there's none where nobody can leave: who empties a place may be the last holder of
        // something else.
        let seen = self.g.seen;
        let seen = seen.filter(|_| turns && !self.is_general && !is_sealed);
        let seen = seen.map(|seen| &seen.left);
        let can_be_empty = |w: &Self, r: u32, read: Option<Reg>| {
            let is_needed = |way: &Way| {
                let reg = way.picture.regs[r as usize];
                let is_there = |read: Reg| reg.owns && reg.stored || reg.loses_its_holder(r, &read);
                read.is_some_and(is_there) || reg.owns && w.lends(&way.picture, pc, r, &[])
            };
            seen.is_some_and(|seen| !seen.contains(&(pc, r))) && !ways.iter().any(is_needed)
        };
        let mut empty: BTreeSet<u32> = BTreeSet::new();
        let mut sure: Vec<(u32, bool)> = Vec::new();
        let mut either: Vec<u32> = Vec::new();
        let counts = turns.then(|| self.counted_by(pc)).flatten();
        let every = match turns {
            true => self.written_in_every_turn(pc),
            false => Vec::new(),
        };
        for r in 0..self.picture.regs.len() as u32 {
            if self.is_shared(r) {
                regs.push((Reg::found(Kinds::ANY), Kept::Frame));
                continue;
            }
            let all = || own.iter().map(|way| way.picture.regs[r as usize]);
            let first = own[0].picture.regs[r as usize];
            // What only lies in its place for one of those who come into a `finally` may be
            // nothing that anybody reads there ([`Walk::was_run`]).
            let is_unseen = |way: &Way| way.picture.regs[r as usize].what == What::Unseen;
            let begins = self.g.flow.begins_a_finally(pc) && ways.iter().any(is_unseen);
            if begins && self.is_live(pc, r) {
                regs.push((Reg::found(self.starts(pc, r)), Kept::Frame));
                continue;
            }
            let is_written = writes.contains_key(&r);
            let written = writes.get(&r).copied().unwrap_or_default();
            let mut likely = self.meets(pc, r, &own, written);
            let nobody_knows = || {
                own.iter()
                    .all(|way| way.picture.regs[r as usize].what.tag().is_none())
            };
            let is_asked = turns && !is_sealed && !is_written && tag_of(likely).is_none();
            if is_asked && nobody_knows() && self.has_to_be_a_list(pc, r) {
                likely = Kinds::LIST;
                let is_caught = self.turn(pc).any(|d| self.g.flow.catches(d.pc));
                sure.push((r, is_caught));
            }
            // Whether its place may own memory. The way from the VM cleans up what the
            // others don't have.
            // (A number that lies there owns nothing, whatever nobody asked of it. But one of the ways
            // may have something else there, or not know.)
            let has_one = |way: &&Way| way.picture.regs[r as usize].owns;
            let has_more = |way: &Way| {
                let reg = way.picture.regs[r as usize];
                reg.owns && !(reg.stored && way.picture.is_any_number(reg.what))
            };
            let owns = own.iter().any(has_one) && ways.iter().any(has_more);
            if !self.is_live(pc, r) {
                // What all of them know to lie there stays, and lies there still.
                let same = |reg: Reg| (reg.what, reg.stored) == (first.what, first.stored);
                if !apart && first.owns && !first.is_left() && all().all(same) {
                    regs.push((first, Kept::Same));
                    continue;
                }
                let later = is_written && (written == Kinds::default() || may_own(written));
                let later = later || is_sealed && was_left(r);
                if owns || later {
                    left.push((r, later, is_written));
                }
                regs.push((Reg::DEAD, Kept::Frame));
                continue;
            }
            let one = all().all(|reg| reg.what == first.what);
            let steady = one && !is_written;
            let constant = match first.what {
                What::Null => true,
                What::Int(v) | What::Bool(v) | What::Float(v) => self.is_everywhere(v),
                What::Block(value::STR, v) => self.is_everywhere(v),
                _ => false,
            };
            let zero = crate::ir::value(0);
            let looked_at = !turns || reads.contains(&r) || is_written;
            let loaded = match steady && first.what == What::Unseen && looked_at {
                true => loaded.get(&r).and_then(|what| self.made_before(*what)),
                false => None,
            };
            let (what, kept) = if let Some(what) = loaded {
                (what, Kept::Same)
            } else if steady && (constant || !apart && first.what != What::Unseen) {
                (first.what, Kept::Same)
            } else if steady
                && first.what == What::Unseen
                && (!turns || is_sealed || tag_of(likely).is_none() || !looked_at)
            {
                (What::Unseen, Kept::Frame)
            } else if let Some(was) = (!one && !apart)
                .then(|| self.is_one_value(r, &own))
                .flatten()
            {
                (was, Kept::Same)
            } else {
                let tags = || all().map(|reg| reg.what.tag());
                // A division that leaves a rest makes the other kind of number, on a way
                // aside. That is no guess gone wrong: with one kind the body would leave
                // here, and the whole loop would be the VM's.
                let is_number = |kinds: Kinds| {
                    kinds != Kinds::default() && kinds.or(Kinds::NUMBER) == Kinds::NUMBER
                };
                let kinds = |reg: Reg| reg.what.tag().map_or(reg.likely, kinds_with);
                let brings_another = |way: &Way| {
                    let its = kinds(way.picture.regs[r as usize]);
                    way.aside && is_number(its) && its != kinds(first)
                };
                let two = turns && first.what.tag().is_some() && is_number(kinds(first));
                let tag = match steady {
                    true if two && ways.iter().any(brings_another) => None,
                    true if is_sealed => first.what.tag(),
                    true => first.what.tag().or(tag_of(likely)),
                    false if turns => tag_of(likely),
                    false => {
                        let same = first.what.tag();
                        let same = same.filter(|tag| tags().all(|x| x == Some(*tag)));
                        same.or(tag_of(likely))
                    }
                };
                // Two that nobody has looked at may be anything.
                let seen = steady && first.what != What::Unseen && !is_sealed;
                let shared = same.iter().find(|(what, ..)| seen && *what == first.what);
                let shared = shared.map(|(_, is, kept)| (*is, *kept));
                let has = || {
                    self.has_variables(first.what)
                        .filter(|_| steady && !is_sealed)
                };
                let shared = shared.or_else(|| has().map(|kept| (first.what, kept)));
                // A loop's variable is its index where a turn begins, and nobody writes it.
                let index: Option<&(Reg, Kept)> = counts.and_then(|a| match r == a + 3 {
                    true => regs.get(a as usize),
                    false => None,
                });
                let index = index.and_then(|(reg, kept)| match (reg.what, *kept) {
                    (What::Int(_), Kept::One(_)) => Some((reg.what, *kept)),
                    _ => None,
                });
                let shared = shared.or(index.filter(|_| tag == Some(value::INT)));
                // Two registers that have one value on each way, whatever each calls it, have one
                // variable behind that.
                let alike = |(reg, kept): &(Reg, Kept), q: u32| {
                    let has = |way: &&Way, r: u32| way.picture.regs[r as usize].what;
                    let is_kept = match kept {
                        Kept::One(_) => tag.is_some() && reg.what.tag() == tag,
                        Kept::Two(..) => tag.is_none(),
                        Kept::Same | Kept::Frame => false,
                    };
                    is_kept && own.iter().all(|way| has(way, q) == has(way, r))
                };
                let is_looked_at = || all().all(|reg| reg.what != What::Unseen);
                let shared = shared.or_else(|| {
                    let mut before = regs.iter().zip(0u32..).filter(|_| !turns && !steady);
                    let same = before.find(|(reg, q)| alike(reg, *q));
                    same.map(|((reg, kept), _)| (reg.what, *kept))
                        .filter(|_| is_looked_at())
                });
                match (shared, tag) {
                    (Some((is, kept @ Kept::One(_))), Some(_)) => (is, kept),
                    (Some((_, kept @ Kept::Two(..))), None) => (What::Any(zero, zero), kept),
                    (_, Some(value::NULL)) => (What::Null, Kept::Same),
                    (_, Some(tag)) => {
                        let kept = Kept::One(b.declare_var(type_of(tag)));
                        (What::of(tag, zero), kept)
                    }
                    (_, None) => {
                        let two = (b.declare_var(types::I8), b.declare_var(types::I64));
                        (What::Any(zero, zero), Kept::Two(two.0, two.1))
                    }
                }
            };
            if steady && !matches!(kept, Kept::Same | Kept::Frame) {
                same.push((first.what, what, kept));
            }
            // Of what a turn writes the ways into the loop say nothing. The text may.
            let is_known = |way: &Way| {
                let picture = &way.picture;
                picture.is_any_number(picture.regs[r as usize].what)
            };
            let has_a_number = match turns && is_written {
                true => !is_sealed && self.has_a_number(pc, r),
                false => ways.iter().all(is_known),
            };
            let has_a_number = has_a_number && matches!(kept, Kept::Two(..));
            if has_a_number {
                either.push(r);
            }
            // A text that a loop makes longer has to be at home for that, and is there behind it
            // ([`Walk::grows`]). Whoever brings another one puts it there.
            let stored = what.tag() == Some(value::STR) && self.is_growing(pc, r)
                || what == What::Unseen
                || all().all(|reg| reg.stored) && !(turns && is_written);
            // The VM's way has the value itself there, and that is read again. So may any that
            // comes to a loop aside, or from further down in it, where an error is caught.
            let comes_home = turns || ways.iter().any(|way| way.unseen || way.short);
            let is_there = what.may_own() && !has_a_number && comes_home;
            let owns = match (stored, is_there) {
                (true, _) => what.may_own() && !has_a_number,
                (_, true) => true,
                _ => owns,
            };
            // What some were lent for good, others have in its own place, as those have.
            let comes_in = {
                let own = pc..self.loop_end(pc);
                self.g.plan.resumes.iter().any(|at| own.contains(at))
            };
            let for_good = |way: &Way| {
                let reg = &way.picture.regs[r as usize];
                reg.is_lent() && reg.by == By::Always
            };
            let own_place = |reg: Reg| reg.stored || [By::Always, By::Place(r)].contains(&reg.by);
            let by = match !is_written {
                // Nobody has to hold it.
                _ if has_a_number => By::Always,
                true if all().all(|reg| reg.by == first.by) => match first.by {
                    // One that another way brings may be in its own place alone. So is all that
                    // the runtime brings, if it comes in further down in the loop.
                    By::Always if is_there && (comes_in || !ways.iter().all(for_good)) => {
                        By::Place(r)
                    }
                    by => by,
                },
                true if all().all(own_place) => By::Place(r),
                _ => By::Nobody,
            };
            // A turn may leave there what it has put into the register, of whatever kind that
            // is if nobody knows.
            let put_there = is_written && (written == Kinds::default() || may_own(written));
            let is_late = match turns {
                true => put_there && every.get(r as usize) == Some(&true),
                false => all().all(|reg| reg.is_late),
            };
            let mut reg = Reg {
                what,
                null_of: None,
                stored,
                owns,
                likely,
                by,
                // The ways may have other names for it.
                from: None,
                older: None,
                waits: !stored && owns && (put_there || all().any(|reg| reg.has_something())),
                is_late: !stored && owns && is_late,
                counted: false,
                is_new: all().all(|reg| reg.is_new),
            };
            let read = Some(reg).filter(|reg| reg.what.may_own() && !has_a_number);
            if owns && !stored && can_be_empty(self, r, read) {
                empty.insert(r);
                (reg.owns, reg.waits, reg.is_late) = (false, false, false);
                // Its own place lends it on none of the ways. So it's lent for good on all.
                if by == By::Place(r) {
                    reg.by = By::Always;
                }
            }
            regs.push((reg, kept));
        }
        let is_written = |r: u32| turns && writes.contains_key(&r);
        for r in self.lose_their_lender(pc, ways, &mut regs, is_written) {
            empty.remove(&r);
        }
        // Each way lets go of what it has left there. But not where a register that is read
        // may have been lent it, or something from inside of it: that would need a holder
        // of its own then. What a loop's turns lend nobody knows yet. And where a way that
        // is often taken doesn't know what it has there, it would have to look each time.
        //
        // What a loop makes anew in each turn waits for the next one to come to its place.
        // The runtime has room for that one at hand then. If all that a turn made went at
        // its end, it would come and go in heaps, which costs a heap more.
        let lent = turns && regs.iter().any(|(reg, _): &(Reg, Kept)| reg.may_lose_it());
        let is_plain: Vec<bool> = regs.iter().map(|(reg, _)| !reg.what.may_own()).collect();
        for (r, later, is_written) in left {
            let is_left = |way: &&Way| way.picture.regs[r as usize].is_left();
            let lends = |way: &Way| self.lends(&way.picture, pc, r, &is_plain);
            let stays = is_sealed || lent || anew.contains(&r);
            if stays || own.iter().any(is_left) || ways.iter().any(lends) {
                if can_be_empty(self, r, None) {
                    empty.insert(r);
                    continue;
                }
                let mostly = |way: &&Way| {
                    let reg = way.picture.regs[r as usize];
                    reg.owns && !reg.is_seldom_left() && !b.is_cold_block(way.block)
                };
                let likely = match later || own.iter().any(mostly) {
                    true => Kinds::ANY,
                    false => Kinds::NULL,
                };
                let is_older = |way: &&Way| way.picture.regs[r as usize].has_older();
                let has_something = |way: &&Way| way.picture.regs[r as usize].has_something();
                regs[r as usize].0 = Reg {
                    likely,
                    waits: later && twice.contains(&r)
                        || is_written && own.iter().any(has_something)
                        || own.iter().any(is_older),
                    ..Reg::LEFT
                };
            }
        }
        // What is known of a value is so wherever that is, so it's enough if all of them have it.
        // But in a loop that holds only of those that are lists of values for good: some turn may put
        // the first item into any other.
        let mut plain = own[0].picture.plain.clone();
        plain.retain_mut(|known| {
            let is = |way: &Way| way.picture.is_plain(known.block);
            known.for_good = ways.iter().all(|way| is(way) == Some(true));
            known.for_good || !turns && ways.iter().all(|way| is(way).is_some())
        });
        let mut walks = own[0].picture.walks.clone();
        walks.retain(|over| ways.iter().all(|way| way.picture.walks.contains(over)));
        if turns {
            walks.extend(self.goes_over(pc));
            // A way back that has forgotten one asks for its list. That's for a way that the VM came
            // into, and not for every turn: the outer loop asks where its own turn ends.
            let makes_plain = self.may_make_lists_plain(pc);
            walks.retain(|over| {
                let (reg, _) = &regs[over.r as usize];
                let is_a_list = matches!(reg.what, What::Block(value::LIST, _));
                let is_own = over.pc == pc && !is_sealed;
                is_a_list && (is_own || !over.may_be_made_plain || !makes_plain)
            });
        }
        let mut head = Head {
            block: b.create_block(),
            regs,
            sure,
            either,
            maps: Vec::new(),
            lists: Vec::new(),
            plain,
            made_plain: Vec::new(),
            walks,
            items: Vec::new(),
            fields: Vec::new(),
            keys: Vec::new(),
            placed: Vec::new(),
            ups: Vec::new(),
            numbers: Vec::new(),
            read_out: Vec::new(),
            inside: Vec::new(),
            stops: None,
            most: None,
            asked: Vec::new(),
            known: Vec::new(),
            ahead: Vec::new(),
            letters: Vec::new(),
            anew,
            empty,
            shared: Vec::new(),
            unwritten: Vec::new(),
            truths: Vec::new(),
            bytes: Vec::new(),
            innermost: match turns {
                true => self.stays_innermost(pc, ways),
                false => ways.iter().all(|way| way.picture.innermost),
            },
        };
        if turns {
            // Whatever is asked of a list in front of the loop goes by that.
            self.takes_for_values(pc, &own, &writes, &mut head);
            self.keep_known(b, pc, (&own, ways), &writes, &mut head);
            if let Some(a) = counts.filter(|_| !self.is_general && !is_sealed) {
                head.most = self.stops_early(b, pc, a, &head);
            }
        } else {
            head.letters = self.known_letters(b, ways, &head.regs);
        }
        if apart {
            if !turns && !self.is_aside && !is_sealed {
                self.keep_for_the_turn(b, pc, &own, &mut head);
            }
            return head;
        }
        // Ways that parted a moment ago: what they all know is the same values.
        let first = &own[0].picture;
        head.maps = first.maps.clone();
        head.lists = first.lists.clone();
        head.items = first.items.clone();
        head.fields = first.fields.clone();
        head.keys = first.keys.clone();
        head.ups = first.ups.clone();
        head.numbers = first.numbers.clone();
        head.read_out = first.read_out.clone();
        head.inside = first.inside.clone();
        head.stops = first.most.clone();
        for way in &own[1..] {
            let other = &way.picture;
            head.inside.retain(|is| other.inside.contains(is));
            head.stops = head
                .stops
                .filter(|least| other.most.as_ref() == Some(least));
            head.numbers.retain(|tag| other.numbers.contains(tag));
            head.read_out.retain_mut(|out| {
                let same = other.came_from(out.what);
                let same = same.filter(|same| (same.of, same.by) == (out.of, out.by));
                out.lies &= same.is_some_and(|same| same.lies);
                same.is_some()
            });
            head.ups.retain_mut(|up| {
                let is = |x: &&Up| (x.up, x.at) == (up.up, up.at);
                let Some(same) = other.ups.iter().find(is) else {
                    return false;
                };
                if same.holds != up.holds {
                    let tag = same.holds.tag().filter(|tag| up.holds.tag() == Some(*tag));
                    up.holds = tag.map_or(Holds::Nobody, Holds::One);
                }
                true
            });
            head.maps.retain_mut(|map| {
                let is = |x: &&Map| (x.block, x.first, x.word) == (map.block, map.first, map.word);
                let Some(same) = other.maps.iter().find(is) else {
                    return false;
                };
                map.like = map.like.filter(|_| same.like == map.like);
                map.keys = map.keys.filter(|_| same.keys == map.keys);
                true
            });
            head.lists.retain(|list| other.lists.contains(list));
            head.items.retain_mut(|item| {
                let is = |x: &&Item| (x.block, x.index, x.at) == (item.block, item.index, item.at);
                let Some(same) = other.items.iter().find(is) else {
                    return false;
                };
                item.holds = self.by_both(item.holds, same.holds);
                true
            });
            head.fields.retain_mut(|field| {
                let is =
                    |x: &&Field| (x.block, x.name, x.at) == (field.block, field.name, field.at);
                let Some(same) = other.fields.iter().find(is) else {
                    return false;
                };
                field.holds = self.by_both(field.holds, same.holds);
                field.or_nowhere |= same.or_nowhere;
                field.or_none |= same.or_none;
                true
            });
            head.keys.retain_mut(|known| {
                let is = |x: &&Keyed| (x.block, x.key, x.at) == (known.block, known.key, known.at);
                let Some(same) = other.keys.iter().find(is) else {
                    return false;
                };
                known.holds = self.by_both(known.holds, same.holds);
                known.is_there &= same.is_there;
                true
            });
        }
        let is_so = |r: &u32| {
            let (reg, kept) = &head.regs[*r as usize];
            let is_home = reg.stored && reg.owns && !matches!(kept, Kept::Frame);
            is_home && own.iter().all(|way| way.picture.unwritten.contains(r))
        };
        let unwritten = own[0].picture.unwritten.iter().copied();
        head.unwritten = unwritten.filter(is_so).collect();
        head.truths = own[0].picture.truths.clone();
        head.bytes = own[0].picture.bytes.clone();
        for way in &own[1..] {
            head.truths.retain(|told| way.picture.truths.contains(told));
            head.bytes.retain(|known| way.picture.bytes.contains(known));
        }
        let owns = |holds: Holds| holds.what().is_some_and(What::may_own);
        let is_known = head.items.iter().any(|item| owns(item.holds))
            || head.fields.iter().any(|field| owns(field.holds))
            || head.keys.iter().any(|known| owns(known.holds))
            || head.ups.iter().any(|up| owns(up.holds));
        for (r, (reg, kept)) in (0u32..).zip(&head.regs).filter(|_| is_known) {
            let has_its_own = matches!(kept, Kept::One(_) | Kept::Two(..)) && reg.what.may_own();
            if !has_its_own {
                continue;
            }
            let before = |reg: &Reg| reg.null_of.unwrap_or_else(|| self.before_asked(reg.what));
            let mut all = (own.iter()).map(|way| before(&way.picture.regs[r as usize]));
            let one = all.next().filter(|what| what.may_own());
            if let Some(what) = one.filter(|what| all.all(|other| other == *what)) {
                head.shared.push((what, r));
            }
        }
        if !is_sealed {
            head.placed = self.placed_by_each(b, pc, &own, &head);
        }
        if !self.is_aside && !is_sealed {
            self.each_knows_its_own(b, pc, &own, &mut head);
            self.keep_for_the_turn(b, pc, &own, &mut head);
        }
        head
    }

    /// The loop whose turn ends here: from `pc` on nothing but steps that run nobody lead to it.
    fn ends_a_turn(&self, pc: u32) -> Option<u32> {
        let mut at = pc;
        loop {
            let d = self.g.code.get(at as usize).copied().flatten()?;
            let goes = self.g.flow.succs.get(&d.pc)?;
            let is_head = |to: &&u32| **to <= d.pc && self.g.flow.loop_heads.contains(to);
            if let Some(head) = goes.iter().find(is_head) {
                return Some(*head);
            }
            let is_quiet = self.g.flow.is_nothing(&d) || !may_run_others(self.g.f, &d);
            if !is_quiet || goes[..] != [d.pc + d.width] {
                return None;
            }
            at = d.pc + d.width;
        }
    }

    /// Ways come together at the end of a turn, and some of them have run somebody: those have to
    /// say anew what the loop's head knows of its maps and lists. They do so before they come
    /// together, if one way knows it still. So a turn that ran nobody asks for nothing.
    ///
    /// All of it has variables of its own here. The head's are what the turn began with, and a value
    /// that was read from one of them is taken to be there still.
    fn keep_for_the_turn(&self, b: &mut Builder, pc: u32, own: &[&Way], head: &mut Head) {
        let turn = self.ends_a_turn(pc);
        let Some(want) = turn.and_then(|turn| self.heads.get(&turn)) else {
            return;
        };
        // The map or the list in a register: the one of each way, and the one that all have.
        let its = |way: &Way, r: u32| way.picture.regs[r as usize].what.at();
        let one = |r: u32| {
            let what = own[0].picture.regs[r as usize].what;
            let same = |way: &&Way| way.picture.regs[r as usize].what == what;
            what.at().filter(|_| own.iter().all(same))
        };
        // Where an error is caught the registers are whatever lies in their places, and a head that
        // was made of such a way doesn't say that this one has a map or a list.
        let is_one = |head: &Head, r: u32, is: u8| matches!(head.regs[r as usize].0.what, What::Block(tag, _) if tag == is);
        for asked in &want.asked {
            let r = asked.r;
            if !is_one(head, r, asked.is) {
                continue;
            }
            let map = |at: Option<Value>, maps: &[Map]| {
                let is = |map: &Map| Some(map.block) == at && map.like == asked.like;
                maps.iter().any(is)
            };
            let list = |at: Option<Value>, lists: &[List]| {
                let is = |list: &List| Some(list.block) == at && list.form == asked.form;
                lists.iter().any(is)
            };
            let is_a_map = asked.is == value::MAP;
            let by_one = own.iter().any(|way| match is_a_map {
                true => map(its(way, r), &way.picture.maps),
                false => list(its(way, r), &way.picture.lists),
            });
            let by_all = match is_a_map {
                true => map(one(r), &head.maps),
                false => list(one(r), &head.lists),
            };
            if by_one && !by_all && !head.asked.iter().any(|other| other.r == r) {
                head.maps.retain(|map| Some(map.block) != one(r));
                let other = match is_a_map {
                    true => types::I32,
                    false => types::I64,
                };
                head.asked.push(Asked {
                    first: b.declare_var(ADDRESS),
                    other: b.declare_var(other),
                    ..*asked
                });
            }
        }
        for known in &want.known {
            let Whose::Reg(r) = known.of else {
                continue;
            };
            if !is_one(head, r, value::MAP) {
                continue;
            }
            let has = |at: Option<Value>, fields: &[Field], lists: &[List]| {
                let is = |x: &&Field| (Some(x.block), x.name) == (at, known.name);
                let Some(field) = fields.iter().find(is) else {
                    return false;
                };
                let what = field.holds.what();
                let is_there = known.value.is_none() || what.is_some();
                let list = what.and_then(|what| what.at());
                let has_list = |form: Form| {
                    let is = |x: &List| Some(x.block) == list && x.form == form;
                    lists.iter().any(is)
                };
                is_there && known.into.is_none_or(|into| has_list(into.form))
            };
            let by_one = |way: &&Way| has(its(way, r), &way.picture.fields, &way.picture.lists);
            let by_all = has(one(r), &head.fields, &head.lists);
            let again = |other: &Known| (other.of, other.name) == (known.of, known.name);
            if own.iter().any(by_one) && !by_all && !head.known.iter().any(again) {
                let is = |x: &Field| (Some(x.block), x.name) == (one(r), known.name);
                head.fields.retain(|x| !is(x));
                let tag = known.holds.tag().unwrap_or(value::INT);
                head.known.push(Known {
                    at: b.declare_var(ADDRESS),
                    value: known.value.map(|_| b.declare_var(type_of(tag))),
                    into: known
                        .into
                        .map(|into| Inside::of(b, (into.form, into.is_open))),
                    ..*known
                });
            }
        }
        // Where the loop stops has to do with how long the lists are by now.
        let Some(most) = &want.most else {
            return;
        };
        let (mut of, mut same) = (Vec::new(), Vec::new());
        for whose in &most.of {
            let (r, field) = match *whose {
                Whose::Reg(r) => (r, None),
                Whose::Field(n) => match want.known[n].of {
                    Whose::Reg(r) => (r, Some(want.known[n].name)),
                    _ => return,
                },
                Whose::Item(_) => return,
            };
            let anew = match field {
                None => {
                    let is = |asked: &Asked| (asked.r, asked.is) == (r, value::LIST);
                    head.asked.iter().any(is).then_some(Whose::Reg(r))
                }
                Some(name) => {
                    let is = |x: &Known| (x.of, x.name) == (Whose::Reg(r), name);
                    let n = head.known.iter().position(|x| is(x) && x.into.is_some());
                    n.map(Whose::Field)
                }
            };
            if let Some(whose) = anew {
                of.push(whose);
                continue;
            }
            let at = match field {
                None => one(r),
                Some(name) => {
                    let is = |x: &&Field| (Some(x.block), x.name) == (one(r), name);
                    let field = head.fields.iter().find(is);
                    let what = field.and_then(|field| field.holds.what());
                    what.and_then(|what| what.at())
                }
            };
            let form = match field {
                None => want
                    .asked
                    .iter()
                    .find(|asked| asked.r == r)
                    .map(|asked| asked.form),
                Some(name) => {
                    let is = |x: &&Known| (x.of, x.name) == (Whose::Reg(r), name);
                    let into = want.known.iter().find(is).and_then(|x| x.into);
                    into.map(|into| into.form)
                }
            };
            let is = |list: &&List| Some(list.block) == at && Some(list.form) == form;
            let Some(list) = head.lists.iter().find(is) else {
                return;
            };
            same.push(list.len);
        }
        if !of.is_empty() {
            head.stops = None;
            head.most = Some(Most {
                pc: most.pc,
                a: most.a,
                var: b.declare_var(types::I64),
                of,
                same,
                begins: false,
            });
        }
    }

    /// What is read right behind `pc` of an item or of a map, where the ways here know it, each of
    /// its own: by another index, or in another map.
    ///
    /// `if heap[child + 1].n < heap[child].n { child += 1 }` is such a place. What comes next
    /// looks at `heap[child]`, and either way has. One way may not have, and looks at its end:
    /// that is no more code than looking here, and it's looked at for certain.
    fn each_knows_its_own(&self, b: &mut Builder, pc: u32, own: &[&Way], head: &mut Head) {
        let mut written: BTreeSet<u32> = BTreeSet::new();
        // A way has left here before: of a map that isn't the one literal's, say.
        let is_left = self.g.sites.is_left(pc);
        // The registers that got an item since `pc` which the head knows, by its number.
        let mut items: BTreeMap<u32, usize> = BTreeMap::new();
        let mut at = pc;
        while let Some(d) = self.g.code.get(at as usize).copied().flatten() {
            let mut item = None;
            match d.op {
                Op::GETINDEX if !written.contains(&d.b_u) && !written.contains(&d.c) => {
                    item = self.an_item_of_each(b, &d, own, head);
                }
                Op::GETFIELD if is_left => {}
                Op::GETFIELD if !written.contains(&d.b_u) => {
                    self.a_field_of_each(b, &d, Whose::Reg(d.b_u), own, head);
                }
                Op::GETFIELD => {
                    if let Some(n) = items.get(&d.b_u) {
                        self.a_field_of_each(b, &d, Whose::Item(*n), own, head);
                    }
                }
                Op::SETINDEX | Op::SETFIELD => return,
                _ if !self.g.flow.is_nothing(&d) && may_run_others(self.g.f, &d) => return,
                _ => {}
            }
            let its = typed::writes(&d);
            if its.above.is_some() {
                return;
            }
            for (r, _) in its.regs {
                written.insert(r);
                items.remove(&r);
            }
            items.extend(item.map(|n| (d.a, n)));
            let goes = self.g.flow.succs.get(&d.pc);
            if goes.is_none_or(|to| to[..] != [d.pc + d.width]) {
                return;
            }
            at = d.pc + d.width;
        }
    }

    /// `d` reads an item where ways have come together: whether the head knows it from them, and
    /// by which number.
    fn an_item_of_each(
        &self,
        b: &mut Builder,
        d: &DecodedInstr,
        own: &[&Way],
        head: &mut Head,
    ) -> Option<usize> {
        let (list, index) = (d.b_u, d.c);
        let again = |ahead: &Ahead| (ahead.list, ahead.index) == (list, index);
        if let Some(n) = head.ahead.iter().position(again) {
            return Some(n);
        }
        let can_ask = |way: &&Way| {
            let regs = &way.picture.regs;
            let is_a_list = regs[list as usize].what.tag() == Some(value::LIST);
            is_a_list && regs[index as usize].what.tag() == Some(value::INT)
        };
        if !own.iter().all(can_ask) {
            return None;
        }
        let its = |way: &&Way| self.item_in(&way.picture, list, index);
        let all: Vec<Option<Item>> = own.iter().map(its).collect();
        let whats: Vec<Option<What>> = (all.iter())
            .map(|item| item.and_then(|item| item.holds.what()))
            .collect();
        let known = |item: &Option<Item>| item.map(|item| (item.block, item.index));
        let is_one = all.iter().all(|item| known(item) == known(&all[0]));
        let kinds = self.g.leaves(d.pc);
        let expected = match self.is_looked_into(d) {
            true => tag_but_null(kinds),
            false => tag_of(kinds),
        };
        let tag = same_tag(&whats, expected)?;
        if is_one {
            return None;
        }
        let mut var = |of: Type| b.declare_var(of);
        let kept = match tag {
            Some(tag) => Kept::One(var(type_of(tag))),
            None => Kept::Two(var(types::I8), var(types::I64)),
        };
        // A list that all of them have looked into, or all that have the item.
        let behind = self.form_behind(d);
        let form = behind.0;
        let is_known = |(way, what): (&&Way, &Option<What>)| {
            let mut lists = way.picture.lists.iter();
            let is = |list: &List, what: What| what.at() == Some(list.block) && list.form == form;
            what.is_none_or(|what| lists.any(|list| is(list, what)))
        };
        let is_a_list = tag == Some(value::LIST) && own.iter().zip(&whats).all(is_known);
        let at = var(ADDRESS);
        head.ahead.push(Ahead {
            list,
            index,
            likely: tag.map_or(Kinds::ANY, kinds_with),
            at,
            kept,
            form: match Self::all_have_values(own, list) {
                true => Form::Values,
                false => self.form_at(d.pc),
            },
            into: is_a_list.then(|| Inside::of(b, behind)),
            like: None,
            or_second: !self.is_sure(d.pc),
            counts: true,
        });
        Some(head.ahead.len() - 1)
    }

    /// Whether a field or an item of what `d` reads is read right behind it, which is an error if
    /// that is null.
    fn is_looked_into(&self, d: &DecodedInstr) -> bool {
        let mut at = d.pc + d.width;
        while let Some(next) = self.g.code.get(at as usize).copied().flatten() {
            if !matches!(next.op, Op::NOP | Op::STEPS) {
                let is_in = matches!(next.op, Op::GETFIELD | Op::GETINDEX) && next.b_u == d.a;
                return is_in && !self.is_safe(&next);
            }
            at = next.pc + next.width;
        }
        false
    }

    /// `d` reads a field of a map where ways have come together: if they know the literal that
    /// it goes by, and what the field holds, the head does.
    fn a_field_of_each(
        &self,
        b: &mut Builder,
        d: &DecodedInstr,
        of: Whose,
        own: &[&Way],
        head: &mut Head,
    ) {
        let name = self.name(d.c);
        let own_pc = (self.g.function_at(d.pc), self.g.at(d.pc).pc);
        let Some(like) = self.g.reach.record(own_pc.0, own_pc.1) else {
            return;
        };
        let again = |known: &Known| (known.of, known.name) == (of, name);
        if !self.shapes.contains_key(&like) || head.known.iter().any(again) {
            return;
        }
        // The map that each has there: of an item, where it knows that.
        let maps: Vec<Option<What>> = (own.iter())
            .map(|way| self.brought(&way.picture, head, of))
            .collect();
        let is_a_map = |what: &What| what.tag() == Some(value::MAP);
        let has_all = match of {
            Whose::Reg(_) => !maps.contains(&None),
            Whose::Item(n) => tag_of(head.ahead[n].likely) == Some(value::MAP),
            Whose::Field(_) => false,
        };
        if !has_all || !maps.iter().flatten().all(is_a_map) {
            return;
        }
        let what = |(way, map): (&&Way, &Option<What>)| {
            let map = (*map)?;
            if like_in(&way.picture, map) != Some(like) {
                return None;
            }
            let is = |x: &&Field| Some(x.block) == map.at() && x.name == name && !x.or_nowhere;
            way.picture.fields.iter().find(is)?.holds.what()
        };
        let whats: Vec<Option<What>> = own.iter().zip(&maps).map(what).collect();
        let is_one = maps.iter().all(|what| *what == maps[0]);
        let Some(Some(tag)) = same_tag(&whats, tag_of(self.g.leaves(d.pc))) else {
            return;
        };
        if is_one && whats.iter().all(|what| *what == whats[0]) {
            return;
        }
        match of {
            Whose::Item(n) => head.ahead[n].like = Some(like),
            Whose::Reg(r) if head.asked.iter().any(|asked| asked.r == r) => {}
            Whose::Reg(r) => head.asked.push(Asked {
                r,
                is: value::MAP,
                form: Form::Values,
                like: Some(like),
                first: b.declare_var(ADDRESS),
                other: b.declare_var(types::I32),
            }),
            Whose::Field(_) => return,
        }
        head.known.push(Known {
            of,
            name,
            at: b.declare_var(ADDRESS),
            or_nowhere: false,
            or_none: false,
            holds: Holds::This(What::of(tag, crate::ir::value(0))),
            value: Some(b.declare_var(type_of(tag))),
            into: None,
        });
    }

    /// The item that the list in one register has at the index in another, where it is known.
    pub(super) fn item_in(&self, picture: &Picture, list: u32, index: u32) -> Option<Item> {
        let regs = &picture.regs;
        let (What::Block(value::LIST, block), What::Int(index)) =
            (regs[list as usize].what, regs[index as usize].what)
        else {
            return None;
        };
        let is = |item: &&Item| item.block == block && self.is_same(item.index, index);
        picture.items.iter().find(is).copied()
    }

    /// What `picture` has for a map that `head` knows a field of.
    fn brought(&self, picture: &Picture, head: &Head, of: Whose) -> Option<What> {
        match of {
            Whose::Reg(r) => Some(picture.regs[r as usize].what),
            Whose::Item(n) => {
                let ahead = head.ahead.get(n)?;
                self.item_in(picture, ahead.list, ahead.index)?.holds.what()
            }
            Whose::Field(_) => None,
        }
    }

    /// Which registers have their own places for holders in a head that is made of `regs`,
    /// though somebody else lends them what they have on each of the ways.
    ///
    /// A way writes home what the head has there ([`Walk::fit`]), and what lay in that place
    /// goes: the text that `last` has behind `last = s; s = s.slice(0, 7)`, where the new `s` is
    /// in no place yet. On that way `last` gets a holder of its own, and nobody's place lends
    /// it any more. So the head has it at home, and each way puts it there. That may have
    /// something go in its turn, and somebody else be lent that.
    fn lose_their_lender(
        &self,
        pc: u32,
        ways: &[Way],
        regs: &mut [(Reg, Kept)],
        is_written: impl Fn(u32) -> bool,
    ) -> Vec<u32> {
        let mut lost = Vec::new();
        loop {
            let before = lost.len();
            for way in ways {
                let own = &way.picture.regs;
                let is_put_home = |q: &u32| {
                    let (now, (want, kept)) = (&own[*q as usize], &regs[*q as usize]);
                    let has_it = want.stored || matches!(kept, Kept::Frame);
                    let has_it = has_it && want.what != What::Dead;
                    now.owns && !now.stored && (has_it || now.loses_its_holder(*q, want))
                };
                let goes: Vec<u32> = (0..own.len() as u32).filter(is_put_home).collect();
                for r in 0..own.len() as u32 {
                    let want = regs[r as usize].0;
                    let is_lent = own[r as usize].is_lent() && want.is_lent();
                    let may_go = |q: &u32| *q != r && way.picture.may_go_from(*q, r);
                    if is_lent && !is_written(r) && self.is_live(pc, r) && goes.iter().any(may_go) {
                        let home = Reg {
                            stored: true,
                            owns: true,
                            by: By::Nobody,
                            from: None,
                            waits: false,
                            is_late: false,
                            ..want
                        };
                        regs[r as usize].0 = home;
                        lost.push(r);
                    }
                }
            }
            if lost.len() == before {
                return lost;
            }
        }
    }

    /// Whether a register that is read from `pc` on may be lent what lies in the place of
    /// `r`, or something from inside of it. Those that go on as a number or a bool are none
    /// of them (`is_plain`), whatever a way knows of theirs.
    pub(super) fn lends(&self, picture: &Picture, pc: u32, r: u32, is_plain: &[bool]) -> bool {
        let mut read = (0u32..).zip(&picture.regs);
        read.any(|(q, reg)| {
            let is_plain = is_plain.get(q as usize).is_some_and(|is| *is);
            reg.is_lent() && !is_plain && self.is_live(pc, q) && picture.may_go_from(r, q)
        })
    }

    /// Whether a loop that `pc` is in puts something behind the text in register `r`.
    fn is_growing(&self, pc: u32, r: u32) -> bool {
        let is =
            |(grows, (start, end)): &(u32, (u32, u32))| *grows == r && (*start..*end).contains(&pc);
        self.growing.iter().any(is)
    }

    /// The registers whose variable gets a character from every way, each with its byte known
    /// ([`Head::letters`]).
    fn known_letters(
        &self,
        b: &mut Builder,
        ways: &[Way],
        regs: &[(Reg, Kept)],
    ) -> Vec<(u32, Variable, bool)> {
        let mut all = Vec::new();
        for (r, (_, kept)) in regs.iter().enumerate() {
            let byte = |way: &Way| match way.picture.regs[r].what {
                What::Block(value::STR, text) => self.knows_byte(text),
                _ => None,
            };
            let known: Option<Vec<bool>> = ways.iter().map(byte).collect();
            if let (Kept::One(_), Some(sure)) = (kept, known) {
                let byte = b.declare_var(types::I64);
                all.push((r as u32, byte, sure.iter().all(|is| *is)));
            }
        }
        all
    }

    /// Whether the program's text says of register `r` that it has a number all through the loop at
    /// `pc`, be it an int or a float. Then every way to the head makes sure of it, and no turn has to
    /// think of who holds what's in there.
    fn has_a_number(&self, pc: u32, r: u32) -> bool {
        let kinds = self.known_to_start(pc, r);
        !kinds.is_none() && kinds.or(Kinds::NUMBER) == Kinds::NUMBER
    }

    /// What a field holds behind two ways, on which it is `one` and `other`. If that is the
    /// same value, and only one way asked for its kind, it is the value as it was before
    /// anybody asked: without it the next one to read the field would need the place where
    /// it lies, and not every map says that.
    pub(super) fn by_both(&self, one: Holds, other: Holds) -> Holds {
        let unasked = |holds: Holds| match holds {
            Holds::This(what) => Holds::This(self.before_asked(what)),
            holds => holds,
        };
        if one == other {
            return one;
        }
        if unasked(one) == unasked(other) {
            return unasked(one);
        }
        let tag = one.tag().filter(|tag| other.tag() == Some(*tag));
        tag.map_or(Holds::Nobody, Holds::One)
    }

    /// What register `r` has on all of these ways, if that's one value of which some have asked what
    /// it is: as it was before that.
    fn is_one_value(&self, r: u32, ways: &[&Way]) -> Option<What> {
        let mut all = ways.iter().map(|way| way.picture.regs[r as usize].what);
        let was = self.before_asked(all.next()?);
        let is = matches!(was, What::Any(..)) && all.all(|what| self.before_asked(what) == was);
        is.then_some(was)
    }

    /// The registers that have one value on all of these ways, of which each has asked what it is and
    /// was told the same, and calls it by a name of its own since: a float, or a bool.
    pub(super) fn asked_by_all(&self, ways: &[Way]) -> Vec<(u32, u8)> {
        let ways: Vec<&Way> = ways.iter().collect();
        let mut all = Vec::new();
        for r in 0..self.g.flow.reg_count {
            let tag = |way: &&Way| way.picture.regs[r as usize].what.tag();
            let first = ways.first().and_then(tag);
            let Some(one) = first.filter(|tag| matches!(*tag, value::BOOL | value::FLOAT)) else {
                continue;
            };
            if ways.iter().all(|way| tag(way) == first) && self.is_one_value(r, &ways).is_some() {
                all.push((r, one));
            }
        }
        all
    }

    /// The value as it was before anybody asked what it is.
    pub(super) fn before_asked(&self, what: What) -> What {
        before(&self.unasked, what)
    }

    /// Whether all of these ways bring a list in register `r` that they know to be one of values.
    fn all_have_values(own: &[&Way], r: u32) -> bool {
        own.iter().all(|way| {
            let what = way.picture.regs[r as usize].what;
            matches!(what, What::Block(value::LIST, block) if way.picture.is_plain(block).is_some())
        })
    }

    /// The lists that registers hold all through the loop at `pc`, and that it takes for lists of
    /// values where nobody can say how they lie. The head has that made sure of, so no turn asks. A
    /// push asks in every turn otherwise, and so does whoever wants to know how many there are.
    ///
    /// The general version of a loop does so with a list that mostly has floats if it writes to that:
    /// whoever gets there has met whole numbers. And so does a loop with the list that it goes over, if no
    /// record says anything of it.
    ///
    /// Somebody else in the loop may expect numbers of the same list, since the runs had them there. But
    /// then it has none any more. So he goes by this too, whatever register he has it in, and so does
    /// whoever gets one that the ways into the loop know to have values.
    fn takes_for_values(
        &self,
        pc: u32,
        own: &[&Way],
        writes: &BTreeMap<u32, Kinds>,
        head: &mut Head,
    ) {
        let mut readers: BTreeMap<u32, bool> = BTreeMap::new();
        for d in self.turn(pc) {
            let of = match d.op {
                Op::ITERNEXT => Some(d.a + 1),
                Op::GETINDEX => Some(d.b_u),
                Op::SETINDEX => Some(d.a),
                Op::CALLM if is_push(self.g.f, d) => Some(d.a),
                _ => popped_from(self.g.f, d).or_else(|| length_of(self.g.f, d)),
            };
            // A call finds it in a register of its own, where it was put a moment ago.
            let puts = |r: u32| {
                let is_one = |x: &&DecodedInstr| {
                    x.pc < d.pc && typed::writes(x).regs.iter().any(|(of, _)| *of == r)
                };
                let last = self.turn(pc).filter(is_one).last();
                last.filter(|x| x.op == Op::MOV).map_or(r, |x| x.b_u)
            };
            let of = of.map(|r| match writes.contains_key(&r) {
                true => puts(r),
                false => r,
            });
            let Some(r) = of.map(|r| self.copied_from(pc, writes, r)) else {
                continue;
            };
            let is_written = self.is_general && d.op == Op::SETINDEX;
            let is_asked = match d.op {
                _ if is_written => !matches!(self.lies_at(d.pc), Lie::One(_)),
                // A loop that a run came to is seldom recorded from its beginning, and may have been too
                // short for more.
                Op::ITERNEXT if d.pc == pc => {
                    matches!(self.lies_at(pc), Lie::Open | Lie::Unknown)
                }
                Op::CALLM | Op::CALLM_L | Op::CALLB | Op::CALLB_L => self.is_of_values(d.pc),
                _ => self.is_open(d.pc),
            };
            let is_list = |reg: &(Reg, Kept)| matches!(reg.0.what, What::Block(value::LIST, _));
            if !writes.contains_key(&r) && head.regs.get(r as usize).is_some_and(is_list) {
                let is_known = self.form_at(d.pc) != Form::Values && Self::all_have_values(own, r);
                *readers.entry(r).or_default() |= is_asked || is_known;
            }
        }
        let has = |way: &Way, r: u32| self.before_asked(way.picture.regs[r as usize].what);
        let begun = self.begun_with(pc);
        let is_same = |r: u32, q: u32| {
            let both = |way: &&Way| has(way, r) != What::Unseen && has(way, r) == has(way, q);
            r == q || begun == Some((r, q)) || begun == Some((q, r)) || own.iter().all(both)
        };
        let plain = || readers.iter().filter(|(_, is)| **is).map(|(r, _)| *r);
        let is_one = |r: &u32| plain().any(|q| is_same(*r, q));
        head.made_plain = readers.keys().copied().filter(is_one).collect();
        // The list that is made over in front of this loop may be the one that a loop around it goes
        // over. That one asks again where its turn ends.
        if !head.made_plain.is_empty() {
            let is_own = |over: &Over| over.pc == pc;
            head.walks
                .retain(|over| is_own(over) || !over.may_be_made_plain);
        }
        for over in head.walks.iter_mut().filter(|over| over.pc == pc) {
            if head.made_plain.contains(&over.r) {
                (over.form, over.may_be_made_plain) = (Form::Values, false);
            }
        }
    }

    /// The list that the loop at `pc` goes over, if no turn has to ask how it lies. Every way into
    /// the loop asks, or it was asked in front of a builtin's walk ([`Walk::is_no_walk`]).
    ///
    /// Those are lists of which the text says how they lie, or the runs do and no build has left there
    /// for one that lay otherwise. Where no run came by they are taken for lists of values. The
    /// general version of a loop takes any, so every turn of it asks. A walk has one version, and
    /// asks for all but a list that mostly has floats.
    fn goes_over(&self, pc: u32) -> Option<Over> {
        let d = self.instr(pc).ok().filter(|d| d.op == Op::ITERNEXT)?;
        let (lie, is_a_walk) = (self.lies_at(pc), self.g.is_sealed(pc));
        let is_told = match lie {
            Lie::One(_) | Lie::Values | Lie::Unknown => true,
            Lie::Met(_) => is_a_walk || !self.g.sites.is_left(pc),
            Lie::Open => is_a_walk,
            Lie::Mostly(_) => false,
        };
        (is_told && (is_a_walk || !self.is_general)).then(|| Over {
            pc,
            r: d.a + 1,
            form: self.form_at(pc),
            may_be_made_plain: self.g.reach.may_be_made_plain(lie) && !self.has_a_copy(&d),
        })
    }

    /// The register that has the list which the loop at `pc` goes over, and the one that this was in
    /// where the loop began, if the two have one list. Where the VM comes into a loop nobody can see
    /// that in the registers.
    fn begun_with(&self, pc: u32) -> Option<(u32, u32)> {
        let d = self.instr(pc).ok().filter(|d| d.op == Op::ITERNEXT)?;
        let in_front = self.g.code.get(..pc as usize)?.iter().rev().flatten();
        let mut in_front = in_front.filter(|x| x.op != Op::STEPS);
        in_front
            .next()
            .filter(|x| x.op == Op::ITERPREP && x.a == d.a)?;
        let puts = in_front.next().filter(|x| x.op == Op::MOV && x.a == d.a)?;
        (!self.has_a_copy(&d)).then_some((d.a + 1, puts.b_u))
    }

    /// Whether the loop that begins with the `iternext` `d` goes over a copy of its list, which is
    /// nobody else's ([`crate::walked`]).
    fn has_a_copy(&self, d: &DecodedInstr) -> bool {
        let in_front = self.g.code.get(..d.pc as usize).unwrap_or_default();
        let mut in_front = in_front.iter().rev().flatten();
        let part = |x: &DecodedInstr| self.g.one.and_then(|one| one.part(x.pc));
        match part(d) {
            Some(_) => {
                let puts = in_front.find(|x| x.op == Op::MOV && x.a == d.a + 1);
                puts.is_some_and(|x| part(x) == Some(Part::Copied))
            }
            None => {
                let begins = in_front.find(|x| x.op == Op::ITERPREP && x.a == d.a);
                begins.is_some_and(|x| !self.g.flow.begins.contains_key(&x.pc))
            }
        }
    }

    /// Whether some list may be made one of values in a turn of the loop at `pc` by somebody who only
    /// reads it: here, or by whoever runs in between.
    fn may_make_lists_plain(&self, pc: u32) -> bool {
        self.turn(pc).any(|d| {
            let looks = matches!(d.op, Op::ITERNEXT | Op::GETINDEX | Op::SETINDEX)
                || length_of(self.g.f, d).is_some();
            let is_told = match self.lies_at(d.pc) {
                Lie::One(_) | Lie::Met(_) => true,
                Lie::Mostly(_) => d.op != Op::SETINDEX,
                Lie::Values | Lie::Open | Lie::Unknown => false,
            };
            let is_a_part = self.g.one.is_some_and(|one| one.part(d.pc).is_some());
            looks && !is_told && d.pc != pc || !is_a_part && may_run_others(self.g.f, d)
        })
    }

    /// What is known of the lists and maps that registers hold all through the
    /// loop at `pc`, where nothing in it makes anybody forget: it has variables.
    /// Those are for what its `own` ways bring, of all the `ways` that come there.
    fn keep_known(
        &mut self,
        b: &mut Builder,
        pc: u32,
        (own, ways): (&[&Way], &[Way]),
        writes: &BTreeMap<u32, Kinds>,
        head: &mut Head,
    ) {
        // Whoever runs in between may change what is known. This is about the price alone: a
        // way back into the loop reads anew what it has forgotten. So whoever runs where
        // hardly any run comes is nobody. `x.len()` runs somebody where `x` is known to be a
        // map, and seldom is it one.
        let of_a_map = |r: u32, pc: u32| {
            let is = self.starts(pc, r);
            is != Kinds::ANY && is.may_be(Kinds::MAP)
        };
        let part = |d: &DecodedInstr| self.g.one.and_then(|one| one.part(d.pc));
        let runs = |d: &DecodedInstr| {
            // The list that a walk makes is nobody's yet, and each turn knows it.
            if part(d).is_some() {
                return false;
            }
            let of = length_of(self.g.f, d);
            let is_nobody = self.g.flow.is_nothing(d) || crate::alone::is_quiet(self.g.f, d);
            let is_somebody = !is_nobody && may_run_others(self.g.f, d);
            let is_somebody = is_somebody && !self.is_seldom(d.pc);
            is_somebody && of.is_none_or(|r| of_a_map(r, d.pc))
        };
        let mut calls = self.turn(pc).filter(|d| runs(d)).peekable();
        let is_now_and_then = calls.peek().is_some();
        if calls.any(|d| self.is_in_every_turn(pc, d.pc)) {
            return;
        }
        // A turn has left here before: something that the head wanted wasn't so. What a turn may
        // fail to find again isn't wanted any more, and whoever needs it asks. That's where a
        // map's fields lie, and all of it where a turn may run somebody. The items and the length
        // of a list are there for every turn that runs nobody.
        let is_left = self.g.sites.is_left(pc);
        if is_left && is_now_and_then {
            return;
        }
        // A turn that runs somebody says anew what is known, all of it. So there it's only what
        // every turn looks into.
        let straight = match is_now_and_then {
            true => self.straight_on(pc),
            false => u32::MAX,
        };
        // The fields that the loop has something to do with, and the ones it
        // writes; and the registers whose list or map it looks into.
        let mut used: BTreeSet<u32> = BTreeSet::new();
        let mut stored: BTreeSet<u32> = BTreeSet::new();
        // How a list lies the first one says that looks into it.
        let mut into: BTreeMap<u32, u32> = BTreeMap::new();
        for d in self.turn(pc) {
            match d.op {
                Op::SETFIELD => {
                    stored.insert(self.name(d.b_u));
                    used.insert(self.name(d.b_u));
                }
                Op::GETFIELD => {
                    used.insert(self.name(d.c));
                }
                _ => {}
            }
            let of = match (part(d), d.op) {
                // Nothing in a walk writes to the list it is over.
                (Some(Part::Next { .. }), _) => Some(d.a + 1),
                (Some(Part::Gives { .. }), _) => Some(d.a),
                (_, Op::ITERNEXT) => Some(d.a + 1),
                (_, Op::GETFIELD | Op::GETINDEX) => Some(self.copied_from(pc, writes, d.b_u)),
                (_, Op::SETFIELD | Op::SETINDEX) => Some(self.copied_from(pc, writes, d.a)),
                _ => None,
            };
            if let Some(r) = of.filter(|_| d.pc < straight) {
                into.entry(r).or_insert(d.pc);
            }
        }
        for (r, by) in into {
            let what = own[0].picture.regs[r as usize].what;
            let steady = own
                .iter()
                .all(|way| way.picture.regs[r as usize].what == what);
            let is = match head.regs[r as usize].0.what {
                What::Block(is @ (value::LIST | value::MAP), _) => is,
                _ => continue,
            };
            let again = |asked: &Asked| own[0].picture.regs[asked.r as usize].what == what;
            let again = what != What::Unseen && head.asked.iter().any(again);
            if writes.contains_key(&r) || !steady || again {
                continue;
            }
            let like = |way: &&Way| {
                let maps = &way.picture.maps;
                let of = maps
                    .iter()
                    .find(|x| what == What::Block(value::MAP, x.block));
                of.and_then(|x| x.like)
            };
            let first = own.first().and_then(like);
            let like = first.filter(|_| own.iter().all(|way| like(way) == first));
            // One that the loop may give a key it hasn't got has another shape in the turns
            // behind that. The head would wait for the literal's in each of them, and the
            // body would leave there. So nothing more is known of it than where its values
            // lie, which every way back says anew. Nor is more where nobody can leave.
            let grows = like.is_some_and(|at| self.may_grow(pc, at));
            let grows = grows || is_left || self.g.is_sealed(pc);
            let form = match self.g.one.and_then(|one| one.part(by)) {
                // The list that a walk makes.
                Some(Part::Gives { filters, call }) => self.filled_as(call, filters),
                _ if head.made_plain.contains(&r) => Form::Values,
                _ => self.form_at(by),
            };
            let (first, other) = match is {
                value::LIST => self.variables_of_a_list(b, own, (what, form)),
                _ => (b.declare_var(ADDRESS), b.declare_var(types::I32)),
            };
            head.asked.push(Asked {
                r,
                is,
                form,
                like: like.filter(|_| !grows),
                first,
                other,
            });
            if grows {
                continue;
            }
            let What::Block(_, block) = what else {
                continue;
            };
            for field in own[0].picture.fields.iter().filter(|x| x.block == block) {
                let is = |x: &Field| (x.block, x.name, x.at) == (block, field.name, field.at);
                let by_all = own.iter().all(|way| way.picture.fields.iter().any(is));
                let some = |says: &dyn Fn(&Field) -> bool| {
                    let mut of = own.iter().flat_map(|way| &way.picture.fields);
                    of.any(|x| is(x) && says(x))
                };
                let or_nowhere = some(&|x| x.or_nowhere);
                let or_none = some(&|x| x.or_none);
                if !by_all || !used.contains(&field.name) {
                    continue;
                }
                let holds = own.iter().map(|way| {
                    let of = way.picture.fields.iter().find(|x| is(x));
                    of.map_or(Holds::Nobody, |x| x.holds)
                });
                let holds: Vec<Holds> = holds.collect();
                let same = holds.iter().all(|x| *x == field.holds);
                let kinds = self.g.reach.name(self.named(field.name));
                let likely = tag_of(kinds);
                // A number that may be of either kind was taken for one in front of the loop, and
                // has the other on a way aside. That is no guess gone wrong, and that way would
                // leave here if the head had it for one kind.
                let brings_another = |way: &Way| {
                    let mut its = way.picture.fields.iter();
                    let its = its.find(|x| (x.block, x.name) == (block, field.name));
                    way.aside && its.and_then(|x| x.holds.tag()) != field.holds.tag()
                };
                let is_either = kinds.or(Kinds::NUMBER) == kinds;
                let is_either = is_either && ways.iter().any(brings_another);
                let is_kept = same && !stored.contains(&field.name) && !is_either;
                let holds = match field.holds {
                    Holds::This(what) if is_kept && what.tag().is_some() => Holds::This(what),
                    _ => likely.map_or(Holds::Nobody, Holds::One),
                };
                let value = match holds {
                    Holds::This(What::Null) => None,
                    Holds::This(what) => what.tag().map(|tag| b.declare_var(type_of(tag))),
                    _ => None,
                };
                head.known.push(Known {
                    of: Whose::Reg(r),
                    name: field.name,
                    at: b.declare_var(ADDRESS),
                    or_nowhere,
                    or_none,
                    holds,
                    value,
                    into: None,
                });
            }
        }
        if !self.g.is_sealed(pc) {
            self.read_ahead(b, pc, writes, head);
            self.fields_ahead(b, pc, writes, &stored, head);
        }
    }

    /// The register that `r` is a copy of all through the loop at `pc`, which `writes` those: a
    /// function that is called in place has its arguments in registers of its own. It's `r` where
    /// it's no copy, or one of another in some turns.
    fn copied_from(&self, pc: u32, writes: &BTreeMap<u32, Kinds>, r: u32) -> u32 {
        if !writes.contains_key(&r) {
            return r;
        }
        let write = |d: &&DecodedInstr| typed::writes(d).regs.iter().any(|(of, _)| *of == r);
        let mut from = None;
        for d in self.turn(pc).filter(write) {
            if d.op != Op::MOV || writes.contains_key(&d.b_u) || from.is_some_and(|x| x != d.b_u) {
                return r;
            }
            from = Some(d.b_u);
        }
        from.unwrap_or(r)
    }

    /// Where the code that is run without a question from `pc` on ends.
    fn straight_on(&self, pc: u32) -> u32 {
        let mut at = pc;
        while let Some(d) = self.g.code.get(at as usize).copied().flatten() {
            at = d.pc + d.width;
            let goes = self.g.flow.succs.get(&d.pc);
            if goes.is_none_or(|to| to[..] != [at]) {
                break;
            }
        }
        at
    }

    /// The registers that every turn of the loop at `head` writes, whichever way it goes, by
    /// their numbers.
    fn written_in_every_turn(&self, head: u32) -> Vec<bool> {
        let none = vec![false; self.g.flow.reg_count as usize];
        let own = head..self.loop_end(head);
        // What every way to an instruction has written. All of them lead down the code, but for the
        // ones of loops in there: what those bring, the way into them had as well.
        let mut before = BTreeMap::from([(head, none.clone())]);
        let mut every: Option<Vec<bool>> = None;
        let both = |all: &mut Vec<bool>, more: &[bool]| {
            let each = all.iter_mut().zip(more);
            each.for_each(|(all, more)| *all &= *more);
        };
        for d in self.turn(head) {
            let Some(written) = before.remove(&d.pc) else {
                continue;
            };
            let above = typed::writes(d).above.unwrap_or(u32::MAX);
            for to in self.g.flow.succs.get(&d.pc).into_iter().flatten() {
                let mut written = written.clone();
                let on_way = typed::written_on(d, *to).into_iter();
                for r in on_way.chain(above..self.g.flow.reg_count) {
                    if let Some(is) = written.get_mut(r as usize) {
                        *is = true;
                    }
                }
                let there = match *to == head {
                    true => every.as_mut(),
                    false => before.get_mut(to),
                };
                match there {
                    Some(there) => both(there, &written),
                    None if *to == head => every = Some(written),
                    None if own.contains(to) && *to > d.pc => {
                        before.insert(*to, written);
                    }
                    None => {}
                }
            }
        }
        every.unwrap_or(none)
    }

    /// Whether no turn of the loop at `head` goes past the instruction at `pc`.
    fn is_in_every_turn(&self, head: u32, pc: u32) -> bool {
        let own = head..self.loop_end(head);
        let (mut seen, mut open) = (BTreeSet::from([pc]), vec![head]);
        while let Some(at) = open.pop() {
            if at == pc || !seen.insert(at) {
                continue;
            }
            for to in self.g.flow.succs.get(&at).into_iter().flatten() {
                if *to == head {
                    return false;
                }
                if own.contains(to) {
                    open.push(*to);
                }
            }
        }
        true
    }

    /// The fields that every turn of the loop at `pc` reads, of maps that the head knows, where
    /// the loop writes none of that name. A list that lies in one is looked into there as well.
    ///
    /// Whoever comes back from a call that may have written it reads it again.
    fn fields_ahead(
        &self,
        b: &mut Builder,
        pc: u32,
        writes: &BTreeMap<u32, Kinds>,
        stored: &BTreeSet<u32>,
        head: &mut Head,
    ) {
        let mut at = pc;
        while let Some(d) = self.g.code.get(at as usize).copied().flatten() {
            if d.op == Op::GETFIELD {
                let of = self.copied_from(pc, writes, d.b_u);
                self.a_field_ahead(b, pc, (&d, of), stored, head);
            }
            let goes = self.g.flow.succs.get(&d.pc);
            if goes.is_none_or(|to| to[..] != [d.pc + d.width]) {
                return;
            }
            at = d.pc + d.width;
        }
    }

    fn a_field_ahead(
        &self,
        b: &mut Builder,
        pc: u32,
        (d, r): (&DecodedInstr, u32),
        stored: &BTreeSet<u32>,
        head: &mut Head,
    ) {
        let (of, name) = (Whose::Reg(r), self.name(d.c));
        let by = (self.g.function_at(d.pc), self.g.at(d.pc).pc);
        let Some(like) = self.g.reach.record(by.0, by.1) else {
            return;
        };
        if stored.contains(&name) || !self.shapes.contains_key(&like) || self.may_grow(pc, like) {
            return;
        }
        // One that is null where a list or a map is looked into is an error in the first turn.
        let kinds = self.g.leaves(d.pc);
        let tag = match self.is_looked_into(d) {
            true => tag_but_null(kinds),
            false => tag_of(kinds),
        };
        let Some(tag) = tag.filter(|tag| *tag != value::NULL) else {
            return;
        };
        let mut asked = head.asked.iter_mut();
        let Some(asked) = asked.find(|asked| (asked.r, asked.is) == (r, value::MAP)) else {
            return;
        };
        if asked.like.is_some_and(|other| other != like) {
            return;
        }
        let into = (tag == value::LIST).then(|| Inside::of(b, self.form_behind(d)));
        let it = Known {
            of,
            name,
            at: b.declare_var(ADDRESS),
            or_nowhere: false,
            or_none: false,
            holds: Holds::This(What::of(tag, crate::ir::value(0))),
            value: Some(b.declare_var(type_of(tag))),
            into,
        };
        match head.known.iter_mut().find(|x| (x.of, x.name) == (of, name)) {
            // The ways here say what it holds, or a read in front of this one, whose guess may be
            // another. Then this one leaves: there is no list to look into.
            Some(known) if known.value.is_some() => {
                let into = into.filter(|_| known.holds.tag() == Some(value::LIST));
                known.into = known.into.or(into);
            }
            Some(known) => *known = it,
            None => head.known.push(it),
        }
        asked.like = Some(like);
    }

    /// The items that every turn of the loop at `pc` reads, of lists that the head knows and by
    /// indexes that the loop leaves alone, where nothing in it writes to a list.
    fn read_ahead(&self, b: &mut Builder, pc: u32, writes: &BTreeMap<u32, Kinds>, head: &mut Head) {
        if self.turn(pc).any(|d| d.op == Op::SETINDEX) {
            return;
        }
        // A list that has no such item is an error in the turn, and no guess that failed. But if
        // a `try` takes errors in here there's a next turn, and it would leave as this one.
        let is_caught = self.turn(pc).any(|d| self.g.flow.catches(d.pc));
        let mut at = pc;
        while let Some(d) = self.g.code.get(at as usize).copied().flatten() {
            let is_list = |asked: &Asked| asked.r == d.b_u && asked.is == value::LIST;
            let is_int = |r: u32| {
                let it = head.regs.get(r as usize);
                it.is_some_and(|(reg, _)| reg.what.tag() == Some(value::INT))
            };
            let again = |ahead: &Ahead| (ahead.list, ahead.index) == (d.b_u, d.c);
            // Where a turn has left at the head it may have been for an item that the list hasn't
            // got, and that no turn reads.
            let is_read = !self.g.sites.is_left(pc) || self.g.sites.has_met(d.pc);
            // Nobody can read one in front of the loop that may not lie as it's expected to.
            let is_read = is_read && self.is_said(d.pc);
            if d.op == Op::GETINDEX
                && is_read
                && head.asked.iter().any(is_list)
                && !writes.contains_key(&d.c)
                && is_int(d.c)
                && !head.ahead.iter().any(again)
            {
                let likely = self.g.leaves(d.pc);
                let tag = tag_of(likely).filter(|tag| *tag != value::NULL);
                let mut var = |of: Type| b.declare_var(of);
                let kept = match tag {
                    Some(tag) => Kept::One(var(type_of(tag))),
                    None => Kept::Two(var(types::I8), var(types::I64)),
                };
                let at = var(ADDRESS);
                let is_list = tag == Some(value::LIST);
                let into = is_list.then(|| Inside::of(b, self.form_behind(&d)));
                let mut asked = head.asked.iter();
                let asked = asked.find(|asked| (asked.r, asked.is) == (d.b_u, value::LIST));
                let form = match asked {
                    Some(asked) => asked.form,
                    None if head.made_plain.contains(&d.b_u) => Form::Values,
                    None => self.form_at(d.pc),
                };
                head.ahead.push(Ahead {
                    list: d.b_u,
                    index: d.c,
                    likely,
                    at,
                    kept,
                    form,
                    into,
                    like: None,
                    or_second: false,
                    counts: is_caught,
                });
            }
            let goes = self.g.flow.succs.get(&d.pc);
            if goes.is_none_or(|to| to[..] != [d.pc + d.width]) {
                return;
            }
            at = d.pc + d.width;
        }
    }

    /// The lists that every turn of the loop at `pc` reads at its index, which counts up in
    /// register `a` from an int that isn't below zero, if `head` knows how long they are all
    /// through it. Those that only some turns read are none of them: the others go on behind
    /// their end. Nor is one that may lie in another form than its reader expects, which has no
    /// items at all then: no turn would run.
    fn stops_early(&mut self, b: &mut Builder, pc: u32, a: u32, head: &Head) -> Option<Most> {
        if self.loaded_before(pc).get(&a) != Some(&Loaded::Natural) {
            return None;
        }
        let mut of: Vec<Whose> = Vec::new();
        // The registers that have an item or a field which the head knows, by its number.
        let mut items: BTreeMap<u32, Whose> = BTreeMap::new();
        let mut written: BTreeSet<u32> = BTreeSet::new();
        // And those that are copies of others: a function that is called in place has its
        // arguments in registers of its own.
        let mut copies: BTreeMap<u32, u32> = BTreeMap::new();
        let mut at = pc;
        while let Some(d) = self.g.code.get(at as usize).copied().flatten() {
            let (list, index) = match d.op {
                Op::GETINDEX => (d.b_u, d.c),
                Op::SETINDEX => (d.a, d.b_u),
                _ => (u32::MAX, u32::MAX),
            };
            let copy = |r: u32| copies.get(&r).copied().unwrap_or(r);
            let (list, index) = (copy(list), copy(index));
            let is_asked = |asked: &Asked| (asked.r, asked.is) == (list, value::LIST);
            let whose = match items.get(&list) {
                Some(whose) => Some(*whose),
                None => (!written.contains(&list) && head.asked.iter().any(is_asked))
                    .then_some(Whose::Reg(list)),
            };
            let whose = whose.filter(|whose| index == a + 3 && !of.contains(whose));
            let whose = whose.filter(|_| self.is_said(d.pc) || head.made_plain.contains(&list));
            of.extend(whose);
            let known = |ahead: &Ahead| {
                let same = d.op == Op::GETINDEX && (ahead.list, ahead.index) == (list, index);
                same && ![list, index].iter().any(|r| written.contains(r))
            };
            let item = head.ahead.iter().position(known);
            let item = item.filter(|n| head.ahead[*n].into.is_some());
            let of_field = |known: &Known| {
                let is = (Whose::Reg(copy(d.b_u)), self.name(d.c));
                let same = d.op == Op::GETFIELD && (known.of, known.name) == is;
                same && known.into.is_some()
            };
            let field = head.known.iter().position(of_field);
            let from = (d.op == Op::MOV).then(|| (d.a, copy(d.b_u)));
            let its = typed::writes(&d);
            for (r, _) in its.regs {
                written.insert(r);
                items.remove(&r);
                copies.retain(|to, from| *to != r && *from != r);
            }
            copies.extend(from);
            items.extend(item.map(|n| (d.a, Whose::Item(n))));
            items.extend(field.map(|n| (d.a, Whose::Field(n))));
            let goes = self.g.flow.succs.get(&d.pc);
            if its.above.is_some() || goes.is_none_or(|to| to[..] != [d.pc + d.width]) {
                break;
            }
            at = d.pc + d.width;
        }
        let var = (!of.is_empty()).then(|| b.declare_var(types::I64));
        var.map(|var| Most {
            pc,
            a,
            var,
            of,
            same: Vec::new(),
            begins: true,
        })
    }

    /// The variables that say where the items of a list lie and how many there are, all through a
    /// loop: those that have it already, if all ways know it from them.
    fn variables_of_a_list(
        &self,
        b: &mut Builder,
        own: &[&Way],
        (what, form): (What, Form),
    ) -> (Variable, Variable) {
        let known = |way: &&Way| {
            let mut lists = way.picture.lists.iter();
            let is =
                |list: &&List| what == What::Block(value::LIST, list.block) && list.form == form;
            let list = lists.find(is)?;
            let of = |v: Value| self.vars.get(&v.index()).copied();
            Some((of(list.items)?, of(list.len)?))
        };
        let first = own.first().and_then(known);
        let same = first.filter(|_| own.iter().all(|way| known(way) == first));
        same.unwrap_or_else(|| (b.declare_var(ADDRESS), b.declare_var(types::I64)))
    }

    /// Whether something in the loop at `pc` may give a map of the literal at `at` a key
    /// that it hasn't got.
    fn may_grow(&self, pc: u32, at: (u32, u32)) -> bool {
        self.turn(pc)
            .filter(|d| matches!(d.op, Op::SETFIELD | Op::SETINDEX))
            .any(|d| {
                let by = (self.g.function_at(d.pc), self.g.at(d.pc).pc);
                self.g.reach.may_grow(by, at)
            })
    }

    /// A way to the loop at `pc` is all but made what `head` says, and `all` are the places that
    /// have something and go now. What a turn leaves in those that the head took for empty ones
    /// the next walk knows of. But it may be a value that the loop reads, or one that is lent to
    /// a register: then there is no body before that walk, and this is true. So it is where a
    /// register gets a holder by what goes, and the head took that one's place for empty.
    ///
    /// This is asked behind everything that puts a value into its place on the way. A way into the
    /// loop (`turns` is false) empties places: that's what they are for.
    fn leaves_behind(
        &mut self,
        b: &Builder,
        pc: u32,
        head: &Head,
        all: &[u32],
        turns: bool,
    ) -> bool {
        let picture = &self.picture;
        let is_lent = |r: &u32| picture.regs[*r as usize].is_lent() && self.is_live(pc, *r);
        let of = |r: u32| {
            let all = 0..picture.regs.len() as u32;
            all.filter(move |q| picture.may_go_from(r, *q))
        };
        let mut left: BTreeSet<u32> = BTreeSet::new();
        let mut is_needed = false;
        for r in all {
            let reg = &picture.regs[*r as usize];
            let mut lent = of(*r).filter(&is_lent).peekable();
            if head.empty.contains(r) {
                let is_there = reg.stored && reg.what.may_own() && self.is_live(pc, *r);
                is_needed |= is_there || lent.peek().is_some();
                left.insert(*r);
            }
            let lent: Vec<u32> = lent.filter(|q| head.empty.contains(q)).collect();
            is_needed |= !lent.is_empty();
            left.extend(lent);
        }
        if is_needed || turns && !b.is_cold() {
            self.seen.left.extend(left.into_iter().map(|r| (pc, r)));
        }
        if is_needed {
            self.broken = Some(LEFT_BEHIND.to_string());
        }
        is_needed
    }

    /// Every register is of the kind that `head` has it as, which is asked for all of
    /// them at once, or the body leaves at `pc`.
    fn are_all(&mut self, b: &mut Builder, pc: u32, head: &Head) {
        let mut odd: Option<Value> = None;
        let mut seen = Vec::new();
        for (r, (want, kept)) in (0u32..).zip(&head.regs) {
            let (Kept::One(_), Some(tag)) = (kept, want.what.tag()) else {
                continue;
            };
            let now = self.picture.regs[r as usize].what;
            if now.tag().is_some() || now == What::Dead {
                continue;
            }
            let Ok((is, bits)) = self.look(b, r) else {
                continue;
            };
            let other = b.ins().bxor_imm_s(is, i64::from(tag));
            odd = Some(match odd {
                None => other,
                Some(so_far) => b.ins().bor(so_far, other),
            });
            seen.push((r, tag, bits));
        }
        let Some(odd) = odd else { return };
        let any = b.ins().icmp_imm_s(IntCC::NotEqual, odd, 0);
        self.leave_if(b, any, pc, true);
        for (r, tag, bits) in seen {
            let v = narrowed(b, tag, bits);
            self.is_seen_as(r, What::of(tag, v));
        }
    }

    /// Register `r` has the very value `want`, which is one of the program's constants, or the
    /// body leaves at `pc`.
    fn is_that_one(&mut self, b: &mut Builder, pc: u32, r: u32, want: What) -> Made<()> {
        let tag = want.tag().ok_or("ways that bring different values")?;
        let v = self.as_one(b, pc, r, tag)?;
        let (is, known) = match want {
            What::Int(n) => (v, self.constants.get(&n.index()).copied()),
            What::Bool(n) => (v, self.others.get(&n.index()).map(|bits| *bits as i64)),
            What::Float(n) => (
                b.ins().bitcast(types::I64, v),
                self.others.get(&n.index()).map(|bits| *bits as i64),
            ),
            _ => (v, None),
        };
        let other = match want {
            What::Null => None,
            // One of the program's texts is always the same block.
            What::Block(value::STR, text) => Some(b.ins().icmp(IntCC::NotEqual, v, text)),
            _ => {
                let known = known.ok_or("ways that bring different values")?;
                Some(b.ins().icmp_imm_s(IntCC::NotEqual, is, known))
            }
        };
        if let Some(other) = other {
            self.leave_if(b, other, pc, true);
        }
        Ok(())
    }

    /// The end of a turn of a builtin's walk that comes to `head`. There nobody can leave
    /// ([`Given::is_sealed`]), but in the function that is called he can: so what the head wants of
    /// a register, and this way doesn't know, is asked for at `pc`, which is the function's last.
    /// If this way knows it to be something else no run comes to its end.
    pub(super) fn asks_for_the_head(&mut self, b: &mut Builder, pc: u32, head: &Head) -> Made<()> {
        if b.is_cold() {
            self.are_all(b, pc, head);
        }
        for (r, (want, kept)) in (0u32..).zip(&head.regs) {
            let now = self.picture.regs[r as usize].what;
            match (kept, want.what.tag()) {
                (Kept::One(_), Some(tag)) => {
                    self.as_one(b, pc, r, tag)?;
                }
                (Kept::Same, Some(_)) if now != want.what => {
                    self.is_that_one(b, pc, r, want.what)?;
                    self.is_seen_as(r, want.what);
                }
                _ => {}
            }
            if self.picture.is_over {
                break;
            }
        }
        Ok(())
    }

    /// Whether the context says all through the loop at `pc` that the body's record is the
    /// innermost, once those who come in have seen to it. In a loop that calls functions it's
    /// said where somebody asks. In one that has the runtime make something in each turn, once
    /// in front of the loop does for all of them.
    fn stays_innermost(&self, pc: u32, ways: &[Way]) -> bool {
        let code = self.g.code.get(pc as usize..self.loop_end(pc) as usize);
        let mut asks = false;
        for d in code.unwrap_or_default().iter().flatten() {
            match d.op {
                Op::CALL | Op::CALLF => return false,
                Op::CALLM | Op::CALLM_L if self.g.flow.method(self.g.f, d).is_some() => {
                    return false;
                }
                Op::INTERP | Op::INTERP_L | Op::CLOSURE => asks = true,
                Op::LISTOF | Op::MAPOF | Op::NEWLIST | Op::NEWMAP => asks = true,
                _ => {}
            }
        }
        asks || ways.iter().all(|way| way.picture.innermost)
    }

    /// The end of a way to `head` at `pc`: the registers are made what its picture
    /// says, and the block is left for it. If it `turns` the way comes back to a loop.
    pub(super) fn fit(&mut self, b: &mut Builder, pc: u32, head: &Head, turns: bool) -> Made<()> {
        self.audit(b, pc);
        self.count_the_unheld(b);
        // Where it seldom runs all is written, and what `head` wants to have in hand is taken back.
        let stay = match b.is_cold() {
            true => &[][..],
            false => &head.unwritten,
        };
        self.write_the_unwritten(b, stay);
        // The function may say no to an item, and the next turn begins.
        if turns && self.g.is_sealed(pc) && !self.g.is_sealed(self.here) {
            self.asks_for_the_head(b, self.here, head)?;
            if self.picture.is_over {
                return Self::brings_nothing(b, head);
            }
        }
        for (r, counts) in &head.sure {
            let now = self.picture.regs[*r as usize].what;
            if now.tag().is_none() && now != What::Dead {
                let (is, bits) = self.look(b, *r)?;
                let other = b
                    .ins()
                    .icmp_imm_s(IntCC::NotEqual, is, i64::from(value::LIST));
                self.leave_if(b, other, pc, *counts);
                self.is_seen_as(*r, What::Block(value::LIST, bits));
            }
        }
        for r in &head.either {
            let now = self.picture.regs[*r as usize].what;
            if now == What::Dead {
                continue;
            }
            if !self.picture.is_any_number(now) {
                let (tag, _) = self.look(b, *r)?;
                // Between two calls of a builtin's nobody can leave, nor has anybody to be asked: a
                // walk's head says it only of what the walk leaves alone ([`Walk::meet`]).
                if !(turns && self.g.is_sealed(pc)) {
                    let from = b.ins().iadd_imm_s(tag, -i64::from(value::INT));
                    let other = (b.ins()).icmp_imm_s(IntCC::UnsignedGreaterThanOrEqual, from, 2);
                    self.leave_if(b, other, pc, true);
                }
                self.picture.is_number(tag);
            }
        }
        // A number that lies in its place owns nothing there, though nobody knew it for one when it
        // came. Else that would be let go of here. (What was known to be something else has left.)
        for r in 0..self.picture.regs.len() {
            let what = self.picture.regs[r].what;
            if self.picture.is_any_number(what) || head.either.contains(&(r as u32)) {
                let reg = &mut self.picture.regs[r];
                (reg.by, reg.owns) = (By::Always, reg.owns && !reg.stored);
            }
        }
        // Asking for the kind of one register says it of others with the same value.
        let brought: Vec<What> = self.picture.regs.iter().map(|reg| reg.what).collect();
        if b.is_cold() {
            self.are_all(b, pc, head);
            self.make_room(b, pc, head);
        }
        let mut gives: Vec<(Variable, Value)> = Vec::new();
        for (r, (want, kept)) in (0u32..).zip(&head.regs) {
            let now = self.picture.regs[r as usize];
            match kept {
                Kept::Frame => {
                    if want.what != What::Dead {
                        self.store(b, pc, r);
                    }
                }
                Kept::Same if [now.what, brought[r as usize]].contains(&want.what) => {}
                // (It has found out more of it.)
                Kept::Same if !turns && self.before_asked(now.what) == want.what => {}
                Kept::Same => self.is_that_one(b, pc, r, want.what)?,
                Kept::One(var) => {
                    let tag = want.what.tag().ok_or("one variable for what has two")?;
                    gives.push((*var, self.as_one(b, pc, r, tag)?));
                }
                Kept::Two(tag, bits) => {
                    let (t, v) = self.look(b, r)?;
                    gives.extend([(*tag, t), (*bits, v)]);
                }
            }
            // Whoever the head says lends it has to do so on this way too: it may be one that the
            // head wasn't made of. If somebody else does, its own place has it from here on.
            let is_lost = self.picture.regs[r as usize].loses_its_holder(r, want);
            let is_lost = is_lost && !head.either.contains(&r);
            if want.stored && want.what != What::Dead || is_lost {
                self.store(b, pc, r);
            }
            if self.picture.is_over {
                return Self::brings_nothing(b, head);
            }
        }
        if !b.is_cold() && !self.g.is_sealed(pc) {
            // What this way knows to lie where nobody reads it goes here, also where another
            // way may have left something: whoever asks that place then seldom finds any.
            // But what a loop makes anew waits. (And between two calls of a builtin's nothing
            // goes: that was in front of the walk.)
            let regs = (0u32..).zip(&head.regs).zip(&self.picture.regs);
            //
            // So does what waits behind a value that is read there, unless the head knows of
            // it: nobody would let go of it before the next turn calls something. And what is
            // late goes, if the other ways bring nothing of the kind ([`Reg::is_late`]).
            let known = regs.filter(|((r, (want, _)), now)| {
                let its = match want.what {
                    What::Dead => now.owns && !now.is_left() && !head.anew.contains(r),
                    _ => {
                        let is_there = now.waits && !want.waits || now.is_late && !want.is_late;
                        now.owns && !now.stored && is_there
                    }
                };
                its && !self.lends(&self.picture, pc, *r, &[])
            });
            let known = known.map(|((r, _), _)| r).collect();
            self.lie_empty(b, pc, known);
        }
        for (r, var, _) in &head.letters {
            let byte = match self.picture.regs[*r as usize].what {
                What::Block(value::STR, text) => self.byte_of(b, text),
                _ => None,
            };
            let (byte, _) = byte.ok_or("a character whose byte a way lost")?;
            gives.push((*var, byte));
        }
        for (key, var) in &head.placed {
            let mut all = self.picture.keys.iter();
            let known = all.find(|x| (x.block, x.key) == (key.block, key.key));
            gives.push((*var, known.ok_or("a key whose place a way lost")?.at));
        }
        // The places that have something, and mustn't for `head`.
        let owners = |w: &Self| -> Vec<u32> {
            let regs = (0u32..).zip(&head.regs).zip(&w.picture.regs);
            let all = regs.filter(|((_, (want, _)), now)| !want.owns && now.owns);
            all.map(|((r, _), _)| r).collect()
        };
        let all = owners(self);
        if self.leaves_behind(b, pc, head, &all, turns) {
            self.ends(b, self.g.at(self.here).pc);
            return Ok(());
        }
        // All that is written home is there by now. What is read from here on has its holder where
        // the head says, and never in a place that goes.
        let is_read = |r: &&u32| {
            let reg = &self.picture.regs[**r as usize];
            reg.stored && reg.what.may_own() && self.is_live(pc, **r)
        };
        if let Some(r) = all.iter().find(is_read) {
            return Err(format!(
                "R{r} is read from {pc} on, and what holds it would go"
            ));
        }
        if b.is_cold() && all.len() > 1 && !self.picture.regs.iter().any(Reg::is_lent) {
            // One question for all.
            self.clean(b, all);
        } else {
            self.lie_empty(b, pc, all.clone());
            // Whoever lets go of the last holder of something may have to leave, if a value is lent
            // that hangs on it. Where a builtin's walk turns nobody can. So nothing goes there then,
            // and the next walk knows that these places have something.
            let would_leave = |w: &Self| w.exits.iter().any(|exit| exit.pc == pc);
            if turns && self.g.is_sealed(pc) && would_leave(self) {
                self.seen.left.extend(all.into_iter().map(|r| (pc, r)));
                self.broken = Some(LEFT_BEHIND.to_string());
                self.ends(b, self.g.at(self.here).pc);
                return Ok(());
            }
            // Whoever got a holder by that has one that `head` knows nothing of.
            let more = owners(self);
            if self.leaves_behind(b, pc, head, &more, turns) {
                self.ends(b, self.g.at(self.here).pc);
                return Ok(());
            }
            if let Some(r) = more.first() {
                return Err(format!("R{r} has a holder at {pc} that nobody knows of"));
            }
        }
        // Where a list has its items is said last. Before that others may be made lists of values
        // here ([`Walk::as_values`]), and one of those may be the same one under another name.
        let mut last: Last = Vec::new();
        for r in &head.made_plain {
            let What::Block(value::LIST, block) = self.picture.regs[*r as usize].what else {
                return Err("a list that a loop lost".to_string());
            };
            self.as_values(b, block);
        }
        for asked in &head.asked {
            let What::Block(tag, block) = self.picture.regs[asked.r as usize].what else {
                return Err("a list or a map that a loop lost".to_string());
            };
            let (first, other) = match tag {
                // An analysis that is wrong may say a map on one way and a list on another.
                // Nobody comes here then, and if anybody did: no map's word is zero, and no
                // index is below it.
                _ if tag != asked.is => match asked.is {
                    value::MAP => {
                        let none = b.ins().iconst(types::I32, 0);
                        gives.push((asked.other, none));
                        continue;
                    }
                    _ => (b.ins().iconst(ADDRESS, 0), b.ins().iconst(types::I64, 0)),
                },
                value::MAP => {
                    let map = match asked.like {
                        Some(at) => self.ask_record(b, pc, block, at)?,
                        None => self.ask_map(b, block),
                    };
                    // Its first value lies behind the head, for whoever may go by that.
                    gives.push((asked.other, map.word));
                    continue;
                }
                _ => {
                    let its = Inside {
                        items: asked.first,
                        len: asked.other,
                        form: asked.form,
                        is_open: false,
                    };
                    self.looks_inside(b, (block, its), (&mut gives, &mut last));
                    continue;
                }
            };
            gives.extend([(asked.first, first), (asked.other, other)]);
        }
        let has_values = |ahead: &&Ahead| ahead.form == Form::Values;
        for ahead in head.ahead.iter().filter(has_values) {
            self.reads_ahead(b, pc, ahead, (&mut gives, &mut last))?;
        }
        for known in &head.known {
            let Some(What::Block(_, block)) = self.brought(&self.picture, head, known.of) else {
                return Err("a map that a loop lost".to_string());
            };
            let (at, is) = match self.field_of(block, known.name) {
                Some(field) => {
                    // What isn't in hand is read from its place.
                    let is_read = match field.holds {
                        Holds::This(_) => false,
                        Holds::One(_) => known.value.is_some(),
                        Holds::Nobody => known.holds.tag().is_some(),
                    };
                    let field = match is_read || !known.or_nowhere {
                        true => self.with_a_place(b, pc, field),
                        false if !known.or_none => self.with_its_key(b, pc, field),
                        false => field,
                    };
                    (field.at, field.holds)
                }
                None => (self.find_or_leave(b, pc, block, known.name)?, Holds::Nobody),
            };
            gives.push((known.at, at));
            let Some(tag) = known.holds.tag() else {
                continue;
            };
            let what = match is {
                Holds::This(what) => Some(what),
                _ => None,
            };
            if let Some(What::Any(there, _)) = what {
                self.has_to_be(b, pc, there, tag);
            } else if is.tag().is_none() {
                let is = b.ins().load(types::I8, at, TAG);
                self.has_to_be(b, pc, is, tag);
            } else if is.tag() != Some(tag) {
                let yes = b.ins().iconst(types::I8, 1);
                self.leave_if(b, yes, pc, true);
            }
            if let Some(var) = known.value {
                let v = match what {
                    Some(What::Any(_, bits)) => Some(narrowed(b, tag, bits)),
                    Some(what) if what.tag() == Some(tag) => payload(what),
                    _ => None,
                };
                let v = match v {
                    Some(v) => v,
                    None => b.ins().load(type_of(tag), at, PAYLOAD),
                };
                gives.push((var, v));
                if let Some(into) = known.into {
                    self.looks_inside(b, (v, into), (&mut gives, &mut last));
                }
            }
        }
        for (block, its) in last {
            let list = self.ask_list_as(b, block, its.form);
            gives.extend(its.gets(&list));
        }
        // Nobody makes a list one of values behind this.
        let mut goes_over = None;
        for over in &head.walks {
            let is_known = self.picture.walks.contains(over);
            if is_known && (turns || over.pc != pc) {
                continue;
            }
            if self.g.is_sealed(pc) {
                // (In front of a builtin's walk it was asked.)
                if turns {
                    return Err("the list of a walk was made one of values".to_string());
                }
                continue;
            }
            let What::Block(value::LIST, block) = self.picture.regs[over.r as usize].what else {
                return Err("a list that a loop lost".to_string());
            };
            if over.form == Form::Values && self.has_only_values(block) {
                continue;
            }
            if over.pc == pc {
                goes_over = Some((block, over.form, self.ask_list_as(b, block, over.form).len));
                continue;
            }
            let others = Self::other_length(b, block, over.form);
            let has_others = b.ins().icmp_imm_s(IntCC::NotEqual, others, 0);
            self.leave_if(b, has_others, pc, true);
        }
        for ahead in head.ahead.iter().filter(|ahead| !has_values(ahead)) {
            self.reads_ahead(b, pc, ahead, (&mut gives, &mut Vec::new()))?;
        }
        if let Some(most) = &head.most {
            let limit = self.as_one(b, pc, most.a + 1, value::INT)?;
            let mut lens = most.same.clone();
            for whose in &most.of {
                let var = match whose {
                    Whose::Reg(r) => {
                        let mut asked = head.asked.iter();
                        asked.find(|asked| asked.r == *r).map(|asked| asked.other)
                    }
                    Whose::Item(n) => head.ahead[*n].into.map(|into| into.len),
                    Whose::Field(n) => head.known[*n].into.map(|into| into.len),
                };
                let var = var.ok_or("a list that a loop lost")?;
                let len = gives.iter().rev().find(|(to, _)| *to == var);
                lens.push(len.ok_or("a length that a loop lost")?.1);
            }
            // A turn that left all of them alone has asked already ([`Op::FORLOOP`]).
            let is_of_these = |least: &&Least| {
                least.pc == most.pc && lens.iter().all(|len| least.lens.contains(len))
            };
            let in_hand = self.picture.most.as_ref().filter(is_of_these);
            let least = match in_hand.map(|least| least.is) {
                Some(least) => least,
                None => {
                    let mut least = limit;
                    for len in lens {
                        // The limit is how many items this list has, however they lie.
                        if self.lengths.get(&least.index()) == Some(&len) {
                            least = len;
                            continue;
                        }
                        let less = b.ins().icmp(IntCC::SignedLessThan, len, least);
                        least = b.ins().select(less, len, least);
                    }
                    if most.begins {
                        let index = self.as_one(b, pc, most.a, value::INT)?;
                        let over = b.ins().icmp(IntCC::SignedGreaterThanOrEqual, index, least);
                        self.leave_if(b, over, pc, false);
                    }
                    least
                }
            };
            gives.push((most.var, least));
        }
        // Two registers have one variable where the ways that `head` was made of
        // brought one value for both. This way may bring two.
        let mut given: BTreeMap<usize, Value> = BTreeMap::new();
        let mut differs: Option<Value> = None;
        for (var, v) in &gives {
            let first = *given.entry(var.index()).or_insert(*v);
            if first == *v {
                continue;
            }
            let bits = |b: &mut Builder, v: Value| match b.type_of(v) {
                types::F64 => b.ins().bitcast(types::I64, v),
                _ => v,
            };
            let (x, y) = (bits(b, first), bits(b, *v));
            let other = b.ins().icmp(IntCC::NotEqual, x, y);
            differs = Some(match differs {
                None => other,
                Some(so_far) => b.ins().bor(so_far, other),
            });
        }
        if let Some(differs) = differs {
            self.leave_if(b, differs, pc, true);
        }
        for (var, v) in gives {
            if self.vars.get(&v.index()) != Some(&var) {
                b.def_var(var, v);
            }
        }
        // Whether the list lies as the loop expects. If it has items of that form it has no others, and
        // how many it has of them the loop wants to know anyway. (All is in the variables by now: two
        // ways come together behind this.)
        if let Some((block, form, len)) = goes_over {
            let [none, on] = [(); 2].map(|()| b.create_block());
            b.set_cold_block(none);
            if b.is_cold() {
                b.set_cold_block(on);
            }
            b.ins().brif(len, on, none);
            b.switch_to_block(none);
            let others = Self::other_length(b, block, form);
            let has_others = b.ins().icmp_imm_s(IntCC::NotEqual, others, 0);
            self.leave_if(b, has_others, pc, true);
            b.ins().jump(on, &[]);
            b.switch_to_block(on);
        }
        for r in &head.unwritten {
            if !self.picture.unwritten.contains(r) {
                self.is_empty_now(b, *r);
            }
        }
        if head.innermost {
            self.is_innermost(b);
        }
        b.ins().jump(head.block, &[]);
        Ok(())
    }

    /// A way to a head says where the items of the list at `block` lie, and how many there are, in the
    /// variables that these are for. If nobody can tell how it lies it's made one of values here, and
    /// then nobody changes that any more. Any other is one of the `last`.
    fn looks_inside(
        &mut self,
        b: &mut Builder,
        (block, its): (Value, Inside),
        (gives, last): (&mut Gives, &mut Last),
    ) {
        if its.is_open {
            self.as_values(b, block);
        }
        if its.form != Form::Values || !self.has_only_values(block) {
            return last.push((block, its));
        }
        let list = self.ask_list(b, block);
        gives.extend(its.gets(&list));
    }

    /// The same of an item that `ahead` reads.
    fn reads_ahead(
        &mut self,
        b: &mut Builder,
        pc: u32,
        ahead: &Ahead,
        (gives, last): (&mut Gives, &mut Last),
    ) -> Made<()> {
        let item = self.item_in_front(b, pc, ahead)?;
        let what = match item.holds {
            Holds::This(what) => what,
            holds => self.read_item(b, pc, &item, ahead.likely, holds),
        };
        self.item_holds(&item, what, false);
        gives.push((ahead.at, item.at));
        let (tag, bits) = self.parts(b, what);
        match ahead.kept {
            Kept::Two(t, v) => gives.extend([(t, tag), (v, bits)]),
            Kept::One(var) => {
                let want = tag_of(ahead.likely).ok_or("an item of no kind")?;
                let v = match what.tag() {
                    Some(tag) if tag == want => payload(what),
                    _ => {
                        self.has_to_be(b, pc, tag, want);
                        Some(narrowed(b, want, bits))
                    }
                };
                let v = v.ok_or("an item of nothing")?;
                gives.push((var, v));
                if let Some(at) = ahead.like {
                    self.ask_record(b, pc, v, at)?;
                }
                if let Some(into) = ahead.into {
                    self.looks_inside(b, (v, into), (gives, last));
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// The end of a way to `head` that no run takes ([`Picture::is_over`]): a register is
    /// never what `head` has it for. Each of the head's variables gets something there, and
    /// nobody reads it.
    fn brings_nothing(b: &mut Builder, head: &Head) -> Made<()> {
        let mut all: Vec<(Variable, Type)> = Vec::new();
        for (want, kept) in &head.regs {
            match kept {
                Kept::One(var) => {
                    let tag = want.what.tag().ok_or("one variable for what has two")?;
                    all.push((*var, type_of(tag)));
                }
                Kept::Two(tag, bits) => all.extend([(*tag, types::I8), (*bits, types::I64)]),
                Kept::Same | Kept::Frame => {}
            }
        }
        for asked in &head.asked {
            // The word of a map's shape, or how long a list is.
            let of = match asked.is {
                value::MAP => types::I32,
                _ => types::I64,
            };
            all.extend([(asked.first, ADDRESS), (asked.other, of)]);
        }
        for ahead in &head.ahead {
            all.push((ahead.at, ADDRESS));
            match (ahead.kept, tag_of(ahead.likely)) {
                (Kept::Two(tag, bits), _) => all.extend([(tag, types::I8), (bits, types::I64)]),
                (Kept::One(var), Some(tag)) => all.push((var, type_of(tag))),
                _ => {}
            }
            all.extend(ahead.into.iter().flat_map(Inside::variables));
        }
        all.extend(head.most.iter().map(|most| (most.var, types::I64)));
        all.extend(head.letters.iter().map(|(_, var, _)| (*var, types::I64)));
        all.extend(head.placed.iter().map(|(_, var)| (*var, ADDRESS)));
        for known in &head.known {
            all.push((known.at, ADDRESS));
            let tag = known.holds.tag().unwrap_or(value::INT);
            all.extend(known.value.map(|var| (var, type_of(tag))));
            all.extend(known.into.iter().flat_map(Inside::variables));
        }
        for (var, of) in all {
            let nothing = match of {
                types::F64 => b.ins().f64const(0.0),
                of => b.ins().iconst(of, 0),
            };
            b.def_var(var, nothing);
        }
        b.ins().jump(head.block, &[]);
        Ok(())
    }

    /// In a block that seldom runs: the registers that `head` has in the frame are
    /// written there, all at once where what goes from their places may take along
    /// what another is lent.
    fn make_room(&mut self, b: &mut Builder, pc: u32, head: &Head) {
        let regs = (0u32..).zip(&head.regs);
        let wanted = regs.filter(|(_, (want, kept))| {
            (want.stored || matches!(kept, Kept::Frame)) && want.what != What::Dead
        });
        let is_due = |r: &u32| !self.picture.regs[*r as usize].stored;
        let all: Vec<u32> = wanted.map(|(r, _)| r).filter(is_due).collect();
        let goes = |r: &u32| self.picture.regs[*r as usize].owns && self.is_any_lent_but(pc, *r);
        if !all.iter().any(goes) {
            return;
        }
        let mut was = self.picture.clone();
        self.settle(b, pc);
        for r in all {
            self.store(b, pc, r);
            was.regs[r as usize] = self.picture.regs[r as usize];
        }
        self.lend_again(b, pc, &was);
    }

    /// The picture where `head`'s block begins, which is being filled.
    pub(super) fn stand_at(&mut self, b: &mut Builder, head: &Head) {
        let vars = &mut self.vars;
        let mut read: BTreeMap<usize, Value> = BTreeMap::new();
        let mut value = |b: &mut Builder, var: Variable| {
            *read.entry(var.index()).or_insert_with(|| {
                let v = b.use_var(var);
                vars.insert(v.index(), var);
                v
            })
        };
        for (r, (reg, kept)) in head.regs.iter().enumerate() {
            let mut reg = *reg;
            reg.what = match (kept, reg.what) {
                (Kept::One(var), what) => {
                    let v = value(b, *var);
                    what.tag().map_or(what, |tag| What::of(tag, v))
                }
                (Kept::Two(tag, bits), _) => What::Any(value(b, *tag), value(b, *bits)),
                (_, what) => what,
            };
            // Nobody is lent anything by a place that this head takes for an empty one.
            if let (true, By::Place(of)) = (reg.is_lent(), reg.by) {
                if head.empty.contains(&of) {
                    let why = format!("R{r} is lent what lies in R{of}'s place, and nothing does");
                    self.broken = Some(why);
                }
            }
            if reg.is_lent() && reg.by == By::Place(r as u32) {
                // Its place has it, or nothing.
                reg.older = reg.what.at();
            }
            self.picture.regs[r] = reg;
        }
        for (r, var, sure) in &head.letters {
            if let What::Block(value::STR, text) = self.picture.regs[*r as usize].what {
                let byte = value(b, *var);
                self.letters.insert(text.index(), (byte, *sure));
            }
        }
        self.picture.ahead = 0;
        self.picture.is_over = false;
        self.picture.innermost = head.innermost;
        self.picture.read_out = head.read_out.clone();
        self.picture.maps = head.maps.clone();
        self.picture.lists = head.lists.clone();
        self.picture.plain.clone_from(&head.plain);
        self.picture.walks.clone_from(&head.walks);
        for r in &head.made_plain {
            if let What::Block(value::LIST, block) = self.picture.regs[*r as usize].what {
                self.picture.has_only_values(block, false);
            }
        }
        self.picture.items = head.items.clone();
        self.picture.fields = head.fields.clone();
        self.picture.keys = head.keys.clone();
        for (known, var) in &head.placed {
            let at = value(b, *var);
            self.picture.keys.push(Keyed { at, ..*known });
        }
        self.picture.ups = head.ups.clone();
        for (what, r) in &head.shared {
            let its = Holds::This(self.picture.regs[*r as usize].what);
            let unasked = &self.unasked;
            let is = |holds: Holds| holds.what().is_some_and(|x| before(unasked, x) == *what);
            let picture = &mut self.picture;
            let items = picture.items.iter_mut().map(|item| &mut item.holds);
            let fields = picture.fields.iter_mut().map(|field| &mut field.holds);
            let keys = picture.keys.iter_mut().map(|known| &mut known.holds);
            let ups = picture.ups.iter_mut().map(|up| &mut up.holds);
            for holds in items.chain(fields).chain(keys).chain(ups) {
                if is(*holds) {
                    *holds = its;
                }
            }
        }
        self.picture.numbers = head.numbers.clone();
        for r in &head.either {
            if let What::Any(tag, _) = self.picture.regs[*r as usize].what {
                self.picture.is_number(tag);
            }
        }
        self.picture.sums.clear();
        self.picture.unheld.clear();
        self.picture.unwritten.clone_from(&head.unwritten);
        self.picture.truths.clone_from(&head.truths);
        self.picture.bytes.clone_from(&head.bytes);
        self.picture.inside = head.inside.clone();
        self.picture.most = head.stops.clone();
        for asked in &head.asked {
            let What::Block(_, block) = self.picture.regs[asked.r as usize].what else {
                continue;
            };
            match asked.is {
                value::MAP => self.picture.maps.push(Map {
                    block,
                    first: b.ins().iadd_imm_s(block, i64::from(VALUES)),
                    word: value(b, asked.other),
                    like: asked.like,
                    keys: None,
                }),
                _ => self.picture.lists.push(List {
                    block,
                    form: asked.form,
                    items: value(b, asked.first),
                    len: value(b, asked.other),
                }),
            }
        }
        let mut items = vec![What::Unseen; head.ahead.len()];
        for (n, ahead) in head.ahead.iter().enumerate() {
            let (What::Block(_, block), What::Int(index)) = (
                self.picture.regs[ahead.list as usize].what,
                self.picture.regs[ahead.index as usize].what,
            ) else {
                continue;
            };
            let what = match ahead.kept {
                Kept::Two(tag, bits) => What::Any(value(b, tag), value(b, bits)),
                Kept::One(var) => {
                    let v = value(b, var);
                    tag_of(ahead.likely).map_or(What::Null, |tag| What::of(tag, v))
                }
                _ => continue,
            };
            items[n] = what;
            if let (What::Block(_, block), Some(into)) = (what, ahead.into) {
                if into.is_open {
                    self.picture.has_only_values(block, false);
                }
                self.picture.lists.push(List {
                    block,
                    form: into.form,
                    items: value(b, into.items),
                    len: value(b, into.len),
                });
            }
            let shape = ahead.like.and_then(|at| self.shapes.get(&at));
            if let (What::Block(_, block), Some(shape)) = (what, shape) {
                self.picture.maps.push(Map {
                    block,
                    first: b.ins().iadd_imm_s(block, i64::from(VALUES)),
                    word: b.use_var(*shape),
                    like: ahead.like,
                    keys: None,
                });
            }
            self.picture.items.push(Item {
                block,
                form: ahead.form,
                or_a_value: false,
                index,
                at: value(b, ahead.at),
                holds: Holds::This(what),
            });
        }
        let mut held = vec![What::Unseen; head.known.len()];
        for (n, known) in head.known.iter().enumerate() {
            let what = match known.of {
                Whose::Reg(r) => self.picture.regs[r as usize].what,
                Whose::Item(n) => items[n],
                Whose::Field(_) => continue,
            };
            let What::Block(_, block) = what else {
                continue;
            };
            let holds = match (known.holds, known.value) {
                (Holds::This(what), Some(var)) => {
                    let v = value(b, var);
                    Holds::This(what.tag().map_or(what, |tag| What::of(tag, v)))
                }
                (holds, _) => holds,
            };
            let at = value(b, known.at);
            if let (Holds::This(what @ What::Block(_, block)), Some(into)) = (holds, known.into) {
                held[n] = what;
                if into.is_open {
                    self.picture.has_only_values(block, false);
                }
                self.picture.lists.push(List {
                    block,
                    form: into.form,
                    items: value(b, into.items),
                    len: value(b, into.len),
                });
            }
            self.picture.fields.push(Field {
                block,
                name: known.name,
                at,
                or_nowhere: known.or_nowhere,
                or_none: known.or_none,
                holds,
            });
        }
        if let Some(most) = &head.most {
            let list_of = |whose: &Whose| {
                let what = match whose {
                    Whose::Reg(r) => self.picture.regs[*r as usize].what,
                    Whose::Item(n) => items[*n],
                    Whose::Field(n) => held[*n],
                };
                let mut lists = self.picture.lists.iter();
                lists.find(|list| what == What::Block(value::LIST, list.block))
            };
            let own: Option<Vec<Value>> = most.of.iter().map(|x| Some(list_of(x)?.len)).collect();
            if let (true, What::Int(index)) = (most.begins, self.picture.regs[most.a as usize].what)
            {
                let all = own.iter().flatten().map(|len| (index, *len));
                self.picture.inside.extend(all);
            }
            self.picture.most = own.map(|own| Least {
                pc: most.pc,
                is: value(b, most.var),
                lens: [&most.same[..], &own].concat(),
            });
        }
    }

    /// The variables that have what a register holds, where some do.
    fn has_variables(&self, what: What) -> Option<Kept> {
        let of = |v: Value| self.vars.get(&v.index()).copied();
        match what {
            What::Any(tag, bits) => Some(Kept::Two(of(tag)?, of(bits)?)),
            what => Some(Kept::One(of(payload(what)?)?)),
        }
    }

    /// Every value of the picture that a variable has is read from it here, where
    /// several ways have come together: the back end keeps no other value in a
    /// register over that.
    pub(super) fn read_anew(&mut self, b: &mut Builder) {
        let byte = |reg: &Reg| self.letters.get(&payload(reg.what)?.index()).copied();
        let bytes: Vec<Option<(Value, bool)>> = self.picture.regs.iter().map(byte).collect();
        let mut read: BTreeMap<usize, Value> = BTreeMap::new();
        let vars = &mut self.vars;
        let mut anew = |b: &mut Builder, v: &mut Value| {
            let Some(var) = vars.get(&v.index()).copied() else {
                return;
            };
            *v = *read.entry(var.index()).or_insert_with(|| {
                let v = b.use_var(var);
                vars.insert(v.index(), var);
                v
            });
        };
        let mut all = |b: &mut Builder, what: &mut What| match what {
            What::Any(tag, bits) => {
                anew(b, tag);
                anew(b, bits);
            }
            What::Bool(v) | What::Int(v) | What::Float(v) | What::Block(_, v) => anew(b, v),
            What::Null | What::Unseen | What::Dead => {}
        };
        for reg in &mut self.picture.regs {
            all(b, &mut reg.what);
        }
        for (what, _) in &mut self.picture.bytes {
            all(b, what);
        }
        for field in &mut self.picture.fields {
            if let Holds::This(what) = &mut field.holds {
                all(b, what);
            }
        }
        for known in &mut self.picture.keys {
            if let Holds::This(what) = &mut known.holds {
                all(b, what);
            }
        }
        for up in &mut self.picture.ups {
            if let Holds::This(what) = &mut up.holds {
                all(b, what);
            }
        }
        for item in &mut self.picture.items {
            if let Holds::This(what) = &mut item.holds {
                all(b, what);
            }
        }
        for reg in &mut self.picture.regs {
            for v in [&mut reg.from, &mut reg.older].into_iter().flatten() {
                anew(b, v);
            }
        }
        for (v, _) in &mut self.picture.truths {
            anew(b, v);
        }
        for (_, byte) in &mut self.picture.bytes {
            anew(b, byte);
        }
        for map in &mut self.picture.maps {
            for v in [&mut map.block, &mut map.first, &mut map.word] {
                anew(b, v);
            }
        }
        for list in &mut self.picture.lists {
            for v in [&mut list.block, &mut list.items, &mut list.len] {
                anew(b, v);
            }
        }
        for known in &mut self.picture.plain {
            anew(b, &mut known.block);
        }
        for field in &mut self.picture.fields {
            for v in [&mut field.block, &mut field.at] {
                anew(b, v);
            }
        }
        for item in &mut self.picture.items {
            for v in [&mut item.block, &mut item.index, &mut item.at] {
                anew(b, v);
            }
        }
        for known in &mut self.picture.keys {
            for v in [&mut known.block, &mut known.key, &mut known.at] {
                anew(b, v);
            }
        }
        for up in &mut self.picture.ups {
            anew(b, &mut up.at);
        }
        for (index, len) in &mut self.picture.inside {
            anew(b, index);
            anew(b, len);
        }
        if let Some(least) = &mut self.picture.most {
            anew(b, &mut least.is);
            least.lens.iter_mut().for_each(|len| anew(b, len));
        }
        // A sum that no register has would only be kept for whoever may want it again.
        let regs = &self.picture.regs;
        let is_there = |sum: &Sum| regs.iter().any(|reg| reg.what == What::Int(sum.is));
        self.picture.sums.retain_mut(|sum| {
            for v in [&mut sum.of.0, &mut sum.of.1, &mut sum.is] {
                anew(b, v);
            }
            is_there(sum)
        });
        // A character's byte is known by the number of its value, which is another one now.
        for (reg, known) in self.picture.regs.iter().zip(bytes) {
            if let (Some(text), Some((mut byte, sure))) = (payload(reg.what), known) {
                anew(b, &mut byte);
                self.letters.insert(text.index(), (byte, sure));
            }
        }
        // So is a tag. One that nobody has any more is nobody's number.
        self.picture.numbers.retain_mut(|tag| {
            let Some(var) = vars.get(&tag.index()) else {
                return true;
            };
            let now = read.get(&var.index()).copied();
            *tag = now.unwrap_or(*tag);
            now.is_some()
        });
    }
}
