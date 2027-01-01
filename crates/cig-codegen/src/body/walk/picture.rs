// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! What is known where an instruction is made: the value of each register, who holds it,
//! and what was asked of the lists, maps and variables. And how ways to one block agree
//! on such a picture.

use super::*;
use crate::ir::CheckedOp;

/// What a register holds.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum What {
    Null,
    Bool(Value),
    Int(Value),
    Float(Value),
    /// A value that owns memory: its tag, and where its block is.
    Block(u8, Value),
    /// A tag and a payload.
    Any(Value, Value),
    /// What its place in the frame has, and nobody looked.
    Unseen,
    /// Nobody reads it before it is written.
    Dead,
}

impl What {
    /// It owns no memory.
    pub(super) fn is_plain(self) -> bool {
        matches!(
            self,
            What::Null | What::Bool(_) | What::Int(_) | What::Float(_)
        )
    }

    pub(super) fn may_own(self) -> bool {
        matches!(self, What::Block(..) | What::Any(..) | What::Unseen)
    }

    /// Where its block is, if it has one.
    pub(super) fn at(self) -> Option<Value> {
        match self {
            What::Block(_, at) | What::Any(_, at) => Some(at),
            _ => None,
        }
    }

    /// The tag it is known to have.
    pub(super) fn tag(self) -> Option<u8> {
        match self {
            What::Null => Some(value::NULL),
            What::Bool(_) => Some(value::BOOL),
            What::Int(_) => Some(value::INT),
            What::Float(_) => Some(value::FLOAT),
            What::Block(tag, _) => Some(tag),
            What::Any(..) | What::Unseen | What::Dead => None,
        }
    }

    /// One of `tag` whose payload is `v`.
    pub(super) fn of(tag: u8, v: Value) -> What {
        match tag {
            value::NULL => What::Null,
            value::BOOL => What::Bool(v),
            value::INT => What::Int(v),
            value::FLOAT => What::Float(v),
            tag => What::Block(tag, v),
        }
    }
}

/// The type a payload of `tag` is in a machine register.
pub(super) fn type_of(tag: u8) -> Type {
    match tag {
        value::BOOL => types::I8,
        value::FLOAT => types::F64,
        _ => types::I64,
    }
}

/// The one tag that values of these kinds have.
pub(super) fn tag_of(kinds: Kinds) -> Option<u8> {
    match kinds {
        Kinds::NULL => Some(value::NULL),
        Kinds::BOOL => Some(value::BOOL),
        Kinds::INT => Some(value::INT),
        Kinds::FLOAT => Some(value::FLOAT),
        Kinds::TEXT => Some(value::STR),
        Kinds::LIST => Some(value::LIST),
        Kinds::MAP => Some(value::MAP),
        Kinds::FUNCTION => Some(value::FUNC),
        _ => None,
    }
}

/// The one tag that values of these kinds have which are not null: for whoever
/// has an error with null.
pub(super) fn tag_but_null(kinds: Kinds) -> Option<u8> {
    match kinds == Kinds::ANY {
        true => None,
        false => tag_of(kinds.without(Kinds::NULL)),
    }
}

/// Whose value a register is lent, as far as anybody knows.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum By {
    Nobody,
    /// An item of a list.
    Item,
    /// The field of this name of a map.
    Field(u32),
    /// What lies in this register's place in the frame.
    Place(u32),
    /// Something that lets go of nothing while the body runs.
    Always,
}

/// A register in the picture.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Reg {
    pub(super) what: What,
    /// The value as it was before somebody saw that it's null.
    pub(super) null_of: Option<What>,
    /// Its place in the frame has this value, and holds it if it owns memory.
    /// Where it has not, the value is lent.
    pub(super) stored: bool,
    /// What lies in its place may own memory: the value where it is stored, and
    /// something older where it is not.
    pub(super) owns: bool,
    /// The kinds it is expected to be of.
    pub(super) likely: Kinds,
    /// Who lends it, where it is lent.
    pub(super) by: By,
    /// Where it is lent from inside of something, the list or the map that it was reached
    /// through and that a register's place holds: it may go with that one. None where
    /// nobody can say which.
    pub(super) from: Option<Value>,
    /// The list or the map that lies in its place where the value isn't stored, if anybody
    /// knows.
    pub(super) older: Option<Value>,
    /// What lies in its place is something that the register had before it was written over,
    /// and owns memory as far as anybody can say. The value isn't stored then, or nobody
    /// reads it. If this isn't so the place may own something all the same: a run may have
    /// come in from the bytecode, which left it there.
    pub(super) waits: bool,
    /// It was written over on the way here, and what it had is still in its place, as far as
    /// anybody can say. Where that way comes to one on which it wasn't, it goes: nobody knows when
    /// the place will be used again. (Of a loop's head: every turn writes it, and what one has put
    /// there waits for the next.)
    pub(super) is_late: bool,
    /// It is counted already, and what lies in its place is on its way out: it is
    /// about to be written there.
    pub(super) counted: bool,
    /// The runtime made it just now, and nobody has looked at it: its place alone holds
    /// it, as often as not. A loop makes one in each turn, and lets go of it there.
    pub(super) is_new: bool,
}

