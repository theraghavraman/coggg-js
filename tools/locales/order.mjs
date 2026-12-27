// Makes `src/intl/order.bin`: how letters are sorted, in general and in each
// language. It asks the collation of the program that runs it (Node with all
// of ICU), which is Unicode's.
import fs from "node:fs";
import path from "node:path";
import zlib from "node:zlib";

const here = path.dirname(new URL(import.meta.url).pathname);
const by = (l, s) => new Intl.Collator(l, { sensitivity: s, ignorePunctuation: false, caseFirst: "false" }).compare;
const levels = (l) => [by(l, "base"), by(l, "accent"), by(l, "variant")];
const level = ([p, s, t], a, b) => (p(a, b) ? 1 : s(a, b) ? 2 : t(a, b) ? 3 : 4);
const root = levels("en-US-u-co-standard");
const chr = String.fromCodePoint;

// ---- in general ----

const HAN = /[\p{Unified_Ideograph}]/u, SKIP = /[\p{Cn}\p{Cs}\p{Co}\uAC00-\uD7A3]/u;
const all = [];
for (let c = 0; c < 0x32000; c++) {
  if (c === 0x17000) c = 0x18e00; // Tangut and Khitan come in the order of their numbers.
  const s = chr(c);
  if (SKIP.test(s) || HAN.test(s) || s.normalize("NFD") !== s) continue;
  const k = s.normalize("NFKD");
  if (k !== s && [...k].length > 1) continue;
  all.push(s);
}
// Marks count for nothing at the first level.
const [first] = root, marks = all.filter((s) => first("a" + s, "a") === 0), letters = all.filter((s) => first("a" + s, "a") !== 0);
marks.sort((a, b) => root[2]("a" + a, "a" + b) || a.codePointAt(0) - b.codePointAt(0));
letters.sort((a, b) => root[2](a, b) || a.codePointAt(0) - b.codePointAt(0));
const code = (list, l, before = "") => {
  let last = 0, prev = null, out = [];
  for (const s of list) {
    const c = s.codePointAt(0), d = c - last, n = prev === null ? 1 : level(l, before + prev, before + s);
    out.push("!\"#$"[n - 1] + (d === 1 ? "" : (d < 0 ? "-" : "") + Math.abs(d).toString(36)));
    last = c; prev = s;
  }
  return out.join("");
};
const G = { marks: code(marks, root, "a"), letters: code(letters, root), nothing: marks.filter((s) => root[2]("a" + s, "a") === 0).length };

// Letters that count as two, though nothing else says so.
G.pairs = {};
for (const s of letters) for (const p of ["ss", "ae", "oe", "ao", "au", "av", "ay", "oo", "vy", "ij", "dz", "tc", "ts", "lj", "nj", "ls", "lz", "th", "hv", "tz"]) { const n = level(root, s, p); if (n > 1) G.pairs[s] = n + p; }

// Letters with marks that are letters of their own.
{
  const own = [];
  for (let c = 0xc0; c < 0x3000; c++) { const s = chr(c), b = [...s.normalize("NFD")]; if (b.length > 1 && s === s.toLowerCase() && root[0](s, b[0]) && !b.slice(1).some((m) => first("a" + m, "a"))) own.push(s); }
  own.sort(root[2]);
  // What comes just before each.
  const low = letters.filter((s) => s === s.toLowerCase());
  G.join = own.map((s) => { let a = 0, b = low.length; while (a < b) { const m = (a + b) >> 1; if (root[2](low[m], s) < 0) a = m + 1; else b = m; } let x = low[a - 1]; for (const o of own) if (root[2](o, s) < 0 && root[2](o, x) > 0) x = o; return x + "\t" + level(root, x, s) + "\t" + s; }).join("\n");
  console.log("join", G.join);
}

// ---- Chinese characters ----

const han = [];
for (let c = 0x4e00; c < 0xa000; c++) if (HAN.test(chr(c))) han.push(chr(c));
const hanOrder = (l) => { const c = by(l, "variant"); const x = han.slice().sort((a, b) => c(a, b) || a.codePointAt(0) - b.codePointAt(0)); return x; };
const asNumbers = (x) => { let last = 0x4e00; return x.map((s) => { const d = s.codePointAt(0) - last; last = s.codePointAt(0); return d.toString(36); }).join(" "); };
const H = {};
for (const [k, l] of [["zh", "zh"], ["zh-Hant", "zh-Hant"], ["ja", "ja"], ["ko", "ko"]]) {
  let x = hanOrder(l);
  // The end is most often as it is without this.
  let n = x.length;
  while (n > 1 && x[n - 1].codePointAt(0) > x[n - 2].codePointAt(0)) n--;
  H[k] = asNumbers(x.slice(0, n));
}

