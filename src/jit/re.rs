//! Machine code for regular expressions that are used often.
//!
//! It does what the matcher in `regexp.rs` does, with a list of its own for
//! what to go back to. Every entry of that list ends with the address of the
//! code that deals with it: to go back is to take the last word off and jump
//! there. That code takes the entry's other words: a place to go on from, or
//! an old value to put back.
//!
//! Places in the text are addresses. The list is looked at only where a loop
//! begins: what everything between two loops can put there is known, and
//! there is always room for that much.

#[cfg(target_arch = "aarch64")]
use super::a64::*;
use super::asm::*;
use super::mem;
#[cfg(target_arch = "x86_64")]
use super::x64::*;
use crate::regexp::{alike, Captures, One, Op, Program, Set, Stopped};
use std::cell::{Cell, RefCell};
use std::mem::offset_of;

// Where things are kept.
const CTX: G = VM;
const POS: G = REGS;
const TOP: G = FRAME;
const END: G = G_HOMES[0];
const BEGIN: G = G_HOMES[1];
/// Where groups begin and end, then the loops' registers.
const SLOTS: G = G_HOMES[2];
const LIMIT: G = G_HOMES[3];

/// How a call ends.
const NOTHING: usize = 0;
const FOUND: usize = 1;
/// The host has to be asked whether to go on.
const TICK: usize = 2;
/// The list needs more room.
const GROW: usize = 3;

/// What the code and the engine tell each other.
#[repr(C)]
struct Ctx {
    base: *mut u64,
    limit: *mut u64,
    top: *mut u64,
    slots: *mut u64,
    begin: *const u8,
    end: *const u8,
    pos: *const u8,
    /// Where the match begins.
    at: *const u8,
    /// Where to go on.
    resume: usize,
    fuel: i32,
}

macro_rules! place {
    ($f:ident) => {
        offset_of!(Ctx, $f) as i32
    };
}

/// Steps between two questions to the host.
const FUEL: i32 = 0x4000;
/// The most words in the list.
const MOST: usize = 40_000_000;
/// Longer expressions stay as they are.
const MOST_OPS: usize = 4000;
/// Sets of more pieces than this too, for text of 16 bits.
const MOST_RANGES: usize = 200;

#[cfg(target_arch = "x86_64")]
type Entry = unsafe extern "sysv64" fn(*mut Ctx, usize, usize, usize) -> usize;
#[cfg(target_arch = "aarch64")]
type Entry = unsafe extern "C" fn(*mut Ctx, usize, usize, usize) -> usize;

/// Machine code for one expression and one width of text.
pub struct Ready {
    piece: mem::Piece,
    body: usize,
    /// How many words the slots need, and how much room there must always be.
    slots: usize,
    slack: usize,
    /// Tables the code looks into: it has their addresses.
    #[allow(clippy::vec_box)]
    _tables: Vec<Box<[u8; 256]>>,
}

impl std::fmt::Debug for Ready {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("machine code")
    }
}

/// How an expression is doing with one width of text.
#[derive(Debug, Default)]
pub struct Native {
    used: Cell<u32>,
    ready: std::cell::OnceCell<Option<Ready>>,
}

/// So often an expression must be used, or on so much text, before it gets
/// machine code.
const COLD: u32 = if cfg!(feature = "eager") { 1 } else { 13 };

#[derive(Default)]
struct Room {
    pool: mem::Pool,
    stack: Vec<u64>,
    slots: Vec<u64>,
}

thread_local! {
    static ROOM: RefCell<Room> = RefCell::default();
}

impl Native {
    /// Search with machine code; `None` if there is none (yet).
    #[inline]
    pub fn search(
        &self,
        p: &Program,
        text: &[u8],
        wide: bool,
        from: usize,
        go_on: &mut dyn FnMut() -> bool,
    ) -> Option<Result<Option<Captures>, Stopped>> {
        if self.ready.get().is_none() {
            let more = (text.len().saturating_sub(from) / 512).min(1000) as u32;
            let n = self.used.get().saturating_add(1 + more);
            self.used.set(n);
            if n < COLD {
                return None;
            }
        }
        let ready = self.ready.get_or_init(|| make(p, wide)).as_ref()?;
        Some(ready.run(p, text, wide, from, go_on))
    }
}

impl Ready {
    fn run(
        &self,
        p: &Program,
        text: &[u8],
        wide: bool,
        from: usize,
        go_on: &mut dyn FnMut() -> bool,
    ) -> Result<Option<Captures>, Stopped> {
        // The host might come back here.
        let (mut stack, mut slots) = ROOM.with_borrow_mut(|r| {
            let (a, b) = (&mut r.stack, &mut r.slots);
            (std::mem::take(a), std::mem::take(b))
        });
        if stack.len() < self.slack + 1024 {
            stack.resize(self.slack + 4096, 0);
        }
        slots.clear();
        slots.resize(self.slots, 0);
        let size = 1 + wide as usize;
        let range = text.as_ptr_range();
        let mut ctx = Ctx {
            base: stack.as_mut_ptr(),
            limit: std::ptr::null_mut(),
            top: stack.as_mut_ptr(),
            slots: slots.as_mut_ptr(),
            begin: range.start,
            end: range.end,
            pos: text[(from * size).min(text.len())..].as_ptr(),
            at: range.start,
            resume: 0,
            fuel: FUEL,
        };
        ctx.limit = ctx.base.wrapping_add(stack.len() - self.slack);
        // SAFETY: that is where a function of this kind begins.
        let entry: Entry = unsafe { std::mem::transmute(self.piece.at(0) as *const ()) };
        let body = self.piece.at(self.body);
        let how = loop {
            // SAFETY: `ctx` has the text, which stays while this runs, a list
            // with as much room as the code relies on, and all its slots.
            match unsafe { entry(&mut ctx, 0, 0, body) } {
                TICK => {
                    if !go_on() {
                        break Err(Stopped);
                    }
                    ctx.fuel = FUEL;
                }
                GROW => {
                    if stack.len() > MOST {
                        break Err(Stopped);
                    }
                    // SAFETY: both point into the list.
                    let used = unsafe { ctx.top.offset_from(ctx.base) } as usize;
                    stack.resize(stack.len() * 2, 0);
                    ctx.base = stack.as_mut_ptr();
                    ctx.top = ctx.base.wrapping_add(used);
                    ctx.limit = ctx.base.wrapping_add(stack.len() - self.slack);
                }
                how => break Ok(how == FOUND),
            }
        };
        let place = |x: u64| (x as usize - range.start as usize) / size;
        let found = how.map(|found| {
            found.then(|| {
                slots[0] = ctx.at as u64;
                slots[1] = ctx.pos as u64;
                let pairs = slots[..p.groups * 2].chunks(2);
                let whole = |p: &[u64]| p[0] != 0 && p[1] != 0;
                let pairs = pairs.map(|p| whole(p).then(|| (place(p[0]), place(p[1]))));
                pairs.collect()
            })
        });
        if stack.len() > 1 << 20 {
            stack = Vec::new();
        }
        ROOM.with_borrow_mut(|r| (r.stack, r.slots) = (stack, slots));
        found
    }
}

