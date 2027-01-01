//! Memory: objects, their shapes, and the collector that takes back what
//! nothing can reach any more.
//!
//! Objects live in one list and are known by their number in it, so a
//! mistake in here can give a wrong answer but never touch memory that isn't
//! ours. Objects made alike share a *shape*, which says which property is in
//! which slot; that lets the interpreter remember where it found one.

use crate::bigint::BigInt;
use crate::code::Proto;
use crate::names as n;
use crate::string::{Atom, Atoms, JsStr, QuickMap, QuickSet};
use crate::slots::{Slots, INLINE};
use crate::value::*;
use std::collections::{BTreeMap, VecDeque};
use std::rc::Rc;

// Attributes of a property.
pub const W: u8 = 1;
pub const E: u8 = 2;
pub const C: u8 = 4;
/// It has a getter or setter.
pub const ACC: u8 = 8;
pub const WEC: u8 = W | E | C;
pub const WC: u8 = W | C;

/// What is special about an object.
pub const KIND_ARRAY: u8 = 1;
pub const KIND_FUNCTION: u8 = 8;
pub const KIND_BUFFER: u8 = 64;
pub const KIND_TYPED: u8 = 65;
pub const KIND_WASM: u8 = 100;

pub mod flag {
    pub const FIXED: u16 = 1; // nothing may be added
    pub const PROTO: u16 = 2; // used as a prototype
    pub const CALLABLE: u16 = 4;
    pub const CONSTRUCTOR: u16 = 8;
    pub const SPARSE: u16 = 16; // numbered properties are in a tree
    pub const LAZY: u16 = 32; // a function without its own properties yet
    pub const ARRAY: u16 = 64;
    pub const EXOTIC: u16 = 128; // property access isn't the usual one
    pub const DICT: u16 = 256; // no shared shape
    pub const FROZEN: u16 = 512; // its elements can't change
    pub const SEALED: u16 = 1024; // its elements can't be removed
    pub const LENGTH_FIXED: u16 = 2048;
    pub const CLASS: u16 = 4096; // a class: can't be called without `new`
    pub const MARK: u16 = 8192; // it was alive when memory was collected last
    pub const FREE: u16 = 16384;
    pub const NOTED: u16 = 32768; // changed since then
}

/// Shapes of objects that share theirs with no one.
pub const OWN_SHAPE: u32 = 1 << 31;
/// More properties than this go into a table of the object's own.
const MOST_SHARED: u32 = 128;
const NOBODY: u32 = u32::MAX;

struct Shape {
    proto: u32,
    parent: u32,
    key: Key,
    attrs: u8,
    count: u32,
    next: Vec<(Key, u8, u32)>,
    next_map: Option<Box<QuickMap<(Key, u8), u32>>>,
    table: Option<Box<QuickMap<Key, (u32, u8)>>>,
    keys: Option<Rc<Vec<(Key, u8)>>>,
    /// Whether all are properties like those that are written down, once
    /// somebody has asked.
    simple: Option<bool>,
}

/// All shapes by number. A number is never used again, since code remembers
/// it; what is left of a shape nobody has any more is this one place.
struct Shapes {
    all: Vec<Option<Box<Shape>>>,
    /// What the others look like.
    gone: Shape,
}

impl Shapes {
    fn new() -> Shapes {
        Shapes {
            all: Vec::with_capacity(1024),
            gone: Shape {
                proto: NOBODY,
                parent: u32::MAX,
                key: Key::Idx(0),
                attrs: 0,
                count: 0,
                next: Vec::new(),
                next_map: None,
                table: None,
                keys: None,
                simple: None,
            },
        }
    }

    fn len(&self) -> usize {
        self.all.len()
    }

    fn push(&mut self, s: Shape) {
        self.all.push(Some(Box::new(s)));
    }

    fn get(&self, i: usize) -> Option<&Shape> {
        self.all.get(i)?.as_deref()
    }

    /// Forget those whose prototype is `gone`.
    fn forget(&mut self, gone: impl Fn(u32) -> bool) {
        for s in &mut self.all {
            if s.as_ref().is_some_and(|s| gone(s.proto)) {
                *s = None;
            }
        }
    }
}

impl std::ops::Index<usize> for Shapes {
    type Output = Shape;
    #[inline]
    fn index(&self, i: usize) -> &Shape {
        self.all[i].as_deref().unwrap_or(&self.gone)
    }
}

impl std::ops::IndexMut<usize> for Shapes {
    #[inline]
    fn index_mut(&mut self, i: usize) -> &mut Shape {
        self.all[i].as_deref_mut().unwrap_or(&mut self.gone)
    }
}

/// Properties of an object with a shape of its own.
#[derive(Default, Debug)]
pub struct Dict {
    proto: u32,
    map: QuickMap<Key, u32>,
    /// By slot; `None` where one was removed.
    keys: Vec<Option<(Key, u8)>>,
}

#[derive(Default, Debug)]
pub struct Ext {
    dict: Option<Dict>,
    /// Numbered properties, if they are far apart or special.
    pub sparse: BTreeMap<u32, (Value, u8)>,
    /// An array's length, if its elements are in `sparse`.
    pub length: u32,
}

#[derive(Debug, Default)]
pub struct Obj {
    pub shape: u32,
    pub flags: u16,
    pub slots: Slots,
    /// Numbered properties from 0 on, with gaps as `Empty`.
    pub elems: Vec<Value>,
    pub kind: Kind,
    pub ext: Option<Box<Ext>>,
}

/// The first byte says which it is; machine code asks for the numbered ones.
#[derive(Debug, Default)]
#[repr(C, u8)]
pub enum Kind {
    #[default]
    Ordinary,
    Array = KIND_ARRAY,
    Arguments,
    /// `arguments` that change with the parameters.
    Mapped(Box<Mapped>),
    Function(Box<Closure>) = KIND_FUNCTION,
    Native(Box<Native>),
    Bound(Box<Bound>),
    Error,
    Bool(bool),
    Num(f64),
    Str(JsStr),
    Sym(SymId),
    Big(Rc<BigInt>),
    Date(f64),
    RegExp(Box<RegExp>),
    Map(Box<Table>),
    Set(Box<Table>),
    WeakMap(Box<QuickMap<WeakKey, Value>>),
    WeakSet(Box<QuickSet<WeakKey>>),
    WeakRef(Option<WeakKey>),
    Registry(Box<Registry>),
    ArrayIter(Box<ArrayIter>),
    TableIter(Box<TableIter>),
    StringIter(Box<(JsStr, usize)>),
    RegExpIter(Box<RegExpIter>),
    ForIn(Box<ForIn>),
    Promise(Box<Promise>),
    Generator(Box<Coroutine>),
    AsyncGenerator(Box<AsyncGenerator>),
    Proxy(Box<Proxy>),
    Buffer(Box<Buffer>) = KIND_BUFFER,
    Typed(Box<Typed>) = KIND_TYPED,
    View(Box<Typed>),
    /// A module seen as an object: its number, and its realm.
    Namespace(u32, u32),
    Helper(Box<Helper>),
    /// An iterator wrapped to have the usual methods.
    Wrapped(Box<(Value, Value)>),
    AsyncFromSync(Box<(Value, Value)>),
    /// Things to dispose of; the flag says `await`.
    Stack(Box<Disposables>),
    /// Something of `Intl` or `Temporal`: its class, and what the library
    /// keeps about it.
    Held(Box<(u32, Value)>),
    /// Something of the host's.
    Host(u32),
    Wasm(Box<crate::wasm::WasmObj>) = KIND_WASM,
}

#[derive(Debug)]
pub struct Mapped {
    pub env: EnvId,
    pub slots: Vec<Option<u32>>,
}

/// A function of the program, with the variables around it.
#[derive(Debug)]
pub struct Closure {
    pub proto: Rc<Proto>,
    pub env: EnvId,
    /// The object it was defined on, for `super`.
    pub home: Option<ObjId>,
    /// For classes: sets the fields of new objects.
    pub fields: Option<ObjId>,
    pub made: Made,
}

/// What is known about the objects `new` makes with a function.
#[derive(Clone, Copy, Debug)]
pub struct Made {
    /// The function's own shape, and where its `prototype` is.
    pub of: u32,
    pub slot: u32,
    pub proto: u32,
    /// The shape the objects begin with, and how many properties they get.
    pub shape: u32,
    pub room: u32,
    /// `instanceof` has nothing to ask but the prototype.
    pub direct: bool,
    /// Its objects are made by `super()`.
    pub derived: bool,
}

impl Made {
    /// The room of what was only seen by `instanceof`.
    pub const NOT_MADE: u32 = u32::MAX;
    pub const UNKNOWN: Made = Made {
        of: u32::MAX,
        slot: 0,
        proto: 0,
        shape: 0,
        room: 0,
        direct: false,
        derived: false,
    };
}

/// Where a built-in function's arguments are: on the stack.
#[derive(Clone, Copy, Debug)]
pub struct Args {
    /// The place of `this`; the function itself is before it.
    pub at: usize,
    pub n: usize,
    /// `new.target`, if it was called with `new`.
    pub target: Option<ObjId>,
}

pub type NativeFn = fn(&mut crate::vm::Vm, Args) -> crate::vm::Res<Value>;

#[derive(Debug)]
pub struct Native {
    pub f: NativeFn,
    pub name: Atom,
    pub length: u32,
    /// What the function was made with.
    pub data: Vec<Value>,
    /// The realm it is of: see [`crate::realm`].
    pub realm: u32,
}

#[derive(Debug)]
pub struct Bound {
    pub target: ObjId,
    pub this: Value,
    pub args: Vec<Value>,
}

