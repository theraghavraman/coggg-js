// A number stored into an array, on the way that grows the array or fills a
// hole, must leave the machine code's other copies of that number as they
// were. Before 0.6.1 one of them went stale there, so that a loop around an
// inner loop counted wrong once its code was made anew in the middle (AES's
// tables in sjcl came out wrong on arm64).
function counting() {
  var k = [];
  for (var i = 0; i < 256; i++) k[i] = (i * 167 + 13) & 255;
  k[5] = 0;
  var g = 0, s = 0, m, e, n, d = [];
  for (var i = 0; i < 3000; i++) {
    m = g ^ g << 1;
    s = (s + m) & 0xffffff;
    d[m & 255] = i;
    n = 16843008 * m;
    e = 0;
    while (4 > e) e++;
    g = k[g & 255] || 1;
  }
  return s;
}
console.log(counting());

// sjcl's AES tables, as its precompute() makes them.
function tables() {
  var a = [[], [], [], [], []], b = [[], [], [], [], []], c = a[4], d = b[4], e, f, g, h = [], k = [], l, n, m, p;
  for (e = 0; 0x100 > e; e++) k[(h[e] = e << 1 ^ 283 * (e >> 7)) ^ e] = e;
  for (f = g = 0; !c[f]; f ^= l || 1, g = k[g] || 1)
    for (m = g ^ g << 1 ^ g << 2 ^ g << 3 ^ g << 4, m = m >> 8 ^ m & 255 ^ 99, c[f] = m, d[m] = f, n = h[e = h[l = h[f]]], p = 0x1010101 * n ^ 0x10001 * e ^ 0x101 * l ^ 0x1010100 * f, n = 0x101 * h[m] ^ 0x1010100 * m, e = 0; 4 > e; e++)
      a[e][f] = n = n << 24 ^ n >>> 8, b[e][m] = p = p << 24 ^ p >>> 8;
  return [c, d, a[0], b[0]];
}
for (const t of tables()) {
  let sum = 0, holes = 0;
  for (let i = 0; i < 256; i++) {
    if (t[i] === undefined) holes++;
    sum = (sum * 31 + (t[i] | 0)) % 1000000007;
  }
  console.log(sum, holes);
}
console.log(tables()[0].slice(0, 16).join(" "));