/// Which expressions are used often enough is known; make the code.
fn make(p: &Program, wide: bool) -> Option<Ready> {
    if !Asm::supported() || p.ops.len() > MOST_OPS || (wide && p.flags.full()) {
        return None;
    }
    let mut c = Comp::new(p, wide);
    c.all()?;
    if !c.a.finish() {
        return None;
    }
    let body = c.a.place(c.body);
    let piece = ROOM.with_borrow_mut(|r| r.pool.add(&c.a.buf))?;
    Some(Ready {
        piece,
        body,
        slots: c.slots,
        slack: c.slack + 64,
        _tables: c.tables,
    })
}

/// A part of the code that is only reached by way of the list.
enum Stub {
    /// Go on at an instruction, from an old place.
    Go(usize),
    /// A lazy loop has one more round.
    More { pc: usize, r: usize },
    /// The run at this instruction gives one back,
    Shrink(usize),
    /// or takes one more.
    Extend(usize),
    /// A look had no success.
    Failed(Look),
    /// Put back what a look may have changed.
    Undo(Vec<usize>),
    /// Leave, and come back to the label.
    Pause(usize, Label),
}

#[derive(Clone)]
struct Look {
    negative: bool,
    end: usize,
    /// Two slots of its own: how long the list was, and the place.
    own: usize,
    changes: usize,
}

struct Comp<'a> {
    a: Asm,
    p: &'a Program,
    wide: bool,
    /// How many bytes a character has.
    size: i32,
    labels: Vec<Label>,
    /// After the run at an instruction.
    after: Vec<Label>,
    /// Instructions something jumps to.
    leader: Vec<bool>,
    body: Label,
    out: Label,
    /// Take the last entry off the list.
    fail: Label,
    /// Puts back a slot, for each that has been changed.
    undo: Vec<Option<Label>>,
    stubs: Vec<(Label, Stub)>,
    looks: Vec<Look>,
    slots: usize,
    slack: usize,
    /// So many bytes beyond POS is where we are,
    delta: i32,
    /// and so many are there for certain.
    sure: i32,
    /// Loops that need to count, and to know where a round began.
    counted: Vec<bool>,
    placed: Vec<bool>,
    #[allow(clippy::vec_box)]
    tables: Vec<Box<[u8; 256]>>,
    word: Option<u64>,
}

const LINE_ENDS: &[(u32, u32)] = &[(10, 10), (13, 13), (0x2028, 0x2029)];

impl<'a> Comp<'a> {
    fn new(p: &'a Program, wide: bool) -> Self {
        let mut a = Asm::default();
        let n = p.ops.len();
        let labels = (0..=n).map(|_| a.label()).collect();
        let after = (0..=n).map(|_| a.label()).collect();
        let (body, out, fail) = (a.label(), a.label(), a.label());
        let mut leader = vec![false; n + 1];
        for op in &p.ops {
            match op {
                Op::Split(a, b) => (leader[*a], leader[*b]) = (true, true),
                Op::Jump(t) => leader[*t] = true,
                Op::Loop(.., out) => leader[*out] = true,
                Op::Again(.., head) => (leader[*head], leader[head + 1]) = (true, true),
                Op::Look { end, .. } => leader[*end] = true,
                _ => {}
            }
        }
        let slots = p.groups * 2 + p.regs;
        Comp {
            a,
            p,
            wide,
            size: 1 + wide as i32,
            labels,
            after,
            leader,
            body,
            out,
            fail,
            undo: vec![None; slots],
            stubs: Vec::new(),
            looks: Vec::new(),
            slots,
            slack: 0,
            delta: 0,
            sure: 0,
            counted: vec![true; p.regs + 1],
            placed: vec![true; p.regs + 1],
            tables: Vec::new(),
            word: None,
        }
    }

    fn reg(&self, r: usize) -> usize {
        self.p.groups * 2 + r
    }

