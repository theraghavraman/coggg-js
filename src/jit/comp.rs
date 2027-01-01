//! Makes machine code from a function's instructions.
//!
//! Every register of the interpreter keeps its place on the engine's stack.
//! On top of that, those that hold numbers in the busy parts of a function
//! get a *home* in the processor. The compiler goes through the function
//! keeping track, for each register, of what kind of value it has and where
//! that is ([`Rs`]). It does so again and again, until what it takes for true
//! at the head of each loop is so on every way there, and only then writes
//! code.
//!
//! It takes the usual case for granted: that what is added are numbers, that
//! an object has the shape it had before. Code looks whether that is so, and
//! if not it *leaves*: what is in homes is put in its place on the stack, and
//! the interpreter goes on at the same instruction. The engine remembers what
//! went wrong (`learn` in `mod.rs`), and the next version of the function is
//! made without that guess.

#[cfg(target_arch = "aarch64")]
use super::a64::*;
use super::asm::*;
use super::flow::{self, Set};
use super::inline::{Flat, Unit};
#[cfg(target_arch = "x86_64")]
use super::x64::*;
use super::*;
use crate::code::{Constant, ADD, R};
use crate::heap::P;
use crate::slots::INLINE;
use std::mem::offset_of;

/// What kind of value a register has.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ty {
    Any,
    Num,
    /// A number that is whole, fits 32 bits and isn't minus zero.
    Int,
    Bool,
    Obj,
    Undef,
    Null,
    Str,
}

impl Ty {
    fn numeric(self) -> bool {
        matches!(self, Ty::Num | Ty::Int)
    }
}

// A value is 8 bytes (see `value.rs`). Its high half says what it is for all
// but numbers, which are below `HI_OTHER`; those whose payload is a number of
// 32 bits have their high half exactly as here, and counted ones begin at
// `HI_STR`. So most checks are one comparison of 32 bits in memory at +4.

/// The size of a value.
const VS: i32 = 8;
const fn hi(t: u16) -> i32 {
    ((t as u32) << 16) as i32
}
const HI_OTHER: i32 = hi(tag::OTHER);
const HI_OBJ: i32 = hi(tag::OBJ);
const HI_SYM: i32 = hi(tag::SYM);
const HI_ENV: i32 = hi(tag::ENV);
const HI_STR: i32 = hi(tag::STR);
const HI_BIG: i32 = hi(tag::BIG);
const HI_ACCESSOR: i32 = hi(tag::ACCESSOR);
/// The low half of those with nothing to hold, whose high half is `HI_OTHER`.
const LO_UNDEFINED: i32 = bits::UNDEFINED as u32 as i32;
const LO_NULL: i32 = bits::NULL as u32 as i32;
const LO_FALSE: i32 = bits::FALSE as u32 as i32;
const LO_TRUE: i32 = bits::TRUE as u32 as i32;
const LO_EMPTY: i32 = bits::EMPTY as u32 as i32;

const NO_SHAPE: u32 = u32::MAX;
const NONE: u8 = u8::MAX;
/// The object's elements are where one expects them; and they can be changed.
const PLAIN: u8 = 1;
const OPEN: u8 = 2;
/// It may get more properties, and isn't a prototype.
const GROWS: u8 = 4;
/// It is an array.
const LIST: u8 = 8;
/// It was made since memory was collected last.
const YOUNG: u8 = 16;

/// What is known about a register.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Rs {
    ty: Ty,
    /// Its value is in its home for numbers with a point,
    hf: bool,
    /// in the one for whole numbers,
    hg: bool,
    /// and in its place on the stack.
    m: bool,
    /// What is on the stack, current or not, isn't counted (a string).
    clean: bool,
    /// The home for whole numbers has the address of the object.
    addr: bool,
    plain: u8,
    /// The object has room for at least so many properties.
    room: u8,
    shape: u32,
}

const ANY: Rs = Rs {
    ty: Ty::Any,
    hf: false,
    hg: false,
    m: true,
    clean: false,
    addr: false,
    plain: 0,
    room: 0,
    shape: NO_SHAPE,
};

impl Rs {
    /// Of a register nobody wants any more.
    fn idle(self) -> Rs {
        Rs {
            clean: self.clean,
            ..ANY
        }
    }
}

#[derive(Clone, PartialEq)]
struct State {
    regs: Vec<Rs>,
    /// No prototype has changed since the code was made.
    epoch: bool,
}

/// Pieces of code for unusual cases, put after everything else.
enum Stub {
    /// Let go of the counted value at an address, and come back.
    Drop {
        at: Label,
        back: Label,
        b: G,
        off: i32,
    },
    /// Count one more use of what `g` points to.
    Count {
        at: Label,
        back: Label,
        g: G,
    },
    Leave {
        at: Label,
        info: u32,
        dirty: Vec<Dirty>,
    },
    /// Have the engine do the instruction, as [`Comp::light`] does.
    Light {
        at: Label,
        back: Label,
        pc: usize,
        dirty: Vec<Dirty>,
        leave: Label,
    },
    Edge {
        at: Label,
        pc: usize,
        to: usize,
        st: Box<State>,
    },
    /// Look after memory and time.
    Pause {
        at: Label,
        back: Label,
        pc: usize,
        st: Box<State>,
    },
    ToInt {
        at: Label,
        back: Label,
        d: G,
        s: F,
    },
    /// Make room for one more property of the object at `g`.
    Grow {
        at: Label,
        back: Label,
        g: G,
    },
    /// Note that the old object or scope at `g` is changed.
    Note {
        at: Label,
        back: Label,
        g: G,
        aid: Aid,
    },
    /// Let go of what the function on top had besides the usual.
    More {
        at: Label,
        back: Label,
    },
    /// Leave if the number is minus zero.
    MinusZero {
        at: Label,
        back: Label,
        f: F,
        leave: Label,
    },
    /// Leave if either is less than 0.
    AnyMinus {
        at: Label,
        back: Label,
        a: G,
        b: G,
        leave: Label,
    },
}

/// A register whose value must be put back on the stack.
struct Dirty {
    r: R,
    /// In which home, and of which kind.
    fp: bool,
    home: u8,
    clean: bool,
}

/// Functions called from machine code that leave the homes alone.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Aid {
    Drop,
    Grow,
    More,
    NoteObject,
    NoteScope,
    Extra,
    Light,
    Truthy,
    Same,
    ToInt,
    Rest,
    Math(MathFn),
    Known(Known),
}

pub struct Comp<'a> {
    a: Asm,
    pub(super) vm: &'a Vm,
    pub(super) code: &'a Code,
    pub(super) learned: &'a Learned,
    /// Its instructions and those of small functions it calls, and which
    /// functions these are.
    pub(super) flat: Flat,
    pub units: Box<[Unit]>,
    /// What the registers hold right now, to guess from.
    peek: &'a [Value],
    version: usize,
    out: usize,
    st: State,
    /// What is so at the beginning of each stretch of code.
    ins: Vec<Option<State>>,
    /// What each way to a stretch brings along.
    ways: Vec<Vec<(usize, bool, State)>>,
    /// Going a second way from the same instruction.
    side: bool,
    /// Instructions something jumps to.
    leader: Vec<bool>,
    header: Vec<bool>,
    labels: Vec<Label>,
    /// How deep in loops each instruction is.
    depth: Vec<u8>,
    want: Vec<Set>,
    fh: Vec<u8>,
    gh: Vec<u8>,
    weight_f: Vec<u64>,
    weight_g: Vec<u64>,
    stubs: Vec<Stub>,
    pub exits: Vec<Exit>,
    aids: Vec<(Aid, Label)>,
    out_label: Label,
    /// Goes on with a function that was just called.
    go_label: Label,
    pub(super) now: usize,
    /// What this instruction probably gets.
    pub(super) expected: Option<Value>,
    /// Nothing gets past this instruction.
    dead: bool,
    dry: bool,
    pub loops: Vec<(u32, u32)>,
    roots: Vec<usize>,
    /// Values the registers might have, going by those the program has now.
    pub(super) guesses: Vec<Value>,
    /// The shapes of those that don't exist yet.
    pub(super) shapes: Vec<u32>,
    /// How many scopes were begun since the function did.
    scopes: Option<u16>,
    env: Option<u32>,
    /// The function that runs now, and what `new` was used with.
    func: Option<ObjId>,
    target: Option<ObjId>,
    /// Functions that are called directly, and their code.
    pins: Vec<u32>,
    codes: Vec<Rc<Code>>,
}

/// Too much to be worth it.
const MOST_OPS: usize = 20_000;
/// Longer functions may need jumps that reach further than 1 MB.
const MOST_NEAR: usize = 4_000;

fn slot(r: R) -> i32 {
    r as i32 * VS
}

