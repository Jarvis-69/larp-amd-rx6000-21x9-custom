//! Clean-up of a finished module before it is written: the lowering emits
//! one instruction after another as the console code names them, and
//! nothing stands between it and the driver's compiler. Every pass here is
//! exact: the module computes the same values and has the same effects for
//! every input.
//!
//! - [`DEAD`]: instructions without an effect whose result nothing reads
//!   are left out (the lowering computes every dword of every register a
//!   console instruction writes; a guarded write reads the register's old
//!   value whether anything reads the new one or not).
//! - [`FOLD`]: integer arithmetic on constants is done here, and identities
//!   (`x + 0`, `x & -1`, a select between a value and itself, a cast there
//!   and back, a join of one value) give their operand. Float arithmetic is
//!   left alone: `x + 0.0` and `x * 1.0` are not `x` for every `x`.
//! - [`REUSE`]: an instruction without an effect whose operands are those
//!   of an earlier one that every path to it has run gives that one's
//!   result (a descriptor handle made again in each block, an index clamped
//!   again, a register read as a float again).
//! - [`FACTS`]: in the blocks only one side of a branch leads to, the
//!   branch's condition is that side's constant, and so is what the
//!   condition was made of (both terms of an `and` that held, the opposite
//!   comparison). The lowering branches on a lane's condition and then
//!   guards each instruction behind the branch with the same condition.
//! - [`LOADS`]: within a block, a read of the same place as an earlier read
//!   gives that one's result while no store, atomic, barrier or other call
//!   with an effect stands between them (another thread's unsynchronised
//!   store may fall between any two reads or before both: the title's code
//!   cannot tell which).
//! - [`FIXED`]: a read of a buffer the program cannot change gives the
//!   result of the same read in a block above it (one every path to it has
//!   run), as a value without an effect does: in a program that stores to
//!   no buffer, every buffer read; in any program, the reads of the host's
//!   own tables (the lists of view slots, the views' shifts and strides).
//!   The handles and bounds made from a slot so read are then one value
//!   for [`REUSE`]. A read whose first place is inside a branch or a loop
//!   stays there. Not by the view's kind alone: a program can hold a
//!   writable view of memory its read-only views lie in (one of the whole
//!   graphics heap, where its constants are).
//! - [`JUMPS`]: a block with nothing in it but a jump is left out; the blocks
//!   that branch to it branch to where it jumps (compute programs only, unless
//!   [`JUMPS_ALL`]).
//! - [`TAILS`]: a join inside a loop that a branch's region is entered by
//!   from the side (the console compiler's tail merging) is copied into each
//!   block that branches to it, so every path runs its own copy.
//! - [`HOIST`] (opt-in, larpcity#5949): a `dx.op.createHandleFromHeap` of a
//!   uniform index, its `dx.op.annotateHandle`, and the pure instructions that cannot trap
//!   its index is made from move up to a block that dominates them: out of
//!   a loop whose blocks do not make the index, or to the nearest common
//!   dominator of the blocks that make the same handle, where [`REUSE`]
//!   makes the copies one. A handle is made, not read: making it on paths
//!   that never use it reads and writes nothing.
//!
//! [`JUMPS`] and [`TAILS`] are ported from `Edynu/larp-amd-rdna`.
//!
//! Which passes run is `emit::shader_opt()` (`LARP_SHADER_OPT`), part of
//! the translation and so of the shader cache's key.

use std::collections::HashMap;

mod guarded_facts;

use super::{
    Attr, Bin, Cast, Const, Func, MdDef, Module, Op, Term, Ty, TypeDef, V, for_each_operand, pred,
    successors,
};
use crate::emit::shader::{ROOT_CBV_SPACE, SLOT_SHIFTS, SLOT_STRIDES, SLOT_TABLES};

/// Dead-code elimination.
pub const DEAD: u32 = 1;
/// Constants folded, identities removed.
pub const FOLD: u32 = 2;
/// One instruction for one value.
pub const REUSE: u32 = 4;
/// What a branch taken says about its condition.
pub const FACTS: u32 = 8;
/// One read for one place within a block, while nothing is stored.
pub const LOADS: u32 = 16;
/// One read for one place of a buffer the program cannot change, over the
/// blocks above it.
pub const FIXED: u32 = 64;
/// Not a pass over the module: the lowering of a first-lane read in a
/// wave64 program run as two host waves skips the exchange that asks which
/// half has a lane where every lane is in EXEC (`lower.rs`,
/// `v_readfirstlane_b32`).
pub const FIRST: u32 = 32;
/// A block that only jumps on is left out ([`Module::forward`]), in compute
/// programs. One of the passes that run by default ([`ALL`]);
/// `LARP_SHADER_OPT=639` leaves it out (`127` it and [`TAILS`]).
pub const JUMPS: u32 = 128;
/// Not a pass: [`JUMPS`] in programs of every stage, not only compute ones.
/// In the intro cutscene on an RX 6900 XT the pixel programs lost a little
/// more with it than they gained (Edynu's measurements).
pub const JUMPS_ALL: u32 = 256;
/// A join entered from the side inside a loop is copied into each block
/// that branches to it ([`Module::tails`]), in programs of every stage,
/// after [`DEAD`] and [`JUMPS`]. One of the passes that run by default
/// ([`ALL`]); `LARP_SHADER_OPT=255` leaves it out.
pub const TAILS: u32 = 512;
/// Uniform heap handles, and the pure instructions their index is made
/// from, made once in a block above the loops and branches that use them
/// ([`Module::hoist_handles`], larpcity#5949). Not one of the passes that
/// run by default ([`ALL`]): `LARP_SHADER_OPT` names it (1024; LarpCity's
/// bit 128 is [`JUMPS`] here).
pub const HOIST: u32 = 1024;
/// Backward demand propagation of dominating branch/select/conjunction
/// facts ([`Module::simplify_guarded_uses`], larpcity#5974). Not one of the
/// passes that run by default ([`ALL`]): `LARP_SHADER_OPT` names it (4096;
/// LarpCity's bit 512 is [`TAILS`] here).
pub const GUARDED: u32 = 4096;
/// The passes over the module.
pub const MODULE: u32 =
    DEAD | FOLD | REUSE | FACTS | LOADS | FIXED | JUMPS | TAILS | HOIST | GUARDED;
/// The opt-in passes: named by `LARP_SHADER_OPT`, never run by default.
pub const OPT_IN: u32 = HOIST | GUARDED;
/// The passes that run when `LARP_SHADER_OPT` names none.
pub const ALL: u32 = (MODULE & !OPT_IN) | FIRST;
/// Every pass `LARP_SHADER_OPT` can name.
pub const KNOWN: u32 = ALL | JUMPS_ALL | OPT_IN;

/// What the instructions a module writes use, of the features a shader
/// declares by flag (the validator's "flags must match usage").
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Usage {
    /// An actual 16-bit float, after dead instructions have been removed.
    pub native_half: bool,
    /// A wave or quad operation.
    pub wave_ops: bool,
    /// A 64-bit integer, as a result or an operand.
    pub int64: bool,
    /// A typed load of several components from a UAV.
    pub typed_uav_loads: bool,
    /// A handle from the view heap.
    pub heap_views: bool,
    /// A handle from the sampler heap.
    pub heap_samplers: bool,
    /// A 64-bit atomic.
    pub atomic64: bool,
}

/// What makes two instructions without an effect the same value.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Key {
    Bin(u8, u8, V, V),
    Cast(u8, Ty, V),
    Cmp(u8, V, V),
    Select(V, V, V),
    Extract(V, u32),
    Call(u32, Vec<V>),
    Gep(Ty, V, Vec<V>),
    Load(V),
}

/// The blocks reached from the entry, each after the blocks that dominate
/// it, and each block's children in the dominator tree.
struct Tree {
    order: Vec<usize>,
    idom: Vec<usize>,
    children: Vec<Vec<usize>>,
    /// Per block: the reached blocks that branch to it, once per edge.
    preds: Vec<Vec<usize>>,
}

/// Whether block `a` dominates block `b` (both reached; see [`Tree::idom`]).
pub(super) fn dominates(idom: &[usize], a: usize, mut b: usize) -> bool {
    if a >= idom.len() || b >= idom.len() || idom[a] == usize::MAX || idom[b] == usize::MAX {
        return false;
    }
    loop {
        if b == a {
            return true;
        }
        if b == 0 {
            return false;
        }
        let d = idom[b];
        if d == b || d == usize::MAX {
            return false;
        }
        b = d;
    }
}

/// [`HOIST`]: the shape of a handle and of the instructions its index is
/// made from, so that copies in different blocks compare equal. A value
/// [`Module::hoistable_index`] does not look through stays itself
/// ([`HandleSig::Inst`]).
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum HandleSig {
    Global(u32),
    Func(u32),
    Int(u32, u64),
    Const(u32),
    Inst(u32),
    Bin(u8, Ty, Box<HandleSig>, Box<HandleSig>),
    Cast(u8, Ty, Box<HandleSig>),
    Extract(Box<HandleSig>, u32),
    Call(u32, Vec<HandleSig>),
}

impl HandleSig {
    fn nodes(&self) -> usize {
        match self {
            Self::Bin(_, _, a, b) => 1 + a.nodes() + b.nodes(),
            Self::Cast(_, _, a) | Self::Extract(a, _) => 1 + a.nodes(),
            Self::Call(_, args) => 1 + args.iter().map(Self::nodes).sum::<usize>(),
            _ => 1,
        }
    }
}

/// The comparison that holds exactly when `p` does not (floats 0-15,
/// integers 32-41).
fn opposite(p: u8) -> u8 {
    match p {
        0..=15 => 15 - p,
        pred::EQ => pred::NE,
        pred::NE => pred::EQ,
        pred::IUGT => pred::IULE,
        pred::IULE => pred::IUGT,
        pred::IUGE => pred::IULT,
        pred::IULT => pred::IUGE,
        pred::SGT => pred::SLE,
        pred::SLE => pred::SGT,
        pred::SGE => pred::SLT,
        _ => pred::SGE,
    }
}

/// What holds in the block being walked: values that are a known bit there,
/// and comparisons (by their operands) with a known outcome.
#[derive(Default)]
struct Facts {
    bits: HashMap<V, bool>,
    compares: HashMap<(u8, V, V), bool>,
}

/// The facts a block added, to forget when its part of the tree is done.
#[derive(Default)]
struct Learned {
    bits: Vec<V>,
    compares: Vec<(u8, V, V)>,
}

fn mask(bits: u32) -> u64 {
    if bits >= 64 { !0 } else { (1 << bits) - 1 }
}

/// `x` of `bits` bits as a signed number.
fn signed(bits: u32, x: u64) -> i64 {
    if bits < 64 && x >> (bits - 1) & 1 != 0 {
        (x | !mask(bits)) as i64
    } else {
        x as i64
    }
}

/// What `v` stands for after the replacements so far.
fn resolve(repl: &[Option<V>], mut v: V) -> V {
    while let V::Inst(i) = v {
        match repl[i as usize] {
            Some(r) => v = r,
            None => break,
        }
    }
    v
}

/// Replaces every value `op` reads by `f` of it.
fn map_operands(op: &mut Op, mut f: impl FnMut(V) -> V) {
    match op {
        Op::Bin(_, a, b) | Op::Cmp(_, a, b) | Op::Store(a, b) | Op::AtomicRmw(_, a, b) => {
            *a = f(*a);
            *b = f(*b);
        }
        Op::Cast(_, v) | Op::Extract(v, _) | Op::Load(v) => *v = f(*v),
        Op::Select(a, b, c) | Op::CmpXchg(a, b, c) => {
            *a = f(*a);
            *b = f(*b);
            *c = f(*c);
        }
        Op::Call(_, args) => args.iter_mut().for_each(|a| *a = f(*a)),
        Op::Phi(inc) => inc.iter_mut().for_each(|x| x.0 = f(x.0)),
        Op::Gep(_, p, idx) => {
            *p = f(*p);
            idx.iter_mut().for_each(|i| *i = f(*i));
        }
    }
}

/// What a call does besides returning its result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Effect {
    /// Nothing, and the result depends on the arguments alone for the whole
    /// run of the shader (arithmetic, handles, inputs, constant buffers,
    /// resource sizes).
    Pure,
    /// Nothing, but the result depends on memory a store may change
    /// (buffer and texture reads).
    Reads,
    /// Nothing, but the result depends on which lanes run the instruction
    /// (wave and quad operations).
    Lanes,
    /// Stores, atomics, barriers, outputs, discards: always kept.
    Writes,
}

pub(super) fn effect(f: &Func) -> Effect {
    let name = f.name.strip_prefix("dx.op.").unwrap_or(&f.name);
    match f.attr {
        Some(Attr::ReadNone) => Effect::Pure,
        // A shader cannot write a constant buffer or resize a resource.
        Some(Attr::ReadOnly)
            if name.starts_with("cbufferLoadLegacy") || name.starts_with("getDimensions") =>
        {
            Effect::Pure
        }
        Some(Attr::ReadOnly) if name.starts_with("wave") => Effect::Lanes,
        Some(Attr::ReadOnly) => Effect::Reads,
        // Declared with the attribute of calls that have effects, and have
        // none: they read the other lanes' values.
        _ if name.starts_with("wave") || name.starts_with("quad") => Effect::Lanes,
        _ => Effect::Writes,
    }
}

impl Module {
    /// Runs the clean-up passes named in `passes` ([`ALL`]: every one).
    pub(crate) fn optimise(&mut self, passes: u32) {
        if passes & (FOLD | REUSE | FACTS | LOADS | FIXED | HOIST | GUARDED) != 0 {
            // Values merged in one round can make two joins the same in
            // the next (a loop's registers that only go round), and a
            // branch that goes one way leaves blocks with one way in.
            for _ in 0..4 {
                // Handles first: the copies lifted to one block are one
                // value for this round's [`REUSE`].
                let mut changed = passes & HOIST != 0 && self.hoist_handles();
                if passes & (FOLD | REUSE | FACTS | LOADS | FIXED) != 0 {
                    changed |= self.merge(passes);
                }
                if passes & GUARDED != 0 {
                    changed |= self.simplify_guarded_uses();
                }
                if passes & FOLD != 0 {
                    changed |= self.prune();
                }
                if passes & FIXED != 0 {
                    changed |= self.hoist_loops(passes);
                }
                if !changed {
                    break;
                }
            }
        }
        if passes & JUMPS != 0 {
            self.forward();
        }
        if passes & DEAD != 0 {
            self.drop_dead();
            // Blocks the dead code left empty are left out too (bc6ca78d5425c179 145 to 129
            // VGPRs on an RX 6900 XT, 39f0e9aeb156a61c the same).
            if passes & JUMPS != 0 {
                self.forward();
            }
        }
        // Last: on the blocks as they are written (a join's size, which blocks are empty).
        if passes & TAILS != 0 {
            self.tails();
        }
    }

    /// [`JUMPS`]: a block with no joins and no instructions that only jumps
    /// on is left out. The blocks that branch to it branch to its target
    /// instead, and the target's joins take what they took from it from each
    /// of them. Left as it is: the entry, a block that jumps to itself, a
    /// block a branch reaches by both of its ways, and a block one of whose
    /// predecessors already reaches the target another way (the join would
    /// need one value for that predecessor where it has two).
    ///
    /// Exact: a value a join takes from the left-out block is defined in a
    /// block above it (or is a constant), and a block above it is above each
    /// block that branches to it.
    ///
    /// Why: AMD's D3D12 compiler (RDNA 2) keeps separate registers and merges
    /// for each path through such a block. Leaving them out, as DXC's
    /// `-simplifycfg` does, took 577248728544d74b from 96 to 48 VGPRs and
    /// 8cb27ccf2d50c606 from 160 to 96 (Edynu's `docs/amd-rdna2-performance-notes.md`).
    /// A loop left with several back edges gets one latch again afterwards
    /// ([`Module::single_latches`], before the module is written).
    pub(super) fn forward(&mut self) -> bool {
        let n = self.blocks.len();
        let reached = self.reached();
        // Per block: the reached blocks that branch to it, once per edge.
        let mut preds: Vec<Vec<usize>> = vec![Vec::new(); n];
        for b in (0..n).filter(|&b| reached[b]) {
            for &s in successors(self.blocks[b].term).iter() {
                preds[s].push(b);
            }
        }
        let mut changed = false;
        for e in 1..n {
            let Some(Term::Br(t)) = self.blocks[e].term else {
                continue;
            };
            let empty = self.blocks[e].phis.is_empty() && self.blocks[e].body.is_empty();
            if !reached[e] || !empty || t == e || preds[e].is_empty() {
                continue;
            }
            let from = preds[e].clone();
            let twice = from.iter().enumerate().any(|(k, p)| from[..k].contains(p));
            if twice || from.iter().any(|p| preds[t].contains(p)) {
                continue;
            }
            for &p in &from {
                self.blocks[p].term = match self.blocks[p].term {
                    Some(Term::Br(_)) => Some(Term::Br(t)),
                    Some(Term::CondBr(c, a, b)) => {
                        Some(Term::CondBr(c, if a == e { t } else { a }, if b == e { t } else { b }))
                    }
                    other => other,
                };
            }
            for k in 0..self.blocks[t].phis.len() {
                let p = self.blocks[t].phis[k];
                if let Op::Phi(incoming) = &mut self.insts[p as usize].op
                    && let Some(at) = incoming.iter().position(|&(_, b)| b == e)
                {
                    let (v, _) = incoming.remove(at);
                    incoming.extend(from.iter().map(|&q| (v, q)));
                }
            }
            preds[t].retain(|&q| q != e);
            preds[t].extend(&from);
            preds[e].clear();
            changed = true;
        }
        changed
    }

    /// Per function: what a call of it does.
    pub(super) fn effects(&self) -> Vec<Effect> {
        self.funcs.iter().map(effect).collect()
    }

    /// The blocks reached from the entry.
    pub(super) fn reached(&self) -> Vec<bool> {
        let mut seen = vec![false; self.blocks.len()];
        if self.blocks.is_empty() {
            return seen;
        }
        let mut stack = vec![0usize];
        seen[0] = true;
        while let Some(b) = stack.pop() {
            for &s in successors(self.blocks[b].term).iter() {
                if !seen[s] {
                    seen[s] = true;
                    stack.push(s);
                }
            }
        }
        seen
    }

    fn dominator_tree(&self) -> Tree {
        let n = self.blocks.len();
        let succs = |b: usize| successors(self.blocks[b].term);
        // Reverse postorder, as `write` lays the blocks out.
        let mut seen = vec![false; n];
        let mut post = Vec::new();
        let mut stack = vec![(0usize, 0usize)];
        seen[0] = true;
        while let Some(top) = stack.last_mut() {
            let (b, k) = *top;
            top.1 += 1;
            match succs(b).get(k) {
                Some(&s) if !seen[s] => {
                    seen[s] = true;
                    stack.push((s, 0));
                }
                Some(_) => {}
                None => {
                    post.push(b);
                    stack.pop();
                }
            }
        }
        post.reverse();
        let order = post;
        let mut number = vec![usize::MAX; n];
        for (k, &b) in order.iter().enumerate() {
            number[b] = k;
        }
        let mut preds = vec![Vec::new(); n];
        for &b in &order {
            for &s in succs(b).iter() {
                preds[s].push(b);
            }
        }
        // Immediate dominators (Cooper, Harvey and Kennedy's iteration).
        let mut idom = vec![usize::MAX; n];
        idom[0] = 0;
        let mut changed = true;
        while changed {
            changed = false;
            for &b in &order[1..] {
                let mut new = usize::MAX;
                for &p in &preds[b] {
                    if idom[p] == usize::MAX {
                        continue;
                    }
                    if new == usize::MAX {
                        new = p;
                        continue;
                    }
                    let (mut x, mut y) = (p, new);
                    while x != y {
                        while number[x] > number[y] {
                            x = idom[x];
                        }
                        while number[y] > number[x] {
                            y = idom[y];
                        }
                    }
                    new = x;
                }
                if idom[b] != new {
                    idom[b] = new;
                    changed = true;
                }
            }
        }
        let mut children = vec![Vec::new(); n];
        for &b in &order[1..] {
            children[idom[b]].push(b);
        }
        Tree {
            order,
            idom,
            children,
            preds,
        }
    }

    /// Notes that `v` (an i1) is `holds` in the block being walked, and what
    /// follows from it for the values `v` was made of.
    fn learn(&self, v: V, holds: bool, facts: &mut Facts, learned: &mut Learned, depth: u32) {
        let V::Inst(i) = v else { return };
        if facts.bits.contains_key(&v) {
            return;
        }
        facts.bits.insert(v, holds);
        learned.bits.push(v);
        if depth == 0 {
            return;
        }
        match self.insts[i as usize].op {
            // Both terms of an `and` that holds hold; neither of an `or`
            // that does not.
            Op::Bin(Bin::And, a, b) if holds => {
                self.learn(a, true, facts, learned, depth - 1);
                self.learn(b, true, facts, learned, depth - 1);
            }
            Op::Bin(Bin::Or, a, b) if !holds => {
                self.learn(a, false, facts, learned, depth - 1);
                self.learn(b, false, facts, learned, depth - 1);
            }
            Op::Bin(Bin::Xor, a, b) => {
                let (x, k) = match (self.int_k(a), self.int_k(b)) {
                    (None, Some((1, k))) => (a, k),
                    (Some((1, k)), None) => (b, k),
                    _ => return,
                };
                self.learn(x, holds != (k != 0), facts, learned, depth - 1);
            }
            // The opposite comparison of the same operands.
            Op::Cmp(p, a, b) => {
                let key = (opposite(p), a, b);
                if let std::collections::hash_map::Entry::Vacant(e) = facts.compares.entry(key) {
                    e.insert(!holds);
                    learned.compares.push(key);
                }
            }
            _ => {}
        }
    }

    fn int_bits(&self, ty: Ty) -> Option<u32> {
        match self.types[ty.0 as usize] {
            TypeDef::Int(bits) => Some(bits),
            _ => None,
        }
    }

    /// An integer constant's width and value (the bits of that width).
    fn int_k(&self, v: V) -> Option<(u32, u64)> {
        let V::Const(i) = v else { return None };
        let (ty, Const::Int(x)) = &self.consts[i as usize] else {
            return None;
        };
        let bits = self.int_bits(*ty)?;
        Some((bits, *x as u64 & mask(bits)))
    }

    /// The constant `x` of the integer type `ty`, kept sign-extended as
    /// [`Module::i32`] and [`Module::bool`] keep theirs.
    fn k(&mut self, ty: Ty, bits: u32, x: u64) -> V {
        self.int_const(ty, signed(bits, x & mask(bits)))
    }