    /// All of it.
    fn all(&mut self) -> Option<()> {
        self.survey();
        self.out = self.a.gate();
        self.a.bind(self.body);
        self.a.load(Width::W64, LIMIT, CTX, place!(limit));
        self.a.load(Width::W64, SLOTS, CTX, place!(slots));
        self.a.load(Width::W64, BEGIN, CTX, place!(begin));
        self.a.load(Width::W64, END, CTX, place!(end));
        self.a.load(Width::W64, POS, CTX, place!(pos));
        self.a.load(Width::W64, TOP, CTX, place!(top));
        self.a.load(Width::W64, S0, CTX, place!(resume));
        let start = self.a.label();
        self.a.cmp64_zero(S0);
        self.a.jump_if(Cond::Eq, start);
        self.a.jump_to(S0);
        // Look for a place where a match may begin.
        self.a.bind(start);
        let (none, next) = (self.a.label(), self.a.label());
        let once = self.p.flags.sticky || (self.p.anchored && !self.p.flags.multiline);
        if let (Some(first), false) = (&self.p.first, self.p.flags.sticky) {
            let (skip, over, here) = (self.a.label(), self.a.label(), self.a.label());
            self.a.jump(skip);
            self.a.bind(over);
            self.a.add64_imm(POS, POS, self.size);
            self.a.bind(skip);
            self.a.cmp64(POS, END);
            self.a.jump_if(Cond::AboveEq, none);
            self.read(0);
            self.set(first, over)?;
            self.a.jump(here);
            self.a.bind(here);
        }
        self.a.store(Width::W64, POS, CTX, place!(at));
        self.a.load(Width::W64, TOP, CTX, place!(base));
        self.push_address(next, 0);
        for pc in 0..self.p.ops.len() {
            if self.leader[pc] {
                self.flush();
                self.sure = 0;
            }
            self.a.bind(self.labels[pc]);
            self.op(pc)?;
        }
        self.a.bind(self.labels[self.p.ops.len()]);
        // Nothing left to go back to: try the next place.
        self.a.bind(next);
        self.a.load(Width::W64, POS, CTX, place!(at));
        if !once {
            self.tick();
            self.a.cmp64(POS, END);
            self.a.jump_if(Cond::AboveEq, none);
            self.a.add64_imm(POS, POS, self.size);
            self.a.jump(start);
        }
        self.a.bind(none);
        self.a.imm(S0, NOTHING as u64);
        self.a.jump(self.out);
        self.a.bind(self.fail);
        self.a.add64_imm(TOP, TOP, -8);
        self.a.load(Width::W64, S0, TOP, 0);
        self.a.jump_to(S0);
        while let Some((at, s)) = self.stubs.pop() {
            self.a.bind(at);
            self.stub(s)?;
        }
        for s in 0..self.undo.len() {
            if let Some(l) = self.undo[s] {
                self.a.bind(l);
                self.a.add64_imm(TOP, TOP, -8);
                self.a.load(Width::W64, S0, TOP, 0);
                self.a.store(Width::W64, S0, SLOTS, s as i32 * 8);
                self.a.jump(self.fail);
            }
        }
        // Runs that nothing comes back to.
        for l in std::mem::take(&mut self.after) {
            if !self.a.is_bound(l) {
                self.a.bind(l);
            }
        }
        Some(())
    }

    /// Which loops need what.
    fn survey(&mut self) {
        for (pc, op) in self.p.ops.iter().enumerate() {
            if let Op::Loop(r, min, max, _, out) = op {
                self.counted[*r] = *min > 0 || *max != u32::MAX;
                self.placed[*r] = !self.takes(pc + 1, out - 1, 0);
            }
        }
    }

    /// Whether every way from one instruction to another takes a character.
    fn takes(&self, mut pc: usize, end: usize, deep: u32) -> bool {
        while pc != end && deep < 8 {
            match &self.p.ops[pc] {
                Op::One(..) => return true,
                Op::Run { min, .. } if *min > 0 => return true,
                Op::Save(_)
                | Op::Clear(..)
                | Op::SetReg(_)
                | Op::Run { .. }
                | Op::LineStart(_)
                | Op::LineEnd(_)
                | Op::Word(..)
                | Op::BackRef(..) => pc += 1,
                Op::Jump(t) => pc = *t,
                Op::Split(a, b) => {
                    return self.takes(*a, end, deep + 1) && self.takes(*b, end, deep + 1)
                }
                Op::Loop(_, min, ..) if *min > 0 => pc += 1,
                Op::Loop(.., out) => pc = *out,
                _ => return false,
            }
        }
        false
    }

    // ---- the list ----

    /// Put a word on it, `n` words above the top.
    fn push(&mut self, g: G, n: i32) {
        self.a.store(Width::W64, g, TOP, n * 8);
    }
    /// The last word of an entry, `n` words above the top, and so the new top
    /// is behind it. Uses S0.
    fn push_address(&mut self, l: Label, n: i32) {
        self.a.address(S0, l);
        self.push(S0, n);
        self.a.add64_imm(TOP, TOP, (n + 1) * 8);
        self.slack += n as usize + 1;
    }
    fn stub_at(&mut self, s: Stub) -> Label {
        let l = self.a.label();
        self.stubs.push((l, s));
        l
    }

    /// Change a slot to `g`, which isn't S0 or S1.
    fn put(&mut self, slot: usize, g: G) {
        self.a.load(Width::W64, S1, SLOTS, slot as i32 * 8);
        self.push(S1, 0);
        let l = match self.undo[slot] {
            Some(l) => l,
            None => {
                let l = self.a.label();
                self.undo[slot] = Some(l);
                l
            }
        };
        self.push_address(l, 1);
        self.a.store(Width::W64, g, SLOTS, slot as i32 * 8);
    }

    /// Ask the host now and then. Only POS and TOP are kept.
    fn tick(&mut self) {
        let back = self.a.label();
        let at = self.stub_at(Stub::Pause(TICK, back));
        self.a.count32_down(CTX, place!(fuel));
        self.a.jump_if(Cond::Eq, at);
        self.a.bind(back);
    }

    /// So much text counts as more than one step. Uses S0 and S1; only POS
    /// and TOP are kept.
    fn charge(&mut self, from: G, to: G) {
        let back = self.a.label();
        let at = self.stub_at(Stub::Pause(TICK, back));
        self.a.mov(S1, to);
        self.a.sub64(S1, from);
        self.a.shr64(S1, 6);
        self.a.load(Width::W32, S0, CTX, place!(fuel));
        self.a.op32(Alu::Sub, S0, S0, S1);
        self.a.store(Width::W32, S0, CTX, place!(fuel));
        self.a.cmp32_imm(S0, 0);
        self.a.jump_if(Cond::Le, at);
        self.a.bind(back);
    }

    /// Now POS is where we are.
    fn flush(&mut self) {
        if self.delta != 0 {
            self.a.add64_imm(POS, POS, self.delta);
            self.sure -= self.delta;
            self.delta = 0;
        }
    }

    // ---- characters ----