#[derive(Debug)]
pub struct RegExp {
    pub source: JsStr,
    pub flags: JsStr,
    pub program: Rc<crate::regexp::Program>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum WeakKey {
    Obj(ObjId),
    Sym(SymId),
}

#[derive(Debug)]
pub struct Registry {
    pub callback: ObjId,
    /// What to watch, what to tell, and a token to stop.
    pub cells: Vec<(WeakKey, Value, Option<WeakKey>)>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Each {
    Keys,
    Values,
    Entries,
}

#[derive(Debug)]
pub struct ArrayIter {
    /// `Undefined` once it is done.
    pub target: Value,
    pub next: usize,
    pub each: Each,
}

#[derive(Debug)]
pub struct TableIter {
    pub table: Option<ObjId>,
    pub at: Cursor,
    pub each: Each,
    pub of_set: bool,
}

#[derive(Debug)]
pub struct RegExpIter {
    pub regexp: Value,
    pub text: JsStr,
    pub global: bool,
    pub full: bool,
    pub done: bool,
}

#[derive(Debug)]
pub struct ForIn {
    pub object: Option<ObjId>,
    pub keys: Vec<Key>,
    pub next: usize,
    /// Names seen on objects before this one in the chain.
    pub seen: QuickSet<Key>,
    /// Nothing can have changed: no need to ask again for each name.
    pub plain: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum State {
    Pending,
    Fulfilled,
    Rejected,
}

#[derive(Debug)]
pub struct Promise {
    pub state: State,
    pub value: Value,
    pub reactions: Vec<Reaction>,
    pub handled: bool,
}

/// What happens when a promise is settled.
#[derive(Debug, Clone)]
pub enum Reaction {
    /// `then`: handlers, and what to do with their results.
    Then {
        ok: Value,
        err: Value,
        next: Option<Capability>,
    },
    /// An async function goes on.
    Resume(ObjId),
}

#[derive(Debug, Clone)]
pub struct Capability {
    pub promise: Value,
    pub resolve: Value,
    pub reject: Value,
}

/// A function that has stopped in the middle.
#[derive(Debug, Default)]
pub struct Coroutine {
    pub frame: Option<Box<crate::vm::Frame>>,
    pub registers: Vec<Value>,
    pub running: bool,
    /// It hasn't run at all since `Start`.
    pub fresh: bool,
    /// For async functions: the promise of the result.
    pub promise: Option<ObjId>,
}

#[derive(Debug, Default)]
pub struct AsyncGenerator {
    pub co: Coroutine,
    /// Calls that wait for their turn: how (as in `yield*`), value, promise.
    pub queue: VecDeque<(u8, Value, Capability)>,
    pub done: bool,
    /// Stopped at an `await`.
    pub waiting: bool,
    /// Waiting for the value of a `return`.
    pub draining: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct Proxy {
    /// `None` once revoked.
    pub both: Option<(ObjId, ObjId)>,
}

#[derive(Debug, Default)]
pub struct Buffer {
    pub data: Vec<u8>,
    pub detached: bool,
    /// It is a WebAssembly memory's, which alone may detach it.
    pub memory: bool,
    pub max: Option<usize>,
    pub shared: bool,
    pub immutable: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Elem {
    I8,
    U8,
    U8C,
    I16,
    U16,
    I32,
    U32,
    F16,
    F32,
    F64,
    I64,
    U64,
}

impl Elem {
    pub const ALL: [Elem; 12] = [
        Elem::I8,
        Elem::U8,
        Elem::U8C,
        Elem::I16,
        Elem::U16,
        Elem::I32,
        Elem::U32,
        Elem::F16,
        Elem::F32,
        Elem::F64,
        Elem::I64,
        Elem::U64,
    ];
    pub fn size(self) -> usize {
        match self {
            Elem::I8 | Elem::U8 | Elem::U8C => 1,
            Elem::I16 | Elem::U16 | Elem::F16 => 2,
            Elem::I32 | Elem::U32 | Elem::F32 => 4,
            _ => 8,
        }
    }
    pub fn is_big(self) -> bool {
        matches!(self, Elem::I64 | Elem::U64)
    }
    pub fn name(self) -> Atom {
        [
            n::C_INT8_ARRAY,
            n::C_UINT8_ARRAY,
            n::C_UINT8_CLAMPED_ARRAY,
            n::C_INT16_ARRAY,
            n::C_UINT16_ARRAY,
            n::C_INT32_ARRAY,
            n::C_UINT32_ARRAY,
            n::C_FLOAT16_ARRAY,
            n::C_FLOAT32_ARRAY,
            n::C_FLOAT64_ARRAY,
            n::C_BIG_INT64_ARRAY,
            n::C_BIG_UINT64_ARRAY,
        ][self as usize]
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Typed {
    pub buffer: ObjId,
    pub elem: Elem,
    pub offset: usize,
    /// `None`: as long as the buffer, which can grow.
    pub length: Option<usize>,
}

/// `Iterator.prototype.map` and the like.
#[derive(Debug)]
pub struct Helper {
    pub what: u8,
    pub iter: Value,
    pub next: Value,
    pub f: Value,
    pub count: f64,
    /// For `flatMap`: what is being gone through.
    pub inner: Option<(Value, Value)>,
    pub more: Vec<Value>,
    pub done: bool,
    pub running: bool,
    pub started: bool,
}

#[derive(Debug, Default)]
pub struct Disposables {
    pub list: Vec<(Value, Value, u8)>,
    pub disposed: bool,
    pub is_async: bool,
}

/// A map or set that keeps the order things were put in.
#[derive(Debug, Default)]
pub struct Table {
    map: QuickMap<TableKey, usize>,
    items: Vec<Item>,
    /// The number the next item gets; they only go up.
    number: u64,
    /// How often gaps were closed: places from before are no good then.
    closed: u32,
}

#[derive(Debug)]
struct Item {
    number: u64,
    /// `None` once removed.
    pair: Option<(Value, Value)>,
}

/// How far someone has gone through a [`Table`].
#[derive(Debug, Clone, Copy, Default)]
pub struct Cursor {
    place: usize,
    number: u64,
    closed: u32,
}

#[derive(Debug, PartialEq, Eq, Hash, Clone)]
enum TableKey {
    Undefined,
    Null,
    Bool(bool),
    Num(u64),
    Str(JsStr),
    Sym(SymId),
    Big(String),
    Obj(ObjId),
}

fn table_key(v: &Value) -> TableKey {
    match v.get() {
        V::Null => TableKey::Null,
        V::Bool(b) => TableKey::Bool(b),
        V::Num(n) if n.is_nan() => TableKey::Num(f64::NAN.to_bits()),
        V::Num(n) => TableKey::Num((n + 0.0).to_bits()),
        V::Str(s) => TableKey::Str(s.clone()),
        V::Sym(s) => TableKey::Sym(s),
        V::Big(b) => TableKey::Big(b.to_radix(16)),
        V::Obj(o) => TableKey::Obj(o),
        _ => TableKey::Undefined,
    }
}

impl Table {
    pub fn len(&self) -> usize {
        self.map.len()
    }
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
    pub fn get(&self, k: &Value) -> Option<&Value> {
        let i = *self.map.get(&table_key(k))?;
        self.items[i].pair.as_ref().map(|x| &x.1)
    }
    pub fn has(&self, k: &Value) -> bool {
        self.map.contains_key(&table_key(k))
    }
    pub fn set(&mut self, k: Value, v: Value) {
        let key = table_key(&k);
        if let Some(i) = self.map.get(&key) {
            if let Some(x) = &mut self.items[*i].pair {
                x.1 = v;
            }
            return;
        }
        let k = match k.get() {
            V::Num(n) => Value::Num(n + 0.0),
            _ => k,
        };
        self.map.insert(key, self.items.len());
        self.items.push(Item {
            number: self.number,
            pair: Some((k, v)),
        });
        self.number += 1;
    }
    pub fn remove(&mut self, k: &Value) -> bool {
        let Some(i) = self.map.remove(&table_key(k)) else {
            return false;
        };
        self.items[i].pair = None;
        let gaps = self.items.len() - self.map.len();
        if gaps > 32 && gaps > self.map.len() {
            self.items.retain(|i| i.pair.is_some());
            for (i, x) in self.items.iter().enumerate() {
                if let Some((k, _)) = &x.pair {
                    self.map.insert(table_key(k), i);
                }
            }
            self.closed += 1;
        }
        true
    }
    pub fn clear(&mut self) {
        self.map.clear();
        self.items.clear();
        self.closed += 1;
    }
    pub fn pairs(&self) -> impl Iterator<Item = &(Value, Value)> {
        self.items.iter().filter_map(|i| i.pair.as_ref())
    }
    /// The next item, also of ones added on the way.
    pub fn step(&self, c: &mut Cursor) -> Option<(Value, Value)> {
        if c.closed != self.closed {
            c.place = self.items.partition_point(|i| i.number < c.number);
            c.closed = self.closed;
        }
        while let Some(i) = self.items.get(c.place) {
            c.place += 1;
            c.number = i.number + 1;
            if let Some(p) = &i.pair {
                return Some(p.clone());
            }
        }
        None
    }
}

/// A scope that was alive when memory was collected last, and one of those
/// that was changed since.
pub const OLD: u8 = 1;
const NOTED: u8 = 2;

/// Variables that inner functions use.
#[derive(Debug, Default)]
pub struct Env {
    pub parent: u32,
    pub vals: Vec<Value>,
    /// 0 for a new one, `OLD`, or `NOTED`.
    pub(crate) mark: u8,
    pub(crate) free: bool,
}

/// Where a property was found that was asked for by name: machine code and
/// the interpreter look here when an instruction has met too many shapes to
/// remember them itself.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct Memo {
    pub shape: u32,
    pub key: u32,
    /// Any change to a prototype makes it old, unless `holder` is `OWN`.
    pub epoch: u32,
    /// The object that has it, `OWN`, or `NOWHERE`.
    pub holder: u32,
    pub slot: u32,
    _room: [u32; 3],
}
/// How many of them there are, as a power of two.
pub const MEMO_BITS: u32 = 11;
const NO_MEMO: Memo = Memo {
    shape: u32::MAX,
    key: 0,
    epoch: 0,
    holder: 0,
    slot: 0,
    _room: [0; 3],
};
/// No object in the chain of prototypes has it.
pub const NOWHERE: u32 = u32::MAX - 8;

/// Where in the list a shape and a name belong.
/// In a memo's key: it is a private name's number, not that of a name.
pub const PRIVATE: u32 = 1 << 31;
pub fn memo_place(shape: u32, key: u32) -> usize {
    ((shape ^ key.wrapping_mul(MEMO_KEY)).wrapping_mul(MEMO_SHAPE) >> (32 - MEMO_BITS)) as usize
}
pub const MEMO_KEY: u32 = 0x9E37_79B1;
pub const MEMO_SHAPE: u32 = 0x85EB_CA77;

/// The objects built-in prototypes are, by number.
#[derive(Debug, Clone, Copy)]
pub struct Protos(pub [ObjId; PROTOS]);

macro_rules! protos {
    ($($id:ident)*) => {
        /// Prototypes of built-in kinds of objects.
        #[allow(clippy::upper_case_acronyms)]
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        pub enum P { $($id),* }
        pub const PROTOS: usize = [$(P::$id),*].len();
    };
}
protos! {
    Object Function Array String Number Boolean Symbol BigInt Date RegExp
    Error EvalError RangeError ReferenceError SyntaxError TypeError URIError AggregateError
    SuppressedError
    Iterator ArrayIterator StringIterator MapIterator SetIterator RegExpStringIterator
    AsyncIterator AsyncFromSyncIterator IteratorHelper WrapForValidIterator
    GeneratorFunction Generator AsyncFunction AsyncGeneratorFunction AsyncGenerator
    Promise Map Set WeakMap WeakSet WeakRef FinalizationRegistry
    ArrayBuffer SharedArrayBuffer DataView TypedArray
    Int8 Uint8 Uint8Clamped Int16 Uint16 Int32 Uint32 Float16 Float32 Float64 BigInt64 BigUint64
    DisposableStack AsyncDisposableStack
    WasmModule WasmInstance WasmMemory WasmTable WasmGlobal WasmTag WasmException
    CompileError LinkError RuntimeError
}

/// What of the heap each realm has of its own.
pub struct HeapWorld {
    pub protos: Protos,
    plain_shape: u32,
    array_shape: u32,
    function_shape: u32,
}

impl Default for HeapWorld {
    fn default() -> Self {
        HeapWorld {
            protos: Protos([ObjId(0); PROTOS]),
            plain_shape: u32::MAX,
            array_shape: u32::MAX,
            function_shape: u32::MAX,
        }
    }
}

pub struct Heap {
    pub objs: Vec<Obj>,
    /// Objects nobody uses: without anything but room, of no shape and with
    /// the flag `FREE` alone. Machine code takes them from here itself.
    pub free: Free,
    /// The same for those that have room for elements, for arrays.
    pub free_arrays: Free,
    pub envs: Vec<Env>,
    /// Scopes nobody uses, empty but for some room; machine code takes them
    /// from here.
    pub(crate) env_free: Free,
    shapes: Shapes,
    /// The prototype of each shape, for machine code.
    pub(crate) shape_protos: Vec<u32>,
    pub(crate) memos: Vec<Memo>,
    /// The same for writing one: `OWN` with its slot, or `ADD` with the shape
    /// the object gets.
    pub(crate) set_memos: Vec<Memo>,
    roots: QuickMap<(u32, bool), u32>,
    own_shapes: u32,
    pub atoms: Atoms,
    /// Descriptions of symbols; the flag says `#private`.
    pub symbols: Vec<(Option<JsStr>, bool)>,
    /// Changes when an object used as a prototype does.
    pub epoch: u32,
    pub protos: Protos,
    /// Roughly how much memory objects use, and when to collect next.
    pub bytes: usize,
    pub collect_at: usize,
    /// How much there was after the last collection, and with how much
    /// everything is looked through again rather than only what is new.
    old_bytes: usize,
    whole_at: usize,
    /// Old objects and scopes that were changed: they may know new ones.
    noted: Vec<ObjId>,
    noted_envs: Vec<EnvId>,
    /// Objects of WebAssembly, which can change without anybody noting it.
    loose: Vec<ObjId>,
    /// Only new objects are looked for.
    young_only: bool,
    turns: u32,
    every: Option<usize>,
    pub(crate) plain_shape: u32,
    pub(crate) array_shape: u32,
    /// That of functions nobody has looked at yet.
    function_shape: u32,
    /// Realms with functions that were alive at the last collection.
    pub realms: Vec<bool>,
    /// The prototypes of each realm.
    pub all_protos: Vec<Protos>,
}

/// Numbers of places nobody uses. They are taken from the end; those taken
/// since memory was collected last stay behind it, so that it is known which
/// objects are new.
#[derive(Default)]
pub struct Free {
    pub(crate) all: Vec<u32>,
    pub(crate) left: usize,
    /// New ones that came some other way.
    more: Vec<u32>,
}

impl Free {
    #[inline(always)]
    fn take(&mut self) -> Option<u32> {
        self.left = self.left.checked_sub(1)?;
        Some(self.all[self.left])
    }
    /// All were taken: here are some more, the first of which is taken too.
    fn add(&mut self, from: u32, to: u32) {
        self.more.append(&mut self.all);
        self.more.push(from);
        self.all.extend((from + 1..to).rev());
        self.left = self.all.len();
    }
    /// Those taken so far. After this there are none.
    fn taken(&mut self) -> Vec<u32> {
        let mut v = std::mem::take(&mut self.more);
        v.extend(self.all.drain(self.left..));
        v
    }
    fn put(&mut self, i: u32) {
        self.all.push(i);
        self.left += 1;
    }
    fn clear(&mut self) {
        self.all.clear();
        self.more.clear();
        self.left = 0;
    }
}

impl Default for Heap {
    fn default() -> Self {
        Self::new()
    }
}

/// The size of a value, for how much memory is used.
pub const VALUE_BYTES: usize = std::mem::size_of::<Value>();
/// How many values' room a freed object keeps.
const KEPT_ROOM: usize = 8;
/// So many places for objects are never too many.
const MANY_FREE: usize = 1 << 16;
/// So many objects are made ready at once.
const BATCH: usize = 32;
/// What an object weighs without its properties.
pub const OBJ_WEIGHT: usize = std::mem::size_of::<Obj>() + 32;
/// How much is allocated between two collections. Little enough to stay in the
/// memory that is near the processor.
const YOUNG: usize = 2 << 20;
/// With less than this, not everything is looked through.
const FIRST_WHOLE: usize = 32 << 20;

impl Heap {
    pub fn swap_world(&mut self, w: &mut HeapWorld) {
        std::mem::swap(&mut self.protos, &mut w.protos);
        std::mem::swap(&mut self.plain_shape, &mut w.plain_shape);
        std::mem::swap(&mut self.array_shape, &mut w.array_shape);
        std::mem::swap(&mut self.function_shape, &mut w.function_shape);
    }

