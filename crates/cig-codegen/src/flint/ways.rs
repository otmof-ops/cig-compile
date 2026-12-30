// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! The ways from block to block, for whoever moves a step from one to
//! another: which blocks every way to a block passes, and which loops it is
//! in.
//!
//! The blocks that every way to a block passes lie one above the other, and
//! the nearest of them is the one *above* it. So the blocks are a tree, with
//! the first one at its top (Cooper, Harvey and Kennedy).
//!
//! A loop here has one block every way into it passes, and it is named by
//! that one. A circle that is entered in more places than one is none: what
//! is moved into it is as right as anywhere, and may be done more often.

use crate::ir::{Block, Function};

pub(super) struct Ways {
    /// The blocks a way leads to, each behind all that every way to it
    /// passes.
    pub order: Vec<Block>,
    /// For each block the ones that go on in it, one as often as it does.
    pub into: Vec<Vec<Block>>,
    /// For each block its place in `order`.
    place: Vec<usize>,
    /// For each block the one above it. The first one's is itself.
    above: Vec<Block>,
    /// For each block its number when the tree is walked, and how many are
    /// below it, itself counted.
    number: Vec<(usize, usize)>,
    /// For each block the innermost loop it is in. A loop's own first block
    /// has the loop around it here.
    around: Vec<Option<Block>>,
    /// Whether a loop begins with the block.
    turns: Vec<bool>,
}

impl Ways {
    pub fn of(f: &Function) -> Ways {
        let blocks = f.blocks();
        let first = f.filled().next().expect("a block is filled");
        let mut order = Vec::with_capacity(blocks);
        let (mut seen, mut open) = (vec![false; blocks], vec![(first, false)]);
        while let Some((block, left)) = open.pop() {
            if left {
                order.push(block);
            } else if !std::mem::replace(&mut seen[block.index()], true) {
                open.push((block, true));
                f.each_way(block, |to| {
                    if !seen[to.index()] {
                        open.push((to, false));
                    }
                });
            }
        }
        order.reverse();
        let mut into = vec![Vec::new(); blocks];
        let mut place = vec![usize::MAX; blocks];
        for (n, block) in order.iter().enumerate() {
            place[block.index()] = n;
            f.each_way(*block, |to| into[to.index()].push(*block));
        }
        let mut this = Ways {
            above: vec![first; blocks],
            number: vec![(0, 0); blocks],
            around: vec![None; blocks],
            turns: vec![false; blocks],
            order,
            into,
            place,
        };
        this.find_above();
        this.count();
        this.find_loops();
        this
    }

    fn find_above(&mut self) {
        let mut known = vec![false; self.above.len()];
        known[self.order[0].index()] = true;
        loop {
            let mut changed = false;
            for block in &self.order[1..] {
                let n = block.index();
                let ways = self.into[n].iter().filter(|from| known[from.index()]);
                let above = ways.copied().reduce(|a, b| self.both(a, b));
                let above = above.expect("a way from a block before it");
                changed |= !known[n] || self.above[n] != above;
                (known[n], self.above[n]) = (true, above);
            }
            if !changed {
                return;
            }
        }
    }

    fn count(&mut self) {
        let mut below = vec![1; self.above.len()];
        for block in self.order[1..].iter().rev() {
            below[self.above[block.index()].index()] += below[block.index()];
        }
        let mut next = vec![0; self.above.len()];
        for (n, block) in self.order.iter().enumerate() {
            let above = self.above[block.index()].index();
            let number = if n == 0 { 0 } else { next[above] };
            next[above] = number + below[block.index()];
            next[block.index()] = number + 1;
            self.number[block.index()] = (number, below[block.index()]);
        }
    }

    /// The loops inside before the ones around them.
    fn find_loops(&mut self) {
        for n in (0..self.order.len()).rev() {
            let first = self.order[n];
            let own = self.into[first.index()].clone();
            let mut open: Vec<Block> = own.into_iter().filter(|w| self.passes(first, *w)).collect();
            self.turns[first.index()] = !open.is_empty();
            while let Some(mut block) = open.pop() {
                // The outermost loop it is known to be in.
                while let Some(around) = self.around[block.index()] {
                    if around == first {
                        break;
                    }
                    block = around;
                }
                if block != first && self.around[block.index()].is_none() {
                    self.around[block.index()] = Some(first);
                    open.extend(self.into[block.index()].iter().copied());
                }
            }
        }
    }

    /// The last block that every way to this one passes before it. The first one's is itself.
    pub fn above(&self, block: Block) -> Block {
        self.above[block.index()]
    }

    /// Whether every way to `to` passes `block`, or it is that one.
    pub fn passes(&self, block: Block, to: Block) -> bool {
        let ((from, below), (at, _)) = (self.number[block.index()], self.number[to.index()]);
        (from..from + below).contains(&at)
    }

    /// The last block that every way to the one and to the other passes.
    pub fn both(&self, mut a: Block, mut b: Block) -> Block {
        while a != b {
            match self.place[a.index()] > self.place[b.index()] {
                true => a = self.above[a.index()],
                false => b = self.above[b.index()],
            }
        }
        a
    }

    /// The innermost loop a block is in.
    pub fn inside(&self, block: Block) -> Option<Block> {
        match self.turns[block.index()] {
            true => Some(block),
            false => self.around[block.index()],
        }
    }

    /// The loop around the one that begins with the block.
    pub fn around(&self, first: Block) -> Option<Block> {
        self.around[first.index()]
    }

    /// The last block on the way to `to` that is in no loop `from` is not in:
    /// what is made in `from` once is made there no more often. Every way to
    /// `to` passes `from`.
    pub fn out_of_loops(&self, mut to: Block, from: Block) -> Block {
        let has = |circle: Block| {
            let mut own = self.inside(from);
            while let Some(one) = own {
                if one == circle {
                    return true;
                }
                own = self.around[one.index()];
            }
            false
        };
        while let Some(circle) = self.inside(to).filter(|circle| !has(*circle)) {
            // Above its first block, all of it is left.
            to = self.above[circle.index()];
        }
        to
    }
}
