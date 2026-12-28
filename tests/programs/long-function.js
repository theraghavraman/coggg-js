// A function of more instructions than most, whose code reaches far.
const N = 700;
const table = Array.from({ length: 64 }, (_, i) => (i * 2654435761) | 0);
let steps = 0;
const step = (x, i) => (Math.imul(x, 31) + table[(x >>> 3) & 63] + i) | 0;

let text = "";
for (let i = 0; i < N; i++) {
  text += `x = (Math.imul(x, 31) + table[(x >>> 3) & 63] + ${i}) | 0;
    if ((x & 7) === ${i & 7}) { y = y + x / 2; if (x > 1e9) break; }\n`;
}
const long = new Function("table", "count", `return (x, n) => {
  let y = 0;
  for (let k = 0; k < n; k++) { ${text} count(); }
  return x + ":" + y;
}`)(table, () => { steps++; });

function short(x, n) {
  let y = 0;
  outer: for (let k = 0; k < n; k++) {
    for (let i = 0; i < N; i++) {
      x = step(x, i);
      if ((x & 7) === (i & 7)) { y = y + x / 2; if (x > 1e9) break outer; }
    }
    steps--;
  }
  return x + ":" + y;
}

let same = 0;
for (let i = 0; i < 400; i++) same += long(i * 7919, 30) === short(i * 7919, 30);
// Without a way out: the whole loop, many times.
const whole = new Function("table", "count", `return (x, n) => {
  let y = 0;
  for (let k = 0; k < n; k++) { ${text.replaceAll("if (x > 1e9) break;", "if (x > 2e9) y -= 1;")} count(); }
  return x + ":" + y;
}`)(table, () => { steps++; });
function parts(x, n) {
  let y = 0;
  for (let k = 0; k < n; k++) {
    for (let i = 0; i < N; i++) {
      x = step(x, i);
      if ((x & 7) === (i & 7)) { y = y + x / 2; if (x > 2e9) y -= 1; }
    }
    steps--;
  }
  return x + ":" + y;
}
for (let i = 0; i < 4; i++) same += whole(i * 7919, 500) === parts(i * 7919, 500);
console.log(same, steps);
