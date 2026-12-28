// Methods of DataView and codePointAt in machine code, and with odd arguments.
const wrong = (f) => { try { return f(); } catch (e) { return e.constructor.name; } };
const buffer = new ArrayBuffer(64), view = new DataView(buffer, 8, 40), bytes = new Uint8Array(buffer);
const kinds = ['Int8', 'Uint8', 'Int16', 'Uint16', 'Int32', 'Uint32', 'Float32', 'Float64'];
const run = {};
for (const k of kinds) {
  run[k] = new Function('view', 'at', 'v', 'little', `view.set${k}(at, v, little); return view.get${k}(at, little) + view.get${k}(at) * 0.5;`);
}
for (const k of kinds) {
  let sum = 0;
  for (let i = 0; i < 3000; i++) sum = (sum * 0.25 + run[k](view, i % 32, i * 257.75 - 1000, i % 3 === 0)) || 0;
  console.log(k, sum, bytes.slice(8, 24).join());
  console.log(wrong(() => run[k](view, 40, 1)), wrong(() => run[k](view, -1, 1)), run[k](view, '3', '7', 1), run[k](view, 1.9, undefined), run[k](view, 2, -1e300), wrong(() => run[k]({}, 0, 1)), wrong(() => run[k](view, NaN, 1n)));
}
const grown = new ArrayBuffer(8, { maxByteLength: 16 }), all = new DataView(grown);
let n = 0;
for (let i = 0; i < 3000; i++) { if (i === 2000) grown.resize(16); n += wrong(() => all.getUint8(9)) === 'RangeError'; }
console.log(n);
const text = 'aÿ😀Ω\ud83d', points = [];
let sum = 0;
const point = (s, i) => s.codePointAt(i);
for (let i = 0; i < 5000; i++) sum += point(text, i % 6) + point('plain', i % 5);
for (const i of [0, 1, 2, 3, 4, 5, 6, -1, 1.5, '2', undefined]) points.push(point(text, i));
console.log(sum, points.join(), wrong(() => point([1, 2], 1)), wrong(() => point.call(null, null)));
