//! Vectors of 128 bits for WebAssembly on 64-bit ARM; see `x64v.rs`, which
//! has the same functions.

use super::a64::*;
use super::asm::*;
use super::vec::*;

pub const XT: F = 6;
pub const XU: F = 7;

/// Some more numbers of instructions that are used in several places.
const NOT: u32 = 0x6E20_5800;
const AND: u32 = 0x4E20_1C00;
const BSL: u32 = 0x6E60_1C00;
const DUP: [u32; 4] = [0x4E01_0C00, 0x4E02_0C00, 0x4E04_0C00, 0x4E08_0C00];

/// The operations that are one instruction, and whether the operands change
/// places.
fn plain(op: u8) -> Option<(u32, bool)> {
    let same = |n: u32| Some((n, false));
    let turned = |n: u32| Some((n, true));
    // Those for lanes of all sizes.
    let sized = |n: u32, size: u8| n | (size as u32) << 22;
    match op {
        14 => same(0x4E00_0000),
        35 | 45 | 55 => same(sized(0x6E20_8C00, (op - 35) / 10)),
        214 => same(0x6EE0_8C00),
        37..=64 if (op - 35) % 10 >= 2 => {
            let size = (op - 35) / 10;
            match (op - 35) % 10 {
                2 => turned(sized(0x4E20_3400, size)),
                3 => turned(sized(0x6E20_3400, size)),
                4 => same(sized(0x4E20_3400, size)),
                5 => same(sized(0x6E20_3400, size)),
                6 => turned(sized(0x4E20_3C00, size)),
                7 => turned(sized(0x6E20_3C00, size)),
                8 => same(sized(0x4E20_3C00, size)),
                _ => same(sized(0x6E20_3C00, size)),
            }
        }
        216 => turned(0x4EE0_3400),
        217 => same(0x4EE0_3400),
        218 => turned(0x4EE0_3C00),
        219 => same(0x4EE0_3C00),
        65 => same(0x4E20_E400),
        67 => turned(0x6EA0_E400),
        68 => same(0x6EA0_E400),
        69 => turned(0x6E20_E400),
        70 => same(0x6E20_E400),
        71 => same(0x4E60_E400),
        73 => turned(0x6EE0_E400),
        74 => same(0x6EE0_E400),
        75 => turned(0x6E60_E400),
        76 => same(0x6E60_E400),
        78 => same(AND),
        79 => same(0x4E60_1C00),
        80 => same(0x4EA0_1C00),
        81 => same(0x6E20_1C00),
        110 => same(0x4E20_8400),
        111 => same(0x4E20_0C00),
        112 => same(0x6E20_0C00),
        113 => same(0x6E20_8400),
        114 => same(0x4E20_2C00),
        115 => same(0x6E20_2C00),
        118 => same(0x4E20_6C00),
        119 => same(0x6E20_6C00),
        120 => same(0x4E20_6400),
        121 => same(0x6E20_6400),
        123 => same(0x6E20_1400),
        130 => same(0x6E60_B400),
        142 => same(0x4E60_8400),
        143 => same(0x4E60_0C00),
        144 => same(0x6E60_0C00),
        145 => same(0x6E60_8400),
        146 => same(0x4E60_2C00),
        147 => same(0x6E60_2C00),
        149 => same(0x4E60_9C00),
        150 => same(0x4E60_6C00),
        151 => same(0x6E60_6C00),
        152 => same(0x4E60_6400),
        153 => same(0x6E60_6400),
        155 => same(0x6E60_1400),
        174 => same(0x4EA0_8400),
        177 => same(0x6EA0_8400),
        181 => same(0x4EA0_9C00),
        182 => same(0x4EA0_6C00),
        183 => same(0x6EA0_6C00),
        184 => same(0x4EA0_6400),
        185 => same(0x6EA0_6400),
        206 => same(0x4EE0_8400),
        209 => same(0x6EE0_8400),
        // Products twice as wide: of the lower or the upper lanes.
        156 | 188 | 220 => same(sized(0x0E20_C000, (op - 156) / 32)),
        157 | 189 | 221 => same(sized(0x4E20_C000, (op - 156) / 32)),
        158 | 190 | 222 => same(sized(0x2E20_C000, (op - 156) / 32)),
        159 | 191 | 223 => same(sized(0x6E20_C000, (op - 156) / 32)),
        228 => same(0x4E20_D400),
        229 => same(0x4EA0_D400),
        230 => same(0x6E20_DC00),
        231 => same(0x6E20_FC00),
        232 => same(0x4EA0_F400),
        233 => same(0x4E20_F400),
        240 => same(0x4E60_D400),
        241 => same(0x4EE0_D400),
        242 => same(0x6E60_DC00),
        243 => same(0x6E60_FC00),
        244 => same(0x4EE0_F400),
        245 => same(0x4E60_F400),
        _ => None,
    }
}

