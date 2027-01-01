// Passing arguments on with apply, in machine code and when it goes wrong.
function Target(a, b, c) { this.s = a + b + (c === undefined ? 0 : c); this.n = arguments.length; }
function Wrap() { Target.apply(this, arguments); }
function Wrap2(x) { return Target.apply(this, arguments); }
var t = 0;
for (var i = 0; i < 20000; i++) {
  var o = new Wrap(i, 1, 2); t += o.s + o.n;
  var p = new Wrap(i); t += p.n;
  var q = {}; Wrap2.call(q, i, 2); t += q.s + q.n;
  var r = {}; Wrap2.call(r); t += r.n;
}
console.log("sum", t);
// apply replaced: the arguments object must be made.
var saved = Function.prototype.apply;
var seen = [];
Function.prototype.apply = function (th, a) { seen.push(a.length, typeof a, Object.prototype.toString.call(a)); return saved.call(this, th, a); };
new Wrap(1, 2, 3);
Function.prototype.apply = saved;
console.log("replaced", seen.join(","));
// The target is not a function of the program's.
function W3() { return Math.max.apply(null, arguments); }
var m = 0; for (var i = 0; i < 5000; i++) m += W3(i, 3, 7);
console.log("native", m);
// The target is a class: it throws.
class K {}
function W4() { return K.apply(null, arguments); }
var errs = 0; for (var i = 0; i < 3000; i++) { try { W4(1); } catch (e) { errs++; } }
console.log("class", errs);
// Many arguments.
function W5() { return Target.apply(this, arguments); }
var big = []; for (var i = 0; i < 300; i++) big.push(i);
var z = {}; for (var i = 0; i < 3000; i++) W5.apply(z, big);
console.log("many", z.s, z.n);
// A getter between making and passing on that changes the target.
var holder = { get f() { return this.g; }, g: Target };
function W6() { var f = holder.f; return f.apply(this, arguments); }
var y = {}; for (var i = 0; i < 5000; i++) { if (i == 4000) holder.g = function () { this.s = -arguments.length; }; W6.call(y, 1, 2); }
console.log("getter", y.s);