impl Reg {
    /// It has a value that owns memory, or may, and somebody else holds it.
    pub(super) fn is_lent(&self) -> bool {
        !self.stored && self.what.may_own()
    }

    /// It is lent what a field, an item or nobody knows what has, which may go with
    /// something else.
    pub(super) fn may_lose_it(&self) -> bool {
        self.is_lent() && !matches!(self.by, By::Always | By::Place(_))
    }

    /// Whether what register `r` is lent on a way to a head, as this says, has no holder there
    /// that `head` knows of: the head may have been made of other ways, on which somebody else
    /// lends it. What nobody is known to lend is held wherever anything goes, and so is what a
    /// field or an item lends where something goes from any register's place.
    pub(super) fn loses_its_holder(&self, r: u32, head: &Reg) -> bool {
        let is_so = match head.by {
            By::Nobody => true,
            By::Always => [By::Always, By::Place(r)].contains(&self.by),
            By::Field(_) | By::Item if matches!(self.by, By::Place(_)) => true,
            by => [By::Always, by].contains(&self.by),
        };
        head.is_lent() && self.is_lent() && !is_so
    }

    /// The list or the map that lies in its place, if anybody knows of one.
    pub(super) fn lies(&self) -> Option<Value> {
        match (self.stored, self.what) {
            (true, What::Block(_, at)) => Some(at),
            (true, _) => None,
            (false, _) => self.older,
        }
    }

    /// The one that goes if what lies inside of this register's value goes with anything.
    /// Of a value that is lent for good, or by its own place, that is itself.
    pub(super) fn root(&self) -> Option<Value> {
        let its = self.what.at();
        match self.is_lent() {
            true if self.by == By::Always || its.is_some() && self.older == its => its,
            true => self.from,
            false => self.lies(),
        }
    }

    /// Something that owns memory may lie in its place, and nobody but the place says what.
    pub(super) fn is_left(&self) -> bool {
        let is_known = matches!(self.what, What::Block(..) | What::Any(..));
        self.owns && !(self.stored && is_known)
    }

    /// Something that owns memory lies in its place, as far as anybody can say.
    pub(super) fn has_something(&self) -> bool {
        self.owns
            && match self.what {
                What::Dead => self.waits || !self.is_seldom_left(),
                what if self.stored => what.may_own() && may_own(self.likely),
                _ => self.waits,
            }
    }

    /// Whether something waits there that the register had before the value it has now, or
    /// before the last one it had: the bytecode has written over that.
    pub(super) fn has_older(&self) -> bool {
        self.owns && self.waits && (self.what == What::Dead || !self.stored)
    }

    /// So it is with a register that nobody reads, and mostly nothing lies there.
    pub(super) fn is_seldom_left(&self) -> bool {
        self.is_left() && self.what == What::Dead && !may_own(self.likely)
    }

    /// This register, which nobody reads, where something else may have come to its place
    /// than what the picture knows: who lets go of that asks the place. What hung on it is
    /// still told.
    pub(super) fn or_another(self) -> Reg {
        match self.owns {
            true => Reg {
                stored: false,
                older: self.lies(),
                likely: match self.is_seldom_left() {
                    true => self.likely,
                    false => Kinds::ANY,
                },
                waits: self.has_older(),
                is_late: false,
                ..Reg::LEFT
            },
            false => Reg::DEAD,
        }
    }

    /// Whether a way out of the body does the same with both: it writes a register to its
    /// place, and by whom that was lent is nothing to it.
    pub(super) fn leaves_as(&self, other: &Reg) -> bool {
        let says = |reg: &Reg| (reg.what, reg.stored, reg.owns, reg.counted);
        says(self) == says(other)
    }

    /// The same, but that something may have been left in its place, which seldom is so.
    pub(super) const LEFT: Reg = Reg {
        owns: true,
        likely: Kinds::NULL,
        ..Reg::DEAD
    };

    /// Whoever entered the body left it there.
    pub(super) const fn found(likely: Kinds) -> Reg {
        Reg {
            what: What::Unseen,
            null_of: None,
            stored: true,
            owns: true,
            likely,
            by: By::Nobody,
            from: None,
            older: None,
            waits: false,
            is_late: false,
            counted: false,
            is_new: false,
        }
    }

    pub(super) const NULL: Reg = Reg {
        what: What::Null,
        null_of: None,
        stored: false,
        owns: false,
        likely: Kinds::NULL,
        by: By::Nobody,
        from: None,
        older: None,
        waits: false,
        is_late: false,
        counted: false,
        is_new: false,
    };

