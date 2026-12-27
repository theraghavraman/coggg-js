
// ---- Intl.Collator ----

// Every letter has three numbers: which letter it is, how it differs by its
// accents and how by its shape. Texts are compared by the first of all of
// their letters, then by the second and the third.
const HAN = 1e6, STEP = 1 / 1024, SHAPE = 100;
let O;
function orders() {
  if (O) return O;
  const raw = JSON.parse(nat.text("order")), letters = new Map(), marks = new Map(), ranges = {};
  const read = (code, each) => {
    // How far a letter is from the last one in order and in number.
    let c = 0;
    const re = /([!"#$])(-?[0-9a-z]*)/g;
    for (let m; (m = re.exec(code)); ) { c += m[2] === "" ? 1 : m[2] === "-" ? -1 : parseInt(m[2], 36); each("!\"#$".indexOf(m[1]) + 1, c); }
  };
  let p = 0, s = 0, t = 0, i = 0;
  read(raw.G.marks, (level, c) => { if (level < 3) { s++; t = 0; } else if (level === 3) t++; marks.set(c, i++ < raw.G.nothing ? null : [0, SHAPE + s, t]); });
  s = t = 0;
  const starts = new Map();
  read(raw.G.letters, (level, c) => { if (level === 1) { p++; s = t = 0; starts.set(p, c); } else if (level === 2) { s++; t = 0; } else if (level === 3) t++; letters.set(c, [p, s, t]); });
  for (const [k, two] of Object.entries(raw.G.pairs)) { const c = k.codePointAt(0), [a, b] = [...two.slice(1)].map((x) => letters.get(x.codePointAt(0))), n = (k !== k.toLowerCase() ? 1 : 0) + 4; letters.set(c, two[0] === "2" ? [[a[0], a[1], n], [0, SHAPE * 50, 0], [b[0], b[1], n]] : [[a[0], a[1], SHAPE * 2 + n], [b[0], b[1], SHAPE * 2 + n]]); }
  // Where each script begins: the next one ends it.
  const first = {}, names = raw.T.root.split(" ");
  let k = 0, re = new RegExp(`\\p{Script=${names[0]}}`, "u");
  for (const [n, c] of starts) if (k < names.length && n >= letters.get(97)[0] && re.test(String.fromCodePoint(c))) { first[names[k]] = n; if (++k < names.length) re = new RegExp(`\\p{Script=${names[k]}}`, "u"); }
  names.forEach((n, i) => { ranges[n] = [first[n], first[names[i + 1]] ?? p + 1]; });
  // What counts as space and punctuation comes first.
  O = { ...raw, letters, marks, ranges, signs: letters.get(0x60)[0], start: first.Latn, zero: letters.get(48)[0], tables: new Map() };
  return O;
}
const HANS = { zh: "zh", ja: "ja", ko: "ko" };
function tableOf(l, co) {
  const o = orders(), key = co ? `${l.split("-")[0]}-u-co-${co}` : l;
  let t = o.tables.get(key);
  if (t) return t;
  let r = o.T[key];
  for (let k = key; !r; ) { r = o.T[k]; if (k === "und" || k === "") break; k = k.includes("-") && !co ? k.slice(0, k.lastIndexOf("-")) : co ? l : ""; if (k === l) co = undefined; }
  r ??= {};
  t = { rules: r, own: new Map(), joins: new Map(), at: [], cache: new Map(), han: null };
  const lang = l.split("-")[0];
  if (HANS[lang]) { const h = parts(l); t.han = new Map(); let c = 0x4e00, i = 0; for (const d of o.H[lang === "zh" && (h.script === "Hant" || /TW|HK|MO/.test(h.region ?? "")) ? "zh-Hant" : HANS[lang]].split(" ")) { c += parseInt(d, 36); t.han.set(c, HAN - 1e5 + i++); } }
  // Scripts that come before the others, each in a part of the place before
  // the first letter.
  const lead = r.lead ? r.lead.split(" ") : [];
  if (lang === "zh") lead.push("Hani"); else if (lang === "ja" || lang === "ko") lead.push("Hani");
  if (lead.length) t.at = lead.map((n, i) => { const [a, b] = n === "Hani" ? [HAN - 1e5, HAN + 0x40000] : o.ranges[n]; return [a, b, o.start - 1 + (i + 1) / (lead.length + 2), 1 / (lead.length + 2) / (b - a + 1)]; });
  const rules = [o.G.join, r.rules].filter(Boolean).join("\n").split("\n");
  for (const line of rules) {
    const [before, level, s] = line.split("\t"), add = [];
    for (const e of elements(t, before)) add.push(e.slice());
    const e = () => add[add.length - 1];
    if (level[0] === "-") { e()[1] += level * STEP; e()[2] = 0; } else if (level === "0") { e()[0] -= 0.25; e()[1] = e()[2] = 0; } else if (level === "1") { add.length = 1; e()[0] += STEP; e()[1] = e()[2] = 0; } else if (level === "2") { e()[1] += STEP; e()[2] = 0; } else e()[2] += STEP;
    const put = (text, more) => { text = text.normalize("NFD"); const l = add.map((x) => [x[0], x[1], x[2] + more, more ? 1 : 0]), f = text.codePointAt(0); if (!t.joins.has(f)) t.joins.set(f, []); const j = t.joins.get(f), x = j.findIndex((y) => y[0] === text); if (x >= 0) j.splice(x, 1); j.push([text, l, [...text].slice(1)]); j.sort((a, b) => b[0].length - a[0].length); };
    put(s, 0);
    const up = s.toUpperCase();
    if (up !== s && [...up.normalize("NFD")].length === [...s.normalize("NFD")].length) { if ([...s.normalize("NFC")].length > 1) { const c = [...s], title = c[0].toUpperCase() + c.slice(1).join(""); if (title !== up) put(title, SHAPE / 2); if (r.mixed?.split(" ").includes(s)) put(c[0] + c.slice(1).join("").toUpperCase(), SHAPE / 4); } put(up, SHAPE); }
  }
  // In Hungarian a double one of these is written with its first letter twice.
  if (lang === "hu") for (const p of ["cs", "dz", "dzs", "gy", "ly", "ny", "sz", "ty", "zs"]) for (const s of [p[0] + p, p[0].toUpperCase() + p, (p[0] + p).toUpperCase()]) { const e = elements(t, p).map((x) => [x[0], x[1], x[2] + 4 + (s[0] === p[0] ? 0 : SHAPE)]), f = s.codePointAt(0); if (!t.joins.has(f)) t.joins.set(f, []); t.joins.get(f).push([s, [...e, ...e], [...s].slice(1)]); t.joins.get(f).sort((a, b) => b[0].length - a[0].length); }
  if (r.digits) t.digits = true;
  o.tables.set(key, t);
  return t;
}
const isMark = /\p{M}/u, isHan = /\p{Unified_Ideograph}/u, isDigit = /\p{Nd}/u;
/// The numbers of the letters of a text.
function elements(t, text) {
  const o = orders(), out = [];
  if (/[^\x20-\x7e]/.test(text)) text = text.normalize("NFD");
  let c = [...text];
  for (let i = 0; i < c.length; i++) {
    const n = c[i].codePointAt(0);
    // Vowels of Thai and Lao that are written before their letter.
    if (((n >= 0xe40 && n <= 0xe44) || (n >= 0xec0 && n <= 0xec4)) && i + 1 < c.length && !c[i].done) { const m = c[i + 1].codePointAt(0); if ((m >= 0xe01 && m <= 0xe2e) || (m >= 0xe81 && m <= 0xeae)) { c[i + 1] = Object(c[i]); c[i + 1].done = true; c[i] = String.fromCodePoint(m); i--; continue; } }
    const j = t.joins.get(n);
    if (j) {
      let hit = null;
      for (const x of j) if (x[2].every((y, k) => c[i + 1 + k] === y)) { hit = x; i += x[2].length; break; }
      if (!hit || hit[2].length === 0) {
        // The mark that makes it a letter may stand after others.
        let k = i + 1; while (k < c.length && isMark.test(c[k])) k++;
        for (const x of j) if (x[2].length === 1) { const at = c.indexOf(x[2][0], i + 1); if (at > i && at < k && marksDiffer(c[at], c[at - 1])) { hit = x; c.splice(at, 1); break; } }
      }
      if (hit) { out.push(...hit[1]); continue; }
    }
    let e = o.letters.get(n);
    if (e) {
      if (typeof e[0] === "number") out.push(e); else out.push(...e);
      continue;
    }
    e = o.marks.get(n);
    if (e !== undefined) { if (e) out.push(e); continue; }
    if (isHan.test(c[i])) { out.push([t.han?.get(n) ?? HAN + (n < 0x4e00 || n > 0x9fff ? 0x10000 : 0) + n, 0, 0]); continue; }
    const k = c[i].normalize("NFKD");
    if (k !== c[i]) { for (const x of elements(t, k)) out.push([x[0], x[1], x[2] + 5]); continue; }
    out.push([2 * HAN + n, 0, 0]);
  }
  return out;
}
const marksDiffer = (a, b) => (a + b).normalize("NFD") !== a + b || (b + a).normalize("NFD") !== b + a;
function keyOf(s, text) {
  const t = s.table; let k = s.keys.get(text);
  if (k) return k;
  const o = orders(), a = [], b = [], c = [], cases = [];
  let l = null;
  if (s.numeric && /\d|\p{Nd}/u.test(text)) {
    l = [];
    for (const part of text.split(/(\p{Nd}+)/u)) {
      if (!isDigit.test(part)) { for (const x of elements(t, part)) l.push(x); continue; }
      const d = [...part].map((x) => Math.floor(o.letters.get(x.codePointAt(0))?.[0] ?? o.zero) - o.zero);
      while (d.length > 1 && d[0] === 0) d.shift();
      l.push([o.zero + Math.min(d.length, 1e5) * 1e-6, 0, 0]);
      for (const x of d) l.push([o.zero + x + 0.5, 0, 0]);
    }
  } else l = elements(t, text);
  const upper = s.caseFirst !== "false" || s.sensitivity === "case";
  let skip = false;
  for (const e of l) {
    let p = e[0];
    if (s.ignorePunctuation) { if (p > 0 && p < o.signs) { skip = true; continue; } if (p === 0 && skip) continue; skip = false; }
    if (p) { for (const [from, to, at, scale] of t.at) if (p >= from - 0.5 && p < to - 0.5) { p = at + (p - from + 0.5) * scale; break; } if (t.digits && p >= o.zero && p < o.zero + 10) p += HAN * 3; a.push(p); }
    b.push(e[1]); c.push(e[2]);
    if (upper && p) cases.push(e[3] ?? (e[2] ? caseOf(e) : 0));
  }
  if (t.rules.back) b.reverse();
  k = [a, b, c, cases];
  if (s.keys.size > 20000) s.keys.clear();
  if (text.length < 200) s.keys.set(text, k);
  return k;
}
let shapes;
/// Whether a letter is a capital.
function caseOf(e) {
  if (!shapes) { shapes = new Map(); for (const [c, x] of orders().letters) { const s = String.fromCodePoint(c); if (s !== s.toLowerCase()) for (const y of typeof x[0] === "number" ? [x] : x) shapes.set(y, 1); } }
  return shapes.get(e) ?? 0;
}
const byParts = (a, b) => { const n = Math.min(a.length, b.length); for (let i = 0; i < n; i++) if (a[i] !== b[i]) return a[i] < b[i] ? -1 : 1; return a.length === b.length ? 0 : a.length < b.length ? -1 : 1; };
/// The numbers of the letters of English, where they stand for themselves.
function plainTable(t) {
  const o = orders(), first = new Array(128).fill(0), third = new Array(128).fill(0), next = new Array(128).fill(null);
  for (let c = 32; c < 127; c++) {
    const e = o.letters.get(c); let p = e[0];
    for (const [from, to, at, scale] of t.at) if (p >= from - 0.5 && p < to - 0.5) { p = at + (p - from + 0.5) * scale; break; }
    if (t.digits && c >= 48 && c < 58) p += HAN * 3;
    first[c] = p; third[c] = e[2];
    const j = t.joins.get(c);
    if (j) for (const x of j) { const n = x[2].length ? x[2][0].charCodeAt(0) : 0; if (!n) first[c] = 0; else if (n < 128) (next[c] ??= []).push(n); }
  }
  return [first, third, next];
}
/// Compares texts of plain letters, or says that they are not.
function quickly(s, x, y) {
  const [first, third, next] = (s.table.plain ??= plainTable(s.table)), n = Math.min(x.length, y.length);
  let shape = 0;
  for (let i = 0; i < n; i++) {
    const a = x.charCodeAt(i), b = y.charCodeAt(i);
    if (a > 127 || b > 127) return 2;
    const p = first[a], q = first[b];
    if (p === 0 || q === 0 || (next[a] !== null && next[a].includes(x.charCodeAt(i + 1))) || (next[b] !== null && next[b].includes(y.charCodeAt(i + 1)))) return 2;
    if (p !== q) return p < q ? (y.charCodeAt(i + 1) > 127 || x.charCodeAt(i + 1) > 127 ? 2 : -1) : y.charCodeAt(i + 1) > 127 || x.charCodeAt(i + 1) > 127 ? 2 : 1;
    if (shape === 0 && a !== b) shape = third[a] < third[b] ? -1 : 1;
  }
  const rest = x.length > n ? x : y;
  for (let i = n; i < rest.length; i++) { const a = rest.charCodeAt(i); if (a > 127 || first[a] === 0) return 2; }
  if (x.length !== y.length) return x.length < y.length ? -1 : 1;
  return s.sensitivity === "base" || s.sensitivity === "accent" ? 0 : s.caseFirst === "upper" ? -shape : shape;
}
function collate(s, x, y) {
  if (x === y) return 0;
  if (!s.numeric && !s.ignorePunctuation) { const q = quickly(s, x, y); if (q !== 2) return q; }
  const a = keyOf(s, x), b = keyOf(s, y), k = s.sensitivity;
  let r = byParts(a[0], b[0]);
  if (r || k === "base") return r;
  if (k !== "case") { r = byParts(a[1], b[1]); if (r || k === "accent") return r; }
  if (s.caseFirst !== "false" || k === "case") { r = byParts(a[3], b[3]); if (s.caseFirst === "upper") r = -r; if (r || k === "case") return r; }
  return byParts(a[2], b[2]);
}
const SORTS = { de: ["phonebk"], es: ["trad"], sv: ["trad"] };
const CO = { co: (d, name) => [null, "emoji", "eor", ...(SORTS[name.split("-")[0]] ?? [])], kn: () => ["false", "true"], kf: (d) => [null, "upper", "lower", "false"] };
Object.assign(L, {
  "Collator"(l, o) {
    const wanted = list(l);
    o = looseOptions(o);
    const usage = option(o, "usage", "string", ["sort", "search"], "sort");
    matcher(o);
    const co = typeOption(o, "collation"), numeric = option(o, "numeric", "boolean"), first = option(o, "caseFirst", "string", ["upper", "lower", "false"]);
    const s = resolve(wanted, { co, kn: numeric === undefined ? undefined : String(numeric), kf: first }, ["co", "kf", "kn"], CO);
    s.usage = usage; s.numeric = s.kn === "true";
    s.sensitivity = option(o, "sensitivity", "string", ["base", "accent", "case", "variant"], "variant");
    s.table = tableOf(s.data, s.co === "emoji" || s.co === "eor" ? undefined : s.co);
    s.caseFirst = s.kf ?? s.table.rules.upper ?? "false";
    s.ignorePunctuation = option(o, "ignorePunctuation", "boolean", undefined, !!s.table.rules.ignore);
    s.keys = new Map();
    return s;
  },
  "Collator.supportedLocalesOf": supported,
  "Collator.compare": (s) => (s.bound ??= fn((a, b) => collate(s, String(a), String(b)), "", 2)),
  "Collator.resolvedOptions": (s) => ({ locale: s.locale, usage: s.usage, sensitivity: s.sensitivity, ignorePunctuation: s.ignorePunctuation, collation: s.co ?? "default", numeric: s.numeric, caseFirst: s.caseFirst }),
  "compare"(a, b, l, o) {
    if (o !== undefined || (l !== undefined && typeof l !== "string")) return collate(L.Collator(l, o), a, b);
    let s = quickSorts.get(l);
    if (!s) quickSorts.set(l, (s = L.Collator(l)));
    return collate(s, a, b);
  },
});
const quickSorts = new Map();
