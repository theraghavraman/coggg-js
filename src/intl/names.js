
// ---- lists ----

const { Locale: LOCALE, Segments: SEGMENTS, SegmentIterator: ITERATOR } = nat.class;
/// A pattern like "{0} and {1}" with parts in the places.
function fill(t, values) {
  const r = [];
  for (const x of t.split(/(\{\d\})/)) if (/^\{\d\}$/.test(x)) r.push(...values[+x[1]]); else if (x) r.push({ type: "literal", value: x });
  return r;
}
function joined(l, kind, width, items) {
  const [two, start, middle, end] = data(l, "l")[kind][width];
  const n = items.length;
  if (n === 0) return [];
  if (n === 1) return items[0];
  // Spanish says "e" before an "i", and "u" before an "o".
  const last = text(items[n - 1]), fix = (t) => {
    if (l === "es" || l.startsWith("es-")) { if (/ y \{1\}/.test(t) && /^(i|hi(?!e|a))/i.test(last)) return t.replace(" y {1}", " e {1}"); if (/ o \{1\}/.test(t) && /^(o|ho|8|11(\D|$))/i.test(last)) return t.replace(" o {1}", " u {1}"); }
    if ((l === "he" || l === "iw") && /ו\{1\}/.test(t) && !/^[\u0590-\u05FF]/.test(last)) return t.replace("ו{1}", "ו-{1}");
    return t;
  };
  if (n === 2) return fill(fix(two), items);
  let r = fill(fix(end), [items[n - 2], items[n - 1]]);
  for (let i = n - 3; i >= 0; i--) r = fill(i === 0 ? start : middle, [items[i], r]);
  return r;
}
const LISTS = { conjunction: "c", disjunction: "d", unit: "u" };
const strings = (v) => { if (v === undefined) return []; const r = []; for (const x of v) { if (typeof x !== "string") wrong("Iterable yielded a value which is not a string"); r.push(x); } return r; };
const listParts = (s, v) => glueLiterals(joined(s.data, LISTS[s.type], WIDTH[s.style], strings(v).map((x) => [{ type: "element", value: x }])));
const glueLiterals = (l) => glue(l);
Object.assign(L, {
  "ListFormat"(l, o) {
    const wanted = list(l);
    o = optionsOf(o);
    matcher(o);
    const s = resolve(wanted, {}, [], {});
    s.type = option(o, "type", "string", ["conjunction", "disjunction", "unit"], "conjunction");
    s.style = option(o, "style", "string", ["long", "short", "narrow"], "long");
    return s;
  },
  "ListFormat.supportedLocalesOf": supported,
  "ListFormat.format": (s, v) => text(listParts(s, v)),
  "ListFormat.formatToParts": (s, v) => listParts(s, v),
  "ListFormat.resolvedOptions": (s) => ({ locale: s.locale, type: s.type, style: s.style }),
});

// ---- "in 3 days", "yesterday" ----

const RELATIVE = ["second", "minute", "hour", "day", "week", "month", "quarter", "year"];
function relative(s, v, unit) {
  v = Number(v); unit = String(unit);
  if (unit.endsWith("s")) unit = unit.slice(0, -1);
  if (!RELATIVE.includes(unit)) range(`Invalid unit argument for format() '${unit}'`);
  if (!Number.isFinite(v)) range("Invalid number");
  const t = data(s.data, "r")[unit][WIDTH[s.style]];
  if (s.numeric === "auto") { const k = Object.is(v, -0) ? "0" : String(v), w = t[k]; if (w !== undefined && w !== null) return [{ type: "literal", value: w }]; }
  const back = v < 0 || Object.is(v, -0), x = pieces(s.nf, fromNumber(Math.abs(v))), forms = t[back ? "p" : "f"];
  return glue(fill(forms[x.plural] ?? forms.other, [[...x.a, ...x.m, ...x.b].map((p) => ({ ...p, unit }))]));
}
Object.assign(L, {
  "RelativeTimeFormat"(l, o) {
    const wanted = list(l);
    o = looseOptions(o);
    matcher(o);
    const nu = typeOption(o, "numberingSystem");
    const s = resolve(wanted, { nu }, ["nu"], NU);
    s.style = option(o, "style", "string", ["long", "short", "narrow"], "long");
    s.numeric = option(o, "numeric", "string", ["always", "auto"], "always");
    s.nf = numberOptions(s.locale, { numberingSystem: s.nu });
    return s;
  },
  "RelativeTimeFormat.supportedLocalesOf": supported,
  "RelativeTimeFormat.format": (s, v, u) => text(relative(s, v, u)),
  "RelativeTimeFormat.formatToParts": (s, v, u) => relative(s, v, u).map(({ type, value, unit }) => (unit ? { type, value, unit } : { type, value })),
  "RelativeTimeFormat.resolvedOptions": (s) => ({ locale: s.locale, style: s.style, numeric: s.numeric, numberingSystem: s.nu }),
});