    /// The character `off` bytes from POS.
    fn read(&mut self, off: i32) {
        self.read_at(S0, POS, off);
    }
    fn read_at(&mut self, d: G, b: G, off: i32) {
        let w = if self.wide { Width::U16 } else { Width::U8 };
        self.a.load(w, d, b, off);
    }

    fn last(&self) -> u32 {
        if self.wide {
            0xFFFF
        } else {
            0xFF
        }
    }

    /// On to `no` unless the character in S0 fits. Uses S1.
    fn test(&mut self, one: &One, no: Label) -> Option<()> {
        match one {
            One::Char(c) => self.within(&[(*c, *c)], no),
            One::Folded(x) => {
                let mut all: Vec<(u32, u32)> = alike(*x, self.p.flags.full())
                    .into_iter()
                    .filter(|c| *c <= self.last())
                    .map(|c| (c, c))
                    .collect();
                all.sort_unstable();
                if let [(a, _), (b, _)] = all[..] {
                    if a ^ b == 0x20 {
                        self.a.op32_imm(Alu::Or, S1, S0, 0x20);
                        self.a.cmp32_imm(S1, b as i32);
                        self.a.jump_if(Cond::Ne, no);
                        return Some(());
                    }
                }
                self.within(&all, no);
            }
            One::Set(s) => return self.set(s, no),
        }
        Some(())
    }

    /// All pieces of a set that text of this width can have.
    fn ranges(&self, s: &Set) -> Vec<(u32, u32)> {
        let mut out: Vec<(u32, u32)> = Vec::new();
        let mut add = |a: u32, b: u32| match out.last_mut() {
            Some(l) if l.1 + 1 >= a => l.1 = l.1.max(b),
            _ => out.push((a, b)),
        };
        for c in 0..256 {
            if s.has(c) {
                add(c, c);
            }
        }
        for (a, b) in s.high() {
            let (a, b) = ((*a).max(256), (*b).min(self.last()));
            if a <= b {
                add(a, b);
            }
        }
        out
    }

    fn set(&mut self, s: &Set, no: Label) -> Option<()> {
        let all = self.ranges(s);
        let mut gaps = 0;
        let mut at = 0;
        for (a, b) in &all {
            gaps += (*a > at) as usize;
            at = b + 1;
        }
        gaps += (at <= self.last()) as usize;
        if all.len() <= 3 || gaps <= 3 {
            self.within(&all, no);
            return Some(());
        }
        let high: Vec<_> = all.iter().filter(|r| r.1 > 255).copied().collect();
        if high.len() > MOST_RANGES {
            return None;
        }
        let yes = self.a.label();
        if self.wide {
            let low = self.a.label();
            self.a.cmp32_imm(S0, 256);
            self.a.jump_if(Cond::Below, low);
            if high.is_empty() {
                self.a.jump(no);
            } else {
                self.search(&high, yes, no);
            }
            self.a.bind(low);
        }
        let mut t = Box::new([0u8; 256]);
        (0..256).for_each(|c| t[c] = s.has(c as u32) as u8);
        self.look_up(S1, S0, t.as_ptr() as u64);
        self.tables.push(t);
        self.a.cmp32_imm(S1, 0);
        self.a.jump_if(Cond::Eq, no);
        self.a.bind(yes);
        Some(())
    }

    /// `d` = the byte of a table for the character in `c`.
    fn look_up(&mut self, d: G, c: G, table: u64) {
        self.a.imm(d, table);
        self.a.index(d, d, c, 0);
        self.a.load(Width::U8, d, d, 0);
    }

    /// On to `no` unless S0 is in one of a few ranges, all in order. Uses S1.
    fn within(&mut self, all: &[(u32, u32)], no: Label) {
        let last = self.last();
        let all: Vec<_> = all.iter().filter(|r| r.0 <= last).copied().collect();
        // Rather look for what isn't in them, if that is less.
        let mut gaps = Vec::new();
        let mut at = 0;
        for (a, b) in &all {
            if *a > at {
                gaps.push((at, a - 1));
            }
            at = b + 1;
        }
        if at <= last {
            gaps.push((at, last));
        }
        if gaps.is_empty() {
            return;
        }
        let Some((end, some)) = all.split_last() else {
            return self.a.jump(no);
        };
        let cost = |r: &[(u32, u32)]| r.iter().map(|r| 1 + (r.0 != r.1) as usize).sum::<usize>();
        if cost(&gaps) <= cost(&all) {
            for r in gaps {
                self.inside(r, no);
            }
            return;
        }
        let yes = self.a.label();
        for r in some {
            self.inside(*r, yes);
        }
        self.outside(*end, no);
        self.a.bind(yes);
    }
    /// On to `t` if S0 is in this range.
    fn inside(&mut self, (a, b): (u32, u32), t: Label) {
        if a == b {
            self.a.cmp32_imm(S0, a as i32);
            self.a.jump_if(Cond::Eq, t);
        } else if a == 0 {
            self.a.cmp32_imm(S0, b as i32 + 1);
            self.a.jump_if(Cond::Below, t);
        } else if b == self.last() {
            self.a.cmp32_imm(S0, a as i32);
            self.a.jump_if(Cond::AboveEq, t);
        } else {
            self.a.op32_imm(Alu::Sub, S1, S0, a as i32);
            self.a.cmp32_imm(S1, (b - a) as i32 + 1);
            self.a.jump_if(Cond::Below, t);
        }
    }
    /// The other way round.
    fn outside(&mut self, (a, b): (u32, u32), t: Label) {
        if a == b {
            self.a.cmp32_imm(S0, a as i32);
            self.a.jump_if(Cond::Ne, t);
        } else if a == 0 {
            self.a.cmp32_imm(S0, b as i32);
            self.a.jump_if(Cond::Above, t);
        } else if b == self.last() {
            self.a.cmp32_imm(S0, a as i32);
            self.a.jump_if(Cond::Below, t);
        } else {
            self.a.op32_imm(Alu::Sub, S1, S0, a as i32);
            self.a.cmp32_imm(S1, (b - a) as i32);
            self.a.jump_if(Cond::Above, t);
        }
    }
    /// Many ranges: halve them until one is left.
    fn search(&mut self, all: &[(u32, u32)], yes: Label, no: Label) {
        if let [r] = all {
            self.outside(*r, no);
            self.a.jump(yes);
            return;
        }
        let (left, right) = all.split_at(all.len() / 2);
        let l = self.a.label();
        self.a.cmp32_imm(S0, right[0].0 as i32);
        self.a.jump_if(Cond::Below, l);
        self.search(right, yes, no);
        self.a.bind(l);
        self.search(left, yes, no);
    }

