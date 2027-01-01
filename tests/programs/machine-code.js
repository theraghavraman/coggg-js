// Things that go differently after they have gone the same way for long
// enough to be made into machine code.
const N = 3000;
const show = v => Object.is(v, -0) ? '-0' : Array.isArray(v) ? '[' + v.map(show) + ']' : String(v);
const say = (name, ...v) => console.log(name + ':', v.map(show).join(' '));

// Whole numbers that get too large, too small, or are minus zero.
function sum(n, by) { let s = 0; for (let i = 0; i < n; i++) s += by; return s; }
say('sum', sum(N, 1), sum(N, 0x7fffffff), sum(N, -0x80000000), sum(N, 0.1).toFixed(6), sum(3, '1'), sum(N, 1));
function times(a, b) { return a * b; }
for (let i = 0; i < N; i++) times(i, 3);
say('times', times(0, -5), times(-5, 0), times(65536, 65536), times(1.5, 2), times('6', '7'), times({ valueOf: () => 9 }, 2));
function rest(a, b) { return a % b; }
for (let i = 1; i < N; i++) rest(i, 7);
say('rest', rest(-7, 7), rest(7, 0), rest(5.5, 2), rest(-1, 3), rest(7, -7), rest(2 ** 40, 7));
function bits(a, b) { return [a | b, a & b, a ^ b, a << b, a >> b, a >>> b, ~a]; }
for (let i = 0; i < N; i++) bits(i, 3);
say('bits', bits(-1, 0), bits(2 ** 32 + 5, 33), bits(NaN, 1), bits(1e20, 1), bits(-1.9, 31), bits(Infinity, 2));
function steps(x) { let y = x; y++; ++y; y--; const z = y++; return [x, y, z, -y]; }
for (let i = 0; i < N; i++) steps(i);
say('steps', steps(0x7fffffff), steps(-0x80000000), steps(0.5), steps('4'), steps(-1));

// Comparing with what isn't a number.
function compare(a, b) { return [a < b, a <= b, a > b, a >= b, a == b, a === b, !(a < b), !(a >= b)].map(Number).join(''); }
for (let i = 0; i < N; i++) compare(i, 50);
say('compare', compare(NaN, 1), compare(1, NaN), compare(-0, 0), compare('b', 'a'), compare(null, undefined), compare(null, 0), compare([1], 1), compare('1', 1));

// Objects of other shapes, and properties that turn out to be special.
class Point { constructor(x, y) { this.x = x; this.y = y; } get sum() { return this.x + this.y; } set both(v) { this.x = this.y = v; } far() { return this.x * this.x + this.y * this.y; } }
class Point3 extends Point { constructor(x, y, z) { super(x, y); this.z = z; } far() { return super.far() + this.z * this.z; } }
function total(list) { let s = 0; for (const p of list) { p.both = p.sum; s += p.far(); } return s; }
const points = Array.from({ length: 40 }, (_, i) => new Point(i, 1));
let t = 0;
for (let i = 0; i < 100; i++) t = total(points.map(p => new Point(p.x, p.y)));
say('points', t, total([new Point3(1, 2, 3), new Point(1, 2), { sum: 2, far() { return 5; } }]));
Point.prototype.far = function () { return 1; };
say('replaced', total([new Point(1, 2), new Point3(1, 2, 3)]));
function read(o) { return o.a; }
for (let i = 0; i < N; i++) read({ a: i });
const shapes = Array.from({ length: 12 }, (_, i) => ({ ['p' + i]: 0, a: i }));
for (let i = 0; i < N; i++) read(shapes[i % 12]);
say('read', read({ a: 'x' }), read({ b: 1 }), read('text'), read(Object.create({ a: 7 })), read(new Proxy({}, { get: () => 8 })), read({ get a() { return 9; } }), read(shapes[11]));
function write(o, v) { o.a = v; return o; }
for (let i = 0; i < N; i++) write({}, i);
const fixed = Object.freeze({ a: 1 });
say('write', write({ a: 1 }, 2).a, write(fixed, 2).a, write({ set a(v) { this.b = v; } }, 3).b, Object.keys(write(Object.create({ a: 1 }), 4)));

