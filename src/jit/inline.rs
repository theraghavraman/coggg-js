//! Small functions are done in place instead of being called.
//!
//! When a function is about to be compiled, [`Comp::spread`] writes down what
//! it does with the instructions of the small functions it calls in the
//! places of the calls: the *flat* list. A function that is called has its
//! registers right behind the arguments its caller has put there, so in the
//! flat list they are simply registers with higher numbers, and every value is
//! at the very place on the engine's stack where it would be after a real
//! call. All that is missing is the function's `Frame`. That is made up for
//! when someone needs it: when the interpreter has to go on in the middle of
//! such a function ([`Vm::left`]), and around instructions that the engine
//! does in a way that can call other functions or throw
//! ([`Comp::push_frames`]).
//!
//! Which function is called is a guess, like everything else: the code looks
//! whether it is this one, and leaves if not.

use super::*;
use crate::code::{Handler, R};

/// So many functions can be inside one another; the engine keeps room for as
/// many frames.
pub const DEEPEST: usize = 6;
/// The longest function that is put in place of a call,
const MOST_OPS: usize = 90;
/// and what all of them may add to one.
const MOST_MORE: usize = 1500;
/// The last register that may be used, with some behind it for the arguments
/// of getters.
const LAST: usize = 246;

/// The code of a function that machine code is about. What is made of a
/// function belongs to its code, so that isn't held by it: neither would ever
/// go.
#[derive(Debug)]
pub struct About {
    code: std::mem::ManuallyDrop<Rc<Code>>,
    held: bool,
}

impl From<Rc<Code>> for About {
    fn from(code: Rc<Code>) -> About {
        About {
            code: std::mem::ManuallyDrop::new(code),
            held: true,
        }
    }
}

impl std::ops::Deref for About {
    type Target = Rc<Code>;
    fn deref(&self) -> &Rc<Code> {
        &self.code
    }
}

impl About {
    /// The code, unless this is part of it and doesn't count.
    pub fn held(&self) -> Option<&Rc<Code>> {
        self.held.then_some(&*self.code)
    }
    /// From here on this is part of `owner`.
    pub fn belongs_to(&mut self, owner: &Rc<Code>) {
        if self.held && Rc::ptr_eq(&self.code, owner) {
            self.held = false;
            // SAFETY: gives back what `drop` would have. `owner` is another
            // one, and all of this goes before the code itself does.
            unsafe { Rc::decrement_strong_count(Rc::as_ptr(owner)) }
        }
    }
}

impl Drop for About {
    fn drop(&mut self) {
        if self.held {
            // SAFETY: only here, and nobody asks for it any more.
            unsafe { std::mem::ManuallyDrop::drop(&mut self.code) }
        }
    }
}

/// A function done in place, or (the first) the one that is compiled.
#[derive(Debug)]
pub struct Unit {
    pub code: About,
    /// The function it is called by, and where in its own instructions.
    pub parent: u16,
    pub call: u32,
    /// Where its registers begin, counted from those of the first.
    pub at: u32,
    pub env: u32,
    pub func: u32,
    pub target: Option<ObjId>,
    pub argc: u32,
    /// The caller's register for the result, as the caller counts.
    pub ret: R,
    /// How deep it is in others.
    pub depth: u8,
    /// Tells it from others in the same function.
    path: u32,
    pub made: Option<Made>,
    /// `Function.prototype.call` or `apply`, if it is called by way of that.
    pub by: Option<u32>,
    /// It passes its arguments on.
    pub pass: Option<Pass>,
}

/// How a function passes all its arguments on to another one, as in
/// `this.initialize.apply(this, arguments)`. The object `arguments` is only
/// made if the interpreter has to go on before that is done; until then the
/// arguments are where the other function expects its own.
#[derive(Clone, Copy, Debug)]
pub struct Pass {
    /// Where the object would be made, and in which register.
    pub made: u32,
    pub reg: R,
    pub mapped: bool,
    /// Where it would be copied to where `apply` expects it, and that place.
    pub moved: u32,
    pub to: R,
    /// The call of `apply`.
    pub call: u32,
}