    /// Nobody reads it before it is written, and its place owns nothing. So it is with
    /// each such register where a block begins, and with all above a call that is made.
    pub(super) const DEAD: Reg = Reg {
        what: What::Dead,
        null_of: None,
        stored: true,
        owns: false,
        likely: Kinds::ANY,
        by: By::Nobody,
        from: None,
        older: None,
        waits: false,
        is_late: false,
        counted: false,
        is_new: false,
    };
}

/// A list or a map that was read out of another on the way here.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct ReadOut {
    pub(super) what: Value,
    /// What it was read out of, and by which field or as an item.
    pub(super) of: Value,
    pub(super) by: By,
    /// Nothing has gone from such a place since, so it's there still.
    pub(super) lies: bool,
}

/// A map that was looked into.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Map {
    pub(super) block: Value,
    /// Where its first value lies if its word is a shape and nothing else.
    pub(super) first: Value,
    /// The word that says its shape ([`block::SHAPE`]). One that is the same as a shape is
    /// that shape's, and `first` is true. Else the shape has to be taken out of it, and the
    /// values are found by their address.
    pub(super) word: Value,
    /// The literal that it has the shape of, by its function and pc, where somebody
    /// asked: its fields lie where that one's keys say.
    pub(super) like: Option<(u32, u32)>,
    /// All of its keys, if this body made it and knows of each that it got since.
    pub(super) keys: Option<Keys>,
}

/// All keys that a map has, one after the other, and where they end.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Keys {
    /// Their names, by the number of the list ([`Walk::keys_of`]), if there are any.
    pub(super) list: Option<usize>,
    pub(super) many: usize,
    /// So many values have room where its first ones lie, or more.
    pub(super) room: usize,
    /// The call in place that made it, or zero ([`Context::within`](cig_native::Context)).
    pub(super) within: u32,
}

/// How the items of a list lie in it: as values, or as numbers or bools that are all of one kind.
/// Of those nothing in front of each says what it is (cig-script's decision 0056).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Form {
    Values,
    Ints,
    Floats,
    Bools,
}

impl Form {
    pub(super) const ALL: [Form; 4] = [Form::Values, Form::Ints, Form::Floats, Form::Bools];

    /// How a list lies whose items are all of this kind.
    pub(super) fn of(kinds: Kinds) -> Form {
        match tag_of(kinds) {
            Some(value::INT) => Form::Ints,
            Some(value::FLOAT) => Form::Floats,
            Some(value::BOOL) => Form::Bools,
            _ => Form::Values,
        }
    }

    /// What each item is, where the form says it.
    pub(super) fn tag(self) -> Option<u8> {
        match self {
            Form::Values => None,
            Form::Ints => Some(value::INT),
            Form::Floats => Some(value::FLOAT),
            Form::Bools => Some(value::BOOL),
        }
    }

    /// What the runtime calls it, where it makes a list of that form
    /// ([`cig_native::Helpers::new_flat`]).
    pub(super) fn kind(self) -> Option<u16> {
        match self {
            Form::Values => None,
            Form::Ints => Some(block::INTS),
            Form::Floats => Some(block::FLOATS),
            Form::Bools => Some(block::BOOLS),
        }
    }

    /// How many bytes an item takes.
    pub(super) fn size(self) -> i64 {
        match self {
            Form::Values => value::SIZE as i64,
            Form::Ints | Form::Floats => 8,
            Form::Bools => 1,
        }
    }

    /// So many items a list has room for that is made for its first ones, as the runtime gives one
    /// with the first push: 64 bytes of them.
    pub(super) fn first_ones(self) -> usize {
        64 / self.size() as usize
    }

    /// Where a list says how many items it has, if they lie so. It's zero there if not.
    pub(super) fn length(self) -> i32 {
        let at = match self {
            Form::Values => block::LIST_LEN,
            Form::Ints => block::LIST_INTS,
            Form::Floats => block::LIST_FLOATS,
            Form::Bools => block::LIST_BOOLS,
        };
        at as i32
    }
}

/// A list that was looked into, for items that lie in one form. Of a list that has another one
/// it says that there are none, and that's what an index is held against.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct List {
    pub(super) block: Value,
    pub(super) form: Form,
    pub(super) items: Value,
    pub(super) len: Value,
}

/// An item of a list that was looked at: the index is one of the list's, and it lies there.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Item {
    pub(super) block: Value,
    pub(super) form: Form,
    /// The list may be one of values. Then the item there is of the kind that the form says, and
    /// `at` is where its word lies, behind that.
    pub(super) or_a_value: bool,
    pub(super) index: Value,
    pub(super) at: Value,
    pub(super) holds: Holds,
}

/// What is known of what a field holds.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Holds {
    Nobody,
    /// A value of this tag.
    One(u8),
    This(What),
}

