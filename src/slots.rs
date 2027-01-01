//! An object's properties: the first `INLINE` inside the object itself, the
//! rest in a list of their own.
//!
//! Most objects have a few properties. Kept inside the object, they sit next
//! to its shape and flags, so reading one, and looking through all of them
//! when collecting, touches one place in memory instead of two.
//!
//! Machine code reads and writes these places directly (see `jit/layout.rs`),
//! so the layout is fixed and these must always hold:
//!
//! - `len` is how many properties there are;
//! - `rest.len()` is `len - INLINE` when there are more than `INLINE`, else 0;
//! - places of `inline` at `len` and after hold `undefined`, which counts
//!   nothing, so that a new property can be written there without letting go
//!   of what was there.

use std::ops::{Index, IndexMut};

use crate::value::Value;

/// How many properties an object keeps inside itself.
pub const INLINE: usize = 4;

#[derive(Debug, Default)]
#[repr(C)]
pub struct Slots {
    pub inline: [Value; INLINE],
    pub rest: Vec<Value>,
    pub len: u32,
}

impl Slots {
    pub fn new() -> Slots {
        Slots::default()
    }

    /// With room for `n` properties before it has to grow.
    pub fn with_capacity(n: usize) -> Slots {
        Slots {
            rest: Vec::with_capacity(n.saturating_sub(INLINE)),
            ..Slots::default()
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.len as usize
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[inline]
    pub fn capacity(&self) -> usize {
        INLINE + self.rest.capacity()
    }

    /// Room in the list of its own, beyond what is inside the object.
    #[inline]
    pub fn rest_capacity(&self) -> usize {
        self.rest.capacity()
    }

    #[inline]
    pub fn get(&self, i: usize) -> Option<&Value> {
        if i >= self.len() {
            None
        } else if i < INLINE {
            Some(&self.inline[i])
        } else {
            self.rest.get(i - INLINE)
        }
    }

    #[inline]
    pub fn get_mut(&mut self, i: usize) -> Option<&mut Value> {
        if i >= self.len() {
            None
        } else if i < INLINE {
            Some(&mut self.inline[i])
        } else {
            self.rest.get_mut(i - INLINE)
        }
    }

    pub fn first(&self) -> Option<&Value> {
        self.get(0)
    }

    #[inline]
    pub fn push(&mut self, v: Value) {
        let n = self.len();
        if n < INLINE {
            self.inline[n] = v;
        } else {
            self.rest.push(v);
        }
        self.len += 1;
    }

    pub fn pop(&mut self) -> Option<Value> {
        let n = self.len();
        if n == 0 {
            return None;
        }
        self.len -= 1;
        if n > INLINE {
            self.rest.pop()
        } else {
            Some(std::mem::take(&mut self.inline[n - 1]))
        }
    }

    /// Keeps the first `n`.
    #[inline]
    pub fn truncate(&mut self, n: usize) {
        if n >= self.len() {
            return;
        }
        self.cut(n);
    }

    fn cut(&mut self, n: usize) {
        self.rest.truncate(n.saturating_sub(INLINE));
        for v in &mut self.inline[n.min(INLINE)..] {
            *v = Value::Undefined;
        }
        self.len = n as u32;
    }

    pub fn clear(&mut self) {
        self.truncate(0);
    }

    /// Room for `more` properties more.
    pub fn reserve(&mut self, more: usize) {
        let want = (self.len() + more).saturating_sub(INLINE);
        self.rest.reserve(want.saturating_sub(self.rest.len()));
    }

    /// Room for `more` properties more, and no more room than that.
    pub fn reserve_exact(&mut self, more: usize) {
        let want = (self.len() + more).saturating_sub(INLINE);
        self.rest
            .reserve_exact(want.saturating_sub(self.rest.len()));
    }

    pub fn iter(&self) -> impl Iterator<Item = &Value> {
        self.inline[..self.len().min(INLINE)]
            .iter()
            .chain(self.rest.iter())
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut Value> {
        let n = self.len().min(INLINE);
        self.inline[..n].iter_mut().chain(self.rest.iter_mut())
    }

    pub fn extend_from_slice(&mut self, from: &Slots) {
        self.reserve(from.len());
        for v in from.iter() {
            self.push(v.clone());
        }
    }

    /// Keeps those for which `keep` says so, in order.
    pub fn retain(&mut self, mut keep: impl FnMut(&Value) -> bool) {
        let all: Vec<Value> = std::mem::take(self).into_iter().collect();
        self.reserve(all.len());
        for v in all {
            if keep(&v) {
                self.push(v);
            }
        }
    }

    /// Whether the list of its own is there at all.
    pub fn has_rest(&self) -> bool {
        self.rest.capacity() > 0
    }

    /// Lets go of the list of its own.
    pub fn drop_rest(&mut self) {
        self.truncate(INLINE);
        self.rest = Vec::new();
    }
}

impl IntoIterator for Slots {
    type Item = Value;
    type IntoIter = std::iter::Chain<
        std::iter::Take<std::array::IntoIter<Value, INLINE>>,
        std::vec::IntoIter<Value>,
    >;
    fn into_iter(self) -> Self::IntoIter {
        let n = self.len().min(INLINE);
        self.inline.into_iter().take(n).chain(self.rest)
    }
}

impl From<Vec<Value>> for Slots {
    fn from(v: Vec<Value>) -> Slots {
        let mut s = Slots::with_capacity(v.len());
        for x in v {
            s.push(x);
        }
        s
    }
}

impl Index<usize> for Slots {
    type Output = Value;
    #[inline]
    fn index(&self, i: usize) -> &Value {
        match self.get(i) {
            Some(v) => v,
            None => panic!("property {i} of {}", self.len),
        }
    }
}

impl IndexMut<usize> for Slots {
    #[inline]
    fn index_mut(&mut self, i: usize) -> &mut Value {
        let n = self.len;
        match self.get_mut(i) {
            Some(v) => v,
            None => panic!("property {i} of {n}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nums(s: &Slots) -> Vec<f64> {
        s.iter().map(|v| v.num().unwrap()).collect()
    }

    #[test]
    fn the_places_hold_what_they_should() {
        let mut s = Slots::new();
        for i in 0..10 {
            s.push(Value::Num(i as f64));
            assert_eq!(s.len(), i + 1);
            assert_eq!(s.rest.len(), (i + 1).saturating_sub(INLINE));
        }
        assert_eq!(nums(&s), (0..10).map(|i| i as f64).collect::<Vec<_>>());
        assert_eq!(s[7].num(), Some(7.0));
        assert!(s.get(10).is_none());
        s.truncate(2);
        assert_eq!(nums(&s), vec![0.0, 1.0]);
        assert!(s.rest.is_empty());
        // What is past the end inside the object counts nothing.
        assert!(s.inline[2..]
            .iter()
            .all(|v| v.to_bits() == Value::Undefined.to_bits()));
        assert_eq!(s.pop().and_then(|v| v.num()), Some(1.0));
        assert_eq!(s.inline[1].to_bits(), Value::Undefined.to_bits());
    }

    #[test]
    fn strings_are_let_go_of() {
        let text = crate::string::JsStr::from("kept");
        let mut s = Slots::new();
        for _ in 0..6 {
            s.push(Value::Str(text.clone()));
        }
        assert_eq!(text.count(), 7);
        s.retain(|_| false);
        assert_eq!(text.count(), 1);
        for _ in 0..6 {
            s.push(Value::Str(text.clone()));
        }
        s.clear();
        assert_eq!(text.count(), 1);
    }

    #[test]
    fn room_is_beyond_what_is_inside() {
        let mut s = Slots::with_capacity(3);
        assert_eq!(s.rest_capacity(), 0);
        s.reserve_exact(6);
        assert_eq!(s.rest_capacity(), 2);
        assert!(s.capacity() >= 6);
    }
}
