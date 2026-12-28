//! Vectors of 128 bits for WebAssembly on x86-64, by the numbers its
//! instructions have after 0xfd. `a64v.rs` has the same functions, and
//! `wasm/simd.rs` says what each of them gives.
//!
//! What is read may be in X0 (the first) or X1 (the second), and the result
//! may go anywhere. X0, X1, XT, XU and S0 are free to use.

use super::asm::*;
use super::vec::*;
use super::x64::*;

/// Two more registers for what is under way.
pub const XT: F = 14;
pub const XU: F = 15;

/// The operations that are one instruction: what goes before it, and what is
/// after 0x0F; those from 0x3800 on have one more byte.
fn plain(op: u8) -> Option<(u8, u16)> {
    Some(match op {
        35 => (0x66, 0x74),
        45 => (0x66, 0x75),
        55 => (0x66, 0x76),
        214 => (0x66, 0x3829),
        39 => (0x66, 0x64),
        49 => (0x66, 0x65),
        59 => (0x66, 0x66),
        217 => (0x66, 0x3837),
        78 => (0x66, 0xDB),
        80 => (0x66, 0xEB),
        81 => (0x66, 0xEF),
        101 => (0x66, 0x63),
        102 => (0x66, 0x67),
        133 => (0x66, 0x6B),
        134 => (0x66, 0x382B),
        110 => (0x66, 0xFC),
        111 => (0x66, 0xEC),
        112 => (0x66, 0xDC),
        113 => (0x66, 0xF8),
        114 => (0x66, 0xE8),
        115 => (0x66, 0xD8),
        118 => (0x66, 0x3838),
        119 => (0x66, 0xDA),
        120 => (0x66, 0x383C),
        121 => (0x66, 0xDE),
        123 => (0x66, 0xE0),
        142 => (0x66, 0xFD),
        143 => (0x66, 0xED),
        144 => (0x66, 0xDD),
        145 => (0x66, 0xF9),
        146 => (0x66, 0xE9),
        147 => (0x66, 0xD9),
        149 => (0x66, 0xD5),
        150 => (0x66, 0xEA),
        151 => (0x66, 0x383A),
        152 => (0x66, 0xEE),
        153 => (0x66, 0x383E),
        155 => (0x66, 0xE3),
        174 => (0x66, 0xFE),
        177 => (0x66, 0xFA),
        181 => (0x66, 0x3840),
        182 => (0x66, 0x3839),
        183 => (0x66, 0x383B),
        184 => (0x66, 0x383D),
        185 => (0x66, 0x383F),
        186 => (0x66, 0xF5),
        206 => (0x66, 0xD4),
        209 => (0x66, 0xFB),
        228 => (0, 0x58),
        229 => (0, 0x5C),
        230 => (0, 0x59),
        231 => (0, 0x5E),
        240 => (0x66, 0x58),
        241 => (0x66, 0x5C),
        242 => (0x66, 0x59),
        243 => (0x66, 0x5E),
        _ => return None,
    })
}

/// Which instruction makes lanes twice as wide, with a sign and without.
const WIDER: [(u16, u16); 3] = [(0x3820, 0x3830), (0x3823, 0x3833), (0x3825, 0x3835)];

impl Asm {
    fn v(&mut self, (pre, op): (u8, u16), d: F, s: F) {
        let byte = op as u8;
        if op >= 0x3800 {
            self.rr(pre, false, &[0x0F, 0x38, byte], d, s, false);
        } else {
            self.rr(pre, false, &[0x0F, byte], d, s, false);
        }
    }
    /// `d = d op s`, for whole numbers.
    fn vi(&mut self, op: u16, d: F, s: F) {
        self.v((0x66, op), d, s);
    }
    /// The same with a number at the end.
    fn v_by(&mut self, how: (u8, u16), d: F, s: F, by: u8) {
        self.v(how, d, s);
        self.byte(by);
    }
    /// Shift all lanes: `op` and which of its kinds.
    fn v_shift(&mut self, op: u8, kind: u8, d: F, by: u8) {
        self.rr(0x66, false, &[0x0F, op], kind, d, false);
        self.byte(by);
    }
    /// Shift lanes of 64 bits right, or left.
    fn v_right64(&mut self, d: F, by: u8) {
        self.v_shift(0x73, 2, d, by);
    }