impl<'a> Comp<'a> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        vm: &'a Vm,
        code: &'a Rc<Code>,
        learned: &'a Learned,
        peek: &'a [Value],
        env: Option<u32>,
        version: usize,
        out: usize,
    ) -> Option<Comp<'a>> {
        if code.ops.len() > MOST_OPS || code.registers > 250 {
            return None;
        }
        let first = Unit::first(code, env.unwrap_or(0));
        Some(Comp {
            a: Asm::default(),
            vm,
            code,
            learned,
            flat: Flat::default(),
            units: Box::new([first]),
            peek,
            version,
            out,
            st: State {
                regs: Vec::new(),
                epoch: false,
            },
            ins: Vec::new(),
            ways: Vec::new(),
            side: false,
            leader: Vec::new(),
            header: Vec::new(),
            labels: Vec::new(),
            depth: Vec::new(),
            want: Vec::new(),
            fh: Vec::new(),
            gh: Vec::new(),
            weight_f: Vec::new(),
            weight_g: Vec::new(),
            stubs: Vec::new(),
            exits: Vec::new(),
            aids: Vec::new(),
            out_label: Label(0),
            go_label: Label(0),
            now: 0,
            expected: None,
            dead: false,
            dry: true,
            loops: Vec::new(),
            roots: Vec::new(),
            guesses: Vec::new(),
            shapes: Vec::new(),
            scopes: None,
            env,
            func: None,
            target: None,
            pins: Vec::new(),
            codes: Vec::new(),
        })
    }

    /// Look over the instructions, once it is known which they are.
    fn prepare(&mut self) {
        let n = self.flat.ops.len();
        let mut leader = vec![false; n + 1];
        let mut header = vec![false; n + 1];
        let mut depth = vec![0u8; n + 1];
        let mut roots = vec![0];
        let place = &self.flat.place;
        roots.extend(self.learned.roots.iter().map(|r| place[*r] as usize));
        for r in &roots {
            leader[*r] = true;
        }
        for (pc, op) in self.flat.ops.iter().enumerate() {
            if let Some(t) = flow::target(*op) {
                leader[t] = true;
                leader[pc + 1] = true;
                if t <= pc {
                    header[t] = true;
                    for d in &mut depth[t..=pc] {
                        *d = d.saturating_add(1).min(6);
                    }
                }
            } else if flow::ends(*op) {
                leader[pc + 1] = true;
            }
        }
        // Some more for the arguments of getters and setters.
        let regs = self.flat.registers + 3;
        self.labels = (0..=n).map(|_| self.a.label()).collect();
        (self.out_label, self.go_label) = (self.a.label(), self.a.label());
        self.want = flow::wanted(&self.flat);
        self.st.regs = vec![ANY; regs];
        self.ins = vec![None; n + 1];
        self.ways = vec![Vec::new(); n + 1];
        (self.fh, self.gh) = (vec![NONE; regs], vec![NONE; regs]);
        (self.weight_f, self.weight_g) = (vec![0; regs], vec![0; regs]);
        (self.leader, self.header, self.depth, self.roots) = (leader, header, depth, roots);
    }

    /// Whose code it is, to guess from.
    pub fn runs(&mut self, func: u32, target: Option<ObjId>) {
        self.func = Some(ObjId(func)).filter(|f| (f.0 as usize) < self.vm.heap.objs.len());
        self.target = target;
    }

    /// Make the code. What comes back is where the function begins.
    pub fn run(mut self) -> Option<Done> {
        self.spread();
        if self.flat.ops.len() > MOST_OPS {
            return None;
        }
        self.a.far = self.flat.ops.len() > MOST_NEAR;
        self.prepare();
        // Once to see which registers need homes, once with them.
        self.settle();
        self.give_homes();
        self.settle();
        self.dry = false;
        self.forget();
        let n = self.flat.ops.len();
        #[cfg(feature = "stats")]
        if std::env::var_os("CJS_JIT").is_some_and(|v| v == "2") {
            self.show();
        }
        // The way in fills parameters that weren't given.
        let entry = self.a.label();
        self.a.bind(entry);
        self.enter();
        let mut at = 0;
        let mut starts = Vec::new();
        while at < n {
            let mut end = at + 1;
            while end < n && !self.leader[end] {
                end += 1;
            }
            if self.ins[at].is_some() {
                starts.push((at, end));
            }
            at = end;
        }
        self.fresh();
        for (i, (at, end)) in starts.iter().enumerate() {
            let next = starts.get(i + 1).map(|s| s.0);
            self.a.bind(self.labels[*at]);
            self.stretch(*at, *end, next);
        }
        self.stubs();
        // Ways into the middle, for a loop that runs already.
        let heads: Vec<usize> = (0..n)
            .filter(|t| self.ins[*t].is_some() && (self.header[*t] || self.roots.contains(t)))
            .collect();
        for t in heads {
            self.loops.push((self.flat.pc[t], self.a.buf.len() as u32));
            self.st = State {
                regs: vec![ANY; self.st.regs.len()],
                epoch: false,
            };
            self.now = t;
            self.convert(t, Why::Enter);
            self.a.jump(self.labels[t]);
            self.stubs();
        }
        self.write_aids();
        self.a.bind(self.go_label);
        self.a.load(Width::W64, S1, VM, jit_go());
        self.a.imm(S0, 1 << 30);
        self.a.jump_to(S1);
        self.a.bind(self.out_label);
        self.a.imm(S1, self.out as u64);
        self.a.jump_to(S1);
        if !self.a.finish() {
            return None;
        }
        Some(Done {
            entry: self.a.place(entry),
            code: self.a.buf,
            exits: self.exits,
            loops: self.loops,
            pins: self.pins,
            codes: self.codes,
            units: self.units,
        })
    }

    /// What was found out, for work on this compiler.
    #[cfg(feature = "stats")]
    fn show(&self) {
        for (pc, op) in self.flat.ops.iter().enumerate() {
            if let Some(s) = &self.ins[pc] {
                eprint!("  --{}", if self.header[pc] { " loop" } else { "" });
                for (r, x) in s.regs.iter().enumerate() {
                    if r < 256 && self.want[pc].has(r as R) {
                        let on = |b, c| if b { c } else { "" };
                        eprint!(
                            " {r}:{:?}{}{}{}{}",
                            x.ty,
                            on(x.hf, "f"),
                            on(x.hg, "g"),
                            on(x.m, "m"),
                            on(x.addr, "a")
                        );
                    }
                }
                eprintln!();
            }
            let (u, at) = (self.flat.unit[pc], self.flat.pc[pc]);
            eprintln!("{pc:4} [{u}:{at}] {op:?} {:x}", self.flat.hints[pc]);
        }
    }

    // ---- finding out ----

    /// Go through the function until nothing new comes out.
    fn settle(&mut self) {
        let n = self.flat.ops.len();
        self.ins = vec![None; n + 1];
        self.ways = vec![Vec::new(); n + 1];
        let first = State {
            regs: vec![ANY; self.st.regs.len()],
            epoch: false,
        };
        for r in self.roots.clone() {
            self.ways[r].push((usize::MAX, false, first.clone()));
        }
        for round in 0..24 {
            let mut changed = false;
            let mut at = 0;
            self.fresh();
            while at < n {
                let mut end = at + 1;
                while end < n && !self.leader[end] {
                    end += 1;
                }
                if !self.ways[at].is_empty() {
                    let mut new = self.arrive(at);
                    if let (true, Some(old)) = (round > 5, &self.ins[at]) {
                        new = self.meet(old, &new, at, false);
                    }
                    if self.ins[at].as_ref() != Some(&new) {
                        self.ins[at] = Some(new);
                        changed = true;
                        self.stretch(at, end, None);
                        self.forget();
                    }
                }
                at = end;
            }
            if !changed {
                break;
            }
        }
    }

    // ---- guessing ----

    /// Begin going through the function: what the registers have now.
    pub(super) fn fresh(&mut self) {
        self.guesses.clear();
        self.guesses.extend_from_slice(self.peek);
        self.guesses
            .resize(self.st.regs.len().max(260), Value::Undefined);
        self.shapes.clear();
        self.shapes.resize(self.guesses.len(), NO_SHAPE);
        self.scopes = Some(0);
    }

    /// A value that `r` might have.
    pub(super) fn guess(&self, r: R) -> Option<&Value> {
        self.guesses
            .get(r as usize)
            .filter(|v| !matches!(v.get(), V::Undefined | V::Empty))
    }

    fn guess_object(&self, r: R) -> Option<&Obj> {
        match (self.guess(r)?).get() {
            V::Obj(id) => self.vm.heap.objs.get(id.0 as usize),
            _ => None,
        }
    }

    /// The value that an instruction would get now.
    pub(super) fn foresee(&self, op: Op) -> Option<Value> {
        let heap = &self.vm.heap;
        let v = match op {
            Op::Move { s, .. } => self.guess(s)?,
            Op::Get { o, ic, .. } => {
                let x = match self.guess(o).map(|v| v.get()) {
                    Some(V::Str(_)) => heap.objs.get(heap.protos.0[P::String as usize].0 as usize),
                    _ => self.guess_object(o),
                };
                let shape = self.shapes[o as usize];
                if x.is_none() && shape != NO_SHAPE {
                    // An object that will be made by then.
                    let name = self.here().names[ic as usize];
                    let place = heap.place_in(shape, name).filter(|p| p.0 != OWN)?;
                    return Some(heap.objs[place.0 as usize].slots[place.1 as usize].clone());
                }
                let seen = self.seen(ic);
                let c = match x {
                    Some(x) => seen.iter().find(|c| c.shape == x.shape),
                    None => seen.iter().find(|c| c.holder != OWN),
                }?;
                let x = if c.holder == OWN {
                    x?
                } else {
                    heap.objs.get(c.holder as usize)?
                };
                x.slots.get(c.slot as usize)?
            }
            Op::GetGlobal { ic, .. } => {
                let c = self.here().caches[ic as usize].get();
                if c.holder == LEXICAL {
                    &self.vm.lexical.get(c.slot as usize)?.1
                } else {
                    let g = heap.obj(self.vm.global);
                    g.slots
                        .get(c.slot as usize)
                        .filter(|_| c.shape == g.shape)?
                }
            }
            Op::GetEnv { depth, slot, .. } | Op::GetEnvChecked { depth, slot, .. } => {
                // Only scopes that were there before the function began.
                let unit = self.unit_at(self.now);
                let (up, env) = match unit.depth {
                    0 => (depth.checked_sub(self.scopes?)?, self.env?),
                    _ => (depth, unit.env),
                };
                let mut e = heap.envs.get(env as usize)?;
                for _ in 0..up {
                    e = heap.envs.get(e.parent as usize)?;
                }
                e.vals.get(slot as usize)?
            }
            Op::GetPrivate { o, k, .. } => {
                let x = self.guess_object(o)?;
                let Some(V::Sym(s)) = self.guess(k).map(|v| v.get()) else {
                    return None;
                };
                x.slots
                    .get(heap.own_value_place(x.shape, Key::Sym(s))? as usize)?
            }
            Op::GetAt { o, k, .. } => {
                let x = self.guess_object(o)?;
                let i = match self.guess(k).map(|v| v.get()) {
                    Some(V::Num(i)) => i as usize,
                    _ => 0,
                };
                x.elems.get(i).or(x.elems.first())?
            }
            Op::Itself { .. } => match self.unit_at(self.now) {
                u if u.depth > 0 => &Value::Obj(ObjId(u.func)),
                _ => &Value::Obj(self.func?),
            },
            Op::NewTarget { .. } => match self.unit_at(self.now) {
                u if u.depth > 0 => &Value::Obj(u.target?),
                _ => &Value::Obj(self.target?),
            },
            Op::SuperClass { f, .. } => {
                let x = self.guess_object(f)?;
                &Value::Obj(heap.proto_of_shape(x.shape)?)
            }
            Op::GetFields { class, .. } => match &self.guess_object(class)?.kind {
                Kind::Function(c) => &Value::Obj(c.fields?),
                _ => return None,
            },
            _ => return None,
        };
        Some(v.clone())
    }

    pub(super) fn note_guess(&mut self, op: Op) {
        match op {
            Op::PushEnv { .. } => self.scopes = self.scopes.map(|n| n + 1),
            Op::PopEnv { n } => self.scopes = self.scopes.and_then(|x| x.checked_sub(n)),
            Op::RestoreEnv { .. } => self.scopes = None,
            _ => {}
        }
        let new = self.expected.take();
        let e = self.effect(self.now);
        let shape = match op {
            Op::Move { s, .. } => self.shapes[s as usize],
            _ => NO_SHAPE,
        };
        match op {
            // A property more changes the shape.
            Op::Set { o, .. } | Op::Define { o, .. } => self.shapes[o as usize] = NO_SHAPE,
            _ if !e.sure => self.shapes.fill(NO_SHAPE),
            _ => {}
        }
        if new.is_none() && !e.sure {
            return;
        }
        for r in e.writes.all() {
            self.guesses[r] = Value::Undefined;
            self.shapes[r] = shape;
        }
        if let (
            Some(v),
            Op::Move { d, .. }
            | Op::Get { d, .. }
            | Op::GetGlobal { d, .. }
            | Op::GetEnv { d, .. }
            | Op::GetEnvChecked { d, .. }
            | Op::GetAt { d, .. }
            | Op::Itself { d }
            | Op::NewTarget { d }
            | Op::SuperClass { d, .. }
            | Op::GetFields { d, .. },
        ) = (new, op)
        {
            self.guesses[d as usize] = v;
        }
    }

    /// Drop code that was only made to see what comes out.
    fn forget(&mut self) {
        // The first labels are the instructions', and the two after them.
        self.a.clear(self.labels.len() + 2);
        self.stubs.clear();
        self.exits.clear();
        self.aids.clear();
        self.pins.clear();
        self.codes.clear();
    }

    /// What is so at `t`, from all the ways there.
    fn arrive(&self, t: usize) -> State {
        let mut there: Option<State> = None;
        let mut back: Option<State> = None;
        for (from, _, s) in &self.ways[t] {
            let to = if *from != usize::MAX && *from >= t {
                &mut back
            } else {
                &mut there
            };
            *to = Some(match to {
                Some(x) => self.meet(x, s, t, false),
                None => s.clone(),
            });
        }
        let mut s = match (there, back) {
            (Some(a), Some(b)) => self.meet(&a, &b, t, true),
            (Some(a), None) => a,
            (None, Some(b)) => b,
            (None, None) => unreachable!(),
        };
        for (i, r) in s.regs.iter_mut().enumerate() {
            if i > 255 || !self.want[t].has(i as R) {
                *r = r.idle();
            } else if r.ty != Ty::Any && self.learned.odd_head(self.mark(t), i) {
                *r = ANY;
            } else if r.ty == Ty::Int && self.learned.wide_head(self.mark(t), i) {
                r.ty = Ty::Num;
                if r.hg && !r.hf && !r.m {
                    (r.hf, r.m) = (self.fh_of(i), !self.fh_of(i));
                }
                r.hg = false;
            }
        }
        s
    }

    /// What is so on both ways. With `head`, `b` is the way back to the head
    /// of a loop: what is a number there may well have been one before.
    fn meet(&self, a: &State, b: &State, t: usize, head: bool) -> State {
        let mut out = a.clone();
        // On the way into a loop this is easily found out.
        out.epoch = b.epoch && (a.epoch || head);
        for (i, (x, y)) in out.regs.iter_mut().zip(&b.regs).enumerate() {
            let (p, q) = (*x, *y);
            let ty = if p.ty == q.ty {
                p.ty
            } else if p.ty.numeric() && q.ty.numeric() {
                if head && q.ty == Ty::Int && !self.learned.wide_head(self.mark(t), i) {
                    Ty::Int
                } else {
                    Ty::Num
                }
            } else if head
                && p.ty == Ty::Any
                && q.ty.numeric()
                && !self.learned.odd_head(self.mark(t), i)
            {
                if self.learned.wide_head(self.mark(t), i) {
                    Ty::Num
                } else {
                    q.ty
                }
            } else if self.enters_as_object(&p, &q, t, i, head) {
                Ty::Obj
            } else {
                Ty::Any
            };
            // What is so after a round of the loop is looked for once, on the
            // way in, instead of in each round.
            let found = ty == Ty::Obj && head && !self.learned.odd_head(self.mark(t), i);
            let p = if found && p.ty == Ty::Any {
                Rs {
                    shape: q.shape,
                    plain: q.plain & (PLAIN | OPEN),
                    addr: q.addr,
                    ..p
                }
            } else {
                p
            };
            let mut r = Rs {
                ty,
                hf: p.hf && q.hf,
                hg: p.hg && q.hg && ty == Ty::Int,
                m: p.m && q.m,
                clean: p.clean && q.clean,
                addr: p.addr && q.addr && ty == Ty::Obj,
                plain: if ty == Ty::Obj { p.plain & q.plain } else { 0 },
                room: if ty == Ty::Obj { p.room.min(q.room) } else { 0 },
                shape: if ty == Ty::Obj && p.shape == q.shape {
                    p.shape
                } else {
                    NO_SHAPE
                },
            };
            // It must be somewhere: best where a loop wants it.
            match ty {
                Ty::Num if !(r.hf || r.m) || (head && self.fh_of(i) && !r.hf) => {
                    (r.hf, r.m) = if self.fh_of(i) {
                        (true, r.m)
                    } else {
                        (false, true)
                    }
                }
                Ty::Int if !(r.hf || r.hg || r.m) || (head && self.gh_of(i) && !r.hg) => {
                    if self.gh_of(i) {
                        r.hg = true;
                    } else if self.fh_of(i) {
                        r.hf = true;
                    } else {
                        r.m = true;
                    }
                }
                Ty::Num | Ty::Int => {}
                _ => (r.hf, r.hg, r.m) = (false, false, true),
            }
            *x = r;
        }
        out
    }

    /// Whether a register that has an object after a round of a loop may well
    /// have had one before.
    fn enters_as_object(&self, p: &Rs, q: &Rs, t: usize, r: usize, head: bool) -> bool {
        head && p.ty == Ty::Any
            && q.ty == Ty::Obj
            && r < 256
            && self.want[t].has(r as R)
            && !self.learned.odd_head(self.mark(t), r)
    }

    fn fh_of(&self, r: usize) -> bool {
        self.fh[r] != NONE
    }
    fn gh_of(&self, r: usize) -> bool {
        self.gh[r] != NONE
    }

    fn give_homes(&mut self) {
        let give = |weights: &[u64], homes: &[u8], to: &mut [u8]| {
            let mut all: Vec<usize> = (0..weights.len()).filter(|r| weights[*r] > 0).collect();
            all.sort_by_key(|r| std::cmp::Reverse(weights[*r]));
            for (r, h) in all.iter().zip(homes) {
                to[*r] = *h;
            }
        };
        give(&self.weight_f, F_HOMES, &mut self.fh);
        give(&self.weight_g, G_HOMES, &mut self.gh);
    }

    fn weigh(&mut self, r: R, fp: bool) {
        if self.dry {
            let w = 1u64 << (3 * self.depth[self.now]);
            let to = if fp {
                &mut self.weight_f
            } else {
                &mut self.weight_g
            };
            to[r as usize] += w;
        }
    }

    // ---- stretches and the ways between them ----

    /// Everything from `at` up to `end`, which no one jumps into. `next` is
    /// what comes right after it in the code.
    fn stretch(&mut self, at: usize, end: usize, next: Option<usize>) {
        self.st = self.ins[at].clone().expect("a way here");
        for pc in at..end {
            self.now = pc;
            let op = self.flat.ops[pc];
            self.expected = self.foresee(op);
            self.op(pc, op);
            self.note_guess(op);
            if let Op::Jump { t } = op {
                return self.go(t as usize, next);
            }
            if flow::ends(op) || std::mem::take(&mut self.dead) {
                return;
            }
            // Those that nobody wants any more needn't be looked after.
            let e = self.effect(pc);
            let gone = e.reads.or(&e.writes).without(&self.want[pc + 1]);
            let n = self.st.regs.len();
            for r in gone.all().take_while(|r| *r < n) {
                self.st.regs[r] = self.st.regs[r].idle();
            }
        }
        self.go(end, next);
    }

    /// Note that one gets from here to `t`, the way things are.
    fn way(&mut self, t: usize) {
        if self.dry {
            let s = self.st.clone();
            let from = self.now;
            let side = self.side;
            match (self.ways[t].iter_mut()).find(|w| w.0 == from && w.1 == side) {
                Some(w) => w.2 = s,
                None => self.ways[t].push((from, side, s)),
            }
        }
    }

    /// Go on at `t`, which is next if it is `next`.
    fn go(&mut self, t: usize, next: Option<usize>) {
        self.round(t);
        self.way(t);
        if self.dry {
            return;
        }
        if t <= self.now {
            self.pause(t);
        }
        self.convert(t, Why::Edge);
        if next != Some(t) {
            self.a.jump(self.labels[t]);
        }
    }

    /// Going back to the head of a loop, the engine may use the stack behind
    /// the function's registers, where those done in place had theirs.
    fn round(&mut self, t: usize) {
        if t <= self.now {
            let end = self.behind(t) as usize;
            self.st.regs[end..].fill(ANY);
            // Memory may be collected there.
            for s in &mut self.st.regs {
                s.plain &= !YOUNG;
            }
        }
    }

    /// Where to jump to in order to get to `t`.
    fn edge(&mut self, t: usize) -> Label {
        self.round(t);
        self.way(t);
        if self.dry {
            return self.a.label();
        }
        let same = t > self.now && {
            let to = self.ins[t].as_ref().expect("a way there");
            to.epoch <= self.st.epoch
                && (to.regs.iter().zip(&self.st.regs).enumerate())
                    .all(|(i, (to, from))| i > 255 || !self.want[t].has(i as R) || fits(from, to))
        };
        if same {
            return self.labels[t];
        }
        let at = self.a.label();
        self.stubs.push(Stub::Edge {
            at,
            pc: self.now,
            to: t,
            st: Box::new(self.st.clone()),
        });
        at
    }

    /// Bring everything to where it is expected at `t`.
    fn convert(&mut self, t: usize, why: Why) {
        let to = self.ins[t].clone().expect("a way there");
        for (r, want) in to.regs.iter().enumerate().take(256) {
            let (r, want) = (r as R, *want);
            if !self.want[t].has(r) {
                continue;
            }
            if fits(&self.st.regs[r as usize], &want) {
                continue;
            }
            let has = self.st.regs[r as usize];
            match want.ty {
                Ty::Num | Ty::Int => {
                    if !has.ty.numeric() {
                        let l = self.leave_at(t, why.at(self.mark(t), r));
                        self.guard(r, Ty::Num, l);
                    }
                    if want.ty == Ty::Int && self.st.regs[r as usize].ty != Ty::Int {
                        let l = self.leave_at(t, why.at(self.mark(t), r));
                        self.exact(r, l);
                    }
                    if want.hg && !self.st.regs[r as usize].hg {
                        self.int(r, S0);
                    }
                    if want.hf && !self.st.regs[r as usize].hf {
                        self.float(r, X0);
                    }
                    if want.m && !self.st.regs[r as usize].m {
                        self.spill(r);
                    }
                }
                _ => {
                    if !has.m {
                        self.spill(r);
                    }
                    if want.ty != Ty::Any && self.st.regs[r as usize].ty != want.ty {
                        let l = self.leave_at(t, why.at(self.mark(t), r));
                        self.guard(r, want.ty, l);
                    }
                    if want.shape != NO_SHAPE && self.st.regs[r as usize].shape != want.shape {
                        let l = self.leave_at(t, why.at(self.mark(t), r));
                        let g = self.object_of(r, S2);
                        self.a.cmp_mem_imm(g, OBJ_SHAPE, want.shape as i32);
                        self.a.jump_if(Cond::Ne, l);
                    }
                    if want.addr && !self.st.regs[r as usize].addr {
                        self.object_of(r, S2);
                    }
                    let plain = want.plain & !self.st.regs[r as usize].plain;
                    if plain != 0 {
                        let l = self.leave_at(t, why.at(self.mark(t), r));
                        let g = self.object_of(r, S2);
                        self.look_plain(g, want.plain & OPEN != 0, l);
                    }
                }
            }
            let has = self.st.regs[r as usize];
            if want.clean && !has.clean && has.m {
                // The value itself must be none that is counted.
                let l = self.leave_at(t, why.at(self.mark(t), r));
                self.a.cmp_mem_imm(REGS, slot(r) + 4, HI_STR);
                self.a.jump_if(Cond::AboveEq, l);
                self.st.regs[r as usize].clean = true;
            } else if want.clean && !has.clean {
                // Nothing may be left that looks as if it were counted.
                self.scrub(r);
                self.store_other(LO_UNDEFINED, REGS, slot(r));
            }
        }
        // Those nobody wants can still be expected to be clean.
        for r in 0..self.st.regs.len().min(256) {
            if self.want[t].has(r as R) {
                continue;
            }
            let (want, has) = (to.regs[r], self.st.regs[r]);
            if want.clean && !has.clean {
                self.scrub(r as R);
                self.store_other(LO_UNDEFINED, REGS, slot(r as R));
            }
        }
        if to.epoch && !self.st.epoch {
            let l = self.leave_at(t, What::Op);
            self.look_epoch(l);
        }
    }

    /// Count the round of a loop, and see now and then whether memory or time
    /// is used up.
    fn pause(&mut self, pc: usize) {
        // What nobody wants there is neither put away nor fetched again.
        for (i, s) in self.st.regs.iter_mut().enumerate() {
            if i > 255 || !self.want[pc].has(i as R) {
                *s = s.idle();
            }
        }
        let (at, back) = (self.a.label(), self.a.label());
        self.a.count32_down(VM, vm_fuel());
        self.a.jump_if(Cond::Eq, at);
        self.a.bind(back);
        self.stubs.push(Stub::Pause {
            at,
            back,
            pc,
            st: Box::new(self.st.clone()),
        });
    }

    // ---- leaving ----

    /// This was never done before, or what is known about it is out of date:
    /// leave, and find out.
    fn unknown(&mut self) {
        let l = self.leave(What::Shape);
        self.a.jump(l);
        self.dead = true;
    }

    fn leave(&mut self, what: What) -> Label {
        self.leave_at(self.now, what)
    }

    /// Where to jump to so that the interpreter goes on at `pc`.
    fn leave_at(&mut self, pc: usize, what: What) -> Label {
        let at = self.a.label();
        if self.dry {
            return at;
        }
        let wanted = |r: &usize| self.want[pc].has(*r as R);
        let all = (0..self.st.regs.len().min(256)).filter(wanted);
        let dirty = all.filter_map(|r| self.dirty(r as R)).collect();
        self.exits.push(Exit {
            pc: self.flat.pc[pc],
            unit: self.flat.unit[pc],
            what,
            had: self.flat.hints[pc],
            count: Default::default(),
        });
        self.stubs.push(Stub::Leave {
            at,
            info: self.exits.len() as u32 - 1,
            dirty,
        });
        at
    }

    /// What it takes to put a value back, if it is only in its home.
    fn dirty(&self, r: R) -> Option<Dirty> {
        let i = r as usize;
        let s = self.st.regs[i];
        (!s.m).then(|| Dirty {
            r,
            fp: s.hf,
            home: if s.hf { self.fh[i] } else { self.gh[i] },
            clean: s.clean,
        })
    }

    /// Put a value from its home back on the stack, whatever else is so.
    fn put_back(&mut self, d: &Dirty) {
        if !d.clean {
            self.drop_at(REGS, slot(d.r));
        }
        if d.fp {
            self.a.fstore(d.home, REGS, slot(d.r));
        } else {
            self.a.from_int(X1, d.home);
            self.a.fstore(X1, REGS, slot(d.r));
        }
    }

    fn spill(&mut self, r: R) {
        let Some(d) = self.dirty(r) else {
            return;
        };
        self.put_back(&d);
        let s = &mut self.st.regs[r as usize];
        (s.m, s.clean) = (true, true);
    }

    /// Everything still wanted goes to the stack.
    fn spill_all(&mut self, pc: usize) {
        for r in 0..self.st.regs.len().min(256) {
            if self.want[pc].has(r as R) {
                self.spill(r as R);
            }
        }
    }

    fn stubs(&mut self) {
        while !self.stubs.is_empty() {
            for s in std::mem::take(&mut self.stubs) {
                self.stub(s);
            }
        }
    }

    fn stub(&mut self, s: Stub) {
        match s {
            Stub::Drop { at, back, b, off } => {
                self.a.bind(at);
                self.a.add64_imm(S3, b, off);
                self.aid(Aid::Drop);
                self.a.jump(back);
            }
            Stub::Count { at, back, g } => {
                self.a.bind(at);
                self.a.mov(S4, g);
                self.untag(S4);
                self.a.count(S4, COUNT_AT, true);
                self.a.jump(back);
            }
            Stub::Leave { at, info, dirty } => {
                self.a.bind(at);
                for d in &dirty {
                    self.put_back(d);
                }
                self.a.imm(S1, self.version as u64);
                self.a.store(Width::W64, S1, VM, jit_version());
                self.a.imm(S0, (info << 8 | LEFT) as u64);
                self.a.jump(self.out_label);
            }
            Stub::Light {
                at,
                back,
                pc,
                dirty,
                leave,
            } => {
                self.a.bind(at);
                for d in &dirty {
                    self.put_back(d);
                }
                self.where_is(pc);
                self.aid(Aid::Light);
                self.a.cmp32_imm(S0, 0);
                self.a.jump_if(Cond::Ne, leave);
                self.a.jump(back);
            }
            Stub::Edge { at, pc, to, st } => {
                self.a.bind(at);
                self.now = pc;
                self.st = *st;
                if to <= pc {
                    self.pause(to);
                }
                self.convert(to, Why::Edge);
                self.a.jump(self.labels[to]);
            }
            Stub::Pause { at, back, pc, st } => {
                self.a.bind(at);
                self.st = *st.clone();
                self.spill_all(pc);
                self.a.imm(ARGS[1], self.flat.pc[pc] as u64);
                self.a.mov(ARGS[0], VM);
                self.a.call_address(pause_address());
                self.a.cmp32_imm(S0, 0);
                self.a.jump_if(Cond::Ne, self.out_label);
                for (r, was) in st.regs.iter().enumerate() {
                    let r = r as R;
                    if was.hf {
                        self.a.fload(self.fh[r as usize], REGS, slot(r));
                    }
                    if was.hg {
                        self.a.fload(X0, REGS, slot(r));
                        let l = self.out_label;
                        self.a.to_int32(self.gh[r as usize], X0, l);
                    }
                    if was.addr {
                        self.address(r, self.gh[r as usize]);
                    }
                }
                self.a.jump(back);
            }
            Stub::ToInt { at, back, d, s } => {
                self.a.bind(at);
                self.a.fmov(X0, s);
                self.aid(Aid::ToInt);
                self.a.mov32(d, S0);
                self.a.jump(back);
            }
            Stub::Grow { at, back, g } => {
                self.a.bind(at);
                self.a.add_mem(VM, vm_bytes(), MORE_ROOM as i32 * VS);
                self.a.mov(S3, g);
                self.aid(Aid::Grow);
                self.a.jump(back);
            }
            Stub::Note { at, back, g, aid } => {
                self.a.bind(at);
                self.a.mov(S3, g);
                self.aid(aid);
                self.a.jump(back);
            }
            Stub::More { at, back } => {
                self.a.bind(at);
                self.a.mov(S3, FRAME);
                self.aid(Aid::More);
                self.a.jump(back);
            }
            Stub::MinusZero { at, back, f, leave } => {
                self.a.bind(at);
                self.a.bits(S0, f);
                self.a.cmp64_zero(S0);
                self.a.jump_if(Cond::Ne, leave);
                self.a.jump(back);
            }
            Stub::AnyMinus {
                at,
                back,
                a,
                b,
                leave,
            } => {
                self.a.bind(at);
                self.a.op32(Alu::Or, S3, a, b);
                self.a.cmp32_imm(S3, 0);
                self.a.jump_if(Cond::Lt, leave);
                self.a.jump(back);
            }
        }
    }

    // ---- functions that help ----

    fn aid(&mut self, w: Aid) {
        let l = match self.aids.iter().find(|x| x.0 == w) {
            Some(x) => x.1,
            None => {
                let l = self.a.label();
                self.aids.push((w, l));
                l
            }
        };
        self.a.call(l);
    }

    /// The functions behind [`Comp::aid`]: they save what the function has
    /// in homes that a call may change.
    fn write_aids(&mut self) {
        let mut gs: Vec<G> = Vec::new();
        for h in G_VOLATILE {
            if self.gh.contains(h) {
                gs.push(*h);
            }
        }
        let used = |f: &&F| self.fh.contains(f) && !F_KEPT.contains(f);
        let fs: Vec<F> = F_HOMES.iter().filter(used).copied().collect();
        for (w, l) in self.aids.clone() {
            self.a.bind(l);
            let (mut gs, mut fs) = (gs.clone(), fs.clone());
            let address = match w {
                Aid::Drop
                | Aid::Grow
                | Aid::More
                | Aid::NoteObject
                | Aid::NoteScope
                | Aid::Extra => {
                    // The address is in S3, and nothing else may change.
                    if w == Aid::Drop {
                        // Most are used elsewhere too.
                        let last = self.a.label();
                        self.a.load(Width::W64, S4, S3, 0);
                        self.untag(S4);
                        self.a.count(S4, COUNT_AT, false);
                        self.a.jump_if(Cond::Eq, last);
                        self.a.ret();
                        self.a.bind(last);
                        self.a.count(S4, COUNT_AT, true);
                    }
                    gs.extend([S0, S1, S2]);
                    fs.extend([X0, X1]);
                    self.a.save(&gs, &fs);
                    self.a.mov(ARGS[0], S3);
                    self.a.mov(ARGS[1], VM);
                    let to = match w {
                        Aid::Drop => drop_address(),
                        Aid::Grow => grow_address(),
                        Aid::NoteObject => note_object_address(),
                        Aid::NoteScope => note_scope_address(),
                        Aid::Extra => extra_address(),
                        _ => more_address(),
                    };
                    self.a.call_address(to);
                    self.a.unsave(&gs, &fs);
                    continue;
                }
                Aid::ToInt => {
                    gs.extend([S1, S2, S3]);
                    fs.push(X1);
                    to_int_address()
                }
                Aid::Light => light_address(),
                Aid::Truthy => truthy_address(),
                Aid::Same => same_address(),
                Aid::Rest => rest_address(),
                Aid::Math(f) => math_address(f),
                Aid::Known(k) => known_address(k),
            };
            self.a.save(&gs, &fs);
            self.a.call_address(address);
            self.a.unsave(&gs, &fs);
        }
    }

    /// Have the engine do the instruction the way the interpreter does it.
    /// Anything can happen meanwhile.
    fn heavy(&mut self, pc: usize) {
        if self.passing(pc) {
            return self.unknown();
        }
        self.spill_all(pc);
        self.long(pc, long_address(), None);
        self.after(pc);
    }

    /// Call the engine for the instruction. S0 says whether it jumped. If it
    /// calls a function, that comes back to `back`; without one, to the
    /// interpreter.
    fn long(&mut self, pc: usize, address: u64, back: Option<Label>) {
        self.push_frames(pc);
        self.long_framed(pc, address, back);
    }
    /// The same if the frames are there already. When it is done they are
    /// taken away again, but not if it comes back to `back`: see
    /// [`Comp::called`].
    fn long_framed(&mut self, pc: usize, address: u64, back: Option<Label>) {
        match back {
            Some(l) => self.a.address(ARGS[2], l),
            None => self.a.imm(ARGS[2], 0),
        }
        self.a.imm(ARGS[1], self.flat.pc[pc] as u64);
        self.a.mov(ARGS[0], VM);
        self.a.call_address(address);
        self.a.cmp32_imm(S0, 1);
        self.a.jump_if(Cond::Above, self.out_label);
        self.refresh();
        if back.is_some() {
            // The loads left the comparison as it was.
            self.a.jump_if(Cond::Eq, self.go_label);
        } else {
            self.pop_frames(pc, true);
        }
    }

    /// Make the frames that the functions done in place would have, if the
    /// instruction is in one. `REGS` stays where it is. Everything must be on
    /// the stack.
    fn push_frames(&mut self, pc: usize) {
        let mut all = Vec::new();
        let mut u = self.flat.unit[pc];
        while u != 0 {
            all.push(u);
            u = self.units[u as usize].parent;
        }
        let mut from = 0;
        for u in all.into_iter().rev() {
            let u = &self.units[u as usize];
            let (call, at, env, func, argc) = (u.call, u.at, u.env, u.func, u.argc);
            let flags = u.target.map_or(0, |_| CONSTRUCT) as i32;
            let (target, ret) = (u.target, u.ret as i32 | flags << 8);
            self.a.imm(S3, Rc::as_ptr(&u.code) as u64 - COUNTED as u64);
            let same = self.a.label();
            self.a.cmp64_mem(S3, FRAME, FRAME_SIZE + frame_code());
            self.a.jump_if(Cond::Eq, same);
            self.a.mov(ARGS[1], S3);
            self.a.add64_imm(ARGS[0], FRAME, FRAME_SIZE);
            self.a.call_address(settle_address());
            self.a.bind(same);
            self.a.store32_imm(call as i32 + 1, FRAME, frame_pc());
            self.a.load(Width::W32, S0, FRAME, frame_base());
            self.a.op32_imm(Alu::Add, S0, S0, (at - from) as i32);
            from = at;
            self.a.add64_imm(FRAME, FRAME, FRAME_SIZE);
            self.a.store(Width::W32, S0, FRAME, frame_base());
            self.a.store32_imm(env as i32, FRAME, frame_env());
            self.a.store32_imm(func as i32, FRAME, frame_func());
            match target {
                Some(t) => {
                    self.a.imm(S0, (t.0 as u64) << 32 | 1);
                    self.a.store(Width::W64, S0, FRAME, frame_target());
                }
                None => self.a.store_imm(0, FRAME, frame_target()),
            }
            self.a.store32_imm(argc as i32, FRAME, frame_argc());
            self.a.store32_imm(ret, FRAME, frame_ret());
            // The interpreter goes on with its caller, if it comes to that.
            self.a.store_imm(0, FRAME, frame_back());
            self.a.count(VM, vm_frames_len(), true);
        }
        if from > 0 {
            let at = self.flat.pc[pc] as i32;
            self.a.store32_imm(at, FRAME, frame_pc());
        }
    }

    /// Take them away again. `regs`: `REGS` is at the registers of the
    /// function done in place, and not at those of the one it is in.
    fn pop_frames(&mut self, pc: usize, regs: bool) {
        let u = self.unit_at(pc);
        let (depth, at) = (u.depth as i32, u.at as i32);
        if depth > 0 {
            self.a.add_mem(VM, vm_frames_len(), -depth);
            self.a.add64_imm(FRAME, FRAME, -depth * FRAME_SIZE);
            if regs {
                self.a.add64_imm(REGS, REGS, -at * VS);
            }
        }
    }

    fn refresh(&mut self) {
        self.a.load(Width::W64, REGS, VM, jit_regs());
        self.a.load(Width::W64, FRAME, VM, jit_frame());
    }

    /// What is still known when anything may have happened during the
    /// instruction.
    fn after(&mut self, pc: usize) {
        let e = self.effect(pc);
        let end = self.behind(pc) as usize;
        self.st.epoch = false;
        for (i, s) in self.st.regs.iter_mut().enumerate() {
            (s.hf, s.hg, s.addr, s.m) = (false, false, false, true);
            s.shape = NO_SHAPE;
            s.plain &= PLAIN | LIST;
            // Behind the function's registers other functions had theirs.
            if i >= end || e.writes.has(i as R) {
                *s = ANY;
            }
        }
    }

    /// Have the engine do something that can't call anything of the
    /// program's or collect memory. It works on the stack; what it reads must
    /// be there.
    fn light(&mut self, pc: usize) {
        self.light_with(pc, Aid::Light);
    }
    fn light_with(&mut self, pc: usize, aid: Aid) {
        let e = self.effect(pc);
        for r in 0..self.st.regs.len().min(256) {
            if e.reads.has(r as R) {
                self.spill(r as R);
            }
        }
        let l = self.leave(What::Op);
        self.where_is(pc);
        self.aid(aid);
        self.a.cmp32_imm(S0, 0);
        self.a.jump_if(Cond::Ne, l);
        for (i, s) in self.st.regs.iter_mut().enumerate() {
            // The list of objects may be somewhere else now.
            s.addr = false;
            if i < 256 && e.writes.has(i as R) {
                *s = ANY;
            }
        }
    }

    /// The first register behind those of the function an instruction is of.
    fn behind(&self, pc: usize) -> R {
        let u = self.unit_at(pc);
        (u.at + u.code.registers) as R
    }

    fn mark(&self, t: usize) -> u32 {
        self.flat.mark(&self.units, t)
    }

    /// Tell a function of the engine which instruction to do.
    fn where_is(&mut self, pc: usize) {
        self.a.imm(ARGS[2], self.unit_address(pc));
        self.a.imm(ARGS[1], self.flat.pc[pc] as u64);
        self.a.mov(ARGS[0], VM);
    }

    // ---- values ----

    fn ty(&self, r: R) -> Ty {
        self.st.regs[r as usize].ty
    }

    fn hint(&self, pc: usize, h: u16) -> bool {
        self.flat.hints[pc] & h != 0
    }

    /// Leave unless the value on the stack is of this kind.
    fn guard(&mut self, r: R, ty: Ty, leave: Label) {
        self.jump_unless(REGS, slot(r), ty, leave);
        let s = &mut self.st.regs[r as usize];
        s.ty = ty;
        s.clean = ty != Ty::Str;
    }

    /// Jump unless the value at an address is of this kind. Changes no
    /// register.
    fn jump_unless(&mut self, b: G, off: i32, ty: Ty, l: Label) {
        let hi = off + 4;
        match ty {
            Ty::Num | Ty::Int => {
                self.a.cmp_mem_imm(b, hi, HI_OTHER);
                self.a.jump_if(Cond::AboveEq, l);
            }
            Ty::Obj => {
                self.a.cmp_mem_imm(b, hi, HI_OBJ);
                self.a.jump_if(Cond::Ne, l);
            }
            Ty::Str => {
                self.a.cmp_mem_imm(b, hi, HI_STR);
                self.a.jump_if(Cond::Below, l);
                self.a.cmp_mem_imm(b, hi, HI_BIG);
                self.a.jump_if(Cond::AboveEq, l);
            }
            Ty::Undef | Ty::Null => {
                self.a.cmp_mem_imm(b, hi, HI_OTHER);
                self.a.jump_if(Cond::Ne, l);
                let lo = if ty == Ty::Undef {
                    LO_UNDEFINED
                } else {
                    LO_NULL
                };
                self.a.cmp_mem_imm(b, off, lo);
                self.a.jump_if(Cond::Ne, l);
            }
            Ty::Bool => {
                self.a.cmp_mem_imm(b, hi, HI_OTHER);
                self.a.jump_if(Cond::Ne, l);
                self.a.cmp_mem_imm(b, off, LO_FALSE);
                self.a.jump_if(Cond::Below, l);
                self.a.cmp_mem_imm(b, off, LO_TRUE);
                self.a.jump_if(Cond::Above, l);
            }
            Ty::Any => {}
        }
    }

    /// Jump if the value at an address is the empty one. Changes no register.
    fn jump_if_empty(&mut self, b: G, off: i32, l: Label) {
        let not = self.a.label();
        self.a.cmp_mem_imm(b, off, LO_EMPTY);
        self.a.jump_if(Cond::Ne, not);
        self.a.cmp_mem_imm(b, off + 4, HI_OTHER);
        self.a.jump_if(Cond::Eq, l);
        self.a.bind(not);
    }

    /// Write one of those with nothing to hold.
    /// Uses S4, so `b` isn't S4. All 8 bytes in one store: written as two
    /// halves and read back whole soon after, a value would wait until both
    /// halves had reached memory (no store forwarding).
    fn store_other(&mut self, lo: i32, b: G, off: i32) {
        debug_assert!(b != S4);
        self.a.imm(S4, bits::FIRST_TAGGED | lo as u64);
        self.a.store(Width::W64, S4, b, off);
    }

    /// Write the value of this tag and the 32 bits in `lo` (the upper half of
    /// `lo` is 0) to `b + off`, in one store. Uses S3: `lo` and `b` aren't S3.
    fn store_tagged(&mut self, t: u16, lo: G, b: G, off: i32) {
        debug_assert!(lo != S3 && b != S3);
        self.a.imm(S3, (t as u64) << 48);
        self.a.add64(S3, lo);
        self.a.store(Width::W64, S3, b, off);
    }

    /// Only the address in a counted value in `g`.
    fn untag(&mut self, g: G) {
        self.a.shl64(g, 16);
        self.a.shr64(g, 16);
    }

    /// Let go of a counted value on the stack, if there is one.
    fn scrub(&mut self, r: R) {
        self.drop_at(REGS, slot(r));
        self.st.regs[r as usize].clean = true;
    }

    fn drop_at(&mut self, b: G, off: i32) {
        let (at, back) = (self.a.label(), self.a.label());
        self.a.cmp_mem_imm(b, off + 4, HI_STR);
        self.a.jump_if(Cond::AboveEq, at);
        self.a.bind(back);
        self.stubs.push(Stub::Drop { at, back, b, off });
    }

    /// A number in a register for them: its home, or `x` if it has none.
    /// Leaves if it isn't one.
    fn float(&mut self, r: R, x: F) -> F {
        self.weigh(r, true);
        let i = r as usize;
        if !self.st.regs[i].ty.numeric() {
            let l = self.leave(What::Op);
            self.guard(r, Ty::Num, l);
        }
        let s = self.st.regs[i];
        let home = self.fh[i];
        if s.hf {
            return home;
        }
        let d = if home != NONE { home } else { x };
        if s.hg {
            self.a.from_int(d, self.gh[i]);
        } else {
            self.a.fload(d, REGS, slot(r));
        }
        self.st.regs[i].hf = home != NONE;
        d
    }

    /// The number in `r` as a float, in its float home if it is there
    /// already, otherwise in `x`; it changes nothing about where `r` is
    /// known to be. For a value that is only stored somewhere: what comes
    /// after may be reached another way, one that put nothing in the home.
    fn float_here(&mut self, r: R, x: F) -> F {
        let i = r as usize;
        let s = self.st.regs[i];
        if s.hf {
            return self.fh[i];
        }
        if s.hg {
            self.a.from_int(x, self.gh[i]);
        } else {
            self.a.fload(x, REGS, slot(r));
        }
        x
    }

    /// A register that is known to be a whole number.
    fn int(&mut self, r: R, x: G) -> G {
        self.weigh(r, false);
        let i = r as usize;
        let s = self.st.regs[i];
        debug_assert_eq!(s.ty, Ty::Int);
        let home = self.gh[i];
        if s.hg {
            return home;
        }
        let d = if home != NONE { home } else { x };
        let f = if s.hf {
            self.fh[i]
        } else {
            self.a.fload(X1, REGS, slot(r));
            X1
        };
        let l = self.out_label;
        self.a.to_int32(d, f, l);
        self.st.regs[i].hg = home != NONE;
        d
    }

    /// Find out that a number is a whole one, or leave.
    fn exact(&mut self, r: R, leave: Label) {
        let i = r as usize;
        let home = self.gh[i];
        let d = if home != NONE { home } else { S0 };
        let f = if self.st.regs[i].hf {
            self.fh[i]
        } else {
            self.a.fload(X0, REGS, slot(r));
            X0
        };
        self.a.to_int_exact(d, f, leave);
        let (at, back) = (self.a.label(), self.a.label());
        self.a.cmp32_imm(d, 0);
        self.a.jump_if(Cond::Eq, at);
        self.a.bind(back);
        self.stubs.push(Stub::MinusZero { at, back, f, leave });
        let s = &mut self.st.regs[i];
        s.ty = Ty::Int;
        s.hg = home != NONE;
    }

    /// A place in an array: a whole number, or it leaves.
    fn place(&mut self, r: R, x: G) -> G {
        let i = r as usize;
        if self.st.regs[i].ty != Ty::Int {
            let f = self.float(r, X0);
            self.weigh(r, false);
            let l = self.leave(What::Op);
            if self.gh[i] != NONE {
                self.exact(r, l);
                return self.gh[i];
            }
            self.a.to_int_exact(x, f, l);
            return x;
        }
        self.int(r, x)
    }

    /// `ToInt32` of a number.
    fn bits32(&mut self, r: R, x: G) -> G {
        if self.st.regs[r as usize].ty == Ty::Int {
            return self.int(r, x);
        }
        let f = self.float(r, X1);
        let (at, back) = (self.a.label(), self.a.label());
        self.a.to_int32(x, f, at);
        self.a.bind(back);
        self.stubs.push(Stub::ToInt {
            at,
            back,
            d: x,
            s: f,
        });
        x
    }

    /// Where a number for `d` is best worked out.
    fn float_for(&mut self, d: R) -> F {
        self.weigh(d, true);
        match self.fh[d as usize] {
            NONE => X0,
            h => h,
        }
    }

    /// `d` is the number in `f` from now on.
    fn have_float(&mut self, d: R, f: F) {
        let i = d as usize;
        let home = self.fh[i];
        let old = self.st.regs[i];
        let mut s = Rs {
            ty: Ty::Num,
            hf: true,
            m: false,
            ..old.idle()
        };
        if home != NONE {
            self.a.fmov(home, f);
        } else {
            if !old.clean {
                self.scrub(d);
            }
            self.a.fstore(f, REGS, slot(d));
            (s.hf, s.m, s.clean) = (false, true, true);
        }
        self.st.regs[i] = s;
    }

    fn int_for(&mut self, d: R) -> G {
        self.weigh(d, false);
        match self.gh[d as usize] {
            NONE => S0,
            h => h,
        }
    }

    fn have_int(&mut self, d: R, g: G) {
        let i = d as usize;
        let home = self.gh[i];
        if home != NONE {
            if home != g {
                self.a.mov32(home, g);
            }
            self.st.regs[i] = Rs {
                ty: Ty::Int,
                hg: true,
                m: false,
                ..self.st.regs[i].idle()
            };
        } else {
            let f = match self.fh[i] {
                NONE => X0,
                h => h,
            };
            self.a.from_int(f, g);
            self.have_float(d, f);
            self.st.regs[i].ty = Ty::Int;
        }
    }

    /// `d` is on the stack now, as this.
    fn have(&mut self, d: R, ty: Ty) {
        self.st.regs[d as usize] = Rs {
            ty,
            clean: !matches!(ty, Ty::Any | Ty::Str),
            ..ANY
        };
    }

    /// `d` is `undefined` or `null`.
    fn have_tag(&mut self, d: R, ty: Ty) {
        if !self.st.regs[d as usize].clean {
            self.scrub(d);
        }
        let lo = match ty {
            Ty::Null => LO_NULL,
            _ => LO_UNDEFINED,
        };
        self.store_other(lo, REGS, slot(d));
        self.have(d, ty);
    }

    /// `d` is this very object.
    fn have_object(&mut self, d: R, id: u32) {
        if !self.st.regs[d as usize].clean {
            self.scrub(d);
        }
        self.a.imm(S3, (tag::OBJ as u64) << 48 | id as u64);
        self.a.store(Width::W64, S3, REGS, slot(d));
        self.have(d, Ty::Obj);
    }

    /// `d` is the object whose number is in `g` (the low 32 bits).
    fn have_object_in(&mut self, d: R, g: G) {
        if !self.st.regs[d as usize].clean {
            self.scrub(d);
        }
        self.store_tagged(tag::OBJ, g, REGS, slot(d));
        self.have(d, Ty::Obj);
    }

    /// `d` is the truth value in `g` (0 or 1, all 64 bits), which isn't S3
    /// or S4. Uses S3.
    fn have_bool(&mut self, d: R, g: G) {
        if !self.st.regs[d as usize].clean {
            self.scrub(d);
        }
        self.a.imm(S3, bits::FALSE);
        self.a.add64(S3, g);
        self.a.store(Width::W64, S3, REGS, slot(d));
        self.have(d, Ty::Bool);
    }

    /// Copy the value at an address to `d`. `b` isn't S0, S1, S3 or S4.
    fn copy_to(&mut self, d: R, b: G, off: i32) {
        self.a.load(Width::W64, S0, b, off);
        self.count_up();
        if !self.st.regs[d as usize].clean {
            self.scrub(d);
        }
        self.a.store(Width::W64, S0, REGS, slot(d));
        self.have(d, Ty::Any);
    }

    /// The value in S0 is used once more. Uses S1.
    fn count_up(&mut self) {
        let (at, back) = (self.a.label(), self.a.label());
        self.a.mov(S1, S0);
        self.a.shr64(S1, 48);
        self.a.cmp32_imm(S1, tag::STR as i32);
        self.a.jump_if(Cond::AboveEq, at);
        self.a.bind(back);
        self.stubs.push(Stub::Count { at, back, g: S0 });
    }

    /// The value at an address goes to `d`, straight to its home if it will
    /// be used as a number. It looks whether it is of the kind it had before.
    fn fetch(&mut self, pc: usize, d: R, b: G, off: i32) {
        let ty = self.probably(pc, d);
        if ty == Ty::Any {
            return self.copy_to(d, b, off);
        }
        let l = self.leave(What::Guess);
        self.jump_unless(b, off, ty, l);
        if ty == Ty::Num {
            let f = self.float_for(d);
            self.a.fload(f, b, off);
            self.have_float(d, f);
            return;
        }
        self.a.load(Width::W64, S1, b, off);
        if ty == Ty::Str {
            self.a.mov(S0, S1);
            self.untag(S0);
            self.a.count(S0, COUNT_AT, true);
        }
        if !self.st.regs[d as usize].clean {
            self.scrub(d);
        }
        self.a.store(Width::W64, S1, REGS, slot(d));
        self.have(d, ty);
    }

    /// The kind of value that `d` is about to get, if there is one to expect.
    fn probably(&self, pc: usize, d: R) -> Ty {
        if self.hint(pc, GENERAL) {
            return Ty::Any;
        }
        match self.expected.as_ref().map(|v| v.get()) {
            Some(V::Num(_)) => Ty::Num,
            Some(V::Obj(_)) => Ty::Obj,
            Some(V::Str(_)) => Ty::Str,
            None | Some(V::Undefined | V::Empty) if self.used_as_number(pc, d) => Ty::Num,
            _ => Ty::Any,
        }
    }

    /// Whether the next thing done with `d` is to calculate.
    fn used_as_number(&self, pc: usize, d: R) -> bool {
        use Op::*;
        for at in pc + 1..(pc + 24).min(self.flat.ops.len()) {
            if self.leader[at] {
                return false;
            }
            let op = self.flat.ops[at];
            let e = self.effect(at);
            if e.reads.has(d) {
                let odd = self.flat.hints[at] & (LONG | TEXT) != 0;
                return !odd
                    && match op {
                        Sub { .. } | Mul { .. } | Div { .. } | Mod { .. } => true,
                        BitAnd { .. } | BitOr { .. } | BitXor { .. } => true,
                        Shl { .. } | Shr { .. } | UShr { .. } => true,
                        BitAndI { .. } | ShrI { .. } | ShlI { .. } | UShrI { .. } => true,
                        BitOrI { .. } | AddI { .. } | MulI { .. } | Neg { .. } => true,
                        Inc { .. } | Dec { .. } | PostInc { .. } | PostDec { .. } => true,
                        Lt { .. } | Le { .. } | Gt { .. } | Ge { .. } => true,
                        JLt { .. } | JLe { .. } | JGt { .. } | JGe { .. } => true,
                        JNotLt { .. } | JNotLe { .. } | JNotGt { .. } | JNotGe { .. } => true,
                        JLtI { .. } | JLeI { .. } | JGtI { .. } | JGeI { .. } => true,
                        JNotLtI { .. } | JNotLeI { .. } | JNotGtI { .. } => true,
                        JNotGeI { .. } => true,
                        Add { a, b, .. } => {
                            let o = if a == d { b } else { a };
                            self.ty(o).numeric() || o == d
                        }
                        _ => false,
                    };
            }
            if !e.sure || e.writes.has(d) || flow::target(op).is_some() {
                return false;
            }
        }
        false
    }

    /// Write the value of `s` to memory that isn't on the stack. `b` isn't
    /// S0, S1, S3 or S4. Lets go of what was there if `old`.
    fn store_to(&mut self, s: R, b: G, off: i32, old: bool) {
        let i = s as usize;
        let ty = self.st.regs[i].ty;
        match ty {
            Ty::Num | Ty::Int => {
                let f = self.float_here(s, X0);
                if old {
                    self.drop_at(b, off);
                }
                self.a.fstore(f, b, off);
            }
            Ty::Undef | Ty::Null => {
                if old {
                    self.drop_at(b, off);
                }
                let lo = if ty == Ty::Undef {
                    LO_UNDEFINED
                } else {
                    LO_NULL
                };
                self.store_other(lo, b, off);
            }
            _ => {
                self.a.load(Width::W64, S0, REGS, slot(s));
                if ty == Ty::Any {
                    self.count_up();
                } else if ty == Ty::Str {
                    self.a.mov(S1, S0);
                    self.untag(S1);
                    self.a.count(S1, COUNT_AT, true);
                }
                if old {
                    self.drop_at(b, off);
                }
                self.a.store(Width::W64, S0, b, off);
            }
        }
    }

    /// The value of `s` is about to be written into the object at `g`, which
    /// is `o`. If that is an old one, it may then know a new one, and must be
    /// looked at when memory is collected. Uses S0.
    fn note(&mut self, g: G, o: Option<R>, s: R) {
        let young = o.is_some_and(|o| self.st.regs[o as usize].plain & YOUNG != 0);
        if young || !matches!(self.ty(s), Ty::Obj | Ty::Any) {
            return;
        }
        let (at, back) = (self.a.label(), self.a.label());
        self.a.load(Width::U16, S0, g, OBJ_FLAGS);
        let bits = (flag::MARK | flag::NOTED) as i32;
        self.a.op32_imm(Alu::And, S0, S0, bits);
        self.a.cmp32_imm(S0, flag::MARK as i32);
        self.a.jump_if(Cond::Eq, at);
        self.a.bind(back);
        let aid = Aid::NoteObject;
        self.stubs.push(Stub::Note { at, back, g, aid });
    }
    /// The same for the scope at `g`.
    fn note_scope(&mut self, g: G, s: R) {
        if !matches!(self.ty(s), Ty::Obj | Ty::Any) {
            return;
        }
        let (at, back) = (self.a.label(), self.a.label());
        self.a.load(Width::U8, S0, g, ENV_MARK);
        self.a.cmp32_imm(S0, OLD as i32);
        self.a.jump_if(Cond::Eq, at);
        self.a.bind(back);
        let aid = Aid::NoteScope;
        self.stubs.push(Stub::Note { at, back, g, aid });
    }

    // ---- objects ----

    /// Take an object that nobody uses: its number is in S1 then, its
    /// address in S2. On to `none` if there is no such, with nothing done.
    /// Uses S0 and S3.
    fn take(&mut self, shape: u32, room: u8, array: bool, none: Label) {
        let (list, len, cap) = match array && room > 0 {
            true => (vm_free_arrays(), vm_free_arrays_len(), obj_elems_cap()),
            false => (vm_free(), vm_free_len(), obj_rest_cap()),
        };
        self.a.load(Width::W64, S0, VM, len);
        self.a.cmp64_zero(S0);
        self.a.jump_if(Cond::Eq, none);
        self.a.load(Width::W64, S1, VM, list);
        self.a.index(S1, S1, S0, 2);
        self.a.load(Width::W32, S1, S1, -4);
        self.a.load(Width::W64, S3, VM, vm_objs());
        self.a.object(S2, S3, S1);
        // The first properties have room inside the object.
        let need = match array && room > 0 {
            true => room as i32,
            false => (room as usize).saturating_sub(INLINE) as i32,
        };
        if need > 0 {
            self.a.cmp_mem_imm(S2, cap, need);
            self.a.jump_if(Cond::Below, none);
        }
        self.a.count(VM, len, false);
        self.a.store32_imm(shape as i32, S2, OBJ_SHAPE);
        let flags = if array { flag::ARRAY } else { 0 };
        self.a.store32_imm(flags as i32, S2, OBJ_FLAGS);
        if array {
            self.a.store32_imm(KIND_ARRAY as i32, S2, OBJ_KIND);
        }
        let room = match array {
            true => room as usize,
            false => (room as usize).saturating_sub(INLINE),
        };
        let weight = OBJ_WEIGHT + room * VS as usize;
        self.a.add_mem(VM, vm_bytes(), weight as i32);
    }

    /// Whether the register probably has an array that is gone over the
    /// usual way.
    fn is_list(&self, s: R) -> bool {
        let shape = self.vm.heap.array_shape;
        let now = Some((self.vm.heap.epoch, self.vm.realm));
        let known = self.st.regs[s as usize].shape == shape;
        let looks = |o: &Obj| o.shape == shape && o.flags & flag::ARRAY != 0;
        shape != u32::MAX
            && self.vm.plain_arrays_at == now
            && (known || self.guess_object(s).is_some_and(looks))
    }

    /// A scope for `vars` variables that are undefined, and more that may
    /// not be used yet.
    fn push_env(&mut self, pc: usize, vars: i32, total: i32) {
        if total > 8 {
            return self.light(pc);
        }
        let (none, back) = (self.a.label(), self.a.label());
        self.a.load(Width::W64, S0, VM, vm_env_free_len());
        self.a.cmp64_zero(S0);
        self.a.jump_if(Cond::Eq, none);
        self.a.load(Width::W64, S1, VM, vm_env_free());
        self.a.index(S1, S1, S0, 2);
        self.a.load(Width::W32, S1, S1, -4);
        self.a.load(Width::W64, S3, VM, vm_envs());
        self.a.index(S2, S3, S1, 5);
        self.a.cmp_mem_imm(S2, env_vals_cap(), total);
        self.a.jump_if(Cond::Below, none);
        self.a.count(VM, vm_env_free_len(), false);
        self.a.load(Width::W32, S0, FRAME, frame_env());
        self.a.store(Width::W32, S0, S2, ENV_PARENT);
        self.a.imm(S0, 0);
        self.a.store(Width::U8, S0, S2, ENV_FREE);
        self.a.store_imm(total, S2, env_vals_len());
        self.a.store(Width::W32, S1, FRAME, frame_env());
        if total > 0 {
            self.a.load(Width::W64, S2, S2, env_vals());
        }
        for i in 0..total {
            let lo = if i < vars { LO_UNDEFINED } else { LO_EMPTY };
            self.store_other(lo, S2, i * VS);
        }
        let weight = std::mem::size_of::<Env>() as i32 + total * VS;
        self.a.add_mem(VM, vm_bytes(), weight);
        self.a.bind(back);
        self.aside(none, back, pc, &[]);
    }

    /// Let go of what is in a register's place, and say so there: the engine
    /// may write over it next.
    fn vacate(&mut self, d: R) {
        if !self.st.regs[d as usize].clean {
            self.scrub(d);
            self.store_other(LO_UNDEFINED, REGS, slot(d));
        }
    }

    fn new_object(&mut self, pc: usize, d: R, room: u8) {
        let shape = self.vm.heap.plain_shape;
        self.fresh_object(pc, d, shape, room, false);
        self.st.regs[d as usize].plain = PLAIN | OPEN | GROWS | YOUNG;
        self.st.regs[d as usize].room = room;
    }

    fn new_array(&mut self, pc: usize, d: R, room: u32) {
        let shape = self.vm.heap.array_shape;
        let few = room.min(255) as u8;
        self.fresh_object(pc, d, shape, few, true);
        self.st.regs[d as usize].plain = PLAIN | OPEN | LIST | YOUNG;
    }

    fn fresh_object(&mut self, pc: usize, d: R, shape: u32, room: u8, array: bool) {
        self.vacate(d);
        if shape == u32::MAX {
            self.light(pc);
            return self.have(d, Ty::Obj);
        }
        let (none, back) = (self.a.label(), self.a.label());
        self.take(shape, room, array, none);
        self.store_tagged(tag::OBJ, S1, REGS, slot(d));
        self.a.bind(back);
        self.aside(none, back, pc, &[]);
        for s in &mut self.st.regs {
            // The list of objects may be somewhere else now.
            s.addr = false;
        }
        self.have(d, Ty::Obj);
        self.st.regs[d as usize].shape = shape;
    }

    /// One more element for an array that is being written down.
    fn push(&mut self, pc: usize, a: R, s: R) {
        if self.ty(a) != Ty::Obj {
            return self.light(pc);
        }
        // All ways bring the value along in the same state.
        if self.ty(s).numeric() {
            self.float(s, X0);
        }
        let g = self.object_of(a, S2);
        self.note(g, Some(a), s);
        let (full, back) = (self.a.label(), self.a.label());
        self.a.load(Width::W64, S0, g, obj_elems_len());
        self.a.cmp64_mem(S0, g, obj_elems_cap());
        self.a.jump_if(Cond::Eq, full);
        self.a.add64_imm(S1, S0, 1);
        self.a.store(Width::W64, S1, g, obj_elems_len());
        self.a.load(Width::W64, S1, g, obj_elems());
        self.a.index(S2, S1, S0, 3);
        self.store_to(s, S2, 0, false);
        self.a.bind(back);
        self.aside(full, back, pc, &[s]);
    }

    /// `d` is the object whose number is at an address, or undefined: an
    /// `Option<ObjId>`.
    fn maybe_object(&mut self, d: R, b: G, off: i32) {
        self.a.load(Width::W64, S2, b, off);
        if !self.st.regs[d as usize].clean {
            self.scrub(d);
        }
        let (none, done) = (self.a.label(), self.a.label());
        self.a.cmp32_imm(S2, 0);
        self.a.jump_if(Cond::Eq, none);
        // The upper half is the number.
        self.a.shr64(S2, 32);
        self.store_tagged(tag::OBJ, S2, REGS, slot(d));
        self.a.jump(done);
        self.a.bind(none);
        self.store_other(LO_UNDEFINED, REGS, slot(d));
        self.a.bind(done);
        self.have(d, Ty::Any);
        self.st.regs[d as usize].clean = true;
    }

    /// The address of the object in `r`. Leaves if it isn't one. The result
    /// is its home, or `x`; uses S3.
    fn object_of(&mut self, r: R, x: G) -> G {
        self.weigh(r, false);
        let i = r as usize;
        if self.st.regs[i].ty != Ty::Obj {
            let l = self.leave(What::Op);
            self.guard(r, Ty::Obj, l);
        }
        let home = self.gh[i];
        if self.st.regs[i].addr {
            return home;
        }
        let d = if home != NONE { home } else { x };
        self.address(r, d);
        self.st.regs[i].addr = home != NONE;
        d
    }

    fn address(&mut self, r: R, d: G) {
        self.a.load(Width::W32, d, REGS, slot(r));
        self.a.load(Width::W64, S3, VM, vm_objs());
        self.a.object(d, S3, d);
    }

    /// The address of an object whose number is known.
    fn known_object(&mut self, id: u32, d: G) {
        self.a.load(Width::W64, d, VM, vm_objs());
        self.a.add64_imm(d, d, id as i32 * OBJ_SIZE as i32);
    }

    fn look_epoch(&mut self, leave: Label) {
        self.a
            .cmp_mem_imm(VM, vm_epoch(), self.vm.heap.epoch as i32);
        self.a.jump_if(Cond::Ne, leave);
        self.st.epoch = true;
    }

    fn look_plain(&mut self, g: G, write: bool, leave: Label) {
        let odd = if write {
            flag::EXOTIC | flag::FROZEN
        } else {
            flag::EXOTIC
        };
        self.a.load(Width::U16, S0, g, OBJ_FLAGS);
        self.a.test_imm(S0, odd as i32);
        self.a.jump_if(Cond::Ne, leave);
    }

    /// Shapes seen at this place, best guess first.
    fn seen(&self, ic: u32) -> Vec<Cache> {
        let mut all = self.all_seen(ic);
        all.retain(|c| c.holder != TYPED);
        all
    }
    fn all_seen(&self, ic: u32) -> Vec<Cache> {
        let c = self.here().caches[ic as usize].get();
        let mut all: Vec<Cache> = self.flat.pics[self.flat.unit[self.now] as usize]
            .get(&ic)
            .cloned()
            .unwrap_or_default();
        if c.shape != u32::MAX && !all.iter().any(|x| x.shape == c.shape) {
            all.insert(0, c);
        }
        let now = self.vm.heap.epoch;
        all.retain(|c| c.holder == OWN || c.epoch == now);
        all.truncate(MOST_SHAPES);
        all
    }

    fn get(&mut self, pc: usize, d: R, o: R, ic: u32) {
        let text = self.is_text(pc, o);
        let seen = self.seen(ic);
        if self.hint(pc, LONG) || !(text || self.maybe(o, Ty::Obj)) {
            // It may have a getter, whose registers are behind all others.
            let base = self.behind(pc);
            return self.begin(pc, get_address(), d, base, false);
        }
        let known = self.st.regs[o as usize].shape;
        if let (false, false) = (text, seen.iter().any(|c| c.shape == known)) {
            // Perhaps it is clear from the shape alone.
            let name = self.here().names[ic as usize];
            let place = Some(known)
                .filter(|s| *s != NO_SHAPE)
                .and_then(|s| self.vm.heap.place_in(s, name));
            if let Some((holder, at)) = place {
                let g = self.object_of(o, S2);
                let c = Cache {
                    shape: known,
                    epoch: self.vm.heap.epoch,
                    holder,
                    slot: at,
                };
                self.holder(g, &c);
                return self.fetch(pc, d, S2, 0);
            }
        }
        if self.hint(pc, MANY) || self.is_mixed(pc, o) {
            // Too many shapes: look it up, which leaves the homes alone.
            if !self.st.regs[o as usize].m {
                return self.heavy(pc);
            }
            if self.is_text(pc, o) {
                return self.light(pc);
            }
            return self.get_any(pc, d, o, ic);
        }
        if seen.is_empty() {
            return self.unknown();
        }
        let g = if text {
            if self.ty(o) != Ty::Str {
                let l = self.leave(What::Text);
                self.guard(o, Ty::Str, l);
            }
            self.known_object(self.vm.heap.protos.0[P::String as usize].0, S2);
            S2
        } else {
            self.object_of(o, S2)
        };
        let known = self.st.regs[o as usize].shape;
        if let (false, Some(c)) = (text, seen.iter().find(|c| c.shape == known)) {
            let c = *c;
            self.holder(g, &c);
        } else if let [c] = seen[..] {
            let l = self.leave(What::Shape);
            self.a.cmp_mem_imm(g, OBJ_SHAPE, c.shape as i32);
            self.a.jump_if(Cond::Ne, l);
            if !text {
                self.st.regs[o as usize].shape = c.shape;
            }
            self.holder(g, &c);
        } else {
            let done = self.a.label();
            let epoch = self.st.epoch;
            for (i, c) in seen.iter().enumerate() {
                let next = if i + 1 == seen.len() {
                    self.leave(What::Shape)
                } else {
                    self.a.label()
                };
                self.a.cmp_mem_imm(g, OBJ_SHAPE, c.shape as i32);
                self.a.jump_if(Cond::Ne, next);
                self.holder(g, c);
                if i + 1 < seen.len() {
                    self.a.jump(done);
                    self.a.bind(next);
                    self.st.epoch = epoch;
                }
            }
            self.st.epoch = epoch;
            self.a.bind(done);
        }
        self.fetch(pc, d, S2, 0);
    }

    /// A property of an object that may have any shape: look it up in the list
    /// of those found before.
    fn get_any(&mut self, pc: usize, d: R, o: R, ic: u32) {
        let name = self.here().names[ic as usize].0;
        if name == crate::names::LENGTH.0 {
            return self.light(pc);
        }
        let (other, own, found, back) = (
            self.a.label(),
            self.a.label(),
            self.a.label(),
            self.a.label(),
        );
        let g = if self.is_mixed(pc, o) {
            self.a.cmp_mem_imm(REGS, slot(o) + 4, HI_OBJ);
            self.a.jump_if(Cond::Ne, other);
            self.address(o, S2);
            S2
        } else {
            self.object_of(o, S2)
        };
        self.a.load(Width::U16, S0, g, OBJ_FLAGS);
        self.a.test_imm(S0, flag::EXOTIC as i32);
        self.a.jump_if(Cond::Ne, other);
        self.memo(g, name, vm_memos(), other);
        self.a
            .load(Width::W32, S0, S3, offset_of!(Memo, holder) as i32);
        self.a
            .load(Width::W32, S1, S3, offset_of!(Memo, slot) as i32);
        self.a.cmp32_imm(S0, OWN as i32);
        self.a.jump_if(Cond::Eq, own);
        self.a.cmp32_imm(S0, NOWHERE as i32);
        self.a.jump_if(Cond::Eq, other);
        self.a
            .load(Width::W32, S3, S3, offset_of!(Memo, epoch) as i32);
        self.a.load(Width::W32, S4, VM, vm_epoch());
        self.a.cmp32(S3, S4);
        self.a.jump_if(Cond::Ne, other);
        self.a.load(Width::W64, S3, VM, vm_objs());
        self.a.object(S2, S3, S0);
        self.slot_at(S2, S2, S1, S3);
        self.a.jump(found);
        self.a.bind(own);
        self.slot_at(S2, g, S1, S3);
        self.a.bind(found);
        self.a.cmp_mem_imm(S2, 4, HI_ACCESSOR);
        self.a.jump_if(Cond::AboveEq, other);
        self.aside(other, back, pc, &[]);
        self.copy_to(d, S2, 0);
        self.a.bind(back);
        for s in &mut self.st.regs {
            // The engine may have been asked.
            s.addr = false;
        }
        self.st.regs[d as usize] = ANY;
    }

    /// Whether a private name has to be left to the interpreter.
    fn odd_private(&self, pc: usize, o: R, k: R) -> bool {
        let there = |r: R| self.st.regs[r as usize].m;
        self.hint(pc, LONG) || !self.maybe(o, Ty::Obj) || !there(o) || !there(k)
    }
    /// What is remembered about the private name in `k` for objects of the
    /// shape that the one at `g` has: in S3. If nothing is, to `other`.
    /// Uses S0, S1 and S4.
    fn private_memo(&mut self, g: G, k: R, list: i32, other: Label) {
        self.a.cmp_mem_imm(REGS, slot(k) + 4, HI_SYM);
        self.a.jump_if(Cond::Ne, other);
        self.a.load(Width::W32, S1, REGS, slot(k));
        self.a.op32_imm(Alu::Or, S1, S1, PRIVATE as i32);
        self.a.load(Width::W32, S0, g, OBJ_SHAPE);
        self.a.op32_imm(Alu::Mul, S4, S1, MEMO_KEY as i32);
        self.a.op32(Alu::Xor, S4, S4, S0);
        self.a.op32_imm(Alu::Mul, S4, S4, MEMO_SHAPE as i32);
        let by = 32 - MEMO_BITS as u8;
        self.a.shift32_imm(Sh::Right, S4, S4, by);
        self.a.shl64(S4, 5);
        self.a.load(Width::W64, S3, VM, list);
        self.a.add64(S3, S4);
        for (x, at) in [(S0, offset_of!(Memo, shape)), (S1, offset_of!(Memo, key))] {
            self.a.load(Width::W32, S4, S3, at as i32);
            self.a.cmp32(x, S4);
            self.a.jump_if(Cond::Ne, other);
        }
    }

    /// The private name that `k` will have and where it is in objects like
    /// the one `o` will be, as far as can be guessed: (name, shape, slot).
    fn private_guess(&self, pc: usize, o: R, k: R) -> Option<(u32, u32, u32)> {
        if self.hint(pc, MANY) {
            return None;
        }
        let Some(V::Sym(s)) = self.guess(k).map(|v| v.get()) else {
            return None;
        };
        let known = self.st.regs[o as usize].shape;
        let shape = match known {
            NO_SHAPE => self.guess_object(o)?.shape,
            _ => known,
        };
        let slot = self.vm.heap.own_value_place(shape, Key::Sym(s))?;
        Some((s.0, shape, slot))
    }

    /// Leave unless `k` is the private name `sym` and `o` has `shape`. The
    /// object is in `S2` then.
    fn private_guard(&mut self, o: R, k: R, sym: u32, shape: u32) -> G {
        let l = self.leave(What::Shape);
        self.a.cmp_mem_imm(REGS, slot(k) + 4, HI_SYM);
        self.a.jump_if(Cond::Ne, l);
        self.a.cmp_mem_imm(REGS, slot(k), sym as i32);
        self.a.jump_if(Cond::Ne, l);
        let g = self.object_of(o, S2);
        if self.st.regs[o as usize].shape != shape {
            self.a.cmp_mem_imm(g, OBJ_SHAPE, shape as i32);
            self.a.jump_if(Cond::Ne, l);
            self.st.regs[o as usize].shape = shape;
        }
        g
    }

    fn get_private(&mut self, pc: usize, d: R, o: R, k: R) {
        if self.odd_private(pc, o, k) {
            return self.heavy(pc);
        }
        // Most often it is the same name in objects of the same shape: a
        // guard, and it is read like any property.
        if let Some((sym, shape, at)) = self.private_guess(pc, o, k) {
            let g = self.private_guard(o, k, sym, shape);
            let c = Cache {
                shape,
                epoch: self.vm.heap.epoch,
                holder: OWN,
                slot: at,
            };
            self.holder(g, &c);
            return self.fetch(pc, d, S2, 0);
        }
        let (other, back) = (self.a.label(), self.a.label());
        let g = self.object_of(o, S2);
        self.private_memo(g, k, vm_memos(), other);
        self.a
            .load(Width::W32, S1, S3, offset_of!(Memo, slot) as i32);
        self.slot_at(S2, g, S1, S3);
        self.a.cmp_mem_imm(S2, 4, HI_ACCESSOR);
        self.a.jump_if(Cond::AboveEq, other);
        self.aside(other, back, pc, &[]);
        self.copy_to(d, S2, 0);
        self.a.bind(back);
        for s in &mut self.st.regs {
            // The engine may have been asked.
            s.addr = false;
        }
        self.st.regs[d as usize] = ANY;
    }

    /// Write a private name, or add it.
    fn set_private(&mut self, pc: usize, o: R, k: R, s: R, add: bool) {
        if self.odd_private(pc, o, k) {
            return self.heavy(pc);
        }
        // The value may go to its home on the way, which must be so for all.
        if self.ty(s).numeric() {
            self.float(s, X0);
        }
        if let Some((sym, shape, at)) = self.private_guess(pc, o, k).filter(|_| !add) {
            let g = self.private_guard(o, k, sym, shape);
            self.note(g, Some(o), s);
            self.slot_known(S2, g, at);
            self.store_to(s, S2, 0, true);
            return;
        }
        let g = self.object_of(o, S2);
        self.note(g, Some(o), s);
        let (other, back) = (self.a.label(), self.a.label());
        self.private_memo(g, k, vm_set_memos(), other);
        self.a.cmp_mem_imm(
            S3,
            offset_of!(Memo, holder) as i32,
            if add { ADD } else { OWN } as i32,
        );
        self.a.jump_if(Cond::Ne, other);
        self.a
            .load(Width::W32, S1, S3, offset_of!(Memo, slot) as i32);
        if add {
            self.a.load(Width::U16, S0, g, OBJ_FLAGS);
            self.a.test_imm(S0, (flag::FIXED | flag::PROTO) as i32);
            self.a.jump_if(Cond::Ne, other);
            self.push_slot(g, other);
            self.store_to(s, S2, 0, false);
        } else {
            self.slot_at(S2, g, S1, S3);
            self.store_to(s, S2, 0, true);
        }
        self.aside(other, back, pc, &[o, k, s]);
        self.a.bind(back);
        for s in &mut self.st.regs {
            // The engine may have been asked.
            s.addr = false;
        }
        if add {
            self.forget_shapes();
        }
    }

    /// The name of the kind of value it is.
    fn type_of(&mut self, d: R, s: R) {
        use crate::names as n;
        let name = |c: &Self, a: crate::string::Atom| text_value(c.vm.heap.atoms.str(a));
        let done = self.a.label();
        let one = match self.ty(s) {
            Ty::Undef => Some(n::N_UNDEFINED),
            Ty::Null => Some(n::OBJECT),
            Ty::Bool => Some(n::BOOLEAN),
            Ty::Num | Ty::Int => Some(n::NUMBER),
            Ty::Str => Some(n::STRING),
            Ty::Obj | Ty::Any => None,
        };
        if let Some(a) = one {
            let v = name(self, a);
            self.a.imm(S1, v);
        } else {
            let object = self.a.label();
            if self.ty(s) == Ty::Any {
                self.a.load(Width::U16, S0, REGS, slot(s) + 6);
                self.a.cmp32_imm(S0, tag::OBJ as i32);
                self.a.jump_if(Cond::Eq, object);
                let v = name(self, n::NUMBER);
                self.a.imm(S1, v);
                self.a.cmp32_imm(S0, tag::OTHER as i32);
                self.a.jump_if(Cond::Below, done);
                for (t, a) in [
                    (tag::STR, n::STRING),
                    (tag::SYM, n::SYMBOL),
                    (tag::BIG, n::BIGINT),
                ] {
                    let v = name(self, a);
                    self.a.imm(S1, v);
                    self.a.cmp32_imm(S0, t as i32);
                    self.a.jump_if(Cond::Eq, done);
                }
                // The others: by the low half.
                self.a.load(Width::W32, S0, REGS, slot(s));
                for (lo, a) in [
                    (LO_UNDEFINED, n::N_UNDEFINED),
                    (LO_EMPTY, n::N_UNDEFINED),
                    (LO_NULL, n::OBJECT),
                ] {
                    let v = name(self, a);
                    self.a.imm(S1, v);
                    self.a.cmp32_imm(S0, lo);
                    self.a.jump_if(Cond::Eq, done);
                }
                let v = name(self, n::BOOLEAN);
                self.a.imm(S1, v);
                self.a.jump(done);
            }
            self.a.bind(object);
            self.a.load(Width::W32, S2, REGS, slot(s));
            self.a.load(Width::W64, S3, VM, vm_objs());
            self.a.object(S2, S3, S2);
            self.a.load(Width::U16, S0, S2, OBJ_FLAGS);
            let v = name(self, n::OBJECT);
            self.a.imm(S1, v);
            self.a.test_imm(S0, flag::CALLABLE as i32);
            self.a.jump_if(Cond::Eq, done);
            let v = name(self, n::FUNCTION);
            self.a.imm(S1, v);
        }
        self.a.bind(done);
        // The names stay as long as the engine does.
        self.a.mov(S0, S1);
        self.untag(S0);
        self.a.count(S0, COUNT_AT, true);
        if !self.st.regs[d as usize].clean {
            self.scrub(d);
        }
        self.a.store(Width::W64, S1, REGS, slot(d));
        self.have(d, Ty::Str);
    }

    /// `new Array()`, if that is what is called.
    fn new_list(&mut self, pc: usize, d: R, b: R, n: u8) -> bool {
        let Some(V::Obj(id)) = self.guess(b).map(|v| v.get()) else {
            return false;
        };
        let id = id.0;
        let known = self.vm.jit.known.get(&id) == Some(&Known::Array);
        let shape = self.vm.heap.array_shape;
        if !known || n != 0 || self.hint(pc, GENERAL | LONG) || shape == u32::MAX {
            return false;
        }
        self.is_function(b, id);
        self.pins.push(id);
        self.fresh_object(pc, d, shape, 1, true);
        self.st.regs[d as usize].plain = PLAIN | OPEN | LIST | YOUNG;
        true
    }

    /// Whether an object is one of those that a function makes, if that is
    /// known.
    fn instance(&mut self, pc: usize, d: R, a: R, b: R) -> bool {
        let Some(V::Obj(f)) = self.guess(b).map(|v| v.get()) else {
            return false;
        };
        let x = self.vm.heap.obj(f);
        let m = match &x.kind {
            Kind::Function(c) if c.made.of == x.shape && c.made.direct => c.made,
            _ => return false,
        };
        if self.hint(pc, GENERAL) || !self.st.regs[a as usize].m || a == d || b == d {
            return false;
        }
        self.is_function(b, f.0);
        self.pins.extend([f.0, m.proto]);
        let l = self.leave(What::Guess);
        self.look_made(f.0, &m, l);
        let (up, yes, no, done, other) = (
            self.a.label(),
            self.a.label(),
            self.a.label(),
            self.a.label(),
            self.a.label(),
        );
        if self.ty(a) != Ty::Obj {
            self.a.cmp_mem_imm(REGS, slot(a) + 4, HI_OBJ);
            self.a.jump_if(Cond::Ne, no);
        }
        self.a.load(Width::W32, S0, REGS, slot(a));
        self.a.load(Width::W64, S3, VM, vm_objs());
        self.a.load(Width::W64, S4, VM, vm_shape_protos());
        self.a.bind(up);
        self.a.object(S2, S3, S0);
        // The shape, and the flags above it.
        self.a.load(Width::U16, S1, S2, OBJ_FLAGS);
        self.a.test_imm(S1, (flag::EXOTIC | flag::DICT) as i32);
        self.a.jump_if(Cond::Ne, other);
        self.a.load(Width::W32, S1, S2, OBJ_SHAPE);
        self.a.index(S1, S4, S1, 2);
        self.a.load(Width::W32, S0, S1, 0);
        self.a.cmp32_imm(S0, m.proto as i32);
        self.a.jump_if(Cond::Eq, yes);
        self.a.cmp32_imm(S0, -1);
        self.a.jump_if(Cond::Ne, up);
        self.a.bind(no);
        self.a.imm(S0, 0);
        self.a.jump(done);
        self.a.bind(yes);
        self.a.imm(S0, 1);
        self.a.bind(done);
        let back = self.a.label();
        self.aside(other, back, pc, &[]);
        self.have_bool(d, S0);
        self.a.bind(back);
        true
    }

    /// `a.push(x)`, with `a` in `r` and `x` in the register after it.
    fn known_push(&mut self, pc: usize, d: R, r: R) {
        if self.ty(r + 1).numeric() {
            self.float(r + 1, X0);
        }
        let g = self.object_of(r, S2);
        let (other, back) = (self.a.label(), self.a.label());
        const ODD: u16 = flag::EXOTIC
            | flag::SPARSE
            | flag::FROZEN
            | flag::FIXED
            | flag::LENGTH_FIXED
            | flag::PROTO;
        self.plain_list(g, ODD, other);
        self.a.load(Width::W64, S0, g, obj_elems_len());
        self.a.cmp64_mem(S0, g, obj_elems_cap());
        self.a.jump_if(Cond::Eq, other);
        self.note(g, Some(r), r + 1);
        self.a.load(Width::W64, S0, g, obj_elems_len());
        self.a.add64_imm(S1, S0, 1);
        self.a.store(Width::W64, S1, g, obj_elems_len());
        self.a.load(Width::W64, S1, g, obj_elems());
        // The new length, for later.
        self.a.store(Width::W64, S0, VM, jit_spare());
        self.a.index(S2, S1, S0, 3);
        self.aside(other, back, pc, &[r + 1]);
        self.store_to(r + 1, S2, 0, false);
        self.a.load(Width::W32, S0, VM, jit_spare());
        self.a.op32_imm(Alu::Add, S0, S0, 1);
        self.a.from_int(X0, S0);
        self.settle_float(d, X0);
        self.a.bind(back);
        self.settled(d, Ty::Num);
    }

    /// `a.pop()`, with `a` in `r`.
    fn known_pop(&mut self, pc: usize, d: R, r: R) {
        let g = self.object_of(r, S2);
        let (other, back) = (self.a.label(), self.a.label());
        const ODD: u16 = flag::EXOTIC
            | flag::SPARSE
            | flag::FROZEN
            | flag::SEALED
            | flag::FIXED
            | flag::LENGTH_FIXED
            | flag::PROTO;
        self.plain_list(g, ODD, other);
        self.a.load(Width::W64, S0, g, obj_elems_len());
        self.a.cmp64_zero(S0);
        self.a.jump_if(Cond::Eq, other);
        self.a.add64_imm(S0, S0, -1);
        self.a.load(Width::W64, S3, g, obj_elems());
        self.a.index(S1, S3, S0, 3);
        self.jump_if_empty(S1, 0, other);
        self.a.store(Width::W64, S0, g, obj_elems_len());
        self.aside(other, back, pc, &[]);
        // It moves, so nobody has to count.
        self.a.load(Width::W64, S0, S1, 0);
        if !self.st.regs[d as usize].clean {
            self.scrub(d);
        }
        self.a.store(Width::W64, S0, REGS, slot(d));
        self.a.bind(back);
        self.settled(d, Ty::Any);
    }

    /// On to `other` unless the object at `g` is an array like most, with
    /// none of these flags. Uses S0.
    fn plain_list(&mut self, g: G, odd: u16, other: Label) {
        self.a.load(Width::U16, S0, g, OBJ_FLAGS);
        let bits = (odd | flag::ARRAY) as i32;
        self.a.op32_imm(Alu::And, S0, S0, bits);
        self.a.cmp32_imm(S0, flag::ARRAY as i32);
        self.a.jump_if(Cond::Ne, other);
        let shape = self.vm.heap.array_shape;
        self.a.cmp_mem_imm(g, OBJ_SHAPE, shape as i32);
        self.a.jump_if(Cond::Ne, other);
        // Nor may what arrays inherit from have elements.
        self.a
            .cmp_mem_imm(VM, vm_epoch(), self.vm.heap.epoch as i32);
        self.a.jump_if(Cond::Ne, other);
    }

    /// Both a short way and the engine have put a value on the stack.
    fn settled(&mut self, d: R, ty: Ty) {
        for s in &mut self.st.regs {
            // The list of objects may be somewhere else now.
            s.addr = false;
        }
        self.have(d, ty);
    }
    /// Put a number on the stack, whether there is a home for it or not.
    fn settle_float(&mut self, d: R, f: F) {
        if !self.st.regs[d as usize].clean {
            self.scrub(d);
        }
        self.a.fstore(f, REGS, slot(d));
    }

    /// Put the address of the property that `c` tells of in S2. `g` is the
    /// object it was asked of.
    fn holder(&mut self, g: G, c: &Cache) {
        if c.holder == OWN {
            self.slot_known(S2, g, c.slot);
        } else {
            if !self.st.epoch {
                let l = self.leave(What::Shape);
                self.look_epoch(l);
            }
            self.known_object(c.holder, S2);
            self.slot_known(S2, S2, c.slot);
        }
    }

    /// The address of property `i` of the object at `g`, in `d`.
    fn slot_known(&mut self, d: G, g: G, i: u32) {
        let i = i as usize;
        if i < INLINE {
            self.a.add64_imm(d, g, obj_inline() + i as i32 * VS);
        } else {
            self.a.load(Width::W64, d, g, obj_rest());
            if i > INLINE {
                self.a.add64_imm(d, d, (i - INLINE) as i32 * VS);
            }
        }
    }

    /// The address of the property whose number is in `i`, of the object at
    /// `g`, in `d`. Uses `t`; `d` may be `g`, not `i` or `t`.
    fn slot_at(&mut self, d: G, g: G, i: G, t: G) {
        let (far, done) = (self.a.label(), self.a.label());
        self.a.cmp32_imm(i, INLINE as i32);
        self.a.jump_if(Cond::AboveEq, far);
        self.a.index(d, g, i, 3);
        self.a.add64_imm(d, d, obj_inline());
        self.a.jump(done);
        self.a.bind(far);
        self.a.load(Width::W64, t, g, obj_rest());
        self.a.index(d, t, i, 3);
        self.a.add64_imm(d, d, -(INLINE as i32) * VS);
        self.a.bind(done);
    }

    /// One more property for the object at `g`, whose new shape is in S1:
    /// the address of its place in S2. On to `other` if there is no room,
    /// with nothing done. Uses S0, S3 and S4.
    fn push_slot(&mut self, g: G, other: Label) {
        let (far, done) = (self.a.label(), self.a.label());
        self.a.load(Width::W32, S3, g, obj_slots_len());
        self.a.cmp32_imm(S3, INLINE as i32);
        self.a.jump_if(Cond::AboveEq, far);
        self.a.store(Width::W32, S1, g, OBJ_SHAPE);
        self.a.add64_imm(S0, S3, 1);
        self.a.store(Width::W32, S0, g, obj_slots_len());
        self.a.index(S2, g, S3, 3);
        self.a.add64_imm(S2, S2, obj_inline());
        self.a.jump(done);
        self.a.bind(far);
        self.a.load(Width::W64, S0, g, obj_rest_len());
        self.a.cmp64_mem(S0, g, obj_rest_cap());
        self.a.jump_if(Cond::AboveEq, other);
        self.a.store(Width::W32, S1, g, OBJ_SHAPE);
        self.a.add64_imm(S4, S0, 1);
        self.a.store(Width::W64, S4, g, obj_rest_len());
        self.a.add64_imm(S4, S3, 1);
        self.a.store(Width::W32, S4, g, obj_slots_len());
        self.a.load(Width::W64, S4, g, obj_rest());
        self.a.index(S2, S4, S0, 3);
        self.a.bind(done);
    }

    /// Whether the register may be of this kind, for all that is known.
    fn maybe(&self, r: R, ty: Ty) -> bool {
        let t = self.ty(r);
        t == Ty::Any || t == ty || (ty == Ty::Num && t == Ty::Int)
    }

    fn set(&mut self, pc: usize, o: R, s: R, ic: u32) {
        let seen = self.seen(ic);
        if self.hint(pc, MANY)
            && !self.hint(pc, LONG)
            && self.maybe(o, Ty::Obj)
            && self.st.regs[o as usize].m
        {
            return self.set_any(pc, o, s, ic);
        }
        if self.hint(pc, LONG | MANY) || !self.maybe(o, Ty::Obj) {
            // It may have a setter. What that gives goes where nobody looks.
            let base = self.behind(pc);
            return self.begin(pc, set_address(), base, base, false);
        }
        if seen.is_empty() {
            return self.unknown();
        }
        let g = self.object_of(o, S2);
        let known = self.st.regs[o as usize].shape;
        let one = seen.iter().find(|c| c.shape == known).copied();
        let one = one.or(if seen.len() == 1 { Some(seen[0]) } else { None });
        if let Some(c) = one {
            if known != c.shape {
                let l = self.leave(What::Shape);
                self.a.cmp_mem_imm(g, OBJ_SHAPE, c.shape as i32);
                self.a.jump_if(Cond::Ne, l);
            }
            self.note(g, Some(o), s);
            if c.holder == OWN {
                self.st.regs[o as usize].shape = c.shape;
                self.slot_known(S2, g, c.slot);
                self.store_to(s, S2, 0, true);
            } else {
                self.add_property(g, o, s, &c, true);
                self.st.regs[o as usize].shape = c.slot;
            }
            return;
        }
        // The value may go to its home on the way, which must be so for all.
        if self.ty(s).numeric() {
            self.float(s, X0);
        }
        self.note(g, Some(o), s);
        let done = self.a.label();
        let mut added = false;
        for (i, c) in seen.iter().enumerate() {
            let next = if i + 1 == seen.len() {
                self.leave(What::Shape)
            } else {
                self.a.label()
            };
            self.a.cmp_mem_imm(g, OBJ_SHAPE, c.shape as i32);
            self.a.jump_if(Cond::Ne, next);
            let epoch = self.st.epoch;
            if c.holder == OWN {
                self.slot_known(S2, g, c.slot);
                self.store_to(s, S2, 0, true);
            } else {
                self.add_property(g, o, s, c, true);
                added = true;
            }
            self.st.epoch = epoch;
            if i + 1 < seen.len() {
                self.a.jump(done);
                self.a.bind(next);
            }
        }
        self.a.bind(done);
        if added {
            self.forget_shapes();
        }
    }

    /// Write a property of an object that may have any shape: look in the list
    /// of what was done before.
    fn set_any(&mut self, pc: usize, o: R, s: R, ic: u32) {
        let name = self.here().names[ic as usize].0;
        // The value may go to its home on the way, which must be so for all.
        if self.ty(s).numeric() {
            self.float(s, X0);
        }
        let g = self.object_of(o, S2);
        self.note(g, Some(o), s);
        let (other, add, back) = (self.a.label(), self.a.label(), self.a.label());
        self.memo(g, name, vm_set_memos(), other);
        self.a
            .load(Width::W32, S0, S3, offset_of!(Memo, holder) as i32);
        self.a
            .load(Width::W32, S1, S3, offset_of!(Memo, slot) as i32);
        self.a.cmp32_imm(S0, OWN as i32);
        self.a.jump_if(Cond::Ne, add);
        self.slot_at(S2, g, S1, S3);
        self.store_to(s, S2, 0, true);
        self.a.jump(back);
        self.a.bind(add);
        self.a
            .load(Width::W32, S3, S3, offset_of!(Memo, epoch) as i32);
        self.a.load(Width::W32, S4, VM, vm_epoch());
        self.a.cmp32(S3, S4);
        self.a.jump_if(Cond::Ne, other);
        self.a.load(Width::U16, S0, g, OBJ_FLAGS);
        self.a.test_imm(S0, (flag::FIXED | flag::PROTO) as i32);
        self.a.jump_if(Cond::Ne, other);
        self.push_slot(g, other);
        self.store_to(s, S2, 0, false);
        self.aside(other, back, pc, &[o, s]);
        self.a.bind(back);
        for s in &mut self.st.regs {
            // The engine may have been asked.
            s.addr = false;
        }
        self.forget_shapes();
    }

    /// Where it is remembered what was found under a name in objects of the
    /// shape that the one at `g` has: in S3. If it isn't, to `other`.
    /// Uses S0, S1 and S4.
    fn memo(&mut self, g: G, name: u32, list: i32, other: Label) {
        self.a.load(Width::W32, S0, g, OBJ_SHAPE);
        let key = name.wrapping_mul(MEMO_KEY);
        self.a.op32_imm(Alu::Xor, S1, S0, key as i32);
        self.a.op32_imm(Alu::Mul, S1, S1, MEMO_SHAPE as i32);
        let by = 32 - MEMO_BITS as u8;
        self.a.shift32_imm(Sh::Right, S1, S1, by);
        self.a.load(Width::W64, S4, VM, list);
        self.a.index(S3, S4, S1, 5);
        self.a
            .load(Width::W32, S1, S3, offset_of!(Memo, shape) as i32);
        self.a.cmp32(S0, S1);
        self.a.jump_if(Cond::Ne, other);
        self.a
            .cmp_mem_imm(S3, offset_of!(Memo, key) as i32, name as i32);
        self.a.jump_if(Cond::Ne, other);
    }

    /// Any object may have another shape than before.
    fn forget_shapes(&mut self) {
        for s in &mut self.st.regs {
            s.shape = NO_SHAPE;
        }
    }

    /// One more property for the object at `g`.
    fn add_property(&mut self, g: G, o: R, s: R, c: &Cache, look: bool) {
        if look {
            let l = self.leave(What::Shape);
            if !self.st.epoch {
                self.look_epoch(l);
            }
            if self.st.regs[o as usize].plain & GROWS == 0 {
                self.a.load(Width::U16, S0, g, OBJ_FLAGS);
                self.a.test_imm(S0, (flag::FIXED | flag::PROTO) as i32);
                self.a.jump_if(Cond::Ne, l);
                self.st.regs[o as usize].plain |= GROWS;
            }
        }
        // The properties it has already are those of its shape.
        let n = self.vm.heap.properties(c.shape) as i32;
        // The first ones have room inside the object.
        let beyond = n - INLINE as i32;
        if beyond >= 0 && self.st.regs[o as usize].room as i32 <= n {
            let (at, back) = (self.a.label(), self.a.label());
            self.a.cmp_mem_imm(g, obj_rest_cap(), beyond);
            self.a.jump_if(Cond::Eq, at);
            self.a.bind(back);
            self.stubs.push(Stub::Grow { at, back, g });
        }
        self.a.store32_imm(n + 1, g, obj_slots_len());
        if beyond >= 0 {
            self.a.store_imm(beyond + 1, g, obj_rest_len());
        }
        self.a.store32_imm(c.slot as i32, g, OBJ_SHAPE);
        self.slot_known(S2, g, n as u32);
        self.store_to(s, S2, 0, false);
        self.forget_shapes();
    }

    /// The address of element `k` of `o` in S2, if it is there.
    /// Where it isn't, on to `other`, or it leaves.
    fn element(&mut self, o: R, k: R, write: Option<R>, other: Option<Label>) {
        self.element_or_hole(o, k, write, other, None);
    }

    /// The same; where the place is empty (a hole), on to `hole` if given.
    fn element_or_hole(
        &mut self,
        o: R,
        k: R,
        write: Option<R>,
        other: Option<Label>,
        hole: Option<Label>,
    ) {
        // First the place, as it may change what is in S2.
        let i = self.place(k, S1);
        let g = self.object_of(o, S2);
        if let Some(s) = write {
            self.note(g, Some(o), s);
        }
        let write = write.is_some();
        let need = if write { PLAIN | OPEN } else { PLAIN };
        if self.st.regs[o as usize].plain & need != need {
            let l = self.leave(What::Element);
            self.look_plain(g, write, l);
            self.st.regs[o as usize].plain |= need;
        }
        let l = other.unwrap_or_else(|| self.leave(What::Element));
        self.a.load(Width::W64, S0, g, obj_elems_len());
        // As numbers without a sign, one below 0 is very large.
        self.a.cmp32(i, S0);
        self.a.jump_if(Cond::AboveEq, l);
        self.a.load(Width::W64, S3, g, obj_elems());
        self.a.index(S2, S3, i, 3);
        if let Some(h) = hole {
            self.jump_if_empty(S2, 0, h);
        } else if other.is_some() || write {
            self.jump_if_empty(S2, 0, l);
        }
    }

    /// Where a short way comes to an end: the engine does the instruction,
    /// which reads these registers, without calling anything. After that it
    /// goes on at `back`, as if the short way had done it.
    fn aside(&mut self, at: Label, back: Label, pc: usize, reads: &[R]) {
        let leave = self.leave(What::Op);
        let dirty = reads.iter().filter_map(|r| self.dirty(*r)).collect();
        self.stubs.push(Stub::Light {
            at,
            back,
            pc,
            dirty,
            leave,
        });
    }

    /// The same for typed arrays: the address, without the element's size
    /// taken into account, in S2, and the place in the returned register.
    fn typed_element(&mut self, o: R, k: R, e: Elem) {
        let i = self.place(k, S1);
        let g = self.object_of(o, S2);
        let l = self.leave(What::Element);
        // S4 the array's own data, S3 its buffer's.
        self.a.load(Width::U8, S0, g, OBJ_KIND);
        self.a.cmp32_imm(S0, KIND_TYPED as i32);
        self.a.jump_if(Cond::Ne, l);
        self.a.load(Width::W64, S4, g, OBJ_KIND + 8);
        self.a.load(Width::U8, S0, S4, typed_elem());
        self.a.cmp32_imm(S0, e as i32);
        self.a.jump_if(Cond::Ne, l);
        self.a.cmp_mem_imm(S4, typed_length(), 1);
        self.a.jump_if(Cond::Ne, l);
        self.a.load(Width::W64, S0, S4, typed_length() + 8);
        self.a.cmp32(i, S0);
        self.a.jump_if(Cond::AboveEq, l);
        self.a.load(Width::W32, S2, S4, typed_buffer());
        self.a.load(Width::W64, S3, VM, vm_objs());
        self.a.object(S2, S3, S2);
        self.a.load(Width::W64, S3, S2, OBJ_KIND + 8);
        self.a.cmp_mem_imm(S3, buffer_max(), 0);
        self.a.jump_if(Cond::Ne, l);
        // Where it ends must be within the buffer: S0 is the length.
        let shift = e.size().trailing_zeros() as u8;
        self.a.load(Width::W64, S2, S4, typed_offset());
        if shift > 0 {
            self.a.shl64(S0, shift);
        }
        self.a.add64(S0, S2);
        self.a.cmp64_mem(S0, S3, buffer_len());
        self.a.jump_if(Cond::Above, l);
        self.a.load(Width::W64, S0, S3, buffer_data());
        self.a.add64(S2, S0);
        self.a.index(S2, S2, i, shift);
    }

    fn typed_hint(&self, pc: usize, o: R) -> Option<Elem> {
        let n = self.flat.hints[pc] >> ELEM_SHIFT;
        let e = if n > 0 {
            Elem::ALL[n as usize - 1]
        } else {
            // Perhaps one is there right now.
            let first = self.flat.unit[pc] == 0;
            let there = self
                .guess(o)
                .or(self.peek.get(o as usize).filter(|_| first));
            let Some(V::Obj(id)) = there.map(|v| v.get()) else {
                return None;
            };
            match &self.vm.heap.objs.get(id.0 as usize)?.kind {
                Kind::Typed(t) => t.elem,
                _ => return None,
            }
        };
        (!e.is_big() && e != Elem::F16).then_some(e)
    }

    fn get_at(&mut self, pc: usize, d: R, o: R, k: R) {
        let array = self.maybe(o, Ty::Obj) && self.maybe(k, Ty::Num);
        let words = matches!(self.guess(o).map(|v| v.get()), Some(V::Str(_)))
            || matches!(self.guess(k).map(|v| v.get()), Some(V::Str(_)));
        if self.hint(pc, LONG) || !(array || self.hint(pc, TEXT)) {
            return self.heavy(pc);
        }
        if self.hint(pc, TEXT) {
            if !array || words || !self.st.regs[o as usize].m {
                return self.light(pc);
            }
            // Most often there is an element.
            let (other, back) = (self.a.label(), self.a.label());
            if self.ty(o) != Ty::Obj || !self.ty(k).numeric() {
                return self.light(pc);
            }
            // A hole in an array gives `undefined` when neither the array's
            // prototype nor `Object.prototype` has numbered properties; both
            // can only change together with the epoch.
            let shape = self.vm.heap.array_shape;
            if shape != u32::MAX && self.vm.plain_index() {
                let (hole, copy) = (self.a.label(), self.a.label());
                self.element_or_hole(o, k, None, Some(other), Some(hole));
                self.a.jump(copy);
                self.a.bind(hole);
                let g = self.object_of(o, S2);
                self.a.cmp_mem_imm(g, OBJ_SHAPE, shape as i32);
                self.a.jump_if(Cond::Ne, other);
                self.a
                    .cmp_mem_imm(VM, vm_epoch(), self.vm.heap.epoch as i32);
                self.a.jump_if(Cond::Ne, other);
                self.a
                    .imm(S2, &crate::value::UNDEFINED as *const Value as u64);
                self.a.bind(copy);
            } else {
                self.element(o, k, None, Some(other));
            }
            self.aside(other, back, pc, &[o, k]);
            self.copy_to(d, S2, 0);
            self.a.bind(back);
            return;
        }
        if let Some(e) = self.typed_hint(pc, o) {
            self.typed_element(o, k, e);
            let int = match e {
                Elem::U8 | Elem::U8C => Some(Width::U8),
                Elem::I8 => Some(Width::S8),
                Elem::I16 => Some(Width::S16),
                Elem::U16 => Some(Width::U16),
                Elem::I32 => Some(Width::W32),
                _ => None,
            };
            if let Some(w) = int {
                let g = self.int_for(d);
                self.a.load(w, g, S2, 0);
                self.have_int(d, g);
                return;
            }
            let f = self.float_for(d);
            match e {
                Elem::F32 | Elem::F64 => {
                    if e == Elem::F32 {
                        self.a.fload32(f, S2, 0);
                    } else {
                        self.a.fload(f, S2, 0);
                    }
                    // Any bits may be there: a NaN becomes the one, as a value
                    // can't hold the others (see `value.rs`).
                    let fine = self.a.label();
                    self.a.fjump(Rel::Eq, f, f, fine);
                    self.a.fimm(f, f64::NAN);
                    self.a.bind(fine);
                }
                _ => {
                    self.a.load(Width::W32, S0, S2, 0);
                    self.a.from_uint(f, S0);
                }
            }
            self.have_float(d, f);
            return;
        }
        self.element(o, k, None, None);
        if self.probably(pc, d) == Ty::Any {
            let l = self.leave(What::Element);
            self.jump_if_empty(S2, 0, l);
        }
        self.fetch(pc, d, S2, 0);
    }

    fn set_at(&mut self, pc: usize, o: R, k: R, s: R) {
        if self.hint(pc, LONG) || !self.maybe(o, Ty::Obj) || !self.maybe(k, Ty::Num) {
            return self.heavy(pc);
        }
        if let Some(e) = self.typed_hint(pc, o) {
            if !self.maybe(s, Ty::Num) {
                return self.heavy(pc);
            }
            match e {
                Elem::F32 | Elem::F64 | Elem::U8C => {
                    let f = self.float(s, X0);
                    // Finding the element uses X0 and X1.
                    let f = if f == X0 {
                        self.a.fstore(X0, VM, jit_spare());
                        None
                    } else {
                        Some(f)
                    };
                    self.typed_element(o, k, e);
                    let f = f.unwrap_or_else(|| {
                        self.a.fload(X0, VM, jit_spare());
                        X0
                    });
                    match e {
                        Elem::F32 => self.a.fstore32(f, S2, 0),
                        Elem::F64 => self.a.fstore(f, S2, 0),
                        _ => {
                            self.a.to_byte(S0, f);
                            self.a.store(Width::U8, S0, S2, 0);
                        }
                    }
                }
                _ => {
                    // Not leaving once the value is there: guard it first.
                    if self.ty(s) != Ty::Int {
                        self.float(s, X0);
                    }
                    self.typed_element(o, k, e);
                    let g = self.bits32(s, S0);
                    let w = match e.size() {
                        1 => Width::U8,
                        2 => Width::U16,
                        _ => Width::W32,
                    };
                    self.a.store(w, g, S2, 0);
                }
            }
            return;
        }
        if self.hint(pc, APPEND) {
            let (other, back) = (self.a.label(), self.a.label());
            self.element(o, k, Some(s), Some(other));
            self.aside(other, back, pc, &[o, k, s]);
            self.store_to(s, S2, 0, true);
            self.a.bind(back);
            return;
        }
        self.element(o, k, Some(s), None);
        self.store_to(s, S2, 0, true);
    }

    // ---- variables in memory ----

    /// The address of a variable that inner functions use, in S2.
    fn variable(&mut self, depth: u16, n: u32, write: Option<R>) -> i32 {
        let unit = self.unit_at(self.now);
        if unit.depth > 0 {
            // It is known which scope that is.
            let mut env = unit.env;
            for _ in 0..depth {
                env = self.vm.heap.envs[env as usize].parent;
            }
            self.a.load(Width::W64, S1, VM, vm_envs());
            self.a.imm(S2, env as u64);
            self.a.index(S2, S1, S2, 5);
            if let Some(s) = write {
                self.note_scope(S2, s);
            }
            self.a.load(Width::W64, S2, S2, env_vals());
            return n as i32 * VS;
        }
        self.a.load(Width::W32, S2, FRAME, frame_env());
        self.a.load(Width::W64, S1, VM, vm_envs());
        for _ in 0..depth {
            self.a.index(S2, S1, S2, 5);
            self.a.load(Width::W32, S2, S2, ENV_PARENT);
        }
        self.a.index(S2, S1, S2, 5);
        if let Some(s) = write {
            self.note_scope(S2, s);
        }
        self.a.load(Width::W64, S2, S2, env_vals());
        n as i32 * VS
    }

    /// The address of a global variable in S2, if it is known where it is.
    fn global(&mut self, ic: u32, write: Option<R>) -> bool {
        let c = self.here().caches[ic as usize].get();
        if c.holder == LEXICAL {
            if self.vm.lexical[c.slot as usize].1.is_empty() {
                return false;
            }
            self.a.load(Width::W64, S2, VM, vm_lexical());
            self.a
                .add64_imm(S2, S2, c.slot as i32 * LEXICAL_SIZE + LEXICAL_VALUE);
            return true;
        }
        let g = self.vm.heap.obj(self.vm.global);
        if c.shape != g.shape || c.epoch != self.vm.lexical.len() as u32 {
            return false;
        }
        let l = self.leave(What::Global);
        self.known_object(self.vm.global.0, S2);
        self.a.cmp_mem_imm(S2, OBJ_SHAPE, c.shape as i32);
        self.a.jump_if(Cond::Ne, l);
        self.a.cmp_mem_imm(VM, vm_lexical_len(), c.epoch as i32);
        self.a.jump_if(Cond::Ne, l);
        if let Some(s) = write {
            self.note(S2, None, s);
        }
        self.slot_known(S2, S2, c.slot);
        true
    }
}