// ---- each language ----

const PAIRS = "ch cs dz dzs gy ly ny sz ty zs dž lj nj dd ff ng ll ph rh th dh gj rr sh xh zh aa għ ie gh kh nh tr gi qu tl ts hl ngg ij oe ae ue nk nt mb nd kp gb kw ŋm tch".split(" ");
const SCRIPTS = [...new Set(letters.filter((s) => /\p{L}/u.test(s) && s === s.toLowerCase()).map((s) => s))];
const scriptOf = (s) => names.find(([, r]) => r.test(s))?.[0];
const names = "Latn Grek Cyrl Geor Armn Hebr Arab Thaa Ethi Deva Beng Guru Gujr Orya Taml Telu Knda Mlym Sinh Thai Laoo Tibt Mymr Khmr Mong Hang Hira Bopo Yiii Cher Cans Syrc Nkoo Tfng Olck Mtei Adlm Sund Bali Java Cakm Vaii Lisu".split(" ").map((n) => [n, new RegExp(`\\p{Script=${n}}`, "u")]);
// A letter from the middle stands for all.
const heads = names.map(([n, r]) => { const x = SCRIPTS.filter((s) => r.test(s)); return [n, x[x.length >> 1]]; }).filter((x) => x[1]);
const composed = [];
for (let c = 0x80; c < 0x3000; c++) { const s = chr(c); if (/\p{L}/u.test(s) && s.normalize("NFD") !== s && s === s.toLowerCase()) composed.push(s); }
for (let c = 0x1ea0; c < 0x1f00; c++) { const s = chr(c); if (s.normalize("NFD") !== s && s === s.toLowerCase() && !composed.includes(s)) composed.push(s); }
const signs = all.filter((s) => /\p{M}/u.test(s) && first("a" + s, "a") !== 0);