    pub fn vmov(&mut self, d: F, s: F) {
        if d != s {
            self.v((0x66, 0x6F), d, s);
        }
    }
    pub fn vload(&mut self, d: F, b: G, off: i32) {
        self.rm(0xF3, false, &[0x0F, 0x6F], d, b, off, false);
    }
    pub fn vstore(&mut self, s: F, b: G, off: i32) {
        self.rm(0xF3, false, &[0x0F, 0x7F], s, b, off, false);
    }
    pub fn vload_x(&mut self, d: F, b: G, i: G, off: i32) {
        self.rx(0xF3, false, &[0x0F, 0x6F], d, b, i, off, false);
    }
    pub fn vstore_x(&mut self, s: F, b: G, i: G, off: i32) {
        self.rx(0xF3, false, &[0x0F, 0x7F], s, b, i, off, false);
    }
    pub fn vimm(&mut self, d: F, v: u128) {
        let (low, high) = (v as u64, (v >> 64) as u64);
        if v == 0 {
            return self.vi(0xEF, d, d);
        }
        if v == !0 {
            return self.vi(0x76, d, d);
        }
        self.imm(S0, low);
        self.fbits(d, S0);
        if low == high {
            self.vi(0x6C, d, d);
        } else if high != 0 {
            self.imm(S0, high);
            // `pinsrq`
            self.rr(0x66, true, &[0x0F, 0x3A, 0x22], d, S0, false);
            self.byte(1);
        }
    }

    /// `d = a op b`, if that is one instruction. `b` isn't X0.
    fn v_two(&mut self, how: (u8, u16), d: F, a: F, b: F) {
        debug_assert!(b != X0);
        if d == b && d != a {
            self.vmov(X0, a);
            self.v(how, X0, b);
            return self.vmov(d, X0);
        }
        self.vmov(d, a);
        self.v(how, d, b);
    }
    /// Compare fractions: 0 is equal, 1 less, 2 less or equal, 4 not equal.
    fn v_compare(&mut self, double: bool, rel: u8, d: F, a: F, b: F) {
        let how = (if double { 0x66 } else { 0 }, 0xC2);
        self.vmov(XT, a);
        self.v_by(how, XT, b, rel);
        self.vmov(d, XT);
    }
    fn v_not(&mut self, d: F) {
        self.vi(0x76, XU, XU);
        self.vi(0xEF, d, XU);
    }

    pub fn has_v2(op: u8) -> bool {
        plain(op).is_some()
            || matches!(op, 14 | 36..=76 | 79 | 107..=109 | 130 | 139..=141 | 156..=159)
            || matches!(op, 171..=173 | 188..=191 | 203..=205 | 213 | 215..=223)
            || matches!(op, 232..=235 | 244..=247)
    }