impl Holds {
    /// The value, where it is in hand.
    pub(super) fn what(self) -> Option<What> {
        match self {
            Holds::This(what) => Some(what),
            _ => None,
        }
    }

    pub(super) fn tag(self) -> Option<u8> {
        match self {
            Holds::Nobody => None,
            Holds::One(tag) => Some(tag),
            Holds::This(what) => what.tag(),
        }
    }
}

/// The field `name` of the map `block`: where it lies, and what it holds.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Field {
    pub(super) block: Value,
    pub(super) name: u32,
    pub(super) at: Value,
    /// `at` may be zero: the runtime gave what the field holds, of a map that has no
    /// shape or no such key.
    pub(super) or_nowhere: bool,
    /// Only `?.` has read it, which gives null where the map has no such key. A read
    /// without the question mark is an error there.
    pub(super) or_none: bool,
    pub(super) holds: Holds,
}

/// What the map `block` has under the text `key`: where it lies, and what it holds.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Keyed {
    pub(super) block: Value,
    pub(super) key: Value,
    /// Zero where the map has no such key.
    pub(super) at: Value,
    /// Somebody has seen that it isn't.
    pub(super) is_there: bool,
    pub(super) holds: Holds,
}

/// A sum, a difference or a product of two ints that is one: the question was asked.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Sum {
    pub(super) op: CheckedOp,
    pub(super) of: (Value, Value),
    pub(super) is: Value,
}

/// A variable that the function captured: where it lies, and what it holds.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Up {
    pub(super) up: u32,
    pub(super) at: Value,
    pub(super) holds: Holds,
}

/// A loop over a list, and how that lies for all that the text says, or the runs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Over {
    /// The loop's first pc.
    pub(super) pc: u32,
    /// The register with the list.
    pub(super) r: u32,
    pub(super) form: Form,
    /// Whether the list may be made one of values while the loop runs. Nothing in the loop writes to
    /// it, or else the loop has a copy. But the loop may have the list that others have, and somebody
    /// reads it who can't tell how his lists lie
    /// ([`Reach::may_be_made_plain`](crate::reach::Reach::may_be_made_plain)).
    pub(super) may_be_made_plain: bool,
}

/// Of so many lists a picture knows that they are lists of values ([`Picture::plain`]).
const PLAIN: usize = 16;

/// A list that is known to be one of values, whether it has any or not.
///
/// It chooses how its items lie when it gets its first memory. So one that has memory for values is a
/// list of these `for_good`, whoever runs. Any other may have none yet, and is one of values until
/// somebody puts something into it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Plain {
    pub(super) block: Value,
    pub(super) for_good: bool,
}

#[derive(Clone, Debug)]
pub(super) struct Picture {
    pub(super) regs: Vec<Reg>,
    pub(super) maps: Vec<Map>,
    pub(super) lists: Vec<List>,
    pub(super) items: Vec<Item>,
    /// The lists that are known to be lists of values.
    pub(super) plain: Vec<Plain>,
    /// The loops over a list whose lists lie as they expect: it was asked, and nobody can have changed
    /// it since.
    pub(super) walks: Vec<Over>,
    pub(super) fields: Vec<Field>,
    pub(super) keys: Vec<Keyed>,
    pub(super) ups: Vec<Up>,
    /// What was read out of which list or map since ways came together, each once: the last time.
    pub(super) read_out: Vec<ReadOut>,
    /// The tags of values that are ints or floats, whichever: something was reckoned with
    /// them that nothing else can do, and the way goes on. They own no memory.
    pub(super) numbers: Vec<Value>,
    /// What was reckoned of ints since ways came together.
    pub(super) sums: Vec<Sum>,
    /// Values that lie in one place more than they have holders for: one was stored somewhere, and
    /// the place where it lay gets something else in a moment. That one's holder is the new one's
    /// then ([`Walk::moves_in`]).
    pub(super) unheld: Vec<What>,
    /// The registers that have a holder of their value in their own place, as far as anybody is
    /// told, though it isn't written there yet: nothing that owns memory lies there.
    pub(super) unwritten: Vec<u32>,
    /// Bools that were asked on the way here, each with the answer.
    pub(super) truths: Vec<(Value, bool)>,
    /// Values that were held against a character of the program's, each with the byte that it is
    /// itself, or [`NO_BYTE`] where it is no text of one byte.
    pub(super) bytes: Vec<(What, Value)>,
    /// Indexes that name an item for certain, each with how many of them there are.
    pub(super) inside: Vec<(Value, Value)>,
    /// In a loop that counts: where its index stops ([`Most`]).
    pub(super) most: Option<Least>,
    /// How many steps were taken for what is still to come in this block.
    pub(super) ahead: i64,
    /// The body has left by now, whatever a run brings: a register is of another kind than
    /// it was taken for. No run comes here, and what the picture says of that register
    /// contradicts whoever took it so. The way ends behind the instruction, and nothing
    /// that is made elsewhere rests on it.
    pub(super) is_over: bool,
    /// The context says that the body's record is the innermost ([`Walk::is_innermost`]),
    /// whichever way one came here. A head knows that, and so does the runtime's way in. What
    /// one way has said in a block of its own is no reason: another way may lead past that.
    pub(super) innermost: bool,
}

