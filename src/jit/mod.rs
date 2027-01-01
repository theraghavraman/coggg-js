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
#[cfg(target_arch = "aarch64")]
mod a64v;
mod asm;
mod comp;
mod flow;
mod inline;
mod layout;
mod mem;
pub(crate) mod re;
mod vec;
pub(crate) mod wa;
#[cfg(target_arch = "x86_64")]
mod x64;
#[cfg(target_arch = "x86_64")]
mod x64v;

use crate::code::{Cache, Code, Constant, Op, LEXICAL, OWN, TYPED};
use crate::heap::*;
use crate::ops::{num_op, Math};
use crate::run::Flow;
use crate::string::QuickMap;
use crate::value::*;
use crate::vm::*;
use layout::*;
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::rc::{Rc, Weak};

/// Text of 16 bits a character, byte by byte.
pub(crate) fn bytes(text: &[u16]) -> &[u8] {
    // SAFETY: the same memory; bytes may be anywhere and have any value.
    unsafe { std::slice::from_raw_parts(text.as_ptr().cast(), text.len() * 2) }
}

/// How many properties an object that has no room left gets room for.
const MORE_ROOM: usize = 4;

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

/// Where a function that was called comes back to, there is a jump right before
/// for when the result is in its place already.
#[cfg(target_arch = "aarch64")]
const LAND: usize = a64::JUMP;
#[cfg(target_arch = "x86_64")]
const LAND: usize = x64::JUMP;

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
/// The function that Rust called is done; what it gives is in `jit.spare`.
const LANDED: u32 = 8;

// What was found out about an instruction.
/// The result doesn't fit a whole number of 32 bits.
const WIDE: u16 = 1;
/// Let the engine do it.
const LONG: u16 = 2;
/// There are strings (or other simple values) instead of numbers or objects.
const TEXT: u16 = 4;
/// Elements are put at the end.
const APPEND: u16 = 8;
/// Reading a property of an object, though there were texts before.
const THINGS: u16 = APPEND;
/// Too many different shapes.
const MANY: u16 = 16;
/// Values aren't always of the kind the first ones were.
const GENERAL: u16 = 32;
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
/// How much a function has to run before it gets machine code: a round of a
/// loop counts 1, or more if the loop is long.
const COLD: i32 = if cfg!(feature = "eager") { 6 } else { 600 };
const CALL_HEAT: i32 = 4;

/// Making machine code takes longer for a long function, so it has to be run
/// more often before that pays.
fn cold(code: &Code) -> i32 {
    if cfg!(feature = "eager") {
        return COLD;
    }
    (code.ops.len().min(20_000) as i32 * 2).max(COLD)
}

/// Which guess it was.
#[derive(Clone, Copy, PartialEq, Debug)]
enum What {
    Op,
    /// Another kind of value, or another function.
    Guess,
    /// It isn't text.
    Text,
    Shape,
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
    /// The function it is in, if that is done in place.
    unit: u16,
    what: What,
    /// What was known about the instruction when the code was made.
    had: u16,
    count: Cell<u32>,
}

/// Machine code for a function.
#[derive(Default)]
struct Version {
    piece: Option<mem::Piece>,
    exits: Vec<Exit>,
    /// Where to go in at the head of a loop: instruction and place.
    loops: Vec<(u32, u32)>,
    /// Functions it calls, and their code, which stays with it.
    pins: Vec<u32>,
    _codes: Vec<Rc<Code>>,
    /// Functions done in place, after this one. Machine code has their
    /// addresses.
    units: Box<[inline::Unit]>,
}

/// The code of functions written in this one that nobody has but this one.
fn within(c: &Code, mut f: impl FnMut(&Rc<Code>)) {
    for x in &c.constants {
        if let Constant::Function(p) = x {
            if let (1, Some(c)) = (Rc::strong_count(p), p.code.get()) {
                f(c);
            }
        }
    }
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
    /// Older ones may still be under way somewhere. Machine code has the
    /// addresses of these.
    #[allow(clippy::vec_box)]
    versions: Vec<Box<Version>>,
}

impl Learned {
    fn wide_head(&self, t: u32, r: usize) -> bool {
        self.wide.contains(&(t, r as u8))
    }
    fn odd_head(&self, t: u32, r: usize) -> bool {
        self.odd.contains(&(t, r as u8))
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
    /// so, 2 if `this` is an object. The realm it is of is above that, as
    /// only functions of that realm may call it like this.
    how: Cell<u8>,
    /// Below 0: worth it.
    heat: Cell<i32>,
    /// A long function was given more time than others.
    waited: Cell<bool>,
    versions: Cell<u32>,
    learned: RefCell<Option<Box<Learned>>>,
    /// Whether it can be done in place of a call, once somebody asked.
    small: Cell<Option<bool>>,
    /// How it passes its arguments on, the same way.
    pass: Cell<Option<Option<inline::Pass>>>,
}

impl Default for CodeJit {
    fn default() -> Self {
        CodeJit {
            entry: Cell::new(0),
            how: Cell::new(0),
            heat: Cell::new(COLD),
            waited: Cell::new(false),
            versions: Cell::new(0),
            learned: RefCell::default(),
            small: Cell::new(None),
            pass: Cell::new(None),
        }
    }
}

impl std::fmt::Debug for CodeJit {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{} versions", self.versions.get())
    }
}