    pub fn new() -> Heap {
        Heap::with_atoms(Atoms::new())
    }

    /// One that knows these names already.
    pub fn with_atoms(atoms: Atoms) -> Heap {
        let symbols = sym::NAMES
            .iter()
            .map(|s| (Some(JsStr::from(format!("Symbol.{s}"))), false))
            .collect();
        Heap {
            objs: Vec::with_capacity(4096),
            free: Free::default(),
            free_arrays: Free::default(),
            envs: Vec::with_capacity(256),
            env_free: Free::default(),
            shapes: Shapes::new(),
            shape_protos: Vec::with_capacity(1024),
            memos: vec![NO_MEMO; 1 << MEMO_BITS],
            set_memos: vec![NO_MEMO; 1 << MEMO_BITS],
            roots: Default::default(),
            own_shapes: OWN_SHAPE,
            atoms,
            symbols,
            epoch: 1,
            protos: Protos([ObjId(0); PROTOS]),
            bytes: 0,
            collect_at: if cfg!(feature = "eager") { 0 } else { YOUNG },
            old_bytes: 0,
            whole_at: FIRST_WHOLE,
            noted: Vec::new(),
            noted_envs: Vec::new(),
            loose: Vec::new(),
            young_only: false,
            turns: 0,
            every: if cfg!(feature = "eager") {
                Some(20_000)
            } else {
                None
            },
            plain_shape: u32::MAX,
            array_shape: u32::MAX,
            function_shape: u32::MAX,
            realms: Vec::new(),
            all_protos: Vec::new(),
        }
    }

    #[inline(always)]
    pub fn obj(&self, id: ObjId) -> &Obj {
        debug_assert!(self.objs[id.0 as usize].flags & flag::FREE == 0);
        &self.objs[id.0 as usize]
    }
    #[inline(always)]
    pub fn obj_mut(&mut self, id: ObjId) -> &mut Obj {
        let o = &mut self.objs[id.0 as usize];
        debug_assert!(o.flags & flag::FREE == 0);
        if o.flags & (flag::MARK | flag::NOTED) == flag::MARK {
            o.flags |= flag::NOTED;
            self.noted.push(id);
        }
        o
    }
    /// A scope that will be changed.
    #[inline(always)]
    pub fn env_mut(&mut self, id: EnvId) -> &mut Env {
        let e = &mut self.envs[id.0 as usize];
        if e.mark == OLD {
            e.mark = NOTED;
            self.noted_envs.push(id);
        }
        e
    }
    /// Machine code is about to change this one, which is old.
    #[cfg(feature = "jit")]
    pub(crate) fn note(&mut self, id: ObjId) {
        self.obj_mut(id);
    }
    /// Collect after every `bytes` new ones: slow, but it soon finds what was
    /// freed too early.
    pub fn collect_every(&mut self, bytes: usize) {
        self.every = Some(bytes);
        self.collect_at = self.bytes + bytes;
    }
    pub fn proto(&self, p: P) -> ObjId {
        self.protos.0[p as usize]
    }
    /// That of another realm.
    pub fn proto_in(&self, realm: u32, p: P) -> ObjId {
        let all = self.all_protos.get(realm as usize);
        all.map_or(self.proto(p), |x| x.0[p as usize])
    }
    /// The prototypes there are now are those of this realm.
    pub fn note_protos(&mut self, realm: u32) {
        let n = self.all_protos.len().max(realm as usize + 1);
        let new = self.protos;
        self.all_protos.resize(n, new);
        self.all_protos[realm as usize] = new;
    }
    pub fn has_flag(&self, id: ObjId, f: u16) -> bool {
        self.obj(id).flags & f != 0
    }

    // ---- shapes ----

    /// The shape of an object without properties.
    fn root(&mut self, proto: u32, lazy: bool) -> u32 {
        if let Some(s) = self.roots.get(&(proto, lazy)) {
            return *s;
        }
        let s = self.shapes.len() as u32;
        self.shape_protos.push(proto);
        self.shapes.push(Shape {
            proto,
            parent: NOBODY,
            key: Key::Idx(0),
            attrs: 0,
            count: 0,
            next: Vec::new(),
            next_map: None,
            table: None,
            keys: None,
            simple: None,
        });
        self.roots.insert((proto, lazy), s);
        s
    }

    fn note_proto(&mut self, proto: Option<ObjId>) -> u32 {
        match proto {
            None => NOBODY,
            Some(p) => {
                // Nothing can have been remembered by way of it so far, and
                // whoever adds a property looks at this flag.
                self.obj_mut(p).flags |= flag::PROTO;
                p.0
            }
        }
    }

    /// The shape of `{}`.
    #[inline]
    pub fn plain_shape(&mut self) -> u32 {
        if self.plain_shape == u32::MAX {
            let p = self.proto(P::Object);
            self.plain_shape = self.root_shape(Some(p));
        }
        self.plain_shape
    }

    pub fn root_shape(&mut self, proto: Option<ObjId>) -> u32 {
        let p = self.note_proto(proto);
        self.root(p, false)
    }

