//! Machine code for WebAssembly.
//!
//! `wasm/compile.rs` has already made instructions on registers of each
//! function. Here every instruction becomes a few of the processor's. The
//! registers that a function uses most, above all in its loops, have a *home*
//! in the processor for as long as it runs; the others stay in memory, where
//! the interpreter has them too.
//!
//! What isn't done here is done by the interpreter: the code leaves with the
//! instruction's number, the interpreter does this one and comes back. So
//! only what is worth it has to be here, and there is one place that knows
//! how the rest works. Before it leaves, and before a call, the code puts
//! what is in homes and still wanted in its place in memory.
//!
//! Calls don't use the processor's stack. The caller's frame goes on the list
//! that the interpreter uses, with the address to come back to.

use super::asm::*;
use super::layout::*;
use super::mem;
#[cfg(target_arch = "aarch64")]
use super::{a64::*, a64v::*};
#[cfg(target_arch = "x86_64")]
use super::{x64::*, x64v::*};
use crate::heap::{flag, Kind, KIND_WASM};
use crate::vm::Vm;
use crate::wasm::code::{Op, PLAIN, S};
use crate::wasm::module::{Module, PAGE, SHARED};
use crate::wasm::run::{Frame, MOST_FRAMES, STACK, WINDOW};
use crate::wasm::types::{self, Ty, Types};
use crate::wasm::{refs, Element, Instance, Trap, WasmObj, ARRAY, FUNC, STRUCT};
use std::cell::{Cell, RefCell};
use std::mem::{offset_of, size_of};

const CTX: G = VM;
/// The first memory.
const MEM: G = FRAME;

#[cfg(target_arch = "x86_64")]
const HOMES: &[G] = &[12, 13, 14, 8, 9, 10, 11, S3, S4];
#[cfg(target_arch = "x86_64")]
const VOLATILE: &[G] = &[8, 9, 10, 11, S3, S4];
#[cfg(target_arch = "aarch64")]
const HOMES: &[G] = G_HOMES;
#[cfg(target_arch = "aarch64")]
const VOLATILE: &[G] = G_VOLATILE;

/// Those for fractions and vectors; the last two are XT and XU.
const X_HOMES: &[F] = F_HOMES.split_at(F_HOMES.len() - 2).0;

/// How the code comes back.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum How {
    /// The first function is done.
    Done,
    /// The interpreter does the instruction at `pc`, and then it may go on.
    Once,
    /// Time to look at the clock.
    Turn,
    Trap(Trap),
    /// The function that called is interpreted, and goes on at `pc`.
    Go,
    /// A function without machine code was called.
    Begin,
}

const DONE: usize = 0;
const ONCE: usize = 1;
const TURN: usize = 2;
const GO: usize = 3;
const TRAP: usize = 8;
/// With `GO`: a function is to begin.
const BEGIN: u32 = u32::MAX;
const TRAPS: [Trap; 2] = [Trap::Memory, Trap::Unreachable];

/// What the code and the engine tell each other.
#[repr(C)]
struct Ctx {
    stack: *mut u64,
    /// The last place where a function may begin.
    last: *const u64,
    /// The registers of the function that runs.
    regs: *mut u64,
    memory: *mut u8,
    size: usize,
    globals: *mut u64,
    /// Where the globals are that others see too.
    shared: *const *mut u64,
    frames: *mut Frame,
    depth: usize,
    /// How deep the function was that the engine called, and how deep it may
    /// go.
    first: usize,
    most: usize,
    /// The first table.
    table: *const Element,
    elements: usize,
    /// Where each function begins; 0 if it has no code.
    entries: *const Cell<usize>,
    module: *const Module,
    /// All objects, and all types.
    objects: *const crate::heap::Obj,
    types: *const types::Known,
    vm: *mut Vm,
    turns: u32,
    pc: u32,
    body: u32,
    me: u32,
}

macro_rules! place {
    ($f:ident) => {
        offset_of!(Ctx, $f) as i32
    };
}

#[cfg(target_arch = "x86_64")]
type Entry = unsafe extern "sysv64" fn(*mut Ctx, *mut u64, *mut u8, usize) -> usize;
#[cfg(target_arch = "aarch64")]
type Entry = unsafe extern "C" fn(*mut Ctx, *mut u64, *mut u8, usize) -> usize;

/// The code of one function.
struct Code {
    piece: mem::Piece,
    /// Where the interpreter can hand over: instruction and place.
    ways: Vec<(u32, u32)>,
}

/// What a module has in machine code.
pub struct Native {
    entries: Box<[Cell<usize>]>,
    heat: Box<[Cell<u32>]>,
    codes: RefCell<Vec<Option<Code>>>,
    known: Known,
}

impl std::fmt::Debug for Native {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("machine code")
    }
}

/// How often a function is called, or how much of its loops goes by, before
/// it gets machine code.
const COLD: u32 = if cfg!(feature = "eager") { 1 } else { 40 };
/// Longer functions stay as they are.
const MOST_OPS: usize = 60_000;
/// More than any function's registers: what is known to be free behind one.
const SPARE: usize = 1024;

impl Native {
    pub fn new(m: &Module) -> Native {
        let n = m.bodies.len();
        let mut starts: Vec<u32> = m.bodies.iter().map(|b| b.entry).collect();
        starts.sort_unstable();
        let shared = m.places.iter().zip(&m.globals);
        let mut shared: Vec<(u32, bool)> = shared
            .filter(|(p, _)| *p & SHARED != 0)
            .map(|(p, g)| (p & !SHARED, g.0.ty == Ty::V128))
            .collect();
        shared.sort_unstable();
        let known = Known {
            starts,
            frame: m.bodies.iter().map(|b| b.frame).max().unwrap_or(0),
            wide: shared.into_iter().map(|s| s.1).collect(),
        };
        Native {
            known,
            entries: (0..n).map(|_| Cell::new(0)).collect(),
            heat: (0..n).map(|_| Cell::new(0)).collect(),
            codes: RefCell::new((0..n).map(|_| None).collect()),
        }
    }

    /// A function is called, or has gone round its loops for a while
    /// (`often`). Whether it has machine code now.
    #[inline]
    pub fn hot(&self, vm: &mut Vm, m: &Module, f: u32, often: bool) -> bool {
        if self.entries[f as usize].get() != 0 {
            return true;
        }
        let h = &self.heat[f as usize];
        let n = h.get().saturating_add(if often { COLD } else { 1 });
        h.set(n);
        // Once it has been tried, there is no use in trying again.
        if n < COLD || self.codes.borrow()[f as usize].is_some() || n == u32::MAX {
            return false;
        }
        h.set(u32::MAX - 1);
        self.make(vm, m, f).is_some()
    }

    #[cold]
    fn make(&self, vm: &mut Vm, m: &Module, f: u32) -> Option<()> {
        if !Asm::supported() || !Asm::counts_bits() {
            return None;
        }
        super::layout::known()?;
        let start = m.bodies[f as usize].entry;
        let next = self.known.starts.partition_point(|s| *s <= start);
        let end = self.known.starts.get(next).copied();
        let end = end.unwrap_or(m.code.len() as u32);
        let ops = (end - start) as usize;
        if ops > MOST_OPS {
            return None;
        }
        let mut c = Comp::new(m, f, end, &self.known, &vm.wasm.types);
        c.all()?;
        if !c.a.finish() {
            return None;
        }
        let piece = vm.jit.pool.add(&c.a.buf)?;
        vm.heap.bytes += c.a.buf.len();
        let mut ways: Vec<(u32, u32)> = (c.ways.iter())
            .map(|(pc, l)| (*pc, c.a.place(*l) as u32))
            .collect();
        ways.sort_unstable();
        self.entries[f as usize].set(piece.at(c.a.place(c.entry)));
        self.codes.borrow_mut()[f as usize] = Some(Code { piece, ways });
        Some(())
    }

    /// Where the interpreter can hand over a function that is at `pc`.
    #[inline]
    pub fn way(&self, f: u32, pc: usize) -> Option<usize> {
        let all = self.codes.borrow();
        let c = all[f as usize].as_ref()?;
        let i = c.ways.binary_search_by_key(&(pc as u32), |w| w.0).ok()?;
        Some(c.piece.at(c.ways[i].1 as usize))
    }

    /// The first word of the piece that has this function: the way in.
    fn gate(&self, f: u32) -> usize {
        self.codes.borrow()[f as usize]
            .as_ref()
            .map_or(0, |c| c.piece.at(0))
    }

    /// Whether a function has machine code.
    #[inline]
    pub fn has(&self, f: u32) -> bool {
        self.entries[f as usize].get() != 0
    }
}

/// What is running, as the interpreter has it.
pub struct State<'a> {
    pub stack: &'a mut Vec<u64>,
    pub memory: &'a mut Vec<u8>,
    pub globals: &'a mut Vec<u64>,
    pub base: usize,
    pub body: u32,
    pub pc: usize,
    /// How many functions were under way when this began.
    pub entry: usize,
    pub turns: u32,
}

/// Where the globals of an instance are that others see too.
#[derive(Debug, Default)]
pub struct Places(RefCell<Box<[*mut u64]>>);

impl Vm {
    /// Go on in machine code at an address that [`Native::way`] gave.
    pub(crate) fn wasm_native(&mut self, inst: &Instance, s: &mut State, at: usize) -> How {
        let m = &*inst.module;
        let native = m.native.get().expect("machine code");
        let shared = inst.shared.borrow();
        if inst.places.0.borrow().len() != shared.len() {
            let all = shared
                .iter()
                .map(|o| match &mut self.heap.objs[o.0 as usize].kind {
                    // It is in a box of its own, which stays where it is.
                    Kind::Wasm(w) => match &mut **w {
                        WasmObj::Global(g) => &mut g.bits[0] as *mut u64,
                        _ => unreachable!("not a global"),
                    },
                    _ => unreachable!("not a global"),
                });
            *inst.places.0.borrow_mut() = all.collect();
        }
        let shared = inst.places.0.borrow().as_ptr();
        let table = inst.tables.borrow().first().copied();
        let (table, elements) = match table.map(|t| &self.heap.objs[t.0 as usize].kind) {
            Some(Kind::Wasm(w)) => match &**w {
                WasmObj::Table(t) => (t.elems.as_ptr(), t.elems.len()),
                _ => (std::ptr::null(), 0),
            },
            _ => (std::ptr::null(), 0),
        };
        self.wasm.frames.reserve(256);
        let frames = &mut self.wasm.frames;
        let stack = s.stack.as_mut_ptr();
        assert!(s.stack.len() >= STACK + WINDOW && s.base <= STACK);
        let mut ctx = Ctx {
            stack,
            last: stack.wrapping_add(STACK),
            regs: stack.wrapping_add(s.base),
            memory: s.memory.as_mut_ptr(),
            size: s.memory.len(),
            globals: s.globals.as_mut_ptr(),
            shared,
            frames: frames.as_mut_ptr(),
            depth: frames.len(),
            first: s.entry,
            most: frames.capacity().min(MOST_FRAMES),
            table,
            elements,
            entries: native.entries.as_ptr(),
            module: m,
            objects: self.heap.objs.as_ptr(),
            types: self.wasm.types.all.as_ptr(),
            vm: self,
            turns: s.turns,
            pc: s.pc as u32,
            body: s.body,
            me: inst.me.0,
        };
        let (regs, memory) = (ctx.regs, ctx.memory);
        // SAFETY: every piece begins with a function of this kind, and `at` is
        // a place in this one where the interpreter may hand over. What the
        // code uses is all there: a window of registers behind `last`, room
        // for `most` frames, the memory and the table with their sizes, and
        // all globals the module has.
        let how = unsafe {
            let entry: Entry = std::mem::transmute(native.gate(s.body) as *const ());
            let how = entry(&mut ctx, regs, memory, at);
            self.wasm.frames.set_len(ctx.depth);
            s.base = ctx.regs.offset_from(ctx.stack) as usize;
            how
        };
        (s.body, s.turns) = (ctx.body, ctx.turns);
        s.pc = ctx.pc as usize;
        match how {
            DONE => How::Done,
            ONCE => How::Once,
            TURN => How::Turn,
            GO if ctx.pc == BEGIN => How::Begin,
            GO => How::Go,
            t => How::Trap(TRAPS[t - TRAP]),
        }
    }
}

macro_rules! native {
    ($(fn $n:ident($($a:ident: $t:ty),*) -> $r:ty $b:block)*) => {$(
        #[cfg(target_arch = "x86_64")]
        unsafe extern "sysv64" fn $n($($a: $t),*) -> $r $b
        #[cfg(target_arch = "aarch64")]
        unsafe extern "C" fn $n($($a: $t),*) -> $r $b
    )*};
}
native! {
    // 0: done; 1: the interpreter has to do it; 2: done, and it jumps.
    fn aid(ctx: *mut Ctx, regs: *mut u64, pc: usize) -> u32 {
        let m = &*(*ctx).module;
        let vm = &mut *(*ctx).vm;
        let regs = &mut *regs.cast::<[u64; WINDOW]>();
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match m.code[pc] {
            Op::Bulk { op, a } => {
                // SAFETY: that is the first memory, which only this code has.
                let memory = std::slice::from_raw_parts_mut((*ctx).memory, (*ctx).size);
                let args = regs[a as usize..].first_chunk()?;
                part_of_memory(memory, op, *args).map(|_| false)
            }
            Op::RefFunc { d, f } => {
                regs[d as usize] = vm.known_function((*ctx).me, f)?;
                Some(false)
            }
            _ => vm.wasm_aid(m, pc, regs),
        }));
        (*ctx).objects = vm.heap.objs.as_ptr();
        match r {
            Ok(Some(jump)) => jump as u32 * 2,
            // If that was an error of the engine, it will come again there.
            _ => 1,
        }
    }
}

