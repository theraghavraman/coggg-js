//! Values: what a variable or property can hold.

use crate::bigint::BigInt;
use crate::string::{Atom, JsStr};
use std::fmt;
use std::marker::PhantomData;
use std::mem::ManuallyDrop;
use std::ops::Deref;
use std::rc::Rc;

/// The number of an object in the heap.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct ObjId(pub u32);

/// The number of a symbol.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct SymId(pub u32);

/// The number of a function's variables in memory.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct EnvId(pub u32);

pub const NO_ENV: EnvId = EnvId(u32::MAX);

/// A value in 8 bytes ("NaN-boxing"). A number is its own bits. Everything
/// else is in the room that numbers leave: those 64-bit patterns whose top 16
/// bits are above `0xFFF8` are NaNs that no number here has, as every NaN is
/// kept as the one `CANON_NAN`. The top 16 bits say what it is (`tag`), the
/// other 48 what it holds: an object's, symbol's or scope's number, or the
/// address of a counted string, big integer or getter and setter, of which
/// the value owns one count.
///
/// So registers, properties and elements take half the room they did, and
/// machine code moves a value with one instruction.
///
/// Look at one with [`Value::get`]; make one with the functions named like
/// what they make (`Value::Num(1.0)`), or the constants `Value::Undefined`,
/// `Value::Null` and `Value::Empty`.
#[derive(PartialEq, Eq)]
#[repr(transparent)]
pub struct Value(u64);

/// What the top 16 bits of a value say. Numbers are all below `OTHER`.
pub mod tag {
    /// `undefined`, `null`, `false`, `true` and the empty value: the low bits
    /// say which.
    pub const OTHER: u16 = 0xFFF9;
    pub const OBJ: u16 = 0xFFFA;
    pub const SYM: u16 = 0xFFFB;
    pub const ENV: u16 = 0xFFFC;
    /// From here on, values own a count of what they point to.
    pub const STR: u16 = 0xFFFD;
    pub const BIG: u16 = 0xFFFE;
    pub const ACCESSOR: u16 = 0xFFFF;
}

/// The whole value of each of those with nothing to hold.
pub mod bits {
    const O: u64 = (super::tag::OTHER as u64) << 48;
    pub const UNDEFINED: u64 = O;
    pub const NULL: u64 = O | 1;
    pub const FALSE: u64 = O | 2;
    pub const TRUE: u64 = O | 3;
    pub const EMPTY: u64 = O | 4;
    /// The one NaN.
    pub const CANON_NAN: u64 = 0x7FF8_0000_0000_0000;
    /// Values at least this are not numbers.
    pub const FIRST_TAGGED: u64 = (super::tag::OTHER as u64) << 48;
    /// Values at least this own a count.
    pub const FIRST_COUNTED: u64 = (super::tag::STR as u64) << 48;
    pub const PAYLOAD: u64 = (1 << 48) - 1;
}

/// A value, looked at.
#[derive(Debug)]
pub enum V<'a> {
    Undefined,
    Null,
    Bool(bool),
    Num(f64),
    Obj(ObjId),
    Sym(SymId),
    /// Not a value of the language: a variable without one yet, or a gap in
    /// an array.
    Empty,
    /// In a register only: memory for variables.
    Env(EnvId),
    Str(Held<'a, JsStr>),
    Big(Held<'a, Rc<BigInt>>),
    /// In a property's slot only: its getter and setter.
    Accessor(Held<'a, Rc<Accessor>>),
}

impl V<'_> {
    /// Whether it is the number -0.
    pub fn is_num_minus_zero(&self) -> bool {
        matches!(self, V::Num(x) if *x == 0.0 && x.is_sign_negative())
    }
}

/// Something counted that a value holds, lent for as long as the value is.
pub struct Held<'a, T>(ManuallyDrop<T>, PhantomData<&'a Value>);