    /// The shape with one property more.
    fn with_property(&mut self, from: u32, key: Key, attrs: u8) -> u32 {
        let s = &self.shapes[from as usize];
        if let Some(m) = &s.next_map {
            if let Some(t) = m.get(&(key, attrs)) {
                return *t;
            }
        } else if let Some(t) = s.next.iter().find(|t| t.0 == key && t.1 == attrs) {
            return t.2;
        }
        let id = self.shapes.len() as u32;
        let s = &mut self.shapes[from as usize];
        // The table moves on to the newest shape, which needs it next.
        let mut table = s.table.take();
        if let Some(t) = &mut table {
            t.insert(key, (s.count, attrs));
        }
        if let Some(m) = &mut s.next_map {
            m.insert((key, attrs), id);
        } else if s.next.len() < 8 {
            s.next.push((key, attrs, id));
        } else {
            let mut m: QuickMap<(Key, u8), u32> =
                s.next.drain(..).map(|t| ((t.0, t.1), t.2)).collect();
            m.insert((key, attrs), id);
            s.next_map = Some(Box::new(m));
        }
        let (proto, count) = (s.proto, s.count + 1);
        self.shape_protos.push(proto);
        self.shapes.push(Shape {
            proto,
            parent: from,
            key,
            attrs,
            count,
            next: Vec::new(),
            next_map: None,
            table,
            keys: None,
            simple: None,
        });
        id
    }

    /// The shape and room for what `new` makes with `f`, if it did before.
    #[inline]
    pub fn made(&self, f: ObjId) -> Option<Made> {
        let x = self.objs.get(f.0 as usize)?;
        let Kind::Function(c) = &x.kind else {
            return None;
        };
        let m = c.made;
        let known = m.of == x.shape
            && m.room != Made::NOT_MADE
            && matches!((x.slots.get(m.slot as usize)).map(|v| v.get()), Some(V::Obj(p)) if p.0 == m.proto);
        known.then_some(m)
    }

    /// How many properties objects of a shape have.
    pub fn properties(&self, shape: u32) -> u32 {
        self.shapes[shape as usize].count
    }

    /// The prototype of a shape that objects share.
    pub fn proto_of_shape(&self, shape: u32) -> Option<ObjId> {
        let p = self.shapes.get(shape as usize)?.proto;
        (p != NOBODY).then_some(ObjId(p))
    }

    /// `{...o}` for the usual objects: with the same prototype and only
    /// properties like those that are written down. `false`, with nothing
    /// done, for others.
    pub fn copy_whole(&mut self, to: ObjId, o: ObjId) -> bool {
        const ODD: u16 = flag::EXOTIC | flag::DICT | flag::LAZY | flag::SPARSE | flag::PROTO;
        let (a, b) = (self.obj(to), self.obj(o));
        if a.shape != self.plain_shape || (a.flags | b.flags) & (ODD | flag::FIXED) != 0 {
            return false;
        }
        if !b.elems.is_empty() || !a.elems.is_empty() || to == o {
            return false;
        }
        let shape = b.shape;
        let s = &self.shapes[shape as usize];
        if s.proto != self.shapes[self.plain_shape as usize].proto {
            return false;
        }
        let simple = match s.simple {
            Some(yes) => yes,
            None => {
                let all = self.shape_keys(shape);
                let yes = all.iter().all(|(k, a)| *a == WEC && !self.is_private(*k));
                self.shapes[shape as usize].simple = Some(yes);
                yes
            }
        };
        if !simple {
            return false;
        }
        let mut slots = std::mem::take(&mut self.obj_mut(to).slots);
        let from = &self.objs[o.0 as usize].slots;
        let before = slots.capacity();
        // Usually some more follow.
        slots.reserve(from.len() + from.len().min(2));
        slots.extend_from_slice(from);
        self.bytes += (slots.capacity() - before) * VALUE_BYTES;
        let x = &mut self.objs[to.0 as usize];
        x.slots = slots;
        x.shape = shape;
        true
    }

    /// Whether shape `b` is `a` with one property more.
    pub fn follows(&self, a: u32, b: u32) -> bool {
        b < OWN_SHAPE && self.shapes[b as usize].parent == a
    }

    fn shape_find(&mut self, shape: u32, key: Key) -> Option<(u32, u8)> {
        let s = &self.shapes[shape as usize];
        if let Some(t) = &s.table {
            return t.get(&key).copied();
        }
        if s.count <= 8 {
            let mut s = s;
            while s.count > 0 {
                if s.key == key {
                    return Some((s.count - 1, s.attrs));
                }
                s = &self.shapes[s.parent as usize];
            }
            return None;
        }
        let mut t: QuickMap<Key, (u32, u8)> = Default::default();
        let mut at = shape;
        while self.shapes[at as usize].count > 0 {
            let s = &self.shapes[at as usize];
            t.insert(s.key, (s.count - 1, s.attrs));
            at = s.parent;
        }
        let found = t.get(&key).copied();
        self.shapes[shape as usize].table = Some(Box::new(t));
        found
    }

    fn shape_keys(&mut self, shape: u32) -> Rc<Vec<(Key, u8)>> {
        if let Some(k) = &self.shapes[shape as usize].keys {
            return k.clone();
        }
        let mut v = Vec::new();
        let mut at = shape;
        while self.shapes[at as usize].count > 0 {
            let s = &self.shapes[at as usize];
            v.push((s.key, s.attrs));
            at = s.parent;
        }
        v.reverse();
        let v = Rc::new(v);
        self.shapes[shape as usize].keys = Some(v.clone());
        v
    }

    fn own_shape(&mut self) -> u32 {
        self.own_shapes += 1;
        self.own_shapes
    }

    /// Give an object a shape and table of its own.
    fn make_dict(&mut self, id: ObjId) {
        if self.has_flag(id, flag::DICT) {
            return;
        }
        let shape = self.obj(id).shape;
        let keys = self.shape_keys(shape);
        let d = Dict {
            proto: self.shapes[shape as usize].proto,
            map: keys
                .iter()
                .enumerate()
                .map(|(i, k)| (k.0, i as u32))
                .collect(),
            keys: keys.iter().map(|k| Some(*k)).collect(),
        };
        let own = self.own_shape();
        let o = self.obj_mut(id);
        o.ext.get_or_insert_default().dict = Some(d);
        o.flags |= flag::DICT;
        o.shape = own;
        self.changed(id);
    }

    fn dict(&mut self, id: ObjId) -> &mut Dict {
        let e = self.obj_mut(id).ext.as_mut().expect("a table");
        e.dict.as_mut().expect("a table")
    }

    /// What was remembered about objects behind this one is out of date.
    #[inline]
    pub(crate) fn changed(&mut self, id: ObjId) {
        if self.obj(id).flags & flag::PROTO != 0 {
            self.epoch += 1;
        }
    }

    // ---- making objects ----

    pub fn alloc(&mut self, proto: Option<ObjId>, kind: Kind) -> ObjId {
        let shape = self.root_shape(proto);
        self.alloc_with(shape, 0, kind)
    }

    #[inline]
    pub fn alloc_with(&mut self, shape: u32, flags: u16, kind: Kind) -> ObjId {
        self.alloc_room(shape, flags, kind, 0)
    }

    /// An object with room for so many properties.
    #[inline]
    #[inline]
    pub fn alloc_room(&mut self, shape: u32, flags: u16, kind: Kind, room: usize) -> ObjId {
        self.bytes += OBJ_WEIGHT + room.saturating_sub(INLINE) * VALUE_BYTES;
        let i = match self.free.take() {
            Some(i) => i,
            None => self.more_objects(room, 0),
        };
        let o = &mut self.objs[i as usize];
        o.shape = shape;
        o.flags = flags;
        if !matches!(kind, Kind::Ordinary) {
            if matches!(&kind, Kind::Wasm(w) if w.is_loose()) {
                self.loose.push(ObjId(i));
            }
            o.kind = kind;
        }
        if o.slots.capacity() < room {
            o.slots.reserve_exact(room);
        }
        ObjId(i)
    }

    /// Make some free objects, with room, and take one of them.
    #[cold]
    #[inline(never)]
    fn more_objects(&mut self, room: usize, elems: usize) -> u32 {
        if let Some(i) = self.free.take() {
            return i;
        }
        if let Some(i) = self.free_arrays.take() {
            self.objs[i as usize].elems = Vec::new();
            return i;
        }
        let n = self.objs.len() as u32;
        let list = match elems {
            0 => &mut self.free,
            _ => &mut self.free_arrays,
        };
        list.add(n, n + BATCH as u32);
        let (room, elems) = (room.min(KEPT_ROOM), elems.min(KEPT_ROOM));
        self.objs.extend((0..BATCH).map(|_| Obj {
            shape: 0,
            flags: flag::FREE,
            slots: Slots::with_capacity(room),
            elems: Vec::with_capacity(elems),
            kind: Kind::Ordinary,
            ext: None,
        }));
        n
    }

    /// How many objects there are.
    pub fn live(&self) -> usize {
        self.objs.len() - self.free.left - self.free_arrays.left
    }

    /// The shape of `[]`.
    pub fn array_shape(&mut self) -> u32 {
        if self.array_shape == u32::MAX {
            let p = self.proto(P::Array);
            self.array_shape = self.root_shape(Some(p));
        }
        self.array_shape
    }

    pub fn alloc_array(&mut self, elems: Vec<Value>) -> ObjId {
        let shape = self.array_shape();
        self.bytes += elems.capacity() * VALUE_BYTES;
        let id = self.alloc_with(shape, flag::ARRAY, Kind::Array);
        self.obj_mut(id).elems = elems;
        id
    }

    /// An array without elements, but with room for some.
    pub fn alloc_empty_array(&mut self, room: usize) -> ObjId {
        let shape = self.array_shape();
        self.bytes += OBJ_WEIGHT + room * VALUE_BYTES;
        let i = match self.free_arrays.take() {
            Some(i) => i,
            None => self.more_objects(0, room),
        };
        let o = &mut self.objs[i as usize];
        o.shape = shape;
        o.flags = flag::ARRAY;
        o.kind = Kind::Array;
        if o.elems.capacity() < room {
            o.elems.reserve_exact(room);
        }
        ObjId(i)
    }

    pub fn alloc_function(&mut self, proto: ObjId, flags: u16, kind: Kind) -> ObjId {
        let usual = proto == self.proto(P::Function);
        let shape = match self.function_shape {
            s if usual && s != u32::MAX => s,
            _ => {
                let p = self.note_proto(Some(proto));
                self.root(p, true)
            }
        };
        if usual {
            self.function_shape = shape;
        }
        self.bytes += 64;
        self.alloc_with(shape, flags | flag::CALLABLE | flag::LAZY, kind)
    }

    /// A scope with `vars` undefined variables, and then ones that may not be
    /// used yet.
    pub fn alloc_scope(&mut self, parent: EnvId, vars: usize, total: usize) -> EnvId {
        self.bytes += std::mem::size_of::<Env>() + total * VALUE_BYTES;
        let i = self.free_scope(total);
        let e = &mut self.envs[i as usize];
        e.parent = parent.0;
        e.free = false;
        e.vals.reserve_exact(total);
        e.vals.resize(vars, Value::Undefined);
        e.vals.resize(total, Value::Empty);
        EnvId(i)
    }