// ---- the instructions ----

/// The second operand of a calculation.
#[derive(Clone, Copy)]
enum By {
    R(R),
    V(i32),
}

impl Comp<'_> {
    /// Where a function begins: S0 says how many arguments there are.
    /// Parameters without one are undefined.
    fn enter(&mut self) {
        let (done, go) = (self.a.label(), self.a.label());
        if self.code.extra {
            let few = self.a.label();
            self.a.cmp32_imm(S0, self.code.params as i32 + 1);
            self.a.jump_if(Cond::Below, few);
            self.a.mov(S3, FRAME);
            self.aid(Aid::Extra);
            self.a.jump(go);
            self.a.bind(few);
        }
        for p in (1..=self.code.params as i32).rev() {
            self.a.cmp32_imm(S0, p);
            self.a.jump_if(Cond::AboveEq, done);
            let r = p as R;
            self.drop_at(REGS, slot(r));
            self.store_other(LO_UNDEFINED, REGS, slot(r));
        }
        self.a.bind(done);
        self.a.bind(go);
        // A loop may begin right here, and expect to find things in homes.
        self.st = State {
            regs: vec![ANY; self.st.regs.len()],
            epoch: false,
        };
        self.now = 0;
        self.convert(0, Why::Enter);
        self.a.jump(self.labels[0]);
    }

    fn op(&mut self, pc: usize, op: Op) {
        use Op::*;
        if self.flat.enters[pc] != 0 {
            return self.step_in(pc, op, self.flat.enters[pc] as usize);
        }
        if let Some(p) = self.passed(pc) {
            let at = self.flat.pc[pc];
            if at == p.made || at == p.moved {
                // Not made: the arguments are passed on from where they are.
                return;
            }
            if at == p.call {
                return self.pass_call(pc, op);
            }
        }
        match op {
            Move { d, s } => self.copy(d, s),
            K { d, k } => self.constant(pc, d, k),
            Int { d, v } => {
                let g = self.int_for(d);
                if self.gh[d as usize] == NONE && self.fh[d as usize] != NONE {
                    let f = self.fh[d as usize];
                    self.a.fimm(f, v as f64);
                    self.have_float(d, f);
                    self.st.regs[d as usize].ty = Ty::Int;
                } else {
                    self.a.imm(g, v as u32 as u64);
                    self.have_int(d, g);
                }
            }
            Undef { d } => self.have_tag(d, Ty::Undef),
            Null { d } => self.have_tag(d, Ty::Null),
            Bool { d, v } => {
                if !self.st.regs[d as usize].clean {
                    self.scrub(d);
                }
                self.store_other(LO_FALSE + v as i32, REGS, slot(d));
                self.have(d, Ty::Bool);
            }
            Clear { a, b } => {
                for r in a..b {
                    self.have_tag(r, Ty::Undef);
                }
            }

            GetEnv { d, depth, slot } => {
                let off = self.variable(depth, slot, None);
                self.fetch(pc, d, S2, off);
            }
            GetEnvChecked { d, depth, slot } => {
                let off = self.variable(depth, slot, None);
                if !self.used_as_number(pc, d) {
                    let l = self.leave(What::Op);
                    self.jump_if_empty(S2, off, l);
                }
                self.fetch(pc, d, S2, off);
            }
            SetEnv { s, depth, slot } => {
                let off = self.variable(depth, slot, Some(s));
                self.store_to(s, S2, off, true);
            }
            Check { s, .. } => {
                if self.ty(s) == Ty::Any {
                    let l = self.leave(What::Op);
                    self.jump_if_empty(REGS, slot(s), l);
                }
            }
            GetGlobal { d, ic } => {
                if self.hint(pc, LONG) {
                    self.heavy(pc);
                } else if self.global(ic, None) {
                    self.fetch(pc, d, S2, 0);
                } else {
                    self.unknown();
                }
            }
            SetGlobal { s, ic } => {
                if self.hint(pc, LONG) {
                    self.heavy(pc);
                } else if self.global(ic, Some(s)) {
                    self.store_to(s, S2, 0, true);
                } else {
                    self.unknown();
                }
            }

            Get { d, o, ic } => self.get(pc, d, o, ic),
            Set { o, s, ic } => self.set(pc, o, s, ic),
            Length { d, o, ic } => self.length(pc, d, o, ic),
            GetAt { d, o, k } => self.get_at(pc, d, o, k),
            GetPrivate { d, o, k } => self.get_private(pc, d, o, k),
            SetPrivate { o, k, s } => self.set_private(pc, o, k, s, false),
            AddPrivate { o, k, s }
            | AddPrivateMethod {
                o,
                k,
                f: s,
                kind: 0,
            } => self.set_private(pc, o, k, s, true),
            SetAt { o, k, s } => self.set_at(pc, o, k, s),

            NewObject { d, room } => self.new_object(pc, d, room),
            NewArray { d, room } => self.new_array(pc, d, room),
            Push { a, s } => self.push(pc, a, s),
            Closure { d, .. } => {
                self.light(pc);
                self.have(d, Ty::Obj);
            }
            PushEnv { vars, total } => self.push_env(pc, vars as i32, total as i32),
            PopEnv { n: n @ 0..=3 } => {
                self.a.load(Width::W32, S0, FRAME, frame_env());
                for _ in 0..n {
                    self.a.load(Width::W64, S3, VM, vm_envs());
                    self.a.index(S2, S3, S0, 5);
                    self.a.load(Width::W32, S0, S2, ENV_PARENT);
                }
                self.a.store(Width::W32, S0, FRAME, frame_env());
            }
            PopEnv { .. } | CloneEnv => self.light(pc),
            SaveEnv { d } => {
                if !self.st.regs[d as usize].clean {
                    self.scrub(d);
                }
                self.a.load(Width::W32, S0, FRAME, frame_env());
                self.store_tagged(tag::ENV, S0, REGS, slot(d));
                self.have(d, Ty::Any);
                self.st.regs[d as usize].clean = true;
            }
            RestoreEnv { s } => {
                let l = self.leave(What::Op);
                self.a.cmp_mem_imm(REGS, slot(s) + 4, HI_ENV);
                self.a.jump_if(Cond::Ne, l);
                self.a.load(Width::W32, S0, REGS, slot(s));
                self.a.store(Width::W32, S0, FRAME, frame_env());
            }
            Iter { d, s } if !self.hint(pc, LONG) && self.is_list(s) => {
                let g = self.object_of(s, S2);
                let (shape, known) = (self.vm.heap.array_shape, self.st.regs[s as usize]);
                let l = self.leave(What::Guess);
                if known.shape != shape {
                    self.a.cmp_mem_imm(g, OBJ_SHAPE, shape as i32);
                    self.a.jump_if(Cond::Ne, l);
                    self.st.regs[s as usize].shape = shape;
                }
                const BOTH: u8 = PLAIN | LIST;
                if known.plain & BOTH != BOTH {
                    self.a.load(Width::U16, S0, g, OBJ_FLAGS);
                    let bits = (flag::ARRAY | flag::EXOTIC) as i32;
                    self.a.op32_imm(Alu::And, S0, S0, bits);
                    self.a.cmp32_imm(S0, flag::ARRAY as i32);
                    self.a.jump_if(Cond::Ne, l);
                    self.st.regs[s as usize].plain |= BOTH;
                }
                if !self.st.epoch {
                    self.look_epoch(l);
                }
                self.copy(d, s);
                self.op(pc, Int { d: d + 1, v: 0 });
                self.op(pc, Bool { d: d + 2, v: false });
            }
            Close { it, .. } if !self.hint(pc, LONG) => {
                // With an array there is nothing to close.
                self.spill_all(pc);
                let (slow, done) = (self.a.label(), self.a.label());
                self.a.cmp_mem_imm(REGS, slot(it + 1) + 4, HI_OTHER);
                self.a.jump_if(Cond::AboveEq, slow);
                self.store_other(LO_TRUE, REGS, slot(it + 2));
                self.a.jump(done);
                self.a.bind(slow);
                self.heavy(pc);
                self.a.bind(done);
            }
            GetFields { d, class } => {
                let g = self.object_of(class, S2);
                let l = self.leave(What::Op);
                self.a.load(Width::U8, S0, g, OBJ_KIND);
                self.a.cmp32_imm(S0, KIND_FUNCTION as i32);
                self.a.jump_if(Cond::Ne, l);
                self.a.load(Width::W64, S2, g, OBJ_KIND + 8);
                self.maybe_object(d, S2, closure_fields());
            }
            NewTarget { d } if self.unit_at(pc).depth > 0 => match self.unit_at(pc).target {
                Some(t) => self.have_object(d, t.0),
                None => self.have_tag(d, Ty::Undef),
            },
            Itself { d } if self.unit_at(pc).depth > 0 => {
                let f = self.unit_at(pc).func;
                self.have_object(d, f);
            }
            NewTarget { d } => self.maybe_object(d, FRAME, frame_target()),
            SuperClass { d, f } => {
                let parent = self.guess_object(f).and_then(|x| {
                    let p = self.vm.heap.proto_of_shape(x.shape)?;
                    (x.flags & (flag::DICT | flag::EXOTIC) == 0).then_some((x.shape, p))
                });
                let Some((shape, parent)) = parent.filter(|_| !self.hint(pc, MANY)) else {
                    return self.heavy(pc);
                };
                let g = self.object_of(f, S2);
                let l = self.leave(What::Shape);
                self.a.cmp_mem_imm(g, OBJ_SHAPE, shape as i32);
                self.a.jump_if(Cond::Ne, l);
                self.have_object(d, parent.0);
            }
            CheckUnset { s } => {
                let l = self.leave(What::Op);
                self.a.cmp_mem_imm(REGS, slot(s), LO_EMPTY);
                self.a.jump_if(Cond::Ne, l);
                self.a.cmp_mem_imm(REGS, slot(s) + 4, HI_OTHER);
                self.a.jump_if(Cond::Ne, l);
            }
            RetThis { s, this } => match self.ty(s) {
                Ty::Obj => self.ret(Some(s)),
                _ => {
                    if self.ty(s) != Ty::Undef {
                        let l = self.leave(What::Op);
                        self.guard(s, Ty::Undef, l);
                    }
                    let l = self.leave(What::Op);
                    if self.ty(this) != Ty::Obj {
                        self.guard(this, Ty::Obj, l);
                    }
                    self.ret(Some(this));
                }
            },
            Args { d, .. } => {
                self.light(pc);
                self.have(d, Ty::Obj);
            }
            TypeOf { d, s } => self.type_of(d, s),
            InstanceOf { d, a, b } if !self.hint(pc, LONG) => {
                if self.instance(pc, d, a, b) {
                    return self.have(d, Ty::Bool);
                }
                self.light(pc);
                self.have(d, Ty::Bool);
            }
            Empty { d } => {
                if !self.st.regs[d as usize].clean {
                    self.scrub(d);
                }
                self.store_other(LO_EMPTY, REGS, slot(d));
                self.have(d, Ty::Any);
                self.st.regs[d as usize].clean = true;
            }
            CheckObject { s } if self.ty(s) == Ty::Obj => {}
            NeedObject { s } | NeedBase { s } => match self.ty(s) {
                Ty::Any => {
                    let (l, not) = (self.leave(What::Op), self.a.label());
                    self.a.cmp_mem_imm(REGS, slot(s) + 4, HI_OTHER);
                    self.a.jump_if(Cond::Ne, not);
                    self.a.cmp_mem_imm(REGS, slot(s), LO_NULL);
                    self.a.jump_if(Cond::BelowEq, l);
                    self.a.bind(not);
                }
                Ty::Undef | Ty::Null => self.heavy(pc),
                _ => {}
            },
            ToKey { d, s } if !self.hint(pc, LONG) => {
                let number = matches!(self.guess(s).map(|v| v.get()), Some(V::Num(_)) | None);
                if self.maybe(s, Ty::Num) && number && !self.hint(pc, GENERAL) {
                    if !self.ty(s).numeric() {
                        let l = self.leave(What::Guess);
                        self.guard(s, Ty::Num, l);
                    }
                    self.copy(d, s);
                } else {
                    self.light(pc);
                }
            }
            Text { d, .. } | ToText { d, .. } if !self.hint(pc, LONG) => {
                self.light(pc);
                self.have(d, Ty::Str);
            }
            Define { o, s, ic } => {
                let c = self.here().caches[ic as usize].get();
                if self.hint(pc, LONG) {
                    return self.heavy(pc);
                }
                if c.holder != ADD || c.shape == u32::MAX {
                    return self.unknown();
                }
                let g = self.object_of(o, S2);
                if self.st.regs[o as usize].shape != c.shape {
                    let l = self.leave(What::Shape);
                    self.a.cmp_mem_imm(g, OBJ_SHAPE, c.shape as i32);
                    self.a.jump_if(Cond::Ne, l);
                }
                self.note(g, Some(o), s);
                self.add_property(g, o, s, &c, false);
                self.st.regs[o as usize].shape = c.slot;
            }
            Itself { d } => {
                self.a.load(Width::W32, S0, FRAME, frame_func());
                let l = self.leave(What::Op);
                self.a.cmp32_imm(S0, -1);
                self.a.jump_if(Cond::Eq, l);
                self.have_object_in(d, S0);
            }

            Call { d, base, n } => self.call(pc, d, base, n),
            New { d, base, n } => {
                if self.new_list(pc, d, base, n) {
                    return;
                }
                let target = match self.guess(base).map(|v| v.get()) {
                    Some(V::Obj(id)) => Some((id, base)),
                    _ => None,
                };
                self.construct(pc, d, base, n, target, new_address());
            }
            Super { d, base, n, nt } => {
                let target = match self.guess(nt).map(|v| v.get()) {
                    Some(V::Obj(id)) => Some((id, nt)),
                    _ => None,
                };
                self.construct(pc, d, base, n, target, above_address());
            }
            Ret { s } => self.ret(Some(s)),
            RetUndef => self.ret(None),

            Add { d, a, b } => self.math(pc, Alu::Add, d, a, By::R(b)),
            Sub { d, a, b } => self.math(pc, Alu::Sub, d, a, By::R(b)),
            Mul { d, a, b } => self.math(pc, Alu::Mul, d, a, By::R(b)),
            AddI { d, a, v } | AddN { d, a, v } => self.math(pc, Alu::Add, d, a, By::V(v)),
            MulI { d, a, v } => self.math(pc, Alu::Mul, d, a, By::V(v)),
            Inc { d, s } => self.math(pc, Alu::Add, d, s, By::V(1)),
            Dec { d, s } => self.math(pc, Alu::Sub, d, s, By::V(1)),
            PostInc { d, s } | PostDec { d, s } => {
                if self.hint(pc, LONG) || !self.maybe(s, Ty::Num) {
                    return self.heavy(pc);
                }
                if !self.ty(s).numeric() {
                    let l = self.leave(What::Op);
                    self.guard(s, Ty::Num, l);
                }
                if d == s {
                    return;
                }
                // The new value first: that may leave.
                let up = matches!(op, PostInc { .. });
                let v = if up { 1 } else { -1 };
                if self.ty(s) == Ty::Int && !self.hint(pc, WIDE) {
                    let g = self.int(s, S1);
                    let l = self.leave(What::Wide);
                    self.a.op32_imm_checked(Alu::Add, S2, g, v, l);
                    self.have_int(d, g);
                    self.have_int(s, S2);
                } else {
                    let f = self.float(s, X1);
                    let to = self.float_for(d);
                    self.a.fmov(to, f);
                    self.have_float(d, to);
                    let f = self.float(s, X1);
                    self.a.fimm(X0, v as f64);
                    let to = self.fh[s as usize];
                    let to = if to == NONE { X0 } else { to };
                    if to == X0 {
                        self.a.fop(Fop::Add, X0, X0, f);
                    } else {
                        self.a.fop(Fop::Add, to, f, X0);
                    }
                    self.have_float(s, to);
                }
            }
            Neg { d, s } => {
                if self.hint(pc, LONG) || !self.maybe(s, Ty::Num) {
                    return self.heavy(pc);
                }
                let f = self.float(s, X1);
                let to = self.float_for(d);
                let to = if to == X0 { X1 } else { to };
                self.a.fneg(to, f);
                self.have_float(d, to);
            }
            ToNumeric { d, s } | ToNumber { d, s } => {
                if self.hint(pc, LONG) || !self.maybe(s, Ty::Num) {
                    return self.heavy(pc);
                }
                if !self.ty(s).numeric() {
                    let l = self.leave(What::Op);
                    self.guard(s, Ty::Num, l);
                }
                self.copy(d, s);
            }
            Div { d, a, b } => {
                if self.long_way(pc, a, By::R(b)) {
                    return;
                }
                let (x, y) = (self.float(a, X0), self.float(b, X1));
                self.fmath(Fop::Div, d, x, y);
            }
            Mod { d, a, b } => self.rest(pc, d, a, b),

            BitAnd { d, a, b } => self.bits(pc, Alu::And, d, a, By::R(b)),
            BitOr { d, a, b } => self.bits(pc, Alu::Or, d, a, By::R(b)),
            BitXor { d, a, b } => self.bits(pc, Alu::Xor, d, a, By::R(b)),
            BitAndI { d, a, v } => self.bits(pc, Alu::And, d, a, By::V(v)),
            BitOrI { d, a, v } => self.bits(pc, Alu::Or, d, a, By::V(v)),
            BitNot { d, s } => self.bits(pc, Alu::Xor, d, s, By::V(-1)),
            Shl { d, a, b } => self.shift(pc, Sh::Left, d, a, By::R(b)),
            Shr { d, a, b } => self.shift(pc, Sh::Signed, d, a, By::R(b)),
            UShr { d, a, b } => self.shift(pc, Sh::Right, d, a, By::R(b)),
            ShlI { d, a, v } => self.shift(pc, Sh::Left, d, a, By::V(v)),
            ShrI { d, a, v } => self.shift(pc, Sh::Signed, d, a, By::V(v)),
            UShrI { d, a, v } => self.shift(pc, Sh::Right, d, a, By::V(v)),

            Lt { d, a, b } => self.compare(pc, Rel::Lt, d, a, b),
            Le { d, a, b } => self.compare(pc, Rel::Le, d, a, b),
            Gt { d, a, b } => self.compare(pc, Rel::Gt, d, a, b),
            Ge { d, a, b } => self.compare(pc, Rel::Ge, d, a, b),
            SEq { d, a, b } | SNe { d, a, b } => {
                let (yes, done) = (self.a.label(), self.a.label());
                self.same(a, b, yes);
                let not = matches!(op, SNe { .. });
                self.a.imm(S0, not as u64);
                self.a.jump(done);
                self.a.bind(yes);
                self.a.imm(S0, !not as u64);
                self.a.bind(done);
                self.have_bool(d, S0);
            }
            Not { d, s } => {
                let (yes, done) = (self.a.label(), self.a.label());
                self.truthy(s, yes);
                self.a.imm(S0, 1);
                self.a.jump(done);
                self.a.bind(yes);
                self.a.imm(S0, 0);
                self.a.bind(done);
                self.have_bool(d, S0);
            }

            Jump { .. } => {}
            JTrue { s, t } => {
                let l = self.edge(t as usize);
                self.truthy(s, l);
            }
            JFalse { s, t } => {
                let l = self.edge(t as usize);
                let yes = self.a.label();
                self.truthy(s, yes);
                self.a.jump(l);
                self.a.bind(yes);
            }
            JNullish { s, t } => self.tagged(s, &[Ty::Undef, Ty::Null], t),
            JNotNullish { s, t } => self.not_tagged(s, &[Ty::Undef, Ty::Null], t),
            JUndef { s, t } => self.tagged(s, &[Ty::Undef], t),
            JNotUndef { s, t } => self.not_tagged(s, &[Ty::Undef], t),
            JNull { s, t } => self.tagged(s, &[Ty::Null], t),
            JNotNull { s, t } => self.not_tagged(s, &[Ty::Null], t),
            JLt { a, b, t } => self.branch(pc, Rel::Lt, a, By::R(b), t),
            JLe { a, b, t } => self.branch(pc, Rel::Le, a, By::R(b), t),
            JGt { a, b, t } => self.branch(pc, Rel::Gt, a, By::R(b), t),
            JGe { a, b, t } => self.branch(pc, Rel::Ge, a, By::R(b), t),
            JNotLt { a, b, t } => self.branch(pc, Rel::NotLt, a, By::R(b), t),
            JNotLe { a, b, t } => self.branch(pc, Rel::NotLe, a, By::R(b), t),
            JNotGt { a, b, t } => self.branch(pc, Rel::NotGt, a, By::R(b), t),
            JNotGe { a, b, t } => self.branch(pc, Rel::NotGe, a, By::R(b), t),
            JLtI { a, v, t } => self.branch(pc, Rel::Lt, a, By::V(v as i32), t),
            JLeI { a, v, t } => self.branch(pc, Rel::Le, a, By::V(v as i32), t),
            JGtI { a, v, t } => self.branch(pc, Rel::Gt, a, By::V(v as i32), t),
            JGeI { a, v, t } => self.branch(pc, Rel::Ge, a, By::V(v as i32), t),
            JNotLtI { a, v, t } => self.branch(pc, Rel::NotLt, a, By::V(v as i32), t),
            JNotLeI { a, v, t } => self.branch(pc, Rel::NotLe, a, By::V(v as i32), t),
            JNotGtI { a, v, t } => self.branch(pc, Rel::NotGt, a, By::V(v as i32), t),
            JNotGeI { a, v, t } => self.branch(pc, Rel::NotGe, a, By::V(v as i32), t),
            JEqI { a, v, t } => self.branch(pc, Rel::Eq, a, By::V(v as i32), t),
            JNeI { a, v, t } => self.branch(pc, Rel::Ne, a, By::V(v as i32), t),
            JSEqI { a, v, t } => {
                if self.ty(a) == Ty::Any {
                    let (l, no) = (self.edge(t as usize), self.a.label());
                    self.is_small(a, v, l, no);
                    self.a.bind(no);
                } else if self.ty(a).numeric() {
                    self.branch(pc, Rel::Eq, a, By::V(v as i32), t);
                }
            }
            JSNeI { a, v, t } => {
                if self.ty(a) == Ty::Any {
                    let (l, yes) = (self.edge(t as usize), self.a.label());
                    self.is_small(a, v, yes, l);
                    self.a.bind(yes);
                } else if self.ty(a).numeric() {
                    self.branch(pc, Rel::Ne, a, By::V(v as i32), t);
                } else {
                    let l = self.edge(t as usize);
                    self.a.jump(l);
                }
            }
            JSEq { a, b, t } => {
                let l = self.edge(t as usize);
                self.same(a, b, l);
            }
            JSNe { a, b, t } => {
                let (l, yes) = (self.edge(t as usize), self.a.label());
                self.same(a, b, yes);
                self.a.jump(l);
                self.a.bind(yes);
            }
            JEq { a, b, t } | JNe { a, b, t } => {
                let not = matches!(op, JNe { .. });
                if self.ty(a).numeric() && self.ty(b).numeric() {
                    let r = if not { Rel::Ne } else { Rel::Eq };
                    self.branch(pc, r, a, By::R(b), t);
                } else if self.hint(pc, LONG) {
                    self.heavy_jump(pc, t);
                } else {
                    let (l, end) = (self.edge(t as usize), self.a.label());
                    if not {
                        self.equal(a, b, end);
                        self.a.jump(l);
                    } else {
                        self.equal(a, b, l);
                    }
                    self.a.bind(end);
                }
            }
            Eq { d, a, b } | Ne { d, a, b } if !self.hint(pc, LONG) => {
                let not = matches!(op, Ne { .. });
                let (yes, done) = (self.a.label(), self.a.label());
                self.equal(a, b, yes);
                self.a.imm(S0, not as u64);
                self.a.jump(done);
                self.a.bind(yes);
                self.a.imm(S0, !not as u64);
                self.a.bind(done);
                self.have_bool(d, S0);
            }
            Step { it, d, t, .. } => self.step(pc, it, d, t),
            _ => match flow::target(op) {
                Some(t) => self.heavy_jump(pc, t as crate::code::At),
                None => self.heavy(pc),
            },
        }
    }

    fn heavy_jump(&mut self, pc: usize, t: crate::code::At) {
        self.heavy(pc);
        let l = self.edge(t as usize);
        self.a.cmp32_imm(S0, 1);
        self.a.jump_if(Cond::Eq, l);
    }

    /// The next value of an iterator, which most often goes through an array.
    fn step(&mut self, pc: usize, it: R, d: R, t: crate::code::At) {
        let slow = self.a.label();
        if self.maybe(it, Ty::Obj) && self.maybe(it + 1, Ty::Num) && !self.hint(pc, LONG) {
            let before = self.st.clone();
            for (r, ty) in [(it, Ty::Obj), (it + 1, Ty::Num), (it + 2, Ty::Bool)] {
                if self.ty(r) == Ty::Any {
                    self.jump_unless(REGS, slot(r), ty, slow);
                    let s = &mut self.st.regs[r as usize];
                    (s.ty, s.clean) = (ty, true);
                }
            }
            self.a.cmp_mem_imm(REGS, slot(it + 2), LO_FALSE);
            self.a.jump_if(Cond::Ne, slow);
            let f = self.number_in(it + 1, X0);
            self.a.to_int32(S1, f, slow);
            self.address(it, S2);
            self.a.load(Width::W64, S0, S2, obj_elems_len());
            self.a.cmp32(S1, S0);
            self.a.jump_if(Cond::AboveEq, slow);
            self.a.load(Width::W64, S3, S2, obj_elems());
            self.a.index(S2, S3, S1, 3);
            self.jump_if_empty(S2, 0, slow);
            self.a.op32_imm(Alu::Add, S1, S1, 1);
            self.spill(it + 1);
            self.a.from_int(X0, S1);
            self.a.fstore(X0, REGS, slot(it + 1));
            self.have(it + 1, Ty::Int);
            self.copy_to(d, S2, 0);
            self.side = true;
            self.go(pc + 1, None);
            self.side = false;
            self.st = before;
            self.a.bind(slow);
        }
        self.heavy_jump(pc, t);
    }

    /// `d = s`
    fn copy(&mut self, d: R, s: R) {
        if d == s {
            return;
        }
        let from = self.st.regs[s as usize];
        match from.ty {
            Ty::Num => {
                let f = self.float(s, X0);
                self.have_float(d, f);
            }
            Ty::Int => {
                if from.hg || self.gh[d as usize] != NONE {
                    let g = self.int(s, S0);
                    self.have_int(d, g);
                } else {
                    let f = self.float(s, X0);
                    self.have_float(d, f);
                    self.st.regs[d as usize].ty = Ty::Int;
                }
            }
            Ty::Undef | Ty::Null => self.have_tag(d, from.ty),
            Ty::Bool | Ty::Obj | Ty::Str => {
                self.a.load(Width::W64, S1, REGS, slot(s));
                if from.ty == Ty::Str {
                    self.a.mov(S0, S1);
                    self.untag(S0);
                    self.a.count(S0, COUNT_AT, true);
                }
                if !self.st.regs[d as usize].clean {
                    self.scrub(d);
                }
                self.a.store(Width::W64, S1, REGS, slot(d));
                self.have(d, from.ty);
                let to = &mut self.st.regs[d as usize];
                (to.shape, to.plain) = (from.shape, from.plain);
                if from.addr && self.gh[d as usize] != NONE {
                    self.a.mov(self.gh[d as usize], self.gh[s as usize]);
                    self.st.regs[d as usize].addr = true;
                }
            }
            Ty::Any => self.copy_to(d, REGS, slot(s)),
        }
    }

    fn constant(&mut self, pc: usize, d: R, k: u32) {
        let code = self.unit_at(pc).code.clone();
        let s = match &code.constants[k as usize] {
            Constant::Num(v) => {
                let v = *v;
                let whole = v as i32 as f64 == v && (v != 0.0 || v.is_sign_positive());
                if whole && self.gh[d as usize] != NONE {
                    let g = self.int_for(d);
                    self.a.imm(g, v as i32 as u32 as u64);
                    self.have_int(d, g);
                } else {
                    let f = self.float_for(d);
                    self.a.fimm(f, v);
                    self.have_float(d, f);
                    if whole {
                        self.st.regs[d as usize].ty = Ty::Int;
                    }
                }
                return;
            }
            Constant::Name(a) => self.vm.heap.atoms.str(*a),
            Constant::Str(s) => s,
            _ => return self.heavy(pc),
        };
        // The text belongs to the code or the list of names, so it stays.
        self.a.imm(S1, text_value(s));
        self.a.mov(S0, S1);
        self.untag(S0);
        self.a.count(S0, COUNT_AT, true);
        if !self.st.regs[d as usize].clean {
            self.scrub(d);
        }
        self.a.store(Width::W64, S1, REGS, slot(d));
        self.have(d, Ty::Str);
    }

    /// Whether it is probably a string that something is asked of.
    fn is_text(&self, pc: usize, o: R) -> bool {
        if self.hint(pc, THINGS) {
            return self.ty(o) == Ty::Str;
        }
        self.hint(pc, TEXT)
            || self.ty(o) == Ty::Str
            || (self.ty(o) == Ty::Any && matches!(self.guess(o).map(|v| v.get()), Some(V::Str(_))))
    }
    /// There were both objects and texts.
    fn is_mixed(&self, pc: usize, o: R) -> bool {
        self.ty(o) == Ty::Any && self.hint(pc, THINGS) && self.hint(pc, TEXT)
    }

    fn length(&mut self, pc: usize, d: R, o: R, ic: u32) {
        if self.is_mixed(pc, o) && self.st.regs[o as usize].m && !self.hint(pc, LONG) {
            let (list, done) = (self.a.label(), self.a.label());
            self.jump_unless(REGS, slot(o), Ty::Str, list);
            self.a.load(Width::W64, S1, REGS, slot(o));
            self.untag(S1);
            self.a.load(Width::W32, S0, S1, text_length());
            self.a.jump(done);
            self.a.bind(list);
            let before = self.st.regs[o as usize];
            let l = self.leave(What::Op);
            self.guard(o, Ty::Obj, l);
            self.address(o, S2);
            self.list_length(S2);
            self.a.bind(done);
            self.st.regs[o as usize] = before;
            return self.have_length(d);
        }
        if self.hint(pc, LONG) {
            return self.heavy(pc);
        }
        if self.is_text(pc, o) && self.maybe(o, Ty::Str) {
            if self.ty(o) != Ty::Str {
                let l = self.leave(What::Text);
                self.guard(o, Ty::Str, l);
            }
            self.a.load(Width::W64, S1, REGS, slot(o));
            self.untag(S1);
            self.a.load(Width::W32, S0, S1, text_length());
        } else if self.maybe(o, Ty::Obj) && !self.all_seen(ic).is_empty() {
            let mut typed = self.all_seen(ic);
            typed.retain(|c| c.holder == TYPED);
            if typed.is_empty() {
                return self.get(pc, d, o, ic);
            }
            self.typed_length(o, &typed);
        } else if self.maybe(o, Ty::Obj) {
            let g = self.object_of(o, S2);
            self.list_length(g);
        } else {
            return self.heavy(pc);
        }
        self.have_length(d);
    }

    /// How long the array at `g` is, in S0. Leaves if it isn't one.
    fn list_length(&mut self, g: G) {
        let l = self.leave(What::Op);
        self.a.load(Width::U16, S0, g, OBJ_FLAGS);
        self.a
            .op32_imm(Alu::And, S0, S0, (flag::ARRAY | flag::SPARSE) as i32);
        self.a.cmp32_imm(S0, flag::ARRAY as i32);
        self.a.jump_if(Cond::Ne, l);
        self.a.load(Width::W32, S0, g, obj_elems_len());
    }

    fn have_length(&mut self, d: R) {
        // More than two thousand million don't fit in here.
        let l = self.leave(What::Op);
        self.a.cmp32_imm(S0, 0);
        self.a.jump_if(Cond::Lt, l);
        self.weigh(d, false);
        self.have_int(d, S0);
    }

    /// How long a typed array of one of these shapes is, in S0.
    fn typed_length(&mut self, o: R, shapes: &[Cache]) {
        let g = self.object_of(o, S2);
        let l = self.leave(What::Shape);
        let fine = self.a.label();
        for c in &shapes[1..] {
            self.a.cmp_mem_imm(g, OBJ_SHAPE, c.shape as i32);
            self.a.jump_if(Cond::Eq, fine);
        }
        self.a.cmp_mem_imm(g, OBJ_SHAPE, shapes[0].shape as i32);
        self.a.jump_if(Cond::Ne, l);
        self.a.bind(fine);
        if !self.st.epoch {
            self.look_epoch(l);
        }
        let l = self.leave(What::Op);
        self.a.load(Width::W64, S4, g, OBJ_KIND + 8);
        self.a.cmp_mem_imm(S4, typed_length(), 1);
        self.a.jump_if(Cond::Ne, l);
        self.a.load(Width::W64, S0, S4, typed_length() + 8);
        // Its memory must be one that can't shrink, and still be there.
        self.a.load(Width::W32, S2, S4, typed_buffer());
        self.a.load(Width::W64, S3, VM, vm_objs());
        self.a.object(S2, S3, S2);
        self.a.load(Width::W64, S3, S2, OBJ_KIND + 8);
        self.a.cmp_mem_imm(S3, buffer_max(), 0);
        self.a.jump_if(Cond::Ne, l);
        self.a.load(Width::U8, S3, S3, buffer_gone());
        self.a.cmp32_imm(S3, 0);
        self.a.jump_if(Cond::Ne, l);
    }

    // ---- calculating ----

    /// Whether these can't be numbers, or weren't before. Then it is done.
    fn long_way(&mut self, pc: usize, a: R, b: By) -> bool {
        let b = match b {
            By::R(b) => self.maybe(b, Ty::Num),
            By::V(_) => true,
        };
        if self.hint(pc, TEXT) && !self.hint(pc, LONG) {
            self.light(pc);
            return true;
        }
        if self.hint(pc, LONG) || !self.maybe(a, Ty::Num) || !b {
            self.heavy(pc);
            return true;
        }
        false
    }

    fn math(&mut self, pc: usize, op: Alu, d: R, a: R, b: By) {
        if self.long_way(pc, a, b) {
            return;
        }
        let whole = |c: &Self, r: R| c.ty(r) == Ty::Int;
        let ints = whole(self, a)
            && match b {
                By::R(b) => whole(self, b),
                By::V(_) => true,
            };
        if ints && !self.hint(pc, WIDE) {
            self.weigh(d, false);
            let x = self.int(a, S1);
            let l = self.leave(What::Wide);
            match b {
                By::R(b) => {
                    let y = self.int(b, S2);
                    self.a.op32_checked(op, S0, x, y, l);
                    if op == Alu::Mul {
                        // 0 from something below 0 would be minus zero.
                        let (at, back) = (self.a.label(), self.a.label());
                        self.a.cmp32_imm(S0, 0);
                        self.a.jump_if(Cond::Eq, at);
                        self.a.bind(back);
                        self.stubs.push(Stub::AnyMinus {
                            at,
                            back,
                            a: x,
                            b: y,
                            leave: l,
                        });
                    }
                }
                By::V(v) => {
                    self.a.op32_imm_checked(op, S0, x, v, l);
                    if op == Alu::Mul && v <= 0 {
                        self.a.cmp32_imm(S0, 0);
                        self.a.jump_if(Cond::Eq, l);
                    }
                }
            }
            self.have_int(d, S0);
            return;
        }
        let f = match op {
            Alu::Add => Fop::Add,
            Alu::Sub => Fop::Sub,
            _ => Fop::Mul,
        };
        let x = self.float(a, X0);
        let y = match b {
            By::R(b) => self.float(b, X1),
            By::V(v) => {
                self.a.fimm(X1, v as f64);
                X1
            }
        };
        self.fmath(f, d, x, y);
    }

    fn fmath(&mut self, op: Fop, d: R, x: F, y: F) {
        let to = self.float_for(d);
        // The second one must not be overwritten before it is used.
        let to = if to == y && to != x && matches!(op, Fop::Sub | Fop::Div) {
            X0
        } else {
            to
        };
        self.a.fop(op, to, x, y);
        self.have_float(d, to);
    }

    fn rest(&mut self, pc: usize, d: R, a: R, b: R) {
        if self.long_way(pc, a, By::R(b)) {
            return;
        }
        if self.ty(a) == Ty::Int && self.ty(b) == Ty::Int && !self.hint(pc, WIDE) {
            self.weigh(d, false);
            let x = self.int(a, S1);
            let y = self.int(b, S3);
            let l = self.leave(What::Wide);
            // Below 0 the rest can be minus zero.
            self.a.cmp32_imm(x, 0);
            self.a.jump_if(Cond::Lt, l);
            self.a.cmp32_imm(y, 0);
            self.a.jump_if(Cond::Le, l);
            self.a.rest32(S0, x, y);
            self.have_int(d, S0);
            return;
        }
        let x = self.float(a, X0);
        let y = self.float(b, X1);
        self.a.fmov(X0, x);
        self.a.fmov(X1, y);
        self.aid(Aid::Rest);
        self.weigh(d, true);
        self.have_float(d, X0);
    }

    fn bits(&mut self, pc: usize, op: Alu, d: R, a: R, b: By) {
        if self.long_way(pc, a, b) {
            return;
        }
        // Both must be numbers before anything is changed.
        if let By::R(b) = b {
            for r in [a, b] {
                if !self.ty(r).numeric() {
                    let l = self.leave(What::Op);
                    self.guard(r, Ty::Num, l);
                }
            }
        }
        let x = self.bits32(a, S1);
        match b {
            By::R(b) => {
                let y = self.bits32(b, S0);
                let to = self.int_for(d);
                self.a.op32(op, to, x, y);
                self.have_int(d, to);
            }
            By::V(v) => {
                let to = self.int_for(d);
                self.a.op32_imm(op, to, x, v);
                self.have_int(d, to);
            }
        }
    }

    fn shift(&mut self, pc: usize, op: Sh, d: R, a: R, b: By) {
        if self.long_way(pc, a, b) {
            return;
        }
        let large = match b {
            By::R(b) => {
                for r in [a, b] {
                    if !self.ty(r).numeric() {
                        let l = self.leave(What::Op);
                        self.guard(r, Ty::Num, l);
                    }
                }
                let x = self.bits32(a, S2);
                let y = self.bits32(b, S3);
                self.a.shift32(op, S0, x, y);
                true
            }
            By::V(v) => {
                let x = self.bits32(a, S1);
                self.a.shift32_imm(op, S0, x, v as u8 & 31);
                v & 31 == 0
            }
        };
        if op == Sh::Right && large {
            // Without a sign it can be more than 31 bits.
            if self.hint(pc, WIDE) {
                let f = self.float_for(d);
                self.a.from_uint(f, S0);
                self.have_float(d, f);
                return;
            }
            let l = self.leave(What::Wide);
            self.a.cmp32_imm(S0, 0);
            self.a.jump_if(Cond::Lt, l);
        }
        self.weigh(d, false);
        self.have_int(d, S0);
    }

    // ---- comparing ----

    fn ints(&self, a: R, b: By) -> bool {
        self.ty(a) == Ty::Int
            && match b {
                By::R(b) => self.ty(b) == Ty::Int,
                By::V(_) => true,
            }
    }

    fn compare(&mut self, pc: usize, r: Rel, d: R, a: R, b: R) {
        if self.long_way(pc, a, By::R(b)) {
            return;
        }
        if self.ints(a, By::R(b)) {
            let (x, y) = (self.int(a, S1), self.int(b, S2));
            self.a.cmp32(x, y);
            self.a.set_if(S0, r.cond());
        } else {
            let (x, y) = (self.float(a, X0), self.float(b, X1));
            self.a.fset(r, S0, x, y);
        }
        self.have_bool(d, S0);
    }

    fn branch(&mut self, pc: usize, r: Rel, a: R, b: By, t: crate::code::At) {
        let odd = match b {
            By::R(b) => !self.maybe(b, Ty::Num),
            By::V(_) => false,
        };
        if self.hint(pc, LONG) || !self.maybe(a, Ty::Num) || odd {
            return self.heavy_jump(pc, t);
        }
        if self.ints(a, b) {
            let x = self.int(a, S1);
            match b {
                By::R(b) => {
                    let y = self.int(b, S2);
                    let l = self.edge(t as usize);
                    self.a.cmp32(x, y);
                    self.a.jump_if(r.cond(), l);
                }
                By::V(v) => {
                    let l = self.edge(t as usize);
                    self.a.cmp32_imm(x, v);
                    self.a.jump_if(r.cond(), l);
                }
            }
            return;
        }
        let x = self.float(a, X0);
        let y = match b {
            By::R(b) => self.float(b, X1),
            By::V(v) => {
                self.a.fimm(X1, v as f64);
                X1
            }
        };
        let l = self.edge(t as usize);
        self.a.fjump(r, x, y, l);
    }

    /// On to `yes` if the value is this very number, else to `no`.
    fn is_small(&mut self, a: R, v: i16, yes: Label, no: Label) {
        self.jump_unless(REGS, slot(a), Ty::Num, no);
        self.a.fload(X0, REGS, slot(a));
        self.a.fimm(X1, v as f64);
        self.a.fjump(Rel::Eq, X0, X1, yes);
        self.a.jump(no);
    }

    /// Jump if the value is `undefined` or `null`, or one of them as `tys`
    /// says (`[Undef]`, `[Null]` or both).
    fn tagged(&mut self, s: R, tys: &[Ty], t: crate::code::At) {
        let ty = self.ty(s);
        if ty == Ty::Any {
            let l = self.edge(t as usize);
            let not = self.a.label();
            self.a.cmp_mem_imm(REGS, slot(s) + 4, HI_OTHER);
            self.a.jump_if(Cond::Ne, not);
            self.jump_if_low(s, tys, l);
            self.a.bind(not);
        } else if tys.contains(&ty) {
            let l = self.edge(t as usize);
            self.a.jump(l);
        }
    }

    fn not_tagged(&mut self, s: R, tys: &[Ty], t: crate::code::At) {
        let ty = self.ty(s);
        if ty == Ty::Any {
            let l = self.edge(t as usize);
            let is = self.a.label();
            self.a.cmp_mem_imm(REGS, slot(s) + 4, HI_OTHER);
            self.a.jump_if(Cond::Ne, l);
            self.jump_if_low(s, tys, is);
            self.a.jump(l);
            self.a.bind(is);
        } else if !tys.contains(&ty) {
            let l = self.edge(t as usize);
            self.a.jump(l);
        }
    }

    /// Of a value whose high half is `HI_OTHER`: jump if its low half says
    /// it is of one of these (`Undef`, `Null`).
    fn jump_if_low(&mut self, s: R, tys: &[Ty], l: Label) {
        match tys {
            [Ty::Undef] => {
                self.a.cmp_mem_imm(REGS, slot(s), LO_UNDEFINED);
                self.a.jump_if(Cond::Eq, l);
            }
            [Ty::Null] => {
                self.a.cmp_mem_imm(REGS, slot(s), LO_NULL);
                self.a.jump_if(Cond::Eq, l);
            }
            _ => {
                self.a.cmp_mem_imm(REGS, slot(s), LO_NULL);
                self.a.jump_if(Cond::BelowEq, l);
            }
        }
    }

    /// On to `yes` if the value counts as true. Changes nothing that is
    /// known.
    fn truthy(&mut self, s: R, yes: Label) {
        match self.ty(s) {
            Ty::Undef | Ty::Null => {}
            Ty::Obj => self.a.jump(yes),
            Ty::Bool => {
                self.a.cmp_mem_imm(REGS, slot(s), LO_TRUE);
                self.a.jump_if(Cond::Eq, yes);
            }
            Ty::Int if self.st.regs[s as usize].hg => {
                self.a.cmp32_imm(self.gh[s as usize], 0);
                self.a.jump_if(Cond::Ne, yes);
            }
            Ty::Int | Ty::Num => {
                let f = if self.st.regs[s as usize].hf {
                    self.fh[s as usize]
                } else {
                    self.a.fload(X0, REGS, slot(s));
                    X0
                };
                self.a.fimm(X1, 0.0);
                // Less or more than 0; NaN is neither.
                self.a.fjump(Rel::Lt, f, X1, yes);
                self.a.fjump(Rel::Gt, f, X1, yes);
            }
            Ty::Any | Ty::Str => {
                let (no, other) = (self.a.label(), self.a.label());
                self.a.load(Width::U16, S0, REGS, slot(s) + 6);
                self.a.cmp32_imm(S0, tag::OBJ as i32);
                self.a.jump_if(Cond::Eq, yes);
                self.a.cmp32_imm(S0, tag::OTHER as i32);
                self.a.jump_if(Cond::Ne, other);
                // `true`, or one of those that count as false.
                self.a.cmp_mem_imm(REGS, slot(s), LO_TRUE);
                self.a.jump_if(Cond::Eq, yes);
                self.a.jump(no);
                self.a.bind(other);
                self.a.add64_imm(ARGS[0], REGS, slot(s));
                self.aid(Aid::Truthy);
                self.a.cmp32_imm(S0, 0);
                self.a.jump_if(Cond::Ne, yes);
                self.a.bind(no);
            }
        }
    }

    /// `a === b`: on to `yes` if so. Changes nothing that is known.
    fn same(&mut self, a: R, b: R, yes: Label) {
        let (x, y) = (self.ty(a), self.ty(b));
        if x.numeric() && y.numeric() {
            if self.st.regs[a as usize].hg && self.st.regs[b as usize].hg {
                self.a.cmp32(self.gh[a as usize], self.gh[b as usize]);
                self.a.jump_if(Cond::Eq, yes);
                return;
            }
            let f = self.number_in(a, X0);
            let g = self.number_in(b, X1);
            self.a.fjump(Rel::Eq, f, g, yes);
            return;
        }
        if x != Ty::Any && y != Ty::Any && x != y {
            return;
        }
        if x == y && matches!(x, Ty::Undef | Ty::Null) {
            self.a.jump(yes);
            return;
        }
        let no = self.a.label();
        // Kinds first, unless both are known.
        let mut objects = None;
        if x == Ty::Any && y == Ty::Any {
            // Numbers are all below `tag::OTHER`; the others have one tag
            // each. The engine compares what isn't an object.
            // Strings and big numbers with other bits may still be alike:
            // only those are left to the engine.
            let (num, other) = (self.a.label(), self.a.label());
            self.a.load(Width::U16, S0, REGS, slot(a) + 6);
            self.a.load(Width::U16, S1, REGS, slot(b) + 6);
            self.a.cmp32_imm(S0, tag::OTHER as i32);
            self.a.jump_if(Cond::Below, num);
            self.a.cmp32(S0, S1);
            self.a.jump_if(Cond::Ne, no);
            self.a.load(Width::W64, S2, REGS, slot(a));
            self.a.cmp64_mem(S2, REGS, slot(b));
            self.a.jump_if(Cond::Eq, yes);
            self.a.cmp32_imm(S0, tag::BIG as i32);
            self.a.jump_if(Cond::Eq, other);
            self.a.cmp32_imm(S0, tag::STR as i32);
            self.a.jump_if(Cond::Ne, no);
            self.atoms(a, b, yes, no);
            self.a.jump(other);
            self.a.bind(num);
            self.a.cmp32_imm(S1, tag::OTHER as i32);
            self.a.jump_if(Cond::AboveEq, no);
            self.a.fload(X0, REGS, slot(a));
            self.a.fload(X1, REGS, slot(b));
            self.a.fjump(Rel::Eq, X0, X1, yes);
            self.a.jump(no);
            objects = Some(other);
        } else if x == Ty::Any || y == Ty::Any {
            let (any, ty) = if x == Ty::Any { (a, y) } else { (b, x) };
            self.jump_unless(REGS, slot(any), ty, no);
        }
        let ty = if x == Ty::Any { y } else { x };
        match ty {
            Ty::Undef | Ty::Null => self.a.jump(yes),
            Ty::Obj | Ty::Bool => {
                self.a.load(Width::W32, S0, REGS, slot(a));
                self.a.load(Width::W32, S1, REGS, slot(b));
                self.a.cmp32(S0, S1);
                self.a.jump_if(Cond::Eq, yes);
            }
            Ty::Num | Ty::Int => {
                let f = self.number_in(a, X0);
                let g = self.number_in(b, X1);
                self.a.fjump(Rel::Eq, f, g, yes);
            }
            Ty::Any | Ty::Str => {
                if let Some(other) = objects {
                    self.a.bind(other);
                } else {
                    // The same string, most often.
                    self.a.load(Width::W64, S2, REGS, slot(a));
                    self.a.cmp64_mem(S2, REGS, slot(b));
                    self.a.jump_if(Cond::Eq, yes);
                    self.atoms(a, b, yes, no);
                }
                self.a.add64_imm(ARGS[1], REGS, slot(b));
                self.a.add64_imm(ARGS[0], REGS, slot(a));
                self.aid(Aid::Same);
                self.a.cmp32_imm(S0, 0);
                self.a.jump_if(Cond::Ne, yes);
            }
        }
        self.a.bind(no);
    }

    /// Two strings with other bits: if both are atoms, they are alike if
    /// the atoms are. Falls through if that doesn't say. Uses S2 to S4.
    fn atoms(&mut self, a: R, b: R, yes: Label, no: Label) {
        let other = self.a.label();
        self.a.load(Width::W64, S2, REGS, slot(a));
        self.untag(S2);
        self.a.load(Width::W32, S3, S2, text_atom());
        self.a.cmp32_imm(S3, -1);
        self.a.jump_if(Cond::Eq, other);
        self.a.load(Width::W64, S2, REGS, slot(b));
        self.untag(S2);
        self.a.load(Width::W32, S4, S2, text_atom());
        self.a.cmp32_imm(S4, -1);
        self.a.jump_if(Cond::Eq, other);
        self.a.cmp32(S3, S4);
        self.a.jump_if(Cond::Eq, yes);
        self.a.jump(no);
        self.a.bind(other);
    }

    /// `a == b`: on to `yes` if so. Leaves if something would have to be
    /// converted. Changes nothing that is known.
    fn equal(&mut self, a: R, b: R, yes: Label) {
        let (x, y) = (self.ty(a), self.ty(b));
        let kind = |t: Ty| match t {
            Ty::Int => Ty::Num,
            Ty::Null => Ty::Undef,
            t => t,
        };
        if x != Ty::Any && kind(x) == kind(y) && !matches!(x, Ty::Undef | Ty::Null) {
            return self.same(a, b, yes);
        }
        let l = self.leave(What::Op);
        let (same, none, no) = (self.a.label(), self.a.label(), self.a.label());
        // Whether each is `undefined` or `null` (1) or not (0), in S3 and S4.
        for (r, ty, g) in [(a, x, S3), (b, y, S4)] {
            match ty {
                Ty::Undef | Ty::Null => self.a.imm(g, 1),
                Ty::Any => {
                    let done = self.a.label();
                    self.a.imm(g, 0);
                    self.a.cmp_mem_imm(REGS, slot(r) + 4, HI_OTHER);
                    self.a.jump_if(Cond::Ne, done);
                    self.a.cmp_mem_imm(REGS, slot(r), LO_NULL);
                    self.a.jump_if(Cond::Above, done);
                    self.a.imm(g, 1);
                    self.a.bind(done);
                }
                _ => self.a.imm(g, 0),
            }
        }
        // `undefined` and `null` are equal to each other and nothing else.
        self.a.cmp32_imm(S3, 0);
        self.a.jump_if(Cond::Ne, none);
        self.a.cmp32_imm(S4, 0);
        self.a.jump_if(Cond::Ne, no);
        // Of the same kind, it is `===`; otherwise something is converted.
        for (r, ty, g) in [(a, x, S0), (b, y, S1)] {
            match kind(ty) {
                Ty::Any => {
                    let done = self.a.label();
                    self.a.load(Width::U16, g, REGS, slot(r) + 6);
                    self.a.cmp32_imm(g, tag::OTHER as i32);
                    self.a.jump_if(Cond::AboveEq, done);
                    self.a.imm(g, 0);
                    self.a.bind(done);
                }
                Ty::Num => self.a.imm(g, 0),
                Ty::Obj => self.a.imm(g, tag::OBJ as u64),
                Ty::Str => self.a.imm(g, tag::STR as u64),
                _ => self.a.imm(g, tag::OTHER as u64),
            }
        }
        self.a.cmp32(S0, S1);
        self.a.jump_if(Cond::Eq, same);
        self.a.jump(l);
        self.a.bind(none);
        self.a.cmp32_imm(S4, 0);
        self.a.jump_if(Cond::Ne, yes);
        self.a.jump(no);
        self.a.bind(same);
        self.same(a, b, yes);
        self.a.bind(no);
    }

    /// A number wherever it is, without noting anything.
    fn number_in(&mut self, r: R, x: F) -> F {
        let s = self.st.regs[r as usize];
        if s.hf {
            return self.fh[r as usize];
        }
        if s.hg {
            self.a.from_int(x, self.gh[r as usize]);
        } else {
            self.a.fload(x, REGS, slot(r));
        }
        x
    }

    // ---- functions ----

    fn call(&mut self, pc: usize, d: R, base: R, n: u8) {
        let known = match self.guess(base).map(|v| v.get()) {
            Some(V::Obj(id)) => Some(id),
            _ => None,
        };
        if let (Some(id), false) = (known, self.hint(pc, LONG)) {
            match self.vm.jit.known.get(&id.0).copied() {
                Some(Known::Math(f)) if n as usize == f.arguments() => {
                    if (0..n).all(|i| self.maybe(base + 2 + i, Ty::Num)) {
                        return self.call_math(f, id.0, d, base);
                    }
                }
                Some(k) if k.takes(n as usize) => {
                    self.is_function(base, id.0);
                    let list = self.vm.heap.array_shape != u32::MAX && self.vm.plain_index();
                    match k {
                        Known::Push if list && self.maybe(base + 1, Ty::Obj) => {
                            return self.known_push(pc, d, base + 1);
                        }
                        Known::Pop if list && self.maybe(base + 1, Ty::Obj) => {
                            return self.known_pop(pc, d, base + 1);
                        }
                        _ => {}
                    }
                    self.light_with(pc, Aid::Known(k));
                    if let Some(ty) = k.gives() {
                        self.have(d, ty);
                    }
                    return;
                }
                _ => {}
            }
        }
        self.spill_all(pc);
        let (long, back) = (self.a.label(), self.a.label());
        let b = base;
        let direct = known
            .filter(|_| !self.hint(pc, GENERAL))
            .and_then(|id| self.direct(id, false));
        // S3: its code. 1: may be called as it is, 2: with an object as
        // `this`.
        let sure = if let Some((id, env, code)) = direct {
            self.is_function(b, id);
            self.push_frames(pc);
            let how = code.jit.how.get();
            self.a.imm(S3, Rc::as_ptr(&code) as u64 - COUNTED as u64);
            self.codes.push(code);
            self.pins.push(id);
            Some((how, id, env))
        } else {
            self.push_frames(pc);
            if self.ty(b) != Ty::Obj {
                self.a.cmp_mem_imm(REGS, slot(b) + 4, HI_OBJ);
                self.a.jump_if(Cond::Ne, long);
            }
            self.address(b, S2);
            // A function of the program's, and not a class.
            self.a.load(Width::U8, S0, S2, OBJ_KIND);
            self.a.cmp32_imm(S0, KIND_FUNCTION as i32);
            self.a.jump_if(Cond::Ne, long);
            self.a.load(Width::U16, S0, S2, OBJ_FLAGS);
            self.a.test_imm(S0, flag::CLASS as i32);
            self.a.jump_if(Cond::Ne, long);
            self.a.load(Width::W64, S2, S2, OBJ_KIND + 8);
            self.a.load(Width::W64, S3, S2, closure_proto());
            self.a.load(Width::W64, S3, S3, proto_code());
            self.a.cmp64_zero(S3);
            self.a.jump_if(Cond::Eq, long);
            None
        };
        let how = sure.map_or(0, |s| s.0 & 3);
        let realm = (self.vm.realm as i32) << 2;
        let this_known = self.ty(b + 1) == Ty::Obj;
        if how == 0 {
            let fine = self.a.label();
            self.a.load(Width::U8, S0, S3, code_how());
            self.a.cmp32_imm(S0, realm | 1);
            self.a.jump_if(Cond::Eq, fine);
            self.a.cmp32_imm(S0, realm | 2);
            self.a.jump_if(Cond::Ne, long);
            if !this_known {
                self.a.cmp_mem_imm(REGS, slot(b + 1) + 4, HI_OBJ);
                self.a.jump_if(Cond::Ne, long);
            }
            self.a.bind(fine);
        } else if how == 2 && !this_known {
            self.a.cmp_mem_imm(REGS, slot(b + 1) + 4, HI_OBJ);
            self.a.jump_if(Cond::Ne, long);
        }
        let from = sure.map(|(_, id, env)| (id, env));
        self.have_room(b, long);
        self.jump_in(pc, d, b, n, from, None, back, long);
        self.a.bind(long);
        self.long_framed(pc, call_address(), Some(back));
        self.called(pc, d, base, false, back);
    }

    /// How the function this code is for passes its own arguments on to
    /// `f.apply(this, arguments)`, if it does: then `arguments` is not made
    /// unless something else happens first (see `Vm::left`, `pass_args`).
    fn passed(&self, pc: usize) -> Option<crate::jit::inline::Pass> {
        if self.flat.unit[pc] != 0 {
            return None;
        }
        self.units[0].code.passes()
    }

    /// The call of `apply` that passes the arguments on: always the long way,
    /// which puts them where the function called expects them.
    fn pass_call(&mut self, pc: usize, op: Op) {
        let Op::Call { d, base, .. } = op else {
            unreachable!("a call")
        };
        self.spill_all(pc);
        let back = self.a.label();
        self.push_frames(pc);
        self.long_framed(pc, call_address(), Some(back));
        self.called(pc, d, base, false, back);
    }

    /// Is there room for one more function, here and on the stack?
    fn have_room(&mut self, b: R, long: Label) {
        self.a.cmp64_mem(FRAME, VM, jit_last_frame());
        self.a.jump_if(Cond::AboveEq, long);
        self.a.add64_imm(S0, REGS, slot(b + 1));
        self.a.cmp64_mem(S0, VM, jit_last_regs());
        self.a.jump_if(Cond::AboveEq, long);
    }

    /// Begin a function whose code S3 points to. If it isn't known (`sure`:
    /// its number and scope), S2 has the address of its closure.
    #[allow(clippy::too_many_arguments)]
    fn jump_in(
        &mut self,
        pc: usize,
        d: R,
        b: R,
        n: u8,
        sure: Option<(u32, u32)>,
        target: Option<ObjId>,
        back: Label,
        long: Label,
    ) {
        // The place still has the code of whoever used it before. That is
        // counted, and might be the last of its kind.
        let same = self.a.label();
        self.a.cmp64_mem(S3, FRAME, FRAME_SIZE + frame_code());
        self.a.jump_if(Cond::Eq, same);
        self.a
            .load(Width::W64, S0, FRAME, FRAME_SIZE + frame_code());
        self.a.cmp_mem_imm(S0, 0, 1);
        self.a.jump_if(Cond::Eq, long);
        self.a.count(S0, 0, false);
        self.a.count(S3, 0, true);
        self.a
            .store(Width::W64, S3, FRAME, FRAME_SIZE + frame_code());
        self.a.bind(same);
        let by = self.unit_at(pc).at as i32;
        self.a
            .store32_imm(self.flat.pc[pc] as i32 + 1, FRAME, frame_pc());
        self.a.load(Width::W32, S0, FRAME, frame_base());
        self.a.op32_imm(Alu::Add, S0, S0, b as i32 + 1 - by);
        self.a
            .store(Width::W32, S0, FRAME, FRAME_SIZE + frame_base());
        if let Some((id, env)) = sure {
            self.a
                .store32_imm(env as i32, FRAME, FRAME_SIZE + frame_env());
            self.a
                .store32_imm(id as i32, FRAME, FRAME_SIZE + frame_func());
        } else {
            self.a.load(Width::W32, S0, S2, closure_env());
            self.a
                .store(Width::W32, S0, FRAME, FRAME_SIZE + frame_env());
            self.a.load(Width::W32, S0, REGS, slot(b));
            self.a
                .store(Width::W32, S0, FRAME, FRAME_SIZE + frame_func());
        }
        match target {
            Some(t) => {
                self.a.imm(S0, (t.0 as u64) << 32 | 1);
                self.a
                    .store(Width::W64, S0, FRAME, FRAME_SIZE + frame_target());
            }
            None => self.a.store_imm(0, FRAME, FRAME_SIZE + frame_target()),
        }
        self.a.store32_imm(0, FRAME, FRAME_SIZE + frame_pc());
        self.a
            .store32_imm(n as i32, FRAME, FRAME_SIZE + frame_argc());
        // Where the result goes, and the flags.
        let flags = target.map_or(0, |_| CONSTRUCT) as i32;
        self.a.store32_imm(
            (d as i32 - by) | flags << 8,
            FRAME,
            FRAME_SIZE + frame_ret(),
        );
        self.a.address(S0, back);
        self.a
            .store(Width::W64, S0, FRAME, FRAME_SIZE + frame_back());
        self.a.count(VM, vm_frames_len(), true);
        self.a.add64_imm(FRAME, FRAME, FRAME_SIZE);
        self.a.add64_imm(REGS, REGS, slot(b + 1));
        let slow = self.a.label();
        self.a.count32_down(VM, vm_fuel());
        self.a.jump_if(Cond::Eq, slow);
        self.a.load(Width::W64, S1, S3, code_entry());
        self.a.cmp64_zero(S1);
        self.a.jump_if(Cond::Eq, slow);
        self.a.imm(S0, n as u64);
        self.a.jump_to(S1);
        // Let the engine look after memory, or run what has no code yet.
        self.a.bind(slow);
        self.a.imm(S0, CALLED as u64);
        self.a.jump(self.out_label);
    }

    /// `new` and `super()`: `target` is what `new` was used with, and the
    /// register that has it.
    fn construct(&mut self, pc: usize, d: R, b: R, n: u8, target: Option<(ObjId, R)>, how: u64) {
        let f = match self.guess(b).map(|v| v.get()) {
            Some(V::Obj(id)) => self.direct(id, true).zip(Some(id)),
            _ => None,
        };
        let known = f.zip(target).and_then(|((f, id), (t, r))| {
            let m = self.vm.heap.made(t)?;
            let derived = self.vm.is_derived(id);
            (m.room <= 255 && !self.hint(pc, GENERAL)).then_some((f, t, r, m, derived))
        });
        let Some(((id, env, code), t, r, m, derived)) = known else {
            return self.begin(pc, how, d, b, true);
        };
        self.spill_all(pc);
        let (long, back) = (self.a.label(), self.a.label());
        self.is_function(b, id);
        if r != b {
            self.is_function(r, t.0);
        }
        self.pins.extend([id, t.0, m.proto]);
        self.push_frames(pc);
        self.look_made(t.0, &m, long);
        self.have_room(b, long);
        self.vacate(b + 1);
        if derived {
            self.store_other(LO_EMPTY, REGS, slot(b + 1));
        } else {
            self.take(m.shape, m.room as u8, false, long);
            self.store_tagged(tag::OBJ, S1, REGS, slot(b + 1));
        }
        self.a.imm(S3, Rc::as_ptr(&code) as u64 - COUNTED as u64);
        self.codes.push(code);
        self.jump_in(pc, d, b, n, Some((id, env)), Some(t), back, long);
        self.a.bind(long);
        self.long_framed(pc, how, Some(back));
        self.called(pc, d, b, true, back);
    }

    /// The prototype of what `new` makes may have been exchanged.
    fn look_made(&mut self, f: u32, m: &Made, other: Label) {
        self.known_object(f, S2);
        self.a.cmp_mem_imm(S2, OBJ_SHAPE, m.of as i32);
        self.a.jump_if(Cond::Ne, other);
        self.slot_known(S2, S2, m.slot);
        self.a.cmp_mem_imm(S2, 4, HI_OBJ);
        self.a.jump_if(Cond::Ne, other);
        self.a.cmp_mem_imm(S2, 0, m.proto as i32);
        self.a.jump_if(Cond::Ne, other);
    }

    /// Begin a function that is done in place of this call.
    fn step_in(&mut self, pc: usize, op: Op, n: usize) {
        let unit = &self.units[n];
        let (func, this, made) = (unit.func, unit.at as R, unit.made);
        let object = unit.code.old_this && made.is_none();
        if let Some(by) = unit.by {
            self.is_function(this - 2, by);
            self.pins.push(by);
        }
        self.is_function(this - 1, func);
        self.pins.push(func);
        if object && self.ty(this) != Ty::Obj {
            let l = self.leave(What::Guess);
            self.guard(this, Ty::Obj, l);
        }
        let (Some(m), Op::New { .. }) = (made, op) else {
            return;
        };
        self.pins.push(m.proto);
        let l = self.leave(What::Guess);
        self.look_made(func, &m, l);
        self.vacate(this);
        let (none, back) = (self.a.label(), self.a.label());
        self.take(m.shape, m.room as u8, false, none);
        self.store_tagged(tag::OBJ, S1, REGS, slot(this));
        self.a.bind(back);
        self.aside(none, back, pc, &[]);
        for s in &mut self.st.regs {
            // The list of objects may be somewhere else now.
            s.addr = false;
        }
        self.have(this, Ty::Obj);
        let s = &mut self.st.regs[this as usize];
        s.plain = PLAIN | OPEN | GROWS | YOUNG;
        (s.shape, s.room) = (m.shape, m.room as u8);
    }

    /// Have the engine do something that may turn out to be a call.
    fn begin(&mut self, pc: usize, address: u64, d: R, base: R, new: bool) {
        if self.passing(pc) {
            return self.unknown();
        }
        self.spill_all(pc);
        let back = self.a.label();
        self.long(pc, address, Some(back));
        self.called(pc, d, base, new, back);
    }

    /// Leave unless the register has this very object.
    fn is_function(&mut self, r: R, id: u32) {
        let l = self.leave(What::Guess);
        if self.ty(r) != Ty::Obj {
            self.a.cmp_mem_imm(REGS, slot(r) + 4, HI_OBJ);
            self.a.jump_if(Cond::Ne, l);
        }
        self.a.cmp_mem_imm(REGS, slot(r), id as i32);
        self.a.jump_if(Cond::Ne, l);
    }

    /// A function that can be called without looking at it again: it is known
    /// and stays.
    /// With `new`, it may be a class.
    pub(super) fn direct(&self, id: ObjId, new: bool) -> Option<(u32, u32, Rc<Code>)> {
        let x = self.vm.heap.objs.get(id.0 as usize)?;
        let Kind::Function(c) = &x.kind else {
            return None;
        };
        let code = c.proto.code.get()?;
        let fine = (new || x.flags & flag::CLASS == 0)
            && code.jit.how.get() != 0
            && code.realm == self.vm.realm;
        fine.then(|| (id.0, c.env.0, code.clone()))
    }

    /// Where a function that was called comes back to, with what it gives in
    /// S0. Coming from the engine, everything is in place already; that
    /// enters `LAND` before the label, which is the jump here.
    fn called(&mut self, pc: usize, d: R, base: R, new: bool, back: Label) {
        let (done, end) = (self.a.label(), self.a.label());
        self.a.jump(done);
        self.a.bind(back);
        if new {
            // Unless it gives another object, it is the one it was given.
            let other = self.a.label();
            self.a.mov(S1, S0);
            self.a.shr64(S1, 48);
            self.a.cmp32_imm(S1, tag::OBJ as i32);
            self.a.jump_if(Cond::Eq, other);
            // What it gives instead may be counted.
            self.a.store(Width::W64, S0, VM, jit_spare());
            self.drop_at(VM, jit_spare());
            self.a.load(Width::W64, S0, REGS, 0);
            self.a.bind(other);
        }
        let (at, less) = (self.a.label(), self.a.label());
        self.a.load(Width::W64, S2, FRAME, frame_more());
        self.a.cmp64_zero(S2);
        self.a.jump_if(Cond::Ne, at);
        self.a.bind(less);
        self.stubs.push(Stub::More { at, back: less });
        self.a.count(VM, vm_frames_len(), false);
        self.a.add64_imm(FRAME, FRAME, -FRAME_SIZE);
        self.a.add64_imm(REGS, REGS, -slot(base + 1));
        if !self.st.regs[d as usize].clean {
            self.scrub(d);
        }
        self.a.store(Width::W64, S0, REGS, slot(d));
        self.pop_frames(pc, false);
        if self.unit_at(pc).depth > 0 {
            self.a.jump(end);
            self.a.bind(done);
            self.pop_frames(pc, true);
            self.a.bind(end);
        } else {
            self.a.bind(done);
        }
        self.after(pc);
    }

    fn ret(&mut self, s: Option<R>) {
        // Unless machine code called, the interpreter does it.
        let l = self.leave(What::Return);
        self.a.load(Width::W64, S2, FRAME, frame_back());
        self.a.cmp64_zero(S2);
        self.a.jump_if(Cond::Eq, l);
        match s {
            Some(s) if self.ty(s).numeric() => {
                let f = self.number_in(s, X0);
                self.a.bits(S0, f);
            }
            Some(s) => {
                self.a.load(Width::W64, S0, REGS, slot(s));
                if !self.st.regs[s as usize].clean {
                    // It moves rather than being copied.
                    self.store_other(LO_UNDEFINED, REGS, slot(s));
                }
            }
            None => self.a.imm(S0, bits::UNDEFINED),
        }
        self.a.jump_to(S2);
    }

    fn call_math(&mut self, m: MathFn, id: u32, d: R, base: R) {
        self.is_function(base, id);
        let x = self.float(base + 2, X0);
        match m {
            MathFn::Sqrt | MathFn::Abs => {
                let to = self.float_for(d);
                let to = if to == X0 { X1 } else { to };
                if m == MathFn::Sqrt {
                    self.a.fsqrt(to, x);
                } else {
                    self.a.fmov(X1, x);
                    self.a.fabs(to, X1);
                }
                self.have_float(d, to);
            }
            MathFn::Floor | MathFn::Ceil | MathFn::Trunc => {
                let to = self.float_for(d);
                let r = match m {
                    MathFn::Floor => Round::Down,
                    MathFn::Ceil => Round::Up,
                    _ => Round::Zero,
                };
                self.a.fround(r, to, x);
                self.have_float(d, to);
            }
            _ => {
                if m.arguments() == 2 {
                    let y = self.float(base + 3, X1);
                    self.a.fmov(X1, y);
                }
                self.a.fmov(X0, x);
                self.aid(Aid::Math(m));
                self.weigh(d, true);
                self.have_float(d, X0);
            }
        }
    }
}

/// Whether what is so (`has`) is enough where `want` is expected.
fn fits(has: &Rs, want: &Rs) -> bool {
    let ty = has.ty == want.ty || want.ty == Ty::Any || (want.ty == Ty::Num && has.ty == Ty::Int);
    ty && has.hf >= want.hf
        && has.hg >= want.hg
        && has.m >= want.m
        && has.clean >= want.clean
        && has.addr >= want.addr
        && has.plain & want.plain == want.plain
        && has.room >= want.room
        && (want.shape == NO_SHAPE || want.shape == has.shape)
}

/// Why things are brought in order.
#[derive(Clone, Copy)]
enum Why {
    Edge,
    Enter,
}

impl Why {
    fn at(self, t: u32, r: R) -> What {
        match self {
            Why::Edge => What::Head(t, r),
            Why::Enter => What::Enter(t, r),
        }
    }
}

pub struct Done {
    pub code: Vec<u8>,
    pub entry: usize,
    pub exits: Vec<Exit>,
    pub loops: Vec<(u32, u32)>,
    pub pins: Vec<u32>,
    pub codes: Vec<Rc<Code>>,
    pub units: Box<[Unit]>,
}
