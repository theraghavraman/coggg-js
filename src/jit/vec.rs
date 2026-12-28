//! What a shuffle of two vectors comes to, for `x64v.rs` and `a64v.rs`.

/// `u8` is how many bytes a lane has.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Pattern {
    /// Lanes from the lower halves of both in turn, or from the upper ones.
    Low(u8),
    High(u8),
    /// 16 bytes in a row of both together, from this one on.
    From(u8),
    /// Lanes of 32 bits: two of the first, and then two of the second.
    Two([u8; 4]),
    Any,
}

/// The lanes with the second vector made the first if only that is used, and
/// which of the two then are: `(false, true)` is as they were.
pub fn lanes_of(lanes: u128) -> ([u8; 16], bool, bool) {
    let mut l = lanes.to_le_bytes();
    let (first, second) = (l.iter().any(|i| *i < 16), l.iter().any(|i| *i >= 16));
    if !first {
        l.iter_mut().for_each(|i| *i -= 16);
        return (l, true, true);
    }
    (l, false, second)
}

/// `alone`: both vectors are the same.
pub fn pattern(l: &[u8; 16], alone: bool) -> Pattern {
    let all = |want: &dyn Fn(u8) -> u8| {
        let same = |a: u8, b: u8| a == b || (alone && a & 15 == b & 15);
        (0..16).all(|i| same(l[i as usize], want(i)))
    };
    for w in [1, 2, 4, 8] {
        for high in [false, true] {
            let from = if high { 8 } else { 0 };
            if all(&|i| from + (i / w / 2) * w + i % w + (i / w % 2) * 16) {
                return if high {
                    Pattern::High(w)
                } else {
                    Pattern::Low(w)
                };
            }
        }
    }
    if all(&|i| (l[0] + i) & 31) {
        return Pattern::From(l[0]);
    }
    let whole = (0..16).all(|i| l[i] == l[i & 12] + (i as u8 & 3) && l[i & 12] & 3 == 0);
    if whole {
        let d = [l[0] / 4, l[4] / 4, l[8] / 4, l[12] / 4];
        let far = if alone { d[2] | 4 } else { d[2] };
        let end = if alone { d[3] | 4 } else { d[3] };
        if d[0] < 4 && d[1] < 4 && far >= 4 && end >= 4 {
            return Pattern::Two([d[0], d[1], far - 4, end - 4]);
        }
    }
    Pattern::Any
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(l: [u8; 16], alone: bool) -> Pattern {
        pattern(&l, alone)
    }

    #[test]
    fn patterns() {
        use Pattern::*;
        let halves = [0, 1, 2, 3, 16, 17, 18, 19, 4, 5, 6, 7, 20, 21, 22, 23];
        assert_eq!(of(halves, false), Low(4));
        let bytes = [8, 24, 9, 25, 10, 26, 11, 27, 12, 28, 13, 29, 14, 30, 15, 31];
        assert_eq!(of(bytes, false), High(1));
        let row = [5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20];
        assert_eq!(of(row, false), From(5));
        let two = [12, 13, 14, 15, 0, 1, 2, 3, 16, 17, 18, 19, 28, 29, 30, 31];
        assert_eq!(of(two, false), Two([3, 0, 0, 3]));
        let one = [12, 13, 14, 15, 0, 1, 2, 3, 0, 1, 2, 3, 12, 13, 14, 15];
        assert_eq!(of(one, true), Two([3, 0, 0, 3]));
        assert_eq!(of(one, false), Any);
        let (l, swapped, both) = lanes_of(u128::from_le_bytes([17; 16]));
        assert_eq!((l, swapped, both), ([1; 16], true, true));
    }
}