// Lists with gaps, that grow, and that aren't lists.
function fill(a, n) { for (let i = 0; i < n; i++) a[i] = i * 2; return a; }
for (let i = 0; i < 20; i++) fill([], 100);
say('fill', fill([], 5), fill(new Array(5), 5), fill([1, , 3], 4), Object.keys(fill({}, 3)), Array.from(fill(new Uint8Array(4), 6)));
function at(a, i) { return a[i]; }
for (let i = 0; i < N; i++) at([1, 2, 3], i % 3);
say('at', at([1, 2, 3], 3), at([1, 2, 3], -1), at([, 1], 0), at('abc', 1), at([1, 2], '1'), at([5], 0.5), at({ 0: 'zero' }, 0), at([7], -0));
const kinds = [Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array, Float32Array, Float64Array];
function store(a, v) { for (let i = 0; i < a.length; i++) a[i] = v; return a[1]; }
for (const K of kinds) { const a = new K(8); for (let i = 0; i < 400; i++) store(a, i); say(K.name, ...[300, -1, 1.7, 2 ** 31, 2 ** 32 + 1, NaN, -0, '12', undefined].map(v => store(a, v))); }
const resizable = new ArrayBuffer(8, { maxByteLength: 16 }), view = new Uint8Array(resizable);
for (let i = 0; i < 300; i++) store(view, i);
resizable.resize(2); say('shrunk', store(view, 9), view.length, at(view, 5));
resizable.resize(12); say('grown', store(view, 9), view.length, at(view, 11));

function size(a) { return a.length; }
for (let i = 0; i < N; i++) size(i & 1 ? new Uint8Array(4) : view);
const own = new Uint8Array(3); Object.defineProperty(own, 'length', { value: 'mine' });
class Bytes extends Uint8Array { get length() { return super.length + 100; } }
say('size', size(new Float32Array(7)), size(own), size(new Bytes(2)), size([1, 2]), size('four'), size({ length: 5 }), size({}));
resizable.resize(3); say('size after', size(view), size(new Uint16Array(3))); const gone = new Uint8Array(6); gone.buffer.transfer(); say('gone', size(gone), at(gone, 0));

// Functions that are changed while they are in use.
function floor(n) { let s = 0; for (let i = 0; i < n; i++) s += Math.floor(i / 2) + Math.max(i, 3) + Math.abs(-i) + Math.sqrt(4); return s; }
say('math', floor(N));
const real = Math.floor; Math.floor = () => 1; say('changed', floor(4)); Math.floor = real; say('back', floor(4));
var count = 0; let limit = 10;
function globals() { count = count + 1; return count % limit; }
for (let i = 0; i < N; i++) globals();
limit = 7; count = 'a'; say('globals', globals(), count);
function apply(f, ...a) { return f.apply(null, a) + f.call(null, ...a) + f(...a); }
for (let i = 0; i < N; i++) apply((a, b) => a + b, i, 1);
say('apply', apply((a, b) => a + b, 'x', 1), apply(Math.max, 3, 4), apply(function () { return arguments.length; }, 1, 2, 3));
function less(a, b, c) { return a + ',' + b + ',' + c + ',' + arguments.length; }
for (let i = 0; i < N; i++) less(i);
say('arguments', less(), less(1, 2, 3, 4), new Function('a', 'arguments[0] = 5; return a')(1));

// Errors go through machine code, and memory is collected under it.
function deep(n) { if (n === 0) throw new RangeError('deep'); return deep(n - 1) + 1; }
let caught = 0;
for (let i = 0; i < 300; i++) { try { deep(i % 20); } catch (e) { caught += e.message.length; } finally { caught++; } }
say('caught', caught);
function forever(n) { return forever(n + 1) + 1; }
try { forever(0); } catch (e) { say('too deep', e.name); }
function strings(n) { let all = [], s = ''; for (let i = 0; i < n; i++) { s = 'n' + i + s.slice(0, 20); if (i % 7 === 0) all.push(s); if (all.length > 50) all = all.slice(25); } return all[all.length - 1]; }
say('strings', strings(60000));
function list(n) { let head = null; for (let i = 0; i < n; i++) head = { value: i, next: i % 1000 ? head : null }; let k = 0; while (head) { k += head.value; head = head.next; } return k; }
say('list', list(200500));
function* numbers(n) { for (let i = 0; i < n; i++) { const x = yield i; if (x) i += x; } return 'end'; }
let got = 0; for (const x of numbers(N)) got += x;
const g = numbers(10); g.next(); say('generator', got, g.next(5).value, g.next().value, g.return(1).value);
const makers = []; for (let i = 0; i < N; i++) makers.push(() => i++);
say('closures', makers[5](), makers[5](), makers[2999]());
function kind(x) { switch (x) { case 1: return 'one'; case 'a': return 'text'; case undefined: return 'none'; case 3: case 4: return 'more'; default: return typeof x; } }
for (let i = 0; i < N; i++) kind(i & 3);
say('switch', kind(1), kind('a'), kind(), kind(4), kind(null), kind(1n));