impl<T> Deref for Held<'_, T> {
    type Target = T;
    #[inline(always)]
    fn deref(&self) -> &T {
        &self.0
    }
}
impl<T: fmt::Debug> fmt::Debug for Held<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        T::fmt(&self.0, f)
    }
}
impl<T: fmt::Display> fmt::Display for Held<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        T::fmt(&self.0, f)
    }
}
impl<T> AsRef<T> for Held<'_, T> {
    fn as_ref(&self) -> &T {
        &self.0
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Accessor {
    pub get: Option<ObjId>,
    pub set: Option<ObjId>,
}

/// `undefined`, for a reference that must live on.
pub static UNDEFINED: Value = Value::Undefined;

#[inline(always)]
const fn with(t: u16, payload: u64) -> u64 {
    (t as u64) << 48 | payload
}

impl Default for Value {
    fn default() -> Value {
        Value::Undefined
    }
}

impl Clone for Value {
    #[inline(always)]
    fn clone(&self) -> Value {
        if self.0 >= bits::FIRST_COUNTED {
            self.count_up();
        }
        Value(self.0)
    }
}

impl Drop for Value {
    #[inline(always)]
    fn drop(&mut self) {
        if self.0 >= bits::FIRST_COUNTED {
            self.let_go();
        }
    }
}

// The only code that knows that a value owns a count: made in `Str`, `Big`
// and `Accessor` from an `Rc` (whose count it takes over), one more in
// `clone`, one less in `drop`, and lent without a change in `get`. Each
// follows the tag, which nothing else can set: `Value`'s field is private and
// `from_bits` makes only values that own nothing.
#[allow(unsafe_code)]
impl Value {
    #[cold]
    fn count_up(&self) {
        let p = self.address();
        // SAFETY: a counted tag means that the value owns a count of an `Rc`
        // of this type (see above), so the `Rc` is alive.
        unsafe {
            match self.tag() {
                tag::STR => JsStr::count_up(p),
                tag::BIG => Rc::increment_strong_count(p.cast::<BigInt>()),
                _ => Rc::increment_strong_count(p.cast::<Accessor>()),
            }
        }
    }
    #[cold]
    fn let_go(&mut self) {
        let p = self.address();
        // SAFETY: as in `count_up`; the count the value owns is given back,
        // and the value isn't used after this.
        unsafe {
            match self.tag() {
                tag::STR => drop(JsStr::from_raw(p)),
                tag::BIG => drop(Rc::from_raw(p.cast::<BigInt>())),
                _ => drop(Rc::from_raw(p.cast::<Accessor>())),
            }
        }
    }
    /// What it is.
    #[inline(always)]
    pub fn get(&self) -> V<'_> {
        let b = self.0;
        if b < bits::FIRST_TAGGED {
            return V::Num(f64::from_bits(b));
        }
        let n = (b & bits::PAYLOAD) as u32;
        let p = self.address();
        // SAFETY (`Held`): as in `count_up`; the `Rc` is made without taking
        // a count and never dropped, so the one the value owns stays, and it
        // lives as long as the value, which it borrows.
        unsafe {
            match (b >> 48) as u16 {
                tag::OBJ => V::Obj(ObjId(n)),
                tag::STR => V::Str(Held(ManuallyDrop::new(JsStr::from_raw(p)), PhantomData)),
                tag::SYM => V::Sym(SymId(n)),
                tag::ENV => V::Env(EnvId(n)),
                tag::BIG => V::Big(Held(ManuallyDrop::new(Rc::from_raw(p.cast())), PhantomData)),
                tag::ACCESSOR => {
                    V::Accessor(Held(ManuallyDrop::new(Rc::from_raw(p.cast())), PhantomData))
                }
                _ => match b {
                    bits::UNDEFINED => V::Undefined,
                    bits::NULL => V::Null,
                    bits::FALSE => V::Bool(false),
                    bits::TRUE => V::Bool(true),
                    _ => V::Empty,
                },
            }
        }
    }
}