// ---- names of languages, places and so on ----

const FIELDS = ["era", "year", "quarter", "month", "weekOfYear", "weekday", "day", "dayPeriod", "hour", "minute", "second", "timeZoneName"];
function languageName(s, tag) {
  const r = parts(tag);
  if (!r || r.u || r.t || r.x || r.ext.length) range("Invalid argument to Intl.DisplayNames.prototype.of");
  canonicalize(r);
  const N = data(s.data, "N"), short = s.style !== "long", name = (t) => (short && N.ls && N.ls[t]) || N.l[t];
  const { language: l, script: c, region: g } = r;
  let head, rest = [c, g];
  if (s.languageDisplay === "dialect") {
    if (c && g && name(`${l}-${c}-${g}`)) { head = name(`${l}-${c}-${g}`); rest = []; } else if (c && !g && name(`${l}-${c}`)) { head = name(`${l}-${c}`); rest = [undefined, g]; } else if (g && name(`${l}-${g}`)) { head = name(`${l}-${g}`); rest = [c, undefined]; }
  }
  if (!head) head = name(l);
  if (!head) { if (s.fallback === "none") return undefined; head = l; if (!rest[0] && !rest[1] && !r.variants.length) return l; }
  const add = [];
  if (rest[0]) add.push(N.s[rest[0]] ?? rest[0]);
  if (rest[1]) add.push((short && N.rs && N.rs[rest[1]]) || N.r[rest[1]] || rest[1]);
  for (const v of r.variants) add.push(v.toUpperCase());
  if (!add.length) return head;
  const [p, sep] = N.p, open = p.includes("(") ? ["(", "[", ")", "]"] : null, tidy = (x) => (open ? x.replaceAll("(", "[").replaceAll(")", "]") : x);
  return p.replace("{0}", () => head).replace("{1}", () => add.map(tidy).reduce((a, b) => sep.replace("{0}", () => a).replace("{1}", () => b)));
}
Object.assign(L, {
  "DisplayNames"(l, o) {
    const wanted = list(l);
    if (o === undefined) wrong("Required option \"type\" must not be undefined");
    o = object(o);
    matcher(o);
    const s = resolve(wanted, {}, [], {});
    s.style = option(o, "style", "string", ["narrow", "short", "long"], "long");
    s.type = option(o, "type", "string", ["language", "region", "script", "currency", "calendar", "dateTimeField"]);
    if (s.type === undefined) wrong("Required option \"type\" must not be undefined");
    s.fallback = option(o, "fallback", "string", ["code", "none"], "code");
    const d = option(o, "languageDisplay", "string", ["dialect", "standard"], "dialect");
    if (s.type === "language") s.languageDisplay = d;
    return s;
  },
  "DisplayNames.supportedLocalesOf": supported,
  "DisplayNames.of"(s, code) {
    code = String(code);
    const bad = () => range("Invalid argument to Intl.DisplayNames.prototype.of"), N = data(s.data, "N"), or = (v) => (v === undefined || v === null ? (s.fallback === "code" ? code : undefined) : v);
    switch (s.type) {
      case "language": return languageName(s, code);
      case "region": if (!isRegion(code)) bad(); code = code.toUpperCase(); return or((s.style !== "long" && N.rs && N.rs[code]) || N.r[code]);
      case "script": if (!isScript(code)) bad(); code = title(code); return or((N.ss && N.ss[code]) || N.s[code]);
      case "currency": { if (!/^[a-z]{3}$/i.test(code)) bad(); code = code.toUpperCase(); const c = data(s.data, "u")[code]; return or(!c ? undefined : s.style === "long" ? c.d : s.style === "narrow" ? c.n ?? c.s : c.s); }
      case "calendar": if (!isType(code)) bad(); code = code.toLowerCase(); return or(N.c[CLDR[code] ?? code]);
      default: if (!FIELDS.includes(code)) bad(); return or(data(s.data, "f")[code][WIDTH[s.style]]);
    }
  },
  "DisplayNames.resolvedOptions"(s) { const r = { locale: s.locale, style: s.style, type: s.type, fallback: s.fallback }; if (s.languageDisplay) r.languageDisplay = s.languageDisplay; return r; },
});