// Bytes that are cut off at 0 and 255 instead of going round.
function put(a, v) { for (let i = 0; i < a.length; i++) a[i] = v; return a[0]; }
const bytes = new Uint8ClampedArray(64);
for (let i = 0; i < 100; i++) put(bytes, i * 3.7 - 40);
say('clamped', [0.5, 1.5, 2.5, -0.5, 254.5, 255.5, 256, 1e300, -1e300, Infinity, -Infinity, NaN, 300, -300, 0x7fffffff, 99.49999, 2 ** 31, -0].map(v => put(bytes, v)));
function invert(a) { for (let i = 0; i < a.length; i++) a[i] = 255 - a[i]; return a.join(); }
for (let i = 0; i < 101; i++) invert(bytes);
bytes.set([0, 1, 254, 255]); say('inverted', invert(bytes).slice(0, 12));

{
// What is old may come to know something new, in every way there is.
class Node2 { constructor(v) { this.v = v; this.next = null; } }
const old = { first: null, list: [], map: new Map(), far: { x: null } };
let held = null; const seen = new WeakMap(); const proto = Object.create(null);
function keep(i) { held = new Node2(i); return () => held.v; }
let reader = null;
function churn(n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const x = new Node2(i);
    if (i % 1000 === 0) { x.next = old.first; old.first = x; old.list.push([i]); old.list[0] = { i }; old.map.set(i, { i }); old.far.x = 'x' + i; seen.set(x, { i }); proto['p' + i] = new Node2(i); reader = keep(i); }
    s += x.v & 1;
  }
  return s;
}
churn(300000);
let chain = 0, weak = 0; for (let x = old.first; x; x = x.next) { chain += x.v; weak += seen.get(x).i; }
say('old', chain, weak, old.list[0].i, old.list.slice(1).reduce((a, b) => a + b[0], 0), [...old.map.values()].reduce((a, b) => a + b.i, 0), old.far.x, Object.values(proto).reduce((a, b) => a + b.v, 0), reader());

// One place, many kinds.
function named(x) { return x.name + '/' + x.length; }
const kinds = ['text', { name: 'a', length: 1 }, [1, 2, 3], { length: 'b' }, function f(a, b) {}, new Uint8Array(2)];
for (let i = 0; i < N; i++) named(kinds[i % (i < N / 2 ? 1 : 2)]);
say('named', kinds.map(named));
for (let i = 0; i < N; i++) named(kinds[i % kinds.length]);
say('named', kinds.map(named)); String.prototype.name = 'S'; say('named', named('q')); delete String.prototype.name; say('named', named('q'));
const makes = []; for (let i = 0; i < 20; i++) makes.push(new Function('return class { constructor() { this.k' + i + ' = 1; } }')());
function add(o, v) { o.a = v; o.b = v + 1; o.a += 1; return o; }
for (let i = 0; i < N * 3; i++) add(new makes[i % 20](), i);
say('add', JSON.stringify(makes.map(m => add(new m(), 5)).slice(17)));
class Fixed { set a(v) { this.z = v * 2; } get a() { return 40; } }
say('setter', JSON.stringify(add(new Fixed(), 3)), JSON.stringify(add(Object.create({ a: 9 }), 3)), JSON.stringify(add(Object.freeze({ a: 1 }), 3)), JSON.stringify(add(Object.preventExtensions({ b: 1 }), 3)), JSON.stringify(add([1], 3)));
function all() { let s = arguments.length + ':'; for (let i = 0; i < arguments.length; i++) s += arguments[i]; return s; }
function some(a) { a = a + 1; return arguments[0] + '|' + arguments[2] + '|' + arguments.length; }
function rest(a, ...b) { return a + b.length + b.join(''); }
function many(i) { return all(i, 2, 3) + all() + some(i, 1, 2, 3) + some(i) + rest(1, 2, i) + rest(1); }
for (let i = 0; i < N; i++) many(i);
say('many', many(7));
}