impl Pass {
    fn find(code: &Code) -> Option<Pass> {
        let ops = &code.ops;
        let made = ops.iter().position(|op| matches!(op, Op::Args { .. }))?;
        let Op::Args { d: reg, mapped } = ops[made] else {
            return None;
        };
        let call = ops.iter().position(|op| matches!(op, Op::Call { .. }))?;
        let Op::Call { base, n: 2, .. } = ops[call] else {
            return None;
        };
        let to = base + 3;
        let moved = (made..call).find(|i| ops[*i] == Op::Move { d: to, s: reg })?;
        let mut fine = made < call && code.handlers.is_empty() && code.plain;
        fine &= reg as u32 > code.params && !matches!(ops[call], Op::Call { d, .. } if d == 0);
        for (i, op) in ops.iter().enumerate() {
            if i == made || i == moved || i == call {
                continue;
            }
            let e = flow::effect(*op);
            let before = matches!(
                op,
                Op::Get { .. }
                    | Op::Move { .. }
                    | Op::GetEnv { .. }
                    | Op::GetGlobal { .. }
                    | Op::Clear { .. }
                    | Op::Undef { .. }
            );
            let ret = matches!(op, Op::Ret { .. } | Op::RetUndef);
            fine &= e.sure && flow::target(*op).is_none();
            fine &= if i < call {
                before
            } else {
                ret || moved_op(*op)
            };
            fine &= !e.reads.has(reg) && !e.reads.has(to) && !e.writes.has(to);
            fine &= i > call || (0..=code.params as R).all(|p| !e.writes.has(p));
        }
        fine.then_some(Pass {
            made: made as u32,
            reg,
            mapped,
            moved: moved as u32,
            to,
            call: call as u32,
        })
    }
}

fn moved_op(op: Op) -> bool {
    moved(op, 0).is_some()
}

impl Unit {
    pub fn first(code: &Rc<Code>, env: u32) -> Unit {
        Unit {
            code: code.clone().into(),
            parent: 0,
            call: 0,
            at: 0,
            env,
            func: u32::MAX,
            target: None,
            argc: 0,
            ret: 0,
            depth: 0,
            path: 0,
            made: None,
            by: None,
            pass: None,
        }
    }
}

/// The instructions of a function and of those done in place.
#[derive(Default)]
pub struct Flat {
    pub ops: Vec<Op>,
    /// Which function each belongs to, and its place there.
    pub unit: Vec<u16>,
    pub pc: Vec<u32>,
    /// The function that begins with this call, 0 if it is a usual one.
    pub enters: Vec<u16>,
    /// How many registers from the function on such a call reads.
    pub reach: Vec<u8>,
    pub hints: Vec<u16>,
    pub handlers: Vec<Handler>,
    /// Where the instructions of the first function are now.
    pub place: Vec<u32>,
    /// The highest register that is used, plus one.
    pub registers: usize,
    /// The shapes seen by each function's caches before the last one.
    pub pics: Vec<HashMap<u32, Vec<Cache>>>,
}

impl Flat {
    /// Take away what was written last.
    fn cut(&mut self, n: usize, units: usize) {
        self.ops.truncate(n);
        self.unit.truncate(n);
        self.pc.truncate(n);
        self.enters.truncate(n);
        self.reach.truncate(n);
        self.hints.truncate(n);
        self.pics.truncate(units);
    }
    fn put(&mut self, op: Op, unit: usize, pc: usize, hint: u16) -> usize {
        self.ops.push(op);
        self.unit.push(unit as u16);
        self.pc.push(pc as u32);
        self.enters.push(0);
        self.reach.push(0);
        self.hints.push(hint);
        self.ops.len() - 1
    }
    /// A name for an instruction that stays the same when the function is
    /// compiled anew.
    pub fn mark(&self, units: &[Unit], t: usize) -> u32 {
        match self.unit[t] {
            0 => self.pc[t],
            u => units[u as usize].path.wrapping_mul(0x9E37_79B1) ^ self.pc[t] | 1 << 31,
        }
    }
}

