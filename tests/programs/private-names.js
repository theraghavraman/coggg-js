// Private names, often enough that it is machine code, and what goes wrong
// with them after that.
class Point {
  #x; #y = 2; static #made = 0;
  constructor(x) { this.#x = x; Point.#made++; }
  #sum() { return this.#x + this.#y; }
  get #twice() { return this.#x * 2; }
  set #twice(v) { this.#x = v / 2; }
  move(by) { this.#x += by; this.#y = by > 2 ? 'text' + by : by; return this; }
  sum() { return this.#sum(); }
  twice(v) { if (v !== undefined) this.#twice = v; return this.#twice; }
  same(o) { return o.#x === this.#x; }
  clobber() { this.#sum = 1; }
  static has(o) { return #x in o; }
  static read(o) { return o.#x; }
  static write(o, v) { o.#x = v; return o; }
  static get made() { return Point.#made; }
}
class Far extends Point { #x = 'own'; #z = []; constructor(x) { super(x); this.a = x; this.#z.push(x); } get own() { return this.#x + this.#z.length; } }
let all = 0, kept = [];
for (let i = 0; i < 20000; i++) {
  const p = i % 3 ? new Point(i) : new Far(i);
  if (i % 500 === 0) kept.push(p);
  all += p.move(i & 1).sum() + p.twice() + p.same(kept[0]) + p.twice(i);
  if (i % 3 === 0) all += p.own.length;
}
console.log(all, Point.made, kept.map((p) => Point.read(p)).join(), kept.length);
for (let i = 0; i < 20000; i++) Point.write(kept[i % kept.length], i % 7 ? { i } : 'a' + i);
console.log(kept.map((p) => { const v = Point.read(p); return typeof v === 'object' ? v.i : v; }).join());

const wrong = (f) => { try { return f(); } catch (e) { return e.constructor.name; } };
console.log(wrong(() => Point.read({})), wrong(() => Point.read(null)), wrong(() => Point.write({}, 1)), wrong(() => Point.write(5, 1)), Point.has(kept[0]), Point.has({}), wrong(() => Point.has(1)));
console.log(wrong(() => kept[1].clobber()), kept[1].move(3).sum());

// Two classes from the same text have different names.
const make = () => class { #v = 1; static get(o) { return o.#v; } static set(o, v) { o.#v = v; } };
const A = make(), B = make(), a = new A(), b = new B();
let n = 0;
for (let i = 0; i < 5000; i++) { A.set(a, i); B.set(b, -i); n += A.get(a) + 2 * B.get(b); }
console.log(n, wrong(() => A.get(b)), wrong(() => B.set(a, 1)), A.get(a), B.get(b));

// The same field twice.
class Back { constructor(o) { return o; } }
class Stamp extends Back { #s = 1; #m() {} static get(o) { return o.#s; } }
const o = {};
for (let i = 0; i < 3000; i++) new Stamp({ i });
console.log(wrong(() => new Stamp(o) === o), wrong(() => new Stamp(o)), Stamp.get(o));
class Pair { get #p() { return 1; } static read(o) { return o.#p; } static write(o) { o.#p = 1; } }
let sum = 0;
const pair = new Pair();
for (let i = 0; i < 5000; i++) sum += Pair.read(pair);
console.log(sum, wrong(() => Pair.write(pair)));