    pub fn v2(&mut self, op: u8, d: F, a: F, b: F) {
        if let Some(how) = plain(op) {
            return self.v_two(how, d, a, b);
        }
        match op {
            // Not equal, less, and not greater and not less, with a sign.
            36 | 46 | 56 | 215 => {
                self.vmov(XT, a);
                self.v(plain(op - 1).expect("to compare"), XT, b);
                self.v_not(XT);
                self.vmov(d, XT);
            }
            37 | 47 | 57 | 216 | 43 | 53 | 63 | 219 | 41 | 51 | 61 | 218 => {
                let more = [39, 49, 59, 217][match op {
                    37 | 41 | 43 => 0,
                    47 | 51 | 53 => 1,
                    57 | 61 | 63 => 2,
                    _ => 3,
                }];
                // `a <= b` is not `a > b`.
                let greater = matches!(op, 41 | 51 | 61 | 218);
                let (x, y) = if greater { (a, b) } else { (b, a) };
                self.vmov(XT, x);
                self.v(plain(more).expect("to compare"), XT, y);
                if !matches!(op, 37 | 47 | 57 | 216) {
                    self.v_not(XT);
                }
                self.vmov(d, XT);
            }
            // Without a sign: whether the smaller or larger one is `a`.
            38 | 40 | 42 | 44 | 48 | 50 | 52 | 54 | 58 | 60 | 62 | 64 => {
                let (row, k) = ((op - 38) / 10, (op - 38) % 10);
                let (least, most, same) =
                    [(119, 121, 35), (151, 153, 45), (183, 185, 55)][row as usize];
                // Less: not (a >= b). Greater: not (a <= b).
                let pick = if matches!(k, 0 | 6) { most } else { least };
                self.vmov(XT, a);
                self.v(plain(pick).expect("to choose"), XT, b);
                self.v(plain(same).expect("to compare"), XT, a);
                if k < 4 {
                    self.v_not(XT);
                }
                self.vmov(d, XT);
            }
            65..=76 => {
                let double = op >= 71;
                match (op - 65) % 6 {
                    0 => self.v_compare(double, 0, d, a, b),
                    1 => self.v_compare(double, 4, d, a, b),
                    2 => self.v_compare(double, 1, d, a, b),
                    3 => self.v_compare(double, 1, d, b, a),
                    4 => self.v_compare(double, 2, d, a, b),
                    _ => self.v_compare(double, 2, d, b, a),
                }
            }
            79 => {
                self.vmov(XT, b);
                self.vi(0xDF, XT, a);
                self.vmov(d, XT);
            }
            // Lanes by number: those too large get a number that gives 0.
            14 => {
                self.vimm(XT, u128::from_le_bytes([0x70; 16]));
                self.vi(0xDC, XT, b);
                self.vmov(X0, a);
                self.vi(0x3800, X0, XT);
                self.vmov(d, X0);
            }
            130 => {
                self.vimm(
                    XT,
                    u128::from_le_bytes([0x00, 0x80].repeat(8).try_into().expect("16")),
                );
                self.vmov(XU, a);
                self.vi(0x380B, XU, b);
                self.vi(0x75, XT, XU);
                self.vi(0xEF, XU, XT);
                self.vmov(d, XU);
            }
            156..=159 | 188..=191 | 220..=223 => {
                let (size, k) = match op {
                    156..=159 => (0, op - 156),
                    188..=191 => (1, op - 188),
                    _ => (2, op - 220),
                };
                let signed = k < 2;
                self.v_wider(size, signed, k & 1 != 0, XU, b);
                self.v_wider(size, signed, k & 1 != 0, XT, a);
                match (size, signed) {
                    (0, _) => self.vi(0xD5, XT, XU),
                    (1, _) => self.vi(0x3840, XT, XU),
                    (_, true) => self.vi(0x3828, XT, XU),
                    _ => self.vi(0xF4, XT, XU),
                }
                self.vmov(d, XT);
            }
            213 => {
                self.vmov(XT, a);
                self.v_right64(XT, 32);
                self.vi(0xF4, XT, b);
                self.vmov(XU, b);
                self.v_right64(XU, 32);
                self.vi(0xF4, XU, a);
                self.vi(0xD4, XT, XU);
                self.v_shift(0x73, 6, XT, 32);
                self.vmov(X0, a);
                self.vi(0xF4, X0, b);
                self.vi(0xD4, X0, XT);
                self.vmov(d, X0);
            }
            // The smallest and largest, where NaN counts and -0 is below 0.
            232 | 244 | 233 | 245 => {
                let double = op >= 244;
                let max = op & 1 != 0;
                let pre = if double { 0x66 } else { 0 };
                let how = (pre, if max { 0x5F } else { 0x5D });
                self.vmov(XT, if max { b } else { a });
                self.v(how, XT, if max { a } else { b });
                self.vmov(XU, if max { a } else { b });
                self.v(how, XU, if max { b } else { a });
                if max {
                    self.vi(0xEF, XU, XT);
                    self.vi(0xEB, XT, XU);
                    self.v((pre, 0x5C), XT, XU);
                    self.v_by((pre, 0xC2), XU, XT, 3);
                } else {
                    self.vi(0xEB, XT, XU);
                    self.vmov(XU, XT);
                    self.v_by((pre, 0xC2), XU, XU, 3);
                    self.vi(0xEB, XT, XU);
                }
                // Every NaN becomes the usual one.
                if double {
                    self.v_right64(XU, 13);
                } else {
                    self.v_shift(0x72, 2, XU, 10);
                }
                self.vi(0xDF, XU, XT);
                self.vmov(d, XU);
            }
            _ => {
                // The simple ones, as the processor has them, but turned
                // round.
                let how = (
                    if op >= 246 { 0x66 } else { 0 },
                    if op & 1 != 0 { 0x5F } else { 0x5D },
                );
                self.vmov(XT, b);
                self.v(how, XT, a);
                self.vmov(d, XT);
            }
        }
    }