#[allow(non_snake_case, non_upper_case_globals)]
impl Value {
    pub const Undefined: Value = Value(bits::UNDEFINED);
    pub const Null: Value = Value(bits::NULL);
    pub const Empty: Value = Value(bits::EMPTY);
    pub const NAN: Value = Value(bits::CANON_NAN);

    #[inline(always)]
    pub const fn Bool(b: bool) -> Value {
        Value(if b { bits::TRUE } else { bits::FALSE })
    }
    /// Every NaN becomes the one; the others keep their bits.
    #[inline(always)]
    pub fn Num(n: f64) -> Value {
        if n.is_nan() {
            Value(bits::CANON_NAN)
        } else {
            Value(n.to_bits())
        }
    }
    #[inline(always)]
    pub const fn Obj(o: ObjId) -> Value {
        Value(with(tag::OBJ, o.0 as u64))
    }
    #[inline(always)]
    pub const fn Sym(s: SymId) -> Value {
        Value(with(tag::SYM, s.0 as u64))
    }
    #[inline(always)]
    pub const fn Env(e: EnvId) -> Value {
        Value(with(tag::ENV, e.0 as u64))
    }
    pub fn Str(s: JsStr) -> Value {
        Value(with(tag::STR, Self::payload(s.into_raw())))
    }
    pub fn Big(b: Rc<BigInt>) -> Value {
        Value(with(tag::BIG, Self::payload(Rc::into_raw(b).cast())))
    }
    pub fn Accessor(a: Rc<Accessor>) -> Value {
        Value(with(tag::ACCESSOR, Self::payload(Rc::into_raw(a).cast())))
    }
    fn payload(p: *const ()) -> u64 {
        let a = p as usize as u64;
        // Addresses of this process fit 47 bits on the machines it is made for.
        assert!(a <= bits::PAYLOAD, "address beyond 48 bits");
        a
    }
    fn address(&self) -> *const () {
        (self.0 & bits::PAYLOAD) as usize as *const ()
    }
}