impl Picture {
    /// The registers whose places have something older than what the bytecode has there.
    pub(super) fn waiting(&self) -> impl Iterator<Item = u32> + '_ {
        let all = (0u32..).zip(&self.regs);
        all.filter(|(_, reg)| reg.has_older()).map(|(r, _)| r)
    }

    /// Whether what register `r` is lent may go when something goes from the place of
    /// register `place`: it was lent from there, or it hangs on what lies there, or nobody
    /// knows.
    pub(super) fn may_go_from(&self, place: u32, r: u32) -> bool {
        let reg = &self.regs[r as usize];
        match reg.by {
            By::Field(_) | By::Item => {
                reg.from.is_none() || reg.from == self.regs[place as usize].lies()
            }
            by => by == By::Place(place) || by == By::Nobody,
        }
    }

    /// The value whose tag this is, is an int or a float.
    pub(super) fn is_number(&mut self, tag: Value) {
        if !self.numbers.contains(&tag) {
            self.numbers.push(tag);
        }
    }

    /// Whether a value is an int or a float for certain, though nobody knows which.
    pub(super) fn is_a_number(&self, what: What) -> bool {
        matches!(what, What::Any(tag, _) if self.numbers.contains(&tag))
    }

    /// The same, or it's known which.
    pub(super) fn is_any_number(&self, what: What) -> bool {
        matches!(what.tag(), Some(value::INT | value::FLOAT)) || self.is_a_number(what)
    }

    /// What a way out takes along: the registers. What is known of lists and maps is
    /// of no use there, but to a build that `audits` it.
    pub(super) fn of_a_way_out(&self, audits: bool) -> Picture {
        // Several ways may leave by one.
        let innermost = false;
        if audits {
            return Picture {
                innermost,
                ..self.clone()
            };
        }
        Picture {
            regs: self.regs.clone(),
            maps: Vec::new(),
            lists: Vec::new(),
            plain: Vec::new(),
            walks: Vec::new(),
            items: Vec::new(),
            fields: Vec::new(),
            keys: Vec::new(),
            ups: Vec::new(),
            read_out: Vec::new(),
            numbers: self.numbers.clone(),
            sums: Vec::new(),
            unheld: self.unheld.clone(),
            unwritten: self.unwritten.clone(),
            truths: Vec::new(),
            bytes: Vec::new(),
            inside: Vec::new(),
            most: None,
            ahead: self.ahead,
            is_over: self.is_over,
            innermost,
        }
    }

    /// What `what` was read out of last, on the way here.
    pub(super) fn came_from(&self, what: Value) -> Option<ReadOut> {
        self.read_out.iter().find(|out| out.what == what).copied()
    }

    /// `out` was read a moment ago.
    pub(super) fn is_read_out(&mut self, out: ReadOut) {
        /// In a long function the oldest one is forgotten.
        const MANY: usize = 16;
        self.read_out.retain(|older| older.what != out.what);
        if self.read_out.len() >= MANY {
            self.read_out.remove(0);
        }
        self.read_out.push(out);
    }

    /// Something may have gone from a place like `by`, or from any. What was read there may lie
    /// there no more.
    pub(super) fn goes_from(&mut self, by: Option<By>) {
        for out in &mut self.read_out {
            out.lies &= by.is_some_and(|by| by != out.by);
        }
    }

    /// The list at `block` is known to be one of values from here on, and that `for_good` if it has
    /// memory for them.
    pub(super) fn has_only_values(&mut self, block: Value, for_good: bool) {
        let mut all = self.plain.iter_mut();
        if let Some(known) = all.find(|known| known.block == block) {
            known.for_good |= for_good;
            return;
        }
        if self.plain.len() >= PLAIN {
            self.plain.remove(0);
        }
        self.plain.push(Plain { block, for_good });
    }

    /// The list at `block` may have nothing in it, and no memory for that either.
    pub(super) fn may_be_empty(&mut self, block: Value) {
        for known in self.plain.iter_mut().filter(|known| known.block == block) {
            known.for_good = false;
        }
    }

    /// Whether that is known of the list at `block`, and whether it's so for good.
    pub(super) fn is_plain(&self, block: Value) -> Option<bool> {
        let mut all = self.plain.iter();
        let known = all.find(|known| known.block == block)?;
        Some(known.for_good)
    }

    /// Some list has got longer or shorter, and any that is known may be that one.
    pub(super) fn forget_lists(&mut self) {
        self.lists.clear();
        self.items.clear();
        self.plain.retain(|known| known.for_good);
    }

    /// Somebody ran who may have changed any list, map or variable: what is known
    /// of them is gone.
    pub(super) fn forget(&mut self, is_shared: impl Fn(u32) -> bool) {
        self.goes_from(None);
        self.maps.clear();
        self.forget_lists();
        self.fields.clear();
        self.keys.clear();
        for up in &mut self.ups {
            if is_shared(up.up) {
                up.holds = Holds::Nobody;
            }
        }
    }
}