    fn free_scope(&mut self, room: usize) -> u32 {
        if let Some(i) = self.env_free.take() {
            return i;
        }
        let n = self.envs.len() as u32;
        self.env_free.add(n, n + BATCH as u32);
        self.envs.extend((0..BATCH).map(|_| Env {
            parent: NO_ENV.0,
            vals: Vec::with_capacity(room.min(KEPT_ROOM)),
            mark: 0,
            free: true,
        }));
        n
    }

    /// Another scope like this one, for the next round of a loop.
    pub fn copy_scope(&mut self, env: EnvId) -> EnvId {
        let n = self.envs[env.0 as usize].vals.len();
        self.bytes += std::mem::size_of::<Env>() + n * VALUE_BYTES;
        let i = self.free_scope(n);
        let mut e = std::mem::take(&mut self.envs[i as usize]);
        let old = &self.envs[env.0 as usize];
        e.parent = old.parent;
        e.free = false;
        e.vals.reserve_exact(n);
        e.vals.extend_from_slice(&old.vals);
        self.envs[i as usize] = e;
        EnvId(i)
    }

    pub fn alloc_env(&mut self, parent: EnvId, vals: Vec<Value>) -> EnvId {
        self.bytes += std::mem::size_of::<Env>() + vals.capacity() * VALUE_BYTES;
        let i = self.free_scope(0);
        self.envs[i as usize] = Env {
            parent: parent.0,
            vals,
            mark: 0,
            free: false,
        };
        EnvId(i)
    }

    pub fn new_symbol(&mut self, description: Option<JsStr>, private: bool) -> SymId {
        self.symbols.push((description, private));
        self.bytes += 32;
        SymId(self.symbols.len() as u32 - 1)
    }

    pub fn is_private(&self, k: Key) -> bool {
        matches!(k, Key::Sym(s) if self.symbols[s.0 as usize].1)
    }

    // ---- a function's own properties, made when somebody looks ----

    fn is_lazy_key(k: Key) -> bool {
        matches!(k, Key::Str(n::LENGTH | n::NAME | n::PROTOTYPE))
    }

    pub fn wake(&mut self, id: ObjId) {
        let o = self.obj_mut(id);
        if o.flags & flag::LAZY == 0 {
            return;
        }
        o.flags &= !flag::LAZY;
        let mut realm = 0;
        let (length, name, proto) = match &o.kind {
            Kind::Function(c) => {
                let p = &c.proto;
                realm = p.realm.get();
                let proto = match p.kind {
                    _ if p.is_gen && p.is_async => Some(P::AsyncGenerator),
                    _ if p.is_gen => Some(P::Generator),
                    crate::ast::FnKind::Normal if !p.is_async => Some(P::Object),
                    _ => None,
                };
                (p.length, p.name, proto.map(|k| (k, p.is_gen)))
            }
            Kind::Native(f) => (f.length, f.name, None),
            _ => (0, n::EMPTY, None),
        };
        let old = o.shape;
        let parent = self.shapes[old as usize].proto;
        let shape = self.root(parent, false);
        self.obj_mut(id).shape = shape;
        let name = Value::Str(self.atoms.str(name).clone());
        self.add(id, Key::Str(n::LENGTH), Value::Num(length as f64), C);
        self.add(id, Key::Str(n::NAME), name, C);
        if let Some((k, is_gen)) = proto {
            let p = self.alloc(Some(self.proto_in(realm, k)), Kind::Ordinary);
            if !is_gen {
                self.add(p, Key::Str(n::CONSTRUCTOR), Value::Obj(id), WC);
            }
            self.add(id, Key::Str(n::PROTOTYPE), Value::Obj(p), W);
        }
    }

    // ---- named properties ----

    /// The slot and attributes of a property with a name (not a number).
    pub fn find(&mut self, id: ObjId, key: Key) -> Option<(u32, u8)> {
        let o = self.obj(id);
        if o.flags & (flag::LAZY | flag::DICT) == 0 {
            let s = o.shape;
            return self.shape_find(s, key);
        }
        if o.flags & flag::LAZY != 0 {
            if !Self::is_lazy_key(key) {
                return None;
            }
            self.wake(id);
            return self.find(id, key);
        }
        let d = o.ext.as_ref()?.dict.as_ref()?;
        let i = *d.map.get(&key)?;
        Some((i, d.keys[i as usize]?.1))
    }

    /// Where a property is that is asked for by name, among an object's own
    /// or inherited: its holder (or `OWN`, `NOWHERE`) and its slot. `None` if
    /// some object on the way isn't as simple as that.
    pub fn place_of(&mut self, start: ObjId, name: Atom) -> Option<(u32, u32)> {
        const ODD: u16 = flag::EXOTIC | flag::LAZY;
        let x = self.obj(start);
        let shape = x.shape;
        if x.flags & flag::EXOTIC != 0 && !matches!(x.kind, Kind::Str(_)) || name == n::LENGTH {
            return None;
        }
        let i = memo_place(shape, name.0);
        let m = self.memos[i];
        if m.shape == shape
            && m.key == name.0
            && (m.holder == crate::code::OWN || m.epoch == self.epoch)
        {
            return Some((m.holder, m.slot));
        }
        let k = Key::Str(name);
        // A function's own properties are made when somebody asks for them.
        if x.flags & flag::LAZY != 0 && Self::is_lazy_key(k) {
            return None;
        }
        let dict = x.flags & flag::DICT != 0;
        let mut at = start;
        let (holder, slot) = loop {
            if let Some((slot, _)) = self.find(at, k) {
                let own = at == start;
                break (if own { crate::code::OWN } else { at.0 }, slot);
            }
            let Some(p) = self.proto_of(at) else {
                break (NOWHERE, 0);
            };
            let x = self.obj(p);
            if x.flags & ODD != 0 && !matches!(x.kind, Kind::Str(_)) {
                return None;
            }
            at = p;
        };
        // What an object with a shape of its own hasn't got, it may get
        // without another shape.
        if !dict || holder == crate::code::OWN {
            self.memos[i] = Memo {
                shape,
                key: name.0,
                epoch: self.epoch,
                holder,
                slot,
                ..NO_MEMO
            };
        }
        Some((holder, slot))
    }
    /// Where an object's own private name is. It is remembered like other
    /// names.
    pub fn private_place(&mut self, id: ObjId, s: SymId) -> Option<u32> {
        let (shape, key) = (self.obj(id).shape, s.0 | PRIVATE);
        let i = memo_place(shape, key);
        let m = self.memos[i];
        if m.shape == shape && m.key == key {
            return Some(m.slot);
        }
        let (slot, _) = self.find(id, Key::Sym(s))?;
        self.memos[i] = Memo {
            shape,
            key,
            holder: crate::code::OWN,
            slot,
            ..NO_MEMO
        };
        Some(slot)
    }
    /// Remember that a private name of an object of this shape can be
    /// written, or that adding it leads to the shape `slot`.
    fn remember_private(&mut self, shape: u32, s: SymId, holder: u32, slot: u32) {
        let key = s.0 | PRIVATE;
        self.set_memos[memo_place(shape, key)] = Memo {
            shape,
            key,
            holder,
            slot,
            ..NO_MEMO
        };
    }
    /// Write one that is there and is a field. Gives the value back if not.
    pub fn set_private(&mut self, id: ObjId, s: SymId, v: Value) -> Result<(), Value> {
        let shape = self.obj(id).shape;
        let m = self.set_memos[memo_place(shape, s.0 | PRIVATE)];
        let known = m.shape == shape && m.key == s.0 | PRIVATE && m.holder == crate::code::OWN;
        let slot = if known {
            m.slot
        } else {
            match self.find(id, Key::Sym(s)) {
                Some((slot, attrs)) if attrs & (W | ACC) == W => {
                    self.remember_private(shape, s, crate::code::OWN, slot);
                    slot
                }
                _ => return Err(v),
            }
        };
        self.obj_mut(id).slots[slot as usize] = v;
        Ok(())
    }
    /// Add one that isn't there yet.
    pub fn add_private(&mut self, id: ObjId, s: SymId, v: Value, attrs: u8) {
        let old = self.obj(id).shape;
        self.add(id, Key::Sym(s), v, attrs);
        let new = self.obj(id).shape;
        if old < OWN_SHAPE && new < OWN_SHAPE {
            self.remember_private(old, s, crate::code::ADD, new);
        }
    }

    /// Remember what writing a property did to an object of this shape.
    pub fn remember_set(&mut self, name: Atom, c: crate::code::Cache) {
        if c.shape < OWN_SHAPE {
            self.set_memos[memo_place(c.shape, name.0)] = Memo {
                shape: c.shape,
                key: name.0,
                epoch: c.epoch,
                holder: c.holder,
                slot: c.slot,
                ..NO_MEMO
            };
        }
    }
    /// Write a property as it was done before with an object of this shape.
    /// Gives the value back if it wasn't.
    #[inline]
    pub fn set_again(
        &mut self,
        id: ObjId,
        name: Atom,
        v: Value,
    ) -> Result<crate::code::Cache, Value> {
        let shape = self.objs[id.0 as usize].shape;
        let m = self.set_memos[memo_place(shape, name.0)];
        if m.shape != shape || m.key != name.0 {
            return Err(v);
        }
        let epoch = self.epoch;
        let x = self.obj_mut(id);
        if m.holder == crate::code::OWN {
            x.slots[m.slot as usize] = v;
        } else if m.epoch == epoch && x.flags & (flag::FIXED | flag::PROTO) == 0 {
            x.slots.push(v);
            x.shape = m.slot;
            self.bytes += 16;
        } else {
            return Err(v);
        }
        Ok(crate::code::Cache {
            shape,
            epoch: m.epoch,
            holder: m.holder,
            slot: m.slot,
        })
    }
    /// The same for any object of a shape, as far as that is known without
    /// making anything.
    /// The slot of an own property that holds a value (no getter or setter)
    /// in objects of this shape, if it is there.
    pub fn own_value_place(&self, shape: u32, k: Key) -> Option<u32> {
        if shape >= OWN_SHAPE {
            return None;
        }
        let mut s = &self.shapes[shape as usize];
        let found = if let Some(t) = &s.table {
            t.get(&k).copied()
        } else {
            loop {
                if s.count == 0 {
                    break None;
                }
                if s.key == k {
                    break Some((s.count - 1, s.attrs));
                }
                s = &self.shapes[s.parent as usize];
            }
        };
        found.filter(|(_, a)| a & ACC == 0).map(|(slot, _)| slot)
    }