impl Value {
    /// The top 16 bits: one of [`tag`], or below `tag::OTHER` for a number.
    #[inline(always)]
    pub fn tag(&self) -> u16 {
        (self.0 >> 48) as u16
    }
    /// Its 64 bits, for machine code.
    #[inline(always)]
    pub fn to_bits(&self) -> u64 {
        self.0
    }
    /// A value of these bits, if it owns nothing: a number, an object and so
    /// on, but no string.
    pub fn from_bits(b: u64) -> Option<Value> {
        // Not `then_some`, which would make the value first and drop it.
        if b < bits::FIRST_COUNTED {
            Some(Value(b))
        } else {
            None
        }
    }
    /// Its string, if it is one.
    #[inline]
    pub fn as_str(&self) -> Option<Held<'_, JsStr>> {
        match self.get() {
            V::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn str(s: &str) -> Value {
        Value::Str(JsStr::from(s))
    }
    #[inline(always)]
    pub fn is_undefined(&self) -> bool {
        self.0 == bits::UNDEFINED
    }
    #[inline(always)]
    pub fn is_nullish(&self) -> bool {
        self.0 == bits::UNDEFINED || self.0 == bits::NULL
    }
    #[inline(always)]
    pub fn is_empty(&self) -> bool {
        self.0 == bits::EMPTY
    }
    #[inline(always)]
    pub fn is_true(&self) -> bool {
        self.0 == bits::TRUE
    }
    #[inline(always)]
    pub fn is_num(&self) -> bool {
        self.0 < bits::FIRST_TAGGED
    }
    #[inline(always)]
    pub fn is_obj(&self) -> bool {
        self.tag() == tag::OBJ
    }
    #[inline(always)]
    pub fn is_str(&self) -> bool {
        self.tag() == tag::STR
    }
    #[inline(always)]
    pub fn obj(&self) -> Option<ObjId> {
        self.is_obj().then_some(ObjId(self.0 as u32))
    }
    #[inline(always)]
    pub fn num(&self) -> Option<f64> {
        self.is_num().then(|| f64::from_bits(self.0))
    }
    pub fn opt(o: Option<ObjId>) -> Value {
        o.map_or(Value::Null, Value::Obj)
    }

    /// `===`
    #[inline]
    pub fn same(&self, o: &Value) -> bool {
        let (a, b) = (self.0, o.0);
        if a < bits::FIRST_TAGGED && b < bits::FIRST_TAGGED {
            // Numbers: 0 and -0 are, NaN is not.
            return f64::from_bits(a) == f64::from_bits(b);
        }
        if a == b {
            // The same thing, or a number (not NaN) and the same number.
            return true;
        }
        // Strings and big numbers with other bits may still be alike.
        match self.tag() {
            tag::STR | tag::BIG if self.tag() == o.tag() => self.same_slow(o),
            _ => false,
        }
    }
    #[inline(never)]
    fn same_slow(&self, o: &Value) -> bool {
        match (self.get(), o.get()) {
            (V::Str(a), V::Str(b)) => *a == *b,
            (V::Big(a), V::Big(b)) => *a == *b,
            _ => false,
        }
    }

    /// `==` where that is the same as `===`; nothing if they have to be
    /// converted first.
    #[inline]
    pub fn same_kind(&self, o: &Value) -> Option<bool> {
        match (self.get(), o.get()) {
            (V::Num(a), V::Num(b)) => Some(a == b),
            (V::Str(a), V::Str(b)) => Some(*a == *b),
            (V::Obj(a), V::Obj(b)) => Some(a == b),
            (V::Undefined | V::Null, V::Undefined | V::Null) => Some(true),
            (V::Undefined | V::Null, V::Obj(_) | V::Str(_) | V::Num(_))
            | (V::Obj(_) | V::Str(_) | V::Num(_), V::Undefined | V::Null) => Some(false),
            (V::Bool(a), V::Bool(b)) => Some(a == b),
            _ => None,
        }
    }

    /// `Object.is`
    pub fn same_value(&self, o: &Value) -> bool {
        match (self.get(), o.get()) {
            // NaN is always the one NaN.
            (V::Num(a), V::Num(b)) => a.to_bits() == b.to_bits(),
            _ => self.same(o),
        }
    }

    /// As `Object.is`, but 0 and -0 are the same.
    pub fn same_value_zero(&self, o: &Value) -> bool {
        match (self.get(), o.get()) {
            (V::Num(a), V::Num(b)) => a == b || (a.is_nan() && b.is_nan()),
            _ => self.same(o),
        }
    }

    pub fn truthy(&self) -> bool {
        match self.get() {
            V::Bool(b) => b,
            V::Num(n) => n != 0.0 && !n.is_nan(),
            V::Str(s) => !s.is_empty(),
            V::Obj(_) | V::Sym(_) => true,
            V::Big(b) => !b.is_zero(),
            _ => false,
        }
    }
}

impl fmt::Debug for Value {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self.get() {
            V::Undefined => f.write_str("undefined"),
            V::Null => f.write_str("null"),
            V::Bool(b) => write!(f, "{b}"),
            V::Num(n) => f.write_str(&crate::conv::number_to_string(n)),
            V::Str(s) => write!(f, "{:?}", *s),
            V::Sym(s) => write!(f, "Symbol#{}", s.0),
            V::Big(b) => write!(f, "{}n", b.to_radix(10)),
            V::Obj(o) => write!(f, "object#{}", o.0),
            V::Empty => f.write_str("(empty)"),
            V::Accessor(_) => f.write_str("(accessor)"),
            V::Env(e) => write!(f, "(variables#{})", e.0),
        }
    }
}