/// `memory.copy` (10) and `memory.fill` within the first memory; `None` if
/// they fail or go on for long, which the interpreter knows how to do.
fn part_of_memory(memory: &mut [u8], op: u8, args: [u64; 3]) -> Option<()> {
    let [to, from, n] = args.map(|v| v as usize);
    let end = to.checked_add(n)?;
    if n > 1 << 16 || end > memory.len() {
        return None;
    }
    if op == 10 {
        if from.checked_add(n)? > memory.len() {
            return None;
        }
        memory.copy_within(from..from + n, to);
    } else {
        memory[to..end].fill(from as u8);
    }
    Some(())
}

/// What an instruction does with a register.
#[derive(Clone, Copy, PartialEq)]
enum Use {
    /// Reads or writes a whole number,
    Get,
    Put,
    /// or a fraction.
    GetF,
    PutF,
    /// A vector, which has two registers.
    GetV,
    PutV,
}
use Use::*;

/// How an instruction is done.
#[derive(Clone, Copy, PartialEq)]
enum Way {
    /// Here.
    Here,
    /// By a function of the engine that works on the registers in memory.
    Aid,
    /// The same, but it may use all registers from the result on.
    Make,
    /// By the interpreter.
    Leave,
}

/// Which registers an instruction uses, and how it is done. For what the
/// interpreter does, nothing is said about registers.
fn uses(op: Op, more: [Option<Op>; 2], mut u: impl FnMut(S, Use)) -> Way {
    use Op::*;
    let [(x, v), (x2, _)] = more.map(|m| match m {
        Some(More { x, v }) => (x, v),
        _ => (0, 0),
    });
    macro_rules! u {
        ($($r:expr => $k:expr),*) => {{ $(u($r, $k);)* }};
    }
    match op {
        Move { d, s } => u!(s => Get, d => Put),
        MoveV { d, s } => u!(s => GetV, d => PutV),
        Const { d, .. } | ConstS { d, .. } | ConstP { d, .. } => u!(d => Put),
        ConstV { d, .. } => u!(d => PutV),
        Select { d, a, b } => u!(a => Get, b => Get, x => Get, d => Put),
        Jump { .. } => {}
        BrIf { c, .. } | BrIfNot { c, .. } => u!(c => Get),
        BrTable { i, .. } => u!(i => Get),
        BrEq { a, b, .. }
        | BrNe { a, b, .. }
        | BrLtU { a, b, .. }
        | BrLeU { a, b, .. }
        | BrLtS32 { a, b, .. }
        | BrLeS32 { a, b, .. }
        | BrLtS64 { a, b, .. }
        | BrLeS64 { a, b, .. } => u!(a => Get, b => Get),
        BrEqI32 { a, .. }
        | BrNeI32 { a, .. }
        | BrLtSI32 { a, .. }
        | BrGtSI32 { a, .. }
        | BrLtUI32 { a, .. }
        | BrGtUI32 { a, .. }
        | BrEqI64 { a, .. }
        | BrNeI64 { a, .. }
        | BrLtSI64 { a, .. }
        | BrGtSI64 { a, .. }
        | BrLtUI64 { a, .. }
        | BrGtUI64 { a, .. } => u!(a => Get),
        Ret {} => {}
        Ret1 { s } => u!(s => Get),
        And { d, a, b }
        | Or { d, a, b }
        | Xor { d, a, b }
        | Eq { d, a, b }
        | Ne { d, a, b }
        | LtU { d, a, b }
        | LeU { d, a, b }
        | Add32 { d, a, b }
        | Sub32 { d, a, b }
        | Mul32 { d, a, b }
        | DivS32 { d, a, b }
        | DivU32 { d, a, b }
        | RemS32 { d, a, b }
        | RemU32 { d, a, b }
        | Shl32 { d, a, b }
        | ShrS32 { d, a, b }
        | ShrU32 { d, a, b }
        | Rotl32 { d, a, b }
        | Rotr32 { d, a, b }
        | LtS32 { d, a, b }
        | LeS32 { d, a, b }
        | Add64 { d, a, b }
        | Sub64 { d, a, b }
        | Mul64 { d, a, b }
        | DivS64 { d, a, b }
        | DivU64 { d, a, b }
        | RemS64 { d, a, b }
        | RemU64 { d, a, b }
        | Shl64 { d, a, b }
        | ShrS64 { d, a, b }
        | ShrU64 { d, a, b }
        | Rotl64 { d, a, b }
        | Rotr64 { d, a, b }
        | LtS64 { d, a, b }
        | LeS64 { d, a, b } => u!(a => Get, b => Get, d => Put),
        AddI32 { d, a, .. }
        | MulI32 { d, a, .. }
        | AndI32 { d, a, .. }
        | OrI32 { d, a, .. }
        | XorI32 { d, a, .. }
        | ShlI32 { d, a, .. }
        | ShrSI32 { d, a, .. }
        | ShrUI32 { d, a, .. }
        | RotlI32 { d, a, .. }
        | EqI32 { d, a, .. }
        | NeI32 { d, a, .. }
        | LtSI32 { d, a, .. }
        | GtSI32 { d, a, .. }
        | LtUI32 { d, a, .. }
        | GtUI32 { d, a, .. }
        | AddI64 { d, a, .. }
        | MulI64 { d, a, .. }
        | AndI64 { d, a, .. }
        | OrI64 { d, a, .. }
        | XorI64 { d, a, .. }
        | ShlI64 { d, a, .. }
        | ShrSI64 { d, a, .. }
        | ShrUI64 { d, a, .. }
        | RotlI64 { d, a, .. }
        | EqI64 { d, a, .. }
        | NeI64 { d, a, .. }
        | LtSI64 { d, a, .. }
        | GtSI64 { d, a, .. }
        | LtUI64 { d, a, .. }
        | GtUI64 { d, a, .. } => u!(a => Get, d => Put),
        Clz32 { d, s }
        | Ctz32 { d, s }
        | Popcnt { d, s }
        | Clz64 { d, s }
        | Ctz64 { d, s }
        | Ext8S32 { d, s }
        | Ext16S32 { d, s }
        | Ext8S64 { d, s }
        | Ext16S64 { d, s }
        | Ext32S64 { d, s }
        | Wrap { d, s } => u!(s => Get, d => Put),
        AddF32 { d, a, b }
        | SubF32 { d, a, b }
        | MulF32 { d, a, b }
        | DivF32 { d, a, b }
        | MinF32 { d, a, b }
        | MaxF32 { d, a, b }
        | AddF64 { d, a, b }
        | SubF64 { d, a, b }
        | MulF64 { d, a, b }
        | DivF64 { d, a, b }
        | MinF64 { d, a, b }
        | MaxF64 { d, a, b } => u!(a => GetF, b => GetF, d => PutF),
        CopysignF32 { d, a, b } | CopysignF64 { d, a, b } => u!(a => Get, b => Get, d => Put),
        EqF32 { d, a, b }
        | NeF32 { d, a, b }
        | LtF32 { d, a, b }
        | LeF32 { d, a, b }
        | EqF64 { d, a, b }
        | NeF64 { d, a, b }
        | LtF64 { d, a, b }
        | LeF64 { d, a, b } => u!(a => GetF, b => GetF, d => Put),
        AbsF32 { d, s } | NegF32 { d, s } | AbsF64 { d, s } | NegF64 { d, s } => {
            u!(s => GetF, d => PutF)
        }
        SqrtF32 { d, s } | SqrtF64 { d, s } | F32FromF64 { d, s } | F64FromF32 { d, s } => {
            u!(s => GetF, d => PutF)
        }
        F64FromS32 { d, s } | F64FromU32 { d, s } | F32FromS32 { d, s } | F32FromU32 { d, s } => {
            u!(s => Get, d => PutF)
        }
        Conv { op, d, s } => match op {
            0x8d..=0x90 | 0x9b..=0x9e => u!(s => GetF, d => PutF),
            0xb4 | 0xb5 | 0xb9 | 0xba => u!(s => Get, d => PutF),
            _ => u!(s => GetF, d => Put),
        },
        Load8U { d, a, .. }
        | Load16U { d, a, .. }
        | Load32 { d, a, .. }
        | Load64 { d, a, .. }
        | Load8S32 { d, a, .. }
        | Load16S32 { d, a, .. }
        | Load8S64 { d, a, .. }
        | Load16S64 { d, a, .. }
        | Load32S64 { d, a, .. } => u!(a => Get, d => Put),
        LoadV { d, a, .. } => u!(a => Get, d => PutV),
        Store8 { a, s, .. }
        | Store16 { a, s, .. }
        | Store32 { a, s, .. }
        | Store64 { a, s, .. } => {
            u!(a => Get, s => Get)
        }
        StoreV { a, s, .. } => u!(a => Get, s => GetV),
        Load8UAt { d, a, b } | Load32At { d, a, b } | Load64At { d, a, b } => {
            u!(a => Get, b => Get, d => Put)
        }
        MemorySize { d, m: 0 } => u!(d => Put),
        GlobalGet { d, .. } | SharedGet { d, .. } => u!(d => Put),
        GlobalSet { s, .. } | SharedSet { s, .. } => u!(s => Get),
        GlobalGetV { d, .. } => u!(d => PutV),
        GlobalSetV { s, .. } => u!(s => GetV),
        NotNull { s } => u!(s => Get),
        // With an offset that is too large for the usual ones.
        Mem { op, d, a } if x == 0 => {
            u!(a => Get, d => if op >= 0x36 { Get } else { Put });
        }
        I31 { d, s } | I31Get { d, s, .. } => u!(s => Get, d => Put),
        StructGet { d, s, .. } | ArrayLen { d, s } => u!(s => Get, d => Put),
        StructSet { s, v, .. } => u!(s => Get, v => Get),
        StructGetV { d, s, .. } => u!(s => Get, d => PutV),
        StructSetV { s, v, .. } => u!(s => Get, v => GetV),
        ArrayGet { d, s, i, .. } => u!(s => Get, i => Get, d => Put),
        ArraySet { s, i, v, .. } => u!(s => Get, i => Get, v => Get),
        Test { d, s } => {
            u!(s => Get, d => Put);
            if v & PLAIN != 0 {
                return Way::Aid;
            }
        }
        Cast { s } | BrCast { s, .. } | BrCastFail { s, .. } => {
            u!(s => Get);
            if v & PLAIN != 0 {
                return Way::Aid;
            }
        }
        // These don't collect memory: what they make is safe until the next
        // that may, and that finds everything in memory.
        StructNew { a, .. } | StructNewDefault { d: a, .. } => {
            u!(a => Put);
            return Way::Make;
        }
        // On the first memory.
        Bulk { op: 10 | 11, a } if x == 0 && v == 0 => {
            u!(a => Get, a + 1 => Get, a + 2 => Get);
            return Way::Aid;
        }
        RefFunc { d, .. } => {
            u!(d => Put);
            return Way::Aid;
        }
        Array { op, a } if matches!(op, 6..=8 | 16 | 17) => {
            if op <= 8 {
                u!(a => Put);
            }
            return Way::Make;
        }
        SelectV { d, a, b } => u!(a => GetV, b => GetV, x => Get, d => PutV),
        V1 { op, d, a } => {
            u!(a => match op {
                0..=18 => Get,
                19 | 20 => GetF,
                _ => GetV,
            });
            let one = is_number(op);
            u!(d => if one { Put } else { PutV });
            if op >= 21 && !one && !Asm::has_v1(op) {
                return Way::Aid;
            }
        }
        V2 { op, d, a, b } => {
            u!(a => GetV, b => if is_shift(op) { Get } else { GetV }, d => PutV);
            if !Asm::has_v2(op) {
                return Way::Aid;
            }
        }
        Relaxed2 { d, a, b, .. } => u!(a => GetV, b => GetV, d => PutV),
        V3 { d, a, b, .. } | Relaxed3 { d, a, b, .. } => {
            u!(a => GetV, b => GetV, x => GetV, d => PutV)
        }
        VLane { op, d, a, .. } => {
            u!(a => GetV);
            if matches!(op, 23 | 26 | 28 | 30 | 32 | 34) {
                u!(x => Get, d => PutV);
            } else {
                u!(d => Put);
            }
        }
        Shuffle { d, a } => u!(a => GetV, x => GetV, d => PutV),
        MemV { op, d, a } if x == 0 => match op {
            11 | 88..=91 => u!(a => Get, d => GetV),
            84..=87 => u!(a => Get, x2 => GetV, d => PutV),
            _ => u!(a => Get, d => PutV),
        },
        _ => return Way::Leave,
    }
    Way::Here
}