// ---- how long something takes ----

const SPANS = ["years", "months", "weeks", "days", "hours", "minutes", "seconds", "milliseconds", "microseconds", "nanoseconds"];
const single = (u) => u.slice(0, -1);
/// The fields of a duration, from an object or a text like "PT3M".
function duration(v) {
  const s = state(v);
  if (s && s[0] === nat.class.Duration) return s[1];
  if (typeof v === "string") return textDuration(v);
  if (v === null || typeof v !== "object") wrong("The duration is not an object");
  const r = {}; let any = false;
  for (const u of SPANS.slice().sort()) { const x = v[u]; if (x !== undefined) { any = true; const n = Number(x); if (!Number.isInteger(n)) range(`${u} must be a whole number`); r[u] = n + 0; } }
  if (!any) wrong("The duration has no fields");
  const d = Object.fromEntries(SPANS.map((u) => [u, r[u] ?? 0]));
  if (!fits(d)) range("The duration is out of range");
  return d;
}
function fits(d) {
  let sign = 0;
  for (const u of SPANS) { const x = d[u]; if (!Number.isFinite(x)) return false; if (x) { const s = x < 0 ? -1 : 1; if (sign && s !== sign) return false; sign = s; } }
  if (Math.abs(d.years) >= 2 ** 32 || Math.abs(d.months) >= 2 ** 32 || Math.abs(d.weeks) >= 2 ** 32) return false;
  const ns = BigInt(d.days) * 86400000000000n + BigInt(d.hours) * 3600000000000n + BigInt(d.minutes) * 60000000000n + BigInt(d.seconds) * 1000000000n + BigInt(d.milliseconds) * 1000000n + BigInt(d.microseconds) * 1000n + BigInt(d.nanoseconds);
  return (ns < 0n ? -ns : ns) < 2n ** 53n * 1000000000n;
}
function textDuration(t) {
  const m = /^([+\-])?P(?:(\d+)Y)?(?:(\d+)M)?(?:(\d+)W)?(?:(\d+)D)?(?:T(?=\d)(?:(\d+)(?:[.,](\d{1,9}))?H)?(?:(\d+)(?:[.,](\d{1,9}))?M)?(?:(\d+)(?:[.,](\d{1,9}))?S)?)?$/i.exec(t);
  if (!m || /P$/i.test(t) || (m[7] !== undefined && (m[8] !== undefined || m[10] !== undefined)) || (m[9] !== undefined && m[10] !== undefined)) range(`Invalid duration: ${t}`);
  const f = m[1] === "-" ? -1 : 1, n = (x) => (x === undefined ? 0 : Number(x)), frac = (x) => BigInt((x ?? "0").padEnd(9, "0"));
  let ns = 0n;
  if (m[7]) ns = frac(m[7]) * 3600n; else if (m[9]) ns = frac(m[9]) * 60n; else if (m[11]) ns = frac(m[11]);
  let min = n(m[8]), sec = n(m[10]);
  if (m[7]) { min = Number(ns / 60000000000n); ns %= 60000000000n; }
  if (m[7] || m[9]) { sec = Number(ns / 1000000000n); ns %= 1000000000n; }
  const d = { years: n(m[2]), months: n(m[3]), weeks: n(m[4]), days: n(m[5]), hours: n(m[6]), minutes: min, seconds: sec, milliseconds: Number(ns / 1000000n), microseconds: Number((ns / 1000n) % 1000n), nanoseconds: Number(ns % 1000n) };
  for (const u of SPANS) d[u] = d[u] * f + 0;
  if (!fits(d)) range("The duration is out of range");
  return d;
}
const TWO = ["numeric", "2-digit"];
function durationParts(s, d) {
  const groups = [], sep = data(s.data, "s")[data(s.data, "n")[0]][10], neg = SPANS.some((u) => d[u] < 0);
  let digital = false, signed = false, first = true;
  const join = (u, l) => (digital ? (groups[groups.length - 1].push({ type: "literal", value: sep }, ...l.map((p) => ({ ...p, unit: u })))) : groups.push(l.map((p) => ({ ...p, unit: u }))));
  for (let i = 0; i < SPANS.length; i++) {
    const u = SPANS[i], { style, display } = s.units[u];
    let v = d[u], o = { numberingSystem: s.nu }, last = false, n = null;
    const next = s.units[SPANS[i + 1]];
    if (["seconds", "milliseconds", "microseconds"].includes(u) && next.style === "fractional") {
      // What is smaller comes after the point.
      const small = SPANS.slice(i), size = { seconds: 9, milliseconds: 6, microseconds: 3 }[u];
      let ns = 0n; for (const x of small) ns = ns * 1000n + BigInt(d[x]);
      const t = (ns < 0n ? -ns : ns).toString().padStart(size + 1, "0");
      n = fromText((ns < 0n ? "-" : "") + t.slice(0, -size) + "." + t.slice(-size));
      v = ns === 0n ? 0 : ns < 0n ? -1 : 1;
      o.maximumFractionDigits = s.digits ?? 9; o.minimumFractionDigits = s.digits ?? 0; o.roundingMode = "trunc"; last = true;
    }
    let needed = false;
    if (u === "minutes" && digital) needed = s.units.seconds.display === "always" || d.seconds !== 0 || d.milliseconds !== 0 || d.microseconds !== 0 || d.nanoseconds !== 0;
    if (v !== 0 || display !== "auto" || needed) {
      if (signed) o.signDisplay = "never"; else { signed = true; if (v === 0 && neg) { v = -0; if (n) n = { ...n, neg: true }; } }
      if (style === "2-digit") o.minimumIntegerDigits = 2;
      const num = TWO.includes(style);
      if (num) o.useGrouping = false; else { o.style = "unit"; o.unit = single(u); o.unitDisplay = style; }
      const l = numberParts(numberOptions(s.locale, o), n ?? fromNumber(v));
      if (num) { join(single(u), l); digital = true; } else groups.push(l.map((p) => ({ ...p, unit: single(u) })));
      first = false;
    } else if (TWO.includes(style) && digital && false) digital = false;
    if (last) break;
  }
  void first;
  return glue(joined(s.data, "u", { long: 0, short: 1, narrow: 2, digital: 1 }[s.style], groups));
}
Object.assign(L, {
  "DurationFormat"(l, o) {
    const wanted = list(l);
    o = optionsOf(o);
    matcher(o);
    const nu = typeOption(o, "numberingSystem");
    const s = resolve(wanted, { nu }, ["nu"], NU);
    s.style = option(o, "style", "string", ["long", "short", "narrow", "digital"], "short");
    s.units = {};
    let before = "";
    for (const u of SPANS) {
      const date = SPANS.indexOf(u) < 4, sub = SPANS.indexOf(u) > 6;
      const styles = ["long", "short", "narrow", ...(date ? [] : ["numeric", ...(sub ? [] : ["2-digit"])])];
      let style = option(o, u, "string", styles), show = "always";
      if (style === undefined) {
        if (s.style === "digital") { if (!["hours", "minutes", "seconds"].includes(u)) show = "auto"; style = date ? "short" : "numeric"; } else if (["fractional", "numeric", "2-digit"].includes(before)) { if (u !== "minutes" && u !== "seconds") show = "auto"; style = "numeric"; } else { show = "auto"; style = s.style; }
      }
      if (style === "numeric" && sub) { style = "fractional"; show = "auto"; }
      const display = option(o, u + "Display", "string", ["auto", "always"], show);
      if (display === "always" && style === "fractional") range(`${u}Display can't be "always" with fractions`);
      if (before === "fractional" && style !== "fractional") range(`${u} must be numeric after another unit that is`);
      if (TWO.includes(before)) { if (style !== "fractional" && !TWO.includes(style)) range(`${u} must be numeric after another unit that is`); if (u === "minutes" || u === "seconds") style = "2-digit"; }
      s.units[u] = { style, display };
      before = style;
    }
    s.digits = numberOption(o, "fractionalDigits", 0, 9, undefined);
    return s;
  },
  "DurationFormat.supportedLocalesOf": supported,
  "DurationFormat.format": (s, d) => text(durationParts(s, duration(d))),
  "DurationFormat.formatToParts": (s, d) => durationParts(s, duration(d)).map(({ type, value, unit }) => (unit ? { type, value, unit } : { type, value })),
  "DurationFormat.resolvedOptions"(s) {
    const r = { locale: s.locale, numberingSystem: s.nu, style: s.style };
    for (const u of SPANS) { r[u] = s.units[u].style === "fractional" ? "numeric" : s.units[u].style; r[u + "Display"] = s.units[u].display; }
    if (s.digits !== undefined) r.fractionalDigits = s.digits;
    return r;
  },
});
