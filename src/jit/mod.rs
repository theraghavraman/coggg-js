//! Machine code: functions that run often are turned into instructions of the
//! processor itself.
//!
//! This is the only part of the engine that isn't checked by the compiler of
//! Rust: machine code reads and writes the engine's memory directly. What it
//! relies on, it relies on in these places:
//!
//! * The registers of a function under way are on the engine's stack, and its
//!   [`Frame`] is on the list of frames, just as in the interpreter. So the
//!   interpreter can take over at any instruction, and memory can be collected
//!   as ever. Only numbers are ever kept in the processor's own registers.
//! * Where the parts of a value, an object or a frame lie is not guessed but
//!   looked up ([`layout`]); if something isn't as expected, there is no
//!   machine code.
//! * Nothing is checked twice but everything once: that an object has the
//!   shape it had, that a place is within an array. If not, the code leaves,
//!   and the interpreter does the instruction.
//!
//! Machine code calls back into the engine through the functions at the end
//! of this file. `Vm::run_native` is the only way in.

#[cfg(target_arch = "aarch64")]
mod a64;
mod asm;
mod comp;
mod flow;
mod layout;
mod mem;
#[cfg(target_arch = "x86_64")]
mod x64;

use crate::code::{Cache, Code, Op, LEXICAL, OWN};
use crate::heap::*;
use crate::ops::{num_op, Math};
use crate::run::Flow;
use crate::value::*;
use crate::vm::*;
use layout::*;
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::rc::Rc;