    /// 1 in `d` if the character `off` bytes from POS is of a word, and that
    /// place isn't `edge`; else 0. Uses S0.
    fn is_word(&mut self, d: G, off: i32, edge: G) {
        let table = *self.word.get_or_insert_with(|| {
            let mut t = Box::new([0u8; 256]);
            (0..128u8).for_each(|c| t[c as usize] = (c.is_ascii_alphanumeric() || c == 95) as u8);
            let at = t.as_ptr() as u64;
            self.tables.push(t);
            at
        });
        let done = self.a.label();
        self.a.imm(d, 0);
        self.a.cmp64(POS, edge);
        self.a.jump_if(Cond::Eq, done);
        self.read(off);
        if self.wide {
            self.a.cmp32_imm(S0, 256);
            self.a.jump_if(Cond::AboveEq, done);
        }
        self.look_up(d, S0, table);
        self.a.bind(done);
    }

    // ---- what comes next ----

    /// Every character that can come after `pc`, if that is easy to say. When
    /// the match is over there, or the text, nothing has to come: no ranges.
    fn follow(&self, mut pc: usize, out: &mut Vec<(u32, u32)>, deep: u32) -> bool {
        if deep > 8 {
            return false;
        }
        loop {
            match &self.p.ops[pc] {
                Op::Save(_) | Op::Clear(..) | Op::SetReg(_) => pc += 1,
                Op::Jump(t) => pc = *t,
                Op::One(one, false) => return self.all_of(one, out),
                Op::Run {
                    one,
                    min,
                    back: false,
                    ..
                } => {
                    if !self.all_of(one, out) {
                        return false;
                    }
                    if *min > 0 {
                        return true;
                    }
                    pc += 1;
                }
                Op::Split(a, b) => {
                    return self.follow(*a, out, deep + 1) && self.follow(*b, out, deep + 1)
                }
                Op::Loop(_, _, _, _, end) => {
                    return self.follow(pc + 1, out, deep + 1) && self.follow(*end, out, deep + 1)
                }
                Op::Again(_, _, head) => return self.follow(*head, out, deep + 1),
                Op::LineEnd(false) | Op::Match => return true,
                _ => return false,
            }
        }
    }
    fn all_of(&self, one: &One, out: &mut Vec<(u32, u32)>) -> bool {
        match one {
            One::Char(c) => out.push((*c, *c)),
            One::Folded(x) => {
                out.extend(alike(*x, self.p.flags.full()).into_iter().map(|c| (c, c)))
            }
            One::Set(s) => out.extend(self.ranges(s)),
        }
        out.len() < 400
    }
    /// Whether giving back characters of a run can't help: none of them can
    /// come next.
    fn settled(&self, one: &One, next: usize) -> bool {
        let (mut mine, mut after) = (Vec::new(), Vec::new());
        self.all_of(one, &mut mine)
            && self.follow(next, &mut after, 0)
            && !mine
                .iter()
                .any(|a| after.iter().any(|b| a.0 <= b.1 && b.0 <= a.1))
    }
    /// The one character that must come next.
    fn exactly(&self, mut pc: usize) -> Option<u32> {
        while let Op::Save(_) = &self.p.ops[pc] {
            pc += 1;
        }
        match &self.p.ops[pc] {
            Op::One(One::Char(c), false) if *c <= self.last() => Some(*c),
            _ => None,
        }
    }
    /// Go to `t` if what comes at an instruction can't be here. Uses S0, S1.
    fn peek(&mut self, mut pc: usize, t: Label) -> Option<()> {
        while let Op::Save(_) = &self.p.ops[pc] {
            pc += 1;
        }
        let one = match &self.p.ops[pc] {
            Op::One(one, false) => one,
            Op::Run {
                one,
                min,
                back: false,
                ..
            } if *min > 0 => one,
            _ => return Some(()),
        };
        self.a.cmp64(POS, END);
        self.a.jump_if(Cond::AboveEq, t);
        self.read(0);
        self.test(one, t)
    }

    // ---- instructions ----

