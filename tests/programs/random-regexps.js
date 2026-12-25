// random-regexps.js SEED: tries random regular expressions on random text.
const given = typeof scriptArgs === 'undefined' ? process.argv.slice(2) : scriptArgs;
let s = ((+given[0] || 1) * 2654435761) >>> 0;
const rnd = n => { s ^= s << 13; s >>>= 0; s ^= s >>> 17; s ^= s << 5; s >>>= 0; return s % n; };
const pick = a => a[rnd(a.length)];
let groups = 0, open = [];
const LETTERS = 'aabbcAB1_ -\n';
const sets = ['[ab]', '[^a]', '[a-c1]', '\\w', '\\W', '\\d', '\\s', '\\S', '.', '[^]', '[\\s\\d]', '[^\\w-]', '[A-Z_]', '[\\u0100-\\u0400b]', '[^\\n]', 'é', 'ж'];
function atom(d) {
  switch (rnd(d > 3 ? 8 : 20)) {
    case 0: case 1: case 2: case 3: { let t = ''; for (let i = 1 + rnd(5); i > 0; i--) t += pick('abcAB1').replace(/[^\w]/, '\\$&'); return rnd(2) ? t : t[0]; }
    case 4: case 5: case 6: return pick(sets);
    case 7: return rnd(3) || !groups ? pick('abc') : '\\' + (1 + rnd(groups));
    case 8: case 9: case 10: case 11: { groups++; return '(' + alt(d + 1) + ')'; }
    case 12: case 13: return '(?:' + alt(d + 1) + ')';
    case 14: return '(?=' + alt(d + 1) + ')';
    case 15: return '(?!' + alt(d + 1) + ')';
    case 16: return rnd(3) ? pick(sets) : '(?<=' + alt(d + 1) + ')';
    case 17: return rnd(3) ? pick(sets) : '(?<!' + alt(d + 1) + ')';
    default: return pick(sets);
  }
}
const quantity = () => pick(['*', '+', '?', '*?', '+?', '??', '{2}', '{1,3}', '{2,}', '{0,2}?', '{1,}?', '{3,5}']);
function seq(d) {
  let t = '';
  for (let i = rnd(4) + (d ? 0 : 1); i >= 0; i--) {
    if (rnd(12) === 0) { t += pick(['^', '$', '\\b', '\\B']); continue; }
    const a = atom(d);
    const many = a.length > 1 && !/^(\\|\[|\()/.test(a);
    t += rnd(3 + 3 * d) < 2 && !/^\(\?[=!<]/.test(a) ? (many ? '(?:' + a + ')' : a) + quantity() : a;
  }
  return t;
}
function alt(d) { let t = seq(d); while (rnd(4) === 0) t += '|' + seq(d); return t; }
function text(d) { let t = ''; for (let i = rnd(d ? 40 : 12); i > 0; i--) t += rnd(20) ? pick(LETTERS) : pick('éжЖ\u2028\ud83d\ude00'); return t; }
const show = r => r && JSON.stringify([r.index, ...r].map(x => x === undefined ? null : x));
let out = [], hash = 0;
for (let i = 0; i < 400; i++) {
  groups = 0;
  const flags = pick(['', '', 'i', 'm', 'g', 's', 'y', 'im', 'u', 'gi']);
  const body = alt(0);
  let re;
  try { re = new RegExp(body, flags); } catch (e) { out.push(e.name); continue; }
  for (let k = 0; k < 20; k++) {
    const t = text(i < 60 && !/[+*]/.test(body));
    re.lastIndex = rnd(4) ? 0 : rnd(t.length + 2);
    const line = body + ' /' + flags + ' ' + JSON.stringify(t) + ' ' + re.lastIndex + ': ' + show(re.exec(t)) + ' ' + re.lastIndex + ' ' + JSON.stringify(t.replace(re, '<$1>')) + ' ' + t.split(re).length;
    out.push(line);
  }
}
for (const l of out) console.log(l);
