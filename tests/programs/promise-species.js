// then() asks the promise's constructor for Symbol.species. The engine's own
// getter is skipped when it is still there; any other is called as usual.
const log = [];
class Mine extends Promise {}
console.log(Promise.resolve(1).then(x => x).constructor === Promise);
console.log(Mine.resolve(1).then(x => x) instanceof Mine);
class Other extends Promise {
  static get [Symbol.species]() { log.push("asked"); return Promise; }
}
const o = Other.resolve(2).then(x => x);
console.log(o.constructor === Promise, log.join());
Object.defineProperty(Promise, Symbol.species, { get() { log.push("changed"); return Mine; }, configurable: true });
console.log(Promise.resolve(3).then(x => x) instanceof Mine, log.join());
Object.defineProperty(Promise, Symbol.species, { value: undefined, configurable: true });
console.log(Promise.resolve(4).then(x => x).constructor === Promise);
const a = [1, 2]; a.constructor = { [Symbol.species]: function (n) { log.push("array " + n); return []; } };
a.map(x => x);
console.log(log.join());
