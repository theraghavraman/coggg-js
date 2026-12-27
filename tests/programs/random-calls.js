// random-calls.js SEED: writes a random program made of small functions that
// call one another: methods, constructors, functions that pass their arguments
// on, some that throw, and some that aren't always the same.
const given = typeof scriptArgs === 'undefined' ? process.argv.slice(2) : scriptArgs;
let s = ((+given[0] || 1) * 2654435761) >>> 0;
const rnd = n => { s ^= s << 13; s >>>= 0; s ^= s >>> 17; s ^= s << 5; s >>>= 0; return s % n; };
const pick = a => a[rnd(a.length)];
const nums = ['0', '1', '2', '3', '7', '-1', '-0', '0.5', '1.5', '100', '255', '65536', '2147483647', '1e10', 'NaN'];
const odd = ['undefined', 'null', 'true', '"x"', '"12"', '[1, 2]', 'O', 'U'];
const PROPS = ['x', 'y', 'z'];
let vars = [], fns = [], methods = [], inMethod = false, early = false, self = 'this';
function e(d = 0) {
  if (d > 2) return rnd(3) ? pick(vars) : pick(nums);
  const x = () => e(d + 1);
  switch (rnd(26)) {
    case 0: case 1: case 2: return pick(vars);
    case 3: return pick(nums);
    case 4: case 5: return `(${x()} ${pick(['+', '-', '*'])} ${x()})`;
    case 6: return `(${x()} ${pick(['&', '|', '^', '>>', '<<'])} ${pick(['1', '3', '255'])})`;
    case 7: case 8: case 9: return fns.length ? `${pick(fns)}(${args(d)})` : x();
    case 10: case 11: return methods.length ? `${obj()}.${pick(methods)}(${args(d)})` : x();
    case 12: return `${obj()}.${pick(PROPS)}`;
    case 13: return early ? x() : `new ${pick(CTORS)}(${args(d)}).${pick(PROPS)}`;
    case 14: return `(${cond(d)} ? ${x()} : ${x()})`;
    case 15: return `(${obj()} instanceof ${pick(CTORS)})`;
    case 16: return fns.length ? `${pick(fns)}.call(${pick([obj(), 'null', x()])}, ${args(d) || 0})` : x();
    case 17: return fns.length ? `${pick(fns)}.apply(${pick([obj(), 'undefined'])}, [${args(d)}])` : x();
    case 18: return `L.push(${x()})`;
    case 19: return `L.pop()`;
    case 20: return `L[${rnd(6)}]`;
    case 21: return `typeof ${pick(vars)}`;
    case 22: return inMethod ? `${self}.${pick(PROPS)}` : x();
    case 23: return rnd(3) ? x() : pick(odd);
    case 24: return `C[${rnd(3)}](${args(d)})`;
    default: return pick(vars);
  }
}
const args = d => Array.from({length: rnd(4)}, () => e(d + 1)).join(', ');
const obj = () => early ? pick([self, 'O']) : rnd(4) ? `P[${rnd(6)}]` : inMethod ? self : 'O';
const cond = d => pick([() => `${e(d + 1)} ${pick(['<', '>', '<=', '===', '!==', '=='])} ${e(d + 1)}`, () => e(d + 1), () => `!${e(d + 1)}`])();
function st(d) {
  const p = '  '.repeat(d);
  switch (rnd(16)) {
    case 0: case 1: case 2: case 3: return `${p}${pick(vars)} = ${e()};`;
    case 4: case 5: return `${p}${obj()}.${pick(PROPS)} = ${e(1)};`;
    case 6: case 7: return inMethod ? `${p}${self}.${pick(PROPS)} ${pick(['=', '+='])} ${e(1)};` : `${p}${pick(vars)} = ${e()};`;
    case 8: case 9: return d < 3 ? `${p}if (${cond(0)}) {\n${st(d + 1)}\n${p}}${rnd(2) ? ` else {\n${st(d + 1)}\n${p}}` : ''}` : `${p}${pick(vars)} = ${e()};`;
    case 10: return `${p}if (${cond(1)}) return ${e(1)};`;
    case 11: return rnd(9) ? `${p}G = ${e(1)};` : `${p}if (${cond(1)} && G > 99) throw ${e(1)};`;
    case 12: return `${p}if (L.length > 30) L.length = 3;`;
    case 13: return rnd(4) ? `${p}G += 1;` : `${p}C[${rnd(3)}] = ${pick(fns.length ? fns : ['id'])};`;
    case 14: return rnd(8) ? `${p}${pick(vars)} = ${e()};` : `${p}P[${rnd(6)}] = new ${pick(CTORS)}(${args(0)});`;
    default: return `${p}${pick(vars)} = ${e(1)};`;
  }
}
const body = (n, d = 1) => Array.from({length: n}, () => st(d)).join('\n');
const CTORS = ['V', 'W', 'K', 'D', 'N'];
const out = [];
out.push(`${rnd(2) ? "'use strict';" : ''}
let G = 0, FUEL = 1e6, L = [1, 2], O = {x: 1, y: 'q'}, U;
const id = a => a, tick = () => { if (--FUEL < 0) throw 'enough'; };
const show = v => typeof v === 'number' ? (Object.is(v, -0) ? '-0' : String(v)) : typeof v === 'object' && v ? 'obj' : typeof v + ':' + String(v).slice(0, 40);
const create = m => { const F = function() { this.init.apply(this, arguments); }; Object.assign(F.prototype, m); return F; };
const passOn = function() { tick(); return id.apply(null, arguments); };
let C = [id, id, passOn];`);
const params = () => ['a', 'b', 'c'].slice(0, 1 + rnd(3));
const fn = (ps, n) => {
  vars = ps.concat(rnd(2) ? ['t'] : []);
  return `(${ps.join(', ')}) {\n  tick();${vars.includes('t') ? ` let t = ${pick(nums)};` : ''}\n${body(n)}\n  ${rnd(6) ? `return ${e()};` : ''}\n}`;
};
const some = () => 1 + rnd(3);
const ctor = ps => { vars = ps; inMethod = early = true; const b = PROPS.slice(0, 1 + rnd(3)).map(p => `  this.${p} = ${rnd(3) ? pick(ps) : e(1)};`).join('\n') + (rnd(4) ? '' : '\n' + body(1)); inMethod = early = false; return `(${ps.join(', ')}) {\n  tick();\n${b.replace(/return .*;/g, 'G++;')}\n}`; };
out.push(`function V${ctor(params())}`);
out.push(`function W${ctor(params())}`);
out.push(`class K { constructor${ctor(params())} }`);
out.push(`class D extends K { constructor(a, b) { super(b, a); this.w = a; } }`);
out.push(`const N = create({init${ctor(params())}});`);
out.push(`let P = [new V(1, 2, 3), new W(4, 5), new K(6, 7), new D(8, 9), new N(1.5, 2), new V(0, 0)];`);
for (let i = 0; i < 4; i++) { out.push(`function f${i}${fn(params(), some())}`); fns.push('f' + i); }
for (let i = 0; i < 4; i++) {
  inMethod = true;
  const own = [];
  for (const c of CTORS) if (rnd(4) || c != 'D') own.push(`${c}.prototype.m${i} = function${fn(params(), some())};`);
  out.push(...own); inMethod = false;
  methods.push('m' + i);
}
for (let i = 4; i < 7; i++) { out.push(`function f${i}${fn(params(), some())}`); fns.push('f' + i); }
vars = ['a', 'b', 'c'];
out.push(`function loop(a, b, c) {
  for (let i = 0; i < 40; i++) {
${body(4, 2).replace(/return .*;/g, 'c++;')}
    a = ${pick(fns)}(i, b); b = P[i % 6].${pick(methods)}(a, i); c = new ${pick(CTORS)}(i, a).${pick(PROPS)};
  }
  return [a, b, c];
}
const R = [];
for (let k = 0; k < 60; k++) {
  FUEL = 4000;
  try { R.push(loop(k, ${pick(nums)}, ${rnd(4) ? pick(nums) : pick(odd)}).map(show).join('/')); } catch (e) { R.push('!' + show(e instanceof Error ? e.name : e)); }
}
console.log(R.join(' '));
console.log(show(G), L.map(show).join(), P.map(p => show(p.x) + ',' + show(p.y) + ',' + show(p.z)).join(';'));`);
console.log(out.join('\n'));