    fn op(&mut self, pc: usize) -> Option<()> {
        let p = self.p;
        let w = self.size;
        match &p.ops[pc] {
            Op::One(one, false) => self.one(pc, one)?,
            Op::One(one, true) => {
                self.flush();
                self.a.cmp64(POS, BEGIN);
                self.a.jump_if(Cond::Eq, self.fail);
                self.read(-w);
                self.test(one, self.fail)?;
                self.a.add64_imm(POS, POS, -w);
                self.sure = 0;
            }
            Op::Run {
                one,
                min,
                max,
                greedy,
                back: false,
            } => {
                self.flush();
                self.run(pc, one, *min, *max, *greedy)?;
                self.sure = 0;
                if !self.a.is_bound(self.after[pc]) {
                    self.a.bind(self.after[pc]);
                }
            }
            Op::Run { .. } => return None,
            Op::Save(s) => {
                let g = if self.delta == 0 {
                    POS
                } else {
                    self.a.add64_imm(S2, POS, self.delta);
                    S2
                };
                self.put(*s, g);
            }
            Op::Clear(a, b) => {
                self.flush();
                for s in a * 2..b * 2 {
                    let none = self.a.label();
                    self.a.load(Width::W64, S1, SLOTS, s as i32 * 8);
                    self.a.cmp64_zero(S1);
                    self.a.jump_if(Cond::Eq, none);
                    self.a.imm(S2, 0);
                    self.put(s, S2);
                    self.a.bind(none);
                }
            }
            Op::Split(a, b) => {
                self.flush();
                let other = self.labels[*b];
                self.peek(*a, other)?;
                let l = self.stub_at(Stub::Go(*b));
                self.push(POS, 0);
                self.push_address(l, 1);
                if *a != pc + 1 {
                    self.a.jump(self.labels[*a]);
                }
            }
            Op::Jump(t) => {
                self.flush();
                self.a.jump(self.labels[*t]);
            }
            Op::SetReg(r) => {
                if self.counted[*r] {
                    self.a.imm(S2, 0);
                    self.put(self.reg(*r), S2);
                }
            }
            Op::Loop(r, min, max, greedy, out) => self.round(pc, *r, *min, *max, *greedy, *out)?,
            Op::Again(r, min, head) => {
                self.flush();
                self.tick();
                let slot = self.reg(*r);
                if self.placed[*r] {
                    let on = self.a.label();
                    self.a.cmp64_mem(POS, SLOTS, slot as i32 * 8 + 8);
                    self.a.jump_if(Cond::Ne, on);
                    if *min > 0 {
                        self.a
                            .cmp_mem_imm(SLOTS, slot as i32 * 8, i32::try_from(*min).ok()?);
                        self.a.jump_if(Cond::Below, on);
                    }
                    self.a.jump(self.fail);
                    self.a.bind(on);
                }
                if self.counted[*r] {
                    self.a.load(Width::W64, S2, SLOTS, slot as i32 * 8);
                    self.a.add64_imm(S2, S2, 1);
                    self.put(slot, S2);
                }
                self.a.jump(self.labels[*head]);
            }
            Op::BackRef(groups, false, false) if groups.len() == 1 => {
                self.flush();
                self.back_reference(groups[0]);
                self.sure = 0;
            }
            Op::BackRef(..) => return None,
            Op::Look { negative, end } => {
                self.flush();
                self.look(pc, *negative, *end);
            }
            Op::LookEnd => {
                let l = self.looks.pop()?;
                self.delta = 0;
                self.sure = 0;
                self.settle(&l);
                if l.negative {
                    // What it changed is put back, and this way was wrong.
                    self.a.jump(self.fail);
                } else {
                    self.a.load(Width::W64, POS, SLOTS, l.own as i32 * 8 + 8);
                    self.a.jump(self.labels[l.end]);
                }
            }
            Op::LineStart(multi) => {
                self.flush();
                let yes = self.a.label();
                self.a.cmp64(POS, BEGIN);
                if *multi {
                    self.a.jump_if(Cond::Eq, yes);
                    self.read(-w);
                    self.within(LINE_ENDS, self.fail);
                } else {
                    self.a.jump_if(Cond::Ne, self.fail);
                }
                self.a.bind(yes);
            }
            Op::LineEnd(multi) => {
                self.flush();
                let yes = self.a.label();
                self.a.cmp64(POS, END);
                if *multi {
                    self.a.jump_if(Cond::Eq, yes);
                    self.read(0);
                    self.within(LINE_ENDS, self.fail);
                } else {
                    self.a.jump_if(Cond::Ne, self.fail);
                }
                self.a.bind(yes);
            }
            Op::Word(negative, folded) => {
                if *folded && self.wide {
                    return None;
                }
                self.flush();
                self.is_word(S2, -w, BEGIN);
                self.is_word(S3, 0, END);
                self.a.cmp32(S2, S3);
                let wrong = if *negative { Cond::Ne } else { Cond::Eq };
                self.a.jump_if(wrong, self.fail);
            }
            Op::Match => {
                self.flush();
                self.a.store(Width::W64, POS, CTX, place!(pos));
                self.a.imm(S0, FOUND as u64);
                self.a.jump(self.out);
            }
        }
        Some(())
    }

    /// One character, or as many as come one after the other.
    fn one(&mut self, pc: usize, one: &One) -> Option<()> {
        let w = self.size;
        let ops = &self.p.ops;
        if self.sure < self.delta + w {
            // Is there enough text for all of them?
            let mut n = 1;
            let mut at = pc + 1;
            while !self.leader[at] && n < 1000 {
                match &ops[at] {
                    Op::One(_, false) => n += 1,
                    Op::Save(_) => {}
                    _ => break,
                }
                at += 1;
            }
            self.sure = self.delta + n * w;
            self.a.add64_imm(S0, POS, self.sure);
            self.a.cmp64(S0, END);
            self.a.jump_if(Cond::Above, self.fail);
        }
        // Several fixed ones at a time: the last of them looks at all.
        if let One::Char(c) = one {
            if *c > self.last() {
                self.a.jump(self.fail);
            }
            let wide = 4 / w as usize;
            let mut run = Vec::new();
            // Those that are together with this one, going back to where the
            // run of fixed ones began.
            let mut from = pc;
            while from > 0
                && !self.leader[from]
                && matches!(ops[from - 1], Op::One(One::Char(_), false))
            {
                from -= 1;
            }
            for op in &ops[from..=pc] {
                if let Op::One(One::Char(c), false) = op {
                    run.push(*c);
                }
            }
            let place = run.len() % wide;
            let more = pc + 1 < ops.len()
                && !self.leader[pc + 1]
                && matches!(ops[pc + 1], Op::One(One::Char(_), false));
            if place == 0 {
                let four = &run[run.len() - wide..];
                let bits = 32 / wide as u32;
                let v = (four.iter().enumerate())
                    .fold(0u32, |v, (i, c)| v | (c & self.last()) << (i as u32 * bits));
                self.a.cmp_mem_imm(POS, self.delta + w - 4, v as i32);
                self.a.jump_if(Cond::Ne, self.fail);
            } else if !more {
                for (i, c) in run[run.len() - place..].iter().enumerate() {
                    let off = self.delta - (place - 1 - i) as i32 * w;
                    self.read(off);
                    self.a.cmp32_imm(S0, (c & self.last()) as i32);
                    self.a.jump_if(Cond::Ne, self.fail);
                }
            }
        } else {
            self.read(self.delta);
            self.test(one, self.fail)?;
        }
        self.delta += w;
        Some(())
    }

