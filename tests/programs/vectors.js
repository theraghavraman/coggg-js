// Every operation on WebAssembly's vectors, many times with odd numbers, so
// that it is machine code. For each it prints a number made of all results.

const leb = (n) => { const o = []; do { let b = n & 127; n >>>= 7; if (n) b |= 128; o.push(b); } while (n); return o; };
const part = (id, body) => [id, ...leb(body.length), ...body];
const list = (all) => [...leb(all.length), ...all.flat()];
const [I32, V128] = [0x7f, 0x7b];
const op = (n) => [0xfd, ...leb(n)];
const get = (i) => [0x20, i], set = (i) => [0x21, i];

// Goes over the memory as often as it is told: reads three vectors as the
// locals 1 to 3 and a number as 4, does `body`, and writes what it leaves. The
// address is 5. In 6 and 7 are vectors that must stay as they are meanwhile.
const load = (off) => [...get(5), ...op(0), 4, ...leb(off)];
function make(body, result) {
  const store = result === V128 ? [...op(11), 4, 48] : [0x36, 2, 48];
  return [
    ...list([[3, V128], [2, I32], [2, V128]]),
    0x03, 0x40,
    ...load(0), ...set(1), ...load(16), ...set(2), ...load(32), ...set(3),
    ...get(5), 0x28, 2, 32, ...set(4),
    ...get(1), ...get(6), ...op(81), ...set(6),
    ...get(5), ...body, ...store,
    ...load(16), ...get(7), ...op(110), ...set(7),
    ...get(5), 0x41, ...sleb(64), 0x6a, ...set(5),
    ...get(0), 0x41, 1, 0x6b, 0x22, 0, 0x0d, 0, 0x0b,
    ...get(5), ...get(6), ...get(7), ...op(81), ...op(11), 4, 0, 0x0b,
  ];
}
const sleb = (n) => { const o = []; for (;;) { const b = n & 127; n >>= 7; if ((n === 0 && !(b & 64)) || (n === -1 && b & 64)) { o.push(b); return o; } o.push(b | 128); } };