    pub fn place_in(&self, shape: u32, name: Atom) -> Option<(u32, u32)> {
        let k = Key::Str(name);
        if name == n::LENGTH || shape >= OWN_SHAPE {
            return None;
        }
        let own = |shape: u32| {
            let mut s = &self.shapes[shape as usize];
            if let Some(t) = &s.table {
                return t.get(&k).copied();
            }
            while s.count > 0 {
                if s.key == k {
                    return Some((s.count - 1, s.attrs));
                }
                s = &self.shapes[s.parent as usize];
            }
            None
        };
        if let Some((slot, a)) = own(shape) {
            return (a & ACC == 0).then_some((crate::code::OWN, slot));
        }
        let mut at = self.shapes[shape as usize].proto;
        for _ in 0..16 {
            let x = self.objs.get(at as usize)?;
            if x.flags & (flag::EXOTIC | flag::LAZY | flag::FREE) != 0 {
                return None;
            }
            let (found, up) = match x.ext.as_ref().and_then(|e| e.dict.as_ref()) {
                Some(d) => {
                    let i = d.map.get(&k).copied();
                    let a = i.and_then(|i| d.keys[i as usize]);
                    (i.zip(a).map(|(i, a)| (i, a.1)), d.proto)
                }
                None => (own(x.shape), self.shapes[x.shape as usize].proto),
            };
            if let Some((slot, a)) = found {
                return (a & ACC == 0).then_some((at, slot));
            }
            at = up;
        }
        None
    }
    /// The value that is there.
    pub fn at_place(&self, start: ObjId, place: (u32, u32)) -> &Value {
        match place.0 {
            crate::code::OWN => &self.obj(start).slots[place.1 as usize],
            NOWHERE => &crate::value::UNDEFINED,
            o => &self.objs[o as usize].slots[place.1 as usize],
        }
    }

    /// Add a property that isn't there.
    pub fn add(&mut self, id: ObjId, key: Key, v: Value, attrs: u8) {
        if self.has_flag(id, flag::LAZY) {
            self.wake(id);
        }
        self.bytes += 16;
        let o = self.obj(id);
        if o.flags & flag::DICT != 0 {
            let d = self.dict(id);
            d.map.insert(key, d.keys.len() as u32);
            d.keys.push(Some((key, attrs)));
            self.obj_mut(id).slots.push(v);
            self.bytes += 32;
        } else if self.shapes[o.shape as usize].count >= MOST_SHARED {
            self.make_dict(id);
            return self.add(id, key, v, attrs);
        } else {
            let from = o.shape;
            let shape = self.with_property(from, key, attrs);
            let o = self.obj_mut(id);
            o.shape = shape;
            o.slots.push(v);
        }
        self.changed(id);
    }

    /// Change the attributes of a property that is there.
    pub fn set_attrs(&mut self, id: ObjId, key: Key, attrs: u8) {
        let Some((slot, old)) = self.find(id, key) else {
            return;
        };
        if old == attrs {
            return;
        }
        if self.has_flag(id, flag::DICT) {
            let own = self.own_shape();
            self.dict(id).keys[slot as usize] = Some((key, attrs));
            self.obj_mut(id).shape = own;
        } else {
            let shape = self.obj(id).shape;
            let keys = self.shape_keys(shape);
            let mut s = self.root(self.shapes[shape as usize].proto, false);
            for (k, a) in keys.iter() {
                s = self.with_property(s, *k, if *k == key { attrs } else { *a });
            }
            self.obj_mut(id).shape = s;
        }
        self.changed(id);
    }

    pub fn remove(&mut self, id: ObjId, key: Key) {
        let Some((slot, _)) = self.find(id, key) else {
            return;
        };
        let o = self.obj(id);
        if o.flags & flag::DICT == 0 {
            let s = &self.shapes[o.shape as usize];
            if s.count == slot + 1 {
                // The newest goes: back to the shape before it.
                let parent = s.parent;
                let o = self.obj_mut(id);
                o.shape = parent;
                o.slots.pop();
                self.changed(id);
                return;
            }
            self.make_dict(id);
        }
        let own = self.own_shape();
        let d = self.dict(id);
        d.map.remove(&key);
        d.keys[slot as usize] = None;
        let gaps = d.keys.len() - d.map.len();
        if gaps > 32 && gaps > d.map.len() {
            // Close up the gaps.
            let keep: Vec<bool> = d.keys.iter().map(Option::is_some).collect();
            d.keys.retain(Option::is_some);
            d.map = (0..d.keys.len() as u32)
                .filter_map(|i| Some((d.keys[i as usize]?.0, i)))
                .collect();
            let mut k = keep.iter();
            self.obj_mut(id)
                .slots
                .retain(|_| *k.next().unwrap_or(&false));
        } else {
            self.obj_mut(id).slots[slot as usize] = Value::Undefined;
        }
        self.obj_mut(id).shape = own;
        self.changed(id);
    }

    /// Names (not numbers) in the order they were added.
    pub fn names(&mut self, id: ObjId) -> Rc<Vec<(Key, u8)>> {
        self.wake(id);
        if self.has_flag(id, flag::DICT) {
            let v = self.dict(id).keys.iter().flatten().copied().collect();
            return Rc::new(v);
        }
        let s = self.obj(id).shape;
        self.shape_keys(s)
    }

    pub fn proto_of(&self, id: ObjId) -> Option<ObjId> {
        let o = self.obj(id);
        let p = if o.flags & flag::DICT != 0 {
            o.ext.as_ref()?.dict.as_ref()?.proto
        } else {
            self.shapes[o.shape as usize].proto
        };
        (p != NOBODY).then_some(ObjId(p))
    }

    pub fn set_proto(&mut self, id: ObjId, proto: Option<ObjId>) {
        self.wake(id);
        let p = self.note_proto(proto);
        if self.has_flag(id, flag::DICT) {
            let own = self.own_shape();
            self.dict(id).proto = p;
            self.obj_mut(id).shape = own;
        } else {
            let shape = self.obj(id).shape;
            let keys = self.shape_keys(shape);
            let mut s = self.root(p, false);
            for (k, a) in keys.iter() {
                s = self.with_property(s, *k, *a);
            }
            self.obj_mut(id).shape = s;
        }
        self.changed(id);
    }

    // ---- numbered properties ----

    fn elem_attrs(flags: u16) -> u8 {
        if flags & flag::FROZEN != 0 {
            E
        } else if flags & flag::SEALED != 0 {
            W | E
        } else {
            WEC
        }
    }

    pub fn elem(&self, id: ObjId, i: u32) -> Option<(Value, u8)> {
        let o = self.obj(id);
        if o.flags & flag::SPARSE != 0 {
            return o.ext.as_ref()?.sparse.get(&i).cloned();
        }
        match o.elems.get(i as usize) {
            None => None,
            Some(v) if v.is_empty() => None,
            Some(v) => Some((v.clone(), Self::elem_attrs(o.flags))),
        }
    }

    pub fn has_elem(&self, id: ObjId, i: u32) -> bool {
        let o = self.obj(id);
        if o.flags & flag::SPARSE != 0 {
            return o.ext.as_ref().is_some_and(|e| e.sparse.contains_key(&i));
        }
        !matches!(
            (o.elems.get(i as usize)).map(|v| v.get()),
            None | Some(V::Empty)
        )
    }

    /// Move numbered properties into a tree.
    pub fn make_sparse(&mut self, id: ObjId) {
        let o = self.obj_mut(id);
        if o.flags & flag::SPARSE != 0 {
            return;
        }
        let attrs = Self::elem_attrs(o.flags);
        o.flags |= flag::SPARSE;
        o.flags &= !(flag::FROZEN | flag::SEALED);
        let elems = std::mem::take(&mut o.elems);
        let e = o.ext.get_or_insert_default();
        e.length = elems.len() as u32;
        let n = elems.len();
        for (i, v) in elems.into_iter().enumerate() {
            if !v.is_empty() {
                e.sparse.insert(i as u32, (v, attrs));
            }
        }
        self.bytes += n * 48;
    }

    /// Back to a plain list once most places are filled.
    fn make_dense(&mut self, id: ObjId) {
        let o = self.obj_mut(id);
        let Some(e) = &mut o.ext else { return };
        if o.flags & (flag::LENGTH_FIXED | flag::FIXED) != 0
            || e.sparse.values().any(|v| v.1 != WEC)
        {
            return;
        }
        let mut v = Vec::new();
        let len = if o.flags & flag::ARRAY != 0 {
            e.length as usize
        } else {
            e.sparse.last_key_value().map_or(0, |l| *l.0 as usize + 1)
        };
        v.resize(len, Value::Empty);
        for (i, x) in std::mem::take(&mut e.sparse) {
            v[i as usize] = x.0;
        }
        o.elems = v;
        o.flags &= !flag::SPARSE;
        self.bytes += len * VALUE_BYTES;
    }

    /// Put a value at a place, with attributes. Doesn't ask whether it may.
    pub fn put_elem(&mut self, id: ObjId, i: u32, v: Value, attrs: u8) {
        let o = self.obj_mut(id);
        if o.flags & flag::SPARSE == 0 {
            let len = o.elems.len();
            let at = i as usize;
            // Gaps are fine unless they are large: some fill their arrays
            // from the end.
            let near = at <= len + 1024 || at < len + len / 4;
            if attrs == Self::elem_attrs(o.flags) && near {
                if at < len {
                    o.elems[at] = v;
                } else {
                    let before = o.elems.capacity();
                    while o.elems.len() < at {
                        o.elems.push(Value::Empty);
                    }
                    o.elems.push(v);
                    let more = (o.elems.capacity() - before) * VALUE_BYTES;
                    self.bytes += more;
                }
                self.changed(id);
                return;
            }
            self.make_sparse(id);
        }
        let o = self.obj_mut(id);
        let e = o.ext.get_or_insert_default();
        e.length = e.length.max(i.saturating_add(1));
        let new = e.sparse.insert(i, (v, attrs)).is_none();
        let (there, len) = (e.sparse.len(), e.length as usize);
        if new {
            self.bytes += 48;
            if there.is_power_of_two() && there >= 32 && there > len / 4 {
                self.make_dense(id);
            }
        }
        self.changed(id);
    }

    pub fn remove_elem(&mut self, id: ObjId, i: u32) {
        let o = self.obj_mut(id);
        if o.flags & flag::SPARSE != 0 {
            if let Some(e) = &mut o.ext {
                e.sparse.remove(&i);
            }
        } else if let Some(v) = o.elems.get_mut(i as usize) {
            *v = Value::Empty;
            if o.flags & flag::ARRAY == 0 {
                while matches!(o.elems.last().map(|v| v.get()), Some(V::Empty)) {
                    o.elems.pop();
                }
            }
        }
        self.changed(id);
    }