    /// The lower or upper lanes, twice as wide. `d` isn't X0 or X1.
    fn v_wider(&mut self, size: usize, signed: bool, high: bool, d: F, s: F) {
        let (with, without) = WIDER[size];
        let op = if signed { with } else { without };
        if high {
            self.v_by((0x66, 0x70), d, s, 0xEE);
            self.vi(op, d, d);
        } else {
            self.vi(op, d, s);
        }
    }

    /// Shift every lane by the same number, which is in `n`.
    pub fn vshift(&mut self, op: u8, d: F, a: F, n: G) {
        let bits: i32 = match op {
            107..=109 => 7,
            139..=141 => 15,
            171..=173 => 31,
            _ => 63,
        };
        self.op32_imm(Alu::And, S0, n, bits);
        let one = match op {
            139 => 0xF1,
            140 => 0xE1,
            141 => 0xD1,
            171 => 0xF2,
            172 => 0xE2,
            173 => 0xD2,
            203 => 0xF3,
            205 => 0xD3,
            _ => 0,
        };
        if one != 0 {
            self.fbits(XT, S0);
            self.vmov(X0, a);
            self.vi(one, X0, XT);
            return self.vmov(d, X0);
        }
        if op == 204 {
            // The sign is put in after.
            self.fbits(XT, S0);
            self.vmov(X0, a);
            self.vi(0xD3, X0, XT);
            self.vimm(XU, 1 << 63 | 1 << 127);
            self.vi(0xD3, XU, XT);
            self.vi(0xEF, X0, XU);
            self.vi(0xFB, X0, XU);
            return self.vmov(d, X0);
        }
        if op == 108 {
            // As the upper halves of 16 bits.
            self.op32_imm(Alu::Add, S0, S0, 8);
            self.fbits(XT, S0);
            self.vmov(XU, a);
            self.vi(0x68, XU, XU);
            self.vi(0xE1, XU, XT);
            self.vmov(X0, a);
            self.vi(0x60, X0, X0);
            self.vi(0xE1, X0, XT);
            self.vi(0x63, X0, XU);
            return self.vmov(d, X0);
        }
        // 16 bits at a time, without what comes from the byte beside.
        self.fbits(XT, S0);
        self.op32_imm(Alu::Add, S0, S0, 8);
        self.vi(0x76, XU, XU);
        self.vmov(X0, a);
        if op == 109 {
            self.vi(0xD1, X0, XT);
        }
        self.fbits(X1, S0);
        self.vi(0xD1, XU, X1);
        self.vi(0x67, XU, XU);
        self.vi(0xDB, X0, XU);
        if op == 107 {
            self.vi(0xF1, X0, XT);
        }
        self.vmov(d, X0);
    }

    pub fn has_v1(op: u8) -> bool {
        !matches!(op, 83 | 99 | 100 | 131 | 132 | 163 | 164 | 195 | 196) && op >= 21
    }