    /// `d` = `a` and `n` characters, but no more than the end. An endless run
    /// ends there.
    fn bound(&mut self, d: G, a: G, n: u32) {
        match n.checked_mul(self.size as u32).map(i32::try_from) {
            Some(Ok(n)) => {
                let fine = self.a.label();
                self.a.add64_imm(d, a, n);
                self.a.cmp64(d, END);
                self.a.jump_if(Cond::Below, fine);
                self.a.mov(d, END);
                self.a.bind(fine);
            }
            _ => self.a.mov(d, END),
        }
    }

    fn run(&mut self, pc: usize, one: &One, min: u32, max: u32, greedy: bool) -> Option<()> {
        let w = self.size;
        let least = i32::try_from(min.checked_mul(w as u32)?).ok()?;
        self.a.mov(S3, POS);
        if min == max || !greedy {
            // So many must be there in any case.
            if min > 0 {
                self.a.add64_imm(S4, POS, least);
                self.a.cmp64(S4, END);
                self.a.jump_if(Cond::Above, self.fail);
                let next = self.a.label();
                self.a.bind(next);
                self.read(0);
                self.test(one, self.fail)?;
                self.a.add64_imm(POS, POS, w);
                self.a.cmp64(POS, S4);
                self.a.jump_if(Cond::Below, next);
            }
            if min > 4096 {
                self.charge(S3, POS);
                // That may have been a while ago.
                self.a.add64_imm(S3, POS, -least);
            }
            if max > min {
                self.bound(S4, S3, max);
                let l = self.stub_at(Stub::Extend(pc));
                self.push(S4, 0);
                self.push(POS, 1);
                self.push_address(l, 2);
            }
            return Some(());
        }
        let (head, done) = (self.a.label(), self.a.label());
        let end = if max == u32::MAX {
            END
        } else {
            self.bound(S4, S3, max);
            S4
        };
        if self.is_any(one) {
            self.a.mov(POS, end);
        } else {
            self.a.bind(head);
            self.a.cmp64(POS, end);
            self.a.jump_if(Cond::AboveEq, done);
            self.read(0);
            self.test(one, done)?;
            self.a.add64_imm(POS, POS, w);
            self.a.jump(head);
        }
        self.a.bind(done);
        if min > 0 {
            self.a.add64_imm(S2, S3, least);
            self.a.cmp64(POS, S2);
            self.a.jump_if(Cond::Below, self.fail);
        } else {
            self.a.mov(S2, S3);
        }
        if !self.settled(one, pc + 1) {
            let none = self.a.label();
            self.a.cmp64(POS, S2);
            self.a.jump_if(Cond::Eq, none);
            let l = self.stub_at(Stub::Shrink(pc));
            self.push(S2, 0);
            self.push(POS, 1);
            self.push_address(l, 2);
            self.a.bind(none);
        }
        if max > 4096 {
            self.charge(S3, POS);
        }
        Some(())
    }

    fn is_any(&self, one: &One) -> bool {
        matches!(one, One::Set(s) if self.ranges(s) == [(0, self.last())])
    }

    /// The head of a loop.
    fn round(
        &mut self,
        pc: usize,
        r: usize,
        min: u32,
        max: u32,
        greedy: bool,
        out: usize,
    ) -> Option<()> {
        self.flush();
        // Room for all that can be put on the list until the next one.
        let back = self.a.label();
        let at = self.stub_at(Stub::Pause(GROW, back));
        self.a.cmp64(TOP, LIMIT);
        self.a.jump_if(Cond::Above, at);
        self.a.bind(back);
        let slot = self.reg(r);
        let body = self.labels[pc + 1];
        if min > 0 {
            let enough = self.a.label();
            let min = i32::try_from(min).ok()?;
            self.a.cmp_mem_imm(SLOTS, slot as i32 * 8, min);
            self.a.jump_if(Cond::AboveEq, enough);
            if self.placed[r] {
                self.put(slot + 1, POS);
            }
            self.a.jump(body);
            self.a.bind(enough);
        }
        if let (Ok(max), true) = (i32::try_from(max), max != u32::MAX) {
            self.a.cmp_mem_imm(SLOTS, slot as i32 * 8, max);
            self.a.jump_if(Cond::AboveEq, self.labels[out]);
        }
        if greedy {
            self.peek(pc + 1, self.labels[out])?;
            let l = self.stub_at(Stub::Go(out));
            self.push(POS, 0);
            self.push_address(l, 1);
            if self.placed[r] {
                self.put(slot + 1, POS);
            }
        } else {
            let l = self.stub_at(Stub::More { pc, r });
            self.push(POS, 0);
            self.push_address(l, 1);
            self.a.jump(self.labels[out]);
        }
        Some(())
    }

    /// What a group has, once more.
    fn back_reference(&mut self, g: usize) {
        let g = g as i32 * 16;
        let (done, next) = (self.a.label(), self.a.label());
        self.a.mov(S4, POS);
        self.a.load(Width::W64, S1, SLOTS, g);
        self.a.cmp64_zero(S1);
        self.a.jump_if(Cond::Eq, done);
        self.a.load(Width::W64, S2, SLOTS, g + 8);
        self.a.cmp64_zero(S2);
        self.a.jump_if(Cond::Eq, done);
        self.a.bind(next);
        self.a.cmp64(S1, S2);
        self.a.jump_if(Cond::AboveEq, done);
        self.a.cmp64(POS, END);
        self.a.jump_if(Cond::AboveEq, self.fail);
        self.read_at(S0, S1, 0);
        self.read_at(S3, POS, 0);
        self.a.cmp32(S0, S3);
        self.a.jump_if(Cond::Ne, self.fail);
        self.a.add64_imm(S1, S1, self.size);
        self.a.add64_imm(POS, POS, self.size);
        self.a.jump(next);
        self.a.bind(done);
        self.charge(S4, POS);
    }