function longest(seq) {
  // The longest part that is in order, by place.
  const tails = [], prev = new Array(seq.length), idx = [];
  seq.forEach((v, i) => { let a = 0, b = tails.length; while (a < b) { const m = (a + b) >> 1; if (tails[m] < v) a = m + 1; else b = m; } tails[a] = v; idx[a] = i; prev[i] = a ? idx[a - 1] : -1; });
  const keep = new Set(); let k = idx[tails.length - 1]; while (k !== undefined && k >= 0) { keep.add(k); k = prev[k]; }
  return keep;
}
function tailor(l) {
  const L = levels(l), r = {};
  // Accents from the end, as in Canada.
  if (L[1]("cote\u0301", "co\u0302te") > 0) r.back = 1;
  const order = heads.slice().sort((a, b) => L[2](a[1], b[1])).map((x) => x[0]), usual = heads.slice().sort((a, b) => root[2](a[1], b[1])).map((x) => x[0]);
  // Scripts that come before all others.
  const lead = [];
  for (let i = 0; i < order.length; i++) { if (order.slice(i).join() === usual.filter((x) => !lead.includes(x)).join()) break; lead.push(order[i]); }
  if (lead.length) r.lead = lead.join(" ");
  const digits = L[2]("0", heads.find((x) => x[0] === order[0])[1]) > 0 !== root[2]("0", heads.find((x) => x[0] === usual[0])[1]) > 0; if (digits) r.digits = 1;
  const mine = new Set(["Latn", ...lead, scriptOf(sample(l)) ?? "Latn"]);
  const group = (list) => list.filter((s) => mine.has(scriptOf(s)));
  const base = [...group(SCRIPTS), ...group(composed), ...group(signs)].filter((s) => s === s.toLowerCase());
  // Two letters are one when they are not what they are with something between
  // them that counts for nothing.
  const one = (p) => { const c = [...p]; return c.slice(1).every((_, i) => L[0](p, c.slice(0, i + 1).join("") + "\u034f" + c.slice(i + 1).join("")) !== 0); };
  const pairs = PAIRS.filter(one), mixed = pairs.filter((p) => one(p[0] + p.slice(1).toUpperCase()));
  // Marks that are letters of their own here.
  const heavy = marks.filter((s) => mine.has(scriptOf(s)) && L[0]("a" + s, "a") !== 0);
  const words = [...base, ...pairs, ...heavy];
  const was = words.slice().sort((a, b) => root[2](a, b) || (a < b ? -1 : 1)), place = new Map(was.map((s, i) => [s, i]));
  const is = words.slice().sort((a, b) => L[2](a, b) || (a < b ? -1 : 1));
  // Scripts may be somewhere else as a whole: look at each by itself.
  const t = [];
  for (const sc of mine) {
    const x = is.filter((s) => scriptOf(s) === sc), y = was.filter((s) => scriptOf(s) === sc), at = new Map(y.map((s, i) => [s, i]));
    const keep = longest(x.map((s) => at.get(s)));
    const stays = (i) => keep.has(i) && !pairs.includes(x[i]) && !heavy.includes(x[i]), done = new Set();
    x.forEach((s, i) => {
      if (done.has(i)) return;
      const n = i ? level(L, x[i - 1], s) : 1, before = i ? x[i - 1] : "";
      const old = at.get(s), m = old ? level(root, y[old - 1], s) : 1;
      const changed = !keep.has(i) || pairs.includes(s) || heavy.includes(s) || (i && old && y[old - 1] === before && n !== m);
      if (changed && n === 1) {
        // Before another way to write the same letter, or first of all.
        let j = i + 1; while (j < x.length && !stays(j) && level(L, x[j - 1], x[j]) > 1) j++;
        if (j < x.length && x[j].normalize("NFD").length === 1 && level(L, x[j - 1], x[j]) > 1) { for (let k = i; k < j; k++) { t.push([x[k], -(j - k), x[j]]); done.add(k); } return; }
        if (!i) { while (j < x.length && !stays(j)) j++; t.push([s, 0, x[j]]); return; }
      }
      if (changed && n < 4 && (n === 1 || !r.back)) t.push([s, n, before]);
    });
  }
  if (t.length) r.rules = t.map(([s, n, b]) => b + "\t" + n + "\t" + s).join("\n");
  if (mixed.length) r.mixed = mixed.join(" ");
  const o = new Intl.Collator(l).resolvedOptions();
  if (o.caseFirst !== "false") r.upper = o.caseFirst;
  if (o.ignorePunctuation) r.ignore = 1;
  return r;
}
const sample = (l) => { try { return new Intl.DisplayNames(l, { type: "language" }).of("en") ?? "a"; } catch { return "a"; } };
const T = { root: heads.slice().sort((a, b) => root[2](a[1], b[1])).map((x) => x[0]).join(" ") };
const list = fs.readFileSync(path.join(here, "../../src/intl/locales.bin"));
const size = list.readUInt32LE(0), locales = list.subarray(4, 4 + size).toString().split("\n").map((x) => x.split(" ")[0]).filter((x) => x !== "general" && x !== "und");
for (const l of locales) {
  if (Intl.Collator.supportedLocalesOf(l).length === 0) continue;
  const r = tailor(l), up = l.includes("-") ? T[l.slice(0, l.lastIndexOf("-"))] : undefined;
  if (JSON.stringify(r) !== JSON.stringify(up ?? {})) T[l] = r;
}
for (const l of ["de-u-co-phonebk", "es-u-co-trad", "zh-u-co-stroke", "sv-u-co-trad"]) T[l] = tailor(l);
const raw = { G, H, T };
if (process.argv[2]) for (const l of process.argv.slice(2)) console.log(l, JSON.stringify(T[l], null, 1));
const text = Buffer.from(JSON.stringify(raw)), b = zlib.deflateRawSync(text, { level: 9 });
const head = Buffer.from(`order ${b.length} ${text.length}`), n = Buffer.alloc(4); n.writeUInt32LE(head.length);
fs.writeFileSync(path.join(here, "../../src/intl/order.bin"), Buffer.concat([n, head, b]));
console.log("order", b.length, text.length, "letters", letters.length, "marks", marks.length, "nothing", G.nothing, "tailored", Object.keys(T).length, JSON.stringify(G.pairs).slice(0, 400));
for (const k in H) console.log(k, H[k].length);