/// The instruction with its registers `by` further on, if it is one that can
/// be done in place.
fn moved(op: Op, by: R) -> Option<Op> {
    use Op::*;
    Some(match op {
        Move { d, s } => Move {
            d: d + by,
            s: s + by,
        },
        K { d, k } => K { d: d + by, k },
        Int { d, v } => Int { d: d + by, v },
        Undef { d } => Undef { d: d + by },
        Null { d } => Null { d: d + by },
        Bool { d, v } => Bool { d: d + by, v },
        Empty { d } => Empty { d: d + by },
        Clear { a, b } => Clear {
            a: a + by,
            b: b + by,
        },
        GetEnv { d, depth, slot } => GetEnv {
            d: d + by,
            depth,
            slot,
        },
        SetEnv { s, depth, slot } => SetEnv {
            s: s + by,
            depth,
            slot,
        },
        GetEnvChecked { d, depth, slot } => GetEnvChecked {
            d: d + by,
            depth,
            slot,
        },
        Check { s, name } => Check { s: s + by, name },
        GetGlobal { d, ic } => GetGlobal { d: d + by, ic },
        SetGlobal { s, ic } => SetGlobal { s: s + by, ic },
        Get { d, o, ic } => Get {
            d: d + by,
            o: o + by,
            ic,
        },
        Set { o, s, ic } => Set {
            o: o + by,
            s: s + by,
            ic,
        },
        Length { d, o, ic } => Length {
            d: d + by,
            o: o + by,
            ic,
        },
        GetAt { d, o, k } => GetAt {
            d: d + by,
            o: o + by,
            k: k + by,
        },
        SetAt { o, k, s } => SetAt {
            o: o + by,
            k: k + by,
            s: s + by,
        },
        Delete { d, o, k } => Delete {
            d: d + by,
            o: o + by,
            k: k + by,
        },
        HasPrivate { d, o, k } => HasPrivate {
            d: d + by,
            o: o + by,
            k: k + by,
        },
        GetPrivate { d, o, k } => GetPrivate {
            d: d + by,
            o: o + by,
            k: k + by,
        },
        SetPrivate { o, k, s } => SetPrivate {
            o: o + by,
            k: k + by,
            s: s + by,
        },
        AddPrivateMethod { o, k, f, kind } => AddPrivateMethod {
            o: o + by,
            k: k + by,
            f: f + by,
            kind,
        },
        AddPrivate { o, k, s } => AddPrivate {
            o: o + by,
            k: k + by,
            s: s + by,
        },
        ToKey { d, s } => ToKey {
            d: d + by,
            s: s + by,
        },
        NeedObject { s } => NeedObject { s: s + by },
        NewObject { d, room } => NewObject { d: d + by, room },
        NewArray { d, room } => NewArray { d: d + by, room },
        Push { a, s } => Push {
            a: a + by,
            s: s + by,
        },
        PushHole { a } => PushHole { a: a + by },
        PushAll { a, s } => PushAll {
            a: a + by,
            s: s + by,
        },
        Define { o, s, ic } => Define {
            o: o + by,
            s: s + by,
            ic,
        },
        DefineAt { o, k, s } => DefineAt {
            o: o + by,
            k: k + by,
            s: s + by,
        },
        Spread { o, s } => Spread {
            o: o + by,
            s: s + by,
        },
        Closure { d, k } => Closure { d: d + by, k },
        ToText { d, s } => ToText {
            d: d + by,
            s: s + by,
        },
        Text { d, from, n } => Text {
            d: d + by,
            from: from + by,
            n,
        },
        Itself { d } => Itself { d: d + by },
        NewTarget { d } => NewTarget { d: d + by },
        Call { d, base, n } => Call {
            d: d + by,
            base: base + by,
            n,
        },
        New { d, base, n } => New {
            d: d + by,
            base: base + by,
            n,
        },
        NeedBase { s } => NeedBase { s: s + by },
        Add { d, a, b } => Add {
            d: d + by,
            a: a + by,
            b: b + by,
        },
        Sub { d, a, b } => Sub {
            d: d + by,
            a: a + by,
            b: b + by,
        },
        Mul { d, a, b } => Mul {
            d: d + by,
            a: a + by,
            b: b + by,
        },
        Div { d, a, b } => Div {
            d: d + by,
            a: a + by,
            b: b + by,
        },
        Mod { d, a, b } => Mod {
            d: d + by,
            a: a + by,
            b: b + by,
        },
        Exp { d, a, b } => Exp {
            d: d + by,
            a: a + by,
            b: b + by,
        },
        BitAnd { d, a, b } => BitAnd {
            d: d + by,
            a: a + by,
            b: b + by,
        },
        BitOr { d, a, b } => BitOr {
            d: d + by,
            a: a + by,
            b: b + by,
        },
        BitXor { d, a, b } => BitXor {
            d: d + by,
            a: a + by,
            b: b + by,
        },
        Shl { d, a, b } => Shl {
            d: d + by,
            a: a + by,
            b: b + by,
        },
        Shr { d, a, b } => Shr {
            d: d + by,
            a: a + by,
            b: b + by,
        },
        UShr { d, a, b } => UShr {
            d: d + by,
            a: a + by,
            b: b + by,
        },
        AddI { d, a, v } => AddI {
            d: d + by,
            a: a + by,
            v,
        },
        BitAndI { d, a, v } => BitAndI {
            d: d + by,
            a: a + by,
            v,
        },
        ShrI { d, a, v } => ShrI {
            d: d + by,
            a: a + by,
            v,
        },
        ShlI { d, a, v } => ShlI {
            d: d + by,
            a: a + by,
            v,
        },
        UShrI { d, a, v } => UShrI {
            d: d + by,
            a: a + by,
            v,
        },
        BitOrI { d, a, v } => BitOrI {
            d: d + by,
            a: a + by,
            v,
        },
        AddN { d, a, v } => AddN {
            d: d + by,
            a: a + by,
            v,
        },
        MulI { d, a, v } => MulI {
            d: d + by,
            a: a + by,
            v,
        },
        Lt { d, a, b } => Lt {
            d: d + by,
            a: a + by,
            b: b + by,
        },
        Le { d, a, b } => Le {
            d: d + by,
            a: a + by,
            b: b + by,
        },
        Gt { d, a, b } => Gt {
            d: d + by,
            a: a + by,
            b: b + by,
        },
        Ge { d, a, b } => Ge {
            d: d + by,
            a: a + by,
            b: b + by,
        },
        Eq { d, a, b } => Eq {
            d: d + by,
            a: a + by,
            b: b + by,
        },
        Ne { d, a, b } => Ne {
            d: d + by,
            a: a + by,
            b: b + by,
        },
        SEq { d, a, b } => SEq {
            d: d + by,
            a: a + by,
            b: b + by,
        },
        SNe { d, a, b } => SNe {
            d: d + by,
            a: a + by,
            b: b + by,
        },
        InstanceOf { d, a, b } => InstanceOf {
            d: d + by,
            a: a + by,
            b: b + by,
        },
        In { d, a, b } => In {
            d: d + by,
            a: a + by,
            b: b + by,
        },
        Neg { d, s } => Neg {
            d: d + by,
            s: s + by,
        },
        ToNumber { d, s } => ToNumber {
            d: d + by,
            s: s + by,
        },
        ToNumeric { d, s } => ToNumeric {
            d: d + by,
            s: s + by,
        },
        BitNot { d, s } => BitNot {
            d: d + by,
            s: s + by,
        },
        Not { d, s } => Not {
            d: d + by,
            s: s + by,
        },
        TypeOf { d, s } => TypeOf {
            d: d + by,
            s: s + by,
        },
        Inc { d, s } => Inc {
            d: d + by,
            s: s + by,
        },
        Dec { d, s } => Dec {
            d: d + by,
            s: s + by,
        },
        PostInc { d, s } => PostInc {
            d: d + by,
            s: s + by,
        },
        PostDec { d, s } => PostDec {
            d: d + by,
            s: s + by,
        },
        Jump { t } => Jump { t },
        JTrue { s, t } => JTrue { s: s + by, t },
        JFalse { s, t } => JFalse { s: s + by, t },
        JNullish { s, t } => JNullish { s: s + by, t },
        JNotNullish { s, t } => JNotNullish { s: s + by, t },
        JUndef { s, t } => JUndef { s: s + by, t },
        JNotUndef { s, t } => JNotUndef { s: s + by, t },
        JNull { s, t } => JNull { s: s + by, t },
        JNotNull { s, t } => JNotNull { s: s + by, t },
        JLt { a, b, t } => JLt {
            a: a + by,
            b: b + by,
            t,
        },
        JLe { a, b, t } => JLe {
            a: a + by,
            b: b + by,
            t,
        },
        JGt { a, b, t } => JGt {
            a: a + by,
            b: b + by,
            t,
        },
        JGe { a, b, t } => JGe {
            a: a + by,
            b: b + by,
            t,
        },
        JNotLt { a, b, t } => JNotLt {
            a: a + by,
            b: b + by,
            t,
        },
        JNotLe { a, b, t } => JNotLe {
            a: a + by,
            b: b + by,
            t,
        },
        JNotGt { a, b, t } => JNotGt {
            a: a + by,
            b: b + by,
            t,
        },
        JNotGe { a, b, t } => JNotGe {
            a: a + by,
            b: b + by,
            t,
        },
        JSEq { a, b, t } => JSEq {
            a: a + by,
            b: b + by,
            t,
        },
        JSNe { a, b, t } => JSNe {
            a: a + by,
            b: b + by,
            t,
        },
        JEq { a, b, t } => JEq {
            a: a + by,
            b: b + by,
            t,
        },
        JNe { a, b, t } => JNe {
            a: a + by,
            b: b + by,
            t,
        },
        JLtI { a, v, t } => JLtI { a: a + by, v, t },
        JNotLtI { a, v, t } => JNotLtI { a: a + by, v, t },
        JLeI { a, v, t } => JLeI { a: a + by, v, t },
        JNotLeI { a, v, t } => JNotLeI { a: a + by, v, t },
        JGtI { a, v, t } => JGtI { a: a + by, v, t },
        JNotGtI { a, v, t } => JNotGtI { a: a + by, v, t },
        JGeI { a, v, t } => JGeI { a: a + by, v, t },
        JNotGeI { a, v, t } => JNotGeI { a: a + by, v, t },
        JSEqI { a, v, t } => JSEqI { a: a + by, v, t },
        JSNeI { a, v, t } => JSNeI { a: a + by, v, t },
        JEqI { a, v, t } => JEqI { a: a + by, v, t },
        JNeI { a, v, t } => JNeI { a: a + by, v, t },
        CheckObject { s } => CheckObject { s: s + by },
        Throw { s } => Throw { s: s + by },
        _ => return None,
    })
}