const ops = [];
const one = (n, r = V128) => ops.push([`${n}`, [...get(1), ...op(n)], r]);
const two = (n) => ops.push([`${n}`, [...get(1), ...get(2), ...op(n)], V128]);
for (const n of [77, 94, 95, 96, 97, 98, 103, 104, 105, 106, 116, 117, 122, 148, 124, 125, 126, 127, 128, 129, 135, 136, 137, 138, 160, 161, 167, 168, 169, 170, 192, 193, 199, 200, 201, 202, 224, 225, 227, 236, 237, 239, 248, 249, 250, 251, 252, 253, 254, 255]) one(n);
for (const n of [83, 99, 100, 131, 132, 163, 164, 195, 196]) one(n, I32);
for (let n = 35; n <= 76; n++) two(n);
for (const n of [14, 78, 79, 80, 81, 101, 102, 110, 111, 112, 113, 114, 115, 118, 119, 120, 121, 123, 130, 133, 134, 142, 143, 144, 145, 146, 147, 149, 150, 151, 152, 153, 155, 156, 157, 158, 159, 174, 177, 181, 182, 183, 184, 185, 186, 188, 189, 190, 191, 206, 209, 213, 214, 215, 216, 217, 218, 219, 220, 221, 222, 223, 228, 229, 230, 231, 232, 233, 234, 235, 240, 241, 242, 243, 244, 245, 246, 247]) two(n);
for (const n of [107, 108, 109, 139, 140, 141, 171, 172, 173, 203, 204, 205]) ops.push([`${n}`, [...get(1), ...get(4), ...op(n)], V128]);
for (const n of [15, 16, 17]) ops.push([`${n}`, [...get(4), ...op(n)], V128]);
ops.push(['18', [...get(4), 0xac, ...op(18)], V128]);
ops.push(['19', [...get(4), 0xbe, ...op(19)], V128]);
ops.push(['20', [...get(4), 0xb7, ...op(20)], V128]);
ops.push(['82', [...get(1), ...get(2), ...get(3), ...op(82)], V128]);
ops.push(['select', [...get(1), ...get(2), ...get(4), 0x41, 1, 0x71, 0x1b], V128]);
for (const [n, lanes, more] of [[21, 16], [22, 16], [24, 8], [25, 8], [27, 4], [29, 2, 0xa7], [31, 4, 0xbc], [33, 2, 0xbd]]) {
  for (const i of [0, 1, lanes - 1]) ops.push([`${n} ${i}`, [...get(1), ...op(n), i, ...(more ? [more, ...(more === 0xbd ? [0xa7] : [])] : [])], I32]);
}
for (const [n, lanes, more] of [[23, 16], [26, 8], [28, 4], [30, 2, 0xac], [32, 4, 0xbe], [34, 2, 0xb7]]) {
  for (const i of [0, 1, lanes - 1]) ops.push([`${n} ${i}`, [...get(1), ...get(4), ...(more ? [more] : []), ...op(n), i], V128]);
}
// Reading and writing parts.
for (const [n, size] of [[1, 3], [2, 3], [3, 3], [4, 3], [5, 3], [6, 3], [7, 0], [8, 1], [9, 2], [10, 3], [92, 2], [93, 3]]) ops.push([`${n}`, [...get(5), ...op(n), 0, 5], V128]);
for (const n of [84, 85, 86, 87]) ops.push([`${n}`, [...get(5), ...get(2), ...op(n), 0, 3, 1], V128]);
for (const n of [88, 89, 90, 91]) ops.push([`${n}`, [...get(5), ...get(2), ...op(n), 0, 3, 1, ...load(0)], V128]);
// Shuffles, with and without a pattern.
const row = (f) => Array.from({ length: 16 }, (_, i) => f(i));
const lanes = {
  same: row((i) => i), second: row((i) => i + 16), back: row((i) => 15 - i), both: row((i) => (i * 7 + 3) & 31),
  one: row((i) => (i * 5 + 1) & 15), 'other': row((i) => ((i * 5 + 1) & 15) + 16), from5: row((i) => i + 5), from21: row((i) => (i + 21) & 31),
  round: row((i) => (i + 4) & 15), fours: [12, 13, 14, 15, 0, 1, 2, 3, 20, 21, 22, 23, 28, 29, 30, 31], alone: [4, 5, 6, 7, 4, 5, 6, 7, 12, 13, 14, 15, 0, 1, 2, 3],
  crossed: [16, 17, 18, 19, 0, 1, 2, 3, 20, 21, 22, 23, 28, 29, 30, 31],
};
for (const w of [1, 2, 4, 8]) {
  for (const h of [0, 8]) {
    lanes[`in turn ${w} ${h}`] = row((i) => h + Math.floor(i / w / 2) * w + (i % w) + (Math.floor(i / w) % 2) * 16);
    lanes[`twice ${w} ${h}`] = row((i) => h + Math.floor(i / w / 2) * w + (i % w));
  }
}
for (const k in lanes) ops.push([`shuffle ${k}`, [...get(1), ...get(2), ...op(13), ...lanes[k]], V128]);
// The result in the place of an operand, and one operand twice.
for (const n of [35, 40, 47, 73, 110, 113, 157, 181, 213, 229, 232, 245, 14, 79]) {
  ops.push([`${n} own`, [...get(1), ...get(2), ...op(n), ...set(2), ...get(1), ...get(2), ...op(n), 0x22, 1, ...get(2), ...op(81)], V128]);
  ops.push([`${n} twice`, [...get(1), ...get(1), ...op(n)], V128]);
}