/// Whether an operation on a vector gives a number, and whether its second
/// operand is one.
fn is_number(op: u8) -> bool {
    matches!(op, 83 | 99 | 100 | 131 | 132 | 163 | 164 | 195 | 196)
}
fn is_shift(op: u8) -> bool {
    matches!(op, 107..=109 | 139..=141 | 171..=173 | 203..=205)
}

/// Where an instruction may go besides the next one.
fn target(op: Op) -> Option<i32> {
    use Op::*;
    Some(match op {
        Jump { t } | BrIf { t, .. } | BrIfNot { t, .. } => t,
        BrCast { t, .. } | BrCastFail { t, .. } => t,
        BrEq { t, .. }
        | BrNe { t, .. }
        | BrLtU { t, .. }
        | BrLeU { t, .. }
        | BrLtS32 { t, .. }
        | BrLeS32 { t, .. }
        | BrLtS64 { t, .. }
        | BrLeS64 { t, .. }
        | BrEqI32 { t, .. }
        | BrNeI32 { t, .. }
        | BrLtSI32 { t, .. }
        | BrGtSI32 { t, .. }
        | BrLtUI32 { t, .. }
        | BrGtUI32 { t, .. }
        | BrEqI64 { t, .. }
        | BrNeI64 { t, .. }
        | BrLtSI64 { t, .. }
        | BrGtSI64 { t, .. }
        | BrLtUI64 { t, .. }
        | BrGtUI64 { t, .. } => t as i32,
        _ => return None,
    })
}

/// Whether nothing gets past it.
fn ends(op: Op) -> bool {
    use Op::*;
    matches!(
        op,
        Unreachable {}
            | Jump { .. }
            | BrTable { .. }
            | TailCall { .. }
            | TailIndirect { .. }
            | TailRef { .. }
            | Ret {}
            | Ret1 { .. }
            | RetMany { .. }
            | Throw { .. }
            | ThrowRef { .. }
    )
}

#[derive(Clone, Copy, PartialEq)]
enum Home {
    None,
    G(G),
    F(F),
    V(F),
}

enum Stub {
    /// Leave: how, and at which instruction. What is wanted there has to be
    /// put in memory first, except for what is there already.
    Leave { how: usize, pc: u32, dirty: u64 },
    /// The same, with an instruction of the engine's own number already gone
    /// by: only for `turns`.
    Turn { to: u32, dirty: u64 },
}

struct Comp<'a> {
    a: Asm,
    m: &'a Module,
    f: u32,
    from: usize,
    to: usize,
    labels: Vec<Label>,
    leader: Vec<bool>,
    /// Instructions the interpreter may hand over at.
    joints: Vec<bool>,
    homes: Vec<Home>,
    /// The registers that have homes; what follows has a bit for each.
    homed: Vec<S>,
    live: Vec<u64>,
    /// Which are the same in memory.
    synced: u64,
    stubs: Vec<(Label, Stub)>,
    ways: Vec<(u32, Label)>,
    entry: Label,
    out: Label,
    aids: Label,
    aided: bool,
    known: &'a Known,
    types: &'a Types,
}

/// What is the same for all functions of a module.
struct Known {
    /// Where functions begin, in order.
    starts: Vec<u32>,
    /// The most registers any of them has.
    frame: u32,
    /// Which of the globals that others see are vectors.
    wide: Vec<bool>,
}

impl<'a> Comp<'a> {
    fn new(m: &'a Module, f: u32, end: u32, known: &'a Known, types: &'a Types) -> Self {
        let from = m.bodies[f as usize].entry as usize;
        let to = end as usize;
        let mut a = Asm::default();
        let n = to - from;
        let labels = (0..=n).map(|_| a.label()).collect();
        let (entry, out, aids) = (a.label(), a.label(), a.label());
        Comp {
            a,
            m,
            f,
            from,
            to,
            labels,
            leader: vec![false; n + 1],
            joints: vec![false; n + 1],
            homes: Vec::new(),
            homed: Vec::new(),
            live: vec![0; n + 1],
            synced: 0,
            stubs: Vec::new(),
            ways: Vec::new(),
            entry,
            out,
            aids,
            aided: false,
            known,
            types,
        }
    }

    fn op_at(&self, i: usize) -> Op {
        self.m.code[self.from + i]
    }
    fn more(&self, i: usize) -> Option<Op> {
        let op = self.m.code.get(self.from + i + 1).copied();
        op.filter(|o| matches!(o, Op::More { .. }))
    }
    fn both(&self, i: usize) -> [Option<Op>; 2] {
        let first = self.more(i);
        [first, first.and_then(|_| self.more(i + 1))]
    }
    /// The instruction after this one and its second halves.
    fn next(&self, i: usize) -> usize {
        let mut n = i + 1;
        while n < self.to - self.from && matches!(self.op_at(n), Op::More { .. }) {
            n += 1;
        }
        n
    }
    /// All places an instruction may go to: at most the next one, another,
    /// and those of a table.
    fn after(&self, i: usize, mut go: impl FnMut(usize)) {
        let op = self.op_at(i);
        if let Some(t) = target(op) {
            go((i as i32 + 1 + t) as usize);
        }
        if let Op::BrTable { n, .. } = op {
            (0..=n as usize).for_each(|k| go(i + 1 + k));
        }
        if !ends(op) {
            go(self.next(i));
        }
    }

    // ---- finding out ----

    fn survey(&mut self) -> Option<()> {
        let n = self.to - self.from;
        let mut depth = vec![0u8; n + 1];
        self.leader[0] = true;
        self.joints[0] = true;
        let mut i = 0;
        while i < n {
            let op = self.op_at(i);
            if let Some(t) = target(op) {
                let t = i as i32 + 1 + t;
                if t < 0 || t as usize >= n {
                    return None;
                }
                let t = t as usize;
                self.leader[t] = true;
                if t <= i {
                    self.joints[t] = true;
                    depth[t..=i].iter_mut().for_each(|d| *d = (*d + 1).min(5));
                }
            }
            if let Op::BrTable { n, .. } = op {
                (0..=n as usize).for_each(|k| self.leader[i + 1 + k] = true);
            }
            let next = self.next(i);
            let way = uses(op, self.both(i), |_, _| {});
            if way == Way::Leave {
                (self.leader[next], self.joints[next]) = (true, true);
            }
            if let Op::BrCast { .. } | Op::BrCastFail { .. } = op {
                (self.leader[next], self.joints[next]) = (true, true);
                let t = (i as i32 + 1 + target(op)?) as usize;
                self.joints[t] = true;
            }
            if matches!(way, Way::Aid | Way::Make) {
                // The interpreter may do it after all.
                self.joints[next] = true;
            }
            i = next;
        }
        for k in self.handlers() {
            let t = (k.target as usize)
                .checked_sub(self.from)
                .filter(|t| *t < n)?;
            (self.leader[t], self.joints[t]) = (true, true);
        }
        // Which registers are used most, and as what.
        let count = self.m.bodies[self.f as usize].frame as usize + 4;
        let mut weight = vec![[0u64; 3]; count];
        // The second halves of vectors.
        let mut half = vec![false; count];
        let mut i = 0;
        while i < n {
            let w = 8u64.pow(depth[i] as u32);
            uses(self.op_at(i), self.both(i), |r, u| {
                let r = r as usize;
                match u {
                    Get | Put => weight[r][0] += w,
                    GetF | PutF => weight[r][1] += w,
                    GetV | PutV => {
                        weight[r][2] += w;
                        half[r + 1] = true;
                    }
                }
            });
            i = self.next(i);
        }
        self.homes = vec![Home::None; count];
        let mut whole = Vec::new();
        let mut others = Vec::new();
        for r in 0..count {
            let w = weight[r];
            if half[r] {
                continue;
            }
            if w[2] > 0 {
                // Only one that is never used as something else.
                let next = weight.get(r + 1).copied().unwrap_or_default();
                if w[0] == 0 && w[1] == 0 && next == [0; 3] {
                    others.push((w[2], r));
                }
            } else if w[1] > w[0].max(1) {
                others.push((w[1], r));
            } else if w[0] > 1 {
                whole.push((w[0], r));
            }
        }
        for all in [&mut whole, &mut others] {
            all.sort_by_key(|(w, _)| std::cmp::Reverse(*w));
        }
        for ((_, r), h) in whole.into_iter().zip(HOMES) {
            self.homes[r] = Home::G(*h);
            self.homed.push(r as S);
        }
        // Fractions first get those that calls leave alone, vectors last.
        let mut free = X_HOMES;
        for (_, r) in others {
            self.homes[r] = if weight[r][2] > 0 {
                let Some((h, rest)) = free.split_last() else {
                    break;
                };
                free = rest;
                Home::V(*h)
            } else {
                let Some((h, rest)) = free.split_first() else {
                    break;
                };
                free = rest;
                Home::F(*h)
            };
            self.homed.push(r as S);
        }
        self.liveness();
        Some(())
    }