    /// Which numbers there are, in order.
    pub fn elem_keys(&self, id: ObjId) -> Vec<(u32, u8)> {
        let o = self.obj(id);
        if o.flags & flag::SPARSE != 0 {
            let e = o.ext.as_ref();
            return e.map_or_else(Vec::new, |e| {
                e.sparse.iter().map(|(i, v)| (*i, v.1)).collect()
            });
        }
        let a = Self::elem_attrs(o.flags);
        let all = o.elems.iter().enumerate();
        all.filter(|(_, v)| !v.is_empty())
            .map(|(i, _)| (i as u32, a))
            .collect()
    }

    pub fn array_len(&self, id: ObjId) -> u32 {
        let o = self.obj(id);
        if o.flags & flag::SPARSE != 0 {
            return o.ext.as_ref().map_or(0, |e| e.length);
        }
        o.elems.len() as u32
    }

    /// Change an array's length. Says how long it is then: elements that
    /// can't be removed stop it.
    pub fn set_array_len(&mut self, id: ObjId, len: u32) -> u32 {
        let old = self.array_len(id);
        let o = self.obj(id);
        let far = len as usize > o.elems.len() * 2 + (1 << 22);
        let stuck = o.flags & (flag::FROZEN | flag::SEALED) != 0 && len < old;
        if o.flags & flag::SPARSE == 0 && (far || stuck) {
            self.make_sparse(id);
        }
        let o = self.obj_mut(id);
        if o.flags & flag::SPARSE == 0 {
            let before = o.elems.capacity();
            o.elems.resize(len as usize, Value::Empty);
            if (len as usize) < before / 4 {
                o.elems.shrink_to_fit();
            }
            let more = o.elems.capacity().saturating_sub(before) * VALUE_BYTES;
            self.bytes += more;
            return len;
        }
        let e = o.ext.get_or_insert_default();
        while let Some((i, (_, attrs))) = e.sparse.last_key_value() {
            if *i < len {
                break;
            }
            if attrs & C == 0 {
                e.length = i + 1;
                return i + 1;
            }
            e.sparse.pop_last();
        }
        e.length = len;
        len
    }

    // ---- collecting ----

    /// Take back what can't be reached from `roots`. Returns callbacks of
    /// `FinalizationRegistry` that are due.
    ///
    /// Most objects are of no use any more soon after they were made. So
    /// usually only the new ones are looked through (`whole` is `false`):
    /// those alive are found from the roots and from the old ones that were
    /// changed, and are old themselves then.
    ///
    /// `roots` is asked for what is needed in any case, and then for what
    /// functions of another realm need that turn out to be alive.
    pub fn collect(
        &mut self,
        whole: bool,
        roots: &mut dyn FnMut(Option<u32>, &mut Marker),
    ) -> Vec<(ObjId, Value)> {
        self.young_only = !whole;
        let mut m = Marker {
            realms: Vec::new(),
            known: Vec::new(),
            objs: Vec::new(),
            envs: Vec::new(),
            maybe: Vec::new(),
        };
        let noted = std::mem::take(&mut self.noted);
        let noted_envs = std::mem::take(&mut self.noted_envs);
        roots(None, &mut m);
        m.objs.extend(self.protos.0);
        let mut weak = Vec::new();
        if whole {
            for o in &mut self.objs {
                o.flags &= !(flag::MARK | flag::NOTED);
            }
            for e in &mut self.envs {
                e.mark = 0;
            }
        } else {
            // What old realms have may be new.
            for (r, used) in self.realms.iter().enumerate() {
                if *used {
                    m.realm(r as u32);
                }
            }
            for id in self.loose.iter().chain(&noted) {
                if self.objs[id.0 as usize].flags & flag::MARK != 0 {
                    self.look_at(*id, &mut m, &mut weak);
                }
            }
            for id in noted {
                self.objs[id.0 as usize].flags &= !flag::NOTED;
            }
            for e in noted_envs {
                let env = &mut self.envs[e.0 as usize];
                env.mark = OLD;
                m.envs.push(EnvId(env.parent));
                m.values(&env.vals);
            }
        }
        loop {
            self.trace(&mut m, &mut weak);
            // Values in weak maps live as long as their keys do.
            for w in &weak {
                let Kind::WeakMap(t) = &self.obj(*w).kind else {
                    continue;
                };
                for (k, v) in t.iter() {
                    let alive = match k {
                        WeakKey::Obj(o) => self.has_flag(*o, flag::MARK),
                        WeakKey::Sym(_) => true,
                    };
                    if alive {
                        m.value(v);
                    }
                }
            }
            let new = |o: &ObjId| !self.has_flag(*o, flag::MARK);
            m.objs.retain(new);
            m.envs
                .retain(|e| *e != NO_ENV && self.envs[e.0 as usize].mark == 0);
            for r in std::mem::take(&mut m.realms) {
                roots(Some(r), &mut m);
            }
            if m.objs.is_empty() && m.envs.is_empty() {
                break;
            }
        }
        let mut due = Vec::new();
        if whole {
            due = self.clear_weak(&mut m, roots);
            self.sweep();
        } else {
            self.sweep_young(&mut m);
        }
        self.realms = m.known;
        self.plan();
        due
    }

    /// When to collect next.
    fn plan(&mut self) {
        self.old_bytes = self.bytes;
        self.collect_at = match self.every {
            Some(n) => self.bytes + n,
            None => self.bytes + YOUNG.max(self.bytes / 16),
        };
    }

    /// Whether everything should be looked through this time.
    pub fn wants_whole(&mut self) -> bool {
        self.turns += 1;
        self.bytes > self.whole_at || (self.every.is_some() && self.turns % 3 == 0)
    }

    fn trace(&mut self, m: &mut Marker, weak: &mut Vec<ObjId>) {
        loop {
            if let Some(e) = m.envs.pop() {
                if e == NO_ENV {
                    continue;
                }
                let env = &mut self.envs[e.0 as usize];
                if env.mark == 0 {
                    env.mark = OLD;
                    m.envs.push(EnvId(env.parent));
                    env.vals.iter().for_each(|v| m.value(v));
                }
                continue;
            }
            if let Some(id) = m.maybe.pop() {
                let o = self.objs.get(id.0 as usize);
                if o.is_some_and(|o| o.flags & flag::FREE == 0) {
                    m.objs.push(id);
                }
                continue;
            }
            let Some(id) = m.objs.pop() else { return };
            let o = &mut self.objs[id.0 as usize];
            if o.flags & flag::MARK == 0 {
                o.flags |= flag::MARK;
                self.look_at(id, m, weak);
            }
        }
    }

    /// Everything an object knows is alive if it is.
    fn look_at(&self, id: ObjId, m: &mut Marker, weak: &mut Vec<ObjId>) {
        let o = &self.objs[id.0 as usize];
        o.slots.iter().for_each(|v| m.value(v));
        o.elems.iter().for_each(|v| m.value(v));
        let mut proto = NOBODY;
        if let Some(e) = &o.ext {
            e.sparse.values().for_each(|v| m.value(&v.0));
            if let Some(d) = &e.dict {
                proto = d.proto;
            }
        }
        if o.flags & flag::DICT == 0 {
            proto = self.shapes[o.shape as usize].proto;
        }
        if proto != NOBODY {
            m.objs.push(ObjId(proto));
        }
        match &o.kind {
            // Which keys of old ones are gone is only found out when
            // everything is looked through; until then all stay.
            k if self.young_only => k.keep_keys(m),
            Kind::WeakMap(_) => weak.push(id),
            _ => {}
        }
        o.kind.trace(m);
    }

    fn clear_weak(
        &mut self,
        m: &mut Marker,
        roots: &mut dyn FnMut(Option<u32>, &mut Marker),
    ) -> Vec<(ObjId, Value)> {
        let mut due = Vec::new();
        for i in 0..self.objs.len() {
            let f = self.objs[i].flags;
            if f & flag::MARK == 0 {
                continue;
            }
            let kind = &self.objs[i].kind;
            if !matches!(
                kind,
                Kind::WeakMap(_)
                    | Kind::WeakSet(_)
                    | Kind::WeakRef(_)
                    | Kind::Registry(_)
                    | Kind::Map(_)
                    | Kind::Set(_)
            ) {
                continue;
            }
            let mut kind = std::mem::take(&mut self.objs[i].kind);
            let alive = |k: &WeakKey| match k {
                WeakKey::Obj(o) => self.has_flag(*o, flag::MARK) || o.0 as usize == i,
                WeakKey::Sym(_) => true,
            };
            match &mut kind {
                Kind::WeakMap(t) => t.retain(|k, _| alive(k)),
                Kind::WeakSet(t) => t.retain(alive),
                Kind::WeakRef(t) => *t = t.filter(alive),
                Kind::Registry(r) => {
                    let callback = r.callback;
                    r.cells.retain(|c| {
                        let keep = alive(&c.0);
                        if !keep {
                            due.push((callback, c.1.clone()));
                        }
                        keep
                    });
                }
                _ => {}
            }
            self.objs[i].kind = kind;
        }
        // What is told to a callback must survive until then.
        due.iter().for_each(|d: &(ObjId, Value)| m.value(&d.1));
        loop {
            self.trace(m, &mut Vec::new());
            let new = std::mem::take(&mut m.realms);
            if new.is_empty() {
                return due;
            }
            new.into_iter().for_each(|r| roots(Some(r), m));
        }
    }

    /// Free every new object and scope that wasn't marked.
    fn sweep_young(&mut self, m: &mut Marker) {
        let mut young = self.free.taken();
        young.extend(self.free_arrays.taken());
        // To let go of prototypes takes more: see `forget_shapes`.
        for i in &young {
            let f = self.objs[*i as usize].flags;
            if f & (flag::MARK | flag::PROTO) == flag::PROTO {
                m.objs.push(ObjId(*i));
            }
        }
        self.trace(m, &mut Vec::new());
        // What was made since, and what of it is still there.
        let (mut made, mut stays) = (0, 0);
        for i in young {
            let o = &mut self.objs[i as usize];
            let weight = weight(o);
            made += weight;
            if o.flags & flag::MARK != 0 {
                stays += weight;
                continue;
            }
            empty(o);
            match o.elems.capacity() {
                0 => self.free.put(i),
                _ => self.free_arrays.put(i),
            }
        }
        for i in self.env_free.taken() {
            let e = &mut self.envs[i as usize];
            let weight = std::mem::size_of::<Env>() + e.vals.capacity() * VALUE_BYTES;
            made += weight;
            if e.mark != 0 {
                stays += weight;
                continue;
            }
            e.empty();
            self.env_free.put(i);
        }
        let objs = &self.objs;
        let gone = |o: &ObjId| objs[o.0 as usize].flags & flag::FREE != 0;
        self.loose.retain(|o| !gone(o));
        // The rest is what old ones have grown by.
        let grown = (self.bytes - self.old_bytes.min(self.bytes)).saturating_sub(made);
        self.bytes = self.old_bytes + stays + grown;
    }