/// Those with one operand.
fn single(op: u8) -> Option<u32> {
    let sized = |n: u32| Some(n | (op as u32 - 96) / 32 << 22);
    Some(match op {
        77 => NOT,
        94 => 0x0E61_6800,
        95 => 0x0E61_7800,
        96 | 128 | 160 | 192 => return sized(0x4E20_B800),
        97 | 129 | 161 | 193 => return sized(0x6E20_B800),
        98 => 0x4E20_5800,
        103 => 0x4EA1_8800,
        104 => 0x4E21_9800,
        105 => 0x4EA1_9800,
        106 => 0x4E21_8800,
        116 => 0x4EE1_8800,
        117 => 0x4E61_9800,
        122 => 0x4EE1_9800,
        148 => 0x4E61_8800,
        124 => 0x4E20_2800,
        125 => 0x6E20_2800,
        126 => 0x4E60_2800,
        127 => 0x6E60_2800,
        135 => 0x0F08_A400,
        136 => 0x4F08_A400,
        137 => 0x2F08_A400,
        138 => 0x6F08_A400,
        167 => 0x0F10_A400,
        168 => 0x4F10_A400,
        169 => 0x2F10_A400,
        170 => 0x6F10_A400,
        199 => 0x0F20_A400,
        200 => 0x4F20_A400,
        201 => 0x2F20_A400,
        202 => 0x6F20_A400,
        224 => 0x4EA0_F800,
        225 => 0x6EA0_F800,
        227 => 0x6EA1_F800,
        236 => 0x4EE0_F800,
        237 => 0x6EE0_F800,
        239 => 0x6EE1_F800,
        248 => 0x4EA1_B800,
        249 => 0x6EA1_B800,
        250 => 0x4E21_D800,
        251 => 0x6E21_D800,
        _ => return None,
    })
}

impl Asm {
    pub fn vmov(&mut self, d: F, s: F) {
        if d != s {
            self.rrr(0x4EA0_1C00, d, s, s);
        }
    }
    pub fn vload(&mut self, d: F, b: G, off: i32) {
        self.memory(0x3DC0_0000, 4, d, b, off);
    }
    pub fn vstore(&mut self, s: F, b: G, off: i32) {
        self.memory(0x3D80_0000, 4, s, b, off);
    }
    pub fn vload_x(&mut self, d: F, b: G, i: G, off: i32) {
        self.rrr(0x8B00_0000, T0, b, i);
        self.vload(d, T0, off);
    }
    pub fn vstore_x(&mut self, s: F, b: G, i: G, off: i32) {
        self.rrr(0x8B00_0000, T0, b, i);
        self.vstore(s, T0, off);
    }
    pub fn vimm(&mut self, d: F, v: u128) {
        let (low, high) = (v as u64, (v >> 64) as u64);
        if v == 0 {
            // `movi` with 0.
            return self.rr(0x6F00_E400, d, 0);
        }
        self.imm(T0, low);
        if low == high {
            return self.rr(DUP[3], d, T0);
        }
        self.fbits(d, T0);
        if high != 0 {
            self.imm(T0, high);
            self.v_insert(3, d, 1, T0);
        }
    }
    /// Lane `i` of size `1 << size` becomes what is in `v`.
    fn v_insert(&mut self, size: u32, d: F, i: u8, v: G) {
        let place = ((i as u32) << 1 | 1) << size;
        self.rr(0x4E00_1C00 | place << 16, d, v);
    }
    /// A lane without a sign.
    fn v_lane(&mut self, size: u32, d: G, a: F, i: u8) {
        let place = ((i as u32) << 1 | 1) << size;
        let wide = if size == 3 { 1 << 30 } else { 0 };
        self.rr(0x0E00_3C00 | wide | place << 16, d, a);
    }