impl From<f64> for Value {
    fn from(v: f64) -> Value {
        Value::Num(v)
    }
}
impl From<bool> for Value {
    fn from(v: bool) -> Value {
        Value::Bool(v)
    }
}
impl From<usize> for Value {
    fn from(v: usize) -> Value {
        Value::Num(v as f64)
    }
}
impl From<u32> for Value {
    fn from(v: u32) -> Value {
        Value::Num(v as f64)
    }
}
impl From<i32> for Value {
    fn from(v: i32) -> Value {
        Value::Num(v as f64)
    }
}
impl From<&str> for Value {
    fn from(v: &str) -> Value {
        Value::Str(v.into())
    }
}
impl From<String> for Value {
    fn from(v: String) -> Value {
        Value::Str(v.into())
    }
}
impl From<JsStr> for Value {
    fn from(v: JsStr) -> Value {
        Value::Str(v)
    }
}
impl From<ObjId> for Value {
    fn from(v: ObjId) -> Value {
        Value::Obj(v)
    }
}

/// The name of a property. Whole numbers below 2^32 - 1 are always `Idx`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Key {
    Str(Atom),
    Sym(SymId),
    Idx(u32),
}

impl From<Atom> for Key {
    fn from(a: Atom) -> Key {
        Key::Str(a)
    }
}
impl From<SymId> for Key {
    fn from(a: SymId) -> Key {
        Key::Sym(a)
    }
}
impl From<u32> for Key {
    fn from(a: u32) -> Key {
        Key::Idx(a)
    }
}

/// Symbols the language itself knows, by number.
pub mod sym {
    use super::SymId;
    pub const ITERATOR: SymId = SymId(0);
    pub const ASYNC_ITERATOR: SymId = SymId(1);
    pub const HAS_INSTANCE: SymId = SymId(2);
    pub const TO_PRIMITIVE: SymId = SymId(3);
    pub const TO_STRING_TAG: SymId = SymId(4);
    pub const SPECIES: SymId = SymId(5);
    pub const IS_CONCAT_SPREADABLE: SymId = SymId(6);
    pub const UNSCOPABLES: SymId = SymId(7);
    pub const MATCH: SymId = SymId(8);
    pub const MATCH_ALL: SymId = SymId(9);
    pub const REPLACE: SymId = SymId(10);
    pub const SEARCH: SymId = SymId(11);
    pub const SPLIT: SymId = SymId(12);
    pub const DISPOSE: SymId = SymId(13);
    pub const ASYNC_DISPOSE: SymId = SymId(14);
    /// Their names, in order.
    pub const NAMES: [&str; 15] = [
        "iterator",
        "asyncIterator",
        "hasInstance",
        "toPrimitive",
        "toStringTag",
        "species",
        "isConcatSpreadable",
        "unscopables",
        "match",
        "matchAll",
        "replace",
        "search",
        "split",
        "dispose",
        "asyncDispose",
    ];
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eight_bytes() {
        assert_eq!(std::mem::size_of::<Value>(), 8);
        assert_eq!(std::mem::size_of::<Option<Value>>(), 16);
    }

    #[test]
    fn each_kind_comes_back() {
        let s = JsStr::from("text");
        let b = Rc::new(BigInt::from_i64(-7));
        let a = Rc::new(Accessor {
            get: Some(ObjId(3)),
            set: None,
        });
        let all = [
            Value::Undefined,
            Value::Null,
            Value::Bool(false),
            Value::Bool(true),
            Value::Num(-0.0),
            Value::Num(f64::INFINITY),
            Value::Num(f64::NEG_INFINITY),
            Value::Num(1.5),
            Value::Obj(ObjId(u32::MAX)),
            Value::Sym(SymId(9)),
            Value::Empty,
            Value::Env(EnvId(12)),
            Value::Str(s.clone()),
            Value::Big(b.clone()),
            Value::Accessor(a.clone()),
        ];
        let seen: Vec<String> = all.iter().map(|v| format!("{:?}", v.get())).collect();
        assert_eq!(
            seen,
            [
                "Undefined",
                "Null",
                "Bool(false)",
                "Bool(true)",
                "Num(-0.0)",
                "Num(inf)",
                "Num(-inf)",
                "Num(1.5)",
                "Obj(ObjId(4294967295))",
                "Sym(SymId(9))",
                "Empty",
                "Env(EnvId(12))",
                "Str(\"text\")",
                "Big(BigInt { neg: true, mag: [7] })",
                "Accessor(Accessor { get: Some(ObjId(3)), set: None })",
            ]
        );
        assert!(Value::Num(-0.0).get().is_num_minus_zero());
    }