    /// The value instruction `i` is known to have without it, if any: a
    /// constant or an earlier value. May instead give `i` simpler operands
    /// (`changed` says so).
    fn simplify(&mut self, i: u32, changed: &mut bool) -> Option<V> {
        let ty = self.insts[i as usize].ty;
        match self.insts[i as usize].op {
            Op::Bin(op, a, b) => {
                // Floats: `x + 0.0`, `x * 1.0` and the like are not `x` for
                // every `x` (a negative zero, a signalling NaN).
                let bits = self.int_bits(ty)?;
                let (ka, kb) = (self.int_k(a).map(|k| k.1), self.int_k(b).map(|k| k.1));
                let all = mask(bits);
                if let (Some(x), Some(y)) = (ka, kb) {
                    // A shift by the width or more and a division by zero
                    // have no defined result: left as they are.
                    let amount = u32::try_from(y).ok().filter(|&y| y < bits);
                    let r = match op {
                        Bin::Add => x.wrapping_add(y),
                        Bin::Sub => x.wrapping_sub(y),
                        Bin::Mul => x.wrapping_mul(y),
                        Bin::And => x & y,
                        Bin::Or => x | y,
                        Bin::Xor => x ^ y,
                        Bin::Shl => x << amount?,
                        Bin::LShr => x >> amount?,
                        Bin::AShr => (signed(bits, x) >> amount?) as u64,
                        Bin::UDiv if y != 0 => x / y,
                        Bin::URem if y != 0 => x % y,
                        _ => return None,
                    };
                    return Some(self.k(ty, bits, r));
                }
                match (op, ka, kb) {
                    (
                        Bin::Add | Bin::Sub | Bin::Or | Bin::Xor | Bin::Shl | Bin::LShr | Bin::AShr,
                        _,
                        Some(0),
                    ) => Some(a),
                    (Bin::Add | Bin::Or | Bin::Xor, Some(0), _) => Some(b),
                    (Bin::Mul | Bin::UDiv, _, Some(1)) => Some(a),
                    (Bin::Mul, Some(1), _) => Some(b),
                    (Bin::Mul | Bin::And, _, Some(0)) => Some(b),
                    (Bin::Mul | Bin::And, Some(0), _) => Some(a),
                    (Bin::And, _, Some(m)) if m == all => Some(a),
                    (Bin::And, Some(m), _) if m == all => Some(b),
                    (Bin::Or, _, Some(m)) if m == all => Some(b),
                    (Bin::Or, Some(m), _) if m == all => Some(a),
                    (Bin::And | Bin::Or, _, _) if a == b => Some(a),
                    _ => None,
                }
            }
            Op::Cmp(p, a, b) if p <= pred::TRUE => {
                // Two float constants compare one way (`v_mul_legacy` asks
                // whether its constant factor is zero).
                let (V::Const(x), V::Const(y)) = (a, b) else {
                    return None;
                };
                let (Const::Float(x), Const::Float(y)) =
                    (&self.consts[x as usize].1, &self.consts[y as usize].1)
                else {
                    return None;
                };
                let (x, y) = (f32::from_bits(*x), f32::from_bits(*y));
                let unordered = x.is_nan() || y.is_nan();
                // Bits 0-2 of a predicate: equal, greater, less; bit 3:
                // or unordered.
                let holds = if unordered {
                    p & 8 != 0
                } else {
                    (p & 1 != 0 && x == y) || (p & 2 != 0 && x > y) || (p & 4 != 0 && x < y)
                };
                Some(self.bool(holds))
            }
            Op::Cmp(p, a, b) => {
                if !(pred::EQ..=pred::SLE).contains(&p) {
                    return None;
                }
                let holds = |x: u64, y: u64, bits: u32| {
                    let (sx, sy) = (signed(bits, x), signed(bits, y));
                    match p {
                        pred::EQ => x == y,
                        pred::NE => x != y,
                        pred::IUGT => x > y,
                        pred::IUGE => x >= y,
                        pred::IULT => x < y,
                        pred::IULE => x <= y,
                        pred::SGT => sx > sy,
                        pred::SGE => sx >= sy,
                        pred::SLT => sx < sy,
                        _ => sx <= sy,
                    }
                };
                if let (Some((bits, x)), Some((_, y))) = (self.int_k(a), self.int_k(b)) {
                    return Some(self.bool(holds(x, y, bits)));
                }
                if a == b {
                    return Some(self.bool(holds(0, 0, 32)));
                }
                // A bit widened and tested again is the bit.
                if p == pred::NE
                    && self.int_k(b).is_some_and(|k| k.1 == 0)
                    && let V::Inst(z) = a
                    && let Op::Cast(Cast::ZExt, x) = self.insts[z as usize].op
                    && self.type_of(x) == ty
                {
                    return Some(x);
                }
                None
            }
            Op::Select(c, mut t, mut f) => {
                if let Some((_, c)) = self.int_k(c) {
                    return Some(if c != 0 { t } else { f });
                }
                // Under the same condition an inner select is one of its
                // operands (two guarded writes of one register in a row).
                let mut inner = false;
                while let V::Inst(x) = t
                    && let Op::Select(c2, t2, _) = self.insts[x as usize].op
                    && c2 == c
                {
                    (t, inner) = (t2, true);
                }
                while let V::Inst(x) = f
                    && let Op::Select(c2, _, f2) = self.insts[x as usize].op
                    && c2 == c
                {
                    (f, inner) = (f2, true);
                }
                if t == f {
                    return Some(t);
                }
                if self.int_bits(ty) == Some(1)
                    && self.int_k(t).is_some_and(|k| k.1 == 1)
                    && self.int_k(f).is_some_and(|k| k.1 == 0)
                {
                    return Some(c);
                }
                if inner {
                    self.insts[i as usize].op = Op::Select(c, t, f);
                    *changed = true;
                }
                None
            }
            Op::Cast(op, x) => {
                let from = self.type_of(x);
                let through = match x {
                    V::Inst(y) => match self.insts[y as usize].op {
                        Op::Cast(op2, z) => Some((op2, z)),
                        _ => None,
                    },
                    _ => None,
                };
                match op {
                    Cast::Bitcast => {
                        if from == ty {
                            return Some(x);
                        }
                        // There and back: the bits are the same.
                        if let Some((Cast::Bitcast, z)) = through
                            && self.type_of(z) == ty
                        {
                            return Some(z);
                        }
                        let V::Const(c) = x else { return None };
                        let to_float = matches!(self.types[ty.0 as usize], TypeDef::Float);
                        match self.consts[c as usize].1 {
                            Const::Int(bits) if to_float && self.int_bits(from) == Some(32) => {
                                Some(self.f32(bits as u32))
                            }
                            Const::Float(bits) if self.int_bits(ty) == Some(32) => {
                                Some(self.int_const(ty, i64::from(bits as i32)))
                            }
                            _ => None,
                        }
                    }
                    Cast::ZExt | Cast::SExt | Cast::Trunc => {
                        let to = self.int_bits(ty)?;
                        if let Some((bits, k)) = self.int_k(x) {
                            let k = if op == Cast::SExt {
                                signed(bits, k) as u64
                            } else {
                                k
                            };
                            return Some(self.k(ty, to, k));
                        }
                        // Widened and narrowed again.
                        if op == Cast::Trunc
                            && let Some((Cast::ZExt | Cast::SExt, z)) = through
                            && self.type_of(z) == ty
                        {
                            return Some(z);
                        }
                        None
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// Whether a `dx.op.*` name and arguments represent a pure value-only math
    /// intrinsic safe to execute speculatively (never accesses descriptors,
    /// resources, inputs, memory, or neighbor quad lanes, and never traps on
    /// any bit pattern).
    pub(super) fn is_speculatable_pure_call(&self, name: &str, args: &[V]) -> bool {
        let base = name.split('.').next().unwrap_or(name);
        let const_opcode = || match args.first() {
            Some(&V::Const(c)) => match self.consts.get(c as usize) {
                Some((_, Const::Int(op))) => Some(*op),
                _ => None,
            },
            _ => None,
        };
        match base {
            // Allow only pure per-lane math opcodes (6..=30); screen
            // derivatives (`DerivCoarseX/Y` = 83..=84, `DerivFineX/Y` = 85..=86)
            // read neighbor quad lanes and must not unwrap guarded operands.
            "unary" => matches!(const_opcode(), Some(6..=30)),
            // Allow only verified non-trapping `dx.op.binary` opcodes:
            // `FMax` (35), `FMin` (36), `IMax` (37), `IMin` (38), `UMax` (39), `UMin` (40).
            // Fail closed on any unknown or non-constant opcode.
            "binary" => matches!(const_opcode(), Some(35..=40)),
            "unaryBits"
            | "tertiary"
            | "quaternary"
            | "isSpecialFloat"
            | "legacyF16ToF32"
            | "legacyF32ToF16"
            | "bitcastI16toF16"
            | "bitcastF16toI16"
            | "makeDouble"
            | "splitDouble"
            | "dot2AddHalf"
            | "dot2"
            | "dot3"
            | "dot4" => true,
            _ => false,
        }
    }

    /// What kind of instruction `i` is for merging.
    fn class(&self, effects: &[Effect], i: u32) -> Effect {
        match &self.insts[i as usize].op {
            Op::Bin(..)
            | Op::Cast(..)
            | Op::Cmp(..)
            | Op::Select(..)
            | Op::Extract(..)
            | Op::Gep(..) => Effect::Pure,
            Op::Load(p) => {
                // A constant table reads the same whatever is stored. (Not a thread's own
                // variable, `Module::private_global`: a load after its store reads what was
                // stored, not what an earlier load read.)
                let base = match *p {
                    V::Inst(g) => match &self.insts[g as usize].op {
                        Op::Gep(_, base, _) => *base,
                        _ => *p,
                    },
                    _ => *p,
                };
                match base {
                    V::Global(g) if self.globals[g as usize].init.is_some() && !self.globals[g as usize].mutable => {
                        Effect::Pure
                    }
                    _ => Effect::Reads,
                }
            }
            Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..) => Effect::Writes,
            Op::Phi(_) => Effect::Lanes,
            Op::Call(f, _) => effects[*f as usize],
        }
    }

    /// Whether instruction `i` is a pure operation whose value is the same
    /// wherever it runs, and which does not trap on a value a branch
    /// excluded: [`HOIST`] moves the instructions a handle's index is made
    /// from above the branches that make it, so they run on paths that
    /// never reached them.
    fn hoistable_index(&self, i: u32) -> bool {
        match &self.insts[i as usize].op {
            Op::Bin(Bin::UDiv | Bin::SDiv | Bin::URem, _, _) => false,
            // A shift by the width or more has no defined result.
            Op::Bin(Bin::Shl | Bin::LShr | Bin::AShr, _, amount) => self
                .int_k(*amount)
                .zip(self.int_bits(self.insts[i as usize].ty))
                .is_some_and(|((_, k), bits)| k < u64::from(bits)),
            Op::Bin(..) | Op::Cast(..) | Op::Extract(..) => true,
            Op::Call(f, args) => {
                let full = self.funcs[*f as usize].name.as_str();
                let name = full.strip_prefix("dx.op.").unwrap_or(full);
                match name {
                    // A constant row does not prove that the CBV is accessible
                    // above the branch or loop guard protecting the load.
                    name if name.starts_with("cbufferLoadLegacy") => false,
                    name if name.starts_with("createHandleForLib")
                        || name == "createHandleFromBinding" =>
                    {
                        true
                    }
                    // `IMax`, `IMin`, `UMax`, `UMin` (37-40): the clamps of
                    // a heap index.
                    "binary.i32" => args
                        .first()
                        .and_then(|&op| self.int_k(op))
                        .is_some_and(|(_, op)| matches!(op, 37..=40)),
                    _ => false,
                }
            }
            _ => false,
        }
    }

    /// [`HOIST`]: the [`HandleSig`] of `v`, looking through at most
    /// `rem_depth` instructions [`Self::hoistable_index`] takes.
    fn handle_sig(
        &self,
        v: V,
        rem_depth: u8,
        memo: &mut [Option<HandleSig>],
        remaining: &mut usize,
    ) -> Option<HandleSig> {
        if let V::Inst(op) = v
            && rem_depth > 0
            && self.hoistable_index(op)
        {
            if let Some(cached) = &memo[op as usize] {
                *remaining = remaining.checked_sub(cached.nodes())?;
                return Some(cached.clone());
            }
            let sig = self.inst_handle_sig_bounded(op, rem_depth - 1, memo, remaining)?;
            memo[op as usize] = Some(sig.clone());
            return Some(sig);
        }
        *remaining = remaining.checked_sub(1)?;
        Some(match v {
            V::Global(g) => HandleSig::Global(g),
            V::Func(f) => HandleSig::Func(f),
            V::Const(c) => match self.int_k(v) {
                Some((bits, k)) => HandleSig::Int(bits, k),
                None => HandleSig::Const(c),
            },
            V::Inst(op) => HandleSig::Inst(op),
        })
    }

    /// [`HOIST`]: the [`HandleSig`] of instruction `i` itself.
    fn inst_handle_sig(
        &self,
        i: u32,
        rem_depth: u8,
        memo: &mut [Option<HandleSig>],
    ) -> Option<HandleSig> {
        // A shared index DAG can expand exponentially even at a fixed recursion
        // depth. Charge cached subtrees too, before cloning them.
        self.inst_handle_sig_bounded(i, rem_depth, memo, &mut 256)
    }

    fn inst_handle_sig_bounded(
        &self,
        i: u32,
        rem_depth: u8,
        memo: &mut [Option<HandleSig>],
        remaining: &mut usize,
    ) -> Option<HandleSig> {
        *remaining = remaining.checked_sub(1)?;
        let inst = &self.insts[i as usize];
        Some(match &inst.op {
            Op::Bin(op, a, b) => {
                let mut sa = self.handle_sig(*a, rem_depth, memo, remaining)?;
                let mut sb = self.handle_sig(*b, rem_depth, memo, remaining)?;
                let commutes = matches!(op, Bin::Add | Bin::Mul | Bin::And | Bin::Or | Bin::Xor)
                    && self.int_bits(inst.ty).is_some();
                if commutes && sb < sa {
                    std::mem::swap(&mut sa, &mut sb);
                }
                HandleSig::Bin(*op as u8, inst.ty, Box::new(sa), Box::new(sb))
            }
            Op::Cast(op, a) => {
                let sa = self.handle_sig(*a, rem_depth, memo, remaining)?;
                HandleSig::Cast(*op as u8, inst.ty, Box::new(sa))
            }
            Op::Extract(a, n) => {
                let sa = self.handle_sig(*a, rem_depth, memo, remaining)?;
                HandleSig::Extract(Box::new(sa), *n)
            }
            Op::Call(f, args) => {
                let mut sargs = Vec::with_capacity(args.len());
                for &a in args {
                    sargs.push(self.handle_sig(a, rem_depth, memo, remaining)?);
                }
                HandleSig::Call(*f, sargs)
            }
            _ => return None,
        })
    }

    /// [`HOIST`]: the greatest dominator-tree depth of the blocks that make
    /// the values `v` is made from, looking through at most `rem_depth`
    /// instructions [`Self::hoistable_index`] takes (`None`: one is made in
    /// a block not reached).
    fn min_handle_depth(
        &self,
        v: V,
        rem_depth: u8,
        def_block: &[usize],
        depth: &[usize],
        memo: &mut [Option<Option<usize>>],
    ) -> Option<usize> {
        let V::Inst(op) = v else {
            return Some(0);
        };
        let b = def_block[op as usize];
        if b == usize::MAX {
            return None;
        }
        if rem_depth == 0 || !self.hoistable_index(op) {
            return Some(depth[b]);
        }
        if let Some(cached) = memo[op as usize] {
            return cached;
        }
        let mut need = Some(0usize);
        for_each_operand(&self.insts[op as usize].op, |child| {
            let Some(cur) = need else { return };
            need = self
                .min_handle_depth(child, rem_depth - 1, def_block, depth, memo)
                .map(|d| cur.max(d));
        });
        memo[op as usize] = Some(need);
        need
    }

    /// [`HOIST`]: moves a `dx.op.createHandleFromHeap` of a uniform index,
    /// its `dx.op.annotateHandle` and the instructions its index is made
    /// from (those [`Self::hoistable_index`] takes) up the dominator tree:
    /// out of the natural loops whose blocks make none of the values it is
    /// made from, and, where several blocks make the same handle, to their
    /// nearest common dominator. Returns whether anything moved.
    fn hoist_handles(&mut self) -> bool {
        if self.blocks.len() <= 1 {
            return false;
        }
        let Some(heap) = self
            .funcs
            .iter()
            .position(|f| f.name == "dx.op.createHandleFromHeap")
        else {
            return false;
        };
        let heap = heap as u32;
        let annotate = self.funcs.iter().position(|f| f.name == "dx.op.annotateHandle");
        // A heap handle whose index is uniform (`nonUniformIndex` false).
        let uniform = |m: &Self, i: u32| {
            matches!(&m.insts[i as usize].op, Op::Call(f, args)
                if *f == heap && args.len() >= 4 && m.int_k(args[3]).is_some_and(|(_, k)| k == 0))
        };
        if !self
            .blocks
            .iter()
            .any(|b| b.body.iter().any(|&i| uniform(self, i)))
        {
            return false;
        }
        let tree = self.dominator_tree();
        let n = self.blocks.len();
        let mut depth = vec![0usize; n];
        let mut stack = vec![0usize];
        while let Some(b) = stack.pop() {
            for &c in &tree.children[b] {
                depth[c] = depth[b] + 1;
                stack.push(c);
            }
        }
        let mut def_block = vec![usize::MAX; self.insts.len()];
        for &b in &tree.order {
            for &i in self.blocks[b].phis.iter().chain(&self.blocks[b].body) {
                def_block[i as usize] = b;
            }
        }
        // Natural loops: per header, the blocks of its back edges' loops.
        let mut loops: Vec<(usize, Vec<bool>)> = Vec::new();
        for &b in &tree.order {
            for &h in successors(self.blocks[b].term).iter() {
                if !dominates(&tree.idom, h, b) {
                    continue;
                }
                let at = match loops.iter().position(|l| l.0 == h) {
                    Some(at) => at,
                    None => {
                        let mut blocks = vec![false; n];
                        blocks[h] = true;
                        loops.push((h, blocks));
                        loops.len() - 1
                    }
                };
                let mut lstack = vec![b];
                while let Some(x) = lstack.pop() {
                    if !loops[at].1[x] {
                        loops[at].1[x] = true;
                        lstack.extend(tree.preds[x].iter().copied());
                    }
                }
            }
        }
        let common = |mut a: usize, mut b: usize| {
            while depth[a] > depth[b] {
                a = tree.idom[a];
            }
            while depth[b] > depth[a] {
                b = tree.idom[b];
            }
            while a != b {
                a = tree.idom[a];
                b = tree.idom[b];
            }
            a
        };

        let mut handles: Vec<(u32, usize, HandleSig)> = Vec::new();
        let mut groups: HashMap<HandleSig, usize> = HashMap::new();
        let mut sig_memo: Vec<Option<HandleSig>> = vec![None; self.insts.len()];
        for &b in &tree.order {
            for &i in &self.blocks[b].body {
                if uniform(self, i)
                    && let Some(sig) = self.inst_handle_sig(i, 16, &mut sig_memo)
                {
                    groups
                        .entry(sig.clone())
                        .and_modify(|dom| *dom = common(*dom, b))
                        .or_insert(b);
                    handles.push((i, b, sig));
                }
            }
        }
        if handles.is_empty() {
            return false;
        }

        let mut depth_memo: Vec<Option<Option<usize>>> = vec![None; self.insts.len()];
        let handle_min_depth = |h: u32, memo: &mut [Option<Option<usize>>]| -> Option<usize> {
            let mut need = Some(0usize);
            for_each_operand(&self.insts[h as usize].op, |child| {
                let Some(cur) = need else { return };
                need = self
                    .min_handle_depth(child, 16, &def_block, &depth, memo)
                    .map(|d| cur.max(d));
            });
            need
        };

        // Per instruction: the block it is to move to, the shallowest so far.
        let mut goals: Vec<Option<usize>> = vec![None; self.insts.len()];
        let mut work: Vec<u32> = Vec::new();
        let tighten = |goals: &mut [Option<usize>], inst: u32, cand: usize| -> bool {
            match goals[inst as usize] {
                Some(old) if depth[cand] >= depth[old] => false,
                _ => {
                    goals[inst as usize] = Some(cand);
                    true
                }
            }
        };

        for (h, b, sig) in handles {
            let Some(min_d) = handle_min_depth(h, &mut depth_memo) else {
                continue;
            };
            let mut goal: Option<usize> = None;
            // The same handle made in other blocks: their common dominator,
            // where every value it is made from is already made.
            if let Some(&lca) = groups.get(&sig)
                && min_d <= depth[lca]
                && depth[lca] < depth[b]
            {
                goal = Some(lca);
            }
            // Out of every loop whose blocks make none of its values.
            for (header, in_loop) in &loops {
                if !in_loop[b] || *header == 0 {
                    continue;
                }
                let exit_dom = tree.idom[*header];
                if exit_dom != usize::MAX
                    && min_d <= depth[exit_dom]
                    && depth[exit_dom] < depth[b]
                    && goal.is_none_or(|g| depth[exit_dom] < depth[g])
                {
                    goal = Some(exit_dom);
                }
            }
            if let Some(g) = goal
                && tighten(&mut goals, h, g)
            {
                work.push(h);
            }
        }
        if work.is_empty() {
            return false;
        }
        // A moved handle's annotation goes with it.
        if let Some(annotate) = annotate {
            for &b in &tree.order {
                for &i in &self.blocks[b].body {
                    if let Op::Call(f, args) = &self.insts[i as usize].op
                        && *f as usize == annotate
                        && let Some(&V::Inst(h)) = args.get(1)
                        && let Some(g) = goals[h as usize]
                    {
                        tighten(&mut goals, i, g);
                    }
                }
            }
        }
        // And the instructions its index is made from.
        while let Some(i) = work.pop() {
            let Some(g) = goals[i as usize] else { continue };
            for_each_operand(&self.insts[i as usize].op, |v| {
                let V::Inst(op) = v else { return };
                if def_block[op as usize] == usize::MAX || !self.hoistable_index(op) {
                    return;
                }
                if tighten(&mut goals, op, g) {
                    work.push(op);
                }
            });
        }
        // Dominators first, each block's body in order: an operand moves to
        // its block before the instruction that reads it. An instruction
        // goes no higher than the deepest block an operand of it is made in.
        let mut moved = false;
        for &b in &tree.order {
            if b == 0 {
                continue;
            }
            let body = std::mem::take(&mut self.blocks[b].body);
            let mut kept = Vec::with_capacity(body.len());
            for i in body {
                let Some(mut target) = goals[i as usize] else {
                    kept.push(i);
                    continue;
                };
                let mut ok = true;
                for_each_operand(&self.insts[i as usize].op, |v| {
                    let V::Inst(op) = v else { return };
                    match def_block[op as usize] {
                        usize::MAX => ok = false,
                        ob if depth[ob] > depth[target] => target = ob,
                        _ => {}
                    }
                });
                if !ok
                    || target == b
                    || depth[target] >= depth[b]
                    || !dominates(&tree.idom, target, b)
                {
                    kept.push(i);
                    continue;
                }
                self.blocks[target].body.push(i);
                def_block[i as usize] = target;
                moved = true;
            }
            self.blocks[b].body = kept;
        }
        moved
    }
    /// Whether the program holds a store to a buffer or an atomic (texture
    /// stores change no buffer).
    fn stores_to_buffers(&self) -> bool {
        self.blocks.iter().flat_map(|blk| &blk.body).any(|&i| {
            let Op::Call(f, _) = &self.insts[i as usize].op else {
                return false;
            };
            let name = self.funcs[*f as usize].name.as_str();
            let name = name.strip_prefix("dx.op.").unwrap_or(name);
            name.starts_with("bufferStore") || name.starts_with("rawBufferStore") || name.starts_with("atomic")
        })
    }

    /// [`FIXED`]: whether `i` reads a buffer the program cannot change:
    /// any buffer read where the program stores to none (`every`), else a
    /// read of one of the host's own tables, which no view of the title's
    /// lies in.
    fn fixed_read(&self, i: u32, every: bool) -> bool {
        let call = |v: V, name: &str| -> Option<&[V]> {
            let V::Inst(a) = v else { return None };
            let Op::Call(f, args) = &self.insts[a as usize].op else {
                return None;
            };
            (self.funcs[*f as usize].name == name).then_some(&args[..])
        };
        let Op::Call(f, args) = &self.insts[i as usize].op else {
            return false;
        };
        let name = self.funcs[*f as usize].name.as_str();
        let name = name.strip_prefix("dx.op.").unwrap_or(name);
        if !(name.starts_with("rawBufferLoad") || name.starts_with("bufferLoad")) {
            return false;
        }
        if every {
            return true;
        }
        // The handle's binding: (first, last, space, class), class 0 an SRV.
        let binding = || -> Option<bool> {
            let annotated = call(*args.get(1)?, "dx.op.annotateHandle")?;
            let made = call(*annotated.get(1)?, "dx.op.createHandleFromBinding")?;
            let V::Const(bind) = *made.get(1)? else {
                return None;
            };
            let Const::Aggregate(fields) = &self.consts[bind as usize].1 else {
                return None;
            };
            let field = |n: usize| match self.consts[*fields.get(n)? as usize].1 {
                Const::Int(x) => Some(x as u64 & 0xffff_ffff),
                _ => None,
            };
            let tables = [SLOT_TABLES, SLOT_SHIFTS, SLOT_STRIDES].map(u64::from);
            Some(tables.contains(&field(0)?) && field(2)? == u64::from(ROOT_CBV_SPACE) && field(3)? == 0)
        };
        binding().unwrap_or(false)
    }

    fn key(&self, i: u32) -> Option<Key> {
        let inst = &self.insts[i as usize];
        Some(match &inst.op {
            Op::Bin(op, a, b) => {
                // Integer sums, products and bit operations whichever way
                // round; float ones as written (which NaN an operation of
                // two NaNs gives is the hardware's choice by operand).
                let commutes = matches!(op, Bin::Add | Bin::Mul | Bin::And | Bin::Or | Bin::Xor)
                    && self.int_bits(inst.ty).is_some();
                let (a, b) = if commutes && b < a {
                    (*b, *a)
                } else {
                    (*a, *b)
                };
                Key::Bin(*op as u8, inst.flags, a, b)
            }
            Op::Cast(op, v) => Key::Cast(*op as u8, inst.ty, *v),
            Op::Cmp(p, a, b) => Key::Cmp(*p, *a, *b),
            Op::Select(c, t, f) => Key::Select(*c, *t, *f),
            Op::Extract(a, n) => Key::Extract(*a, *n),
            Op::Call(f, args) => Key::Call(*f, args.clone()),
            Op::Gep(ty, p, idx) => Key::Gep(*ty, *p, idx.clone()),
            Op::Load(p) => Key::Load(*p),
            _ => return None,
        })
    }

    /// [`FOLD`], [`REUSE`], [`FACTS`], [`LOADS`] and [`FIXED`]: one walk over the
    /// dominator tree. Returns whether anything changed.
    fn merge(&mut self, passes: u32) -> bool {
        if self.blocks.is_empty() {
            return false;
        }
        let effects = self.effects();
        let tree = self.dominator_tree();
        let fixed = (passes & FIXED != 0).then(|| !self.stores_to_buffers());
        let mut repl: Vec<Option<V>> = vec![None; self.insts.len()];
        let mut changed = false;
        // Joins of one value: until none is left (one gone can leave
        // another with one value).
        if passes & FOLD != 0 {
            let mut again = true;
            while again {
                again = false;
                for &b in &tree.order {
                    for &p in &self.blocks[b].phis {
                        if repl[p as usize].is_some() {
                            continue;
                        }
                        let Op::Phi(incoming) = &self.insts[p as usize].op else {
                            continue;
                        };
                        let mut one = None;
                        let mut same = true;
                        for &(v, _) in incoming {
                            let v = resolve(&repl, v);
                            if v == V::Inst(p) {
                                continue;
                            }
                            match one {
                                None => one = Some(v),
                                Some(o) if o == v => {}
                                Some(_) => same = false,
                            }
                        }
                        if let (true, Some(v)) = (same, one) {
                            repl[p as usize] = Some(v);
                            again = true;
                            changed = true;
                        }
                    }
                }
            }
        }
        // The values every path to the block being walked has computed
        // (those of the blocks above it in the tree, and its own so far).
        let mut known: HashMap<Key, V> = HashMap::new();
        // The reads of the block being walked since its last store.
        let mut read: HashMap<Key, V> = HashMap::new();
        let mut facts = Facts::default();
        let (yes, no) = (self.bool(true), self.bool(false));
        enum Step {
            Enter(usize),
            Leave(Vec<Key>, Learned),
        }
        let mut steps = vec![Step::Enter(0)];
        while let Some(step) = steps.pop() {
            let b = match step {
                Step::Enter(b) => b,
                Step::Leave(keys, learned) => {
                    for k in keys {
                        known.remove(&k);
                    }
                    for v in learned.bits {
                        facts.bits.remove(&v);
                    }
                    for k in learned.compares {
                        facts.compares.remove(&k);
                    }
                    continue;
                }
            };
            let mut added = Vec::new();
            // Reached from one block alone, by one side of its branch: the
            // condition is that side's, here and in every block below.
            let mut learned = Learned::default();
            if passes & FACTS != 0
                && let [p] = tree.preds[b][..]
                && let Some(Term::CondBr(c, t, f)) = self.blocks[p].term
                && t != f
            {
                self.learn(resolve(&repl, c), b == t, &mut facts, &mut learned, 8);
            }
            let known_bit = |facts: &Facts, v: V| match facts.bits.get(&v) {
                Some(true) => yes,
                Some(false) => no,
                None => v,
            };
            read.clear();
            // Two joins of the same values from the same blocks are one.
            if passes & REUSE != 0 && self.blocks[b].phis.len() > 1 {
                let mut joins: HashMap<Vec<(usize, V)>, V> = HashMap::new();
                for &p in &self.blocks[b].phis {
                    if repl[p as usize].is_some() {
                        continue;
                    }
                    let ty = self.insts[p as usize].ty;
                    let Op::Phi(incoming) = &self.insts[p as usize].op else {
                        continue;
                    };
                    let mut key: Vec<(usize, V)> = incoming
                        .iter()
                        .map(|&(v, from)| (from, resolve(&repl, v)))
                        .collect();
                    key.sort();
                    // The type too: an undefined value of one type is not
                    // that of another.
                    key.push((ty.0 as usize, V::Global(u32::MAX)));
                    match joins.get(&key) {
                        Some(&first) => {
                            repl[p as usize] = Some(first);
                            changed = true;
                        }
                        None => {
                            joins.insert(key, V::Inst(p));
                        }
                    }
                }
            }
            let body = std::mem::take(&mut self.blocks[b].body);
            let mut kept = Vec::with_capacity(body.len());
            for i in body {
                map_operands(&mut self.insts[i as usize].op, |v| {
                    let v = resolve(&repl, v);
                    let bit = known_bit(&facts, v);
                    changed |= bit != v;
                    bit
                });
                if let Op::Cmp(p, x, y) = self.insts[i as usize].op
                    && let Some(&holds) = facts.compares.get(&(p, x, y))
                {
                    repl[i as usize] = Some(if holds { yes } else { no });
                    changed = true;
                    continue;
                }
                if passes & FOLD != 0
                    && let Some(v) = self.simplify(i, &mut changed)
                {
                    repl[i as usize] = Some(v);
                    changed = true;
                    continue;
                }
                let class = self.class(&effects, i);
                let unchanging = match class {
                    Effect::Pure => passes & REUSE != 0,
                    Effect::Reads => fixed.is_some_and(|every| self.fixed_read(i, every)),
                    _ => false,
                };
                if unchanging && let Some(key) = self.key(i) {
                    if let Some(&first) = known.get(&key) {
                        repl[i as usize] = Some(first);
                        changed = true;
                        continue;
                    }
                    known.insert(key.clone(), V::Inst(i));
                    added.push(key);
                }
                // Reads of memory, and wave operations (the same lanes run
                // the whole block): the block's own earlier one.
                if passes & LOADS != 0
                    && matches!(class, Effect::Reads | Effect::Lanes)
                    && let Some(key) = self.key(i)
                {
                    if let Some(&first) = read.get(&key) {
                        repl[i as usize] = Some(first);
                        changed = true;
                        continue;
                    }
                    read.insert(key, V::Inst(i));
                }
                if class == Effect::Writes {
                    read.clear();
                }
                kept.push(i);
            }
            self.blocks[b].body = kept;
            if let Some(Term::CondBr(c, t, f)) = self.blocks[b].term {
                let c = known_bit(&facts, resolve(&repl, c));
                self.blocks[b].term = Some(Term::CondBr(c, t, f));
            }
            steps.push(Step::Leave(added, learned));
            for &c in tree.children[b].iter().rev() {
                steps.push(Step::Enter(c));
            }
        }
        if !changed {
            return false;
        }
        // Everything that read a replaced value reads its replacement
        // (joins read values from blocks walked after them).
        for blk in &mut self.blocks {
            blk.phis.retain(|&p| repl[p as usize].is_none());
            if let Some(Term::CondBr(c, t, f)) = blk.term {
                blk.term = Some(Term::CondBr(resolve(&repl, c), t, f));
            }
        }
        let (blocks, insts) = (&self.blocks, &mut self.insts);
        for blk in blocks {
            for &i in blk.phis.iter().chain(&blk.body) {
                map_operands(&mut insts[i as usize].op, |v| resolve(&repl, v));
            }
        }
        true
    }

    /// Safe loop-invariant code motion (`FIXED`): hoists loop-invariant pure
    /// arithmetic, handle creation, constant-buffer loads, and immutable host
    /// table (`t252`/`t253`/`t255`) reads out of natural loops into a unique
    /// preheader block, letting downstream `merge()` deduplicate them across
    /// the whole function.
    fn hoist_loops(&mut self, passes: u32) -> bool {
        if self.blocks.len() < 2 {
            return false;
        }
        let tree = self.dominator_tree();
        let n = self.blocks.len();
        let dominates = |idom: &[usize], a: usize, mut b: usize| -> bool {
            if a == b {
                return true;
            }
            while b != 0 {
                let next = idom[b];
                if next == usize::MAX || next == b {
                    return false;
                }
                b = next;
                if b == a {
                    return true;
                }
            }
            a == 0
        };
        // Collect natural loops grouped by header.
        let mut by_header: std::collections::BTreeMap<usize, Vec<usize>> = Default::default();
        for &latch in &tree.order {
            for &succ in successors(self.blocks[latch].term).iter() {
                if dominates(&tree.idom, succ, latch) {
                    by_header.entry(succ).or_default().push(latch);
                }
            }
        }
        if by_header.is_empty() {
            return false;
        }
        let mut loops: Vec<(usize, Vec<usize>, Vec<bool>)> = Vec::with_capacity(by_header.len());
        for (header, latches) in by_header {
            let mut in_loop = vec![false; n];
            in_loop[header] = true;
            let mut work = Vec::new();
            for latch in latches {
                if !in_loop[latch] {
                    in_loop[latch] = true;
                    work.push(latch);
                }
            }
            while let Some(b) = work.pop() {
                for &p in &tree.preds[b] {
                    if !in_loop[p] {
                        in_loop[p] = true;
                        work.push(p);
                    }
                }
            }
            let body: Vec<usize> = tree.order.iter().copied().filter(|&b| in_loop[b]).collect();
            loops.push((header, body, in_loop));
        }
        // Process innermost loops first so hoisted invariants can cascade out
        // through enclosing loops.
        loops.sort_by_key(|(_, body, _)| body.len());

        let effects = self.effects();
        let every = passes & FIXED != 0 && !self.stores_to_buffers();
        let mut def_block = vec![usize::MAX; self.insts.len()];
        for &b in &tree.order {
            for &i in self.blocks[b].phis.iter().chain(&self.blocks[b].body) {
                def_block[i as usize] = b;
            }
        }
        let mut idom = tree.idom;
        let mut any_changed = false;

        for (header, body, in_loop) in loops {
            // Require a single entry predecessor outside the loop.
            let mut outside = tree.preds[header].iter().copied().filter(|&p| !in_loop[p]);
            let Some(pred) = outside.next() else { continue };
            if outside.next().is_some() {
                continue;
            }
            // Check whether `pred` can directly host hoisted ops or needs a
            // dedicated preheader edge block.
            let direct_pre = matches!(self.blocks[pred].term, Some(Term::Br(t)) if t == header);
            let can_split = matches!(self.blocks[pred].term, Some(Term::CondBr(_, t, f)) if t != f && (t == header || f == header));
            if !direct_pre && !can_split {
                continue;
            }

            let mut hoisted: Vec<u32> = Vec::new();
            loop {
                let mut round_changed = false;
                for &b in &body {
                    let mut kept = Vec::with_capacity(self.blocks[b].body.len());
                    let orig = std::mem::take(&mut self.blocks[b].body);
                    for i in orig {
                        let inst = &self.insts[i as usize];
                        // Check safety to hoist.
                        let safe = match self.class(&effects, i) {
                            Effect::Pure => match &inst.op {
                                Op::Load(_) => b == header,
                                Op::Bin(Bin::UDiv | Bin::SDiv | Bin::URem, ..)
                                    if self.int_bits(inst.ty).is_some() =>
                                {
                                    b == header
                                }
                                Op::Call(f, args) => {
                                    let fname = self.funcs[*f as usize].name.as_str();
                                    let short = fname.strip_prefix("dx.op.").unwrap_or(fname);
                                    let is_deriv = short.starts_with("unary.")
                                        && args.first().and_then(|&a| self.int_k(a)).is_some_and(|(_, op)| (83..=86).contains(&op));
                                    // Handle creation, annotation, cbuffer loads, and dimension
                                    // queries must not be hoisted speculatively out of a
                                    // conditional block (`b != header`): inactive lanes at the
                                    // preheader can hold invalid/divergent descriptor indices
                                    // (triggering OOB heap/descriptor faults on uniform handles).
                                    let header_only = short.starts_with("getDimensions")
                                        || short.starts_with("createHandle")
                                        || short.starts_with("annotateHandle")
                                        || short.starts_with("cbufferLoad");
                                    !is_deriv && (!header_only || b == header)
                                }
                                _ => true,
                            },
                            Effect::Reads => {
                                // Only hoist read-only buffer/table loads from the loop header
                                // so they never execute speculatively for guarded lanes.
                                b == header && (self.fixed_read(i, false) || (every && self.fixed_read(i, true)))
                            }
                            _ => false,
                        };
                        if !safe {
                            kept.push(i);
                            continue;
                        }
                        let mut invariant = true;
                        for_each_operand(&inst.op, |v| {
                            if let V::Inst(d) = v {
                                let db = def_block[d as usize];
                                if db == usize::MAX
                                    || (db < in_loop.len() && in_loop[db])
                                    || !dominates(&idom, db, pred)
                                {
                                    invariant = false;
                                }
                            }
                        });
                        if invariant {
                            hoisted.push(i);
                            // Tentatively place at `pred` (dominates `header`
                            // and any split preheader) so dependent ops cascade.
                            def_block[i as usize] = pred;
                            round_changed = true;
                        } else {
                            kept.push(i);
                        }
                    }
                    self.blocks[b].body = kept;
                }
                if !round_changed {
                    break;
                }
            }
            if hoisted.is_empty() {
                continue;
            }
            let target = if direct_pre {
                pred
            } else {
                let pre = self.blocks.len();
                self.blocks.push(super::Block {
                    phis: Vec::new(),
                    body: Vec::new(),
                    term: Some(Term::Br(header)),
                });
                if let Some(Term::CondBr(c, t, f)) = self.blocks[pred].term {
                    self.blocks[pred].term = Some(Term::CondBr(
                        c,
                        if t == header { pre } else { t },
                        if f == header { pre } else { f },
                    ));
                }
                for &p in &self.blocks[header].phis {
                    if let Op::Phi(incoming) = &mut self.insts[p as usize].op {
                        for (_, from) in incoming.iter_mut() {
                            if *from == pred {
                                *from = pre;
                            }
                        }
                    }
                }
                idom.push(pred);
                idom[header] = pre;
                for &i in &hoisted {
                    def_block[i as usize] = pre;
                }
                pre
            };
            self.blocks[target].body.extend(hoisted);
            any_changed = true;
        }
        any_changed
    }

    /// [`FOLD`]: a branch on a constant goes one way. The side not taken
    /// loses the branching block's values at its joins, and so do the joins
    /// of blocks that nothing reaches any more. Returns whether a branch
    /// changed.
    fn prune(&mut self) -> bool {
        let mut changed = false;
        for b in 0..self.blocks.len() {
            let Some(Term::CondBr(c, t, f)) = self.blocks[b].term else {
                continue;
            };
            // Both sides one block: two edges into it, left as they are.
            if t == f {
                continue;
            }
            let Some((_, k)) = self.int_k(c) else {
                continue;
            };
            let (taken, not) = if k != 0 { (t, f) } else { (f, t) };
            self.blocks[b].term = Some(Term::Br(taken));
            changed = true;
            for n in 0..self.blocks[not].phis.len() {
                let p = self.blocks[not].phis[n];
                if let Op::Phi(incoming) = &mut self.insts[p as usize].op {
                    incoming.retain(|&(_, from)| from != b);
                }
            }
        }
        if !changed {
            return false;
        }
        let reached = self.reached();
        let (blocks, insts) = (&self.blocks, &mut self.insts);
        for (_, blk) in blocks.iter().enumerate().filter(|(b, _)| reached[*b]) {
            for &p in &blk.phis {
                if let Op::Phi(incoming) = &mut insts[p as usize].op {
                    incoming.retain(|&(_, from)| reached[from]);
                }
            }
        }
        true
    }

    /// Whether instruction `i` must stay whatever reads it.
    fn has_effect(&self, effects: &[Effect], i: u32) -> bool {
        match &self.insts[i as usize].op {
            Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..) => true,
            Op::Call(f, _) => effects[*f as usize] == Effect::Writes,
            _ => false,
        }
    }

    /// [`DEAD`]: keeps the instructions with an effect, the branch
    /// conditions, and what they read, transitively; the rest leave their
    /// blocks. Blocks no branch reaches are emptied (they are not written).
    fn drop_dead(&mut self) {
        let effects = self.effects();
        let reached = self.reached();
        let mut live = vec![false; self.insts.len()];
        let mut work: Vec<u32> = Vec::new();
        let mark = |live: &mut [bool], work: &mut Vec<u32>, v: V| {
            if let V::Inst(i) = v
                && !live[i as usize]
            {
                live[i as usize] = true;
                work.push(i);
            }
        };
        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &i in &blk.body {
                if self.has_effect(&effects, i) {
                    mark(&mut live, &mut work, V::Inst(i));
                }
            }
            if let Some(Term::CondBr(c, ..)) = blk.term {
                mark(&mut live, &mut work, c);
            }
        }
        while let Some(i) = work.pop() {
            for_each_operand(&self.insts[i as usize].op, |v| {
                mark(&mut live, &mut work, v)
            });
        }
        for (b, blk) in self.blocks.iter_mut().enumerate() {
            if reached[b] {
                blk.body.retain(|&i| live[i as usize]);
                blk.phis.retain(|&i| live[i as usize]);
            } else {
                blk.body.clear();
                blk.phis.clear();
            }
        }
        self.drop_unused_functions();
        self.drop_unused_tables();
    }

    /// See [`Usage`]: over the blocks reached from the entry.
    pub(crate) fn usage(&self) -> Usage {
        let mut u = Usage::default();
        let reached = self.reached();
        let wide = |ty: Ty| self.types[ty.0 as usize] == TypeDef::Int(64);
        let narrow = |ty: Ty| matches!(self.types[ty.0 as usize], TypeDef::Half | TypeDef::Int(16));
        // The first field of a handle's annotation: its kind, with the UAV
        // bit; the second: the component type and count.
        let annotation = |h: V| -> Option<(i64, i64)> {
            let V::Inst(a) = h else { return None };
            let Op::Call(f, args) = &self.insts[a as usize].op else {
                return None;
            };
            if self.funcs[*f as usize].name != "dx.op.annotateHandle" {
                return None;
            }
            let V::Const(props) = *args.get(2)? else {
                return None;
            };
            let Const::Aggregate(fields) = &self.consts[props as usize].1 else {
                return None;
            };
            match (
                &self.consts[fields[0] as usize].1,
                &self.consts[fields[1] as usize].1,
            ) {
                (Const::Int(kind), Const::Int(components)) => Some((*kind, *components)),
                _ => None,
            }
        };
        for (_, blk) in self.blocks.iter().enumerate().filter(|(b, _)| reached[*b]) {
            for &i in blk.phis.iter().chain(&blk.body) {
                let inst = &self.insts[i as usize];
                u.native_half |= narrow(inst.ty);
                u.int64 |= wide(inst.ty);
                for_each_operand(&inst.op, |v| {
                    let ty = self.type_of(v);
                    u.native_half |= narrow(ty);
                    u.int64 |= wide(ty);
                });
                let Op::Call(f, args) = &inst.op else {
                    continue;
                };
                let name = self.funcs[*f as usize].name.as_str();
                let name = name.strip_prefix("dx.op.").unwrap_or(name);
                if name.starts_with("wave") || name.starts_with("quad") {
                    u.wave_ops = true;
                } else if name == "createHandleFromHeap" {
                    match args.get(2).and_then(|&s| self.int_k(s)) {
                        Some((_, 0)) => u.heap_views = true,
                        _ => u.heap_samplers = true,
                    }
                } else if name.starts_with("atomic") && name.ends_with(".i64") {
                    u.atomic64 = true;
                } else if name.starts_with("textureLoad") || name.starts_with("bufferLoad") {
                    u.typed_uav_loads |= args.get(1).and_then(|&h| annotation(h)).is_none_or(
                        |(kind, components)| kind & 0x1000 != 0 && components >> 8 & 0xff > 1,
                    );
                }
            }
        }
        u
    }

    /// A constant table no remaining load reads leaves the module (the
    /// validator refuses an internal declaration nothing uses). Shared
    /// memory stays declared whether it is read or not.
    fn drop_unused_tables(&mut self) {
        let mut used: Vec<bool> = self.globals.iter().map(|g| g.init.is_none()).collect();
        if used.iter().all(|&u| u) {
            return;
        }
        for blk in &self.blocks {
            for &i in blk.phis.iter().chain(&blk.body) {
                for_each_operand(&self.insts[i as usize].op, |v| {
                    if let V::Global(g) = v {
                        used[g as usize] = true;
                    }
                });
            }
        }
        for md in &self.mds {
            if let MdDef::Value(_, V::Global(g)) = md {
                used[*g as usize] = true;
            }
        }
        if used.iter().all(|&u| u) {
            return;
        }
        let mut new = vec![u32::MAX; used.len()];
        for (next, (old, _)) in used.iter().enumerate().filter(|u| *u.1).enumerate() {
            new[old] = next as u32;
        }
        let mut old = 0;
        self.globals.retain(|_| {
            old += 1;
            used[old - 1]
        });
        let renumber = |v: V| match v {
            V::Global(g) if used[g as usize] => V::Global(new[g as usize]),
            v => v,
        };
        for inst in &mut self.insts {
            map_operands(&mut inst.op, renumber);
        }
        for md in &mut self.mds {
            if let MdDef::Value(_, v) = md {
                *v = renumber(*v);
            }
        }
    }

    /// Declarations no remaining call names leave the module (the validator
    /// refuses an external function nothing uses); the others keep their
    /// order, so `main` stays function 0.
    fn drop_unused_functions(&mut self) {
        let mut used: Vec<bool> = self.funcs.iter().map(|f| f.body).collect();
        for blk in &self.blocks {
            for &i in blk.phis.iter().chain(&blk.body) {
                if let Op::Call(f, _) = self.insts[i as usize].op {
                    used[f as usize] = true;
                }
            }
        }
        for md in &self.mds {
            if let MdDef::Value(_, V::Func(f)) = md {
                used[*f as usize] = true;
            }
        }
        if used.iter().all(|&u| u) {
            return;
        }
        let mut new = vec![u32::MAX; used.len()];
        for (next, (old, _)) in used.iter().enumerate().filter(|u| *u.1).enumerate() {
            new[old] = next as u32;
        }
        let mut old = 0;
        self.funcs.retain(|_| {
            old += 1;
            used[old - 1]
        });
        self.func_ids = self
            .funcs
            .iter()
            .enumerate()
            .map(|(i, f)| (f.name.clone(), i as u32))
            .collect();
        // Instructions that left their block keep a stale number: nothing
        // reads them again.
        for inst in &mut self.insts {
            if let Op::Call(f, _) = &mut inst.op
                && used[*f as usize]
            {
                *f = new[*f as usize];
            }
        }
        for md in &mut self.mds {
            if let MdDef::Value(_, V::Func(f)) = md {
                *f = new[*f as usize];
            }
        }
    }
}

/// A join [`Module::tails`] may copy into its predecessors.
#[derive(Debug)]
struct Tail {
    block: usize,
    /// Its joins, instructions and branch.
    lines: usize,
    /// The blocks that branch to it, each once, in reverse postorder.
    preds: Vec<usize>,
    /// Whether a block below it reads one of its values.
    read_below: bool,
}

/// How much bigger [`Module::tails`] may make a program: an eighth of its
/// joins, instructions and branches. 39f0e9aeb156a61c, the most copies of
/// any program measured, grew by 9.8%.
const TAILS_GROWTH: usize = 8;

/// At most this many joins are copied in one program (39f0e9aeb156a61c, the
/// most measured, 245); past it nothing is.
const TAILS_ROUNDS: usize = 1024;

/// Whether `k`, the opcode of a `dx.op` call, may not be copied apart: an
/// operation whose result depends on which lanes run it together (wave and
/// quad operations; derivatives, and the samples and level of detail that
/// take them implicitly: Sample, SampleBias, SampleCmp, CalculateLOD,
/// WriteSamplerFeedback(Bias), SampleCmpBias), a barrier, or a mesh
/// program's call made once (SetMeshOutputCounts, DispatchMesh).
fn shared_opcode(k: i64) -> bool {
    matches!(
        k,
        60 | 61 | 64 | 80 | 81 | 83..=86 | 110..=123 | 165..=168 | 173..=175 | 222 | 244..=246 | 255
    )
}

impl Module {
    /// Whether instruction `i` must run once for the lanes of every path
    /// that reaches it ([`shared_opcode`], a call declared not to be
    /// duplicated, or a call of anything but a `dx.op`).
    fn shared(&self, i: u32) -> bool {
        let Op::Call(f, args) = &self.insts[i as usize].op else {
            return false;
        };
        let func = &self.funcs[*f as usize];
        let Some(name) = func.name.strip_prefix("dx.op.") else {
            return true;
        };
        func.attr == Some(Attr::NoDuplicate)
            || ["wave", "quad", "deriv", "barrier", "calculateLOD"]
                .iter()
                .any(|p| name.starts_with(p))
            || args.first().and_then(|&a| self.int_value(a)).is_none_or(shared_opcode)
    }

    /// [`TAILS`]: a block S inside a loop that a conditional branch's region
    /// (the blocks reached from the branch before its immediate
    /// post-dominator) holds, and that a block outside the region also
    /// branches to, is copied into each block that branches to it: one that
    /// only jumps to it gets the copy at its end, one that branches gets a
    /// new block on that edge. The copies' joins become the value each
    /// predecessor gave; S's successors join each copy's values instead of
    /// S's, and a block below S that read one of S's values reads the
    /// copies' values joined where paths from different copies meet
    /// ([`Module::join_copies`]). The smallest such block first, then again
    /// on the new graph, until none is left. Where that would grow the
    /// program by more than an eighth ([`TAILS_GROWTH`]) nothing is copied:
    /// a program left part way was worse than one left as it was
    /// (6832a9da15c2e584, whose copies cascade: 5,085 instructions and 32
    /// bytes of scratch to 26,363 and 4,016 at the budget). Returns how many
    /// blocks were copied.
    ///
    /// Only where S is in a loop, in the same innermost loop as every block
    /// that branches to it, and its successors are in that loop; it is not
    /// a loop's header or latch (nor the one block before an empty latch,
    /// which `write` folds the latch into); a value of it read below it is a
    /// number (a join of a handle or a structure is not DXIL); no call in it
    /// must run together for the lanes of different paths
    /// ([`Module::shared`]). Not in a graph with a loop of two entries.
    ///
    /// Exact: each path runs one copy of the same instructions in the same
    /// order as it ran S's, with the same operands, and a value read below
    /// S is the one its path's copy computed; nothing that depends on which
    /// lanes run together is copied; no loop's header, latch or exit
    /// changes, so the graph stays reducible with the same loops.
    ///
    /// Why: such joins come from the console compiler's tail merging (two
    /// arms of a switch on the light type share their tail while the third
    /// jumps past it). AMD's D3D12 compiler (RDNA 2) structurizes the
    /// region with a path id and a select whose unused input is never
    /// written on one path; in a loop that register stays live from the
    /// program's start and round the back edge. Copied, 5cf00dc39042edaf
    /// took 113 VGPRs instead of 193 and 39f0e9aeb156a61c 192 and no
    /// scratch instead of 256 and 2,912 bytes (Edynu's `docs/amd-rdna2-performance-notes.md`).
    /// The same outside loops, or at a loop's exits, made other programs
    /// worse.
    pub(super) fn tails(&mut self) -> usize {
        let mut budget = None;
        // The module before the first copy, to go back to.
        let mut before: Option<(Vec<super::Inst>, Vec<super::Block>, usize)> = None;
        let mut copied = 0;
        loop {
            let (lines, candidates) = self.tail_candidates();
            if candidates.is_empty() {
                return copied;
            }
            let budget = *budget.get_or_insert(lines + lines / TAILS_GROWTH);
            let next = candidates
                .into_iter()
                .find(|c| lines + c.lines * (c.preds.len() - 1) <= budget)
                .filter(|_| copied < TAILS_ROUNDS);
            let Some(s) = next else {
                if let Some((insts, blocks, consts)) = before {
                    self.insts = insts;
                    self.blocks = blocks;
                    for c in self.consts.drain(consts..) {
                        self.const_ids.remove(&c);
                    }
                    // (and the cache of small integers, should it name one of them)
                    for k in &mut self.small_i32 {
                        if matches!(*k, Some(V::Const(c)) if c as usize >= consts) {
                            *k = None;
                        }
                    }
                }
                return 0;
            };
            if before.is_none() {
                before = Some((self.insts.clone(), self.blocks.clone(), self.consts.len()));
            }
            self.copy_into_predecessors(&s);
            copied += 1;
        }
    }

    /// The program's size (joins, instructions and branches of the blocks
    /// reached), and the blocks [`Module::tails`] may copy, smallest first.
    fn tail_candidates(&self) -> (usize, Vec<Tail>) {
        const NONE: usize = usize::MAX;
        let n = self.blocks.len();
        if n == 0 {
            return (0, Vec::new());
        }
        let (rpo, preds, idom) = self.analyze();
        let succs = |b: usize| successors(self.blocks[b].term);
        let size = |b: usize| self.blocks[b].phis.len() + self.blocks[b].body.len() + 1;
        let lines = rpo.iter().map(|&b| size(b)).sum();
        let mut num = vec![NONE; n];
        for (k, &b) in rpo.iter().enumerate() {
            num[b] = k;
        }
        // Dominance as intervals of the dominator tree.
        let mut kids = vec![Vec::new(); n];
        for &b in &rpo[1..] {
            kids[idom[b]].push(b);
        }
        let (mut enter, mut leave) = (vec![0usize; n], vec![0usize; n]);
        let mut clock = 1;
        let mut stack = vec![(0usize, 0usize)];
        while let Some(top) = stack.last_mut() {
            let (b, k) = *top;
            if let Some(&c) = kids[b].get(k) {
                top.1 += 1;
                enter[c] = clock;
                clock += 1;
                stack.push((c, 0));
            } else {
                leave[b] = clock;
                clock += 1;
                stack.pop();
            }
        }
        let dominates = |a: usize, b: usize| enter[a] <= enter[b] && leave[b] <= leave[a];
        // Back edges. A retreating edge to a block that does not dominate
        // its source: a loop of two entries, left alone.
        let mut header = vec![false; n];
        let mut latch = vec![false; n];
        let mut latches = vec![Vec::new(); n];
        for &b in &rpo {
            for &s in succs(b).iter() {
                if dominates(s, b) {
                    header[s] = true;
                    latch[b] = true;
                    latches[s].push(b);
                } else if num[s] <= num[b] {
                    return (lines, Vec::new());
                }
            }
        }
        if !header.contains(&true) {
            return (lines, Vec::new());
        }
        // Natural loops, outer headers first: each block's innermost loop
        // (by its header) and each loop's enclosing one.
        let mut inner = vec![NONE; n];
        let mut outer = vec![NONE; n];
        let mut seen = vec![NONE; n];
        for &h in rpo.iter().filter(|&&h| header[h]) {
            outer[h] = inner[h];
            seen[h] = h;
            inner[h] = h;
            let mut stack = latches[h].clone();
            while let Some(x) = stack.pop() {
                if seen[x] != h {
                    seen[x] = h;
                    inner[x] = h;
                    stack.extend(&preds[x]);
                }
            }
        }
        let within = |x: usize, l: usize| {
            let mut c = inner[x];
            while c != NONE {
                if c == l {
                    return true;
                }
                c = outer[c];
            }
            false
        };
        // Immediate post-dominators: dominators of the reversed graph from a
        // block `n` every return goes to. `NONE` for a block no path leads
        // from to a return.
        let exit = n;
        let ends: Vec<usize> = rpo.iter().copied().filter(|&b| succs(b).is_empty()).collect();
        let mut back = Vec::new();
        let mut reached = vec![false; n + 1];
        reached[exit] = true;
        let mut stack = vec![(exit, 0usize)];
        while let Some(top) = stack.last_mut() {
            let (x, k) = *top;
            top.1 += 1;
            let next = if x == exit { ends.get(k) } else { preds[x].get(k) };
            match next {
                Some(&p) if !reached[p] => {
                    reached[p] = true;
                    stack.push((p, 0));
                }
                Some(_) => {}
                None => {
                    back.push(x);
                    stack.pop();
                }
            }
        }
        back.reverse();
        let mut rnum = vec![NONE; n + 1];
        for (k, &x) in back.iter().enumerate() {
            rnum[x] = k;
        }
        let mut ipdom = vec![NONE; n + 1];
        ipdom[exit] = exit;
        let mut changed = true;
        while changed {
            changed = false;
            for &b in &back[1..] {
                let s = succs(b);
                let to_exit = [exit];
                let outs: &[usize] = if s.is_empty() { &to_exit } else { &s };
                let mut new = NONE;
                for &p in outs {
                    if ipdom[p] == NONE {
                        continue;
                    }
                    new = if new == NONE {
                        p
                    } else {
                        let (mut x, mut y) = (p, new);
                        while x != y {
                            while rnum[x] > rnum[y] {
                                x = ipdom[x];
                            }
                            while rnum[y] > rnum[x] {
                                y = ipdom[y];
                            }
                        }
                        x
                    };
                }
                if new != ipdom[b] {
                    ipdom[b] = new;
                    changed = true;
                }
            }
        }
        // `write` folds an empty latch into its one predecessor: that block
        // is the latch as the driver sees it.
        let folded_latch = |s: usize, e: usize| {
            let k = &self.blocks[e];
            latch[e] && k.phis.is_empty() && k.body.is_empty() && preds[e] == [s]
        };
        let placed = |s: usize| {
            let l = inner[s];
            s != 0
                && l != NONE
                && !header[s]
                && !latch[s]
                && succs(s).iter().all(|&t| within(t, l) && !folded_latch(s, t))
                && preds[s].iter().all(|&p| inner[p] == l)
        };
        // Each branch's region: the blocks reached from its successors, not
        // by a back edge, before its immediate post-dominator (in the
        // branch's innermost loop). A block of it another block outside it
        // branches to is entered from the side.
        let mut region = vec![NONE; n];
        let mut checked = vec![false; n];
        let mut found = Vec::new();
        let mut members = Vec::new();
        let mut stack = Vec::new();
        for &b in &rpo {
            let Some(Term::CondBr(_, t, f)) = self.blocks[b].term else {
                continue;
            };
            let pd = ipdom[b];
            if t == f || inner[b] == NONE || pd == NONE || pd == exit || inner[pd] != inner[b] {
                continue;
            }
            members.clear();
            stack.clear();
            stack.extend([t, f].into_iter().filter(|&s| !dominates(s, b)));
            while let Some(x) = stack.pop() {
                if x == pd || x == b || region[x] == b {
                    continue;
                }
                region[x] = b;
                members.push(x);
                stack.extend(succs(x).iter().copied().filter(|&s| !dominates(s, x)));
            }
            for &x in &members {
                if !checked[x] && preds[x].iter().any(|&p| p != b && region[p] != b) {
                    checked[x] = true;
                    if placed(x) {
                        found.push(x);
                    }
                }
            }
        }
        if found.is_empty() {
            return (lines, Vec::new());
        }
        // Blocks a value of which is read anywhere but in the block itself or
        // by a successor's join on the edge from it, and cannot be joined
        // there (not a number), or is named by metadata.
        let mut def = vec![NONE; self.insts.len()];
        for &b in &rpo {
            for &i in self.blocks[b].phis.iter().chain(&self.blocks[b].body) {
                def[i as usize] = b;
            }
        }
        let defined = |v: V| match v {
            V::Inst(i) => Some(def[i as usize]).filter(|&d| d != NONE),
            _ => None,
        };
        let number = |v: V| self.joinable(self.type_of(v));
        let mut escapes = vec![false; n];
        let mut read_below = vec![false; n];
        for &u in &rpo {
            let blk = &self.blocks[u];
            for &p in &blk.phis {
                if let Op::Phi(incoming) = &self.insts[p as usize].op {
                    for &(v, from) in incoming {
                        if let Some(d) = defined(v)
                            && (from != d || d == u)
                        {
                            read_below[d] = true;
                            // (a join of its own value: a loop's header)
                            escapes[d] |= d == u || !number(v);
                        }
                    }
                }
            }
            for &i in &blk.body {
                for_each_operand(&self.insts[i as usize].op, |v| {
                    if let Some(d) = defined(v)
                        && d != u
                    {
                        read_below[d] = true;
                        escapes[d] |= !number(v);
                    }
                });
            }
            if let Some(Term::CondBr(c, ..)) = blk.term
                && let Some(d) = defined(c)
                && d != u
            {
                read_below[d] = true;
                escapes[d] |= !number(c);
            }
        }
        for md in &self.mds {
            if let MdDef::Value(_, v) = md
                && let Some(d) = defined(*v)
            {
                escapes[d] = true;
            }
        }
        found.retain(|&s| {
            let blk = &self.blocks[s];
            !escapes[s]
                && blk.phis.iter().all(|&p| {
                    matches!(&self.insts[p as usize].op,
                        Op::Phi(incoming) if preds[s].iter().all(|q| incoming.iter().any(|x| x.1 == *q)))
                })
                && !blk.body.iter().any(|&i| self.shared(i))
        });
        let mut out: Vec<Tail> = found
            .into_iter()
            .map(|s| {
                let mut from = Vec::new();
                for &p in &preds[s] {
                    if !from.contains(&p) {
                        from.push(p);
                    }
                }
                Tail {
                    block: s,
                    lines: size(s),
                    preds: from,
                    read_below: read_below[s],
                }
            })
            .collect();
        out.sort_by_key(|c| (c.lines, num[c.block]));
        (lines, out)
    }

    /// Copies block `s.block` into each of its predecessors ([`Module::tails`]);
    /// the block is left empty and nothing reaches it.
    fn copy_into_predecessors(&mut self, s: &Tail) {
        let b = s.block;
        let phis = std::mem::take(&mut self.blocks[b].phis);
        let body = std::mem::take(&mut self.blocks[b].body);
        let term = self.blocks[b].term;
        let mut copies: Vec<(usize, HashMap<u32, V>)> = Vec::with_capacity(s.preds.len());
        for &q in &s.preds {
            let mut map: HashMap<u32, V> = HashMap::new();
            for &p in &phis {
                if let Op::Phi(incoming) = &self.insts[p as usize].op
                    && let Some(&(v, _)) = incoming.iter().find(|x| x.1 == q)
                {
                    map.insert(p, v);
                }
            }
            let target = match self.blocks[q].term {
                Some(Term::Br(t)) if t == b => q,
                Some(Term::CondBr(c, t, f)) => {
                    let nb = self.new_block();
                    let to = |x: usize| if x == b { nb } else { x };
                    self.blocks[q].term = Some(Term::CondBr(c, to(t), to(f)));
                    nb
                }
                _ => unreachable!("a predecessor that does not branch to its successor"),
            };
            let mapped = |map: &HashMap<u32, V>, v: V| match v {
                V::Inst(i) => map.get(&i).copied().unwrap_or(v),
                _ => v,
            };
            for &i in &body {
                let mut op = self.insts[i as usize].op.clone();
                map_operands(&mut op, |v| mapped(&map, v));
                let (ty, flags) = (self.insts[i as usize].ty, self.insts[i as usize].flags);
                let new = self.insts.len() as u32;
                self.insts.push(super::Inst { ty, op, flags });
                self.blocks[target].body.push(new);
                map.insert(i, V::Inst(new));
            }
            self.blocks[target].term = match term {
                Some(Term::CondBr(c, t, f)) => Some(Term::CondBr(mapped(&map, c), t, f)),
                other => other,
            };
            copies.push((target, map));
        }
        let mut targets: Vec<usize> = successors(term).to_vec();
        targets.dedup();
        for t in targets {
            for k in 0..self.blocks[t].phis.len() {
                let p = self.blocks[t].phis[k] as usize;
                let Op::Phi(incoming) = &self.insts[p].op else {
                    continue;
                };
                let mut joined = Vec::with_capacity(incoming.len() + copies.len());
                for &(v, from) in incoming {
                    if from != b {
                        joined.push((v, from));
                        continue;
                    }
                    for (target, map) in &copies {
                        let v = match v {
                            V::Inst(i) => map.get(&i).copied().unwrap_or(v),
                            _ => v,
                        };
                        joined.push((v, *target));
                    }
                }
                self.insts[p].op = Op::Phi(joined);
            }
        }
        if s.read_below {
            let olds: Vec<u32> = phis.iter().chain(&body).copied().collect();
            self.join_copies(&olds, &copies);
        }
    }

    /// Whether a join of values of type `ty` is DXIL: a number, not a
    /// handle, a structure or a pointer.
    fn joinable(&self, ty: Ty) -> bool {
        matches!(self.types[ty.0 as usize], TypeDef::Int(_) | TypeDef::Float | TypeDef::Double)
    }

    /// After [`Module::copy_into_predecessors`]: the blocks below the copied
    /// block that read its values (`olds`) read the copies' values instead
    /// (`copies`: each copy's block and what each old value is there),
    /// joined at the start of each block two or more blocks branch to on the
    /// way back to the copies (as Braun et al. build SSA form). A join of
    /// one value (round an inner loop) is that value.
    fn join_copies(&mut self, olds: &[u32], copies: &[(usize, HashMap<u32, V>)]) {
        enum At {
            Join(u32, usize),
            Body(u32),
            Branch,
        }
        let index: HashMap<u32, usize> = olds.iter().enumerate().map(|(k, &i)| (i, k)).collect();
        let old = |v: V| match v {
            V::Inst(i) => index.get(&i).copied(),
            _ => None,
        };
        let (rpo, preds, _) = self.analyze();
        let mut reads: Vec<Vec<(usize, At)>> = (0..olds.len()).map(|_| Vec::new()).collect();
        for &u in &rpo {
            let blk = &self.blocks[u];
            for &p in &blk.phis {
                if let Op::Phi(incoming) = &self.insts[p as usize].op {
                    for (k, &(v, _)) in incoming.iter().enumerate() {
                        if let Some(o) = old(v) {
                            reads[o].push((u, At::Join(p, k)));
                        }
                    }
                }
            }
            for &i in &blk.body {
                for_each_operand(&self.insts[i as usize].op, |v| {
                    if let Some(o) = old(v) {
                        reads[o].push((u, At::Body(i)));
                    }
                });
            }
            if let Some(Term::CondBr(c, ..)) = blk.term
                && let Some(o) = old(c)
            {
                reads[o].push((u, At::Branch));
            }
        }
        let copy_at: HashMap<usize, usize> = copies.iter().enumerate().map(|(k, c)| (c.0, k)).collect();
        let n = self.blocks.len();
        for (o, uses) in reads.into_iter().enumerate() {
            if uses.is_empty() {
                continue;
            }
            let v = olds[o];
            let ty = self.insts[v as usize].ty;
            let undef = self.undef(ty);
            // The blocks the value is asked for at the start of, back from
            // each read to the copies; a join where two or more branch to it.
            let mut join: Vec<Option<u32>> = vec![None; n];
            let mut asked = vec![false; n];
            let mut work = Vec::new();
            for (u, at) in &uses {
                let from = match at {
                    At::Join(p, k) => match &self.insts[*p as usize].op {
                        Op::Phi(incoming) => incoming[*k].1,
                        _ => continue,
                    },
                    _ => {
                        work.push(*u);
                        continue;
                    }
                };
                if !copy_at.contains_key(&from) {
                    work.push(from);
                }
            }
            let mut joins = Vec::new();
            while let Some(x) = work.pop() {
                if std::mem::replace(&mut asked[x], true) {
                    continue;
                }
                let mut from = preds[x].clone();
                from.sort_unstable();
                from.dedup();
                if from.len() > 1 {
                    let V::Inst(j) = self.phi(x, ty) else { unreachable!() };
                    join[x] = Some(j);
                    joins.push(x);
                }
                work.extend(from.into_iter().filter(|p| !copy_at.contains_key(p)));
            }
            let copied = |k: usize| copies[k].1.get(&v).copied().unwrap_or(undef);
            let start = |mut x: usize| loop {
                if let Some(j) = join[x] {
                    return V::Inst(j);
                }
                let Some(&p) = preds[x].first() else { return undef };
                if let Some(&k) = copy_at.get(&p) {
                    return copied(k);
                }
                x = p;
            };
            let end = |p: usize| match copy_at.get(&p) {
                Some(&k) => copied(k),
                None => start(p),
            };
            for &x in &joins {
                let incoming = preds[x].iter().map(|&p| (end(p), p)).collect();
                self.insts[join[x].unwrap() as usize].op = Op::Phi(incoming);
            }
            // Joins of one value (and of themselves) give that value.
            let mut same: HashMap<u32, V> = HashMap::new();
            let through = |same: &HashMap<u32, V>, mut w: V| {
                while let V::Inst(i) = w
                    && let Some(&r) = same.get(&i)
                {
                    w = r;
                }
                w
            };
            let mut changed = true;
            while changed {
                changed = false;
                for &x in &joins {
                    let j = join[x].unwrap();
                    let Op::Phi(incoming) = &self.insts[j as usize].op else { continue };
                    if same.contains_key(&j) {
                        continue;
                    }
                    let (mut one, mut many) = (None, false);
                    for &(w, _) in incoming {
                        let w = through(&same, w);
                        if w == V::Inst(j) || one == Some(w) {
                            continue;
                        }
                        if one.is_some() {
                            many = true;
                            break;
                        }
                        one = Some(w);
                    }
                    if !many {
                        same.insert(j, one.unwrap_or(undef));
                        changed = true;
                    }
                }
            }
            for &x in &joins {
                let j = join[x].unwrap();
                if same.contains_key(&j) {
                    self.blocks[x].phis.retain(|&p| p != j);
                } else if let Op::Phi(incoming) = &mut self.insts[j as usize].op {
                    incoming.iter_mut().for_each(|e| e.0 = through(&same, e.0));
                }
            }
            for (u, at) in uses {
                match at {
                    At::Join(p, k) => {
                        let from = match &self.insts[p as usize].op {
                            Op::Phi(incoming) => incoming[k].1,
                            _ => continue,
                        };
                        let w = through(&same, end(from));
                        if let Op::Phi(incoming) = &mut self.insts[p as usize].op {
                            incoming[k].0 = w;
                        }
                    }
                    At::Body(i) => {
                        let w = through(&same, start(u));
                        map_operands(&mut self.insts[i as usize].op, |x| if x == V::Inst(v) { w } else { x });
                    }
                    At::Branch => {
                        if let Some(Term::CondBr(c, t, f)) = self.blocks[u].term
                            && c == V::Inst(v)
                        {
                            let w = through(&same, start(u));
                            self.blocks[u].term = Some(Term::CondBr(w, t, f));
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod hoist_tests {
    use super::*;
    use crate::emit::bitcode::{Attr, Bin, Term, pred};

    #[test]
    fn hoist_loops_does_not_speculate_heap_handles_from_conditional_blocks() {
        let mut m = Module::default();
        let i32t = m.int(32);
        let i1t = m.int(1);
        let i8t = m.int(8);
        let i8_ptr = m.ptr(i8t);
        let handle_ty = m.ty(TypeDef::Struct(Some("dx.types.Handle".into()), vec![i8_ptr]));
        let pre = m.new_block();
        let header = m.new_block();
        let guarded = m.new_block();
        let latch = m.new_block();
        let exit = m.new_block();

        let f_heap_ty = m.func_ty(handle_ty, vec![i32t, i32t, i1t, i1t]);
        let f_heap = m.function("dx.op.createHandleFromHeap", f_heap_ty, Some(Attr::ReadNone), false);
        let tid_ty = m.func_ty(i32t, vec![i32t, i32t]);
        let tid_fn = m.function("dx.op.threadId.i32", tid_ty, Some(Attr::ReadNone), false);
        let zero = m.i32(0);
        let one = m.i32(1);
        let op_tid = m.i32(93);
        let op_heap = m.i32(218);
        let b_false = m.bool(false);
        let idx = m.call(pre, tid_fn, vec![op_tid, zero]);
        let cond = m.cmp(pre, pred::NE, idx, zero);
        m.terminate(pre, Term::Br(header));

        // Header: unconditional handle (safe to hoist) + branch into guarded block.
        let h_header = m.call(header, f_heap, vec![op_heap, zero, b_false, b_false]);
        m.terminate(header, Term::CondBr(cond, guarded, latch));

        // Guarded block (`b != header`): handle with loop-invariant `idx` that may be
        // invalid when `cond` is false — MUST NOT be hoisted into `pre`.
        let h_guarded = m.call(guarded, f_heap, vec![op_heap, idx, b_false, b_false]);
        let pure_math = m.bin(guarded, Bin::Add, idx, one);
        m.terminate(guarded, Term::Br(latch));

        m.terminate(latch, Term::CondBr(cond, header, exit));
        m.terminate(exit, Term::Ret);

        let changed = m.hoist_loops(FIXED);
        assert!(changed);
        let V::Inst(h_hdr_id) = h_header else { panic!() };
        let V::Inst(h_grd_id) = h_guarded else { panic!() };
        let V::Inst(math_id) = pure_math else { panic!() };
        assert!(m.blocks[pre].body.contains(&h_hdr_id), "header handle should hoist to preheader");
        assert!(m.blocks[pre].body.contains(&math_id), "pure ALU should hoist to preheader");
        assert!(
            !m.blocks[pre].body.contains(&h_grd_id) && m.blocks[guarded].body.contains(&h_grd_id),
            "conditional createHandleFromHeap must NOT be hoisted speculatively out of guarded block"
        );
    }
}

#[cfg(test)]
mod forward_tests {
    use super::*;

    /// A module with `main` and `n` blocks; returns it and the blocks.
    fn module(n: usize) -> (Module, Vec<usize>) {
        let mut m = Module::default();
        let void = m.void();
        let main_ty = m.func_ty(void, vec![]);
        let _ = m.ptr(main_ty);
        m.function("main", main_ty, None, true);
        let blocks = (0..n).map(|_| m.new_block()).collect();
        (m, blocks)
    }

    fn incoming(m: &Module, phi: V) -> Vec<(V, usize)> {
        let V::Inst(i) = phi else { panic!("not an instruction") };
        match &m.insts[i as usize].op {
            Op::Phi(inc) => inc.clone(),
            _ => panic!("not a phi"),
        }
    }

    #[test]
    fn an_empty_block_is_left_out_and_the_join_takes_its_value_from_its_predecessor() {
        // entry -> a | e;  a: x = 1 + 2 -> t;  e (empty) -> t;  t: phi [x, a], [2, e]
        let (mut m, b) = module(4);
        let (entry, a, e, t) = (b[0], b[1], b[2], b[3]);
        let i32t = m.int(32);
        let (zero, one, two) = (m.i32(0), m.i32(1), m.i32(2));
        let c = m.cmp(entry, pred::EQ, zero, one);
        m.terminate(entry, Term::CondBr(c, a, e));
        let x = m.bin(a, Bin::Add, one, two);
        m.terminate(a, Term::Br(t));
        m.terminate(e, Term::Br(t));
        let phi = m.phi(t, i32t);
        m.set_phi(phi, vec![(x, a), (two, e)]);
        m.terminate(t, Term::Ret);
        assert!(m.forward());
        assert!(matches!(m.term(entry), Some(Term::CondBr(_, x, y)) if x == a && y == t));
        assert_eq!(incoming(&m, phi), vec![(x, a), (two, entry)]);
        assert!(!m.reached()[e]);
    }

    #[test]
    fn an_empty_block_stays_where_its_predecessor_also_reaches_the_target_directly() {
        // entry -> t | e;  e (empty) -> t;  t: phi [1, entry], [2, e]: entry would need two values
        let (mut m, b) = module(3);
        let (entry, e, t) = (b[0], b[1], b[2]);
        let i32t = m.int(32);
        let (zero, one, two) = (m.i32(0), m.i32(1), m.i32(2));
        let c = m.cmp(entry, pred::EQ, zero, one);
        m.terminate(entry, Term::CondBr(c, t, e));
        m.terminate(e, Term::Br(t));
        let phi = m.phi(t, i32t);
        m.set_phi(phi, vec![(one, entry), (two, e)]);
        m.terminate(t, Term::Ret);
        assert!(!m.forward());
        assert!(matches!(m.term(entry), Some(Term::CondBr(_, x, y)) if x == t && y == e));
        assert_eq!(incoming(&m, phi), vec![(one, entry), (two, e)]);
    }

    #[test]
    fn a_chain_of_empty_blocks_is_left_out_whole() {
        // entry -> e1 -> e2 -> t (all but entry and t empty)
        let (mut m, b) = module(4);
        let (entry, e1, e2, t) = (b[0], b[1], b[2], b[3]);
        m.terminate(entry, Term::Br(e1));
        m.terminate(e1, Term::Br(e2));
        m.terminate(e2, Term::Br(t));
        m.terminate(t, Term::Ret);
        assert!(m.forward());
        assert!(matches!(m.term(entry), Some(Term::Br(x)) if x == t));
    }
}

#[cfg(test)]
mod tails_tests {
    use super::*;

    /// A module with `main` and `n` blocks; returns it and the blocks.
    fn module(n: usize) -> (Module, Vec<usize>) {
        let mut m = Module::default();
        let void = m.void();
        let main_ty = m.func_ty(void, vec![]);
        let _ = m.ptr(main_ty);
        m.function("main", main_ty, None, true);
        let blocks = (0..n).map(|_| m.new_block()).collect();
        (m, blocks)
    }

    fn incoming(m: &Module, phi: V) -> Vec<(V, usize)> {
        let V::Inst(i) = phi else { panic!("not an instruction") };
        match &m.insts[i as usize].op {
            Op::Phi(inc) => inc.clone(),
            _ => panic!("not a phi"),
        }
    }

    fn op(m: &Module, v: V) -> Op {
        let V::Inst(i) = v else { panic!("not an instruction") };
        m.insts[i as usize].op.clone()
    }

    /// The graph is still one `write` takes: every join has one value per
    /// edge into its block, every value is read where its definition
    /// dominates, every edge back goes to a block that dominates its source
    /// (one entry per loop), and the module is written.
    fn check(m: &Module) {
        let (rpo, preds, idom) = m.analyze();
        let mut num = vec![usize::MAX; m.blocks.len()];
        for (k, &b) in rpo.iter().enumerate() {
            num[b] = k;
        }
        let dominates = |a: usize, mut b: usize| loop {
            if a == b {
                return true;
            }
            if b == 0 {
                return false;
            }
            b = idom[b];
        };
        // Per instruction: its block and place there (joins first).
        let mut at = HashMap::new();
        for &b in &rpo {
            for (k, &i) in m.blocks[b].phis.iter().chain(&m.blocks[b].body).enumerate() {
                at.insert(i, (b, k));
            }
        }
        let read = |v: V, b: usize, k: usize| {
            if let V::Inst(i) = v {
                let &(d, j) = at.get(&i).expect("a value read is defined in a block reached");
                assert!(dominates(d, b) && (d != b || j < k), "a value read where it is not defined");
            }
        };
        for &b in &rpo {
            for &p in &m.blocks[b].phis {
                let mut from: Vec<usize> = incoming(m, V::Inst(p)).iter().map(|x| x.1).collect();
                let mut want = preds[b].clone();
                from.sort_unstable();
                want.sort_unstable();
                assert_eq!(from, want, "the joins of block {b}");
                for (v, q) in incoming(m, V::Inst(p)) {
                    read(v, q, usize::MAX);
                }
            }
            let joins = m.blocks[b].phis.len();
            for (k, &i) in m.blocks[b].body.iter().enumerate() {
                for_each_operand(&m.insts[i as usize].op, |v| read(v, b, joins + k));
            }
            if let Some(Term::CondBr(c, ..)) = m.blocks[b].term {
                read(c, b, usize::MAX);
            }
            for &s in successors(m.blocks[b].term).iter() {
                if num[s] <= num[b] {
                    assert!(dominates(s, b), "the edge {b} -> {s} enters a loop from the side");
                }
            }
        }
        assert!(!m.write().is_empty());
    }

    struct Shape {
        m: Module,
        a: usize,
        bb: usize,
        x: usize,
        s: usize,
        p: usize,
        i: V,
        y: V,
        r: V,
    }

    /// entry: `pad` additions -> h
    /// h: i = phi [0, entry], [i2, p] (in a loop; else i = 1); br (i == 3), a, x
    /// a: br (i == 5), bb, s;  bb -> p;  x: y = i + 1 -> s
    /// s: z = phi [1, a], [y, x]; w = z + i -> p
    ///    (`below`: -> t: u = w + 1 -> p, and p joins u from t)
    /// p: r = phi [7, bb], [w, s]; in a loop: i2 = i + r; br (i2 < 10), h, out; else -> out
    /// out: ret
    /// p post-dominates a; the region of a's branch is {bb, s} (and t), and
    /// x enters it at s from the side.
    fn side_entry(in_loop: bool, below: bool, pad: usize) -> Shape {
        let (mut m, b) = module(9);
        let (entry, h, a, bb, x, s, p, out, t) = (b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7], b[8]);
        let i32t = m.int(32);
        let (zero, one, three, five, seven, ten) = (m.i32(0), m.i32(1), m.i32(3), m.i32(5), m.i32(7), m.i32(10));
        let mut acc = one;
        for _ in 0..pad {
            acc = m.bin(entry, Bin::Add, acc, one);
        }
        m.terminate(entry, Term::Br(h));
        let i = if in_loop { m.phi(h, i32t) } else { one };
        let c0 = m.cmp(h, pred::EQ, i, three);
        m.terminate(h, Term::CondBr(c0, a, x));
        let c1 = m.cmp(a, pred::EQ, i, five);
        m.terminate(a, Term::CondBr(c1, bb, s));
        m.terminate(bb, Term::Br(p));
        let y = m.bin(x, Bin::Add, i, one);
        m.terminate(x, Term::Br(s));
        let z = m.phi(s, i32t);
        m.set_phi(z, vec![(one, a), (y, x)]);
        let w = m.bin(s, Bin::Add, z, i);
        let r = m.phi(p, i32t);
        if below {
            m.terminate(s, Term::Br(t));
            let u = m.bin(t, Bin::Add, w, one);
            m.terminate(t, Term::Br(p));
            m.set_phi(r, vec![(seven, bb), (u, t)]);
        } else {
            m.terminate(s, Term::Br(p));
            m.set_phi(r, vec![(seven, bb), (w, s)]);
        }
        if in_loop {
            let i2 = m.bin(p, Bin::Add, i, r);
            let c2 = m.cmp(p, pred::IULT, i2, ten);
            m.terminate(p, Term::CondBr(c2, h, out));
            m.set_phi(i, vec![(zero, entry), (i2, p)]);
        } else {
            m.terminate(p, Term::Br(out));
        }
        m.terminate(out, Term::Ret);
        Shape { m, a, bb, x, s, p, i, y, r }
    }

    #[test]
    fn a_join_entered_from_the_side_inside_a_loop_is_copied_into_its_predecessors() {
        let Shape { mut m, a, bb, x, s, p, i, y, r } = side_entry(true, false, 40);
        let (one, seven) = (m.i32(1), m.i32(7));
        assert_eq!(m.tails(), 1);
        assert!(!m.reached()[s]);
        // a branched to s: a new block on that edge holds a's copy, with the join's value from a.
        let Some(Term::CondBr(_, t, nb)) = m.term(a) else { panic!("a no longer branches") };
        assert_eq!(t, bb);
        assert_ne!(nb, s);
        assert!(m.blocks[nb].phis.is_empty());
        let [from_a] = m.blocks[nb].body[..] else { panic!("one instruction in a's copy") };
        assert!(matches!(op(&m, V::Inst(from_a)), Op::Bin(Bin::Add, v, w) if v == one && w == i));
        assert!(matches!(m.term(nb), Some(Term::Br(q)) if q == p));
        // x only jumped to s: its copy is at x's end, with x's value.
        let [first, from_x] = m.blocks[x].body[..] else { panic!("x and its copy") };
        assert_eq!(V::Inst(first), y);
        assert!(matches!(op(&m, V::Inst(from_x)), Op::Bin(Bin::Add, v, w) if v == y && w == i));
        assert!(matches!(m.term(x), Some(Term::Br(q)) if q == p));
        // p joins each copy's value from where it is.
        let mut joined = incoming(&m, r);
        joined.sort_by_key(|x| x.1);
        let mut want = vec![(seven, bb), (V::Inst(from_a), nb), (V::Inst(from_x), x)];
        want.sort_by_key(|x| x.1);
        assert_eq!(joined, want);
        check(&m);
        // Nothing is entered from the side any more.
        assert_eq!(m.tails(), 0);
    }

    #[test]
    fn a_join_entered_from_the_side_outside_loops_stays() {
        let Shape { mut m, s, .. } = side_entry(false, false, 40);
        assert_eq!(m.tails(), 0);
        assert!(m.reached()[s]);
    }

    #[test]
    fn a_join_with_a_wave_operation_or_a_barrier_stays() {
        for (name, opcode, attr) in [
            ("dx.op.waveReadLaneFirst.i32", 118, Attr::NoUnwind),
            ("dx.op.barrier", 80, Attr::NoDuplicate),
        ] {
            let Shape { mut m, s, i, .. } = side_entry(true, false, 40);
            let i32t = m.int(32);
            let fty = m.func_ty(i32t, vec![i32t, i32t]);
            let _ = m.ptr(fty);
            let f = m.function(name, fty, Some(attr), false);
            let k = m.i32(opcode);
            m.call(s, f, vec![k, i]);
            assert_eq!(m.tails(), 0, "{name}");
            assert!(m.reached()[s]);
        }
    }

    #[test]
    fn a_join_whose_value_is_read_below_it_is_copied_and_the_block_below_too() {
        // s's value w is read in t (s's one successor): after s's copies t is entered by x
        // and by a's new block, w joined there; then t is entered from the side and copied
        // too, and the join goes with it.
        let Shape { mut m, a, bb, x, s, p, i, y, r } = side_entry(true, true, 40);
        let (one, seven) = (m.i32(1), m.i32(7));
        assert_eq!(m.tails(), 2);
        assert!(!m.reached()[s]);
        check(&m);
        let Some(Term::CondBr(_, t, nb)) = m.term(a) else { panic!("a no longer branches") };
        assert_eq!(t, bb);
        assert!(m.blocks[nb].phis.is_empty() && m.blocks[x].phis.is_empty());
        // Each path computes w and then u from it, in its own block.
        let [w_a, u_a] = m.blocks[nb].body[..] else { panic!("a's copies") };
        assert!(matches!(op(&m, V::Inst(w_a)), Op::Bin(Bin::Add, v, w) if v == one && w == i));
        assert!(matches!(op(&m, V::Inst(u_a)), Op::Bin(Bin::Add, v, w) if v == V::Inst(w_a) && w == one));
        let [first, w_x, u_x] = m.blocks[x].body[..] else { panic!("x's copies") };
        assert_eq!(V::Inst(first), y);
        assert!(matches!(op(&m, V::Inst(w_x)), Op::Bin(Bin::Add, v, w) if v == y && w == i));
        assert!(matches!(op(&m, V::Inst(u_x)), Op::Bin(Bin::Add, v, w) if v == V::Inst(w_x) && w == one));
        let mut joined = incoming(&m, r);
        joined.sort_by_key(|x| x.1);
        let mut want = vec![(seven, bb), (V::Inst(u_a), nb), (V::Inst(u_x), x)];
        want.sort_by_key(|x| x.1);
        assert_eq!(joined, want);
        assert!(matches!(m.term(nb), Some(Term::Br(q)) if q == p));
    }

    #[test]
    fn a_join_whose_handle_is_read_below_it_stays() {
        // A join of handles is not DXIL: s makes a handle t reads, and s stays.
        let Shape { mut m, s, i, .. } = side_entry(true, true, 40);
        let i32t = m.int(32);
        let handle = m.named_struct("dx.types.Handle", vec![i32t]);
        let make_ty = m.func_ty(handle, vec![i32t, i32t]);
        let _ = m.ptr(make_ty);
        let make = m.function("dx.op.createHandleFromHeap", make_ty, Some(Attr::ReadNone), false);
        let annotate_ty = m.func_ty(handle, vec![i32t, handle]);
        let _ = m.ptr(annotate_ty);
        let annotate = m.function("dx.op.annotateHandle", annotate_ty, Some(Attr::ReadNone), false);
        let (k218, k216) = (m.i32(218), m.i32(216));
        let h = m.call(s, make, vec![k218, i]);
        let Some(Term::Br(t)) = m.term(s) else { panic!("s jumps to t") };
        m.call(t, annotate, vec![k216, h]);
        assert_eq!(m.tails(), 0);
        assert!(m.reached()[s]);
    }

    #[test]
    fn a_value_read_below_a_join_that_stays_is_joined_from_the_copies() {
        // As above, but t holds a wave operation: t stays, and joins the copies' w.
        let Shape { mut m, a, x, s, i, .. } = side_entry(true, true, 40);
        let i32t = m.int(32);
        let fty = m.func_ty(i32t, vec![i32t, i32t]);
        let _ = m.ptr(fty);
        let f = m.function("dx.op.waveReadLaneFirst.i32", fty, Some(Attr::NoUnwind), false);
        let k = m.i32(118);
        let Some(Term::Br(t)) = m.term(s) else { panic!("s jumps to t") };
        let first = m.call(t, f, vec![k, i]);
        assert_eq!(m.tails(), 1);
        assert!(!m.reached()[s] && m.reached()[t]);
        check(&m);
        let Some(Term::CondBr(_, _, nb)) = m.term(a) else { panic!("a no longer branches") };
        let [w_a] = m.blocks[nb].body[..] else { panic!("a's copy") };
        let w_x = *m.blocks[x].body.last().unwrap();
        let [join] = m.blocks[t].phis[..] else { panic!("one join in t") };
        let mut joined = incoming(&m, V::Inst(join));
        joined.sort_by_key(|x| x.1);
        let mut want = vec![(V::Inst(w_a), nb), (V::Inst(w_x), x)];
        want.sort_by_key(|x| x.1);
        assert_eq!(joined, want);
        // t's add reads the join; its wave operation is not copied.
        let [u, call] = m.blocks[t].body[..] else { panic!("t's instructions") };
        assert_eq!(V::Inst(call), first);
        assert!(matches!(op(&m, V::Inst(u)), Op::Bin(Bin::Add, v, _) if v == V::Inst(join)));
    }

    #[test]
    fn a_join_stays_where_its_copy_would_grow_the_program_by_more_than_an_eighth() {
        let Shape { mut m, s, .. } = side_entry(true, false, 0);
        assert_eq!(m.tails(), 0);
        assert!(m.reached()[s]);
    }

    #[test]
    fn copies_that_cannot_all_be_made_within_the_budget_are_all_undone() {
        // 27 lines: s's copy fits the budget (30), t's after it does not (31): neither stays.
        let Shape { mut m, s, .. } = side_entry(true, true, 8);
        let written = m.write();
        let (blocks, insts, consts) = (m.blocks.len(), m.insts.len(), m.consts.len());
        assert_eq!(m.tails(), 0);
        assert!(m.reached()[s]);
        assert_eq!((m.blocks.len(), m.insts.len(), m.consts.len()), (blocks, insts, consts));
        assert_eq!(m.write(), written);
        // With a little more room both are made.
        let Shape { mut m, .. } = side_entry(true, true, 13);
        assert_eq!(m.tails(), 2);
        check(&m);
    }

    #[test]
    fn a_loop_header_entered_from_the_side_stays() {
        // entry -> h;  h: i = phi [0, entry], [i2, q]; br (i == 3), a, x
        // a: br (i == 5), bb, s;  bb -> q;  x -> s
        // s (an inner loop's header): j = phi [0, a], [0, x], [j2, t] -> t
        // t: j2 = j + 1; br (j2 < 4), s, q
        // q: i2 = i + 1; br (i2 < 10), h, out;  out: ret
        let (mut m, b) = module(9);
        let (entry, h, a, bb, x, s, t, q, out) = (b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7], b[8]);
        let i32t = m.int(32);
        let (zero, one, three, four, five, ten) = (m.i32(0), m.i32(1), m.i32(3), m.i32(4), m.i32(5), m.i32(10));
        for _ in 0..40 {
            m.bin(entry, Bin::Add, one, one);
        }
        m.terminate(entry, Term::Br(h));
        let i = m.phi(h, i32t);
        let c0 = m.cmp(h, pred::EQ, i, three);
        m.terminate(h, Term::CondBr(c0, a, x));
        let c1 = m.cmp(a, pred::EQ, i, five);
        m.terminate(a, Term::CondBr(c1, bb, s));
        m.terminate(bb, Term::Br(q));
        m.terminate(x, Term::Br(s));
        let j = m.phi(s, i32t);
        m.terminate(s, Term::Br(t));
        let j2 = m.bin(t, Bin::Add, j, one);
        let c2 = m.cmp(t, pred::IULT, j2, four);
        m.terminate(t, Term::CondBr(c2, s, q));
        m.set_phi(j, vec![(zero, a), (zero, x), (j2, t)]);
        let i2 = m.bin(q, Bin::Add, i, one);
        let c3 = m.cmp(q, pred::IULT, i2, ten);
        m.terminate(q, Term::CondBr(c3, h, out));
        m.set_phi(i, vec![(zero, entry), (i2, q)]);
        m.terminate(out, Term::Ret);
        assert_eq!(m.tails(), 0);
        assert!(m.reached()[s]);
    }

    #[test]
    fn a_latch_entered_from_the_side_stays() {
        // entry -> h;  h: i = phi [0, entry], [k, s], [i2, q]; br (i == 3), a, x
        // a: br (i == 5), bb, s;  bb -> q;  x -> s
        // s (a latch): k = i + 2; br (k < 8), h, q
        // q: i2 = i + 1; br (i2 < 10), h, out;  out: ret
        let (mut m, b) = module(8);
        let (entry, h, a, bb, x, s, q, out) = (b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]);
        let i32t = m.int(32);
        let (zero, one, two, three, five, eight, ten) =
            (m.i32(0), m.i32(1), m.i32(2), m.i32(3), m.i32(5), m.i32(8), m.i32(10));
        for _ in 0..40 {
            m.bin(entry, Bin::Add, one, one);
        }
        m.terminate(entry, Term::Br(h));
        let i = m.phi(h, i32t);
        let c0 = m.cmp(h, pred::EQ, i, three);
        m.terminate(h, Term::CondBr(c0, a, x));
        let c1 = m.cmp(a, pred::EQ, i, five);
        m.terminate(a, Term::CondBr(c1, bb, s));
        m.terminate(bb, Term::Br(q));
        m.terminate(x, Term::Br(s));
        let k = m.bin(s, Bin::Add, i, two);
        let c2 = m.cmp(s, pred::IULT, k, eight);
        m.terminate(s, Term::CondBr(c2, h, q));
        let i2 = m.bin(q, Bin::Add, i, one);
        let c3 = m.cmp(q, pred::IULT, i2, ten);
        m.terminate(q, Term::CondBr(c3, h, out));
        m.set_phi(i, vec![(zero, entry), (k, s), (i2, q)]);
        m.terminate(out, Term::Ret);
        assert_eq!(m.tails(), 0);
        assert!(m.reached()[s]);
    }
}

/// [`HOIST`] (larpcity#5949) and [`GUARDED`] (larpcity#5974), their tests as
/// LarpCity wrote them, with the kit of LarpCity's `opt.rs` tests they are
/// written with.
#[cfg(test)]
mod larpcity_pass_tests {
    use super::*;
    use crate::emit::bitcode::{Attr, Bin, Term, pred};

    struct Kit {
        m: Module,
        b: usize,
        reads: V,
        writes: V,
    }

    fn kit() -> Kit {
        let mut m = Module::default();
        let i32t = m.int(32);
        let void = m.void();
        let fty = m.func_ty(i32t, vec![i32t, i32t]);
        m.ptr(fty);
        let reads = m.function("dx.op.bufferLoad.i32", fty, Some(Attr::ReadOnly), false);
        let writes = m.function("dx.op.bufferStore.i32", fty, Some(Attr::NoUnwind), false);
        let main_ty = m.func_ty(void, vec![]);
        m.ptr(main_ty);
        m.function("main", main_ty, None, true);
        let b = m.new_block();
        Kit {
            m,
            b,
            reads,
            writes,
        }
    }

    struct Diamond {
        k: Kit,
        x: V,
        y: V,
        then: usize,
        other: usize,
    }

    fn diamond() -> Diamond {
        let mut k = kit();
        let (one, two) = (k.m.i32(1), k.m.i32(2));
        let x = k.m.call(k.b, k.reads, vec![one, one]);
        let y = k.m.call(k.b, k.reads, vec![two, two]);
        let c = k.m.cmp(k.b, pred::IULT, x, y);
        let (then, other, join) = (k.m.new_block(), k.m.new_block(), k.m.new_block());
        k.m.terminate(k.b, Term::CondBr(c, then, other));
        k.m.terminate(then, Term::Br(join));
        k.m.terminate(other, Term::Br(join));
        k.m.terminate(join, Term::Ret);
        Diamond {
            k,
            x,
            y,
            then,
            other,
        }
    }

    fn stores(m: &Module, b: usize) -> Vec<Vec<V>> {
        m.blocks[b]
            .body
            .iter()
            .filter_map(|&i| match &m.insts[i as usize].op {
                Op::Call(g, args) if m.funcs[*g as usize].name.contains("Store") => {
                    Some(args.clone())
                }
                _ => None,
            })
            .collect()
    }
    fn home(m: &Module, v: V) -> Option<usize> {
        let V::Inst(i) = v else { return None };
        (0..m.blocks.len()).find(|&b| m.blocks[b].body.contains(&i))
    }

    fn written(m: &Module) -> usize {
        m.blocks.iter().map(|b| b.body.len() + b.phis.len()).sum()
    }

    /// `b -> head (counted to 8, its own latch) -> exit`; the loop's header
    /// and its counter.
    fn counted(m: &mut Module, b: usize) -> (usize, V) {
        let i32t = m.int(32);
        let (zero, one, eight) = (m.i32(0), m.i32(1), m.i32(8));
        let (head, exit) = (m.new_block(), m.new_block());
        m.terminate(b, Term::Br(head));
        let count = m.phi(head, i32t);
        let next = m.bin(head, Bin::Add, count, one);
        let more = m.cmp(head, pred::IULT, next, eight);
        m.terminate(head, Term::CondBr(more, head, exit));
        m.set_phi(count, vec![(zero, b), (next, head)]);
        m.terminate(exit, Term::Ret);
        (head, count)
    }

    /// [`HOIST`]: the `dx.op` functions and constants a heap handle is
    /// made with.
    struct Heap {
        cb: V,
        clamp: V,
        heap: V,
        ann: V,
        op_cb: V,
        op_umin: V,
        op_heap: V,
        op_ann: V,
        props: V,
        no: V,
        yes: V,
    }

    fn heap_fns(m: &mut Module) -> Heap {
        let (i32t, i1t) = (m.int(32), m.int(1));
        let f3 = m.func_ty(i32t, vec![i32t, i32t, i32t]);
        m.ptr(f3);
        let fh = m.func_ty(i32t, vec![i32t, i32t, i1t, i1t]);
        m.ptr(fh);
        Heap {
            cb: m.function("dx.op.cbufferLoadLegacy.i32", f3, Some(Attr::ReadOnly), false),
            clamp: m.function("dx.op.binary.i32", f3, Some(Attr::ReadNone), false),
            heap: m.function("dx.op.createHandleFromHeap", fh, Some(Attr::ReadNone), false),
            ann: m.function("dx.op.annotateHandle", f3, Some(Attr::ReadNone), false),
            op_cb: m.i32(59),
            op_umin: m.i32(40),
            op_heap: m.i32(218),
            op_ann: m.i32(216),
            props: m.i32(1),
            no: m.bool(false),
            yes: m.bool(true),
        }
    }

    /// A uniform heap handle in `b` indexed by an entry-block `cbuffer[row]`
    /// plus 4, clamped to 63, annotated and stored. The CBV load is already
    /// available above the branch; only its pure index computations move.
    fn heap_handle(m: &mut Module, h: &Heap, b: usize, row: V, writes: V) -> [V; 5] {
        let (slot, off, limit) = (m.i32(0), m.i32(4), m.i32(63));
        let r = m.call(0, h.cb, vec![h.op_cb, slot, row]);
        let sum = m.bin(b, Bin::Add, r, off);
        let idx = m.call(b, h.clamp, vec![h.op_umin, sum, limit]);
        let handle = m.call(b, h.heap, vec![h.op_heap, idx, h.no, h.no]);
        let ann = m.call(b, h.ann, vec![h.op_ann, handle, h.props]);
        m.call(b, writes, vec![ann, off]);
        [r, sum, idx, handle, ann]
    }

    #[test]
    fn hoist_lifts_sibling_handles_to_their_dominator_and_keeps_the_rest() {
        let Diamond {
            k: Kit {
                mut m,
                b: entry,
                writes,
                ..
            },
            x,
            y,
            then,
            other,
        } = diamond();
        let h = heap_fns(&mut m);
        let (row0, row1, row2, off) = (m.i32(0), m.i32(1), m.i32(2), m.i32(4));
        let slot = m.i32(0);

        // The same uniform handle in both branches: one, in `entry`.
        let [r1, sum1, idx1, h1, a1] = heap_handle(&mut m, &h, then, row0, writes);
        let [r2, sum2, idx2, h2, a2] = heap_handle(&mut m, &h, other, row0, writes);
        // Handles of different rows: one of each, so each stays.
        let [r_one, .., h_one, _] = heap_handle(&mut m, &h, then, row1, writes);
        let [r_two, .., h_two, _] = heap_handle(&mut m, &h, other, row2, writes);
        // A non-uniform handle of the same index stays.
        let h_nu = m.call(then, h.heap, vec![h.op_heap, idx1, h.no, h.yes]);
        m.call(then, writes, vec![h_nu, off]);
        // A constant buffer row at a dynamic index, and a division (it
        // can trap on a divisor the branch excluded), stay in both.
        let mut stays = Vec::new();
        for b in [then, other] {
            let dyn_row = m.call(b, h.cb, vec![h.op_cb, slot, x]);
            let h_dyn = m.call(b, h.heap, vec![h.op_heap, dyn_row, h.no, h.no]);
            m.call(b, writes, vec![h_dyn, off]);
            let q = m.bin(b, Bin::UDiv, x, y);
            let h_div = m.call(b, h.heap, vec![h.op_heap, q, h.no, h.no]);
            m.call(b, writes, vec![h_div, off]);
            stays.extend([(dyn_row, b), (h_dyn, b), (q, b), (h_div, b)]);
        }

        let before = written(&m);
        m.optimise(HOIST | REUSE | DEAD);
        let shared = stores(&m, then)[0][0];
        assert_eq!(shared, stores(&m, other)[0][0], "both branches store one handle");
        assert!(shared == a1 || shared == a2);
        for v in [r1, sum1, idx1, h1, a1, r2, sum2, idx2, h2, a2] {
            assert!(home(&m, v).is_none_or(|b| b == entry), "{v:?} must leave the branch");
        }
        assert_eq!(home(&m, shared), Some(entry));
        assert_eq!(home(&m, r_one), Some(entry));
        assert_eq!(home(&m, h_one), Some(then));
        assert_eq!(home(&m, r_two), Some(entry));
        assert_eq!(home(&m, h_two), Some(other));
        assert_eq!(home(&m, h_nu), Some(then));
        for (v, b) in stays {
            assert_eq!(home(&m, v), Some(b), "{v:?} must stay in its branch");
        }
        // The second copy of the row read, sum, clamp, handle, annotation.
        assert_eq!(written(&m), before - 5);
        m.write();
    }

    #[test]
    fn hoist_lifts_loop_invariant_handles_and_keeps_varying_ones() {
        let mut k = kit();
        let (head, count) = counted(&mut k.m, k.b);
        let h = heap_fns(&mut k.m);
        let (row, off) = (k.m.i32(4), k.m.i32(4));
        // Made from a constant buffer row alone: out of the loop.
        let chain = heap_handle(&mut k.m, &h, head, row, k.writes);
        // Indexed by the loop's counter: stays.
        let h_count = k.m.call(head, h.heap, vec![h.op_heap, count, h.no, h.no]);
        k.m.call(head, k.writes, vec![h_count, off]);
        // Indexed by a buffer read after a store in the loop: stays (the
        // read is not moved over the store, nor out of the loop).
        k.m.call(head, k.writes, vec![off, off]);
        let read = k.m.call(head, k.reads, vec![off, off]);
        let h_read = k.m.call(head, h.heap, vec![h.op_heap, read, h.no, h.no]);
        k.m.call(head, k.writes, vec![h_read, off]);
        // A shift by an amount not known to be below the width: stays.
        let shifted = k.m.bin(head, Bin::Shl, chain[1], count);
        let h_shift = k.m.call(head, h.heap, vec![h.op_heap, shifted, h.no, h.no]);
        k.m.call(head, k.writes, vec![h_shift, off]);

        k.m.optimise(HOIST);
        for v in chain {
            assert_eq!(home(&k.m, v), Some(k.b), "{v:?} must leave the loop");
        }
        for v in [h_count, read, h_read, shifted, h_shift] {
            assert_eq!(home(&k.m, v), Some(head), "{v:?} must stay in the loop");
        }
        k.m.write();
    }

    #[test]
    fn hoist_keeps_handles_whose_index_a_branch_makes() {
        let Diamond {
            k: Kit {
                mut m, reads, writes, ..
            },
            x,
            y,
            then,
            other,
        } = diamond();
        let h = heap_fns(&mut m);
        let (row, off) = (m.i32(3), m.i32(4));
        // One copy below one branch: no loop to leave, no copy to share.
        let single = heap_handle(&mut m, &h, then, row, writes);
        let mut stays = Vec::new();
        for b in [then, other] {
            // A buffer read after a store in each branch: alike, but two
            // values, each made below its branch.
            m.call(b, writes, vec![off, off]);
            let read = m.call(b, reads, vec![off, off]);
            let h_read = m.call(b, h.heap, vec![h.op_heap, read, h.no, h.no]);
            m.call(b, writes, vec![h_read, off]);
            // A select (a guarded register write) in each branch.
            let c = m.cmp(b, pred::IULT, x, y);
            let sel = m.select(b, c, x, y);
            let h_sel = m.call(b, h.heap, vec![h.op_heap, sel, h.no, h.no]);
            m.call(b, writes, vec![h_sel, off]);
            stays.extend([(read, b), (h_read, b), (sel, b), (h_sel, b)]);
        }

        m.optimise(HOIST | REUSE | DEAD);
        assert_eq!(home(&m, single[0]), Some(0));
        for v in single.into_iter().skip(1) {
            assert_eq!(home(&m, v), Some(then), "{v:?} must stay in its branch");
        }
        for (v, b) in stays {
            assert_eq!(home(&m, v), Some(b), "{v:?} must stay in its branch");
        }
        m.write();
    }

    #[test]
    fn hoist_keeps_cbv_load_below_a_loop_entry_guard() {
        let Kit { mut m, b: entry, reads, writes } = kit();
        let h = heap_fns(&mut m);
        let zero = m.i32(0);
        let x = m.call(entry, reads, vec![zero, zero]);
        let cbv = m.call(entry, h.heap, vec![h.op_heap, x, h.no, h.no]);
        let (header, body, exit) = (m.new_block(), m.new_block(), m.new_block());
        m.terminate(entry, Term::Br(header));
        let condition = m.cmp(header, pred::IULT, x, zero);
        m.terminate(header, Term::CondBr(condition, body, exit));
        let row = m.call(body, h.cb, vec![h.op_cb, cbv, zero]);
        let derived = m.call(body, h.heap, vec![h.op_heap, row, h.no, h.no]);
        m.call(body, writes, vec![derived, zero]);
        m.terminate(body, Term::Br(header));
        m.terminate(exit, Term::Ret);

        m.optimise(ALL);
        assert_eq!(home(&m, row), Some(body), "CBV access must remain below its entry guard");
        assert_eq!(home(&m, derived), Some(body));
        m.write();
    }

    #[test]
    fn hoist_bounds_shared_index_signatures_across_handles() {
        let Diamond { k: Kit { mut m, .. }, x, then, .. } = diamond();
        let h = heap_fns(&mut m);
        let mut index = x;
        let mut handles = Vec::new();
        for _ in 0..48 {
            index = m.bin(then, Bin::Add, index, index);
            let V::Inst(handle) = m.call(then, h.heap, vec![h.op_heap, index, h.no, h.no]) else {
                panic!("expected a handle instruction");
            };
            handles.push(handle);
        }
        let mut memo = vec![None; m.insts.len()];
        let mut skipped = 0;
        for handle in handles {
            if let Some(sig) = m.inst_handle_sig(handle, 16, &mut memo) {
                assert!(sig.nodes() <= 256, "shared index expanded beyond the signature budget");
            } else {
                skipped += 1;
            }
        }
        assert!(skipped > 0, "oversized index signatures must be skipped");
    }

    /// Here [`HOIST`] is bit 1024 (LarpCity's 128 is [`JUMPS`]), and not
    /// one of the passes that run by default.
    #[test]
    fn hoist_is_bit_1024_and_not_run_by_default() {
        assert_eq!(HOIST, 1024);
        assert_eq!(ALL & HOIST, 0);
        assert_eq!(MODULE & HOIST, HOIST);
        assert_eq!(KNOWN & HOIST, HOIST);
        assert_eq!(crate::emit::parse_shader_opt(None), ALL);
        assert_eq!(crate::emit::parse_shader_opt(Some("invalid")), ALL);
        assert_eq!(crate::emit::parse_shader_opt(Some("0x400")), HOIST);
        assert_eq!(crate::emit::parse_shader_opt(Some("1791")), ALL | HOIST);
    }

    /// LarpCity's `ALL` with [`GUARDED`] and [`HOIST`] (no [`JUMPS`] nor
    /// [`TAILS`], which change the blocks the tests count).
    const LARPCITY_ALL: u32 = DEAD | FOLD | REUSE | FACTS | LOADS | FIXED | FIRST | HOIST | GUARDED;

    /// Here [`GUARDED`] is bit 4096 (LarpCity's 512 is [`TAILS`]), and not
    /// one of the passes that run by default.
    #[test]
    fn guarded_is_bit_4096_and_not_run_by_default() {
        assert_eq!(GUARDED, 4096);
        assert_eq!(ALL & GUARDED, 0);
        assert_eq!(MODULE & GUARDED, GUARDED);
        assert_eq!(KNOWN & GUARDED, GUARDED);
        assert_eq!(crate::emit::parse_shader_opt(Some("4096")), GUARDED);
        assert_eq!(crate::emit::parse_shader_opt(Some("4863")), ALL | GUARDED);
        assert_eq!(crate::emit::parse_shader_opt(Some("5887")), ALL | HOIST | GUARDED);
    }
    fn select_operands(m: &Module, v: V) -> Option<(V, V, V)> {
        let V::Inst(i) = v else { return None };
        match m.insts.get(i as usize)?.op {
            Op::Select(c, t, f) => Some((c, t, f)),
            _ => None,
        }
    }

    #[test]
    fn guarded_demand_unwraps_chains_conjunctions_and_bitcast_selects() {
        let Kit {
            mut m,
            b,
            reads,
            writes,
        } = kit();
        let (i32t, f32t) = (m.int(32), m.float());
        let (z, k1, k2, k3, k4, k5, k6, k7) = (
            m.i32(0),
            m.i32(1),
            m.i32(2),
            m.i32(3),
            m.i32(4),
            m.i32(5),
            m.i32(6),
            m.i32(7),
        );
        let r0 = m.call(b, reads, vec![z, k1]);
        let r1 = m.call(b, reads, vec![z, k2]);
        let r2 = m.call(b, reads, vec![z, k3]);
        let old1 = m.call(b, reads, vec![z, k4]);
        let old2 = m.call(b, reads, vec![z, k5]);
        let x1 = m.call(b, reads, vec![z, k6]);
        let x2 = m.call(b, reads, vec![z, k7]);

        let c0 = m.cmp(b, pred::NE, r0, z);
        let c1 = m.cmp(b, pred::NE, r1, z);
        let c2 = m.cmp(b, pred::NE, r2, z);
        let vcc = m.cmp(b, pred::IUGT, x1, x2);
        let g1 = m.bin(b, Bin::And, c0, c1);
        let g2_tail = m.bin(b, Bin::And, c1, c2);
        let g2 = m.bin(b, Bin::And, c0, g2_tail);

        let f1 = m.cast(b, Cast::Bitcast, x1, f32t);
        let f2 = m.cast(b, Cast::Bitcast, x2, f32t);
        let f1_i = m.cast(b, Cast::Bitcast, f1, i32t);
        let s1 = m.select(b, g1, f1_i, old1);

        let s1_f = m.cast(b, Cast::Bitcast, s1, f32t);
        let sum = m.bin(b, Bin::Add, s1_f, f2);
        let sum_i = m.cast(b, Cast::Bitcast, sum, i32t);
        let prod = m.bin(b, Bin::Mul, sum, f2);
        let prod_i = m.cast(b, Cast::Bitcast, prod, i32t);
        let out_branch = m.select(b, vcc, prod_i, sum_i);
        let out = m.select(b, g2, out_branch, old2);

        m.call(b, writes, vec![out, z]);
        m.terminate(b, Term::Ret);

        m.optimise(GUARDED | FOLD | REUSE | DEAD);
        let selects: Vec<_> = m.blocks[b]
            .body
            .iter()
            .filter(|&&i| matches!(m.insts[i as usize].op, Op::Select(..)))
            .copied()
            .collect();
        assert_eq!(selects.len(), 2, "expected 2 selects, got {}", selects.len());
        m.write();
    }

    #[test]
    fn guard_facts_keep_true_arm_guard_after_false_arm_use() {
        let Kit {
            mut m,
            b,
            reads,
            writes,
        } = kit();
        let (z, k1, k2, k3, k4, k5, k6, k7) = (
            m.i32(0),
            m.i32(1),
            m.i32(2),
            m.i32(3),
            m.i32(4),
            m.i32(5),
            m.i32(6),
            m.i32(7),
        );
        let r0 = m.call(b, reads, vec![z, k1]);
        let r1 = m.call(b, reads, vec![z, k2]);
        let a = m.call(b, reads, vec![z, k3]);
        let oa = m.call(b, reads, vec![z, k4]);
        let old = m.call(b, reads, vec![z, k5]);
        let y = m.call(b, reads, vec![z, k6]);
        let g0 = m.cmp(b, pred::NE, r0, z);
        let g1 = m.cmp(b, pred::NE, r1, z);
        let inner = m.select(b, g0, a, oa);
        let x = m.bin(b, Bin::Add, inner, k7);
        let s0 = m.select(b, g0, x, old);
        let s1 = m.select(b, g1, y, s0);
        m.call(b, writes, vec![s0, z]);
        m.call(b, writes, vec![s1, k1]);
        m.terminate(b, Term::Ret);
        m.optimise(GUARDED | FOLD | REUSE | DEAD);
        m.write();
        let selects = m.blocks[b]
            .body
            .iter()
            .filter(|&&i| matches!(m.insts[i as usize].op, Op::Select(..)))
            .count();
        assert_eq!(selects, 2, "monotone demand must unwrap inner select, leaving 2");
        assert!(select_operands(&m, inner).is_some());
    }

    #[test]
    fn guarded_demand_negative_controls_preserve_traps_lanes_reads_derivatives_and_narrowed_false_arm() {
        let Kit {
            mut m,
            b,
            reads,
            writes,
        } = kit();
        let (i32t, f32t) = (m.int(32), m.float());
        let fty = m.func_ty(i32t, vec![i32t, i32t]);
        m.ptr(fty);
        let wave_sum = m.function("dx.op.waveActiveAllOp.i32", fty, Some(Attr::NoUnwind), false);
        let unary_fty = m.func_ty(f32t, vec![i32t, f32t]);
        m.ptr(unary_fty);
        let unary_f32 = m.function("dx.op.unary.f32", unary_fty, Some(Attr::ReadNone), false);

        let (z, k1, k2, k3, k4) = (m.i32(0), m.i32(1), m.i32(2), m.i32(3), m.i32(4));
        let r0 = m.call(b, reads, vec![z, k1]);
        let r1 = m.call(b, reads, vec![z, k2]);
        let d = m.call(b, reads, vec![z, k3]);
        let old = m.call(b, reads, vec![z, k4]);
        let g1 = m.cmp(b, pred::NE, r0, z);
        let c2 = m.cmp(b, pred::NE, r1, z);
        let g2 = m.bin(b, Bin::And, g1, c2);

        // 1. Trapping integer UDiv: must NOT unwrap guarded divisor.
        let safe_div = m.select(b, g1, d, k1);
        let q = m.bin(b, Bin::UDiv, r1, safe_div);
        let out_div = m.select(b, g1, q, old);

        // 2. Cross-lane wave op: must NOT unwrap operand under `g1`.
        let lane_in = m.select(b, g1, d, z);
        let wsum = m.call(b, wave_sum, vec![k1, lane_in]);
        let out_wave = m.select(b, g1, wsum, old);

        // 3. Memory read (`Effect::Reads`): must NOT unwrap address/index under `g1`.
        let safe_idx = m.select(b, g1, d, k2);
        let loaded = m.call(b, reads, vec![safe_idx, k1]);
        let out_load = m.select(b, g1, loaded, old);

        // 4. False arm of narrowed guard `g2 = g1 & c2`: `g2 == false` does NOT
        //    imply `g1 == false`.
        let outer_g1 = m.select(b, g1, d, old);
        let out_narrow_f = m.select(b, g2, r1, outer_g1);

        // 5. Screen derivatives (`dx.op.unary.f32` opcodes 83..=86): read neighbor
        //    quad lanes and must NOT unwrap guarded operands, whereas pure per-lane
        //    `FAbs` (opcode 6) MUST unwrap.
        let zero_f = m.f32(0.0f32.to_bits());
        let d_f = m.cast(b, Cast::Bitcast, d, f32t);
        let mut deriv_sum = zero_f;
        let mut deriv_calls = Vec::new();
        for (idx, op_deriv) in [83u32, 84, 85, 86].into_iter().enumerate() {
            let op_k = m.i32(op_deriv);
            let old_slot = m.i32(10 + idx as u32);
            let old_read = m.call(b, reads, vec![z, old_slot]);
            let old_f = m.cast(b, Cast::Bitcast, old_read, f32t);
            let guarded_f = m.select(b, g1, d_f, old_f);
            let dv = m.call(b, unary_f32, vec![op_k, guarded_f]);
            deriv_calls.push(dv);
            deriv_sum = m.bin(b, Bin::Add, deriv_sum, dv);
        }
        let deriv_i = m.cast(b, Cast::Bitcast, deriv_sum, i32t);
        let out_deriv = m.select(b, g1, deriv_i, old);

        let fabs_k = m.i32(6);
        let k14 = m.i32(14);
        let fabs_old_i = m.call(b, reads, vec![z, k14]);
        let fabs_old = m.cast(b, Cast::Bitcast, fabs_old_i, f32t);
        let fabs_in = m.select(b, g1, d_f, fabs_old);
        let fabs_v = m.call(b, unary_f32, vec![fabs_k, fabs_in]);
        let fabs_i = m.cast(b, Cast::Bitcast, fabs_v, i32t);
        let out_fabs = m.select(b, g1, fabs_i, old);

        let s1 = m.bin(b, Bin::Add, out_div, out_wave);
        let s2 = m.bin(b, Bin::Add, out_load, out_narrow_f);
        let s3 = m.bin(b, Bin::Add, out_deriv, out_fabs);
        let s12 = m.bin(b, Bin::Add, s1, s2);
        let total = m.bin(b, Bin::Add, s12, s3);
        m.call(b, writes, vec![total, z]);
        m.terminate(b, Term::Ret);

        m.optimise(GUARDED | FOLD | REUSE | DEAD);
        let selects = m.blocks[b]
            .body
            .iter()
            .filter(|&&i| matches!(m.insts[i as usize].op, Op::Select(..)))
            .count();
        assert_eq!(
            selects, 14,
            "8 baseline + 4 derivative-guarded selects + out_deriv + out_fabs (14) must remain while fabs_in unwraps"
        );
        for dv in deriv_calls {
            let V::Inst(call_id) = dv else { unreachable!() };
            let Op::Call(_, args) = &m.insts[call_id as usize].op else {
                panic!()
            };
            assert!(
                select_operands(&m, args[1]).is_some(),
                "derivative call {dv:?} must keep its guarded Select operand"
            );
        }
        let V::Inst(fabs_call_id) = fabs_v else { unreachable!() };
        let Op::Call(_, fabs_args) = &m.insts[fabs_call_id as usize].op else {
            panic!()
        };
        assert_eq!(fabs_args[1], d_f, "pure per-lane unary opcode 6 (FAbs) must unwrap to d_f");
        m.write();
    }

    #[test]
    fn guarded_demand_crossing_max_set_stays_sound_and_conservative() {
        for true_arm in [true, false] {
            let Kit {
                mut m,
                b,
                reads,
                writes,
            } = kit();
            let z = m.i32(0);
            let preds: Vec<V> = (1..=10)
                .map(|k| {
                    let kk = m.i32(k);
                    let r = m.call(b, reads, vec![z, kk]);
                    m.cmp(b, pred::NE, r, z)
                })
                .collect();
            let (k20, k21, k22, k23) = (m.i32(20), m.i32(21), m.i32(22), m.i32(23));
            let a_hi = m.call(b, reads, vec![z, k20]);
            let b_hi = m.call(b, reads, vec![z, k21]);
            let c_hi = m.call(b, reads, vec![z, k22]);
            let d_hi = m.call(b, reads, vec![z, k23]);
            let olds: Vec<V> = (30..40)
                .map(|k| {
                    let kk = m.i32(k);
                    m.call(b, reads, vec![z, kk])
                })
                .collect();

            // `preds[0]` fits within `MAX_SET = 8`; `preds[9]` overflows it and must
            // be conservatively dropped rather than folded unsoundly.
            let inner_kept = if true_arm {
                m.select(b, preds[0], a_hi, b_hi)
            } else {
                m.select(b, preds[0], b_hi, a_hi)
            };
            let inner_overflow = if true_arm {
                m.select(b, preds[9], c_hi, d_hi)
            } else {
                m.select(b, preds[9], d_hi, c_hi)
            };
            let leaf = m.bin(b, Bin::Add, inner_kept, inner_overflow);

            let mut cur = leaf;
            for i in (0..10).rev() {
                cur = if true_arm {
                    m.select(b, preds[i], cur, olds[i])
                } else {
                    m.select(b, preds[i], olds[i], cur)
                };
            }
            m.call(b, writes, vec![cur, z]);
            m.terminate(b, Term::Ret);

            m.optimise(GUARDED | FOLD | REUSE | DEAD);
            let selects: Vec<V> = m.blocks[b]
                .body
                .iter()
                .filter(|&&i| matches!(m.insts[i as usize].op, Op::Select(..)))
                .map(|&i| V::Inst(i))
                .collect();
            assert_eq!(
                selects.len(),
                11,
                "true_arm={true_arm}: 10 outer selects + saturated inner_overflow must remain"
            );
            assert!(
                !selects.contains(&inner_kept),
                "true_arm={true_arm}: predicate within MAX_SET=8 must still unwrap"
            );
            assert!(
                selects.contains(&inner_overflow),
                "true_arm={true_arm}: predicate past MAX_SET=8 must stay conservatively guarded"
            );
            let V::Inst(leaf_id) = leaf else { panic!("leaf must be inst") };
            assert!(
                matches!(
                    m.insts[leaf_id as usize].op,
                    Op::Bin(Bin::Add, x, y) if x == a_hi && y == inner_overflow
                ),
                "true_arm={true_arm}: unwrapped arm must keep a_hi and preserve inner_overflow"
            );
            m.write();
        }
    }

    #[test]
    fn guarded_demand_multiblock_phi_overflow_stays_sound() {
        struct Probes {
            phi1: V,
            unwrapped: [V; 8],
            overflow_kept: [V; 8],
            required_kept: [V; 6],
            over_t8_else: V,
        }

        fn eval_module(m: &Module, slots: &HashMap<u32, u32>) -> Vec<(u32, u32)> {
            let mut vals = vec![0u32; m.insts.len()];
            let mut outputs = Vec::new();
            let val_of = |vals: &[u32], v: V| -> u32 {
                match v {
                    V::Const(c) => match m.consts[c as usize].1 {
                        Const::Int(k) => k as u32,
                        _ => panic!("unexpected non-int constant"),
                    },
                    V::Inst(i) => vals[i as usize],
                    _ => panic!("unexpected value kind"),
                }
            };
            let (mut prev, mut cur) = (usize::MAX, 0usize);
            for _ in 0..64 {
                let mut phi_updates = Vec::with_capacity(m.blocks[cur].phis.len());
                for &p in &m.blocks[cur].phis {
                    let Op::Phi(ref inc) = m.insts[p as usize].op else {
                        panic!("expected phi");
                    };
                    let &(v, _) = inc
                        .iter()
                        .find(|&&(_, from)| from == prev)
                        .expect("missing incoming phi edge");
                    phi_updates.push((p, val_of(&vals, v)));
                }
                for (p, v) in phi_updates {
                    vals[p as usize] = v;
                }
                for &i in &m.blocks[cur].body {
                    vals[i as usize] = match &m.insts[i as usize].op {
                        Op::Call(f, args) => match m.funcs[*f as usize].name.as_str() {
                            "dx.op.bufferLoad.i32" => {
                                let slot = val_of(&vals, args[1]);
                                slots.get(&slot).copied().unwrap_or(0)
                            }
                            "dx.op.bufferStore.i32" => {
                                outputs.push((val_of(&vals, args[0]), val_of(&vals, args[1])));
                                0
                            }
                            other => panic!("unexpected call {other}"),
                        },
                        Op::Cmp(p, a, b) => {
                            let (va, vb) = (val_of(&vals, *a), val_of(&vals, *b));
                            match *p {
                                pred::EQ => u32::from(va == vb),
                                pred::NE => u32::from(va != vb),
                                _ => panic!("unexpected cmp {p}"),
                            }
                        }
                        Op::Bin(op, a, b) => {
                            let (va, vb) = (val_of(&vals, *a), val_of(&vals, *b));
                            let raw = match op {
                                Bin::Add => va.wrapping_add(vb),
                                Bin::Xor => va ^ vb,
                                Bin::And => va & vb,
                                Bin::Or => va | vb,
                                _ => panic!("unexpected bin {op:?}"),
                            };
                            if matches!(m.types[m.insts[i as usize].ty.0 as usize], TypeDef::Int(1))
                            {
                                raw & 1
                            } else {
                                raw
                            }
                        }
                        Op::Select(c, t, f) => {
                            if (val_of(&vals, *c) & 1) != 0 {
                                val_of(&vals, *t)
                            } else {
                                val_of(&vals, *f)
                            }
                        }
                        other => panic!("unexpected op {other:?}"),
                    };
                }
                match m.blocks[cur].term.expect("missing block terminator") {
                    Term::Ret => return outputs,
                    Term::Br(dst) => {
                        prev = cur;
                        cur = dst;
                    }
                    Term::CondBr(c, t, f) => {
                        let dst = if (val_of(&vals, c) & 1) != 0 { t } else { f };
                        prev = cur;
                        cur = dst;
                    }
                }
            }
            panic!("evaluation exceeded step bound");
        }

        let build = || -> (Module, Probes) {
            let Kit {
                mut m,
                b: entry,
                reads,
                writes,
            } = kit();
            let i32t = m.int(32);
            let z = m.i32(0);
            let k1 = m.i32(1);

            let load_slot = |m: &mut Module, blk: usize, slot: u32| -> V {
                let s = m.i32(slot);
                m.call(blk, reads, vec![z, s])
            };
            let load_pred = |m: &mut Module, blk: usize, slot: u32| -> V {
                let v = load_slot(m, blk, slot);
                m.cmp(blk, pred::NE, v, z)
            };

            let br0 = load_pred(&mut m, entry, 1);
            let br1 = load_pred(&mut m, entry, 2);
            let br2 = load_pred(&mut m, entry, 3);
            let t: Vec<V> = (0..11).map(|i| load_pred(&mut m, entry, 10 + i)).collect();
            let f: Vec<V> = (0..11).map(|i| load_pred(&mut m, entry, 30 + i)).collect();
            let t_only_then = load_pred(&mut m, entry, 50);
            let t_only_else = load_pred(&mut m, entry, 51);
            let f_only_then = load_pred(&mut m, entry, 52);
            let f_only_else = load_pred(&mut m, entry, 53);
            let t_req = load_pred(&mut m, entry, 54);
            let f_req = load_pred(&mut m, entry, 55);

            let arms: Vec<(V, V)> = (0..22)
                .map(|i| {
                    let a = load_slot(&mut m, entry, 60 + 2 * i);
                    let b = load_slot(&mut m, entry, 61 + 2 * i);
                    (a, b)
                })
                .collect();
            let tag_b2_then = load_slot(&mut m, entry, 110);
            let tag_b2_else = load_slot(&mut m, entry, 111);
            let tag_b3_then = load_slot(&mut m, entry, 112);
            let tag_b3_else = load_slot(&mut m, entry, 113);
            let base_fb = load_slot(&mut m, entry, 114);
            let mut fb_seq = 0u32;
            let mut next_fb = |m: &mut Module| -> V {
                fb_seq += 1;
                let c = m.i32(fb_seq);
                m.bin(entry, Bin::Add, base_fb, c)
            };

            let b1_then = m.new_block();
            let b1_else = m.new_block();
            let join1 = m.new_block();
            let b2_then = m.new_block();
            let b2_else = m.new_block();
            let join2 = m.new_block();
            let b3_then = m.new_block();
            let b3_else = m.new_block();
            let exit = m.new_block();
            m.terminate(entry, Term::CondBr(br0, b1_then, b1_else));

            // Diamond 1 (`b1_then` / `b1_else` -> `join1`):
            // `t[0..=6]` and `f[0..=6]` fit within `MAX_SET = 8` on every path through
            // `phi3 -> phi2 -> phi1` and unwrap. `t[7..=10]` and `f[7..=10]` overflow
            // `MAX_SET = 8` (directly in `b3` or via DFS Visit-1 saturation before `phi2`
            // shrinks from 8 to 7) and stay conservatively guarded.
            let kept_t0_then = m.select(b1_then, t[0], arms[0].0, arms[0].1);
            let kept_t4_then = m.select(b1_then, t[4], arms[20].0, arms[20].1);
            let kept_f0_then = m.select(b1_then, f[0], arms[2].1, arms[2].0);
            let kept_f4_then = m.select(b1_then, f[4], arms[21].1, arms[21].0);
            let over_t7_then = m.select(b1_then, t[7], arms[4].0, arms[4].1);
            let over_t9_then = m.select(b1_then, t[9], arms[1].0, arms[1].1);
            let over_t10_then = m.select(b1_then, t[10], arms[5].0, arms[5].1);
            let over_f7_then = m.select(b1_then, f[7], arms[6].1, arms[6].0);
            let over_f9_then = m.select(b1_then, f[9], arms[3].1, arms[3].0);
            let over_f10_then = m.select(b1_then, f[10], arms[7].1, arms[7].0);
            let req_path_t = m.select(b1_then, t_only_then, arms[8].0, arms[8].1);
            let req_path_f = m.select(b1_then, f_only_then, arms[9].1, arms[9].0);
            let v1_then = [
                kept_t0_then,
                kept_t4_then,
                kept_f0_then,
                kept_f4_then,
                over_t7_then,
                over_t9_then,
                over_t10_then,
                over_f7_then,
                over_f9_then,
                over_f10_then,
                req_path_t,
                req_path_f,
            ]
            .into_iter()
            .reduce(|acc, x| m.bin(b1_then, Bin::Add, acc, x))
            .unwrap();

            // `phi_shared` merges a saturated 8-guard consumer (`b3_then`) with a narrow
            // 3-guard consumer (`exit`), so `t[5]` / `f[5]` must stay guarded.
            let sh_kept_t0 = m.select(b1_then, t[0], arms[16].0, arms[16].1);
            let sh_kept_f0 = m.select(b1_then, f[0], arms[17].1, arms[17].0);
            let sh_req_t5 = m.select(b1_then, t[5], arms[18].0, arms[18].1);
            let sh_req_f5 = m.select(b1_then, f[5], arms[19].1, arms[19].0);
            let sh_then = [sh_kept_t0, sh_kept_f0, sh_req_t5, sh_req_f5]
                .into_iter()
                .reduce(|acc, x| m.bin(b1_then, Bin::Add, acc, x))
                .unwrap();
            m.terminate(b1_then, Term::Br(join1));

            // Direct select chain on `b1_else` incoming edge exercises PHI-operand rewriting.
            let req_unheld_t = m.select(b1_else, t_req, arms[10].0, arms[10].1);
            let req_unheld_f = m.select(b1_else, f_req, arms[11].1, arms[11].0);
            let core_else = m.bin(b1_else, Bin::Add, req_unheld_t, req_unheld_f);
            let over_f8_else = m.select(b1_else, f[8], arms[12].1, core_else);
            let over_t8_else = m.select(b1_else, t[8], over_f8_else, arms[13].1);
            let kept_f6_else = m.select(b1_else, f[6], arms[14].1, over_t8_else);
            let kept_t6_else = m.select(b1_else, t[6], kept_f6_else, arms[15].1);
            let sh_else = m.bin(b1_else, Bin::Xor, arms[0].0, arms[19].0);
            m.terminate(b1_else, Term::Br(join1));

            let phi1 = m.phi(join1, i32t);
            m.set_phi(phi1, vec![(v1_then, b1_then), (kept_t6_else, b1_else)]);
            let phi_shared = m.phi(join1, i32t);
            m.set_phi(phi_shared, vec![(sh_then, b1_then), (sh_else, b1_else)]);
            m.terminate(join1, Term::CondBr(br1, b2_then, b2_else));

            let mut wrap_guards =
                |m: &mut Module, blk: usize, inner: V, t_gs: &[V], f_gs: &[V]| -> V {
                    let mut cur = inner;
                    for &fg in f_gs.iter().rev() {
                        let fb = next_fb(m);
                        cur = m.select(blk, fg, fb, cur);
                    }
                    for &tg in t_gs.iter().rev() {
                        let fb = next_fb(m);
                        cur = m.select(blk, tg, cur, fb);
                    }
                    cur
                };

            // Diamond 2 (`b2_then` / `b2_else` -> `join2`): refills slot 8 with `t[9]` / `f[9]`
            // and overflows again on `t[10]` / `f[10]`.
            let s2_then_in = m.bin(b2_then, Bin::Add, phi1, tag_b2_then);
            let s2_then = wrap_guards(&mut m, b2_then, s2_then_in, &[t[9], t[10]], &[f[9], f[10]]);
            m.terminate(b2_then, Term::Br(join2));

            let s2_else_in = m.bin(b2_else, Bin::Xor, phi1, tag_b2_else);
            let s2_else = wrap_guards(&mut m, b2_else, s2_else_in, &[t[9], t[10]], &[f[9], f[10]]);
            m.terminate(b2_else, Term::Br(join2));

            let phi2 = m.phi(join2, i32t);
            m.set_phi(phi2, vec![(s2_then, b2_then), (s2_else, b2_else)]);
            m.terminate(join2, Term::CondBr(br2, b3_then, b3_else));

            // Diamond 3 (`b3_then` / `b3_else` -> `exit`): each arm saturates `MAX_SET = 8`
            // with 4 exit guards + 4 arm guards, dropping `t[7..=8]` and `f[7..=8]`, before
            // `phi2` intersects away `t_only_*` / `f_only_*` down to 7 shared guards.
            let b3_then_sum = m.bin(b3_then, Bin::Add, phi2, phi_shared);
            let b3_then_in = m.bin(b3_then, Bin::Add, b3_then_sum, tag_b3_then);
            let s3_then = wrap_guards(
                &mut m,
                b3_then,
                b3_then_in,
                &[t[4], t[5], t[6], t_only_then, t[7], t[8]],
                &[f[4], f[5], f[6], f_only_then, f[7], f[8]],
            );
            m.terminate(b3_then, Term::Br(exit));

            let b3_else_in = m.bin(b3_else, Bin::Xor, phi2, tag_b3_else);
            let s3_else = wrap_guards(
                &mut m,
                b3_else,
                b3_else_in,
                &[t[4], t[5], t[6], t_only_else, t[7], t[8]],
                &[f[4], f[5], f[6], f_only_else, f[7], f[8]],
            );
            m.terminate(b3_else, Term::Br(exit));

            let phi3 = m.phi(exit, i32t);
            m.set_phi(phi3, vec![(s3_then, b3_then), (s3_else, b3_else)]);
            let out_main = wrap_guards(&mut m, exit, phi3, &t[0..4], &f[0..4]);
            m.call(exit, writes, vec![out_main, z]);

            let narrow_hop = m.bin(exit, Bin::Add, phi_shared, tag_b2_then);
            let out_narrow = wrap_guards(&mut m, exit, narrow_hop, &t[0..3], &f[0..3]);
            m.call(exit, writes, vec![out_narrow, k1]);
            m.terminate(exit, Term::Ret);

            let probes = Probes {
                phi1,
                unwrapped: [
                    kept_t0_then,
                    kept_t4_then,
                    kept_f0_then,
                    kept_f4_then,
                    kept_t6_else,
                    kept_f6_else,
                    sh_kept_t0,
                    sh_kept_f0,
                ],
                overflow_kept: [
                    over_t7_then,
                    over_t9_then,
                    over_t10_then,
                    over_f7_then,
                    over_f9_then,
                    over_f10_then,
                    over_t8_else,
                    over_f8_else,
                ],
                required_kept: [
                    req_path_t,
                    req_path_f,
                    req_unheld_t,
                    req_unheld_f,
                    sh_req_t5,
                    sh_req_f5,
                ],
                over_t8_else,
            };
            (m, probes)
        };

        let (m_ref, _) = build();
        m_ref.write();

        for passes in [GUARDED | FOLD | REUSE | DEAD, LARPCITY_ALL] {
            let (mut m_opt, probes) = build();
            m_opt.optimise(passes);
            m_opt.write();

            assert_eq!(
                m_opt.reached().iter().filter(|&&r| r).count(),
                10,
                "passes={passes}: all 10 multi-diamond blocks must remain reachable"
            );
            let live_selects: Vec<V> = m_opt
                .blocks
                .iter()
                .flat_map(|blk| &blk.body)
                .filter(|&&i| matches!(m_opt.insts[i as usize].op, Op::Select(..)))
                .map(|&i| V::Inst(i))
                .collect();

            for v in probes.unwrapped {
                assert!(
                    !live_selects.contains(&v),
                    "passes={passes}: within-cap select {v:?} must unwrap across PHIs"
                );
            }
            for v in probes.overflow_kept {
                assert!(
                    live_selects.contains(&v),
                    "passes={passes}: overflow select {v:?} past MAX_SET=8 must stay guarded"
                );
            }
            for v in probes.required_kept {
                assert!(
                    live_selects.contains(&v),
                    "passes={passes}: semantically required select {v:?} must never be removed"
                );
            }
            let V::Inst(phi1_id) = probes.phi1 else {
                panic!("phi1 must be inst");
            };
            let Op::Phi(ref phi1_inc) = m_opt.insts[phi1_id as usize].op else {
                panic!("phi1 must remain a phi");
            };
            assert!(
                phi1_inc.iter().any(|&(v, _)| v == probes.over_t8_else),
                "passes={passes}: phi1 else-edge must unwrap within-cap guards and stop at overflow select"
            );

            let base_env = |br_mask: u32| -> HashMap<u32, u32> {
                let mut env = HashMap::new();
                for bit in 0..3u32 {
                    env.insert(1 + bit, (br_mask >> bit) & 1);
                }
                for i in 0..11u32 {
                    env.insert(10 + i, 1);
                    env.insert(30 + i, 0);
                }
                env.insert(50, 1);
                env.insert(51, 1);
                env.insert(52, 0);
                env.insert(53, 0);
                env.insert(54, 1);
                env.insert(55, 0);
                for slot in 60..=114u32 {
                    env.insert(slot, slot.wrapping_mul(0x9E37_79B9) ^ 0xA5A5_5A5A);
                }
                env
            };

            // Verify every required select is observable and preserved across flips.
            for (br_mask, slot, flipped, out_idx) in [
                (0b011u32, 50u32, 0u32, 0usize),
                (0b011, 52, 1, 0),
                (0b010, 54, 0, 0),
                (0b010, 55, 1, 0),
                (0b111, 15, 0, 1),
                (0b111, 35, 1, 1),
            ] {
                let env_base = base_env(br_mask);
                let mut env_flip = env_base.clone();
                env_flip.insert(slot, flipped);
                let ref_base = eval_module(&m_ref, &env_base);
                let ref_flip = eval_module(&m_ref, &env_flip);
                assert_ne!(
                    ref_base[out_idx], ref_flip[out_idx],
                    "slot {slot} must be semantically observable in output {out_idx}"
                );
                assert_eq!(eval_module(&m_opt, &env_base), ref_base);
                assert_eq!(eval_module(&m_opt, &env_flip), ref_flip);
            }

            // All 8 CFG branch paths and single-predicate perturbations across all 28 predicates.
            let all_pred_slots: Vec<u32> = (10..21).chain(30..41).chain(50..=55).collect();
            for br_mask in 0..8u32 {
                let env = base_env(br_mask);
                assert_eq!(eval_module(&m_opt, &env), eval_module(&m_ref, &env));
                for &slot in &all_pred_slots {
                    let mut tweaked = env.clone();
                    tweaked.insert(slot, tweaked[&slot] ^ 1);
                    assert_eq!(
                        eval_module(&m_opt, &tweaked),
                        eval_module(&m_ref, &tweaked),
                        "passes={passes}, br_mask={br_mask:#b}, flipped slot={slot}"
                    );
                }
            }

            // Pseudo-random truth assignments mixing true/false guards and branch paths.
            let mut rng = 0xD1B5_4A32_D192_ED03u64;
            for seed in 0..256u32 {
                let mut env = HashMap::new();
                for slot in (1..=3).chain(10..21).chain(30..41).chain(50..=55) {
                    rng ^= rng << 13;
                    rng ^= rng >> 7;
                    rng ^= rng << 17;
                    env.insert(slot, (rng & 1) as u32);
                }
                for slot in 60..=114u32 {
                    rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1);
                    env.insert(slot, (rng >> 32) as u32 ^ seed);
                }
                assert_eq!(
                    eval_module(&m_opt, &env),
                    eval_module(&m_ref, &env),
                    "passes={passes}: mismatch on random assignment {seed}"
                );
            }
        }
    }

    #[test]
    fn guarded_demand_same_block_header_cond_not_used_on_backedge() {
        for use_header_phi in [false, true] {
            let Kit { mut m, b, reads, writes } = kit();
            let i32t = m.int(32);
            let i1t = m.int(1);
            let (z, k1, k2, k3) = (m.i32(0), m.i32(1), m.i32(2), m.i32(3));
            let init_v = m.call(b, reads, vec![z, k1]);
            let a = m.call(b, reads, vec![z, k2]);
            let b_val = m.call(b, reads, vec![z, k3]);
            let init_c = m.cmp(b, pred::NE, init_v, z);

            let head = m.new_block();
            let latch = m.new_block();
            let exit = m.new_block();
            m.terminate(b, Term::Br(head));

            let p = m.phi(head, i32t);
            let step = m.call(head, reads, vec![k1, z]);
            let cmp_c = m.cmp(head, pred::NE, step, z);
            let (c, c_phi) = if use_header_phi {
                let cp = m.phi(head, i1t);
                (cp, Some(cp))
            } else {
                (cmp_c, None)
            };
            m.terminate(head, Term::CondBr(c, latch, exit));

            // Back-edge value guarded by `c` defined in `head` (same block as `p`!):
            // on the back edge `c` comes from the previous iteration relative to `p`'s entry.
            let v = m.select(latch, c, a, b_val);
            let next_c = m.cmp(latch, pred::NE, a, z);
            m.terminate(latch, Term::Br(head));
            m.set_phi(p, vec![(init_v, b), (v, latch)]);
            if let Some(cp) = c_phi {
                m.set_phi(cp, vec![(init_c, b), (next_c, latch)]);
            }

            let out = m.select(exit, c, p, k3);
            m.call(exit, writes, vec![out, z]);
            m.terminate(exit, Term::Ret);

            m.optimise(GUARDED | FOLD | DEAD);
            let Op::Phi(inc) = &m.insts[match p {
                V::Inst(id) => id as usize,
                _ => unreachable!(),
            }]
            .op
            else {
                panic!()
            };
            assert!(
                inc.iter().any(|&(val, from)| from == latch && val == v),
                "use_header_phi={use_header_phi}: same-block header condition must not unwrap back-edge select v"
            );
            assert!(select_operands(&m, v).is_some());
            m.write();
        }
    }

    #[test]
    fn guarded_demand_and_does_not_unwrap_into_poison_cone() {
        for use_shift in [false, true] {
            let Kit { mut m, b, reads, writes } = kit();
            let (i32t, f32t) = (m.int(32), m.float());
            let (z, k1, k2) = (m.i32(0), m.i32(1), m.i32(2));
            let r0 = m.call(b, reads, vec![z, k1]);
            let r1 = m.call(b, reads, vec![z, k2]);
            let g = m.cmp(b, pred::NE, r0, z);

            let rhs = if use_shift {
                let inner = m.select(b, g, r1, z);
                let shifted = m.bin(b, Bin::Shl, k1, inner);
                m.cmp(b, pred::NE, shifted, z)
            } else {
                let xf = m.cast(b, Cast::Bitcast, r1, f32t);
                let zf = m.f32(0.0f32.to_bits());
                let inner = m.select(b, g, xf, zf);
                let conv = m.cast(b, Cast::FpToSi, inner, i32t);
                m.cmp(b, pred::NE, conv, z)
            };
            let cond = m.bin(b, Bin::And, g, rhs);
            let (t_blk, f_blk) = (m.new_block(), m.new_block());
            m.terminate(b, Term::CondBr(cond, t_blk, f_blk));
            m.call(t_blk, writes, vec![k1, z]);
            m.terminate(t_blk, Term::Ret);
            m.call(f_blk, writes, vec![z, z]);
            m.terminate(f_blk, Term::Ret);

            m.optimise(GUARDED | FOLD | DEAD);
            let has_select = m.blocks[b]
                .body
                .iter()
                .any(|&i| matches!(m.insts[i as usize].op, Op::Select(..)));
            assert!(
                has_select,
                "use_shift={use_shift}: and(g, rhs) must keep inner select guarding poison-capable op"
            );
            m.write();
        }

        // Direct `and(g, select(g, icmp(fptosi(x), 0), fallback))`: must keep select
        // (uses a dynamic fallback arm so upstream `select(c, t, false) -> and(c, t)`
        // does not rewrite it before `guarded_demand` runs).
        let Kit { mut m, b, reads, writes } = kit();
        let (i32t, f32t) = (m.int(32), m.float());
        let (z, k1, k2, k3) = (m.i32(0), m.i32(1), m.i32(2), m.i32(3));
        let r0 = m.call(b, reads, vec![z, k1]);
        let r1 = m.call(b, reads, vec![z, k2]);
        let r2 = m.call(b, reads, vec![z, k3]);
        let g = m.cmp(b, pred::NE, r0, z);
        let xf = m.cast(b, Cast::Bitcast, r1, f32t);
        let conv = m.cast(b, Cast::FpToSi, xf, i32t);
        let cmp = m.cmp(b, pred::NE, conv, z);
        let fallback = m.cmp(b, pred::NE, r2, z);
        let inner = m.select(b, g, cmp, fallback);
        let cond = m.bin(b, Bin::And, g, inner);
        let (t_blk, f_blk) = (m.new_block(), m.new_block());
        m.terminate(b, Term::CondBr(cond, t_blk, f_blk));
        m.call(t_blk, writes, vec![k1, z]);
        m.terminate(t_blk, Term::Ret);
        m.call(f_blk, writes, vec![z, z]);
        m.terminate(f_blk, Term::Ret);

        m.optimise(GUARDED | FOLD | DEAD);
        assert!(
            m.blocks[b].body.iter().any(|&i| matches!(m.insts[i as usize].op, Op::Select(..))),
            "direct and(g, select(g, icmp(fptosi(x), 0), fallback)) must keep select"
        );
        m.write();
    }

    #[test]
    fn guarded_demand_xor_true_and_or_false_arms() {
        let Kit { mut m, b, reads, writes } = kit();
        let z = m.i32(0);
        let (k1, k2, k3, k4, k5) = (m.i32(1), m.i32(2), m.i32(3), m.i32(4), m.i32(5));
        let ra = m.call(b, reads, vec![z, k1]);
        let rb = m.call(b, reads, vec![z, k2]);
        let va = m.call(b, reads, vec![z, k3]);
        let vb = m.call(b, reads, vec![z, k4]);
        let old = m.call(b, reads, vec![z, k5]);
        let g = m.cmp(b, pred::NE, ra, z);
        let h = m.cmp(b, pred::NE, rb, z);

        // 1. `select(g, select(xor(g, true), a, b), old)` -> outer takes `g == true` => `xor(g, true) == false` => `b`.
        let bt = m.bool(true);
        let neg_g = m.bin(b, Bin::Xor, g, bt);
        let inner1 = m.select(b, neg_g, va, vb);
        let s1 = m.select(b, g, inner1, old);

        // 2. `select(or(g, h), old, select(g, va, vb))` -> false arm knows `g == false` & `h == false` => `vb`.
        let or_gh = m.bin(b, Bin::Or, g, h);
        let inner2 = m.select(b, g, va, vb);
        let s2 = m.select(b, or_gh, old, inner2);

        let sum = m.bin(b, Bin::Add, s1, s2);
        m.call(b, writes, vec![sum, z]);
        m.terminate(b, Term::Ret);

        m.optimise(GUARDED | FOLD | DEAD);
        assert_eq!(select_operands(&m, s1), Some((g, vb, old)));
        assert_eq!(select_operands(&m, s2), Some((or_gh, old, vb)));
        m.write();
    }

    #[test]
    fn speculatable_name_table() {
        let mut m = Module::default();
        let x = m.i32(42);
        for (name, opcode, want) in [
            ("unary.f32", Some(6u32), true),
            ("unary.f32", Some(29), true),
            ("unary.f32", Some(5), false),
            ("unary.f32", Some(31), false),
            ("unary.f32", Some(83), false),
            ("unary.f32", Some(84), false),
            ("unary.f32", Some(85), false),
            ("unary.f32", Some(86), false),
            ("binary.f32", Some(35), true),
            ("binary.f32", Some(36), true),
            ("binary.i32", Some(37), true),
            ("binary.i32", Some(38), true),
            ("binary.i32", Some(39), true),
            ("binary.i32", Some(40), true),
            ("binary.i32", Some(34), false),
            ("binary.i32", Some(41), false),
            ("binary.i32", Some(0), false),
            ("unaryBits.i32", Some(0), true),
            ("tertiary.i32", Some(0), true),
            ("dot4.f32", None, true),
            ("binaryWithTwoOuts.i32", None, false),
            ("createHandle", None, false),
            ("loadInput.f32", None, false),
            ("cbufferLoadLegacy.i32", None, false),
        ] {
            let args = match opcode {
                Some(op) => vec![m.i32(op), x],
                None => vec![x],
            };
            assert_eq!(
                m.is_speculatable_pure_call(name, &args),
                want,
                "{name} opcode={opcode:?}"
            );
        }
        // Non-constant or missing opcodes on `unary` and `binary` must be rejected.
        let b = m.new_block();
        let one = m.i32(1);
        let dyn_op = m.bin(b, Bin::Add, x, one);
        assert!(!m.is_speculatable_pure_call("unary.f32", &[dyn_op, x]));
        assert!(!m.is_speculatable_pure_call("unary.f32", &[]));
        assert!(!m.is_speculatable_pure_call("binary.i32", &[dyn_op, x, x]));
        assert!(!m.is_speculatable_pure_call("binary.i32", &[]));
    }

    #[test]
    fn guarded_demand_binary_opcode_whitelist_and_zero_divisor() {
        // (a) Non-whitelisted and non-constant `dx.op.binary.*` opcodes must NOT
        //     propagate left-hand `and` facts across them.
        for dynamic_opcode in [false, true] {
            let Kit { mut m, b, reads, writes } = kit();
            let i32t = m.int(32);
            let bin_fty = m.func_ty(i32t, vec![i32t, i32t, i32t]);
            m.ptr(bin_fty);
            let bin_i32 = m.function("dx.op.binary.i32", bin_fty, Some(Attr::ReadNone), false);
            let (z, k1, k2, k3) = (m.i32(0), m.i32(1), m.i32(2), m.i32(3));
            let r0 = m.call(b, reads, vec![z, k1]);
            let r1 = m.call(b, reads, vec![z, k2]);
            let r2 = m.call(b, reads, vec![z, k3]);
            let g = m.cmp(b, pred::NE, r0, z);
            let inner = m.select(b, g, r1, k1);
            let op_arg = if dynamic_opcode { r2 } else { m.i32(41) };
            let res = m.call(b, bin_i32, vec![op_arg, r2, inner]);
            let rhs = m.cmp(b, pred::NE, res, z);
            let cond = m.bin(b, Bin::And, g, rhs);
            let (t_blk, f_blk) = (m.new_block(), m.new_block());
            m.terminate(b, Term::CondBr(cond, t_blk, f_blk));
            m.call(t_blk, writes, vec![k1, z]);
            m.terminate(t_blk, Term::Ret);
            m.call(f_blk, writes, vec![z, z]);
            m.terminate(f_blk, Term::Ret);

            m.optimise(GUARDED | FOLD | DEAD);
            assert!(
                m.blocks[b]
                    .body
                    .iter()
                    .any(|&i| matches!(m.insts[i as usize].op, Op::Select(..))),
                "dynamic_opcode={dynamic_opcode}: non-whitelisted dx.op.binary must keep guarded select"
            );
            m.write();
        }

        // (b1) Whitelisted `dx.op.binary.*` (`IMin` = 38 and `FMax` = 35) remain
        //      speculatable and unwrap inner guarded selects under `and(g, rhs)`.
        {
            let Kit { mut m, b, reads, writes } = kit();
            let i32t = m.int(32);
            let bin_fty = m.func_ty(i32t, vec![i32t, i32t, i32t]);
            m.ptr(bin_fty);
            let bin_i32 = m.function("dx.op.binary.i32", bin_fty, Some(Attr::ReadNone), false);
            let (z, k1, k2, k3) = (m.i32(0), m.i32(1), m.i32(2), m.i32(3));
            let r0 = m.call(b, reads, vec![z, k1]);
            let r1 = m.call(b, reads, vec![z, k2]);
            let r2 = m.call(b, reads, vec![z, k3]);
            let g = m.cmp(b, pred::NE, r0, z);
            let inner = m.select(b, g, r1, k1);
            let imin = m.i32(38);
            let res = m.call(b, bin_i32, vec![imin, r2, inner]);
            let rhs = m.cmp(b, pred::NE, res, z);
            let cond = m.bin(b, Bin::And, g, rhs);
            let (t_blk, f_blk) = (m.new_block(), m.new_block());
            m.terminate(b, Term::CondBr(cond, t_blk, f_blk));
            m.call(t_blk, writes, vec![k1, z]);
            m.terminate(t_blk, Term::Ret);
            m.call(f_blk, writes, vec![z, z]);
            m.terminate(f_blk, Term::Ret);

            m.optimise(GUARDED | FOLD | DEAD);
            assert!(
                !m.blocks[b]
                    .body
                    .iter()
                    .any(|&i| matches!(m.insts[i as usize].op, Op::Select(..))),
                "whitelisted dx.op.binary IMin (38) must unwrap guarded select under and"
            );
            let V::Inst(res_id) = res else { unreachable!() };
            assert!(matches!(
                &m.insts[res_id as usize].op,
                Op::Call(_, args) if args.as_slice() == [imin, r2, r1]
            ));
            m.write();
        }
        {
            let Kit { mut m, b, reads, writes } = kit();
            let (i32t, f32t) = (m.int(32), m.float());
            let bin_fty = m.func_ty(f32t, vec![i32t, f32t, f32t]);
            m.ptr(bin_fty);
            let bin_f32 = m.function("dx.op.binary.f32", bin_fty, Some(Attr::ReadNone), false);
            let (z, k1, k2, k3) = (m.i32(0), m.i32(1), m.i32(2), m.i32(3));
            let r0 = m.call(b, reads, vec![z, k1]);
            let r1 = m.call(b, reads, vec![z, k2]);
            let r2 = m.call(b, reads, vec![z, k3]);
            let r1_f = m.cast(b, Cast::Bitcast, r1, f32t);
            let r2_f = m.cast(b, Cast::Bitcast, r2, f32t);
            let zf = m.f32(0.0f32.to_bits());
            let one_f = m.f32(1.0f32.to_bits());
            let g = m.cmp(b, pred::NE, r0, z);
            let inner = m.select(b, g, r1_f, one_f);
            let fmax = m.i32(35);
            let res = m.call(b, bin_f32, vec![fmax, r2_f, inner]);
            let rhs = m.cmp(b, pred::ONE, res, zf);
            let cond = m.bin(b, Bin::And, g, rhs);
            let (t_blk, f_blk) = (m.new_block(), m.new_block());
            m.terminate(b, Term::CondBr(cond, t_blk, f_blk));
            m.call(t_blk, writes, vec![k1, z]);
            m.terminate(t_blk, Term::Ret);
            m.call(f_blk, writes, vec![z, z]);
            m.terminate(f_blk, Term::Ret);

            m.optimise(GUARDED | FOLD | DEAD);
            assert!(
                !m.blocks[b]
                    .body
                    .iter()
                    .any(|&i| matches!(m.insts[i as usize].op, Op::Select(..))),
                "whitelisted dx.op.binary FMax (35) must unwrap guarded select under and"
            );
            let V::Inst(res_id) = res else { unreachable!() };
            assert!(matches!(
                &m.insts[res_id as usize].op,
                Op::Call(_, args) if args.as_slice() == [fmax, r2_f, r1_f]
            ));
            m.write();
        }

        // (b2) Guarded integer div/rem with a potential zero divisor (`sdiv` / `urem`)
        //      under `and(denom != 0, icmp(op(num, select(denom != 0, denom, 1)), 0))`
        //      must NOT speculate/unwrap the divisor guard.
        for op in [Bin::SDiv, Bin::URem] {
            let Kit { mut m, b, reads, writes } = kit();
            let (z, k1, k2) = (m.i32(0), m.i32(1), m.i32(2));
            let denom = m.call(b, reads, vec![z, k1]);
            let num = m.call(b, reads, vec![z, k2]);
            let g = m.cmp(b, pred::NE, denom, z);
            let safe_denom = m.select(b, g, denom, k1);
            let q = m.bin(b, op, num, safe_denom);
            let rhs = m.cmp(b, pred::NE, q, z);
            let cond = m.bin(b, Bin::And, g, rhs);
            let (t_blk, f_blk) = (m.new_block(), m.new_block());
            m.terminate(b, Term::CondBr(cond, t_blk, f_blk));
            m.call(t_blk, writes, vec![k1, z]);
            m.terminate(t_blk, Term::Ret);
            m.call(f_blk, writes, vec![z, z]);
            m.terminate(f_blk, Term::Ret);

            m.optimise(GUARDED | FOLD | DEAD);
            assert!(
                select_operands(&m, safe_denom).is_some(),
                "{op:?}: and(denom != 0, rhs) must keep guarded non-zero divisor select"
            );
            m.write();
        }
    }

    #[test]
    fn guarded_demand_sdiv_urem_divisor_kept_and_fdiv_unwrapped() {
        let Kit { mut m, b, reads, writes } = kit();
        let (i32t, f32t) = (m.int(32), m.float());
        let (z, k1, k2, k3, k4) = (m.i32(0), m.i32(1), m.i32(2), m.i32(3), m.i32(4));
        let cond_v = m.call(b, reads, vec![z, k1]);
        let num = m.call(b, reads, vec![z, k2]);
        let denom = m.call(b, reads, vec![z, k3]);
        let old = m.call(b, reads, vec![z, k4]);
        let g = m.cmp(b, pred::NE, cond_v, z);

        // Integer SDiv and URem must keep their guarded nonzero divisor.
        let safe_sdiv = m.select(b, g, denom, k1);
        let q_s = m.bin(b, Bin::SDiv, num, safe_sdiv);
        let out_s = m.select(b, g, q_s, old);

        let safe_urem = m.select(b, g, denom, k2);
        let q_u = m.bin(b, Bin::URem, num, safe_urem);
        let out_u = m.select(b, g, q_u, old);

        // Float division (`Op::Bin(Bin::SDiv, ..)` on `TypeDef::Float`) never traps and unwraps.
        let num_f = m.cast(b, Cast::Bitcast, num, f32t);
        let denom_f = m.cast(b, Cast::Bitcast, denom, f32t);
        let one_f = m.f32(1.0f32.to_bits());
        let safe_fdiv = m.select(b, g, denom_f, one_f);
        let q_f = m.bin(b, Bin::SDiv, num_f, safe_fdiv);
        let q_fi = m.cast(b, Cast::Bitcast, q_f, i32t);
        let out_f = m.select(b, g, q_fi, old);

        let su = m.bin(b, Bin::Add, out_s, out_u);
        let sum = m.bin(b, Bin::Add, su, out_f);
        m.call(b, writes, vec![sum, z]);
        m.terminate(b, Term::Ret);

        m.optimise(GUARDED | FOLD | REUSE | DEAD);
        assert!(select_operands(&m, safe_sdiv).is_some(), "int SDiv divisor must stay guarded");
        assert!(select_operands(&m, safe_urem).is_some(), "int URem divisor must stay guarded");
        let V::Inst(q_f_id) = q_f else { unreachable!() };
        assert!(matches!(
            m.insts[q_f_id as usize].op,
            Op::Bin(Bin::SDiv, a, b) if a == num_f && b == denom_f
        ));
        m.write();
    }


    #[test]
    fn guarded_demand_dead_select_sharing_operand_with_live_arm() {
        // Regression from mihalij's review: outer `select(cond, mid, fallback)` makes
        // inner `mid = select(cond, op(v), v)` dead on the false arm while `v` is also
        // shared by the live fallback arm; backward demand must preserve the live arm.
        let Kit { mut m, b, reads, writes } = kit();
        let (z, k1, k2, k7) = (m.i32(0), m.i32(1), m.i32(2), m.i32(7));
        let r0 = m.call(b, reads, vec![z, k1]);
        let r1 = m.call(b, reads, vec![z, k2]);
        let cond = m.cmp(b, pred::NE, r0, z);
        let v = m.select(b, cond, r1, k7);
        let op_v = m.bin(b, Bin::Add, v, k1);
        let mid = m.select(b, cond, op_v, v);
        let fallback = m.bin(b, Bin::Add, v, k2);
        let outer = m.select(b, cond, mid, fallback);
        m.call(b, writes, vec![outer, z]);
        m.terminate(b, Term::Ret);

        m.optimise(LARPCITY_ALL);
        m.write();
        // When `cond == false`, `v == 7`, so `fallback == 9` (must NOT become `r1 + 2`).
        let stored = stores(&m, b);
        assert_eq!(stored.len(), 1);
        let (c, t, f) = select_operands(&m, stored[0][0]).expect("outer select kept");
        assert_eq!(c, cond);
        assert_eq!(m.int_k(f), Some((32, 9)), "false arm must stay 7 + 2 = 9, not r1 + 2");
        let V::Inst(tid) = t else { panic!("expected add(r1, 1) on true arm, got {t:?}") };
        assert!(
            matches!(m.insts[tid as usize].op, Op::Bin(Bin::Add, a, b) if (a == r1 && b == k1) || (a == k1 && b == r1)),
            "true arm must compute r1 + 1, got {:?}",
            m.insts[tid as usize].op
        );
    }
}