    pub fn has_v2(op: u8) -> bool {
        plain(op).is_some()
            || matches!(op, 36 | 46 | 56 | 66 | 72 | 215 | 101 | 102 | 107..=109)
            || matches!(op, 133 | 134 | 139..=141 | 171..=173 | 186 | 203..=205 | 213)
            || matches!(op, 234 | 235 | 246 | 247)
    }

    pub fn v2(&mut self, op: u8, d: F, a: F, b: F) {
        if let Some((code, turned)) = plain(op) {
            let (x, y) = if turned { (b, a) } else { (a, b) };
            return self.rrr(code, d, x, y);
        }
        match op {
            36 | 46 | 56 | 66 | 72 | 215 => {
                let (code, _) = plain(op - 1).expect("to compare");
                self.rrr(code, d, a, b);
                self.rr(NOT, d, d);
            }
            101 | 102 | 133 | 134 => {
                let code = match op {
                    101 => 0x0E21_4800,
                    102 => 0x2E21_2800,
                    133 => 0x0E61_4800,
                    _ => 0x2E61_2800,
                };
                self.rr(code, XT, a);
                self.rr(code | 1 << 30, XT, b);
                self.vmov(d, XT);
            }
            186 => {
                self.rrr(0x0E60_C000, XT, a, b);
                self.rrr(0x4E60_C000, XU, a, b);
                self.rrr(0x4EA0_BC00, d, XT, XU);
            }
            213 => {
                for i in 0..2 {
                    self.v_lane(3, T0, a, i);
                    self.v_lane(3, T1, b, i);
                    self.op64(Alu::Mul, T0, T0, T1);
                    self.v_insert(3, XT, i, T0);
                }
                self.vmov(d, XT);
            }
            _ => {
                // `b < a ? b : a`, or the other way round.
                debug_assert!(matches!(op, 234 | 235 | 246 | 247));
                let code = if op >= 246 { 0x6EE0_E400 } else { 0x6EA0_E400 };
                if op & 1 == 0 {
                    self.rrr(code, XT, a, b);
                } else {
                    self.rrr(code, XT, b, a);
                }
                self.rrr(BSL, XT, b, a);
                self.vmov(d, XT);
            }
        }
    }

    pub fn vshift(&mut self, op: u8, d: F, a: F, n: G) {
        let (size, kind) = ((op - 107) / 32, (op - 107) % 32);
        self.op32_imm(Alu::And, T0, n, (8 << size) - 1);
        if kind != 0 {
            self.op64(Alu::Sub, T0, ZERO, T0);
        }
        self.rr(DUP[size as usize], XT, T0);
        let code = if kind == 1 { 0x4E20_4400 } else { 0x6E20_4400 };
        self.rrr(code | (size as u32) << 22, d, a, XT);
    }

    pub fn has_v1(op: u8) -> bool {
        single(op).is_some() || matches!(op, 252..=255)
    }

    pub fn v1(&mut self, op: u8, d: F, a: F) {
        if let Some(code) = single(op) {
            return self.rr(code, d, a);
        }
        let (first, then) = match op {
            252 => (0x4EE1_B800, 0x0EA1_4800),
            253 => (0x6EE1_B800, 0x2EA1_4800),
            254 => (0x0F20_A400, 0x4E61_D800),
            _ => (0x2F20_A400, 0x6E61_D800),
        };
        self.rr(first, XT, a);
        self.rr(then, d, XT);
    }