/// What is known of a value that another is written over.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Older {
    Unknown,
    /// It has this tag.
    Is(u8),
    /// An int or a float.
    Number,
}

impl Older {
    /// Whether it may own memory.
    pub(super) fn may_own(self) -> bool {
        match self {
            Older::Unknown => true,
            Older::Is(tag) => tag >= value::OWNS,
            Older::Number => false,
        }
    }
}

/// A way to a block: where its code ends, and the picture there.
pub(super) struct Way {
    pub(super) block: Block,
    pub(super) picture: Picture,
    /// It comes from the VM, which said nothing of its registers.
    pub(super) unseen: bool,
    /// It comes from the second version of a block.
    pub(super) aside: bool,
    /// It is the short way of a call, and goes on behind that ([`crate::splice`]).
    pub(super) short: bool,
}

/// How a register's value is kept where ways come together.
#[derive(Clone, Copy, Debug)]
pub(super) enum Kept {
    /// Every way has it: null, a constant, or a value made before they parted.
    Same,
    One(Variable),
    /// The tag and the payload.
    Two(Variable, Variable),
    /// In its place in the frame, or nobody reads it.
    Frame,
}

/// What is known of a list or a map that a register holds all through a loop.
#[derive(Clone, Copy)]
pub(super) struct Asked {
    pub(super) r: u32,
    pub(super) is: u8,
    pub(super) first: Variable,
    pub(super) other: Variable,
    /// As [`Map::like`], of a map.
    pub(super) like: Option<(u32, u32)>,
    /// How the loop expects the items of a list to lie.
    pub(super) form: Form,
}

/// Which map a head knows a field of: the one in a register, or an item that it knows, by its
/// number in [`Head::ahead`]. And which list it knows the length of: one of those, or one that
/// lies in a field, by that one's number in [`Head::known`].
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Whose {
    Reg(u32),
    Item(usize),
    Field(usize),
}

/// A field that is known all through a loop, or that every way to a block knows of its own map.
#[derive(Clone, Copy)]
pub(super) struct Known {
    pub(super) of: Whose,
    pub(super) name: u32,
    pub(super) at: Variable,
    /// As [`Field::or_nowhere`].
    pub(super) or_nowhere: bool,
    /// As [`Field::or_none`].
    pub(super) or_none: bool,
    pub(super) holds: Holds,
    pub(super) value: Option<Variable>,
    /// Of a list that it holds.
    pub(super) into: Option<Inside>,
}

/// What a head knows of a list that lies in an item or a field: where its items lie and how many
/// there are, in the form that it's expected to have.
#[derive(Clone, Copy)]
pub(super) struct Inside {
    pub(super) items: Variable,
    pub(super) len: Variable,
    pub(super) form: Form,
    /// The list may have numbers, for all that anybody can say. Whoever comes to the head makes it
    /// one of values first ([`Walk::as_values`]).
    pub(super) is_open: bool,
}

impl Inside {
    /// Variables for a list of this form.
    pub(super) fn of(b: &mut Builder, (form, is_open): (Form, bool)) -> Inside {
        Inside {
            items: b.declare_var(ADDRESS),
            len: b.declare_var(types::I64),
            form,
            is_open,
        }
    }

    /// All of them, with their types.
    pub(super) fn variables(&self) -> impl Iterator<Item = (Variable, Type)> {
        [(self.items, ADDRESS), (self.len, types::I64)].into_iter()
    }

    /// What they get where the list is this one.
    pub(super) fn gets(&self, list: &List) -> impl Iterator<Item = (Variable, Value)> {
        [(self.items, list.items), (self.len, list.len)].into_iter()
    }
}

/// An item that every turn of a loop reads, of the list in one register and by the index in
/// another, both of which the loop leaves alone. Each way in reads it. Or one that is read
/// where ways have come together, and that every way knows by an index of its own.
pub(super) struct Ahead {
    pub(super) list: u32,
    pub(super) index: u32,
    pub(super) likely: Kinds,
    pub(super) at: Variable,
    pub(super) kept: Kept,
    /// How the list's items lie, this one among them.
    pub(super) form: Form,
    /// As [`Known::into`], of an item that is a list.
    pub(super) into: Option<Inside>,
    /// As [`Map::like`], of an item that is a map.
    pub(super) like: Option<(u32, u32)>,
    /// Where the list has no such item the second version goes on: the item is read right behind
    /// the head, whoever comes there, and no run says that it's always one of the list's.
    pub(super) or_second: bool,
    /// Where the list has no such item the body leaves, and the runtime counts that.
    pub(super) counts: bool,
}