impl Code {
    /// How it passes its arguments on, if it does.
    pub(crate) fn passes(&self) -> Option<Pass> {
        self.jit.pass.get().unwrap_or_else(|| {
            let p = match self.ops.len() {
                0..=MOST_OPS => Pass::find(self),
                _ => None,
            };
            self.jit.pass.set(Some(p));
            p
        })
    }

    /// Whether it can be done in place of a call.
    fn small(&self) -> bool {
        self.jit.small.get().unwrap_or_else(|| {
            let forward = |(pc, op): (usize, &Op)| {
                let back = flow::target(*op).is_some_and(|t| t <= pc);
                let ret = matches!(op, Op::Ret { .. } | Op::RetUndef);
                !back && (ret || moved(*op, 0).is_some())
            };
            let yes = self.plain
                && self.ops.len() <= MOST_OPS
                && self.handlers.is_empty()
                && self.ops.iter().enumerate().all(forward);
            self.jit.small.set(Some(yes));
            yes
        })
    }
}

impl comp::Comp<'_> {
    /// Write the flat list.
    pub(super) fn spread(&mut self) {
        self.fresh();
        self.walk(0);
        let n = self.flat.ops.len() as u32;
        let place = |at: u32| self.flat.place.get(at as usize).copied().unwrap_or(n);
        let handlers = self.code.handlers.iter().map(|h| Handler {
            from: place(h.from),
            to: place(h.to),
            target: place(h.target),
            ..*h
        });
        self.flat.handlers = handlers.collect();
        let behind = |u: &Unit| u.pass.map_or(0, |p| p.to as u32 + u.argc);
        let used = |u: &Unit| (u.at + u.code.registers.max(behind(u))) as usize;
        self.flat.registers = self.units.iter().map(used).max().unwrap_or(0);
    }

    /// Write down the instructions of a function that is done in place, or of
    /// the first. `false` if that didn't work out.
    fn walk(&mut self, u: usize) -> bool {
        let (code, by) = (Rc::clone(&self.units[u].code), self.units[u].at as R);
        let hints: Vec<u16> = match u {
            0 => self.learned.hints.clone(),
            _ => (code.jit.learned.borrow().as_ref()).map_or(Vec::new(), |l| l.hints.clone()),
        };
        self.flat.pics.push(match u {
            0 => self.learned.pics.clone(),
            _ => (code.jit.learned.borrow().as_ref()).map_or(HashMap::new(), |l| l.pics.clone()),
        });
        let begin = self.flat.ops.len();
        let mut place = Vec::with_capacity(code.ops.len());
        // What it gives goes to the caller's register.
        let (made, d) = match u {
            0 => (false, 0),
            _ => {
                let p = &self.units[self.units[u].parent as usize];
                let d = self.units[u].ret + p.at as R;
                (self.units[u].target.is_some(), d)
            }
        };
        let mut ends = Vec::new();
        let pass = self.units[u].pass;
        for (pc, op) in code.ops.iter().enumerate() {
            let hint = hints.get(pc).copied().unwrap_or(0);
            place.push(self.flat.ops.len() as u32);
            if pass.is_some_and(|p| p.made == pc as u32 || p.moved == pc as u32) {
                continue;
            }
            let op = if u == 0 {
                *op
            } else {
                match *op {
                    Op::Ret { .. } | Op::RetUndef if made => Op::Move { d, s: by },
                    Op::Ret { s } => Op::Move { d, s: s + by },
                    Op::RetUndef => Op::Undef { d },
                    op => moved(op, by).expect("a small function"),
                }
            };
            let at = self.flat.put(op, u, pc, hint);
            self.now = at;
            self.expected = self.foresee(op);
            let next = self.in_place(at, pc, u);
            if next.is_none() && pass.is_some_and(|p| p.call == pc as u32) {
                return false;
            }
            self.note_guess(op);
            if u > 0 && matches!(code.ops[pc], Op::Ret { .. } | Op::RetUndef) {
                if pc + 1 < code.ops.len() {
                    ends.push(self.flat.put(Op::Jump { t: 0 }, u, pc, 0));
                }
            } else if let Some(next) = next {
                let n = self.units.len();
                let before = (
                    self.flat.ops.len(),
                    self.guesses.clone(),
                    self.shapes.clone(),
                );
                self.begin_unit(at, next);
                if !self.walk(n) {
                    self.flat.cut(before.0, n);
                    (self.guesses, self.shapes) = (before.1, before.2);
                    self.flat.enters[at] = 0;
                    let mut all = std::mem::take(&mut self.units).into_vec();
                    all.truncate(n);
                    self.units = all.into_boxed_slice();
                    self.now = at;
                    self.note_guess(op);
                }
            }
        }
        // Now it is known where everything is.
        let n = self.flat.ops.len();
        for at in begin..n {
            if self.flat.unit[at] as usize != u || ends.contains(&at) {
                continue;
            }
            if let Some(t) = self.flat.ops[at].target() {
                *t = place.get(*t as usize).copied().unwrap_or(n as u32);
            }
        }
        for at in ends {
            self.flat.ops[at] = Op::Jump { t: n as u32 };
        }
        if u == 0 {
            self.flat.place = place;
        }
        true
    }

    /// What has to be done before the first instruction of a function that is
    /// done in place of the call at `at`.
    fn begin_unit(&mut self, at: usize, next: Unit) {
        let n = self.units.len();
        self.flat.enters[at] = n as u16;
        let (to, argc) = (next.at as R, next.argc as R);
        let base = match self.flat.ops[at] {
            Op::Call { base, .. } | Op::New { base, .. } => base,
            _ => unreachable!("a call"),
        };
        self.flat.reach[at] = to - base + 1 + argc;
        if let Some(m) = &next.made {
            self.shapes[to as usize] = m.shape;
        }
        if let Some(p) = &next.pass {
            for i in (0..argc).rev() {
                let (d, s) = (to + p.to + i, to + 1 + i);
                self.flat.put(Op::Move { d, s }, n, 0, 0);
                self.guesses[d as usize] = self.guesses[s as usize].clone();
                self.shapes[d as usize] = self.shapes[s as usize];
            }
        }
        for p in argc + 1..=next.code.params as R {
            self.flat.put(Op::Undef { d: to + p }, n, 0, 0);
            self.guesses[(to + p) as usize] = Value::Undefined;
        }
        let mut all = std::mem::take(&mut self.units).into_vec();
        all.push(next);
        self.units = all.into_boxed_slice();
    }

    /// The function to do in place of the call at `at`, if there is one.
    fn in_place(&self, at: usize, pc: usize, u: usize) -> Option<Unit> {
        let (d, b, n, new) = match self.flat.ops[at] {
            Op::Call { d, base, n } => (d, base, n, false),
            Op::New { d, base, n } => (d, base, n, true),
            _ => return None,
        };
        if self.flat.hints[at] & (LONG | GENERAL) != 0 || self.flat.ops.len() > self.most() {
            return None;
        }
        let Some(V::Obj(id)) = self.guess(b).map(|v| v.get()) else {
            return None;
        };
        let parent = &self.units[u];
        // By way of `call` or `apply`, everything is one further on.
        let known = self.vm.jit.known.get(&id.0);
        let (id, to, argc, by) = match known {
            Some(Known::Call) if n > 0 && !new => (self.guess(b + 1)?, b + 2, n - 1, true),
            Some(Known::Apply) if n == 2 && !new => {
                let p = parent.pass.filter(|p| p.call == pc as u32)?;
                debug_assert!(p.to + parent.at as R == b + 3);
                (self.guess(b + 1)?, b + 2, parent.argc as u8, true)
            }
            Some(_) => return None,
            None => (self.guess(b)?, b + 1, n, false),
        };
        let by = by.then_some(match (self.guess(b)?).get() {
            V::Obj(id) => id.0,
            _ => return None,
        });
        let V::Obj(id) = id.get() else {
            return None;
        };
        let to = to as usize;
        let x = self.vm.heap.objs.get(id.0 as usize)?;
        let Kind::Function(c) = &x.kind else {
            return None;
        };
        let (func, env, code) = (id.0, c.env.0, c.proto.code.get()?.clone());
        if code.realm != self.vm.realm || (!new && x.flags & flag::CLASS != 0) {
            return None;
        }
        let pass = match code.small() {
            true => None,
            false => Some(code.passes()?),
        };
        let behind = pass.map_or(0, |p| p.to as usize + argc as usize + 1);
        let fine = (parent.depth as usize) < DEEPEST
            && to + (code.registers as usize).max(behind) <= LAST
            && (pass.is_some() || !(code.extra && argc as u32 > code.params));
        if !fine {
            return None;
        }
        // Not itself, nor one that it is in.
        let mut up = u;
        loop {
            if Rc::ptr_eq(&self.units[up].code, &code) {
                return None;
            }
            if up == 0 {
                break;
            }
            up = self.units[up].parent as usize;
        }
        let made = match new {
            true => {
                let m = self.vm.heap.made(id)?;
                let odd = |op: &Op| matches!(op, Op::Ret { .. });
                if m.room > 255 || self.vm.is_derived(id) || code.ops.iter().any(odd) {
                    return None;
                }
                Some(m)
            }
            false => None,
        };
        // Old code gets an object as `this`.
        if code.old_this
            && !new
            && !matches!(
                (self.guess(to as R)).map(|v| v.get()),
                None | Some(V::Obj(_))
            )
        {
            return None;
        }
        Some(Unit {
            code: code.into(),
            parent: u as u16,
            call: pc as u32,
            at: to as u32,
            env,
            func,
            target: new.then_some(id),
            argc: argc as u32,
            ret: d - parent.at as R,
            depth: parent.depth + 1,
            path: (parent.path.wrapping_mul(0x0100_0193) ^ pc as u32).wrapping_add(1),
            made,
            by,
            pass,
        })
    }

    /// How long the list may get.
    fn most(&self) -> usize {
        self.code.ops.len() + MOST_MORE
    }

    /// The function an instruction belongs to.
    pub(super) fn unit_at(&self, pc: usize) -> &Unit {
        &self.units[self.flat.unit.get(pc).map_or(0, |u| *u as usize)]
    }
    /// The code of the function that is being looked at.
    pub(super) fn here(&self) -> &Code {
        &self.unit_at(self.now).code
    }
    /// What functions of the engine want to know to do an instruction: where
    /// it is in its function, and which that is.
    pub(super) fn unit_address(&self, pc: usize) -> u64 {
        match self.flat.unit[pc] {
            0 => 0,
            u => &self.units[u as usize] as *const Unit as u64,
        }
    }

    /// Whether the arguments of the function done in place here are behind its
    /// registers, where nothing else may be called that would use the place.
    pub(super) fn passing(&self, pc: usize) -> bool {
        let p = self.unit_at(pc).pass;
        p.is_some_and(|p| self.flat.pc[pc] <= p.call)
    }

    pub(super) fn effect(&self, pc: usize) -> flow::Effect {
        effect(&self.flat, pc)
    }
}

/// What an instruction of the flat list reads and writes.
pub fn effect(flat: &Flat, pc: usize) -> flow::Effect {
    let mut e = flow::effect(flat.ops[pc]);
    if flat.enters[pc] != 0 {
        // The arguments stay, and what it gives comes later.
        e.writes = Default::default();
        match flat.ops[pc] {
            Op::New { base, .. } => e.writes.add(base + 1),
            Op::Call { base, .. } => {
                let end = base as usize + flat.reach[pc] as usize;
                e.reads.range(base as usize, end);
            }
            _ => {}
        }
    }
    e
}