// A function that begins with its loop: what the loop expects of the
// parameters isn't so yet on the way in.
{
  const up = (a) => { do { a = a.r; } while (a !== null && a.t !== 5); return a; };
  const count = function (a, b) { do { a = a.r; b += arguments.length; } while (a !== null && a.t !== 5); return b; };
  const root = { t: 5, r: null };
  let n = root, wrong = 0;
  for (let i = 0; i < 9; i++) n = { t: 1, r: n };
  for (let i = 0; i < 20000; i++) if (up(n) !== root || count(n, 0, 1) !== 27) wrong++;
  for (const odd of [7, undefined]) try { up(odd); } catch (e) { wrong += e.name; }
  console.log("loop at the start", wrong);
}

// Strict equality once made into machine code: strings that are atoms, made
// at run time, or big numbers; numbers, NaN and minus zero; mixed kinds.
function strict(a, b) { return a === b ? 1 : 0; }
const joined = (s) => s.split('').join('');
for (let i = 0; i < N; i++) strict(i, i + 1), strict('a' + i, 'a' + i);
say('strict', [strict('number', typeof 1), strict('string', typeof 1), strict(joined('long text'), 'long text'),
  strict(joined('ab'), 'abc'), strict(1, 1), strict(NaN, NaN), strict(0, -0), strict(1, '1'), strict(2n ** 70n, 2n ** 70n),
  strict(2n, 3n), strict(null, undefined), strict(undefined, undefined), strict(true, true), strict({}, {})].join(''));
function typeName(v) { switch (typeof v) { case 'number': return 'n'; case 'string': return 's'; case 'bigint': return 'b'; default: return '?'; } }
for (let i = 0; i < N; i++) typeName(i), typeName("x");
say("types", [1, "x", 1n, null, {}, NaN].map(typeName).join(''));

// Objects with more properties than fit inside them: added in a constructor,
// by name at run time, and as private fields; read back by name and by key.
class Wide { #p = 1; #q = 2; #r = 3; #s = 4; #t = 5; #u = 6;
  constructor(i) { this.a = i; this.b = i + 1; this.c = i + 2; this.d = i + 3; this.e = i + 4; this.f = i + 5; this.g = i + 6; }
  sum() { return this.a + this.b + this.c + this.d + this.e + this.f + this.g + this.#p + this.#q + this.#r + this.#s + this.#t + this.#u; }
  bump() { this.#u++; this.g++; return this.#u * 100 + this.g; } }
const keys = ['a', 'b', 'c', 'd', 'e', 'f', 'g'];
function byKey(o) { let s = ''; for (const k of keys) s += o[k] + ','; return s; }
function grow(n) { const o = {}; for (let i = 0; i < n; i++) o[keys[i % 7] + i] = i; let t = 0; for (const k in o) t += o[k]; return t + ':' + Object.keys(o).length; }
let wide = 0;
for (let i = 0; i < N; i++) wide += new Wide(i).sum(), byKey(new Wide(i)), grow(9);
const w = new Wide(10);
say('wide', wide, w.sum(), w.bump(), w.bump(), byKey(w), grow(3), grow(9), grow(40));

// Holes in arrays read as undefined, until a prototype gets that element.
function at(a, i) { return a[i]; }
const holes = new Array(8); holes[1] = 'one'; holes[5] = 5;
let seen = '';
for (let i = 0; i < N; i++) seen = at(holes, i % 8) + '';
const before = [0, 1, 2, 3].map(i => at(holes, i));
Array.prototype[2] = 'from Array.prototype';
const middle = [0, 1, 2, 3].map(i => at(holes, i));
Object.prototype[3] = 'from Object.prototype';
const after = [0, 1, 2, 3].map(i => at(holes, i));
delete Array.prototype[2]; delete Object.prototype[3];
class Holey extends Array {}
const sub = new Holey(4); Holey.prototype[0] = 'sub';
say('holes', seen, before, middle, after, [0, 1].map(i => at(sub, i)), at(holes, 2), at([1, , 3], 1));

// Values that machine code writes itself, then reads back whole: truth values
// of comparisons, objects from `new` and literals, the function itself,
// new.target and a class's parent.
class Base { constructor() { this.t = new.target === Kid; } }
class Kid extends Base { constructor(n) { super(); this.n = n; } parent() { return super.constructor === Base; } }
function written(a, b) {
  const lt = a < b, eq = a === b; const same = lt; const o = { lt: same, eq };
  const k = new Kid(a); const f = function me() { return me; };
  return [same, o.lt, o.eq, k.t, k.parent(), f() === f, typeof f()].join(',');
}
let w2 = '';
for (let i = 0; i < N; i++) w2 = written(i, 50);
say('written', w2, written(3, 3), written('b', 'a'));