/// Where a loop that counts stops: at its limit, or at the length of a list that every turn reads
/// at its index, if one of those is less. So no turn asks whether there's such an item. If it
/// stops in front of its limit, the turn that has none is the VM's.
///
/// The loop's head has one, and so has the end of a turn whose ways don't all know the lists.
pub(super) struct Most {
    /// The loop's first pc.
    pub(super) pc: u32,
    /// Its first register: its index, and behind that its limit.
    pub(super) a: u32,
    pub(super) var: Variable,
    /// The lists: those in registers, and items and fields that the head knows.
    pub(super) of: Vec<Whose>,
    /// And the lengths of others, which all the ways know as one value.
    pub(super) same: Vec<Value>,
    /// Whether a turn begins here. Its index is inside of the lists then.
    pub(super) begins: bool,
}

/// The least of a limit and of some lengths, as [`Most`] says. It's the least of just those: of a
/// list that has another length by now it says nothing.
#[derive(Clone, PartialEq, Debug)]
pub(super) struct Least {
    /// The loop's first pc.
    pub(super) pc: u32,
    pub(super) is: Value,
    pub(super) lens: Vec<Value>,
}

/// The start of a block that several ways lead to.
pub(super) struct Head {
    pub(super) block: Block,
    pub(super) regs: Vec<(Reg, Kept)>,
    /// The registers that hold a list or every turn has an error ([`Walk::has_to_be_a_list`]), and
    /// whether it counts if one of them doesn't.
    pub(super) sure: Vec<(u32, bool)>,
    /// The registers that hold an int or a float and nothing else ([`Walk::has_a_number`]), of which
    /// nobody knows which it is.
    pub(super) either: Vec<u32>,
    /// What all the ways know of the same values.
    pub(super) maps: Vec<Map>,
    pub(super) lists: Vec<List>,
    pub(super) items: Vec<Item>,
    /// As [`Picture::plain`].
    pub(super) plain: Vec<Plain>,
    /// The registers that hold a list all through a loop which takes it for one of values where
    /// nobody can say how it lies. Whoever comes to the head makes it one ([`Walk::as_values`]).
    pub(super) made_plain: Vec<u32>,
    /// As [`Picture::walks`]. A way that doesn't know it of one asks, and so does every way into the
    /// loop itself.
    pub(super) walks: Vec<Over>,
    pub(super) fields: Vec<Field>,
    pub(super) keys: Vec<Keyed>,
    /// Keys that every way knows the place of, each by itself, with a variable for that.
    pub(super) placed: Vec<(Keyed, Variable)>,
    pub(super) ups: Vec<Up>,
    /// As [`Picture::numbers`].
    pub(super) numbers: Vec<Value>,
    /// As [`Picture::read_out`].
    pub(super) read_out: Vec<ReadOut>,
    /// As [`Picture::inside`] and [`Picture::most`].
    pub(super) inside: Vec<(Value, Value)>,
    pub(super) stops: Option<Least>,
    /// Of a loop that counts, or of the end of its turn.
    pub(super) most: Option<Most>,
    pub(super) asked: Vec<Asked>,
    pub(super) known: Vec<Known>,
    pub(super) ahead: Vec<Ahead>,
    /// The registers in which every way has a character whose byte it knows, with a variable
    /// for that, and whether each of them is a byte for certain ([`Walk::letters`]).
    pub(super) letters: Vec<(u32, Variable, bool)>,
    /// The registers that nobody reads and that a turn makes something for. That waits in
    /// its place for the next one.
    pub(super) anew: BTreeSet<u32>,
    /// The registers whose places the head takes for empty ones though a turn may leave
    /// something there, each way in having emptied them.
    pub(super) empty: BTreeSet<u32>,
    /// Values that a register has on every way, though not each way asked what it is, and the
    /// register. Where a field or an item is known to hold one of them, it holds what the
    /// register's variable has.
    pub(super) shared: Vec<(What, u32)>,
    /// As [`Picture::unwritten`], if it's so on every way.
    pub(super) unwritten: Vec<u32>,
    /// As [`Picture::truths`] and [`Picture::bytes`], if all of them say so.
    pub(super) truths: Vec<(Value, bool)>,
    pub(super) bytes: Vec<(What, Value)>,
    /// Whoever comes here has seen to it that the context says so ([`Picture::innermost`]).
    pub(super) innermost: bool,
}