const types = list([[0x60, 1, I32, 0]]);
const funcs = list(ops.map(() => [0]));
const bodies = list(ops.map(([, body, r]) => { const b = make(body, r); return [...leb(b.length), ...b]; }));
const names = ops.map((_, i) => [...`f${i}`].map((c) => c.charCodeAt(0)));
const exps = list([...names.map((n, i) => [n.length, ...n, 0, ...leb(i)]), [1, 109, 2, 0]]);
const module = new WebAssembly.Module(new Uint8Array([
  0, 97, 115, 109, 1, 0, 0, 0,
  ...part(1, types), ...part(3, funcs), ...part(5, [1, 0, 1]), ...part(7, exps), ...part(10, bodies),
]));
const all = new WebAssembly.Instance(module).exports;

// Numbers at random, among them many at the edges.
const ROUNDS = 1000, END = ROUNDS * 64;
const bytes = new Uint8Array(all.m.buffer), words = new Uint32Array(all.m.buffer);
const shorts = new Uint16Array(all.m.buffer);
const f32 = new Float32Array(all.m.buffer), f64 = new Float64Array(all.m.buffer);
let seed = 12345;
const random = () => { seed = Math.imul(seed ^ (seed >>> 15), 0x2c1b3c6d) + 0x9e3779b9 | 0; return (seed ^ (seed >>> 13)) >>> 0; };
const odd = [0, 1, 0x7f, 0x80, 0xff, 0x7fff, 0x8000, 0xffff, 0x7fffffff, 0x80000000, 0xffffffff];
const fractions = [0, -0, 0.5, -0.5, 1.5, 2.5, -2.5, NaN, Infinity, -Infinity, 1e-40, 2147483647, 2147483648, -2147483649, 4294967295, 4294967296, 1e300, 3.4e38];
for (let i = 0; i < END; i += 16) {
  const how = random() % 6;
  if (how === 0) for (let k = 0; k < 4; k++) f32[i / 4 + k] = random() % 2 ? fractions[random() % fractions.length] : (random() - 2 ** 31) / 1000;
  else if (how === 1) for (let k = 0; k < 2; k++) f64[i / 8 + k] = random() % 2 ? fractions[random() % fractions.length] : (random() - 2 ** 31) / 1000;
  else if (how === 2) for (let k = 0; k < 4; k++) words[i / 4 + k] = odd[random() % odd.length];
  else if (how === 3) for (let k = 0; k < 8; k++) shorts[i / 2 + k] = odd[random() % odd.length];
  else if (how === 4) for (let k = 0; k < 16; k++) bytes[i + k] = random() % 40 ? odd[random() % odd.length] : i;
  else for (let k = 0; k < 4; k++) words[i / 4 + k] = random();
}
// Which gives fractions, whose NaN may look one way or another.
const single = [94, 103, 104, 105, 106, 224, 225, 227, 228, 229, 230, 231, 232, 233, 234, 235, 19, 32];
const double = [95, 116, 117, 122, 148, 236, 237, 239, 240, 241, 242, 243, 244, 245, 246, 247, 20, 34];
const start = bytes.slice();
let before;
ops.forEach(([name], i) => {
  bytes.set(start);
  all[`f${i}`](ROUNDS);
  const n = parseInt(name), own = name.endsWith('own');
  let sum = 7;
  const add = (v) => { sum = Math.imul(sum ^ v, 0x01000193) + (sum >>> 11) | 0; };
  for (let at = 48; at < END && !own; at += 64) {
    if (single.includes(n)) for (let k = 0; k < 4; k++) add(Number.isNaN(f32[at / 4 + k]) ? 1 : words[at / 4 + k]);
    else if (double.includes(n)) for (let k = 0; k < 2; k++) add(Number.isNaN(f64[at / 8 + k]) ? 1 : words[at / 4 + 2 * k] ^ words[at / 4 + 2 * k + 1]);
    else for (let k = 0; k < 4; k++) add(words[at / 4 + k]);
  }
  if (own && !single.includes(n) && !double.includes(n)) for (let at = 48; at < END; at += 64) for (let k = 0; k < 4; k++) add(words[at / 4 + k]);
  const kept = words.slice(END / 4, END / 4 + 4).join(' ');
  before ??= kept;
  if (kept !== before) throw new Error(`${name}: ${kept}`);
  console.log(name, sum >>> 0);
});
console.log(before);
