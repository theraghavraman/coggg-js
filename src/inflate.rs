//! Reads what was made small with "deflate" (RFC 1951), for the data that is
//! part of the engine.

/// Several texts in one, each under its name.
pub struct Pack {
    bytes: &'static [u8],
    /// Name, where it begins, and how long it is, small and large.
    index: Vec<(&'static str, usize, usize, usize)>,
    /// The first of them may help with the others.
    help: Vec<u8>,
}

impl Pack {
    pub fn new(bytes: &'static [u8], help: Option<&str>) -> Pack {
        let n = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
        let head = std::str::from_utf8(&bytes[4..4 + n]).unwrap_or_default();
        let mut at = 4 + n;
        let mut index = Vec::new();
        for line in head.lines() {
            let mut w = line.split(' ');
            let name = w.next().unwrap_or_default();
            let mut size = || w.next().and_then(|x| x.parse().ok()).unwrap_or(0);
            let (small, large) = (size(), size());
            index.push((name, at, small, large));
            at += small;
        }
        let mut p = Pack {
            bytes,
            index,
            help: Vec::new(),
        };
        if let Some(h) = help {
            p.help = p.get(h).unwrap_or_default();
        }
        p
    }

    pub fn get(&self, name: &str) -> Option<Vec<u8>> {
        let i = self.index.iter().position(|x| x.0 == name)?;
        let (_, at, small, large) = self.index[i];
        let bytes = &self.bytes[at..at + small];
        let help = if i > 0 { &self.help[..] } else { &[] };
        let help = &help[help.len().saturating_sub(32768)..];
        inflate(bytes, help, large)
    }
}

struct Bits<'a> {
    bytes: &'a [u8],
    at: usize,
    have: u32,
    n: u32,
}

impl Bits<'_> {
    fn take(&mut self, n: u32) -> Option<u32> {
        while self.n < n {
            self.have |= (*self.bytes.get(self.at)? as u32) << self.n;
            self.at += 1;
            self.n += 8;
        }
        let v = self.have & ((1u32 << n) - 1);
        self.have >>= n;
        self.n -= n;
        Some(v)
    }
}

/// How many codes there are of each length, and what they stand for.
struct Codes {
    count: [u16; 16],
    what: Vec<u16>,
}

impl Codes {
    fn new(lengths: &[u8]) -> Codes {
        let mut count = [0u16; 16];
        for l in lengths {
            count[*l as usize] += 1;
        }
        count[0] = 0;
        let mut at = [0usize; 16];
        for i in 1..16 {
            at[i] = at[i - 1] + count[i - 1] as usize;
        }
        let mut what = vec![0; lengths.len()];
        for (i, l) in lengths.iter().enumerate() {
            if *l > 0 {
                what[at[*l as usize]] = i as u16;
                at[*l as usize] += 1;
            }
        }
        Codes { count, what }
    }

    fn read(&self, b: &mut Bits) -> Option<u16> {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for n in &self.count[1..] {
            code |= b.take(1)? as i32;
            let n = *n as i32;
            if code - n < first {
                return self.what.get((index + code - first) as usize).copied();
            }
            index += n;
            first = (first + n) << 1;
            code <<= 1;
        }
        None
    }
}

const LENGTHS: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LENGTH_BITS: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

fn inflate(bytes: &[u8], help: &[u8], size: usize) -> Option<Vec<u8>> {
    let mut b = Bits {
        bytes,
        at: 0,
        have: 0,
        n: 0,
    };
    let mut out = Vec::with_capacity(help.len() + size);
    out.extend_from_slice(help);
    loop {
        let last = b.take(1)? == 1;
        let (codes, far) = match b.take(2)? {
            0 => {
                (b.have, b.n) = (0, 0);
                let n = u16::from_le_bytes([*bytes.get(b.at)?, *bytes.get(b.at + 1)?]) as usize;
                out.extend_from_slice(bytes.get(b.at + 4..b.at + 4 + n)?);
                b.at += 4 + n;
                if last {
                    break;
                }
                continue;
            }
            1 => {
                let mut l = [8u8; 288];
                l[144..256].fill(9);
                l[256..280].fill(7);
                (Codes::new(&l), Codes::new(&[5; 30]))
            }
            2 => {
                let (n, d) = (b.take(5)? as usize + 257, b.take(5)? as usize + 1);
                let c = b.take(4)? as usize + 4;
                let mut l = [0u8; 19];
                for i in &ORDER[..c] {
                    l[*i] = b.take(3)? as u8;
                }
                let small = Codes::new(&l);
                let mut l: Vec<u8> = Vec::new();
                while l.len() < n + d {
                    let (v, times) = match small.read(&mut b)? {
                        16 => (*l.last()?, 3 + b.take(2)?),
                        17 => (0, 3 + b.take(3)?),
                        18 => (0, 11 + b.take(7)?),
                        v => (v as u8, 1),
                    };
                    l.extend(std::iter::repeat_n(v, times as usize));
                }
                (Codes::new(&l[..n]), Codes::new(l.get(n..n + d)?))
            }
            _ => return None,
        };
        loop {
            match codes.read(&mut b)? {
                c @ 0..=255 => out.push(c as u8),
                256 => break,
                c => {
                    let i = c as usize - 257;
                    let n = *LENGTHS.get(i)? as usize + b.take(LENGTH_BITS[i] as u32)? as usize;
                    let d = far.read(&mut b)? as u32;
                    let more = (d / 2).saturating_sub(1);
                    let back = if d < 2 {
                        d + 1
                    } else {
                        ((2 + d % 2) << more) + 1
                    };
                    let back = (back + b.take(more)?) as usize;
                    let from = out.len().checked_sub(back)?;
                    for i in from..from + n {
                        out.push(out[i]);
                    }
                }
            }
        }
        if last {
            break;
        }
    }
    out.drain(..help.len());
    (out.len() == size).then_some(out)
}