/// Functions called from machine code always take their arguments in the same
/// places, whatever the system's own custom.
macro_rules! native {
    ($($(#[$m:meta])* fn $n:ident($($a:ident: $t:ty),*) $(-> $r:ty)? $b:block)*) => {$(
        $(#[$m])*
        #[cfg(target_arch = "x86_64")]
        unsafe extern "sysv64" fn $n($($a: $t),*) $(-> $r)? $b
        $(#[$m])*
        #[cfg(target_arch = "aarch64")]
        unsafe extern "C" fn $n($($a: $t),*) $(-> $r)? $b
    )*};
}

#[cfg(target_arch = "x86_64")]
type Gate = unsafe extern "sysv64" fn(*mut Vm, *mut Value, *mut Frame, usize) -> usize;
#[cfg(target_arch = "aarch64")]
type Gate = unsafe extern "C" fn(*mut Vm, *mut Value, *mut Frame, usize) -> usize;

// Why machine code came back; in the lowest byte.
/// Go on with the function that is on top now.
const RELOAD: u32 = 2;
/// The function on top was just called.
const CALLED: u32 = 3;
const FAILED: u32 = 4;
const RETURNED: u32 = 5;
const PANIC: u32 = 6;
/// A guess was wrong; which one is in the other bytes.
const LEFT: u32 = 7;

// What was found out about an instruction.
/// The result doesn't fit a whole number of 32 bits.
const WIDE: u16 = 1;
/// Let the engine do it.
const LONG: u16 = 2;
/// There are strings (or other simple values) instead of numbers or objects.
const TEXT: u16 = 4;
/// Elements are put at the end.
const APPEND: u16 = 8;
/// Too many different shapes.
const MANY: u16 = 16;
/// The value isn't used as a number though it looks like it.
const NOT_NUMBER: u16 = 32;
/// Something was odd once.
const ONCE: u16 = 64;
/// How often this led to new code without anything else to say: 3 bits.
const AGAIN: u16 = 256;
const AGAIN_MASK: u16 = 7 * AGAIN;
/// The kind of element of a typed array, plus 1, from this bit on.
const ELEM_SHIFT: u32 = 12;

fn note(old: &mut u16, h: u16) {
    let kinds = (*old >> ELEM_SHIFT, h >> ELEM_SHIFT);
    // Typed arrays of more than one kind go the long way.
    if kinds.0 != 0 && kinds.1 != 0 && kinds.0 != kinds.1 {
        *old |= LONG;
    } else {
        *old |= h;
    }
}

const MOST_SHAPES: usize = 6;
/// How often a guess may be wrong before the code is made anew.
const PATIENCE: u32 = 12;
/// So many versions of a function are made with the usual patience,
const MANY_VERSIONS: u32 = 12;
/// and no more than this in all.
const MOST_VERSIONS: u32 = 40;
/// How much a function has to run before it gets machine code: a call or a
/// round of a loop counts 1.
const COLD: i32 = if cfg!(feature = "eager") { 6 } else { 600 };
const CALL_HEAT: i32 = 4;

/// Which guess it was.
#[derive(Clone, Copy, PartialEq, Debug)]
enum What {
    Op,
    NotNumber,
    Shape,
    Room,
    Element,
    Global,
    Return,
    Wide,
    /// A register on the way to the head of a loop,
    Head(u32, u8),
    /// or when the interpreter goes over to machine code there.
    Enter(u32, u8),
}

#[derive(Debug)]
struct Exit {
    pc: u32,
    what: What,
    count: Cell<u32>,
}

/// Machine code for a function.
#[derive(Default)]
struct Version {
    piece: Option<mem::Piece>,
    exits: Vec<Exit>,
    /// Where to go in at the head of a loop: instruction and place.
    loops: Vec<(u32, u32)>,
}

/// What is known about a function besides its instructions.
#[derive(Default)]
struct Learned {
    hints: Vec<u16>,
    /// The shapes that were seen by a cache before the last one.
    pics: HashMap<u32, Vec<Cache>>,
    /// Registers that aren't whole, or no numbers, at the head of a loop.
    wide: HashSet<(u32, u8)>,
    odd: HashSet<(u32, u8)>,
    /// Loops that are only reached after an error.
    roots: Vec<usize>,
    /// Older ones may still be under way somewhere.
    versions: Vec<Box<Version>>,
}

impl Learned {
    fn wide_head(&self, t: usize, r: usize) -> bool {
        self.wide.contains(&(t as u32, r as u8))
    }
    fn odd_head(&self, t: usize, r: usize) -> bool {
        self.odd.contains(&(t as u32, r as u8))
    }
    fn hints(&mut self, n: usize) -> &mut Vec<u16> {
        if self.hints.is_empty() {
            self.hints.resize(n, 0);
        }
        &mut self.hints
    }
}

/// A function's machine code, and how it came about.
pub struct CodeJit {
    /// Where it begins, 0 if there is none.
    entry: Cell<usize>,
    /// How it may be called from machine code: 0 only by the engine, 1 just
    /// so, 2 if `this` is an object.
    how: Cell<u8>,
    /// Below 0: worth it.
    heat: Cell<i32>,
    versions: Cell<u32>,
    learned: RefCell<Option<Box<Learned>>>,
}

impl Default for CodeJit {
    fn default() -> Self {
        CodeJit {
            entry: Cell::new(0),
            how: Cell::new(0),
            heat: Cell::new(COLD),
            versions: Cell::new(0),
            learned: RefCell::default(),
        }
    }
}

impl std::fmt::Debug for CodeJit {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{} versions", self.versions.get())
    }
}

impl CodeJit {
    /// Count a round of a loop. `true` if it is time for machine code.
    #[inline(always)]
    pub fn round(&self) -> bool {
        let h = self.heat.get() - 1;
        self.heat.set(h);
        h < 0
    }
    #[inline(always)]
    pub fn called(&self) -> bool {
        let h = self.heat.get() - CALL_HEAT;
        self.heat.set(h);
        h < 0
    }
    /// A cache is about to forget what it saw.
    pub fn seen(&self, ic: u32, c: Cache) {
        if c.shape == u32::MAX {
            return;
        }
        let mut l = self.learned.borrow_mut();
        let all = l.get_or_insert_default().pics.entry(ic).or_default();
        if all.len() <= MOST_SHAPES && !all.iter().any(|x| x.shape == c.shape) {
            all.push(c);
        }
    }
    pub fn callable(&self, quick: bool, old_this: bool) {
        self.how.set(match (quick, old_this) {
            (false, _) => 0,
            (true, false) => 1,
            (true, true) => 2,
        });
    }
}

/// The engine's side of it.
pub struct Jit {
    on: bool,
    pool: mem::Pool,
    gate: Option<Gate>,
    /// Where machine code goes to come back.
    out: usize,
    /// The function that returned last was called from here; see `Vm::exec`.
    pub back: usize,
    _gate: Option<mem::Piece>,
    math: Vec<(u32, MathFn)>,
    // For machine code, which finds these by their place:
    regs: *mut Value,
    frame: *mut Frame,
    last_frame: *mut Frame,
    last_regs: *mut Value,
    go: usize,
    spare: u64,
    version: *const Version,
    // How it ended.
    halt: Option<Halt>,
    value: Value,
    panic: Option<Box<dyn Any + Send>>,
}

impl Default for Jit {
    fn default() -> Self {
        use std::ptr::{null, null_mut};
        let mut jit = Jit {
            on: false,
            pool: Default::default(),
            gate: None,
            out: 0,
            back: 0,
            _gate: None,
            math: Vec::new(),
            regs: null_mut(),
            frame: null_mut(),
            last_frame: null_mut(),
            last_regs: null_mut(),
            go: 0,
            spare: 0,
            version: null(),
            halt: None,
            value: Value::Undefined,
            panic: None,
        };
        jit.start();
        jit
    }
}

impl Jit {
    /// Turn it on, if everything it needs is there.
    fn start(&mut self) -> Option<()> {
        if !asm::Asm::supported() || std::env::var_os("COGNET_JS_NO_JIT").is_some() {
            return None;
        }
        layout::known()?;
        let mut a = asm::Asm::default();
        let out = a.gate();
        if !a.finish() {
            return None;
        }
        let piece = self.pool.add(&a.buf)?;
        self.out = piece.at(a.place(out));
        // SAFETY: `gate` wrote a function that takes these arguments.
        self.gate = Some(unsafe { std::mem::transmute::<usize, Gate>(piece.at(0)) });
        self._gate = Some(piece);
        self.on = true;
        Some(())
    }
    /// Run without machine code from now on.
    pub fn turn_off(&mut self) {
        self.on = false;
    }
    pub fn is_on(&self) -> bool {
        self.on
    }
    /// Objects that code relies on being there.
    pub fn trace(&self, m: &mut Marker) {
        m.objs.extend(self.math.iter().map(|x| ObjId(x.0)));
    }
}

/// Functions of `Math` that machine code does itself, or calls directly.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum MathFn {
    Sqrt,
    Abs,
    Floor,
    Ceil,
    Trunc,
    Round,
    Sin,
    Cos,
    Tan,
    Atan,
    Exp,
    Log,
    Atan2,
    Pow,
    Min,
    Max,
    Imul,
}

impl MathFn {
    const ALL: [(&'static str, MathFn); 17] = [
        ("sqrt", MathFn::Sqrt),
        ("abs", MathFn::Abs),
        ("floor", MathFn::Floor),
        ("ceil", MathFn::Ceil),
        ("trunc", MathFn::Trunc),
        ("round", MathFn::Round),
        ("sin", MathFn::Sin),
        ("cos", MathFn::Cos),
        ("tan", MathFn::Tan),
        ("atan", MathFn::Atan),
        ("exp", MathFn::Exp),
        ("log", MathFn::Log),
        ("atan2", MathFn::Atan2),
        ("pow", MathFn::Pow),
        ("min", MathFn::Min),
        ("max", MathFn::Max),
        ("imul", MathFn::Imul),
    ];
    fn arguments(self) -> usize {
        use MathFn::*;
        match self {
            Atan2 | Pow | Min | Max | Imul => 2,
            _ => 1,
        }
    }
}

impl Vm {
    /// Remember which objects the functions of `Math` are.
    pub(crate) fn note_math(&mut self) {
        let math = self.atom("Math");
        let g = self.global;
        let Some((slot, _)) = self.heap.find(g, Key::Str(math)) else {
            return;
        };
        let Value::Obj(m) = self.heap.obj(g).slots[slot as usize] else {
            return;
        };
        for (name, f) in MathFn::ALL {
            let k = self.atom(name);
            if let Some((slot, _)) = self.heap.find(m, Key::Str(k)) {
                if let Value::Obj(id) = self.heap.obj(m).slots[slot as usize] {
                    self.jit.math.push((id.0, f));
                }
            }
        }
    }

    /// The function on top has run a lot. Where to go on in machine code at
    /// this instruction, which is the first or the head of a loop.
    #[cold]
    #[inline(never)]
    pub(crate) fn hot(&mut self, pc: usize) -> Option<usize> {
        let code = self.frames.top().code.clone();
        let j = &code.jit;
        let never = |j: &CodeJit| {
            j.heat.set(i32::MAX);
            None
        };
        if !self.jit.on {
            return never(j);
        }
        for _ in 0..2 {
            if j.entry.get() == 0 && self.compile(&code).is_none() {
                return never(j);
            }
            j.heat.set(0);
            if pc == 0 {
                return Some(j.entry.get());
            }
            let l = j.learned.borrow();
            let v = l.as_ref()?.versions.last()?;
            if let Ok(i) = v.loops.binary_search_by_key(&(pc as u32), |l| l.0) {
                return Some(v.piece.as_ref()?.at(v.loops[i].1 as usize));
            }
            drop(l);
            // It is only reached after an error, so it wasn't looked at.
            let mut l = j.learned.borrow_mut();
            let roots = &mut l.get_or_insert_default().roots;
            if roots.contains(&pc) {
                break;
            }
            roots.push(pc);
            j.entry.set(0);
        }
        never(j)
    }

    fn compile(&mut self, code: &Rc<Code>) -> Option<()> {
        let base = self.frames.top().base as usize;
        let j = &code.jit;
        j.versions.set(j.versions.get() + 1);
        let mut l = j.learned.borrow_mut();
        let l = l.get_or_insert_default();
        l.hints(code.ops.len());
        let mut v = Box::new(Version::default());
        let peek = &self.stack[base..base + code.registers as usize];
        let id = &*v as *const Version as usize;
        let done = comp::Comp::new(self, code, l, peek, id, self.jit.out)?.run()?;
        let piece = self.jit.pool.add(&done.code)?;
        #[cfg(feature = "stats")]
        if std::env::var_os("CJS_JIT").is_some() {
            let source = code.source.as_ref();
            let line = source.map_or(0, |s| s.place(code.place(0)).0);
            let (n, size) = (j.versions.get(), done.code.len());
            let ops = code.ops.len();
            eprintln!(
                "made: line {line}, version {n}, {ops} -> {size}, epoch {}",
                self.heap.epoch
            );
        }
        #[cfg(feature = "stats")]
        if let Ok(dir) = std::env::var("CJS_ASM") {
            let name = format!("{dir}/{:x}.bin", piece.at(0));
            let _ = std::fs::write(name, &done.code);
        }
        j.entry.set(piece.at(done.entry));
        v.piece = Some(piece);
        v.exits = done.exits;
        v.loops = done.loops;
        v.loops.sort_unstable();
        l.versions.push(v);
        self.heap.bytes += done.code.len();
        Some(())
    }

    /// Go on in machine code. It comes back when the interpreter has to go
    /// on, or when the function that Rust called is done.
    pub(crate) fn run_native(&mut self, mut to: usize) -> Res<Flow> {
        let gate = self.jit.gate.expect("machine code");
        loop {
            self.sync();
            let (regs, frame) = (self.jit.regs, self.jit.frame);
            // SAFETY: `to` is a place in machine code that was made for the
            // function on top, either its beginning, a loop it is at the head
            // of, or where the function it called returns to. `sync` has just
            // seen to it that the pointers are right.
            let how = unsafe { gate(self, regs, frame, to) };
            match how as u8 as u32 {
                RELOAD => {
                    to = std::mem::take(&mut self.jit.back);
                    if to == 0 {
                        return Ok(Flow::Reload);
                    }
                }
                CALLED => {
                    let f = self.frames.top();
                    let (base, argc) = (f.base as usize, f.argc as usize);
                    let params = f.code.params as usize;
                    let registers = f.code.registers as usize;
                    if argc < params {
                        self.stack[base + 1 + argc..=base + params].fill(Value::Undefined);
                    }
                    if self.fuel == 0 || self.heap.bytes > self.heap.collect_at {
                        self.pc = 0;
                        self.sp = base + registers;
                        self.step_slow()?;
                    }
                    let j = &self.frames.top().code.jit;
                    to = j.entry.get();
                    if to == 0 {
                        if !j.called() {
                            return Ok(Flow::Reload);
                        }
                        match self.hot(0) {
                            Some(at) => to = at,
                            None => return Ok(Flow::Reload),
                        }
                    }
                }
                FAILED => return Err(self.jit.halt.take().unwrap_or(Halt::Stop)),
                RETURNED => return Ok(Flow::Return(std::mem::take(&mut self.jit.value))),
                LEFT => {
                    self.left(how >> 8);
                    return Ok(Flow::Reload);
                }
                _ => resume_unwind(self.jit.panic.take().unwrap_or_else(|| Box::new(""))),
            }
        }
    }

    /// Tell machine code where things are now.
    fn sync(&mut self) {
        let most = self.limits.frames;
        self.frames.room(&self.nothing, most);
        let base = self.frames.top().base as usize;
        let n = self.frames.len();
        let (frames, all) = self.frames.raw();
        // SAFETY: the places are within their lists: `n` frames are under way,
        // and a function has a window of registers on the stack.
        unsafe {
            self.jit.frame = frames.add(n - 1);
            self.jit.last_frame = frames.add(all.min(most).max(n) - 1);
            let stack = self.stack.as_mut_ptr();
            self.jit.regs = stack.add(base);
            let room = 2 * WINDOW + 256;
            self.jit.last_regs = stack.add(self.stack.len().saturating_sub(room));
        }
    }

    /// A guess was wrong. The interpreter goes on; and if it happens again and
    /// again, there will be new code without that guess.
    fn left(&mut self, i: usize) {
        // SAFETY: the code that was left belongs to the function on top, whose
        // versions stay for as long as it does.
        let v = unsafe { &*self.jit.version };
        let e = &v.exits[i];
        let (pc, what) = (e.pc as usize, e.what);
        let f = self.frames.top();
        f.pc = e.pc;
        if what == What::Return {
            return;
        }
        let base = f.base as usize;
        let code = f.code.clone();
        let j = &code.jit;
        let n = e.count.get() + 1;
        e.count.set(n);
        let late = j.versions.get() > MANY_VERSIONS;
        if n < PATIENCE && !(late && n > 2) || j.versions.get() >= MOST_VERSIONS {
            return;
        }
        let r = |r: u8| &self.stack[base + r as usize];
        let mut l = j.learned.borrow_mut();
        let l = l.get_or_insert_default();
        let num = |v: &Value| matches!(v, Value::Num(_));
        match what {
            What::Head(t, x) | What::Enter(t, x) => {
                let at = (t, x);
                if !num(r(x)) || !l.wide.insert(at) {
                    l.odd.insert(at);
                }
            }
            _ => {
                let h = match what {
                    What::Wide => WIDE,
                    What::NotNumber => NOT_NUMBER,
                    What::Shape => self.shape_hint(&code, pc, base, l),
                    What::Op | What::Element => self.op_hint(code.ops[pc], base),
                    _ => LONG,
                };
                let old = &mut l.hints(code.ops.len())[pc];
                // If that didn't help, nothing will. Late ones give up at once.
                if h == 0 && *old & AGAIN_MASK != AGAIN_MASK {
                    *old += AGAIN;
                } else if *old & h == h || late {
                    note(old, LONG);
                } else {
                    note(old, h);
                }
            }
        }
        #[cfg(feature = "stats")]
        if std::env::var_os("CJS_JIT").is_some() {
            let (line, _) = code
                .source
                .as_ref()
                .map_or((0, 0), |s| s.place(code.place(pc)));
            eprintln!("left: {:?} {what:?} at {pc} (line {line})", code.ops[pc]);
        }
        // Until there is new code, the interpreter runs it for a while.
        j.entry.set(0);
        let found = what == What::Shape;
        j.heat.set(if found { COLD / 2 } else { COLD / 10 });
    }

    fn shape_hint(&self, code: &Code, pc: usize, base: usize, l: &mut Learned) -> u16 {
        let (o, ic) = match code.ops[pc] {
            Op::Get { o, ic, .. } | Op::Set { o, ic, .. } | Op::Define { o, ic, .. } => (o, ic),
            Op::GetGlobal { ic, .. } | Op::SetGlobal { ic, .. } => {
                let c = code.caches[ic as usize].get();
                let g = self.heap.obj(self.global);
                let fine = c.holder == LEXICAL
                    || c.shape == g.shape && c.epoch == self.lexical.len() as u32;
                return if fine { 0 } else { LONG };
            }
            _ => return LONG,
        };
        let c = code.caches[ic as usize].get();
        let all = l.pics.entry(ic).or_default();
        // It was done a few times by now. If there is still nothing to go
        // by, there never will be.
        if c.shape == u32::MAX || (c.holder != OWN && c.epoch != self.heap.epoch) {
            return LONG;
        }
        if !all.iter().any(|x| x.shape == c.shape) {
            all.push(c);
        }
        let now = self.heap.epoch;
        all.retain(|c| c.holder == OWN || c.epoch == now);
        if let Value::Obj(id) = self.stack[base + o as usize] {
            let shape = self.heap.obj(id).shape;
            // It was known, and yet it left: the property isn't usual.
            if all.iter().filter(|c| c.shape == shape).count() > 0 && c.shape != shape {
                return 0;
            }
        }
        if all.len() > MOST_SHAPES {
            MANY
        } else {
            0
        }
    }

    /// What there is instead of what one expects.
    fn op_hint(&self, op: Op, base: usize) -> u16 {
        use Op::*;
        let r = |r: u8| &self.stack[base + r as usize];
        let text = |v: &Value| matches!(v, Value::Str(_));
        let simple = |v: &Value| {
            matches!(
                v,
                Value::Num(_) | Value::Str(_) | Value::Undefined | Value::Null | Value::Bool(_)
            )
        };
        let pair = |a, b| if simple(r(a)) && simple(r(b)) { TEXT } else { LONG };
        let one = |a| if simple(r(a)) { TEXT } else { LONG };
        match op {
            Add { a, b, .. }
            | Sub { a, b, .. }
            | Mul { a, b, .. }
            | Div { a, b, .. }
            | Mod { a, b, .. }
            | BitAnd { a, b, .. }
            | BitOr { a, b, .. }
            | BitXor { a, b, .. }
            | Shl { a, b, .. }
            | Shr { a, b, .. }
            | UShr { a, b, .. }
            | Lt { a, b, .. }
            | Le { a, b, .. }
            | Gt { a, b, .. }
            | Ge { a, b, .. } => pair(a, b),
            AddI { a, .. }
            | AddN { a, .. }
            | MulI { a, .. }
            | BitAndI { a, .. }
            | BitOrI { a, .. }
            | ShlI { a, .. }
            | ShrI { a, .. }
            | UShrI { a, .. } => one(a),
            Get { o, .. } | Length { o, .. } if text(r(o)) => TEXT,
            GetAt { o, k, .. } => match (r(o), r(k)) {
                (Value::Str(_), Value::Num(_)) => TEXT,
                (Value::Obj(o), Value::Num(_)) => match &self.heap.obj(*o).kind {
                    Kind::Typed(t) => (t.elem as u16 + 1) << ELEM_SHIFT,
                    _ if self.heap.has_flag(*o, flag::EXOTIC) => LONG,
                    _ => TEXT,
                },
                (Value::Obj(_), Value::Str(_)) => TEXT,
                _ => LONG,
            },
            SetAt { o, k, .. } => match (r(o), r(k)) {
                (Value::Obj(o), Value::Num(_)) => match &self.heap.obj(*o).kind {
                    Kind::Typed(t) => (t.elem as u16 + 1) << ELEM_SHIFT,
                    Kind::Array => APPEND,
                    _ => LONG,
                },
                _ => LONG,
            },
            _ => LONG,
        }
    }

    /// The interpreter had no short way for this instruction. If that is
    /// because of what it works on, it is good to know before there is
    /// machine code.
    pub(crate) fn odd(&mut self, pc: usize) {
        use Op::*;
        let f = self.frames.top();
        let base = f.base as usize;
        let op = f.code.ops[pc];
        match op {
            Add { .. }
            | Sub { .. }
            | Mul { .. }
            | Div { .. }
            | Mod { .. }
            | AddI { .. }
            | AddN { .. }
            | MulI { .. }
            | BitAnd { .. }
            | BitOr { .. }
            | BitXor { .. }
            | BitAndI { .. }
            | BitOrI { .. }
            | Shl { .. }
            | Shr { .. }
            | UShr { .. }
            | ShlI { .. }
            | ShrI { .. }
            | UShrI { .. }
            | Lt { .. }
            | Le { .. }
            | Gt { .. }
            | Ge { .. }
            | GetAt { .. }
            | SetAt { .. } => {}
            _ => return,
        }
        let code = f.code.clone();
        if !self.jit.on || code.jit.versions.get() > 0 {
            return;
        }
        let h = self.op_hint(op, base);
        let mut l = code.jit.learned.borrow_mut();
        let old = &mut l.get_or_insert_default().hints(code.ops.len())[pc];
        // Once is not enough to go the long way for good.
        note(
            old,
            if h == LONG && *old & ONCE == 0 {
                ONCE
            } else {
                h
            },
        );
    }
}

// ---- called from machine code ----

/// Run something that may go wrong in any way. Machine code can't have errors
/// of Rust go through it.
unsafe fn careful(vm: *mut Vm, f: impl FnOnce(&mut Vm) -> u32) -> u32 {
    let vm = &mut *vm;
    match catch_unwind(AssertUnwindSafe(|| f(vm))) {
        Ok(r) => r,
        Err(p) => {
            vm.jit.panic = Some(p);
            PANIC
        }
    }
}

impl Vm {
    /// An instruction is done, one way or another. 0: go on after it. 1: it
    /// jumped, or a function has to run whose code is at `jit.go`.
    fn done(&mut self, r: Res<Flow>, jumped: bool, frames: usize, back: usize) -> u32 {
        match r {
            Ok(Flow::Next) => {
                self.sync();
                jumped as u32
            }
            Ok(Flow::Reload) => {
                if self.frames.len() != frames + 1 || self.frames.top().flags & ENTRY != 0 {
                    return RELOAD;
                }
                let f = self.frames.top();
                f.back = back;
                let to = f.code.jit.entry.get();
                if to == 0 || back == 0 {
                    return CALLED;
                }
                self.jit.go = to;
                self.sync();
                1
            }
            Ok(Flow::Return(v)) => {
                self.jit.value = v;
                RETURNED
            }
            Err(h) => {
                self.jit.halt = Some(h);
                FAILED
            }
        }
    }

    fn long(&mut self, pc: usize, back: usize) -> u32 {
        let f = self.frames.top();
        let (base, op) = (f.base as usize, f.code.ops[pc]);
        let frames = self.frames.len();
        #[cfg(feature = "stats")]
        crate::stats::asked("long", &self.frames.top().code, pc);
        self.pc = pc;
        let mut at = pc + 1;
        let r = self.exec_slow(op, base, &mut at);
        self.done(r, at != pc + 1, frames, back)
    }

    /// Things that run nothing of the program's and need no more memory
    /// collected. `None` if it is more than that; then nothing has happened.
    fn light(&mut self, pc: usize) -> Option<()> {
        use Op::*;
        let f = self.frames.top();
        let (base, env) = (f.base as usize, f.env);
        let code = &*f.code as *const Code;
        // SAFETY: the function is under way, so its code stays.
        let code = unsafe { &*code };
        macro_rules! r {
            ($x:expr) => {
                self.stack[base + $x as usize]
            };
        }
        let op = code.ops[pc];
        #[cfg(feature = "stats")]
        crate::stats::asked("light", code, pc);
        match op {
            NewObject { d, room } => {
                let shape = self.heap.plain_shape();
                let o = self.heap.alloc_with(shape, 0, Kind::Ordinary);
                if room > 0 {
                    let slots = &mut self.heap.objs[o.0 as usize].slots;
                    slots.reserve_exact(room as usize);
                }
                r!(d) = Value::Obj(o);
            }
            NewArray { d, room } => {
                let v = Vec::with_capacity(room as usize);
                r!(d) = Value::Obj(self.heap.alloc_array(v));
            }
            Push { a, s } => {
                if let Value::Obj(o) = r!(a) {
                    let v = r!(s).clone();
                    self.heap.obj_mut(o).elems.push(v);
                }
            }
            Closure { d, k } => {
                let crate::code::Constant::Function(p) = &code.constants[k as usize] else {
                    return None;
                };
                r!(d) = Value::Obj(self.make_closure(p.clone(), EnvId(env)));
            }
            Get { d, o, ic } => {
                let start = match &r!(o) {
                    Value::Obj(o) => *o,
                    Value::Str(_) => self.heap.protos.0[P::String as usize],
                    _ => return None,
                };
                r!(d) = self.look_up(start, Key::Str(code.names[ic as usize]))?;
            }
            GetAt { d, o, k } => match (&r!(o), &r!(k)) {
                (Value::Str(s), Value::Num(i)) => {
                    let at = *i as usize;
                    if at as f64 != *i || at >= s.len() {
                        return None;
                    }
                    let s = s.clone();
                    r!(d) = self.char_at(&s, at);
                }
                (Value::Obj(o), Value::Num(i)) => {
                    let at = *i as u32;
                    let x = self.heap.obj(*o);
                    if at as f64 != *i || x.flags & (flag::EXOTIC | flag::SPARSE) != 0 {
                        return None;
                    }
                    let v = match x.elems.get(at as usize) {
                        Some(v) if !v.is_empty() => v.clone(),
                        // Not there; nor in what it inherits from?
                        _ if x.flags & flag::ARRAY != 0 && self.usual_array(*o) => Value::Undefined,
                        _ => return None,
                    };
                    r!(d) = v;
                }
                (Value::Obj(o), Value::Str(s)) => {
                    let (o, s) = (*o, s.clone());
                    let k = self.key_of(&s);
                    if !matches!(k, Key::Str(_)) {
                        return None;
                    }
                    r!(d) = self.look_up(o, k)?;
                }
                _ => return None,
            },
            SetAt { o, k, s } => {
                let (Value::Obj(id), Value::Num(i)) = (&r!(o), &r!(k)) else {
                    return None;
                };
                let (id, at) = (*id, *i as u32 as usize);
                let fine = at as f64 == *i && self.plain_index();
                let v = r!(s).clone();
                let x = self.heap.obj_mut(id);
                if !fine || x.flags & (flag::SPARSE | flag::EXOTIC | flag::FROZEN) != 0 {
                    return None;
                }
                if let Some(old) = x.elems.get_mut(at) {
                    if old.is_empty() {
                        return None;
                    }
                    *old = v;
                } else {
                    let odd = flag::ARRAY | flag::FIXED | flag::LENGTH_FIXED | flag::PROTO;
                    if at != x.elems.len() || x.flags & odd != flag::ARRAY {
                        return None;
                    }
                    x.elems.push(v);
                    self.heap.bytes += 16;
                }
            }
            Add { d, a, b } => {
                let (a, b) = (r!(a).clone(), r!(b).clone());
                r!(d) = self.add_simple(&a, &b)?;
            }
            AddI { d, a, v } => {
                let a = r!(a).clone();
                r!(d) = self.add_simple(&a, &Value::Num(v as f64))?;
            }
            Sub { d, a, b } => r!(d) = simple_math(Math::Sub, &r!(a), &r!(b))?,
            Mul { d, a, b } => r!(d) = simple_math(Math::Mul, &r!(a), &r!(b))?,
            Div { d, a, b } => r!(d) = simple_math(Math::Div, &r!(a), &r!(b))?,
            Mod { d, a, b } => r!(d) = simple_math(Math::Mod, &r!(a), &r!(b))?,
            BitAnd { d, a, b } => r!(d) = simple_math(Math::And, &r!(a), &r!(b))?,
            BitOr { d, a, b } => r!(d) = simple_math(Math::Or, &r!(a), &r!(b))?,
            BitXor { d, a, b } => r!(d) = simple_math(Math::Xor, &r!(a), &r!(b))?,
            Shl { d, a, b } => r!(d) = simple_math(Math::Shl, &r!(a), &r!(b))?,
            Shr { d, a, b } => r!(d) = simple_math(Math::Shr, &r!(a), &r!(b))?,
            UShr { d, a, b } => r!(d) = simple_math(Math::UShr, &r!(a), &r!(b))?,
            AddN { d, a, v } => {
                r!(d) = Value::Num(simple_number(&r!(a))? + v as f64);
            }
            MulI { d, a, v } => {
                r!(d) = Value::Num(simple_number(&r!(a))? * v as f64);
            }
            BitAndI { d, a, v } => {
                r!(d) = simple_math(Math::And, &r!(a), &Value::Num(v as f64))?;
            }
            BitOrI { d, a, v } => {
                r!(d) = simple_math(Math::Or, &r!(a), &Value::Num(v as f64))?;
            }
            ShlI { d, a, v } => r!(d) = simple_math(Math::Shl, &r!(a), &Value::Num(v as f64))?,
            ShrI { d, a, v } => r!(d) = simple_math(Math::Shr, &r!(a), &Value::Num(v as f64))?,
            UShrI { d, a, v } => {
                r!(d) = simple_math(Math::UShr, &r!(a), &Value::Num(v as f64))?;
            }
            Lt { d, a, b } => {
                let o = simple_order(&r!(a), &r!(b))?;
                r!(d) = Value::Bool(o.is_some_and(|o| o.is_lt()));
            }
            Le { d, a, b } => {
                let o = simple_order(&r!(a), &r!(b))?;
                r!(d) = Value::Bool(o.is_some_and(|o| o.is_le()));
            }
            Gt { d, a, b } => {
                let o = simple_order(&r!(a), &r!(b))?;
                r!(d) = Value::Bool(o.is_some_and(|o| o.is_gt()));
            }
            Ge { d, a, b } => {
                let o = simple_order(&r!(a), &r!(b))?;
                r!(d) = Value::Bool(o.is_some_and(|o| o.is_ge()));
            }
            _ => return None,
        }
        Some(())
    }

    /// Whether an array inherits from the usual prototypes, and these have no
    /// numbered properties.
    fn usual_array(&self, o: ObjId) -> bool {
        self.plain_index() && self.heap.proto_of(o) == Some(self.heap.protos.0[P::Array as usize])
    }

    /// A property that is just a value, wherever it is inherited from.
    fn look_up(&mut self, start: ObjId, k: Key) -> Option<Value> {
        let mut at = start;
        loop {
            let x = self.heap.obj(at);
            if x.flags & (flag::EXOTIC | flag::LAZY) != 0
                || (x.flags & flag::ARRAY != 0 && k == Key::Str(crate::names::LENGTH))
            {
                return None;
            }
            if let Some((slot, _)) = self.heap.find(at, k) {
                let v = &self.heap.obj(at).slots[slot as usize];
                return (!matches!(v, Value::Accessor(_))).then(|| v.clone());
            }
            match self.heap.proto_of(at) {
                Some(p) => at = p,
                None => return Some(Value::Undefined),
            }
        }
    }

    fn add_simple(&mut self, a: &Value, b: &Value) -> Option<Value> {
        if matches!(a, Value::Str(_)) || matches!(b, Value::Str(_)) {
            let (a, b) = (self.simple_text(a)?, self.simple_text(b)?);
            return self.concat(&a, &b).ok().map(Value::Str);
        }
        Some(Value::Num(simple_number(a)? + simple_number(b)?))
    }
    fn simple_text(&mut self, v: &Value) -> Option<crate::string::JsStr> {
        match v {
            Value::Str(s) => Some(s.clone()),
            Value::Num(_) | Value::Undefined | Value::Null | Value::Bool(_) => self.to_str(v).ok(),
            _ => None,
        }
    }
}

fn simple_math(op: Math, a: &Value, b: &Value) -> Option<Value> {
    Some(Value::Num(num_op(op, simple_number(a)?, simple_number(b)?)))
}

fn simple_number(v: &Value) -> Option<f64> {
    Some(match v {
        Value::Num(x) => *x,
        Value::Undefined => f64::NAN,
        Value::Null => 0.0,
        Value::Bool(b) => *b as u8 as f64,
        Value::Str(s) => crate::conv::string_to_number(s),
        _ => return None,
    })
}

fn simple_order(a: &Value, b: &Value) -> Option<Option<std::cmp::Ordering>> {
    if let (Value::Str(a), Value::Str(b)) = (a, b) {
        return Some(Some(a.cmp(b)));
    }
    Some(simple_number(a)?.partial_cmp(&simple_number(b)?))
}

native! {
    /// Do an instruction the way the interpreter does.
    fn long(vm: *mut Vm, pc: usize, back: usize) -> u32 {
        careful(vm, |vm| vm.long(pc, back))
    }

    /// A call, for which machine code has no short way.
    fn call(vm: *mut Vm, pc: usize, back: usize) -> u32 {
        careful(vm, |vm| {
            let f = vm.frames.top();
            let base = f.base as usize;
            if let Op::Call { d, base: b, n } = f.code.ops[pc] {
                let at = base + b as usize + 1;
                if let Value::Obj(id) = vm.stack[at - 1] {
                    if let Kind::Native(x) = &vm.heap.objs[id.0 as usize].kind {
                        let (x, argc) = (x.f, n as usize);
                        #[cfg(feature = "stats")]
                        crate::stats::asked("native", &vm.frames.top().code, pc);
                        let f = vm.frames.top();
                        f.pc = pc as u32 + 1;
                        vm.pc = pc;
                        vm.sp = at + 1 + argc;
                        let args = Args { at, n: argc, target: None };
                        let r = vm.call_native(x, args).and_then(|v| {
                            vm.stack[base + d as usize] = v;
                            vm.sp = base + vm.frames.top().code.registers as usize;
                            vm.step()?;
                            Ok(Flow::Next)
                        });
                        return vm.done(r, false, 0, 0);
                    }
                }
            }
            vm.long(pc, back)
        })
    }

    /// `new`: usually a function that has made objects before.
    fn new(vm: *mut Vm, pc: usize, back: usize) -> u32 {
        careful(vm, |vm| {
            let f = vm.frames.top();
            let base = f.base as usize;
            let Op::New { d, base: b, n } = f.code.ops[pc] else {
                return vm.long(pc, back);
            };
            let at = base + b as usize + 1;
            let Value::Obj(id) = vm.stack[at - 1] else {
                return vm.long(pc, back);
            };
            let x = &vm.heap.objs[id.0 as usize];
            let Kind::Function(c) = &x.kind else {
                return vm.long(pc, back);
            };
            let m = c.made;
            let known = m.of == x.shape
                && m.room != Made::NOT_MADE
                && at + n as usize + 2 * WINDOW < vm.stack.len()
                && vm.frames.len() < vm.limits.frames
                && matches!(x.slots[m.slot as usize], Value::Obj(p) if p.0 == m.proto);
            if !known {
                return vm.long(pc, back);
            }
            #[cfg(feature = "stats")]
            crate::stats::asked("new", &vm.frames.top().code, pc);
            let env = c.env.0;
            let next = c.proto.code.get().expect("code that ran already").clone();
            let o = vm.heap.alloc_with(m.shape, 0, Kind::Ordinary);
            if m.room > 0 {
                vm.heap.objs[o.0 as usize].slots.reserve_exact(m.room as usize);
            }
            vm.stack[at] = Value::Obj(o);
            let (argc, params) = (n as usize, next.params as usize);
            if argc < params {
                vm.stack[at + 1 + argc..=at + params].fill(Value::Undefined);
            }
            vm.frames.top().pc = pc as u32 + 1;
            let frames = vm.frames.len();
            let f = vm.frames.one_more();
            if !Rc::ptr_eq(&f.code, &next) {
                f.code = next;
            }
            f.pc = 0;
            f.base = at as u32;
            f.env = env;
            f.func = id.0;
            f.target = Some(id);
            f.argc = n as u32;
            f.ret = d;
            f.flags = CONSTRUCT;
            let r = vm.step().map(|_| Flow::Reload);
            vm.done(r, false, frames, back)
        })
    }

    /// Memory or time may be used up. The function goes on at `pc`.
    fn pause(vm: *mut Vm, pc: usize) -> u32 {
        careful(vm, |vm| {
            let f = vm.frames.top();
            f.pc = pc as u32;
            let top = f.base as usize + f.code.registers as usize;
            vm.pc = pc;
            vm.sp = top;
            let r = vm.step_slow().map(|_| Flow::Next);
            vm.done(r, false, 0, 0)
        })
    }

    /// 0 if it could be done.
    fn light(vm: *mut Vm, pc: usize) -> u32 {
        (*vm).light(pc).is_none() as u32
    }

    /// Nobody uses what is there any more.
    fn drop_value(v: *mut Value) {
        std::ptr::drop_in_place(v);
        std::ptr::write(v, Value::Undefined);
    }

    fn truthy(v: *const Value) -> u32 {
        (*v).truthy() as u32
    }

    fn same(a: *const Value, b: *const Value) -> u32 {
        (*a).same(&*b) as u32
    }

    fn to_int(v: f64) -> i32 {
        crate::conv::to_int32(v)
    }

    fn rest(a: f64, b: f64) -> f64 {
        crate::ops::modulo(a, b)
    }
}

macro_rules! math {
    ($($n:ident $k:ident |$($a:ident),*| $e:expr;)*) => {
        native! {$(
            fn $n($($a: f64),*) -> f64 { $e }
        )*}
        fn math_address(f: MathFn) -> u64 {
            match f {
                $(MathFn::$k => $n as *const () as u64,)*
            }
        }
    };
}
math! {
    m_sqrt Sqrt |x| x.sqrt();
    m_abs Abs |x| x.abs();
    m_floor Floor |x| x.floor();
    m_ceil Ceil |x| x.ceil();
    m_trunc Trunc |x| x.trunc();
    m_round Round |x| crate::builtins::math_round(x);
    m_sin Sin |x| x.sin();
    m_cos Cos |x| x.cos();
    m_tan Tan |x| x.tan();
    m_atan Atan |x| x.atan();
    m_exp Exp |x| x.exp();
    m_log Log |x| x.ln();
    m_atan2 Atan2 |x, y| x.atan2(y);
    m_pow Pow |x, y| crate::ops::power(x, y);
    m_min Min |x, y| crate::builtins::larger(x, y, false);
    m_max Max |x, y| crate::builtins::larger(x, y, true);
    m_imul Imul |x, y| {
        crate::conv::to_int32(x).wrapping_mul(crate::conv::to_int32(y)) as f64
    };
}

macro_rules! addresses {
    ($($a:ident $f:ident)*) => {$(
        fn $a() -> u64 {
            $f as *const () as u64
        }
    )*};
}
addresses! {
    long_address long
    call_address call
    new_address new
    pause_address pause
    light_address light
    drop_address drop_value
    truthy_address truthy
    same_address same
    to_int_address to_int
    rest_address rest
}