    pub fn v_number(&mut self, op: u8, d: G, a: F) {
        let spread = |n: u64| n as u128 | (n as u128) << 64;
        match op {
            83 => {
                self.rr(0x6E30_A800, XT, a);
                self.v_lane(0, T0, XT, 0);
                self.cmp64_zero(T0);
                self.set_if(d, Cond::Ne);
            }
            99 | 131 | 163 | 195 => {
                // Whether there is one that is 0.
                self.rr(0x4E20_9800 | (op as u32 - 99) / 32 << 22, XT, a);
                self.rr(0x6E30_A800, XT, XT);
                self.v_lane(0, T0, XT, 0);
                self.cmp64_zero(T0);
                self.set_if(d, Cond::Eq);
            }
            100 => {
                self.rr(0x4F09_0400, XT, a);
                self.vimm(XU, spread(0x8040_2010_0804_0201));
                self.rrr(AND, XT, XT, XU);
                // Both halves beside each other, and all added.
                self.rrr(0x6E00_4000, XU, XT, XT);
                self.rrr(0x4E00_3800, XT, XT, XU);
                self.rr(0x4E71_B800, XT, XT);
                self.v_lane(1, d, XT, 0);
            }
            132 => {
                self.rr(0x4F11_0400, XT, a);
                self.vimm(XU, 0x0080_0040_0020_0010_0008_0004_0002_0001);
                self.rrr(AND, XT, XT, XU);
                self.rr(0x4E71_B800, XT, XT);
                self.v_lane(1, d, XT, 0);
            }
            164 => {
                self.rr(0x4F21_0400, XT, a);
                self.vimm(XU, 0x0000_0008_0000_0004_0000_0002_0000_0001);
                self.rrr(AND, XT, XT, XU);
                self.rr(0x4EB1_B800, XT, XT);
                self.v_lane(2, d, XT, 0);
            }
            _ => {
                self.v_lane(3, T0, a, 0);
                self.v_lane(3, T1, a, 1);
                self.shr64(T0, 63);
                self.shr64(T1, 63);
                self.index(d, T0, T1, 1);
            }
        }
    }

    pub fn vsplat(&mut self, op: u8, d: F, s: G) {
        self.rr(DUP[(op as usize - 15).min(3)], d, s);
    }
    pub fn vsplat_f(&mut self, double: bool, d: F, s: F) {
        self.rr(if double { 0x4E08_0400 } else { 0x4E04_0400 }, d, s);
    }

    pub fn vselect(&mut self, d: F, a: F, b: F, mask: F) {
        self.vmov(XT, mask);
        self.rrr(BSL, XT, a, b);
        self.vmov(d, XT);
    }

    pub fn vlane(&mut self, op: u8, d: G, a: F, lane: u8) {
        let size = match op {
            21 | 22 => 0,
            24 | 25 => 1,
            27 | 31 => 2,
            _ => 3,
        };
        if matches!(op, 21 | 24) {
            let place = ((lane as u32) << 1 | 1) << size;
            return self.rr(0x0E00_2C00 | place << 16, d, a);
        }
        self.v_lane(size, d, a, lane);
    }
    pub fn vput(&mut self, op: u8, d: F, a: F, lane: u8, v: G) {
        self.vmov(d, a);
        let size = match op {
            23 => 0,
            26 => 1,
            28 | 32 => 2,
            _ => 3,
        };
        self.v_insert(size, d, lane, v);
    }

    pub fn vshuffle(&mut self, d: F, a: F, b: F, lanes: u128) {
        let (l, swapped, both) = lanes_of(lanes);
        let (a, b) = match (swapped, both) {
            (true, _) => (b, b),
            (_, false) => (a, a),
            _ => (a, b),
        };
        match pattern(&l, a == b) {
            Pattern::Low(w) => self.rrr(0x4E00_3800 | w.trailing_zeros() << 22, d, a, b),
            Pattern::High(w) => self.rrr(0x4E00_7800 | w.trailing_zeros() << 22, d, a, b),
            Pattern::From(n) => {
                let (x, y) = if n < 16 { (a, b) } else { (b, a) };
                self.rrr(0x6E00_0000 | (n as u32 & 15) << 11, d, x, y);
            }
            _ if a == b => {
                self.vimm(XT, u128::from_le_bytes(l.map(|i| i & 15)));
                self.rrr(0x4E00_0000, d, a, XT);
            }
            _ => {
                // The two have to be neighbours.
                self.vimm(XT, u128::from_le_bytes(l));
                self.vmov(X0, a);
                self.vmov(X1, b);
                self.rrr(0x4E00_2000, d, X0, XT);
            }
        }
    }

    pub fn vdot(&mut self, d: F, a: F, b: F) {
        self.rrr(0x0E20_C000, XT, a, b);
        self.rrr(0x4E20_C000, XU, a, b);
        self.rrr(0x4E60_BC00, d, XT, XU);
    }
}