    #[test]
    fn every_nan_is_one() {
        // A NaN with a sign and payload bits that would look like a tag.
        let odd = f64::from_bits(0xFFFF_0000_0000_0001);
        assert!(odd.is_nan());
        let v = Value::Num(odd);
        assert_eq!(v.to_bits(), bits::CANON_NAN);
        assert!(v.is_num() && v.num().is_some_and(f64::is_nan));
        assert!(Value::Num(f64::NAN).same_value(&v));
        assert!(!Value::Num(f64::NAN).same(&v));
    }

    /// Counts go up with each copy and down with each drop, whatever holds
    /// the value; a look takes none.
    #[test]
    fn counts_stay_right() {
        let b = Rc::new(BigInt::from_i64(5));
        let a = Rc::new(Accessor::default());
        {
            let v = Value::Big(b.clone());
            let w = v.clone();
            assert_eq!(Rc::strong_count(&b), 3);
            let list = vec![w.clone(), w.clone(), Value::Accessor(a.clone())];
            assert_eq!(Rc::strong_count(&b), 5);
            for _ in 0..3 {
                let V::Big(x) = v.get() else { panic!() };
                assert_eq!(x.to_f64(), 5.0);
            }
            assert_eq!(Rc::strong_count(&b), 5);
            assert_eq!(Rc::strong_count(&a), 2);
            drop(list);
            assert_eq!(Rc::strong_count(&b), 3);
            assert_eq!(Rc::strong_count(&a), 1);
            let mut x = v;
            assert!(!x.is_num());
            x = Value::Num(1.0);
            assert!(x.is_num());
            assert_eq!(Rc::strong_count(&b), 2);
        }
        assert_eq!(Rc::strong_count(&b), 1);
        let s = JsStr::from("abc");
        {
            let v = Value::Str(s.clone());
            let w = v.clone();
            assert_eq!(s.count(), 3);
            drop(v);
            assert_eq!(w.as_str().map(|t| t.to_rust()), Some("abc".into()));
            assert_eq!(s.count(), 2);
        }
        assert_eq!(s.count(), 1);
    }

    #[test]
    fn same_is_strict_equality() {
        let s = |t: &str| Value::Str(JsStr::from(t));
        assert!(Value::Num(0.0).same(&Value::Num(-0.0)));
        assert!(!Value::Num(f64::NAN).same(&Value::Num(f64::NAN)));
        assert!(!Value::from_bits(0xFFF8_0000_0000_0000)
            .unwrap()
            .same(&Value::Num(f64::NAN)));
        assert!(Value::Num(2.5).same(&Value::Num(2.5)));
        assert!(!Value::Num(1.0).same(&Value::Bool(true)));
        assert!(s("ab").same(&s("ab")));
        assert!(!s("ab").same(&s("abc")));
        assert!(!s("1").same(&Value::Num(1.0)));
        assert!(Value::Obj(ObjId(3)).same(&Value::Obj(ObjId(3))));
        assert!(!Value::Obj(ObjId(3)).same(&Value::Obj(ObjId(4))));
        assert!(Value::Undefined.same(&Value::Undefined));
        assert!(!Value::Undefined.same(&Value::Null));
    }

    #[test]
    fn counted_bits_are_refused() {
        let v = Value::str("x");
        assert!(Value::from_bits(v.to_bits()).is_none());
        assert!(Value::from_bits(bits::TRUE).is_some_and(|t| t.is_true()));
        assert!(Value::from_bits(Value::Obj(ObjId(4)).to_bits()).is_some_and(|o| o.is_obj()));
    }
}