    /// Prototypes are gone, and others may get their numbers. What was
    /// remembered about objects that had them must not be taken for true of
    /// objects that have the new ones, so those get other shapes.
    fn forget_shapes(&mut self) {
        let gone = |p: u32| {
            let o = self.objs.get(p as usize);
            p != NOBODY && o.is_none_or(|o| o.flags & flag::FREE != 0)
        };
        self.roots.retain(|(p, _), _| !gone(*p));
        self.shapes.forget(gone);
        let mut old = Vec::new();
        for (i, o) in self.objs.iter().enumerate() {
            if let Kind::Function(c) = &o.kind {
                if c.made.of != u32::MAX && gone(c.made.proto) {
                    old.push(i);
                }
            }
        }
        for i in old {
            if let Kind::Function(c) = &mut self.objs[i].kind {
                c.made = Made::UNKNOWN;
            }
        }
    }

    /// Free every object and scope that wasn't marked.
    fn sweep(&mut self) {
        let mut bytes = 0;
        let mut proto_gone = false;
        self.free.clear();
        self.free_arrays.clear();
        self.loose.clear();
        // How far those go that are in use.
        let mut last = 0;
        // From the end, so that the first ones are taken first: they stay
        // together, and what is behind them can be given back.
        for (i, o) in self.objs.iter_mut().enumerate().rev() {
            if o.flags & flag::MARK != 0 {
                last = last.max(i);
                bytes += weight(o);
                if matches!(&o.kind, Kind::Wasm(w) if w.is_loose()) {
                    self.loose.push(ObjId(i as u32));
                }
                continue;
            }
            if o.flags & flag::FREE == 0 {
                proto_gone |= o.flags & flag::PROTO != 0;
                empty(o);
            }
            match o.elems.capacity() {
                0 => self.free.put(i as u32),
                _ => self.free_arrays.put(i as u32),
            }
        }
        let n = last + 1;
        if self.objs.len() > 4 * n + MANY_FREE {
            // It was much more once.
            self.objs.truncate(n + MANY_FREE);
            self.objs.shrink_to_fit();
            for list in [&mut self.free, &mut self.free_arrays] {
                list.all.retain(|i| (*i as usize) < n + MANY_FREE);
                list.all.shrink_to_fit();
                list.left = list.all.len();
            }
        }
        // Of the many places after a program that needed them, the last keep
        // no room for values.
        let used = self.objs.len() - self.free.all.len() - self.free_arrays.all.len();
        let near = 2 * used + MANY_FREE;
        if self.objs.len() > 2 * near {
            for o in &mut self.objs[near..] {
                if o.flags & flag::FREE != 0 {
                    (o.slots, o.elems) = (Slots::new(), Vec::new());
                }
            }
            let all = std::mem::take(&mut self.free_arrays.all);
            let (far, all) = all.into_iter().partition(|i| *i as usize >= near);
            self.free_arrays.left = Vec::len(&all);
            self.free_arrays.all = all;
            let far: Vec<u32> = far;
            if !far.is_empty() {
                self.free.all.extend(far);
                self.free.all.sort_by(|a, b| b.cmp(a));
                self.free.left = self.free.all.len();
            }
        }
        self.env_free.clear();
        for (i, e) in self.envs.iter_mut().enumerate().rev() {
            if e.mark != 0 {
                bytes += std::mem::size_of::<Env>() + e.vals.capacity() * VALUE_BYTES;
                continue;
            }
            if !e.free {
                e.empty();
            }
            self.env_free.put(i as u32);
        }
        if proto_gone {
            self.forget_shapes();
        }
        self.bytes = bytes;
        // Looking through all places takes time too, used or not.
        self.whole_at = (bytes * 2)
            .max(bytes + self.objs.len() * OBJ_WEIGHT / 2)
            .max(FIRST_WHOLE);
    }
}

/// How much memory an object needs, roughly.
fn weight(o: &Obj) -> usize {
    let mut n =
        OBJ_WEIGHT + (o.slots.rest_capacity() + o.elems.capacity()) * VALUE_BYTES + o.kind.weight();
    if let Some(e) = &o.ext {
        n += e.sparse.len() * 48;
        n += e.dict.as_ref().map_or(0, |d| d.keys.len() * 48);
    }
    n
}

/// Make an object one that nobody uses.
fn empty(o: &mut Obj) {
    o.flags = flag::FREE;
    o.shape = 0;
    // A little room is kept for the next object.
    if o.slots.rest_capacity() <= KEPT_ROOM {
        o.slots.clear();
    } else {
        o.slots.drop_rest();
        o.slots.clear();
    }
    match o.elems.capacity() {
        0 => {}
        1..=KEPT_ROOM if !o.slots.has_rest() => o.elems.clear(),
        _ => o.elems = Vec::new(),
    }
    if o.ext.is_some() {
        o.ext = None;
    }
    if !matches!(o.kind, Kind::Ordinary) {
        o.kind = Kind::Ordinary;
    }
}

impl Env {
    fn empty(&mut self) {
        self.free = true;
        self.mark = 0;
        if self.vals.capacity() <= KEPT_ROOM {
            self.vals.clear();
        } else {
            self.vals = Vec::new();
        }
    }
}

/// Collects what is still to be looked at.
pub struct Marker {
    pub objs: Vec<ObjId>,
    pub envs: Vec<EnvId>,
    /// What looks like an object in WebAssembly's registers.
    pub maybe: Vec<ObjId>,
    /// Realms whose functions were found: those not looked at yet, and all.
    realms: Vec<u32>,
    known: Vec<bool>,
}

impl Marker {
    /// A function of this realm is alive.
    #[inline]
    pub fn realm(&mut self, r: u32) {
        let r = r as usize;
        if self.known.get(r) != Some(&true) {
            self.known.resize(self.known.len().max(r + 1), false);
            self.known[r] = true;
            self.realms.push(r as u32);
        }
    }
    #[inline]
    pub fn value(&mut self, v: &Value) {
        match v.get() {
            V::Obj(o) => self.objs.push(o),
            V::Accessor(a) => {
                self.objs.extend(a.get);
                self.objs.extend(a.set);
            }
            V::Env(e) => self.envs.push(e),
            _ => {}
        }
    }
    pub fn values(&mut self, v: &[Value]) {
        v.iter().for_each(|v| self.value(v));
    }
    fn capability(&mut self, c: &Capability) {
        self.value(&c.promise);
        self.value(&c.resolve);
        self.value(&c.reject);
    }
    fn coroutine(&mut self, c: &Coroutine) {
        self.values(&c.registers);
        self.objs.extend(c.promise);
        if let Some(f) = &c.frame {
            f.trace(self);
        }
    }
    pub fn reaction(&mut self, r: &Reaction) {
        match r {
            Reaction::Then { ok, err, next } => {
                self.value(ok);
                self.value(err);
                next.iter().for_each(|c| self.capability(c));
            }
            Reaction::Resume(o) => self.objs.push(*o),
        }
    }
}

impl Kind {
    /// What it knows without keeping it alive, except when only new objects
    /// are looked through.
    fn keep_keys(&self, m: &mut Marker) {
        let mut key = |k: &WeakKey| {
            if let WeakKey::Obj(o) = k {
                m.objs.push(*o);
            }
        };
        match self {
            Kind::WeakMap(t) => {
                t.keys().for_each(&mut key);
                t.values().for_each(|v| m.value(v));
            }
            Kind::WeakSet(t) => t.iter().for_each(key),
            Kind::WeakRef(k) => k.iter().for_each(key),
            Kind::Registry(r) => {
                for (k, _, token) in &r.cells {
                    key(k);
                    token.iter().for_each(&mut key);
                }
            }
            _ => {}
        }
    }

    fn trace(&self, m: &mut Marker) {
        match self {
            Kind::Mapped(x) => m.envs.push(x.env),
            Kind::Namespace(_, realm) => m.realm(*realm),
            Kind::Function(c) => {
                m.realm(c.proto.realm.get());
                m.envs.push(c.env);
                m.objs.extend(c.home);
                m.objs.extend(c.fields);
            }
            Kind::Native(f) => {
                m.realm(f.realm);
                m.values(&f.data)
            }
            Kind::Bound(b) => {
                m.objs.push(b.target);
                m.value(&b.this);
                m.values(&b.args);
            }
            Kind::Map(t) | Kind::Set(t) => {
                for (k, v) in t.pairs() {
                    m.value(k);
                    m.value(v);
                }
            }
            Kind::Registry(r) => {
                m.objs.push(r.callback);
                r.cells.iter().for_each(|c| m.value(&c.1));
            }
            Kind::ArrayIter(i) => m.value(&i.target),
            Kind::TableIter(i) => m.objs.extend(i.table),
            Kind::RegExpIter(i) => m.value(&i.regexp),
            Kind::ForIn(i) => m.objs.extend(i.object),
            Kind::Promise(p) => {
                m.value(&p.value);
                p.reactions.iter().for_each(|r| m.reaction(r));
            }
            Kind::Generator(c) => m.coroutine(c),
            Kind::AsyncGenerator(g) => {
                m.coroutine(&g.co);
                for (_, v, c) in &g.queue {
                    m.value(v);
                    m.capability(c);
                }
            }
            Kind::Proxy(p) => {
                if let Some((a, b)) = p.both {
                    m.objs.extend([a, b]);
                }
            }
            Kind::Typed(t) | Kind::View(t) => m.objs.push(t.buffer),
            Kind::Helper(h) => {
                m.values(&[h.iter.clone(), h.next.clone(), h.f.clone()]);
                m.values(&h.more);
                if let Some((a, b)) = &h.inner {
                    m.value(a);
                    m.value(b);
                }
            }
            Kind::Held(h) => m.value(&h.1),
            Kind::Wrapped(x) | Kind::AsyncFromSync(x) => {
                m.value(&x.0);
                m.value(&x.1);
            }
            Kind::Stack(s) => {
                for (a, b, _) in &s.list {
                    m.value(a);
                    m.value(b);
                }
            }
            Kind::Wasm(w) => w.trace(m),
            _ => {}
        }
    }

    /// Memory besides the object itself.
    fn weight(&self) -> usize {
        match self {
            Kind::Map(t) | Kind::Set(t) => t.items.capacity() * 72,
            Kind::WeakMap(t) => t.capacity() * 32,
            Kind::Buffer(b) => b.data.capacity(),
            Kind::Function(_) | Kind::Native(_) => 64,
            Kind::Generator(c) => c.registers.capacity() * VALUE_BYTES + 200,
            Kind::Ordinary | Kind::Array => 0,
            Kind::Wasm(w) => w.weight(),
            _ => 64,
        }
    }
}