    pub fn v1(&mut self, op: u8, d: F, a: F) {
        let pre = |double: bool| if double { 0x66 } else { 0 };
        match op {
            77 => {
                self.vi(0x76, XT, XT);
                self.vi(0xEF, XT, a);
                self.vmov(d, XT);
            }
            94 => self.v((0x66, 0x5A), d, a),
            95 => self.v((0, 0x5A), d, a),
            96 => self.vi(0x381C, d, a),
            128 => self.vi(0x381D, d, a),
            160 => self.vi(0x381E, d, a),
            192 => {
                self.v_by((0x66, 0x70), XT, a, 0xF5);
                self.v_shift(0x72, 4, XT, 31);
                self.vmov(X0, a);
                self.vi(0xEF, X0, XT);
                self.vi(0xFB, X0, XT);
                self.vmov(d, X0);
            }
            97 | 129 | 161 | 193 => {
                self.vi(0xEF, XT, XT);
                self.vi([0xF8, 0xF9, 0xFA, 0xFB][(op as usize - 97) / 32], XT, a);
                self.vmov(d, XT);
            }
            98 => {
                // How many bits each half of a byte has is in a table.
                self.vimm(XT, u128::from_le_bytes([15; 16]));
                self.vmov(X1, a);
                self.vmov(X0, a);
                self.v_shift(0x71, 2, X0, 4);
                self.vi(0xDB, X1, XT);
                self.vi(0xDB, X0, XT);
                let table = std::array::from_fn(|i| i.count_ones() as u8);
                self.vimm(XT, u128::from_le_bytes(table));
                self.vmov(XU, XT);
                self.vi(0x3800, XT, X0);
                self.vi(0x3800, XU, X1);
                self.vi(0xFC, XT, XU);
                self.vmov(d, XT);
            }
            103..=106 | 116 | 117 | 122 | 148 => {
                let (double, how) = match op {
                    103..=106 => (false, op - 103),
                    116 | 117 => (true, op - 116),
                    122 => (true, 2),
                    _ => (true, 3),
                };
                let n = if double { 0x09 } else { 0x08 };
                self.rr(0x66, false, &[0x0F, 0x3A, n], d, a, false);
                self.byte([10, 9, 11, 8][how as usize]);
            }
            124 => {
                self.vi(0x76, XT, XT);
                self.vi(0x381C, XT, XT);
                self.vi(0x3804, XT, a);
                self.vmov(d, XT);
            }
            125 => {
                self.vi(0x76, XT, XT);
                self.vi(0x381C, XT, XT);
                self.vmov(XU, a);
                self.vi(0x3804, XU, XT);
                self.vmov(d, XU);
            }
            126 => {
                self.vi(0x76, XT, XT);
                self.v_shift(0x71, 2, XT, 15);
                self.vi(0xF5, XT, a);
                self.vmov(d, XT);
            }
            127 => {
                self.vmov(XT, a);
                self.v_shift(0x72, 2, XT, 16);
                self.vmov(X0, a);
                self.v_shift(0x72, 6, X0, 16);
                self.v_shift(0x72, 2, X0, 16);
                self.vi(0xFE, X0, XT);
                self.vmov(d, X0);
            }
            135..=138 | 167..=170 | 199..=202 => {
                let (size, k) = ((op as usize - 135) / 32, (op - 135) % 32);
                self.v_wider(size, k < 2, k & 1 != 0, XT, a);
                self.vmov(d, XT);
            }
            224 | 236 | 225 | 237 => {
                let double = op >= 236;
                self.vi(0x76, XT, XT);
                let shift = if double { 0x73 } else { 0x72 };
                if op & 1 == 0 {
                    self.v_shift(shift, 2, XT, 1);
                    self.vi(0xDB, XT, a);
                } else {
                    self.v_shift(shift, 6, XT, if double { 63 } else { 31 });
                    self.vi(0xEF, XT, a);
                }
                self.vmov(d, XT);
            }
            227 | 239 => self.v((pre(op == 239), 0x51), d, a),
            248 => {
                // NaN becomes 0, and what is too large the largest.
                self.vmov(XT, a);
                self.v_by((0, 0xC2), XT, XT, 0);
                self.vmov(X0, a);
                self.vi(0xDB, X0, XT);
                self.vi(0xEF, XT, X0);
                self.v((0xF3, 0x5B), X0, X0);
                self.vi(0xDB, XT, X0);
                self.v_shift(0x72, 4, XT, 31);
                self.vi(0xEF, X0, XT);
                self.vmov(d, X0);
            }
            249 => {
                // In two parts: up to 2^31, and what is above.
                self.vi(0xEF, XT, XT);
                self.vmov(X0, a);
                self.v((0, 0x5F), X0, XT);
                self.vi(0x76, XT, XT);
                self.v_shift(0x72, 2, XT, 1);
                self.v((0, 0x5B), XT, XT);
                self.vmov(XU, X0);
                self.v((0, 0x5C), XU, XT);
                self.v_by((0, 0xC2), XT, XU, 2);
                self.v((0xF3, 0x5B), XU, XU);
                self.vi(0xEF, XU, XT);
                self.vi(0xEF, XT, XT);
                self.vi(0x383D, XU, XT);
                self.v((0xF3, 0x5B), X0, X0);
                self.vi(0xFE, X0, XU);
                self.vmov(d, X0);
            }
            250 => self.v((0, 0x5B), d, a),
            251 => {
                // The lower 16 bits, and half of the rest, are exact.
                self.vmov(XT, a);
                self.v_shift(0x72, 6, XT, 16);
                self.v_shift(0x72, 2, XT, 16);
                self.vmov(X0, a);
                self.vi(0xFA, X0, XT);
                self.v((0, 0x5B), XT, XT);
                self.v_shift(0x72, 2, X0, 1);
                self.v((0, 0x5B), X0, X0);
                self.v((0, 0x58), X0, X0);
                self.v((0, 0x58), X0, XT);
                self.vmov(d, X0);
            }
            252 => {
                self.vmov(XT, a);
                self.v_by((0x66, 0xC2), XT, XT, 0);
                let most = (i32::MAX as f64).to_bits() as u128;
                self.vimm(XU, most | most << 64);
                self.vi(0xDB, XT, XU);
                self.vmov(X0, a);
                self.v((0x66, 0x5D), X0, XT);
                self.v((0x66, 0xE6), X0, X0);
                self.vmov(d, X0);
            }
            253 => {
                self.vi(0xEF, XT, XT);
                self.vmov(X0, a);
                self.v((0x66, 0x5F), X0, XT);
                let most = (u32::MAX as f64).to_bits() as u128;
                self.vimm(XU, most | most << 64);
                self.v((0x66, 0x5D), X0, XU);
                self.rr(0x66, false, &[0x0F, 0x3A, 0x09], X0, X0, false);
                self.byte(11);
                // With 2^52 added, the lower half is the number.
                let far = ((1u64 << 52) as f64).to_bits() as u128;
                self.vimm(XU, far | far << 64);
                self.v((0x66, 0x58), X0, XU);
                self.v_by((0, 0xC6), X0, XT, 0x88);
                self.vmov(d, X0);
            }
            254 => self.v((0xF3, 0xE6), d, a),
            _ => {
                debug_assert_eq!(op, 255);
                self.vimm(XT, 0x4330_0000 | 0x4330_0000 << 32);
                self.vmov(X0, a);
                self.vi(0x62, X0, XT);
                let far = ((1u64 << 52) as f64).to_bits() as u128;
                self.vimm(XT, far | far << 64);
                self.v((0x66, 0x5C), X0, XT);
                self.vmov(d, X0);
            }
        }
    }