impl CodeJit {
    /// Count a round of a loop of so many instructions, a long one for more.
    /// `true` if it is time for machine code.
    #[inline(always)]
    pub fn round(&self, long: usize) -> bool {
        let h = self.heat.get() - 1 - (long / 64).min(64) as i32;
        self.heat.set(h);
        h < 0
    }
    #[inline(always)]
    pub fn called(&self) -> bool {
        let h = self.heat.get() - CALL_HEAT;
        self.heat.set(h);
        h < 0
    }
    /// The code of others that its machine code holds.
    fn others(&self, mut f: impl FnMut(&Rc<Code>)) {
        if let Some(l) = &*self.learned.borrow() {
            for v in &l.versions {
                v._codes.iter().for_each(&mut f);
                v.units
                    .iter()
                    .filter_map(|u| u.code.held())
                    .for_each(&mut f);
            }
        }
    }
    /// Functions that this one's machine code relies on while it runs.
    pub fn trace(&self, m: &mut Marker) {
        if let Some(l) = &*self.learned.borrow() {
            let pins = l.versions.iter().flat_map(|v| &v.pins);
            m.objs.extend(pins.map(|p| ObjId(*p)));
        }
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
    pub fn callable(&self, quick: bool, old_this: bool, realm: u32) {
        self.how.set(match (quick && realm < 63, old_this) {
            (false, _) => 0,
            (true, false) => 1 | (realm as u8) << 2,
            (true, true) => 2 | (realm as u8) << 2,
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
    /// Where a function goes that Rust called.
    land: usize,
    /// The function that returned last was called from here; see `Vm::exec`.
    pub back: usize,
    _gate: Option<mem::Piece>,
    /// Functions of the engine that machine code knows.
    known: KnownList,
    /// Functions that machine code calls directly, and whose code that is.
    pins: Vec<(u32, Weak<Code>)>,
    /// All that have machine code.
    made: Vec<Weak<Code>>,
    // For machine code, which finds these by their place:
    regs: *mut Value,
    frame: *mut Frame,
    last_frame: *mut Frame,
    last_regs: *mut Value,
    go: usize,
    spare: [u64; 2],
    version: *const Version,
    // How it ended.
    halt: Option<Halt>,
    value: Value,
    panic: Option<Box<dyn Any + Send>>,
}

impl Drop for Jit {
    /// The engine goes, and all code with it: see `drop_circles`.
    fn drop(&mut self) {
        for c in self.made.drain(..).filter_map(|c| c.upgrade()) {
            c.jit.entry.set(0);
            let l = c.jit.learned.borrow_mut().take();
            drop(l);
        }
    }
}

impl Default for Jit {
    fn default() -> Self {
        use std::ptr::{null, null_mut};
        let mut jit = Jit {
            on: false,
            pool: Default::default(),
            gate: None,
            out: 0,
            land: 0,
            back: 0,
            _gate: None,
            known: KnownList::default(),
            pins: Vec::new(),
            made: Vec::new(),
            regs: null_mut(),
            frame: null_mut(),
            last_frame: null_mut(),
            last_regs: null_mut(),
            go: 0,
            spare: [0; 2],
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
        if !asm::Asm::supported() || std::env::var_os("COGGG_JS_NO_JIT").is_some() {
            return None;
        }
        layout::known()?;
        let mut a = asm::Asm::default();
        let out = a.gate();
        let land = a.label();
        a.bind(land);
        a.land(jit_spare(), LANDED as u64, out);
        if !a.finish() {
            return None;
        }
        let piece = self.pool.add(&a.buf)?;
        self.out = piece.at(a.place(out));
        self.land = piece.at(a.place(land));
        // SAFETY: `gate` wrote a function that takes these arguments.
        self.gate =
            Some(unsafe { std::mem::transmute::<*const (), Gate>(piece.at(0) as *const ()) });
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
        trace_known(&self.known, m);
    }

    /// The built-in functions of another realm.
    pub fn swap_known(&mut self, known: &mut KnownList) {
        std::mem::swap(&mut self.known, known);
    }
}

/// Built-in functions that machine code has a short way for.
pub type KnownList = crate::string::QuickMap<u32, Known>;

pub fn trace_known(known: &KnownList, m: &mut Marker) {
    m.objs.extend(known.keys().map(|k| ObjId(*k)));
}

/// What machine code has a short way for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Known {
    Math(MathFn),
    Push,
    Pop,
    CharCodeAt,
    CharAt,
    FromCharCode,
    CodePointAt,
    /// The methods of `DataView`, for all kinds of numbers.
    ViewGet,
    ViewSet,
    /// `f.call` and `f.apply`: these go on to another function.
    Call,
    Apply,
    /// `new Array()`
    Array,
}

impl Known {
    /// Whether it is done here with so many arguments.
    fn takes(self, n: usize) -> bool {
        match self {
            Known::Pop => n == 0,
            Known::Math(_) | Known::Call | Known::Apply | Known::Array => false,
            Known::ViewGet => n == 1 || n == 2,
            Known::ViewSet => n == 2 || n == 3,
            _ => n == 1,
        }
    }
    /// What kind of value they always give.
    fn gives(self) -> Option<comp::Ty> {
        match self {
            Known::Push | Known::CharCodeAt | Known::CodePointAt | Known::ViewGet => {
                Some(comp::Ty::Num)
            }
            Known::CharAt | Known::FromCharCode => Some(comp::Ty::Str),
            _ => None,
        }
    }
}

/// Functions of `Math` that machine code does itself, or calls directly.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MathFn {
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
    /// Remember which objects the functions are that machine code knows.
    pub(crate) fn note_known(&mut self) {
        let mut all: Vec<_> = (MathFn::ALL.iter())
            .map(|(name, f)| ("Math", *name, Known::Math(*f)))
            .collect();
        all.extend([
            ("Array.prototype", "push", Known::Push),
            ("Array.prototype", "pop", Known::Pop),
            ("String.prototype", "charCodeAt", Known::CharCodeAt),
            ("String.prototype", "charAt", Known::CharAt),
            ("String", "fromCharCode", Known::FromCharCode),
            ("String.prototype", "codePointAt", Known::CodePointAt),
            ("", "Array", Known::Array),
            ("Function.prototype", "call", Known::Call),
            ("Function.prototype", "apply", Known::Apply),
        ]);
        for (get, set) in [
            ("getInt8", "setInt8"),
            ("getUint8", "setUint8"),
            ("getInt16", "setInt16"),
            ("getUint16", "setUint16"),
            ("getInt32", "setInt32"),
            ("getUint32", "setUint32"),
            ("getFloat32", "setFloat32"),
            ("getFloat64", "setFloat64"),
        ] {
            all.push(("DataView.prototype", get, Known::ViewGet));
            all.push(("DataView.prototype", set, Known::ViewSet));
        }
        for (path, name, f) in all {
            let mut at = Some(self.global);
            for k in path.split('.').filter(|p| !p.is_empty()).chain([name]) {
                let k = Key::Str(self.atom(k));
                at = at.and_then(|o| {
                    let (slot, _) = self.heap.find(o, k)?;
                    match (self.heap.obj(o).slots[slot as usize]).get() {
                        V::Obj(id) => Some(id),
                        _ => None,
                    }
                });
            }
            if let Some(id) = at {
                self.jit.known.entry(id.0).or_insert(f);
            }
        }
    }

    /// Memory was collected. Machine code that calls a function which is gone
    /// must not find another one in its place.
    pub(crate) fn unpin(&mut self) {
        let heap = &self.heap;
        self.jit.pins.retain(|(id, code)| {
            let Some(code) = code.upgrade() else {
                return false;
            };
            // Its place may have been given back too (`Heap::sweep`).
            let gone = heap
                .objs
                .get(*id as usize)
                .is_none_or(|o| o.flags & flag::FREE != 0);
            if gone {
                code.jit.entry.set(0);
            }
            !gone
        });
    }

    /// Machine code has the code of the functions that are done in place, and
    /// its own, so that these keep each other. Let go of what nobody else
    /// has any more.
    pub(crate) fn drop_circles(&mut self) {
        self.jit.made.retain(|c| c.strong_count() > 0);
        // The functions with machine code and those written in them, and by
        // how many others than these each is had.
        let mut all: Vec<Rc<Code>> = Vec::new();
        let mut place: QuickMap<*const Code, usize> = QuickMap::default();
        let mut add = |c: Rc<Code>, all: &mut Vec<Rc<Code>>| {
            if let Entry::Vacant(e) = place.entry(Rc::as_ptr(&c)) {
                e.insert(all.len());
                all.push(c);
            }
        };
        (self.jit.made.iter().filter_map(Weak::upgrade)).for_each(|c| add(c, &mut all));
        let mut i = 0;
        while let Some(c) = all.get(i).cloned() {
            within(&c, |x| add(x.clone(), &mut all));
            i += 1;
        }
        let mut had: Vec<usize> = all.iter().map(|c| Rc::strong_count(c) - 1).collect();
        for c in &all {
            within(c, |x| had[place[&Rc::as_ptr(x)]] -= 1);
            c.jit.others(|x| {
                if let Some(i) = place.get(&Rc::as_ptr(x)) {
                    had[*i] -= 1;
                }
            });
        }
        // What those need that somebody has stays too.
        let mut stays: Vec<bool> = had.iter().map(|n| *n > 0).collect();
        let mut open: Vec<usize> = (0..all.len()).filter(|i| stays[*i]).collect();
        while let Some(i) = open.pop() {
            let mut keep = |x: &Rc<Code>| {
                if let Some(i) = place.get(&Rc::as_ptr(x)) {
                    if !std::mem::replace(&mut stays[*i], true) {
                        open.push(*i);
                    }
                }
            };
            within(&all[i], &mut keep);
            all[i].jit.others(keep);
        }
        for (c, _) in all.iter().zip(&stays).filter(|x| !x.1) {
            c.jit.entry.set(0);
            let l = c.jit.learned.borrow_mut().take();
            drop(l);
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
        let more = cold(&code) - COLD;
        if more > 0 && !j.waited.replace(true) {
            j.heat.set(more);
            return None;
        }
        for _ in 0..2 {
            if j.entry.get() == 0 && self.compile(&code, pc).is_none() {
                #[cfg(feature = "stats")]
                if std::env::var_os("CJS_JIT").is_some() {
                    let (n, r) = (code.ops.len(), code.registers);
                    eprintln!("not made: {n} instructions, {r} registers");
                }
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

    fn compile(&mut self, code: &Rc<Code>, pc: usize) -> Option<()> {
        let base = self.frames.top().base as usize;
        let j = &code.jit;
        j.versions.set(j.versions.get() + 1);
        let mut l = j.learned.borrow_mut();
        let l = l.get_or_insert_default();
        l.hints(code.ops.len());
        let mut v = Box::new(Version::default());
        // Only parameters have a value when a function begins.
        let peek = if pc == 0 {
            code.params as usize + 1
        } else {
            code.registers as usize
        };
        let peek = &self.stack[base..base + peek];
        let top = &self.frames[self.frames.len() - 1];
        let (func, target) = (top.func, top.target);
        let env = match self.heap.objs.get(func as usize).map(|x| &x.kind) {
            Some(Kind::Function(c)) => Some(c.env.0),
            _ => None,
        };
        let id = &*v as *const Version as usize;
        let mut done = comp::Comp::new(self, code, l, peek, env, id, self.jit.out)?;
        done.runs(func, target);
        let done = done.run()?;
        self.jit
            .pins
            .extend(done.pins.iter().map(|p| (*p, Rc::downgrade(code))));
        let piece = self.jit.pool.add(&done.code)?;
        #[cfg(feature = "stats")]
        if std::env::var_os("CJS_JIT").is_some() {
            let source = code.source.as_ref();
            let line = source.map_or(0, |s| s.place(code.place(0)).0);
            let (n, size) = (j.versions.get(), done.code.len());
            let ops = code.ops.len();
            eprintln!(
                "made: line {line}, version {n}, {ops} -> {size}, epoch {}, at {:x}",
                self.heap.epoch,
                piece.at(0)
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
        v.pins = done.pins;
        // Its own code is there as long as this is.
        v._codes = done.codes;
        v._codes.retain(|c| !Rc::ptr_eq(c, code));
        v.units = done.units;
        v.units.iter_mut().for_each(|u| u.code.belongs_to(code));
        v.loops = done.loops;
        v.loops.sort_unstable();
        if l.versions.is_empty() {
            self.jit.made.push(Rc::downgrade(code));
        }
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
                    let back = std::mem::take(&mut self.jit.back);
                    if back == 0 {
                        return Ok(Flow::Reload);
                    }
                    to = back - LAND;
                }
                CALLED => {
                    let f = self.frames.top();
                    let (base, argc) = (f.base as usize, f.argc as usize);
                    let params = f.code.params as usize;
                    let registers = f.code.registers as usize;
                    if argc < params {
                        self.stack[base + 1 + argc..=base + params].fill(Value::Undefined);
                    }
                    self.take_extra();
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
                FAILED => return Err(self.jit.halt.take().expect("an error")),
                LANDED => {
                    let mut v = self.landed();
                    let f = self.frames.top();
                    if f.flags & CONSTRUCT != 0 && !matches!(v.get(), V::Obj(_)) {
                        v = self.stack[f.base as usize].clone();
                    }
                    f.more = None;
                    self.frames.leave();
                    self.signal = Signal::Done;
                    return Ok(Flow::Return(v));
                }
                RETURNED => return Ok(Flow::Return(std::mem::take(&mut self.jit.value))),
                LEFT => {
                    self.left(how >> 8);
                    return Ok(Flow::Reload);
                }
                _ => match self.jit.panic.take() {
                    Some(p) => resume_unwind(p),
                    None => unreachable!("machine code came back with {how:#x}"),
                },
            }
        }
    }

    /// What a function gave that is done.
    #[inline]
    fn landed(&self) -> Value {
        // SAFETY: machine code has put the 8 bytes of a value there, with
        // whatever count it owns, which nobody else has.
        unsafe { std::ptr::read(self.jit.spare.as_ptr().cast::<Value>()) }
    }

    /// Where the function that Rust has just entered begins in machine code,
    /// if it has some and is a usual one.
    #[inline]
    pub(crate) fn quick_entry(&mut self) -> Option<usize> {
        let land = self.jit.land;
        let f = self.frames.top();
        let to = f.code.jit.entry.get();
        let usual = f.flags & !CONSTRUCT == ENTRY
            && f.pc == 0
            && (f.more.as_ref()).is_none_or(|m| m.co.is_none() && m.promise.is_none());
        if to == 0 || !usual {
            return None;
        }
        f.back = land;
        Some(to)
    }

    /// The function that machine code called is done, and the caller has its
    /// result: go on there.
    pub(crate) fn run_back(&mut self, back: usize) -> Res<Flow> {
        self.run_native(back - LAND)
    }

    /// Tell machine code where things are now.
    fn sync(&mut self) {
        let most = self.limits.frames;
        self.frames.room(&self.nothing, inline::DEEPEST);
        let base = self.frames.top().base as usize;
        let n = self.frames.len();
        let (frames, all) = self.frames.raw();
        // SAFETY: the places are within their lists: `n` frames are under way,
        // and a function has a window of registers on the stack.
        unsafe {
            self.jit.frame = frames.add(n - 1);
            // Some are left over for functions done in place.
            let all = all - inline::DEEPEST;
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
        let whole = self.frames.top().code.clone();
        let unit = &v.units[e.unit as usize];
        self.step_out(&v.units, e.unit as usize);
        if e.unit == 0 {
            // The interpreter goes on before the arguments were passed on: it
            // needs the object they are in.
            if let Some(p) = whole.passes().filter(|p| p.made < e.pc && e.pc <= p.call) {
                #[cfg(feature = "stats")]
                crate::stats::asked("pass left", &whole, e.pc as usize);
                let base = self.frames.top().base as usize;
                let o = Value::Obj(self.make_arguments(p.mapped));
                if e.pc > p.moved {
                    self.stack[base + p.to as usize] = o.clone();
                }
                self.stack[base + p.reg as usize] = o;
            }
        }
        if let Some(p) = unit.pass.filter(|p| e.pc <= p.call) {
            self.make_passed(unit, &p, e.pc);
            // It isn't as easy as it looked: call it next time.
            let caller = Rc::clone(&v.units[unit.parent as usize].code);
            let mut l = caller.jit.learned.borrow_mut();
            let l = l.get_or_insert_default();
            l.hints(caller.ops.len())[unit.call as usize] |= GENERAL;
        }
        let f = self.frames.top();
        f.pc = e.pc;
        if what == What::Return {
            return;
        }
        let base = f.base as usize;
        let code = f.code.clone();
        // What runs is the code of the function that others are part of.
        let j = &whole.jit;
        let n = e.count.get() + 1;
        e.count.set(n);
        let late = j.versions.get() > MANY_VERSIONS;
        if n < PATIENCE && !(late && n > 2) || j.versions.get() >= MOST_VERSIONS {
            return;
        }
        // At the heads of loops registers are counted from the first one's.
        let first = base - v.units[e.unit as usize].at as usize;
        let r = |r: u8| &self.stack[first + r as usize];
        let head = matches!(what, What::Head(..) | What::Enter(..));
        let from = if head { &whole } else { &code };
        // An older version may still be under way, when a function calls
        // itself. What is wrong there may be known by now.
        let old = {
            let l = whole.jit.learned.borrow();
            let last = l.as_ref().and_then(|l| l.versions.last());
            !last.is_some_and(|x| std::ptr::eq(&**x, v))
        };
        let mut l = from.jit.learned.borrow_mut();
        let l = l.get_or_insert_default();
        let num = |v: &Value| matches!(v.get(), V::Num(_));
        match what {
            What::Head(t, x) | What::Enter(t, x) => {
                let at = (t, x);
                if old && (l.wide.contains(&at) || l.odd.contains(&at)) {
                    return;
                }
                if !num(r(x)) || !l.wide.insert(at) {
                    l.odd.insert(at);
                }
            }
            _ => {
                let h = match what {
                    What::Wide => WIDE,
                    What::Guess => GENERAL,
                    What::Text => match code.ops[pc] {
                        Op::Get { o, .. } | Op::Length { o, .. }
                            if matches!((self.stack[base + o as usize]).get(), V::Obj(_)) =>
                        {
                            THINGS
                        }
                        _ => LONG,
                    },
                    What::Shape => self.shape_hint(&code, pc, base, l),
                    What::Op | What::Element => self.op_hint(code.ops[pc], base),
                    _ => LONG,
                };
                let hint = &mut l.hints(code.ops.len())[pc];
                if old && *hint & h == h {
                    return;
                }
                // If that didn't help, nothing will. Late ones give up at once.
                if h == 0 && *hint & AGAIN_MASK != AGAIN_MASK {
                    *hint += AGAIN;
                } else if e.had & h == h || late {
                    note(hint, LONG);
                } else {
                    note(hint, h);
                }
            }
        }
        #[cfg(feature = "stats")]
        if std::env::var_os("CJS_JIT").is_some() {
            let (line, _) = code
                .source
                .as_ref()
                .map_or((0, 0), |s| s.place(code.place(pc)));
            let o = match code.ops[pc] {
                Op::Get { o, .. } => {
                    let v = self.stack[base + o as usize].clone();
                    Some(self.inspect(&v))
                }
                _ => None,
            };
            eprintln!(
                "left: {:?} {what:?} at {pc} (line {line}) {o:.60?} old {old} hint {:x}",
                code.ops[pc], e.had
            );
        }
        // Until there is new code, the interpreter runs it for a while.
        j.entry.set(0);
        let found = what == What::Shape;
        let cold = cold(&whole);
        j.heat.set(if found { cold / 2 } else { cold / 10 });
    }

    /// The function on top was called from machine code. If it can use more
    /// arguments than it has parameters, put the others aside, before their
    /// places are used for something else.
    fn take_extra(&mut self) {
        let f = self.frames.top();
        let (params, argc) = (f.code.params as usize, f.argc as usize);
        let taken = f.more.as_ref().is_some_and(|m| !m.extra.is_empty());
        if f.code.extra && argc > params && !taken {
            let at = f.base as usize + 1;
            f.more().extra = self.stack[at + params..at + argc].to_vec();
        }
    }

    /// The interpreter goes on in a function before that has passed on its
    /// arguments: it needs the object they are in.
    fn make_passed(&mut self, u: &inline::Unit, p: &inline::Pass, pc: u32) {
        let f = self.frames.top();
        let base = f.base as usize;
        let from = base + p.to as usize;
        let given = &self.stack[from..from + u.argc as usize];
        let params = (u.code.params as usize).min(given.len());
        let extra = given[params..].to_vec();
        if !extra.is_empty() {
            f.more().extra = extra;
        }
        if pc > p.made {
            let o = Value::Obj(self.make_arguments(p.mapped));
            if pc > p.moved {
                self.stack[from] = o.clone();
            }
            self.stack[base + p.reg as usize] = o;
        }
    }

    /// The interpreter goes on in a function that was done in place: put
    /// those it is in on the list of frames.
    fn step_out(&mut self, units: &[inline::Unit], u: usize) {
        if u == 0 {
            return;
        }
        let u = &units[u];
        self.step_out(units, u.parent as usize);
        let at = u.at - units[u.parent as usize].at;
        let f = self.frames.top();
        f.pc = u.call + 1;
        let base = f.base + at;
        let next = self.frames.one_more();
        next.code = Rc::clone(&u.code);
        (next.more, next.back, next.pc) = (None, 0, 0);
        (next.base, next.env, next.func) = (base, u.env, u.func);
        (next.target, next.argc, next.ret) = (u.target, u.argc, u.ret);
        next.flags = u.target.map_or(0, |_| CONSTRUCT);
    }

    fn shape_hint(&self, code: &Code, pc: usize, base: usize, l: &mut Learned) -> u16 {
        let (o, ic) = match code.ops[pc] {
            // The private name or the shape guessed was another.
            Op::GetPrivate { .. } | Op::SetPrivate { .. } => return MANY,
            Op::Get { o, ic, .. }
            | Op::Set { o, ic, .. }
            | Op::Define { o, ic, .. }
            | Op::Length { o, ic, .. } => (o, ic),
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
        if c.shape == u32::MAX {
            return LONG;
        }
        // Prototypes have changed since.
        if c.holder != OWN && c.epoch != self.heap.epoch {
            return 0;
        }
        if !all.iter().any(|x| x.shape == c.shape) {
            all.push(c);
        }
        let now = self.heap.epoch;
        all.retain(|c| c.holder == OWN || c.epoch == now);
        if let V::Obj(id) = (self.stack[base + o as usize]).get() {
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
        let text = |v: &Value| matches!(v.get(), V::Str(_));
        let simple = |v: &Value| {
            matches!(
                v.get(),
                V::Num(_) | V::Str(_) | V::Undefined | V::Null | V::Bool(_)
            )
        };
        let pair = |a, b| {
            if simple(r(a)) && simple(r(b)) {
                TEXT
            } else {
                LONG
            }
        };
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
            // No list: the cache knows by now where else a length can be.
            Length { o, .. } if matches!(r(o).get(), V::Obj(_)) => 0,
            GetAt { o, k, .. } => match (r(o).get(), r(k).get()) {
                (V::Str(_), V::Num(_)) => TEXT,
                (V::Obj(o), V::Num(_)) => match &self.heap.obj(o).kind {
                    Kind::Typed(t) => (t.elem as u16 + 1) << ELEM_SHIFT,
                    _ if self.heap.has_flag(o, flag::EXOTIC) => LONG,
                    _ => TEXT,
                },
                (V::Obj(_), V::Str(_)) => TEXT,
                _ => LONG,
            },
            SetAt { o, k, .. } => match (r(o).get(), r(k).get()) {
                (V::Obj(o), V::Num(_)) => match &self.heap.obj(o).kind {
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
    /// `f.call(this, …)` or `f.apply(this, […])`, with `f` where `this` usually
    /// is: put everything where it is for calling `f` itself. `None`, with
    /// nothing changed, if that isn't a function of the program's.
    fn pass_on(&mut self, at: usize, n: usize, list: bool) -> Option<(ObjId, usize)> {
        let V::Obj(f) = self.stack[at].get() else {
            return None;
        };
        let x = self.heap.obj(f);
        if !matches!(x.kind, Kind::Function(_)) || x.flags & flag::CLASS != 0 {
            return None;
        }
        if n == 0 {
            self.stack[at] = Value::Undefined;
            return Some((f, 0));
        }
        if !list {
            self.stack[at..=at + n].rotate_left(1);
            return Some((f, n - 1));
        }
        let argc = match (self.stack[at + 2]).get() {
            _ if n == 1 => 0,
            V::Undefined | V::Null => 0,
            V::Obj(o) => {
                let x = self.heap.obj(o);
                // An array, or `arguments` nobody has changed.
                let fine = match x.kind {
                    Kind::Array => self.simple(o),
                    Kind::Arguments => {
                        let shapes = &self.arguments_shapes;
                        let usual =
                            |s: &Option<(u32, Value)>| s.as_ref().is_some_and(|s| s.0 == x.shape);
                        x.flags & (flag::SPARSE | flag::EXOTIC) == 0
                            && shapes.iter().any(usual)
                            && matches!(x.slots.first().map(|v| v.get()), Some(V::Num(n)) if n == x.elems.len() as f64)
                    }
                    _ => false,
                };
                let room = at + x.elems.len() + 2 * WINDOW < self.stack.len();
                if !fine || !room || x.elems.iter().any(|v| v.is_empty()) {
                    return None;
                }
                let n = x.elems.len();
                self.stack[at] = self.stack[at + 1].clone();
                self.stack[at + 1..=at + n].clone_from_slice(&x.elems);
                return Some((f, n));
            }
            _ => return None,
        };
        self.stack[at] = self.stack[at + 1].clone();
        Some((f, argc))
    }

    /// `f.apply(this, arguments)` in machine code that has not made
    /// `arguments` (see `inline::Pass`): `f` is called with the arguments of
    /// the function this is in, from where they are. Anything else, and the
    /// object is made after all, and the call is done as usual.
    fn pass_args(&mut self, p: inline::Pass, pc: usize, back: usize) -> u32 {
        let f = self.frames.top();
        let base = f.base as usize;
        let Op::Call { d, base: b, .. } = f.code.ops[pc] else {
            unreachable!("a call")
        };
        let at = base + b as usize + 1;
        let apply = match (self.stack[at - 1].get(), self.stack[at].get()) {
            (V::Obj(a), V::Obj(t)) => {
                let x = self.heap.obj(t);
                let fine = matches!(x.kind, Kind::Function(_)) && x.flags & flag::CLASS == 0;
                (fine && self.jit.known.get(&a.0) == Some(&Known::Apply)).then_some(t)
            }
            _ => None,
        };
        let f = self.frames.top();
        let have = (f.argc).min(f.code.params) as usize;
        let extra = f.more.as_ref().map_or(0, |m| m.extra.len());
        let argc = have + extra;
        // The parameters are below the registers the call uses (`Pass::find`).
        let room = at + argc + 2 * WINDOW < self.stack.len() && base + 1 + have <= at;
        match apply {
            Some(t) if room => {
                self.stack[at] = self.stack[at + 1].clone();
                let (low, high) = self.stack.split_at_mut(at + 1);
                high[..have].clone_from_slice(&low[base + 1..base + 1 + have]);
                if let Some(m) = &self.frames.top().more {
                    high[have..argc].clone_from_slice(&m.extra);
                }
                self.frames.top().pc = pc as u32 + 1;
                self.pc = pc;
                self.sp = at + 1 + argc;
                let frames = self.frames.len();
                let mut r = Ok(());
                if !self.begin(t, at, argc, d, None) {
                    r = self.enter(t, at, argc, None, d, 0);
                }
                let r = r.and_then(|_| self.step()).map(|_| Flow::Reload);
                self.done(r, false, frames, back)
            }
            _ => {
                #[cfg(feature = "stats")]
                crate::stats::asked("pass made", &self.frames.top().code, pc);
                let o = Value::Obj(self.make_arguments(p.mapped));
                self.stack[base + p.to as usize] = o.clone();
                self.stack[base + p.reg as usize] = o;
                self.long(pc, back)
            }
        }
    }

    /// What `this` is when a constructor begins.
    fn begun(&mut self, m: &Made) -> Value {
        if m.derived {
            return Value::Empty;
        }
        let room = m.room as usize;
        Value::Obj(self.heap.alloc_room(m.shape, 0, Kind::Ordinary, room))
    }

    /// Begin a call the way machine code does, with `new` if there is a
    /// `target`. `false`, with nothing changed, if there is more to do.
    fn begin(&mut self, f: ObjId, at: usize, argc: usize, d: u8, target: Option<ObjId>) -> bool {
        let x = &self.heap.objs[f.0 as usize];
        let Kind::Function(c) = &x.kind else {
            return false;
        };
        let Some(code) = c.proto.code.get() else {
            return false;
        };
        let fine = code.plain
            && code.realm == self.realm
            && (target.is_some() || x.flags & flag::CLASS == 0)
            && (!code.old_this || matches!(self.stack[at].get(), V::Obj(_)))
            && at + argc + 2 * WINDOW < self.stack.len()
            && self.frames.len() < self.limits.frames;
        if !fine {
            return false;
        }
        let params = code.params as usize;
        let mut more = None;
        if argc < params {
            self.stack[at + 1 + argc..=at + params].fill(Value::Undefined);
        } else if code.extra && argc > params {
            more = Some(Box::new(More {
                extra: self.stack[at + 1 + params..=at + argc].to_vec(),
                ..Default::default()
            }));
        }
        let next = self.frames.one_more();
        if !Rc::ptr_eq(&next.code, code) {
            next.code = code.clone();
        }
        next.pc = 0;
        next.base = at as u32;
        next.env = c.env.0;
        next.func = f.0;
        next.target = target;
        next.argc = argc as u32;
        next.ret = d;
        next.flags = target.map_or(0, |_| CONSTRUCT);
        next.more = more;
        true
    }

    /// Call a getter or setter, whose arguments are in place already.
    fn accessor(&mut self, f: ObjId, at: usize, n: usize, d: u8, pc: usize, back: usize) -> u32 {
        let base = self.frames.top().base as usize;
        self.frames.top().pc = pc as u32 + 1;
        self.sp = at + 1 + n;
        if let Kind::Native(x) = &self.heap.obj(f).kind {
            let x = (x.f, x.realm);
            self.stack[at - 1] = Value::Obj(f);
            let args = Args {
                at,
                n,
                target: None,
            };
            let r = self.call_native(x, args).and_then(|v| {
                self.stack[base + d as usize] = v;
                self.sp = base + self.frames.top().code.registers as usize;
                self.step()?;
                Ok(Flow::Next)
            });
            return self.done(r, false, 0, 0);
        }
        let frames = self.frames.len();
        if !self.begin(f, at, n, d, None) {
            return self.long(pc, back);
        }
        let r = self.step().map(|_| Flow::Reload);
        self.done(r, false, frames, back)
    }

    /// A property's value, or its getter. Nothing if it isn't as simple as
    /// that.
    fn getter(&mut self, v: &Value, k: Key) -> Result<Value, Option<ObjId>> {
        let start = match v.get() {
            V::Undefined | V::Null => return Err(None),
            _ => self.proto_for(v).ok_or(None)?,
        };
        if !matches!(v.get(), V::Obj(_)) && k == Key::Str(crate::names::LENGTH) {
            return Err(None);
        }
        match self.look_up(start, k) {
            Some(v) => Ok(v),
            None => Err(self.accessor_of(start, k).and_then(|a| a.get)),
        }
    }
    fn setter(&mut self, o: ObjId, k: Key) -> Option<ObjId> {
        self.accessor_of(o, k)?.set
    }
    /// The accessor that a property is, wherever it is inherited from.
    fn accessor_of(&mut self, start: ObjId, k: Key) -> Option<Accessor> {
        if let Key::Str(name) = k {
            if let Some(p) = self.heap.place_of(start, name) {
                return match (self.heap.at_place(start, p)).get() {
                    V::Accessor(a) => Some(**a),
                    _ => None,
                };
            }
        }
        let mut at = start;
        loop {
            let x = self.heap.obj(at);
            if x.flags & (flag::EXOTIC | flag::LAZY) != 0 {
                return None;
            }
            if let Some((slot, _)) = self.heap.find(at, k) {
                return match (self.heap.obj(at).slots[slot as usize]).get() {
                    V::Accessor(a) => Some(**a),
                    _ => None,
                };
            }
            at = self.heap.proto_of(at)?;
        }
    }

    /// Short ways for some of the engine's own functions.
    #[inline(always)]
    fn known_call(&mut self, k: Known, pc: usize, unit: Option<&inline::Unit>) -> Option<()> {
        let f = self.frames.top();
        let (base, code) = match unit {
            None => (f.base as usize, &f.code),
            Some(u) => ((f.base + u.at) as usize, &*u.code),
        };
        #[cfg(feature = "stats")]
        crate::stats::asked("known", code, pc);
        let Op::Call { d, base: b, n } = code.ops[pc] else {
            return None;
        };
        // The arguments are after `this`.
        let at = base + b as usize + 1;
        let this = &self.stack[at];
        let index = |s: &crate::string::JsStr, v: &Value| match v.get() {
            V::Num(i) if (i as usize) as f64 == i && (i as usize) < s.len() => Some(i as usize),
            _ => None,
        };
        let v = match (k, this.get()) {
            (Known::Push, V::Obj(o)) if n == 1 => {
                let odd = flag::ARRAY
                    | flag::EXOTIC
                    | flag::SPARSE
                    | flag::FROZEN
                    | flag::FIXED
                    | flag::LENGTH_FIXED
                    | flag::PROTO;
                let x = self.heap.obj(o);
                if x.flags & odd != flag::ARRAY || !self.simple(o) {
                    return None;
                }
                let (o, v) = (o, self.stack[at + 1].clone());
                let x = &mut self.heap.obj_mut(o).elems;
                let before = x.capacity();
                x.push(v);
                let (n, more) = (x.len(), x.capacity() - before);
                self.heap.bytes += more * crate::heap::VALUE_BYTES;
                Value::Num(n as f64)
            }
            (Known::Pop, V::Obj(o)) => {
                let odd = flag::ARRAY
                    | flag::EXOTIC
                    | flag::SPARSE
                    | flag::FROZEN
                    | flag::SEALED
                    | flag::FIXED
                    | flag::LENGTH_FIXED
                    | flag::PROTO;
                let x = self.heap.obj(o);
                if x.flags & odd != flag::ARRAY || !self.simple(o) {
                    return None;
                }
                match x.elems.last().map(|v| v.get()) {
                    Some(V::Empty) => return None,
                    None => Value::Undefined,
                    _ => self.heap.obj_mut(o).elems.pop()?,
                }
            }
            (Known::CharCodeAt, V::Str(s)) => {
                Value::Num(s.at(index(&s, &self.stack[at + 1])?) as f64)
            }
            (Known::CodePointAt, V::Str(s)) => {
                let i = index(&s, &self.stack[at + 1])?;
                Value::Num(s.code_point_at(i).0 as f64)
            }
            (Known::ViewGet, V::Obj(o)) => {
                let (V::Obj(f), V::Num(i)) =
                    ((self.stack[at - 1]).get(), (self.stack[at + 1]).get())
                else {
                    return None;
                };
                let little = n > 1 && self.stack[at + 2].truthy();
                self.view_read(f, o, i, little)?
            }
            (Known::ViewSet, V::Obj(o)) => {
                let (V::Obj(f), V::Num(i), V::Num(v)) = (
                    (self.stack[at - 1]).get(),
                    (self.stack[at + 1]).get(),
                    (self.stack[at + 2]).get(),
                ) else {
                    return None;
                };
                let (f, o, i, v) = (f, o, i, v);
                let little = n > 2 && self.stack[at + 3].truthy();
                self.view_write(f, o, i, v, little)?;
                Value::Undefined
            }
            (Known::CharAt, V::Str(s)) => {
                let i = index(&s, &self.stack[at + 1])?;
                let s = s.clone();
                self.char_at(&s, i)
            }
            (Known::FromCharCode, _) => {
                let V::Num(c) = (self.stack[at + 1]).get() else {
                    return None;
                };
                if !(0.0..256.0).contains(&c) {
                    return None;
                }
                Value::Str(self.char_str(c as u8))
            }
            _ => return None,
        };
        self.stack[base + d as usize] = v;
        Some(())
    }

    /// Call a function from Rust whose arguments are on the stack, if it has
    /// machine code.
    #[inline]
    pub(crate) fn call_quick(&mut self, f: ObjId, at: usize, argc: usize) -> Option<Res<Value>> {
        let Kind::Function(c) = &self.heap.obj(f).kind else {
            return None;
        };
        let code = c.proto.code.get()?;
        let to = code.jit.entry.get();
        if to == 0
            || code.realm != self.realm
            || crate::stack::low()
            || !self.begin(f, at, argc, 0, None)
        {
            return None;
        }
        let top = self.frames.top();
        top.flags = ENTRY;
        top.back = self.jit.land;
        Some(self.run_from(to))
    }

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
                let more = f.more.as_ref();
                let usual = f.flags & !CONSTRUCT == 0
                    && more.is_none_or(|m| m.co.is_none() && m.promise.is_none());
                f.back = if usual { back } else { 0 };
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
    fn light(&mut self, pc: usize, unit: Option<&inline::Unit>) -> Option<()> {
        use Op::*;
        let f = self.frames.top();
        let (base, env, code) = match unit {
            None => (f.base as usize, f.env, &*f.code as *const Code),
            Some(u) => ((f.base + u.at) as usize, u.env, &**u.code as *const Code),
        };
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
            Call { base: b, .. } => {
                let V::Obj(f) = r!(b).get() else {
                    return None;
                };
                let k = *self.jit.known.get(&f.0)?;
                self.known_call(k, pc, unit)?;
            }
            // The object for a constructor that is done in place.
            New { d, base: b, .. } => {
                let V::Obj(f) = r!(b).get() else {
                    return None;
                };
                if self.jit.known.get(&f.0) == Some(&Known::Array) {
                    r!(d) = Value::Obj(self.heap.alloc_empty_array(1));
                    return Some(());
                }
                let m = self.heap.made(f)?;
                r!(b + 1) = self.begun(&m);
            }
            NewObject { d, room } => {
                let shape = self.heap.plain_shape();
                let room = room as usize;
                r!(d) = Value::Obj(self.heap.alloc_room(shape, 0, Kind::Ordinary, room));
            }
            NewArray { d, room } => {
                r!(d) = Value::Obj(self.heap.alloc_empty_array(room as usize));
            }
            Push { a, s } => {
                if let V::Obj(o) = r!(a).get() {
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
            Args { d, mapped } => {
                r!(d) = Value::Obj(self.make_arguments(mapped));
            }
            PushEnv { vars, total } => {
                let env = self
                    .heap
                    .alloc_scope(EnvId(env), vars as usize, total as usize);
                self.frames.top().env = env.0;
            }
            PopEnv { n } => {
                let mut env = env;
                for _ in 0..n {
                    env = self.heap.envs[env as usize].parent;
                }
                self.frames.top().env = env;
            }
            CloneEnv => {
                self.frames.top().env = self.heap.copy_scope(EnvId(env)).0;
            }
            SaveEnv { d } => r!(d) = Value::Env(EnvId(env)),
            RestoreEnv { s } => {
                if let V::Env(e) = r!(s).get() {
                    self.frames.top().env = e.0;
                }
            }
            GetFields { d, class } => {
                let V::Obj(c) = r!(class).get() else {
                    return None;
                };
                let Kind::Function(x) = &self.heap.obj(c).kind else {
                    return None;
                };
                r!(d) = x.fields.map_or(Value::Undefined, Value::Obj);
            }
            TypeOf { d, s } => {
                let a = self.type_of(&r!(s));
                r!(d) = Value::Str(self.heap.atoms.str(a).clone());
            }
            ToKey { d, s } => {
                let (V::Str(_) | V::Num(_) | V::Sym(_)) = r!(s).get() else {
                    return None;
                };
                r!(d) = r!(s).clone();
            }
            Text { d, from, n } => {
                let mut all = crate::string::JsStr::empty();
                for i in 0..n {
                    let v = r!(from + i).clone();
                    let v = self.simple_text(&v)?;
                    all = if i == 0 {
                        v
                    } else {
                        self.concat(&all, &v).ok()?
                    };
                }
                r!(d) = Value::Str(all);
            }
            ToText { d, s } => {
                let v = r!(s).clone();
                r!(d) = Value::Str(self.simple_text(&v)?);
            }
            InstanceOf { d, a, b } => {
                let V::Obj(class) = r!(b).get() else {
                    return None;
                };
                let o = match r!(a).get() {
                    V::Obj(o) => Some(o),
                    _ => None,
                };
                r!(d) = Value::Bool(self.quick_instance(o, class)?);
            }
            Get { d, o, ic } => {
                let start = match r!(o).get() {
                    V::Obj(o) => o,
                    V::Str(_) => self.heap.protos.0[P::String as usize],
                    _ => return None,
                };
                r!(d) = self.look_up(start, Key::Str(code.names[ic as usize]))?;
            }
            Set { o, s, ic } => {
                let V::Obj(id) = r!(o).get() else {
                    return None;
                };
                let (name, v) = (code.names[ic as usize], r!(s).clone());
                let Err(v) = self.heap.set_again(id, name, v) else {
                    return Some(());
                };
                // Nobody else may have a say in it.
                let odd = flag::EXOTIC | flag::ARRAY | flag::DICT;
                let odd = odd | flag::PROTO | flag::FIXED | flag::LAZY;
                if self.heap.obj(id).flags & odd != 0 {
                    return None;
                }
                let place = self.heap.place_of(id, name)?.0;
                if place != crate::heap::NOWHERE && place != OWN {
                    return None;
                }
                if place == OWN {
                    let (_, attrs) = self.heap.find(id, Key::Str(name))?;
                    if attrs & crate::heap::ACC != 0 {
                        return None;
                    }
                }
                let o = Value::Obj(id);
                self.set_slow(code, &o, v, ic).ok()?;
            }
            GetPrivate { d, o, k } => {
                let (V::Obj(id), V::Sym(s)) = ((r!(o)).get(), (r!(k)).get()) else {
                    return None;
                };
                let (id, s) = (id, s);
                let slot = self.heap.private_place(id, s)?;
                let v = self.heap.obj(id).slots[slot as usize].clone();
                if matches!(v.get(), V::Accessor(_)) {
                    return None;
                }
                r!(d) = v;
            }
            SetPrivate { o, k, s } => {
                let (V::Obj(id), V::Sym(k)) = ((r!(o)).get(), (r!(k)).get()) else {
                    return None;
                };
                let (id, k, v) = (id, k, r!(s).clone());
                self.heap.set_private(id, k, v).ok()?;
            }
            AddPrivate { o, k, s }
            | AddPrivateMethod {
                o,
                k,
                f: s,
                kind: 0,
            } => {
                let (V::Obj(id), V::Sym(k)) = ((r!(o)).get(), (r!(k)).get()) else {
                    return None;
                };
                let (id, k, v) = (id, k, r!(s).clone());
                let odd = self.heap.obj(id).flags & flag::FIXED != 0;
                if odd || self.heap.find(id, Key::Sym(k)).is_some() {
                    return None;
                }
                let attrs = match op {
                    AddPrivate { .. } => crate::heap::W,
                    _ => 0,
                };
                self.heap.add_private(id, k, v, attrs);
            }
            GetAt { d, o, k } => match ((r!(o)).get(), (r!(k)).get()) {
                (V::Str(s), V::Num(i)) => {
                    let at = i as usize;
                    if at as f64 != i {
                        return None;
                    }
                    if at >= s.len() {
                        // Not there; nor in what it inherits from?
                        let p = self.heap.obj(self.heap.protos.0[P::String as usize]);
                        let none = p.elems.is_empty() && p.flags & flag::SPARSE == 0;
                        let usual = self.heap.proto_of(self.heap.protos.0[P::String as usize])
                            == Some(self.heap.protos.0[P::Object as usize]);
                        if !none || !usual || !self.plain_index() {
                            return None;
                        }
                        r!(d) = Value::Undefined;
                        return Some(());
                    }
                    let s = s.clone();
                    r!(d) = self.char_at(&s, at);
                }
                (V::Obj(o), V::Num(i)) => {
                    let at = i as u32;
                    let x = self.heap.obj(o);
                    if at as f64 != i || x.flags & (flag::EXOTIC | flag::SPARSE) != 0 {
                        return None;
                    }
                    let v = match x.elems.get(at as usize) {
                        Some(v) if !v.is_empty() => v.clone(),
                        // Not there; nor in what it inherits from?
                        _ if x.flags & flag::ARRAY != 0 && self.usual_array(o) => Value::Undefined,
                        _ => return None,
                    };
                    r!(d) = v;
                }
                (V::Obj(o), V::Str(s)) => {
                    let (o, s) = (o, s.clone());
                    let k = self.key_of(&s);
                    if !matches!(k, Key::Str(_)) {
                        return None;
                    }
                    r!(d) = self.look_up(o, k)?;
                }
                _ => return None,
            },
            SetAt { o, k, s } => {
                let (V::Obj(id), V::Num(i)) = ((r!(o)).get(), (r!(k)).get()) else {
                    return None;
                };
                let (id, at) = (id, i as u32 as usize);
                let there = |v: &Value| !v.is_empty();
                let there = self.heap.obj(id).elems.get(at).is_some_and(there);
                let fine = at as f64 == i && (there || self.usual_array(id));
                let v = r!(s).clone();
                let x = self.heap.obj_mut(id);
                if !fine || x.flags & (flag::SPARSE | flag::EXOTIC | flag::FROZEN) != 0 {
                    return None;
                }
                if let Some(old) = x.elems.get_mut(at) {
                    if old.is_empty() && x.flags & (flag::FIXED | flag::PROTO) != 0 {
                        return None;
                    }
                    *old = v;
                } else {
                    let odd = flag::ARRAY | flag::FIXED | flag::LENGTH_FIXED | flag::PROTO;
                    if x.flags & odd != flag::ARRAY || at > u32::MAX as usize - 1 {
                        return None;
                    }
                    if at == x.elems.len() {
                        x.elems.push(v);
                        self.heap.bytes += 16;
                    } else {
                        self.heap.put_elem(id, at as u32, v, WEC);
                    }
                }
            }
            Add { d, a, b } => {
                let (a, b) = (r!(a).clone(), r!(b).clone());
                r!(d) = self.add_simple(&a, &b)?;
            }
            AddN { d, a, v } => {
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
            // `x - 1` rather than `x + 1`, which might be about text.
            AddI { d, a, v } => {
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

    /// A property that is just a value, wherever it is inherited from.
    fn look_up(&mut self, start: ObjId, k: Key) -> Option<Value> {
        if let Key::Str(name) = k {
            if let Some(p) = self.heap.place_of(start, name) {
                let v = self.heap.at_place(start, p);
                return (!matches!(v.get(), V::Accessor(_))).then(|| v.clone());
            }
        }
        let mut at = start;
        loop {
            let x = self.heap.obj(at);
            let odd = x.flags & flag::EXOTIC != 0 && !matches!(x.kind, Kind::Str(_));
            let sized = x.flags & (flag::ARRAY | flag::EXOTIC) != 0;
            if odd || x.flags & flag::LAZY != 0 || (sized && k == Key::Str(crate::names::LENGTH)) {
                return None;
            }
            if let Some((slot, _)) = self.heap.find(at, k) {
                let v = &self.heap.obj(at).slots[slot as usize];
                return (!matches!(v.get(), V::Accessor(_))).then(|| v.clone());
            }
            match self.heap.proto_of(at) {
                Some(p) => at = p,
                None => return Some(Value::Undefined),
            }
        }
    }

    fn add_simple(&mut self, a: &Value, b: &Value) -> Option<Value> {
        if matches!(a.get(), V::Str(_)) || matches!(b.get(), V::Str(_)) {
            let (a, b) = (self.simple_text(a)?, self.simple_text(b)?);
            return self.concat(&a, &b).ok().map(Value::Str);
        }
        Some(Value::Num(simple_number(a)? + simple_number(b)?))
    }
    fn simple_text(&mut self, v: &Value) -> Option<crate::string::JsStr> {
        match v.get() {
            V::Str(s) => Some(s.clone()),
            V::Num(_) | V::Undefined | V::Null | V::Bool(_) => self.to_str(v).ok(),
            _ => None,
        }
    }
}

fn simple_math(op: Math, a: &Value, b: &Value) -> Option<Value> {
    Some(Value::Num(num_op(op, simple_number(a)?, simple_number(b)?)))
}

fn simple_number(v: &Value) -> Option<f64> {
    Some(match v.get() {
        V::Num(x) => x,
        V::Undefined => f64::NAN,
        V::Null => 0.0,
        V::Bool(b) => b as u8 as f64,
        V::Str(s) => crate::conv::string_to_number(&s),
        _ => return None,
    })
}

fn simple_order(a: &Value, b: &Value) -> Option<Option<std::cmp::Ordering>> {
    if let (V::Str(a), V::Str(b)) = (a.get(), b.get()) {
        return Some(Some(a.cmp(&b)));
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
            if let Some(p) = f.code.passes().filter(|p| p.call as usize == pc) {
                return vm.pass_args(p, pc, back);
            }
            if let Op::Call { d, base: b, n } = f.code.ops[pc] {
                let at = base + b as usize + 1;
                if let V::Obj(id) = (vm.stack[at - 1]).get() {
                    if let Kind::Native(x) = &vm.heap.objs[id.0 as usize].kind {
                        let x = (x.f, x.realm);
                        let known = vm.jit.known.get(&id.0).copied();
                        if let Some(Known::Call | Known::Apply) = known {
                            let list = known == Some(Known::Apply);
                            if let Some((f, argc)) = vm.pass_on(at, n as usize, list) {
                                vm.frames.top().pc = pc as u32 + 1;
                                vm.pc = pc;
                                vm.sp = at + 1 + argc;
                                let frames = vm.frames.len();
                                let mut r = Ok(());
                                if !vm.begin(f, at, argc, d, None) {
                                    r = vm.enter(f, at, argc, None, d, 0);
                                }
                                let r = r.and_then(|_| vm.step()).map(|_| Flow::Reload);
                                return vm.done(r, false, frames, back);
                            }
                        }
                        let argc = n as usize;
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

    /// Read a property that has no short way. If it has a getter, that is
    /// called.
    fn get(vm: *mut Vm, pc: usize, back: usize) -> u32 {
        careful(vm, |vm| {
            let f = vm.frames.top();
            let (base, code) = (f.base as usize, &f.code);
            let Op::Get { d, o, ic } = code.ops[pc] else {
                return vm.long(pc, back);
            };
            #[cfg(feature = "stats")]
            crate::stats::asked("get", code, pc);
            let k = Key::Str(code.names[ic as usize]);
            let at = base + code.registers as usize + 1;
            let this = vm.stack[base + o as usize].clone();
            match vm.getter(&this, k) {
                Ok(v) => {
                    vm.stack[base + d as usize] = v;
                    vm.done(Ok(Flow::Next), false, 0, 0)
                }
                Err(Some(f)) => {
                    vm.stack[at] = this;
                    vm.pc = pc;
                    vm.accessor(f, at, 0, d, pc, back)
                }
                Err(None) => vm.long(pc, back),
            }
        })
    }

    /// The same for writing one.
    fn set(vm: *mut Vm, pc: usize, back: usize) -> u32 {
        careful(vm, |vm| {
            let f = vm.frames.top();
            let (base, code) = (f.base as usize, &f.code);
            let Op::Set { o, s, ic } = code.ops[pc] else {
                return vm.long(pc, back);
            };
            let k = Key::Str(code.names[ic as usize]);
            let registers = code.registers as u8;
            let at = base + registers as usize + 1;
            let V::Obj(id) = (vm.stack[base + o as usize]).get() else {
                return vm.long(pc, back);
            };
            match vm.setter(id, k) {
                Some(f) => {
                    vm.stack[at] = Value::Obj(id);
                    vm.stack[at + 1] = vm.stack[base + s as usize].clone();
                    vm.pc = pc;
                    vm.accessor(f, at, 1, registers, pc, back)
                }
                None => vm.long(pc, back),
            }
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
            let V::Obj(id) = (vm.stack[at - 1]).get() else {
                return vm.long(pc, back);
            };
            let x = &vm.heap.objs[id.0 as usize];
            if !matches!(x.kind, Kind::Function(_)) {
                let known = vm.jit.known.get(&id.0);
                if n == 0 && known == Some(&Known::Array) {
                    let a = vm.heap.alloc_empty_array(1);
                    vm.stack[base + d as usize] = Value::Obj(a);
                    let r = vm.step().map(|_| Flow::Next);
                    return vm.done(r, false, 0, 0);
                }
                return vm.long(pc, back);
            }
            let Some(m) = vm.heap.made(id) else {
                return vm.long(pc, back);
            };
            #[cfg(feature = "stats")]
            crate::stats::asked("new", &vm.frames.top().code, pc);
            vm.stack[at] = vm.begun(&m);
            let frames = vm.frames.len();
            vm.frames.top().pc = pc as u32 + 1;
            if !vm.begin(id, at, n as usize, d, Some(id)) {
                return vm.long(pc, back);
            }
            let r = vm.step().map(|_| Flow::Reload);
            vm.done(r, false, frames, back)
        })
    }

    /// `super()`.
    fn above(vm: *mut Vm, pc: usize, back: usize) -> u32 {
        careful(vm, |vm| {
            let f = vm.frames.top();
            let base = f.base as usize;
            let Op::Super { d, base: b, n, nt } = f.code.ops[pc] else {
                return vm.long(pc, back);
            };
            let at = base + b as usize + 1;
            let (V::Obj(f), V::Obj(t)) = ((vm.stack[at - 1]).get(), (vm.stack[base + nt as usize]).get())
            else {
                return vm.long(pc, back);
            };
            let (f, t) = (f, t);
            let Some(m) = vm.heap.made(t) else {
                return vm.long(pc, back);
            };
            #[cfg(feature = "stats")]
            crate::stats::asked("super", &vm.frames.top().code, pc);
            let derived = vm.is_derived(f);
            vm.stack[at] = vm.begun(&Made { derived, ..m });
            let frames = vm.frames.len();
            vm.frames.top().pc = pc as u32 + 1;
            if !vm.begin(f, at, n as usize, d, Some(t)) {
                return vm.long(pc, back);
            }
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
    fn light(vm: *mut Vm, pc: usize, unit: *const inline::Unit) -> u32 {
        (*vm).light(pc, unit.as_ref()).is_none() as u32
    }

    /// This is the code of the function a frame is for.
    fn settle(f: *mut Frame, code: usize) {
        // The one that is there belongs to someone else: this is one more. A
        // number may become a pointer with `as`, but not with `transmute`:
        // Rust 1.85 leaves out what follows then.
        let code = (code + layout::COUNTED) as *const Code;
        Rc::increment_strong_count(code);
        (*f).code = Rc::from_raw(code);
    }

    /// More room for an object's properties.
    fn grow(o: *mut Obj) {
        (*o).slots.reserve(MORE_ROOM);
    }

    /// An old object is about to be changed.
    fn note_object(o: *mut Obj, vm: *mut Vm) {
        let heap = &mut (*vm).heap;
        let i = o.offset_from(heap.objs.as_ptr());
        heap.note(ObjId(i as u32));
    }
    /// And an old scope.
    fn note_scope(e: *mut Env, vm: *mut Vm) {
        let heap = &mut (*vm).heap;
        let i = e.offset_from(heap.envs.as_ptr());
        heap.env_mut(EnvId(i as u32));
    }

    /// What a function that is done had besides the usual.
    fn drop_more(f: *mut Frame) {
        (*f).more = None;
    }

    /// A function begins that can use more arguments than it has parameters.
    fn take_extra(_f: *mut Frame, vm: *mut Vm) {
        (*vm).take_extra();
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

macro_rules! known {
    ($($n:ident $k:ident)*) => {
        native! {$(
            fn $n(vm: *mut Vm, pc: usize, unit: *const inline::Unit) -> u32 {
                (*vm).known_call(Known::$k, pc, unit.as_ref()).is_none() as u32
            }
        )*}
        fn known_address(k: Known) -> u64 {
            match k {
                $(Known::$k => $n as *const () as u64,)*
                _ => unreachable!("not one that is called this way"),
            }
        }
    };
}
known! {
    k_push Push
    k_pop Pop
    k_char_code_at CharCodeAt
    k_char_at CharAt
    k_from_char_code FromCharCode
    k_code_point_at CodePointAt
    k_view_get ViewGet
    k_view_set ViewSet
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
    get_address get
    set_address set
    new_address new
    above_address above
    pause_address pause
    light_address light
    settle_address settle
    drop_address drop_value
    grow_address grow
    more_address drop_more
    extra_address take_extra
    note_object_address note_object
    note_scope_address note_scope
    truthy_address truthy
    same_address same
    to_int_address to_int
    rest_address rest
}