/// A place where the body leaves.
pub(super) struct Exit {
    pub(super) block: Block,
    pub(super) pc: u32,
    pub(super) picture: Picture,
    /// The runtime counts it ([`super::LEFT_ON_A_GUESS`]).
    pub(super) counts: bool,
}

/// An operand: a register, or one of the function's constants.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Of {
    Reg(u32),
    Const(u32),
}

/// What an operand is expected to be.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Is {
    /// An int or a float: which, its tag says.
    Number(u8),
    /// One of both.
    Either,
    /// A value of this tag, which is no number.
    Another(u8),
    Nobody,
}

/// The kinds of the values of a type, where it says one.
pub(super) fn kinds_of_type(ty: Ty) -> Option<Kinds> {
    match ty {
        Ty::Null => Some(Kinds::NULL),
        ty => tag_of_type(ty).map(kinds_with),
    }
}

/// The tag of the values of a type that own no memory.
pub(super) fn tag_of_type(ty: Ty) -> Option<u8> {
    match ty {
        Ty::Bool => Some(value::BOOL),
        Ty::Int => Some(value::INT),
        Ty::Float => Some(value::FLOAT),
        _ => None,
    }
}

/// The kinds of the values in a record.
pub(in crate::body) fn kinds_in(seen: TagSet) -> Kinds {
    let each = (0..value::TAG_COUNT).filter(|tag| seen.bits() >> tag & 1 != 0);
    each.fold(Kinds::default(), |all, tag| all.or(kinds_with(tag)))
}

/// What is expected of a value where the program says `kinds` and a record `seen`:
/// what both say, or the record where they agree on nothing.
pub(super) fn narrower(kinds: Kinds, seen: Kinds) -> Kinds {
    if seen == Kinds::default() {
        return kinds;
    }
    match kinds.both(seen) {
        both if both == Kinds::default() => seen,
        both => both,
    }
}

/// The kinds of a value of `tag`.
pub(super) fn kinds_with(tag: u8) -> Kinds {
    match tag {
        value::NULL => Kinds::NULL,
        value::BOOL => Kinds::BOOL,
        value::INT => Kinds::INT,
        value::FLOAT => Kinds::FLOAT,
        value::STR => Kinds::TEXT,
        value::LIST => Kinds::LIST,
        value::MAP => Kinds::MAP,
        value::FUNC => Kinds::FUNCTION,
        _ => Kinds::ANY,
    }
}

/// Whether a value of these kinds may own memory.
pub(super) fn may_own(kinds: Kinds) -> bool {
    let all = [Kinds::TEXT, Kinds::LIST, Kinds::MAP, Kinds::FUNCTION];
    all.iter().any(|kind| kinds.may_be(*kind))
}

/// Whether an instruction makes something, which nobody else has yet, or has somebody make
/// it: a list, a map, a function or a text, or whatever a call gives.
pub(super) fn makes_one(d: &DecodedInstr) -> bool {
    let is_literal = matches!(d.op, Op::LISTOF | Op::MAPOF | Op::NEWLIST | Op::NEWMAP);
    let is_a_text = matches!(d.op, Op::INTERP | Op::INTERP_L);
    let calls = [
        Op::CALL,
        Op::CALLF,
        Op::CALLB,
        Op::CALLB_L,
        Op::CALLM,
        Op::CALLM_L,
    ];
    is_literal || is_a_text || d.op == Op::CLOSURE || calls.contains(&d.op)
}

/// Whether what each of several ways knows (`all`) is worth to be known where they come together:
/// at most one of them knows nothing. And which tag it has, if that is one and no guess: a way
/// that knows nothing asks for the one that is `expected`, as whoever comes behind would.
pub(super) fn same_tag(all: &[Option<What>], expected: Option<u8>) -> Option<Option<u8>> {
    let mut known = all.iter().flatten();
    let tag = known.next()?.tag();
    let lacks = all.iter().filter(|what| what.is_none()).count();
    if lacks > 1 || tag == Some(value::NULL) {
        return None;
    }
    let is_one = known.all(|what| what.tag() == tag);
    let is_expected = |tag: &u8| expected == Some(*tag) || lacks == 0;
    let is_one_kind = |tag: &u8| tag_of(kinds_with(*tag)) == Some(*tag);
    Some(tag.filter(|tag| is_one && is_expected(tag) && is_one_kind(tag)))
}

/// The literal that `picture` knows a map to have the shape of.
pub(super) fn like_in(picture: &Picture, what: What) -> Option<(u32, u32)> {
    let What::Block(value::MAP, block) = what else {
        return None;
    };
    let map = picture.maps.iter().find(|map| map.block == block)?;
    map.like
}

/// The payload that is known by its tag.
pub(super) fn payload(what: What) -> Option<Value> {
    match what {
        What::Bool(v) | What::Int(v) | What::Float(v) | What::Block(_, v) => Some(v),
        _ => None,
    }
}