    /// Whether any lane is not 0, all are, or a bit for the sign of each.
    pub fn v_number(&mut self, op: u8, d: G, a: F) {
        match op {
            83 => {
                self.vi(0x3817, a, a);
                self.set_if(d, Cond::Ne);
            }
            99 | 131 | 163 | 195 => {
                self.vi(0xEF, XT, XT);
                self.vi([0x74, 0x75, 0x76, 0x3829][(op as usize - 99) / 32], XT, a);
                self.vi(0x3817, XT, XT);
                self.set_if(d, Cond::Eq);
            }
            100 => self.v((0x66, 0xD7), d, a),
            132 => {
                self.vi(0xEF, XT, XT);
                self.vmov(XU, a);
                self.vi(0x63, XU, XT);
                self.v((0x66, 0xD7), d, XU);
            }
            164 => self.v((0, 0x50), d, a),
            _ => self.v((0x66, 0x50), d, a),
        }
    }

    /// Every lane the same number.
    pub fn vsplat(&mut self, op: u8, d: F, s: G) {
        self.fbits(d, s);
        self.v_spread(op, d);
    }
    /// The same for a fraction.
    pub fn vsplat_f(&mut self, double: bool, d: F, s: F) {
        self.vmov(d, s);
        self.v_spread(if double { 20 } else { 19 }, d);
    }
    fn v_spread(&mut self, op: u8, d: F) {
        match op {
            15 => {
                self.vi(0xEF, XT, XT);
                self.vi(0x3800, d, XT);
            }
            16 => {
                self.v_by((0xF2, 0x70), d, d, 0);
                self.vi(0x6C, d, d);
            }
            17 | 19 => self.v_by((0x66, 0x70), d, d, 0),
            _ => self.vi(0x6C, d, d),
        }
    }