    fn handlers(&self) -> impl Iterator<Item = &'a crate::wasm::code::Handler> {
        let (a, b) = self.m.bodies[self.f as usize].handlers;
        self.m.handlers[a as usize..b as usize].iter()
    }

    fn bit(&self, r: S) -> u64 {
        match self.homed.iter().position(|h| *h == r) {
            Some(i) => 1 << i,
            None => 0,
        }
    }

    /// Which homes have something in them that is still wanted, before each
    /// instruction.
    fn liveness(&mut self) {
        let n = self.to - self.from;
        let all = match self.homed.len() {
            0 => 0,
            k => u64::MAX >> (64 - k),
        };
        let bits: Vec<u64> = (0..self.homes.len()).map(|r| self.bit(r as S)).collect();
        let handlers: Vec<_> = self.handlers().copied().collect();
        loop {
            let mut changed = false;
            for i in (0..n).rev() {
                let op = self.op_at(i);
                if let Op::More { .. } = op {
                    continue;
                }
                let mut live = 0;
                self.after(i, |t| live |= self.live[t]);
                let (mut read, mut written) = (0, 0);
                let way = uses(op, self.both(i), |r, u| match u {
                    Get | GetF | GetV => read |= bits[r as usize],
                    Put | PutF | PutV => written |= bits[r as usize],
                });
                live = live & !written | read;
                match op {
                    // What isn't an argument stays as it is.
                    Op::Call { base, f } => {
                        let b = self.callee(f);
                        for r in base..base + b.0 {
                            live |= bits[r as usize];
                        }
                    }
                    Op::Unreachable {} => live = 0,
                    // Arguments are the registers from there on.
                    Op::CallIndirect { base, .. }
                    | Op::CallImport { base, .. }
                    | Op::CallRef { base, .. }
                    | Op::TailCall { base, .. }
                    | Op::TailIndirect { base, .. }
                    | Op::TailRef { base, .. } => {
                        live |= bits[base as usize..].iter().fold(0, |a, b| a | b);
                        if let Op::CallIndirect { i: r, .. }
                        | Op::TailIndirect { i: r, .. }
                        | Op::CallRef { r, .. }
                        | Op::TailRef { r, .. } = op
                        {
                            live |= bits[r as usize];
                        }
                    }
                    Op::RetMany { s, n } => {
                        live = (s..s + n as S).fold(0, |l, r| l | bits[r as usize]);
                    }
                    Op::StructNew { a, .. } | Op::Array { a, .. } if way == Way::Make => {
                        live |= bits[a as usize..].iter().fold(0, |a, b| a | b);
                    }
                    _ if way == Way::Leave => live = all,
                    _ => {}
                }
                let pc = (self.from + i) as u32;
                for h in &handlers {
                    if h.from <= pc && pc < h.to {
                        live |= self.live[h.target as usize - self.from];
                    }
                }
                if live != self.live[i] {
                    self.live[i] = live;
                    changed = true;
                }
            }
            if !changed {
                return;
            }
        }
    }

    /// How many registers the parameters of a function take, and all.
    fn callee(&self, f: u32) -> (S, u32) {
        let b = self.m.bodies[f as usize];
        (b.params as S, b.frame)
    }

    // ---- registers ----

    /// The value of a register: its home, or `x` after loading it.
    fn get(&mut self, r: S, x: G) -> G {
        match self.homes[r as usize] {
            Home::G(g) => g,
            Home::F(f) => {
                self.a.bits(x, f);
                x
            }
            _ => {
                self.a.load(Width::W64, x, REGS, r as i32 * 8);
                x
            }
        }
    }
    /// Where a result is best made.
    fn dst(&self, r: S, x: G) -> G {
        match self.homes[r as usize] {
            Home::G(g) => g,
            _ => x,
        }
    }
    /// It is in `g` now.
    fn put(&mut self, r: S, g: G) {
        match self.homes[r as usize] {
            Home::G(h) => self.a.mov(h, g),
            Home::F(f) => self.a.fbits(f, g),
            _ => self.a.store(Width::W64, g, REGS, r as i32 * 8),
        }
        self.changed(r);
    }
    fn changed(&mut self, r: S) {
        let b = self.bit(r);
        self.synced &= !b;
    }
    /// The same for fractions, as the bits they are.
    fn getf(&mut self, r: S, x: F) -> F {
        match self.homes[r as usize] {
            Home::F(f) => f,
            Home::G(g) => {
                self.a.fbits(x, g);
                x
            }
            _ => {
                self.a.fload(x, REGS, r as i32 * 8);
                x
            }
        }
    }
    fn dstf(&self, r: S, x: F) -> F {
        match self.homes[r as usize] {
            Home::F(f) => f,
            _ => x,
        }
    }
    fn putf(&mut self, r: S, f: F) {
        match self.homes[r as usize] {
            Home::F(h) => self.a.fmov(h, f),
            Home::G(g) => self.a.bits(g, f),
            _ => self.a.fstore(f, REGS, r as i32 * 8),
        }
        self.changed(r);
    }
    /// And for vectors.
    fn getv(&mut self, r: S, x: F) -> F {
        match self.homes[r as usize] {
            Home::V(f) => f,
            _ => {
                self.a.vload(x, REGS, r as i32 * 8);
                x
            }
        }
    }
    fn dstv(&self, r: S, x: F) -> F {
        match self.homes[r as usize] {
            Home::V(f) => f,
            _ => x,
        }
    }
    fn putv(&mut self, r: S, f: F) {
        match self.homes[r as usize] {
            Home::V(h) => self.a.vmov(h, f),
            _ => self.a.vstore(f, REGS, r as i32 * 8),
        }
        self.changed(r);
    }

    /// Put homes in their places in memory.
    fn spill(&mut self, which: u64) {
        for i in 0..self.homed.len() {
            if which >> i & 1 == 0 {
                continue;
            }
            let r = self.homed[i];
            match self.homes[r as usize] {
                Home::G(g) => self.a.store(Width::W64, g, REGS, r as i32 * 8),
                Home::F(f) => self.a.fstore(f, REGS, r as i32 * 8),
                Home::V(f) => self.a.vstore(f, REGS, r as i32 * 8),
                Home::None => {}
            }
        }
    }
    /// And back.
    fn fetch(&mut self, which: u64) {
        for i in 0..self.homed.len() {
            if which >> i & 1 == 0 {
                continue;
            }
            let r = self.homed[i];
            match self.homes[r as usize] {
                Home::G(g) => self.a.load(Width::W64, g, REGS, r as i32 * 8),
                Home::F(f) => self.a.fload(f, REGS, r as i32 * 8),
                Home::V(f) => self.a.vload(f, REGS, r as i32 * 8),
                Home::None => {}
            }
        }
    }

    // ---- going elsewhere ----

    /// Where to go to leave at instruction `i`.
    fn leave(&mut self, how: usize, i: usize) -> Label {
        let l = self.a.label();
        let dirty = self.live[i] & !self.synced;
        let pc = (self.from + i) as u32;
        self.stubs.push((l, Stub::Leave { how, pc, dirty }));
        if how == ONCE {
            // The interpreter comes back after it.
            let next = self.next(i);
            self.joints[next] = true;
        }
        l
    }
    /// The interpreter does all of it.
    fn pass(&mut self, i: usize) {
        let l = self.leave(ONCE, i);
        self.a.jump(l);
        self.synced = 0;
    }
    fn trap(&mut self, t: Trap, i: usize) -> Label {
        let k = TRAPS.iter().position(|x| *x == t).expect("one of these");
        self.leave(TRAP + k, i)
    }

    /// Go to an instruction. Going back counts.
    fn go(&mut self, i: usize, t: usize) {
        if t <= i {
            self.turn(t);
        }
        self.a.jump(self.labels[t]);
    }
    fn turn(&mut self, t: usize) {
        let l = self.a.label();
        let dirty = self.live[t] & !self.synced;
        let to = (self.from + t) as u32;
        self.stubs.push((l, Stub::Turn { to, dirty }));
        self.a.count32_down(CTX, place!(turns));
        self.a.jump_if(Cond::Eq, l);
    }

    /// Go there if what was just compared is so.
    fn go_if(&mut self, i: usize, t: usize, c: Cond) {
        if t > i {
            return self.a.jump_if(c, self.labels[t]);
        }
        let not = self.a.label();
        self.a.jump_if(opposite(c), not);
        self.go(i, t);
        self.a.bind(not);
    }

    // ---- all of it ----

    fn all(&mut self) -> Option<()> {
        self.survey()?;
        self.out = self.a.gate();
        // Called by machine code: only the arguments are there.
        self.a.bind(self.entry);
        let b = self.m.bodies[self.f as usize];
        self.synced = 0;
        let live = self.live[0];
        let mut params = 0;
        let mut empty = Vec::new();
        for (k, r) in self.homed.iter().enumerate() {
            if (*r as u32) < b.params {
                params |= 1 << k;
            }
        }
        self.fetch(live & params);
        for r in b.params..b.locals {
            match self.homes[r as usize] {
                Home::None => empty.push(r),
                Home::G(g) if self.bit(r as S) & live != 0 => self.a.imm(g, 0),
                Home::F(f) if self.bit(r as S) & live != 0 => self.a.fimm(f, 0.0),
                Home::V(f) if self.bit(r as S) & live != 0 => self.a.vimm(f, 0),
                _ => {}
            }
        }
        if empty.len() <= 12 {
            for r in empty {
                self.a.store_imm(0, REGS, r as i32 * 8);
            }
        } else {
            let head = self.a.label();
            self.a.add64_imm(S0, REGS, b.params as i32 * 8);
            self.a.add64_imm(S1, REGS, b.locals as i32 * 8);
            self.a.imm(S2, 0);
            self.a.bind(head);
            self.a.store(Width::W64, S2, S0, 0);
            self.a.add64_imm(S0, S0, 8);
            self.a.cmp64(S0, S1);
            self.a.jump_if(Cond::Below, head);
        }
        self.synced = live & params;
        self.turn(0);
        let n = self.to - self.from;
        let mut i = 0;
        // Whether the instruction before leads here.
        let mut dead = false;
        while i < n {
            if self.leader[i] || dead {
                self.synced = 0;
            }
            if let Op::More { .. } = self.op_at(i) {
                self.a.bind(self.labels[i]);
                i += 1;
                continue;
            }
            self.a.bind(self.labels[i]);
            self.op(i)?;
            dead = ends(self.op_at(i));
            i = self.next(i);
        }
        self.a.bind(self.labels[n]);
        // Nothing gets here.
        let l = self.trap(Trap::Unreachable, 0);
        self.a.jump(l);
        for i in 0..n {
            if self.joints[i] {
                self.join(i);
            }
        }
        while let Some((l, s)) = self.stubs.pop() {
            self.a.bind(l);
            match s {
                Stub::Leave { how, pc, dirty } => {
                    self.spill(dirty);
                    self.exit(how, pc);
                }
                Stub::Turn { to, dirty } => {
                    self.spill(dirty);
                    self.exit(TURN, to);
                }
            }
        }
        if self.aided {
            self.a.bind(self.aids);
            let gs: Vec<G> = VOLATILE
                .iter()
                .filter(|g| self.homes.contains(&Home::G(**g)))
                .copied()
                .collect();
            let fs: Vec<F> = F_HOMES
                .iter()
                .filter(|f| !F_KEPT.contains(f) && self.homes.contains(&Home::F(**f)))
                .copied()
                .collect();
            self.a.save(&gs, &fs);
            self.a.mov(ARGS[2], S0);
            self.a.mov(ARGS[1], REGS);
            self.a.mov(ARGS[0], CTX);
            self.a.call_address(aid as *const () as u64);
            self.a.unsave(&gs, &fs);
        }
        Some(())
    }

    /// The interpreter hands over here.
    fn join(&mut self, i: usize) {
        let l = self.a.label();
        self.a.bind(l);
        self.fetch(self.live[i]);
        self.a.jump(self.labels[i]);
        self.ways.push(((self.from + i) as u32, l));
    }

    fn exit(&mut self, how: usize, pc: u32) {
        self.a.store32_imm(pc as i32, CTX, place!(pc));
        self.a.store32_imm(self.f as i32, CTX, place!(body));
        self.a.store(Width::W64, REGS, CTX, place!(regs));
        self.a.imm(S0, how as u64);
        self.a.jump(self.out);
    }

    // ---- instructions ----

    fn alu(&mut self, wide: bool, op: Alu, d: S, a: S, b: S) {
        let (x, y) = (self.get(a, S0), self.get(b, S1));
        let to = self.dst(d, S0);
        if wide {
            self.a.op64(op, to, x, y);
        } else {
            self.a.op32(op, to, x, y);
        }
        self.put(d, to);
    }
    fn alu_imm(&mut self, wide: bool, op: Alu, d: S, a: S, v: i16) {
        let x = self.get(a, S0);
        let to = self.dst(d, S0);
        if wide {
            self.a.op64_imm(op, to, x, v as i32);
        } else {
            self.a.op32_imm(op, to, x, v as i32);
        }
        self.put(d, to);
    }
    fn shift(&mut self, wide: bool, op: Sh, d: S, a: S, b: S) {
        let (x, y) = (self.get(a, S0), self.get(b, S1));
        // The result isn't made where the number of places is.
        self.a.shift(wide, op, S0, x, y);
        self.put(d, S0);
    }
    fn shift_imm(&mut self, wide: bool, op: Sh, d: S, a: S, v: i16) {
        let x = self.get(a, S0);
        let to = self.dst(d, S0);
        let by = v as u8 & if wide { 63 } else { 31 };
        self.a.shift_imm(wide, op, to, x, by);
        if !wide && by == 0 {
            self.a.mov32(to, to);
        }
        self.put(d, to);
    }
    fn turn_by(&mut self, wide: bool, left: bool, d: S, a: S, b: S) {
        let (x, y) = (self.get(a, S0), self.get(b, S1));
        self.a.turn(wide, left, S0, x, y);
        self.put(d, S0);
    }
    fn turn_imm(&mut self, wide: bool, d: S, a: S, v: i16) {
        let x = self.get(a, S0);
        let by = v as u8 & if wide { 63 } else { 31 };
        self.a.turn_imm(wide, S0, x, by);
        if !wide {
            self.a.mov32(S0, S0);
        }
        self.put(d, S0);
    }
    fn divide(&mut self, i: usize, wide: bool, signed: bool, rest: bool, (d, a, b): (S, S, S)) {
        let (x, y) = (self.get(a, S0), self.get(b, S1));
        let l = self.leave(ONCE, i);
        // 0 is an error, and -1 may be.
        if signed {
            // One more than those is 0 or 1.
            if wide {
                self.a.op64_imm(Alu::Add, S2, y, 1);
                self.a.cmp64_imm(S2, 1);
            } else {
                self.a.op32_imm(Alu::Add, S2, y, 1);
                self.a.cmp32_imm(S2, 1);
            }
            self.a.jump_if(Cond::BelowEq, l);
        } else {
            self.a.cmp64_zero(y);
            self.a.jump_if(Cond::Eq, l);
        }
        self.a.divide(wide, signed, rest, S0, x, y);
        if !wide {
            self.a.mov32(S0, S0);
        }
        self.put(d, S0);
    }

    fn compare(&mut self, wide: bool, a: S, b: S) {
        let (x, y) = (self.get(a, S0), self.get(b, S1));
        if wide {
            self.a.cmp64(x, y);
        } else {
            self.a.cmp32(x, y);
        }
    }
    fn compare_imm(&mut self, wide: bool, a: S, v: i16) {
        let x = self.get(a, S0);
        if wide {
            self.a.cmp64_imm(x, v as i32);
        } else {
            self.a.cmp32_imm(x, v as i32);
        }
    }
    fn truth(&mut self, d: S, c: Cond) {
        let to = self.dst(d, S0);
        self.a.set_if(to, c);
        self.put(d, to);
    }

    /// `(address, offset)` within the first memory: where in MEM to find `n`
    /// bytes. The address is in the register that comes back.
    fn address(&mut self, i: usize, a: S, off: i32, n: i32) -> G {
        let x = self.get(a, S0);
        let l = self.trap(Trap::Memory, i);
        self.a.add64_imm(S2, x, off + n);
        self.a.cmp64_mem(S2, CTX, place!(size));
        self.a.jump_if(Cond::Above, l);
        x
    }
    fn load(&mut self, i: usize, w: Width, wide: bool, d: S, a: S, off: i32) {
        let x = self.address(i, a, off, bytes(w));
        self.read(w, wide, d, x, off);
    }
    fn read(&mut self, w: Width, wide: bool, d: S, x: G, off: i32) {
        if let (Home::F(f), true) = (self.homes[d as usize], matches!(w, Width::W32 | Width::W64)) {
            if !(w == Width::W32 && wide) {
                self.a.fload_x(w == Width::W64, f, MEM, x, off);
                return self.changed(d);
            }
        }
        let to = self.dst(d, S0);
        self.a.load_x(w, wide, to, MEM, x, off);
        self.put(d, to);
    }
    fn load_at(&mut self, i: usize, w: Width, d: S, a: S, b: S) {
        let (x, y) = (self.get(a, S0), self.get(b, S1));
        let l = self.trap(Trap::Memory, i);
        // The sum has 32 bits, whatever comes out.
        self.a.op32(Alu::Add, S0, x, y);
        self.a.add64_imm(S2, S0, bytes(w));
        self.a.cmp64_mem(S2, CTX, place!(size));
        self.a.jump_if(Cond::Above, l);
        self.read(w, false, d, S0, 0);
    }
    fn store(&mut self, i: usize, w: Width, a: S, s: S, off: i32) {
        let x = self.address(i, a, off, bytes(w));
        if let (Home::F(f), true) = (self.homes[s as usize], matches!(w, Width::W32 | Width::W64)) {
            return self.a.fstore_x(w == Width::W64, f, MEM, x, off);
        }
        let v = self.get(s, S1);
        self.a.store_x(w, v, MEM, x, off);
    }

    fn fmath(&mut self, double: bool, op: Fop, d: S, a: S, b: S) {
        let (mut x, y) = (self.getf(a, X0), self.getf(b, X1));
        let mut to = self.dstf(d, X0);
        if to == X0 || (to == y && to != x) {
            // Made aside, as `b` is needed until the end.
            self.a.fmov(X0, x);
            (x, to) = (X0, X0);
        }
        if double {
            self.a.fop(op, to, x, y);
        } else {
            self.a.fop32(op, to, x, y);
        }
        self.putf(d, to);
    }
    fn fchoose(&mut self, double: bool, max: bool, d: S, a: S, b: S) {
        let (x, y) = (self.getf(a, X1), self.getf(b, X0));
        self.a.fchoose(double, max, X1, x, y);
        self.putf(d, X1);
    }
    fn ftruth(&mut self, double: bool, r: Rel, d: S, a: S, b: S) {
        let (x, y) = (self.getf(a, X0), self.getf(b, X1));
        let (yes, done) = (self.a.label(), self.a.label());
        if double {
            self.a.fjump(r, x, y, yes);
        } else {
            self.a.fjump32(r, x, y, yes);
        }
        self.a.imm(S0, 0);
        self.a.jump(done);
        self.a.bind(yes);
        self.a.imm(S0, 1);
        self.a.bind(done);
        self.put(d, S0);
    }
    /// Change bits of a fraction.
    fn fbits(&mut self, op: Alu, mask: u64, d: S, s: S) {
        let x = self.get(s, S0);
        self.a.imm(S1, mask);
        self.a.op64(op, S0, x, S1);
        self.put(d, S0);
    }
    fn copysign(&mut self, sign: u64, d: S, a: S, b: S) {
        let (x, y) = (self.get(a, S0), self.get(b, S1));
        self.a.imm(S2, sign - 1);
        self.a.op64(Alu::And, S0, x, S2);
        self.a.op64_imm(Alu::Add, S2, S2, 1);
        self.a.op64(Alu::And, S1, y, S2);
        self.a.op64(Alu::Or, S0, S0, S1);
        self.put(d, S0);
    }

    fn convert(&mut self, i: usize, op: u8, d: S, s: S) {
        match op {
            0x8d..=0x90 | 0x9b..=0x9e => {
                let double = op >= 0x9b;
                let r = match op {
                    0x8d | 0x9b => Round::Up,
                    0x8e | 0x9c => Round::Down,
                    0x8f | 0x9d => Round::Zero,
                    _ => Round::Even,
                };
                let x = self.getf(s, X0);
                let to = self.dstf(d, X1);
                if double {
                    self.a.fround(r, to, x);
                } else {
                    self.a.fround32(r, to, x);
                }
                self.putf(d, to);
            }
            0xb4 | 0xb5 | 0xb9 | 0xba => {
                let x = self.get(s, S0);
                if matches!(op, 0xb5 | 0xba) {
                    // Without a sign, as long as that makes no difference.
                    let l = self.leave(ONCE, i);
                    self.a.cmp64_zero(x);
                    self.a.jump_if(Cond::Lt, l);
                }
                let to = self.dstf(d, X1);
                self.a.from_wide(op >= 0xb9, to, x);
                self.putf(d, to);
            }
            _ => {
                // From a fraction to a whole number. What doesn't fit is for
                // the interpreter, which knows what each of them does then.
                let double = matches!(op, 0xaa | 0xab | 0xb0 | 0xb1 | 0xe2 | 0xe3 | 0xe6 | 0xe7);
                let x = self.getf(s, X0);
                let l = self.leave(ONCE, i);
                self.a.truncate(double, S0, x, l);
                match op {
                    0xa8 | 0xaa | 0xe0 | 0xe2 => {
                        self.a.extend(true, 32, S1, S0);
                        self.a.cmp64(S1, S0);
                        self.a.jump_if(Cond::Ne, l);
                        self.a.mov32(S0, S0);
                    }
                    0xa9 | 0xab | 0xe1 | 0xe3 => {
                        self.a.mov32(S1, S0);
                        self.a.cmp64(S1, S0);
                        self.a.jump_if(Cond::Ne, l);
                    }
                    0xaf | 0xb1 | 0xe5 | 0xe7 => {
                        self.a.cmp64_zero(S0);
                        self.a.jump_if(Cond::Lt, l);
                    }
                    _ => {}
                }
                self.put(d, S0);
            }
        }
    }

    /// Call a function of this module: `f`, or if that isn't known, the one
    /// whose number is in S1. What is read is in memory.
    fn enter(&mut self, i: usize, base: S, f: Option<u32>, l: Label) {
        let next = self.next(i);
        let frame = f.map_or(self.known.frame, |f| self.callee(f).1) as usize + SPARE;
        self.a
            .add64_imm(S0, REGS, (base as usize + frame) as i32 * 8);
        self.a.cmp64_mem(S0, CTX, place!(last));
        self.a.jump_if(Cond::Above, l);
        self.a.load(Width::W64, S2, CTX, place!(depth));
        self.a.cmp64_mem(S2, CTX, place!(most));
        self.a.jump_if(Cond::AboveEq, l);
        // The frame. Its size is three words.
        self.a.index(S0, S2, S2, 1);
        self.a.shl64(S0, 3);
        self.a.load(Width::W64, S2, CTX, place!(frames));
        self.a.add64(S2, S0);
        self.a.mov(S0, REGS);
        if f.is_none() {
            // S1 is needed below.
            self.a.store(Width::W32, S1, CTX, place!(body));
        }
        self.a.load(Width::W64, S1, CTX, place!(stack));
        self.a.sub64(S0, S1);
        self.a.shr64(S0, 3);
        self.a
            .store(Width::W32, S0, S2, offset_of!(Frame, base) as i32);
        let pc = (self.from + next) as i32;
        self.a.store32_imm(pc, S2, offset_of!(Frame, pc) as i32);
        self.a
            .store32_imm(self.f as i32, S2, offset_of!(Frame, body) as i32);
        let back = self.a.label();
        self.a.address(S0, back);
        self.a
            .store(Width::W64, S0, S2, offset_of!(Frame, back) as i32);
        self.a.count(CTX, place!(depth), true);
        self.a.add64_imm(REGS, REGS, base as i32 * 8);
        self.a.load(Width::W64, S0, CTX, place!(entries));
        match f {
            Some(f) => self.a.load(Width::W64, S0, S0, f as i32 * 8),
            None => {
                self.a.load(Width::W32, S1, CTX, place!(body));
                self.a.index(S0, S0, S1, 3);
                self.a.load(Width::W64, S0, S0, 0);
            }
        }
        let cold = self.a.label();
        self.a.cmp64_zero(S0);
        self.a.jump_if(Cond::Eq, cold);
        self.a.jump_to(S0);
        // It has no code: the interpreter begins it.
        self.a.bind(cold);
        if let Some(f) = f {
            self.a.store32_imm(f as i32, CTX, place!(body));
        }
        self.a.store32_imm(BEGIN as i32, CTX, place!(pc));
        self.a.store(Width::W64, REGS, CTX, place!(regs));
        self.a.imm(S0, GO as u64);
        self.a.jump(self.out);
        self.a.bind(back);
        self.a.add64_imm(REGS, REGS, -(base as i32) * 8);
        let live = self.live[next];
        self.fetch(live);
        self.synced = live;
        self.joints[next] = true;
    }

    /// This function is done; what it gives is in memory.
    fn ret(&mut self) {
        let (done, go) = (self.a.label(), self.a.label());
        self.a.load(Width::W64, S0, CTX, place!(depth));
        self.a.cmp64_mem(S0, CTX, place!(first));
        self.a.jump_if(Cond::Eq, done);
        self.a.add64_imm(S0, S0, -1);
        self.a.store(Width::W64, S0, CTX, place!(depth));
        self.a.index(S0, S0, S0, 1);
        self.a.shl64(S0, 3);
        self.a.load(Width::W64, S2, CTX, place!(frames));
        self.a.add64(S2, S0);
        self.a
            .load(Width::W64, S0, S2, offset_of!(Frame, back) as i32);
        self.a.cmp64_zero(S0);
        self.a.jump_if(Cond::Eq, go);
        self.a.jump_to(S0);
        // Whoever called is interpreted.
        self.a.bind(go);
        for (from, to) in [
            (offset_of!(Frame, pc), place!(pc)),
            (offset_of!(Frame, body), place!(body)),
        ] {
            self.a.load(Width::W32, S0, S2, from as i32);
            self.a.store(Width::W32, S0, CTX, to);
        }
        self.a
            .load(Width::W32, S0, S2, offset_of!(Frame, base) as i32);
        self.a.load(Width::W64, S1, CTX, place!(stack));
        self.a.index(S0, S1, S0, 3);
        self.a.store(Width::W64, S0, CTX, place!(regs));
        self.a.imm(S0, GO as u64);
        self.a.jump(self.out);
        self.a.bind(done);
        self.a.store(Width::W64, REGS, CTX, place!(regs));
        self.a.store32_imm(self.f as i32, CTX, place!(body));
        self.a.imm(S0, DONE as u64);
        self.a.jump(self.out);
    }

    fn op(&mut self, i: usize) -> Option<()> {
        use Op::*;
        let op = self.op_at(i);
        let to = target(op).map_or(0, |t| (i as i32 + 1 + t) as usize);
        macro_rules! br {
            ($c:expr) => {{
                self.go_if(i, to, $c);
            }};
        }
        match uses(op, self.both(i), |_, _| {}) {
            Way::Here => {}
            Way::Aid | Way::Make => return self.aid(i, op, to),
            Way::Leave => match op {
                Unreachable {} => {
                    let l = self.trap(Trap::Unreachable, i);
                    self.a.jump(l);
                    return Some(());
                }
                Call { base, f } => {
                    self.spill(self.live[i] & !self.synced);
                    self.synced |= self.live[i];
                    let l = self.leave(ONCE, i);
                    self.enter(i, base, Some(f), l);
                    return Some(());
                }
                CallIndirect { base, i: k } => {
                    let Some(More { x: 0, v: sig }) = self.more(i) else {
                        self.pass(i);
                        return Some(());
                    };
                    let l = self.leave(ONCE, i);
                    let x = self.get(k, S0);
                    self.a.cmp64_mem(x, CTX, place!(elements));
                    self.a.jump_if(Cond::AboveEq, l);
                    // Three words again.
                    self.a.index(S1, x, x, 1);
                    self.a.shl64(S1, 3);
                    self.a.load(Width::W64, S2, CTX, place!(table));
                    self.a.add64(S2, S1);
                    self.a
                        .cmp_mem_imm(S2, offset_of!(Element, sig) as i32, sig as i32);
                    self.a.jump_if(Cond::Ne, l);
                    self.a
                        .load(Width::W32, S1, S2, offset_of!(Element, inst) as i32);
                    self.a.load(Width::W32, S0, CTX, place!(me));
                    self.a.cmp32(S0, S1);
                    self.a.jump_if(Cond::Ne, l);
                    self.a
                        .load(Width::W32, S1, S2, offset_of!(Element, body) as i32);
                    self.spill(self.live[i] & !self.synced);
                    self.synced |= self.live[i];
                    let l = self.leave(ONCE, i);
                    self.enter(i, base, None, l);
                    return Some(());
                }
                CallRef { base, r } => {
                    self.spill(self.live[i] & !self.synced);
                    self.synced |= self.live[i];
                    let l = self.leave(ONCE, i);
                    self.object(r, FUNC, l);
                    self.a.load(Width::W32, S0, CTX, place!(me));
                    self.a.load(Width::W32, S1, S2, func_inst());
                    self.a.cmp32(S0, S1);
                    self.a.jump_if(Cond::Ne, l);
                    self.a.load(Width::W32, S1, S2, func_body());
                    self.enter(i, base, None, l);
                    return Some(());
                }
                TailCall { base, f } if self.callee(f).0 <= 8 => {
                    self.spill(self.live[i] & !self.synced);
                    self.synced |= self.live[i];
                    let l = self.leave(ONCE, i);
                    let (params, frame) = self.callee(f);
                    self.a
                        .add64_imm(S0, REGS, (frame as usize + SPARE) as i32 * 8);
                    self.a.cmp64_mem(S0, CTX, place!(last));
                    self.a.jump_if(Cond::Above, l);
                    self.a.load(Width::W64, S1, CTX, place!(entries));
                    self.a.load(Width::W64, S1, S1, f as i32 * 8);
                    self.a.cmp64_zero(S1);
                    self.a.jump_if(Cond::Eq, l);
                    for k in 0..params as i32 {
                        self.a.load(Width::W64, S0, REGS, (base as i32 + k) * 8);
                        self.a.store(Width::W64, S0, REGS, k * 8);
                    }
                    self.a.jump_to(S1);
                    return Some(());
                }
                // The first registers are where results belong.
                RetMany { s, n } if n <= 8 => {
                    self.spill(self.live[i] & !self.synced);
                    for k in 0..n as i32 {
                        self.a.load(Width::W64, S0, REGS, (s as i32 + k) * 8);
                        self.a.store(Width::W64, S0, REGS, k * 8);
                    }
                    self.ret();
                    return Some(());
                }
                _ => {
                    self.pass(i);
                    return Some(());
                }
            },
        }
        match op {
            Move { d, s } => {
                if let (Home::F(_), _) | (_, Home::F(_)) =
                    (self.homes[d as usize], self.homes[s as usize])
                {
                    let f = self.getf(s, X0);
                    self.putf(d, f);
                } else {
                    let g = match self.homes[d as usize] {
                        Home::G(h) => self.get(s, h),
                        _ => self.get(s, S0),
                    };
                    self.put(d, g);
                }
            }
            MoveV { d, s } => {
                let to = self.dstv(d, X0);
                let f = self.getv(s, to);
                self.putv(d, f);
            }
            Const { d, v } => self.constant(d, v as u64),
            ConstS { d, v } => self.constant(d, v as i64 as u64),
            ConstP { d, i } => self.constant(d, self.m.pool[i as usize]),
            ConstV { d, i } => {
                let to = self.dstv(d, X0);
                self.a.vimm(to, self.wide(i as usize));
                self.putv(d, to);
            }
            SelectV { d, a, b } => {
                let Some(More { x: c, .. }) = self.more(i) else {
                    return None;
                };
                let done = self.a.label();
                let c = self.get(c, S2);
                self.a.cmp32_imm(c, 0);
                let x = self.getv(a, X0);
                self.a.vmov(X0, x);
                self.a.jump_if(Cond::Ne, done);
                let y = self.getv(b, X0);
                self.a.vmov(X0, y);
                self.a.bind(done);
                self.putv(d, X0);
            }
            Select { d, a, b } => {
                let Some(More { x: c, .. }) = self.more(i) else {
                    return None;
                };
                let x = self.get(b, S1);
                self.a.mov(S1, x);
                let y = self.get(a, S0);
                self.a.mov(S0, y);
                let c = self.get(c, S2);
                self.a.cmp32_imm(c, 0);
                self.a.move_if(Cond::Eq, S0, S1);
                self.put(d, S0);
            }
            Jump { .. } => self.go(i, to),
            BrIf { c, .. } => {
                let x = self.get(c, S0);
                self.a.cmp64_zero(x);
                br!(Cond::Ne)
            }
            BrIfNot { c, .. } => {
                let x = self.get(c, S0);
                self.a.cmp64_zero(x);
                br!(Cond::Eq)
            }
            BrTable { i: r, n } => {
                let x = self.get(r, S0);
                self.a.mov32(S0, x);
                let (fine, table) = (self.a.label(), self.a.label());
                self.a.cmp32_imm(S0, i32::try_from(n).ok()?);
                self.a.jump_if(Cond::Below, fine);
                self.a.imm(S0, n as u64);
                self.a.bind(fine);
                self.a.op32_imm(Alu::Mul, S0, S0, JUMP as i32);
                self.a.address(S1, table);
                self.a.add64(S0, S1);
                self.a.jump_to(S0);
                self.a.bind(table);
                for k in 0..=n as usize {
                    self.a.jump(self.labels[i + 1 + k]);
                }
            }
            BrEq { a, b, .. } => {
                self.compare(true, a, b);
                br!(Cond::Eq)
            }
            BrNe { a, b, .. } => {
                self.compare(true, a, b);
                br!(Cond::Ne)
            }
            BrLtU { a, b, .. } => {
                self.compare(true, a, b);
                br!(Cond::Below)
            }
            BrLeU { a, b, .. } => {
                self.compare(true, b, a);
                br!(Cond::AboveEq)
            }
            BrLtS32 { a, b, .. } => {
                self.compare(false, a, b);
                br!(Cond::Lt)
            }
            BrLeS32 { a, b, .. } => {
                self.compare(false, a, b);
                br!(Cond::Le)
            }
            BrLtS64 { a, b, .. } => {
                self.compare(true, a, b);
                br!(Cond::Lt)
            }
            BrLeS64 { a, b, .. } => {
                self.compare(true, a, b);
                br!(Cond::Le)
            }
            BrEqI32 { a, v, .. } => {
                self.compare_imm(false, a, v);
                br!(Cond::Eq)
            }
            BrNeI32 { a, v, .. } => {
                self.compare_imm(false, a, v);
                br!(Cond::Ne)
            }
            BrLtSI32 { a, v, .. } => {
                self.compare_imm(false, a, v);
                br!(Cond::Lt)
            }
            BrGtSI32 { a, v, .. } => {
                self.compare_imm(false, a, v);
                br!(Cond::Gt)
            }
            BrLtUI32 { a, v, .. } => {
                self.compare_imm(false, a, v);
                br!(Cond::Below)
            }
            BrGtUI32 { a, v, .. } => {
                self.compare_imm(false, a, v);
                br!(Cond::Above)
            }
            BrEqI64 { a, v, .. } => {
                self.compare_imm(true, a, v);
                br!(Cond::Eq)
            }
            BrNeI64 { a, v, .. } => {
                self.compare_imm(true, a, v);
                br!(Cond::Ne)
            }
            BrLtSI64 { a, v, .. } => {
                self.compare_imm(true, a, v);
                br!(Cond::Lt)
            }
            BrGtSI64 { a, v, .. } => {
                self.compare_imm(true, a, v);
                br!(Cond::Gt)
            }
            BrLtUI64 { a, v, .. } => {
                self.compare_imm(true, a, v);
                br!(Cond::Below)
            }
            BrGtUI64 { a, v, .. } => {
                self.compare_imm(true, a, v);
                br!(Cond::Above)
            }
            Ret {} => self.ret(),
            Ret1 { s } => {
                match self.homes[s as usize] {
                    Home::F(f) => self.a.fstore(f, REGS, 0),
                    _ => {
                        let g = self.get(s, S0);
                        self.a.store(Width::W64, g, REGS, 0);
                    }
                }
                self.ret();
            }
            And { d, a, b } => self.alu(true, Alu::And, d, a, b),
            Or { d, a, b } => self.alu(true, Alu::Or, d, a, b),
            Xor { d, a, b } => self.alu(true, Alu::Xor, d, a, b),
            Add32 { d, a, b } => self.alu(false, Alu::Add, d, a, b),
            Sub32 { d, a, b } => self.alu(false, Alu::Sub, d, a, b),
            Mul32 { d, a, b } => self.alu(false, Alu::Mul, d, a, b),
            Add64 { d, a, b } => self.alu(true, Alu::Add, d, a, b),
            Sub64 { d, a, b } => self.alu(true, Alu::Sub, d, a, b),
            Mul64 { d, a, b } => self.alu(true, Alu::Mul, d, a, b),
            AddI32 { d, a, v } => self.alu_imm(false, Alu::Add, d, a, v),
            MulI32 { d, a, v } => self.alu_imm(false, Alu::Mul, d, a, v),
            AndI32 { d, a, v } => self.alu_imm(false, Alu::And, d, a, v),
            OrI32 { d, a, v } => self.alu_imm(false, Alu::Or, d, a, v),
            XorI32 { d, a, v } => self.alu_imm(false, Alu::Xor, d, a, v),
            AddI64 { d, a, v } => self.alu_imm(true, Alu::Add, d, a, v),
            MulI64 { d, a, v } => self.alu_imm(true, Alu::Mul, d, a, v),
            AndI64 { d, a, v } => self.alu_imm(true, Alu::And, d, a, v),
            OrI64 { d, a, v } => self.alu_imm(true, Alu::Or, d, a, v),
            XorI64 { d, a, v } => self.alu_imm(true, Alu::Xor, d, a, v),
            DivS32 { d, a, b } => self.divide(i, false, true, false, (d, a, b)),
            DivU32 { d, a, b } => self.divide(i, false, false, false, (d, a, b)),
            RemS32 { d, a, b } => self.divide(i, false, true, true, (d, a, b)),
            RemU32 { d, a, b } => self.divide(i, false, false, true, (d, a, b)),
            DivS64 { d, a, b } => self.divide(i, true, true, false, (d, a, b)),
            DivU64 { d, a, b } => self.divide(i, true, false, false, (d, a, b)),
            RemS64 { d, a, b } => self.divide(i, true, true, true, (d, a, b)),
            RemU64 { d, a, b } => self.divide(i, true, false, true, (d, a, b)),
            Shl32 { d, a, b } => self.shift(false, Sh::Left, d, a, b),
            ShrS32 { d, a, b } => self.shift(false, Sh::Signed, d, a, b),
            ShrU32 { d, a, b } => self.shift(false, Sh::Right, d, a, b),
            Shl64 { d, a, b } => self.shift(true, Sh::Left, d, a, b),
            ShrS64 { d, a, b } => self.shift(true, Sh::Signed, d, a, b),
            ShrU64 { d, a, b } => self.shift(true, Sh::Right, d, a, b),
            ShlI32 { d, a, v } => self.shift_imm(false, Sh::Left, d, a, v),
            ShrSI32 { d, a, v } => self.shift_imm(false, Sh::Signed, d, a, v),
            ShrUI32 { d, a, v } => self.shift_imm(false, Sh::Right, d, a, v),
            ShlI64 { d, a, v } => self.shift_imm(true, Sh::Left, d, a, v),
            ShrSI64 { d, a, v } => self.shift_imm(true, Sh::Signed, d, a, v),
            ShrUI64 { d, a, v } => self.shift_imm(true, Sh::Right, d, a, v),
            Rotl32 { d, a, b } => self.turn_by(false, true, d, a, b),
            Rotr32 { d, a, b } => self.turn_by(false, false, d, a, b),
            Rotl64 { d, a, b } => self.turn_by(true, true, d, a, b),
            Rotr64 { d, a, b } => self.turn_by(true, false, d, a, b),
            RotlI32 { d, a, v } => self.turn_imm(false, d, a, v),
            RotlI64 { d, a, v } => self.turn_imm(true, d, a, v),
            Eq { d, a, b } => {
                self.compare(true, a, b);
                self.truth(d, Cond::Eq)
            }
            Ne { d, a, b } => {
                self.compare(true, a, b);
                self.truth(d, Cond::Ne)
            }
            LtU { d, a, b } => {
                self.compare(true, a, b);
                self.truth(d, Cond::Below)
            }
            LeU { d, a, b } => {
                self.compare(true, b, a);
                self.truth(d, Cond::AboveEq)
            }
            LtS32 { d, a, b } => {
                self.compare(false, a, b);
                self.truth(d, Cond::Lt)
            }
            LeS32 { d, a, b } => {
                self.compare(false, a, b);
                self.truth(d, Cond::Le)
            }
            LtS64 { d, a, b } => {
                self.compare(true, a, b);
                self.truth(d, Cond::Lt)
            }
            LeS64 { d, a, b } => {
                self.compare(true, a, b);
                self.truth(d, Cond::Le)
            }
            EqI32 { d, a, v } => {
                self.compare_imm(false, a, v);
                self.truth(d, Cond::Eq)
            }
            NeI32 { d, a, v } => {
                self.compare_imm(false, a, v);
                self.truth(d, Cond::Ne)
            }
            LtSI32 { d, a, v } => {
                self.compare_imm(false, a, v);
                self.truth(d, Cond::Lt)
            }
            GtSI32 { d, a, v } => {
                self.compare_imm(false, a, v);
                self.truth(d, Cond::Gt)
            }
            LtUI32 { d, a, v } => {
                self.compare_imm(false, a, v);
                self.truth(d, Cond::Below)
            }
            GtUI32 { d, a, v } => {
                self.compare_imm(false, a, v);
                self.truth(d, Cond::Above)
            }
            EqI64 { d, a, v } => {
                self.compare_imm(true, a, v);
                self.truth(d, Cond::Eq)
            }
            NeI64 { d, a, v } => {
                self.compare_imm(true, a, v);
                self.truth(d, Cond::Ne)
            }
            LtSI64 { d, a, v } => {
                self.compare_imm(true, a, v);
                self.truth(d, Cond::Lt)
            }
            GtSI64 { d, a, v } => {
                self.compare_imm(true, a, v);
                self.truth(d, Cond::Gt)
            }
            LtUI64 { d, a, v } => {
                self.compare_imm(true, a, v);
                self.truth(d, Cond::Below)
            }
            GtUI64 { d, a, v } => {
                self.compare_imm(true, a, v);
                self.truth(d, Cond::Above)
            }
            Clz32 { d, s } => self.unary(d, s, |a, d, s| a.leading_zeros(false, d, s)),
            Ctz32 { d, s } => self.unary(d, s, |a, d, s| a.trailing_zeros(false, d, s)),
            Clz64 { d, s } => self.unary(d, s, |a, d, s| a.leading_zeros(true, d, s)),
            Ctz64 { d, s } => self.unary(d, s, |a, d, s| a.trailing_zeros(true, d, s)),
            Popcnt { d, s } => self.unary(d, s, |a, d, s| a.ones(d, s)),
            Ext8S32 { d, s } => self.unary(d, s, |a, d, s| a.extend(false, 8, d, s)),
            Ext16S32 { d, s } => self.unary(d, s, |a, d, s| a.extend(false, 16, d, s)),
            Ext8S64 { d, s } => self.unary(d, s, |a, d, s| a.extend(true, 8, d, s)),
            Ext16S64 { d, s } => self.unary(d, s, |a, d, s| a.extend(true, 16, d, s)),
            Ext32S64 { d, s } => self.unary(d, s, |a, d, s| a.extend(true, 32, d, s)),
            Wrap { d, s } => self.unary(d, s, |a, d, s| a.mov32(d, s)),

            AddF32 { d, a, b } => self.fmath(false, Fop::Add, d, a, b),
            SubF32 { d, a, b } => self.fmath(false, Fop::Sub, d, a, b),
            MulF32 { d, a, b } => self.fmath(false, Fop::Mul, d, a, b),
            DivF32 { d, a, b } => self.fmath(false, Fop::Div, d, a, b),
            AddF64 { d, a, b } => self.fmath(true, Fop::Add, d, a, b),
            SubF64 { d, a, b } => self.fmath(true, Fop::Sub, d, a, b),
            MulF64 { d, a, b } => self.fmath(true, Fop::Mul, d, a, b),
            DivF64 { d, a, b } => self.fmath(true, Fop::Div, d, a, b),
            MinF32 { d, a, b } => self.fchoose(false, false, d, a, b),
            MaxF32 { d, a, b } => self.fchoose(false, true, d, a, b),
            MinF64 { d, a, b } => self.fchoose(true, false, d, a, b),
            MaxF64 { d, a, b } => self.fchoose(true, true, d, a, b),
            CopysignF32 { d, a, b } => self.copysign(1 << 31, d, a, b),
            CopysignF64 { d, a, b } => self.copysign(1 << 63, d, a, b),
            EqF32 { d, a, b } => self.ftruth(false, Rel::Eq, d, a, b),
            NeF32 { d, a, b } => self.ftruth(false, Rel::Ne, d, a, b),
            LtF32 { d, a, b } => self.ftruth(false, Rel::Lt, d, a, b),
            LeF32 { d, a, b } => self.ftruth(false, Rel::Le, d, a, b),
            EqF64 { d, a, b } => self.ftruth(true, Rel::Eq, d, a, b),
            NeF64 { d, a, b } => self.ftruth(true, Rel::Ne, d, a, b),
            LtF64 { d, a, b } => self.ftruth(true, Rel::Lt, d, a, b),
            LeF64 { d, a, b } => self.ftruth(true, Rel::Le, d, a, b),
            AbsF32 { d, s } => self.fbits(Alu::And, 0x7FFF_FFFF, d, s),
            NegF32 { d, s } => self.fbits(Alu::Xor, 1 << 31, d, s),
            AbsF64 { d, s } => self.fbits(Alu::And, !(1 << 63), d, s),
            NegF64 { d, s } => self.fbits(Alu::Xor, 1 << 63, d, s),
            SqrtF32 { d, s } => self.funary(d, s, |a, d, s| a.fsqrt32(d, s)),
            SqrtF64 { d, s } => self.funary(d, s, |a, d, s| a.fsqrt(d, s)),
            F32FromF64 { d, s } => self.funary(d, s, |a, d, s| a.narrow(d, s)),
            F64FromF32 { d, s } => self.funary(d, s, |a, d, s| a.widen(d, s)),
            F64FromS32 { d, s } | F32FromS32 { d, s } => {
                let x = self.get(s, S0);
                self.a.extend(true, 32, S0, x);
                let to = self.dstf(d, X1);
                self.a.from_wide(matches!(op, F64FromS32 { .. }), to, S0);
                self.putf(d, to);
            }
            F64FromU32 { d, s } | F32FromU32 { d, s } => {
                let x = self.get(s, S0);
                self.a.mov32(S0, x);
                let to = self.dstf(d, X1);
                self.a.from_wide(matches!(op, F64FromU32 { .. }), to, S0);
                self.putf(d, to);
            }
            Conv { op, d, s } => self.convert(i, op, d, s),

            Load8U { d, a, off } => self.load(i, Width::U8, false, d, a, off as i32),
            Load16U { d, a, off } => self.load(i, Width::U16, false, d, a, off as i32),
            Load32 { d, a, off } => self.load(i, Width::W32, false, d, a, off as i32),
            Load64 { d, a, off } => self.load(i, Width::W64, true, d, a, off as i32),
            Load8S32 { d, a, off } => self.load(i, Width::S8, false, d, a, off as i32),
            Load16S32 { d, a, off } => self.load(i, Width::S16, false, d, a, off as i32),
            Load8S64 { d, a, off } => self.load(i, Width::S8, true, d, a, off as i32),
            Load16S64 { d, a, off } => self.load(i, Width::S16, true, d, a, off as i32),
            Load32S64 { d, a, off } => self.load(i, Width::W32, true, d, a, off as i32),
            Load8UAt { d, a, b } => self.load_at(i, Width::U8, d, a, b),
            Load32At { d, a, b } => self.load_at(i, Width::W32, d, a, b),
            Load64At { d, a, b } => self.load_at(i, Width::W64, d, a, b),
            Store8 { a, s, off } => self.store(i, Width::U8, a, s, off as i32),
            Store16 { a, s, off } => self.store(i, Width::U16, a, s, off as i32),
            Store32 { a, s, off } => self.store(i, Width::W32, a, s, off as i32),
            Store64 { a, s, off } => self.store(i, Width::W64, a, s, off as i32),
            LoadV { d, a, off } => {
                let x = self.address(i, a, off as i32, 16);
                let to = self.dstv(d, X0);
                self.a.vload_x(to, MEM, x, off as i32);
                self.putv(d, to);
            }
            StoreV { a, s, off } => {
                let x = self.address(i, a, off as i32, 16);
                let f = self.getv(s, X0);
                self.a.vstore_x(f, MEM, x, off as i32);
            }
            MemorySize { d, .. } => {
                self.a.load(Width::W64, S0, CTX, place!(size));
                self.a.shr64(S0, PAGE.trailing_zeros() as u8);
                self.put(d, S0);
            }
            GlobalGet { d, i } => {
                self.a.load(Width::W64, S1, CTX, place!(globals));
                self.from_memory(d, S1, i as i32 * 8);
            }
            GlobalSet { s, i } => {
                self.a.load(Width::W64, S1, CTX, place!(globals));
                self.to_memory(s, S1, i as i32 * 8);
            }
            GlobalGetV { d, i } => {
                self.a.load(Width::W64, S1, CTX, place!(globals));
                let to = self.dstv(d, X0);
                self.a.vload(to, S1, i as i32 * 8);
                self.putv(d, to);
            }
            GlobalSetV { s, i } => {
                self.a.load(Width::W64, S1, CTX, place!(globals));
                let f = self.getv(s, X0);
                self.a.vstore(f, S1, i as i32 * 8);
            }
            SharedGet { i: k, .. } | SharedSet { i: k, .. } if self.known.wide[k as usize] => {
                self.pass(i);
            }
            SharedGet { d, i } => {
                self.a.load(Width::W64, S1, CTX, place!(shared));
                self.a.load(Width::W64, S1, S1, i as i32 * 8);
                self.from_memory(d, S1, 0);
            }
            SharedSet { s, i } => {
                self.a.load(Width::W64, S1, CTX, place!(shared));
                self.a.load(Width::W64, S1, S1, i as i32 * 8);
                self.to_memory(s, S1, 0);
            }
            Mem { op, d, a } => {
                let Some(More { v, .. }) = self.more(i) else {
                    return None;
                };
                let off = i32::try_from(self.m.pool[v as usize]).unwrap_or(i32::MAX);
                if self.m.memories[0].wide || off > i32::MAX - 16 {
                    self.pass(i);
                    return Some(());
                }
                let (w, wide) = match op {
                    0x2c => (Width::S8, false),
                    0x2d | 0x31 | 0x3a | 0x3c => (Width::U8, false),
                    0x2e => (Width::S16, false),
                    0x2f | 0x33 | 0x3b | 0x3d => (Width::U16, false),
                    0x30 => (Width::S8, true),
                    0x32 => (Width::S16, true),
                    0x34 => (Width::W32, true),
                    0x29 | 0x2b | 0x37 | 0x39 => (Width::W64, true),
                    _ => (Width::W32, false),
                };
                if op >= 0x36 {
                    self.store(i, w, a, d, off);
                } else {
                    self.load(i, w, wide, d, a, off);
                }
            }
            MemV { op, d, a } => {
                let [Some(More { v, .. }), Some(More { x: from, v: lane })] = self.both(i) else {
                    return None;
                };
                let off = i32::try_from(self.m.pool[v as usize]).unwrap_or(i32::MAX);
                if self.m.memories[0].wide || off > i32::MAX - 16 {
                    self.pass(i);
                    return Some(());
                }
                self.vector_memory(i, op, (d, a), (from, lane as u8), off);
            }
            V1 { .. }
            | V2 { .. }
            | V3 { .. }
            | Relaxed2 { .. }
            | Relaxed3 { .. }
            | VLane { .. }
            | Shuffle { .. } => self.vector(op, self.more(i)),
            I31 { d, s } => {
                let x = self.get(s, S0);
                self.a.op32_imm(Alu::And, S0, x, 0x7fff_ffff);
                self.a.imm(S1, refs::i31(0));
                self.a.op64(Alu::Or, S0, S0, S1);
                self.put(d, S0);
            }
            I31Get { d, s, signed } => {
                let l = self.leave(ONCE, i);
                let x = self.get(s, S0);
                self.a.mov(S1, x);
                self.a.shr64(S1, 32);
                self.a.cmp32_imm(S1, (refs::i31(0) >> 32) as i32);
                self.a.jump_if(Cond::Ne, l);
                self.a.mov32(S0, x);
                if signed {
                    self.a.shift_imm(false, Sh::Left, S0, S0, 1);
                    self.a.shift_imm(false, Sh::Signed, S0, S0, 1);
                }
                self.put(d, S0);
            }
            StructGet { d, s, i: k } => {
                self.fields(i, s, k + 1, false);
                self.from_memory(d, S2, k as i32 * 8);
            }
            StructSet { s, v, i: k } => {
                self.fields(i, s, k + 1, true);
                self.to_memory(v, S2, k as i32 * 8);
            }
            StructGetV { d, s, i: k } => {
                self.fields(i, s, k + 2, false);
                let to = self.dstv(d, X0);
                self.a.vload(to, S2, k as i32 * 8);
                self.putv(d, to);
            }
            StructSetV { s, v, i: k } => {
                self.fields(i, s, k + 2, true);
                let f = self.getv(v, X0);
                self.a.vstore(f, S2, k as i32 * 8);
            }
            ArrayLen { d, s } => {
                let l = self.leave(ONCE, i);
                self.object(s, ARRAY, l);
                self.from_memory(d, S2, array_len());
            }
            ArrayGet { size, d, s, i: k } => {
                let x = self.items(i, s, k, size, false);
                if let (Home::F(f), 2 | 3) = (self.homes[d as usize], size) {
                    self.a.fload_x(size == 3, f, S2, x, 0);
                    self.changed(d);
                } else {
                    let to = self.dst(d, S0);
                    self.a.load_x(part(size), false, to, S2, x, 0);
                    self.put(d, to);
                }
            }
            ArraySet { size, s, i: k, v } => {
                let x = self.items(i, s, k, size, true);
                if let (Home::F(f), 2 | 3) = (self.homes[v as usize], size) {
                    self.a.fstore_x(size == 3, f, S2, x, 0);
                } else {
                    let g = self.get(v, S1);
                    self.a.store_x(part(size), g, S2, x, 0);
                }
            }
            Test { d, s } => {
                let (yes, no, done) = (self.a.label(), self.a.label(), self.a.label());
                self.is_type(s, self.more(i), yes, no);
                self.a.bind(yes);
                self.a.imm(S0, 1);
                self.a.jump(done);
                self.a.bind(no);
                self.a.imm(S0, 0);
                self.a.bind(done);
                self.put(d, S0);
            }
            Cast { s } => {
                let yes = self.a.label();
                let l = self.leave(ONCE, i);
                self.is_type(s, self.more(i), yes, l);
                self.a.bind(yes);
            }
            BrCast { s, .. } | BrCastFail { s, .. } => {
                let (there, on) = (self.a.label(), self.a.label());
                if let BrCast { .. } = op {
                    self.is_type(s, self.more(i), there, on);
                } else {
                    self.is_type(s, self.more(i), on, there);
                }
                self.a.bind(there);
                self.go(i, to);
                self.a.bind(on);
            }
            NotNull { s } => {
                let l = self.leave(ONCE, i);
                let x = self.get(s, S0);
                self.a.imm(S1, crate::wasm::refs::NULL);
                self.a.cmp64(x, S1);
                self.a.jump_if(Cond::Eq, l);
            }
            _ => unreachable!("one that isn't done here"),
        }
        Some(())
    }

    /// Go to `no` unless a reference is to an object of this kind. Then that
    /// is at S2, and what the heap has of it at S1.
    fn object(&mut self, s: S, kind: u8, no: Label) {
        let x = self.get(s, S0);
        self.a.mov(S1, x);
        self.a.shr64(S1, 32);
        self.a
            .cmp32_imm(S1, (refs::object(crate::value::ObjId(0)) >> 32) as i32);
        self.a.jump_if(Cond::Ne, no);
        self.a.mov32(S1, x);
        self.a.load(Width::W64, S2, CTX, place!(objects));
        self.a.object(S1, S2, S1);
        self.a.load(Width::U8, S2, S1, OBJ_KIND);
        self.a.cmp32_imm(S2, KIND_WASM as i32);
        self.a.jump_if(Cond::Ne, no);
        self.a.load(Width::W64, S2, S1, OBJ_KIND + 8);
        self.a.load(Width::U8, S0, S2, 0);
        self.a.cmp32_imm(S0, kind as i32);
        self.a.jump_if(Cond::Ne, no);
    }
    /// It will be written to: the collector has to know if it is old. The
    /// interpreter tells it.
    fn note(&mut self, l: Label) {
        self.a.load(Width::U16, S0, S1, OBJ_FLAGS);
        let both = (flag::MARK | flag::NOTED) as i32;
        self.a.op32_imm(Alu::And, S0, S0, both);
        self.a.cmp32_imm(S0, flag::MARK as i32);
        self.a.jump_if(Cond::Eq, l);
    }
    /// The fields of a struct that has at least `n` are at S2 then.
    fn fields(&mut self, i: usize, s: S, n: u16, write: bool) {
        let l = self.leave(ONCE, i);
        self.object(s, STRUCT, l);
        self.a.cmp_mem_imm(S2, struct_len(), n as i32);
        self.a.jump_if(Cond::Below, l);
        if write {
            self.note(l);
        }
        self.a.load(Width::W64, S2, S2, struct_fields());
    }
    /// The elements of an array are at S2 then, and how far from there one
    /// that it has is comes back.
    fn items(&mut self, i: usize, s: S, k: S, size: u8, write: bool) -> G {
        let l = self.leave(ONCE, i);
        self.object(s, ARRAY, l);
        self.a.load(Width::U8, S0, S2, array_size());
        self.a.cmp32_imm(S0, size as i32);
        self.a.jump_if(Cond::Ne, l);
        if write && size == 3 {
            self.note(l);
        }
        let x = self.get(k, S0);
        self.a.cmp64_mem(x, S2, array_len());
        self.a.jump_if(Cond::AboveEq, l);
        self.a.load(Width::W64, S2, S2, array_items());
        if size == 0 {
            return x;
        }
        self.a.shift_imm(true, Sh::Left, S0, x, size);
        S0
    }
    /// Go to `yes` if a reference is to an object of a type that a module
    /// has defined, else to `no`.
    fn is_type(&mut self, s: S, more: Option<Op>, yes: Label, no: Label) {
        let Some(Op::More { x: null, v: ty }) = more else {
            unreachable!("a type");
        };
        let x = self.get(s, S0);
        self.a.cmp64_zero(x);
        self.a.jump_if(Cond::Eq, if null != 0 { yes } else { no });
        let known = &self.types.all[ty as usize];
        let kind = match known.def.comp {
            types::Comp::Struct(_) => STRUCT,
            types::Comp::Array(_) => ARRAY,
            types::Comp::Func(_) => FUNC,
        };
        self.object(s, kind, no);
        let at = if kind == FUNC {
            func_type()
        } else {
            wasm_type()
        };
        self.a.load(Width::W32, S0, S2, at);
        self.a.cmp32_imm(S0, ty as i32);
        self.a.jump_if(Cond::Eq, yes);
        if known.def.fin {
            return self.a.jump(no);
        }
        // It is in the list of types above that of the object.
        let depth = known.depth() as i32;
        self.a
            .op64_imm(Alu::Mul, S0, S0, size_of::<types::Known>() as i32);
        self.a.load(Width::W64, S1, CTX, place!(types));
        self.a.add64(S1, S0);
        let chain = types::Known::CHAIN_AT as i32;
        self.a.cmp_mem_imm(S1, chain + 8, depth);
        self.a.jump_if(Cond::BelowEq, no);
        self.a.load(Width::W64, S1, S1, chain);
        self.a.cmp_mem_imm(S1, depth * 4, ty as i32);
        self.a.jump_if(Cond::Eq, yes);
        self.a.jump(no);
    }

    fn from_memory(&mut self, d: S, b: G, off: i32) {
        if let Home::F(f) = self.homes[d as usize] {
            self.a.fload(f, b, off);
            return self.changed(d);
        }
        let to = self.dst(d, S0);
        self.a.load(Width::W64, to, b, off);
        self.put(d, to);
    }
    fn to_memory(&mut self, s: S, b: G, off: i32) {
        match self.homes[s as usize] {
            Home::F(f) => self.a.fstore(f, b, off),
            _ => {
                let g = self.get(s, S0);
                self.a.store(Width::W64, g, b, off);
            }
        }
    }

    fn constant(&mut self, d: S, v: u64) {
        if let Home::F(f) = self.homes[d as usize] {
            self.a.fimm(f, f64::from_bits(v));
            return self.changed(d);
        }
        let to = self.dst(d, S0);
        self.a.imm(to, v);
        self.put(d, to);
    }
    fn unary(&mut self, d: S, s: S, f: impl Fn(&mut Asm, G, G)) {
        let x = self.get(s, S0);
        let to = self.dst(d, S0);
        f(&mut self.a, to, x);
        self.put(d, to);
    }
    fn funary(&mut self, d: S, s: S, f: impl Fn(&mut Asm, F, F)) {
        let x = self.getf(s, X0);
        let to = self.dstf(d, X1);
        f(&mut self.a, to, x);
        self.putf(d, to);
    }

    /// Have the engine do it, without leaving.
    /// 128 bits from the pool.
    fn wide(&self, i: usize) -> u128 {
        self.m.pool[i] as u128 | (self.m.pool[i + 1] as u128) << 64
    }

    fn vector(&mut self, op: Op, more: Option<Op>) {
        use Op::*;
        let (x, v) = match more {
            Some(More { x, v }) => (x, v),
            _ => (0, 0),
        };
        match op {
            V1 { op, d, a } if is_number(op) => {
                let f = self.getv(a, X0);
                let to = self.dst(d, S0);
                self.a.v_number(op, to, f);
                self.put(d, to);
            }
            V1 { op, d, a } => {
                let to = self.dstv(d, X0);
                match op {
                    0..=18 => {
                        let g = self.get(a, S0);
                        self.a.vsplat(op, to, g);
                    }
                    19 | 20 => {
                        let f = self.getf(a, X0);
                        self.a.vsplat_f(op == 20, to, f);
                    }
                    _ => {
                        let f = self.getv(a, X0);
                        self.a.v1(op, to, f);
                    }
                }
                self.putv(d, to);
            }
            V2 { op, d, a, b } => {
                let to = self.dstv(d, X0);
                let f = self.getv(a, X0);
                if is_shift(op) {
                    let n = self.get(b, S0);
                    self.a.vshift(op, to, f, n);
                } else {
                    let y = self.getv(b, X1);
                    self.a.v2(op, to, f, y);
                }
                self.putv(d, to);
            }
            Relaxed2 { op, d, a, b } => {
                let to = self.dstv(d, X0);
                let (f, y) = (self.getv(a, X0), self.getv(b, X1));
                match op {
                    0x00 => self.a.v2(14, to, f, y),
                    0x0d => self.a.v2(232, to, f, y),
                    0x0e => self.a.v2(233, to, f, y),
                    0x0f => self.a.v2(244, to, f, y),
                    0x10 => self.a.v2(245, to, f, y),
                    0x11 => self.a.v2(130, to, f, y),
                    _ => self.a.vdot(to, f, y),
                }
                self.putv(d, to);
            }
            V3 { d, a, b, .. }
            | Relaxed3 {
                op: 0x09..=0x0c,
                d,
                a,
                b,
            } => {
                let to = self.dstv(d, X0);
                let (f, y) = (self.getv(a, X0), self.getv(b, X1));
                let mask = self.getv(x, XU);
                self.a.vselect(to, f, y, mask);
                self.putv(d, to);
            }
            Relaxed3 { op, d, a, b } => {
                let to = self.dstv(d, X0);
                let (f, y) = (self.getv(a, X0), self.getv(b, X1));
                // The product, and then the sum with the third.
                let then = match op {
                    0x05 | 0x06 => {
                        self.a.v2(230, X1, f, y);
                        op - 0x05 + 228
                    }
                    0x07 | 0x08 => {
                        self.a.v2(242, X1, f, y);
                        op - 0x07 + 240
                    }
                    _ => {
                        self.a.vdot(X1, f, y);
                        self.a.v1(126, X1, X1);
                        174
                    }
                };
                let z = self.getv(x, X0);
                self.a.v2(then, to, z, X1);
                self.putv(d, to);
            }
            VLane { op, d, a, b } => {
                let f = self.getv(a, X0);
                if matches!(op, 23 | 26 | 28 | 30 | 32 | 34) {
                    let g = self.get(x, S1);
                    let to = self.dstv(d, X0);
                    self.a.vput(op, to, f, b as u8, g);
                    self.putv(d, to);
                } else {
                    let to = self.dst(d, S0);
                    self.a.vlane(op, to, f, b as u8);
                    self.put(d, to);
                }
            }
            Shuffle { d, a } => {
                let to = self.dstv(d, X0);
                let (f, y) = (self.getv(a, X0), self.getv(x, X1));
                self.a.vshuffle(to, f, y, self.wide(v as usize));
                self.putv(d, to);
            }
            _ => unreachable!("{op:?}"),
        }
    }

    /// Reading and writing vectors in other ways than whole.
    fn vector_memory(&mut self, i: usize, op: u8, (d, a): (S, S), (from, lane): (S, u8), off: i32) {
        let x = self.address(i, a, off, crate::wasm::simd::size(op) as i32);
        let w = match crate::wasm::simd::size(op) {
            1 => Width::U8,
            2 => Width::U16,
            4 => Width::W32,
            _ => Width::W64,
        };
        match op {
            11 => {
                let f = self.getv(d, X0);
                return self.a.vstore_x(f, MEM, x, off);
            }
            88..=91 => {
                let f = self.getv(d, X0);
                let op = [22, 25, 27, 29][op as usize - 88];
                self.a.vlane(op, S1, f, lane);
                return self.a.store_x(w, S1, MEM, x, off);
            }
            _ => {}
        }
        let to = self.dstv(d, X0);
        match op {
            0 => self.a.vload_x(to, MEM, x, off),
            1..=6 => {
                self.a.fload_x(true, X0, MEM, x, off);
                let op = [135, 137, 167, 169, 199, 201][op as usize - 1];
                self.a.v1(op, to, X0);
            }
            7..=10 => {
                self.a.load_x(w, false, S1, MEM, x, off);
                self.a.vsplat(op + 8, to, S1);
            }
            84..=87 => {
                self.a.load_x(w, false, S1, MEM, x, off);
                let f = self.getv(from, X0);
                self.a
                    .vput([23, 26, 28, 30][op as usize - 84], to, f, lane, S1);
            }
            _ => self.a.fload_x(op == 93, to, MEM, x, off),
        }
        self.putv(d, to);
    }

    fn aid(&mut self, i: usize, op: Op, to: usize) -> Option<()> {
        self.aided = true;
        // Calls leave no vector where it is.
        let mut held = self.live[self.next(i)];
        if target(op).is_some() {
            held |= self.live[to];
        }
        for (k, r) in self.homed.iter().enumerate() {
            if !matches!(self.homes[*r as usize], Home::V(_)) {
                held &= !(1 << k);
            }
        }
        let (mut read, mut written) = (0, 0);
        uses(op, self.both(i), |r, u| match u {
            Get | GetF | GetV => read |= self.bit(r),
            Put | PutF | PutV => written |= self.bit(r),
        });
        held &= !written;
        read |= held;
        if let Op::StructNew { .. } | Op::Array { .. } = op {
            read = self.live[i];
        }
        self.spill(read & !self.synced);
        self.synced |= read;
        let l = self.leave(ONCE, i);
        self.a.imm(S0, (self.from + i) as u64);
        self.a.call(self.aids);
        self.a.cmp32_imm(S0, 1);
        self.a.jump_if(Cond::Eq, l);
        self.fetch(held);
        if let Op::BrCast { .. } | Op::BrCastFail { .. } = op {
            // The comparison is still there.
            self.go_if(i, to, Cond::Above);
        }
        self.fetch(written);
        self.synced |= written;
        Some(())
    }
}

/// An element of `1 << size` bytes.
fn part(size: u8) -> Width {
    [Width::U8, Width::U16, Width::W32, Width::W64][size as usize]
}

fn opposite(c: Cond) -> Cond {
    match c {
        Cond::Eq => Cond::Ne,
        Cond::Ne => Cond::Eq,
        Cond::Lt => Cond::Ge,
        Cond::Ge => Cond::Lt,
        Cond::Le => Cond::Gt,
        Cond::Gt => Cond::Le,
        Cond::Below => Cond::AboveEq,
        Cond::AboveEq => Cond::Below,
        Cond::Above => Cond::BelowEq,
        Cond::BelowEq => Cond::Above,
    }
}

fn bytes(w: Width) -> i32 {
    match w {
        Width::W64 => 8,
        Width::W32 => 4,
        Width::U16 | Width::S16 => 2,
        Width::U8 | Width::S8 => 1,
    }
}

const _: () = assert!(size_of::<Frame>() == 24 && size_of::<Element>() == 24);
