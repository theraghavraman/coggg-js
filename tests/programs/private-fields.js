// Machine code reads and writes private fields where it guessed the name and
// the shape; a class made again (another name, the same code) or an object
// of another shape must still be read right.
function make(n) {
  return class {
    #a = n; #b = n * 2;
    constructor(extra) { if (extra) this.more = extra; }
    sum(o) { return this.#a + o.#b; }
    bump(o) { o.#a += 1; this.#b = this.#b + o.#a; return this.#b; }
    static has(o) { return #a in o; }
  };
}
const A = make(1), B = make(10);
let total = 0;
for (let i = 0; i < 30000; i++) {
  const x = new A(i % 3 === 0 ? "x" : 0), y = new A();
  total += x.sum(y) + x.bump(y);
}
console.log(total);
const b1 = new B(), b2 = new B("y");
let t2 = 0;
for (let i = 0; i < 20000; i++) t2 += b1.sum(b2) + b2.bump(b1);
console.log(t2);
let errors = 0;
for (let i = 0; i < 5000; i++) {
  try { new A().sum(new B()); } catch (e) { if (e instanceof TypeError) errors++; }
}
console.log(errors, A.has(new A()), A.has(new B()));