    /// Bits of `a` where `mask` has them, else of `b`. `mask` may be XU.
    pub fn vselect(&mut self, d: F, a: F, b: F, mask: F) {
        self.vmov(XT, a);
        self.vi(0xEF, XT, b);
        self.vi(0xDB, XT, mask);
        self.vi(0xEF, XT, b);
        self.vmov(d, XT);
    }

    /// One lane as a number.
    pub fn vlane(&mut self, op: u8, d: G, a: F, lane: u8) {
        let (w, n) = match op {
            21 | 22 => (false, 0x14),
            24 | 25 => (false, 0x15),
            27 | 31 => (false, 0x16),
            _ => (true, 0x16),
        };
        self.rr(0x66, w, &[0x0F, 0x3A, n], a, d, false);
        self.byte(lane);
        match op {
            21 => self.extend(false, 8, d, d),
            24 => self.extend(false, 16, d, d),
            _ => {}
        }
    }
    /// The vector with one lane replaced.
    pub fn vput(&mut self, op: u8, d: F, a: F, lane: u8, v: G) {
        self.vmov(d, a);
        match op {
            23 => self.rr(0x66, false, &[0x0F, 0x3A, 0x20], d, v, false),
            26 => self.rr(0x66, false, &[0x0F, 0xC4], d, v, false),
            28 | 32 => self.rr(0x66, false, &[0x0F, 0x3A, 0x22], d, v, false),
            _ => self.rr(0x66, true, &[0x0F, 0x3A, 0x22], d, v, false),
        }
        self.byte(lane);
    }

    pub fn vshuffle(&mut self, d: F, a: F, b: F, lanes: u128) {
        let (l, swapped, both) = lanes_of(lanes);
        let (a, b) = match (swapped, both) {
            (true, _) => (b, b),
            (_, false) => (a, a),
            _ => (a, b),
        };
        let alone = a == b;
        match pattern(&l, alone) {
            Pattern::Low(w) | Pattern::High(w) => {
                let k = w.trailing_zeros() as usize;
                let low = [0x60, 0x61, 0x62, 0x6C][k];
                let high = [0x68, 0x69, 0x6A, 0x6D][k];
                let is_low = matches!(pattern(&l, alone), Pattern::Low(_));
                self.vmov(XT, a);
                self.vi(if is_low { low } else { high }, XT, b);
                self.vmov(d, XT);
            }
            Pattern::From(n) => {
                let (x, y) = if n < 16 { (a, b) } else { (b, a) };
                self.vmov(XT, y);
                self.rr(0x66, false, &[0x0F, 0x3A, 0x0F], XT, x, false);
                self.byte(n & 15);
                self.vmov(d, XT);
            }
            Pattern::Two(n) => {
                let by = n[0] | n[1] << 2 | n[2] << 4 | n[3] << 6;
                if alone {
                    return self.v_by((0x66, 0x70), d, a, by);
                }
                self.vmov(XT, a);
                self.v_by((0, 0xC6), XT, b, by);
                self.vmov(d, XT);
            }
            Pattern::Any => {
                let pick = |from: u8| l.map(|i| if i & 16 == from { i & 15 } else { 0x80 });
                if alone {
                    self.vimm(XU, u128::from_le_bytes(l.map(|i| i & 15)));
                    self.vmov(XT, a);
                    self.vi(0x3800, XT, XU);
                    return self.vmov(d, XT);
                }
                self.vimm(XU, u128::from_le_bytes(pick(0)));
                self.vmov(XT, a);
                self.vi(0x3800, XT, XU);
                self.vimm(XU, u128::from_le_bytes(pick(16)));
                self.vmov(X0, b);
                self.vi(0x3800, X0, XU);
                self.vi(0xEB, XT, X0);
                self.vmov(d, XT);
            }
        }
    }

    /// Products of bytes with a sign, two beside each other added.
    pub fn vdot(&mut self, d: F, a: F, b: F) {
        self.v_wider(0, true, true, XU, a);
        self.v_wider(0, true, true, XT, b);
        self.vi(0xD5, XU, XT);
        self.v_wider(0, true, false, XT, b);
        self.vi(0x3820, X0, a);
        self.vi(0xD5, X0, XT);
        self.vi(0x3801, X0, XU);
        self.vmov(d, X0);
    }
}