    /// What is ahead or behind. What the body may change is remembered first:
    /// afterwards all else it put on the list is forgotten.
    fn look(&mut self, pc: usize, negative: bool, end: usize) {
        let mut all: Vec<usize> = Vec::new();
        for op in &self.p.ops[pc + 1..end] {
            match op {
                Op::Save(s) => all.push(*s),
                Op::Clear(a, b) => all.extend(a * 2..b * 2),
                Op::SetReg(r) => all.extend([self.reg(*r), self.reg(*r) + 1]),
                _ => {}
            }
        }
        all.sort_unstable();
        all.dedup();
        for (i, s) in all.iter().enumerate() {
            self.a.load(Width::W64, S0, SLOTS, *s as i32 * 8);
            self.push(S0, i as i32);
        }
        let own = self.slots;
        self.slots += 2;
        let look = Look {
            negative,
            end,
            own,
            changes: all.len(),
        };
        let n = all.len() as i32;
        let undo = self.stub_at(Stub::Undo(all));
        self.push_address(undo, n);
        self.a.mov(S2, TOP);
        self.a.load(Width::W64, S1, CTX, place!(base));
        self.a.sub64(S2, S1);
        self.a.store(Width::W64, S2, SLOTS, own as i32 * 8);
        self.a.store(Width::W64, POS, SLOTS, own as i32 * 8 + 8);
        let failed = self.stub_at(Stub::Failed(look.clone()));
        self.push_address(failed, 0);
        self.looks.push(look);
    }

    /// The list is as long again as when the look began.
    fn settle(&mut self, l: &Look) {
        self.a.load(Width::W64, TOP, CTX, place!(base));
        self.a.load(Width::W64, S1, SLOTS, l.own as i32 * 8);
        self.a.add64(TOP, S1);
    }

    fn stub(&mut self, s: Stub) -> Option<()> {
        let w = self.size;
        let p = self.p;
        match s {
            Stub::Go(t) => {
                self.a.add64_imm(TOP, TOP, -8);
                self.a.load(Width::W64, POS, TOP, 0);
                self.a.jump(self.labels[t]);
            }
            Stub::More { pc, r } => {
                self.a.add64_imm(TOP, TOP, -8);
                self.a.load(Width::W64, POS, TOP, 0);
                if self.placed[r] {
                    self.put(self.reg(r) + 1, POS);
                }
                self.a.jump(self.labels[pc + 1]);
            }
            Stub::Shrink(pc) => {
                self.tick();
                let next = self.exactly(pc + 1);
                let (head, last) = (self.a.label(), self.a.label());
                self.a.load(Width::W64, POS, TOP, -8);
                self.a.load(Width::W64, S2, TOP, -16);
                self.a.mov(S3, POS);
                self.a.bind(head);
                self.a.add64_imm(POS, POS, -w);
                self.a.cmp64(POS, S2);
                self.a.jump_if(Cond::Eq, last);
                if let Some(c) = next {
                    // All others would be in vain.
                    self.read(0);
                    self.a.cmp32_imm(S0, c as i32);
                    self.a.jump_if(Cond::Ne, head);
                }
                // The entry stays, with a new place.
                self.a.store(Width::W64, POS, TOP, -8);
                self.a.add64_imm(TOP, TOP, 8);
                if next.is_some() {
                    self.charge(POS, S3);
                }
                self.a.jump(self.after[pc]);
                self.a.bind(last);
                self.a.add64_imm(TOP, TOP, -16);
                if next.is_some() {
                    self.charge(POS, S3);
                }
                self.a.jump(self.after[pc]);
            }
            Stub::Extend(pc) => {
                let Op::Run { one, .. } = &p.ops[pc] else {
                    return None;
                };
                self.tick();
                let next = self.exactly(pc + 1);
                let (head, over) = (self.a.label(), self.a.label());
                self.a.load(Width::W64, POS, TOP, -8);
                self.a.load(Width::W64, S2, TOP, -16);
                self.a.mov(S3, POS);
                self.a.bind(head);
                self.a.cmp64(POS, S2);
                self.a.jump_if(Cond::AboveEq, over);
                self.read(0);
                self.test(one, over)?;
                self.a.add64_imm(POS, POS, w);
                if let Some(c) = next {
                    self.a.cmp64(POS, END);
                    self.a.jump_if(Cond::AboveEq, over);
                    self.read(0);
                    self.a.cmp32_imm(S0, c as i32);
                    self.a.jump_if(Cond::Ne, head);
                }
                self.a.store(Width::W64, POS, TOP, -8);
                self.a.add64_imm(TOP, TOP, 8);
                if next.is_some() {
                    self.charge(S3, POS);
                }
                self.a.jump(self.after[pc]);
                self.a.bind(over);
                self.a.add64_imm(TOP, TOP, -16);
                if next.is_some() {
                    self.charge(S3, POS);
                }
                self.a.jump(self.fail);
            }
            Stub::Failed(l) => {
                if !l.negative {
                    self.a.jump(self.fail);
                    return Some(());
                }
                self.settle(&l);
                self.a.add64_imm(TOP, TOP, -8 * (l.changes as i32 + 1));
                self.a.load(Width::W64, POS, SLOTS, l.own as i32 * 8 + 8);
                self.a.jump(self.labels[l.end]);
            }
            Stub::Undo(all) => {
                self.a.add64_imm(TOP, TOP, -8 * all.len() as i32);
                for (i, s) in all.iter().enumerate() {
                    self.a.load(Width::W64, S0, TOP, i as i32 * 8);
                    self.a.store(Width::W64, S0, SLOTS, *s as i32 * 8);
                }
                self.a.jump(self.fail);
            }
            Stub::Pause(how, back) => {
                self.a.store(Width::W64, POS, CTX, place!(pos));
                self.a.store(Width::W64, TOP, CTX, place!(top));
                self.a.address(S0, back);
                self.a.store(Width::W64, S0, CTX, place!(resume));
                self.a.imm(S0, how as u64);
                self.a.jump(self.out);
            }
        }
        Some(())
    }
}
