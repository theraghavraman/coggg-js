console.log('2024-05-06'.replace(/(?<y>\d+)-(?<m>\d+)-(?<d>\d+)/, '$<d>/$<m>/$<y>'), 'aBc'.match(/b/i).index, 'a1b22'.match(/\d+/g).join(), [...'k=v;x=y'.matchAll(/(\w)=(\w)/g)].map((m) => m[1] + m[2]).join());
console.log(/^(?:a|ab)(?:c|bcd)(d*)$/.exec('abcd').slice().join('|'), /(?<=\$)\d+/.exec('cost $42')[0], /(?<!\$)\b\d+/.exec('$42 17')[0], /(a)(?=b)\1?/.exec('ab')[0], /\u{1F600}/u.test('😀'), /^.$/u.test('😀'), /^.$/.test('😀'), /[\p{L}--[a-z]]/v.test('a'), /\p{Script=Greek}/u.test('λ'));
const r = /a(\d)/y; r.lastIndex = 2; console.log(r.test('xxa1'), r.lastIndex, r.test('xxa1'), r.flags, String(/[/]\//g), /a.c/s.test('a\nc'), /^b/m.test('a\nb'), 'aaa'.replace(/a/g, (m, i) => i), 'x'.replace(/x/, '$&$&$$'), 'a,b;c'.split(/([,;])/).join('|'));
const e = /(?<year>\d{4})/d.exec('in 1999'); console.log(e.indices[0].join(), e.indices.groups.year.join(), /(?:(?<a>x)|(?<a>y))/.exec('y').groups.a, /(?i:a)b/.test('Ab'), /(?i:a)b/.test('AB'), /(z)((a+)?(b+)?(c))*/.exec('zaacbbbcac').join());
console.log(/^(a+)+$/.test('a'.repeat(24)), /\cJ/.test('\n'), /[\b]/.test('\b'), /\0/.test('\0'), RegExp.escape('a.b*c'), /[^]/.test('\n'), 'İstanbul'.search(/i/i)); try { new RegExp('('); } catch (x) { console.log(x.name); }

// Expressions that are only a text are looked for as one.
{
  const lines = 'one\ntwo\nthree\n', r = /\n/g;
  r.lastIndex = 5;
  console.log(lines.match(r).length, r.lastIndex, 'none'.match(r));
  console.log('abcabcabx'.match(/abc/g), 'aaaaa'.match(/aa/g), 'ΩaΩbΩ'.match(/Ω/g).length, 'xΩ'.match(/x/g));
  console.log('ABab'.match(/ab/gi), 'a.b'.match(/\./g), 'aab'.match(/ab/gy), '😀😀'.match(/\ud83d/g).length, '😀'.match(/\ud83d/gu));
  console.log('x'.repeat(100).match(/x/g).length, ('-'.repeat(70) + 'yz' + '-'.repeat(33) + 'yz').match(/yz/g));
  console.log('a1b2'.match(/([a-z])(\d)/), 'a,b,c'.split(/(,)/));
}

// Methods and getters that a program puts in place of the usual ones, also
// after those were used.
{
  const P = RegExp.prototype, { exec } = P, was = Object.getOwnPropertyDescriptor(P, 'global');
  console.log(String('aa'.match(/a/g)));
  P.exec = () => null;
  console.log('aa'.match(/a/g), 'aa'.match(/a/), 'aa'.replace(/a/, 'b'), 'a,b'.split(/,/).length);
  P.exec = exec;
  console.log(String('aa'.match(/a/g)));
  Object.defineProperty(P, 'global', { get: () => false });
  console.log(String('aa'.match(/a/g)), /a/g.flags === '');
  Object.defineProperty(P, 'global', was);
  console.log(String('aa'.match(/a/g)));
}
