
// ---- numbers as digits ----

// `{ neg, d, e }`: 0.d × 10^e, `d` without zeros at either end; "" is zero.
// `odd` is "nan" or "infinity".
function trimmed(neg, d, e) {
  let i = 0, n = d.length;
  while (n && d[n - 1] === "0") n--;
  while (i < n && d[i] === "0") i++;
  return i === n ? { neg, d: "", e: 0 } : { neg, d: d.slice(i, n), e: e - i };
}
function fromText(s) {
  const m = /^([+-]?)(\d*)(?:\.(\d*))?(?:e([+-]?\d+))?$/i.exec(s);
  return trimmed(m[1] === "-", m[2] + (m[3] ?? ""), m[2].length + (m[4] ? Number(m[4]) : 0));
}
function fromNumber(x) {
  if (x !== x) return { neg: false, odd: "nan", d: "", e: 0 };
  if (x === Infinity || x === -Infinity) return { neg: x < 0, odd: "infinity", d: "", e: 0 };
  const n = fromText(String(x));
  if (Object.is(x, -0)) n.neg = true;
  return n;
}
/// What `format` does with its argument; texts keep all their digits.
function numeric(v) {
  if (typeof v === "object" || typeof v === "function") v = v === null ? null : primitive(v);
  if (typeof v === "bigint") return fromText(String(v));
  if (typeof v === "string") {
    const t = v.trim();
    if (/^[+-]?(\d+\.?\d*|\.\d+)(e[+-]?\d+)?$/i.test(t)) { const n = fromText(t); return Math.abs(n.e) > 400 ? fromNumber(Number(t)) : n; }
    return fromNumber(Number(v));
  }
  return fromNumber(Number(v));
}
const primitive = (o) => { const f = o[Symbol.toPrimitive]; if (f !== undefined && f !== null) { const v = f.call(o, "number"); if (v === null || (typeof v !== "object" && typeof v !== "function")) return v; wrong("Cannot convert object to primitive value"); } for (const k of ["valueOf", "toString"]) { const g = o[k]; if (typeof g === "function") { const v = g.call(o); if (v === null || (typeof v !== "object" && typeof v !== "function")) return v; } } return wrong("Cannot convert object to primitive value"); };

const isBefore = (a, b) => { const n = Math.max(a.length, b.length); a = a.padEnd(n, "0"); b = b.padEnd(n, "0"); return a < b ? -1 : a > b ? 1 : 0; };
/// Round so that nothing is left behind place `at` after the decimal point.
/// Of the digit there only multiples of `step` stay.
function round(n, at, mode, step = 1) {
  if (n.odd || !n.d) return n;
  const keep = n.e + at; // digits
  if (step === 1 && keep >= n.d.length) return n;
  let head = keep <= 0 ? "0" : n.d.slice(0, keep).padEnd(keep, "0"), rest = keep < 0 ? "0".repeat(-keep) + n.d : n.d.slice(keep), half;
  let whole = BigInt(head);
  if (step > 1) {
    const s = BigInt(step), over = whole % s;
    whole -= over;
    // How much of a step it is, in digits after the point.
    const width = String(step).length + rest.length, part = (over.toString() + rest).padStart(width, "0");
    const a = BigInt(part), b = s * 10n ** BigInt(rest.length);
    if (a === 0n) return trimmed(n.neg, whole.toString(), whole.toString().length - at);
    half = 2n * a < b ? -1 : 2n * a > b ? 1 : 0;
  } else {
    if (/^0*$/.test(rest)) return n;
    half = isBefore(rest, "5");
  }
  const odd = (whole / BigInt(step)) % 2n === 1n;
  let up;
  switch (mode) {
    case "ceil": up = !n.neg; break;
    case "floor": up = n.neg; break;
    case "expand": up = true; break;
    case "trunc": up = false; break;
    case "halfCeil": up = half > 0 || (half === 0 && !n.neg); break;
    case "halfFloor": up = half > 0 || (half === 0 && n.neg); break;
    case "halfTrunc": up = half > 0; break;
    case "halfEven": up = half > 0 || (half === 0 && odd); break;
    default: up = half >= 0;
  }
  if (up) whole += BigInt(step);
  const s = whole.toString();
  return trimmed(n.neg, s, s.length - at);
}
/// The digits before and after the point, with at least so many.
function digits(n, minInt, minFrac) {
  const int = n.e > 0 ? n.d.slice(0, n.e).padEnd(n.e, "0") : "", frac = n.e >= 0 ? n.d.slice(n.e) : "0".repeat(-n.e) + n.d;
  return [(int || (n.d && minInt === 0 ? "" : "0")).padStart(minInt, "0"), (n.d ? frac : "").padEnd(minFrac, "0")];
}
const magnitude = (n) => (n.d ? n.e - 1 : 0);
/// Round as the options for digits say. Gives the number and how many digits
/// to show at least.
function rounded(n, o) {
  const bySig = () => { const r = round(n, o.maxSig - magnitude(n) - 1, o.mode); return { n: r, min: Math.max(0, o.minSig - 1 - magnitude(r)), at: o.maxSig - magnitude(n) - 1 }; };
  const byFrac = () => ({ n: round(n, o.maxFrac, o.mode, o.step), min: o.minFrac, at: o.maxFrac });
  let r;
  if (n.odd) return { n, int: "", frac: "" };
  if (o.type === "sig") r = bySig();
  else if (o.type === "frac") r = byFrac();
  else {
    const s = bySig(), f = byFrac();
    // Which one shows more places?
    const sig = o.type === "more" ? s.at > f.at : s.at <= f.at;
    r = sig || (o.type === "more" && s.at === f.at) ? s : f;
  }
  let [int, frac] = digits(r.n, o.minInt, r.min);
  if (o.trailing === "stripIfInteger" && /^0*$/.test(frac)) frac = "";
  return { n: r.n, int, frac };
}
const MODES = ["ceil", "floor", "expand", "trunc", "halfCeil", "halfFloor", "halfExpand", "halfTrunc", "halfEven"];
const STEPS = [1, 2, 5, 10, 20, 25, 50, 100, 200, 250, 500, 1000, 2000, 2500, 5000];
function digitOptions(o, minUsual, maxUsual, notation, priority = true) {
  const r = { minInt: numberOption(o, "minimumIntegerDigits", 1, 21, 1) };
  let mnfd = o.minimumFractionDigits, mxfd = o.maximumFractionDigits, mnsd = o.minimumSignificantDigits, mxsd = o.maximumSignificantDigits;
  r.step = numberOption(o, "roundingIncrement", 1, 5000, 1);
  if (!STEPS.includes(r.step)) range("roundingIncrement value is out of range.");
  r.mode = option(o, "roundingMode", "string", MODES, "halfExpand");
  const p = option(o, "roundingPriority", "string", ["auto", "morePrecision", "lessPrecision"], "auto");
  r.trailing = option(o, "trailingZeroDisplay", "string", ["auto", "stripIfInteger"], "auto");
  if (r.step !== 1) maxUsual = minUsual;
  const hasSig = mnsd !== undefined || mxsd !== undefined, hasFrac = mnfd !== undefined || mxfd !== undefined;
  let sig = true, frac = true;
  if (p === "auto") { sig = hasSig; if (sig || (!hasFrac && notation === "compact")) frac = false; }
  if (sig) {
    if (hasSig) { r.minSig = within(mnsd, "minimumSignificantDigits", 1, 21, 1); r.maxSig = within(mxsd, "maximumSignificantDigits", r.minSig, 21, 21); } else { r.minSig = 1; r.maxSig = 21; }
  }
  if (frac) {
    if (hasFrac) {
      mnfd = within(mnfd, "minimumFractionDigits", 0, 100, undefined); mxfd = within(mxfd, "maximumFractionDigits", 0, 100, undefined);
      if (mnfd === undefined) mnfd = Math.min(minUsual, mxfd);
      else if (mxfd === undefined) mxfd = Math.max(maxUsual, mnfd);
      else if (mnfd > mxfd) range("maximumFractionDigits value is out of range.");
      r.minFrac = mnfd; r.maxFrac = mxfd;
    } else { r.minFrac = minUsual; r.maxFrac = maxUsual; }
  }
  if (!sig && !frac) Object.assign(r, { minFrac: 0, maxFrac: 0, minSig: 1, maxSig: 2, type: "more", priority: "morePrecision" });
  else if (p !== "auto") { r.type = p === "morePrecision" ? "more" : "less"; r.priority = p; } else { r.type = hasSig ? "sig" : "frac"; r.priority = "auto"; }
  if (r.step !== 1) {
    if (r.type !== "frac") wrong("roundingIncrement value is invalid.");
    if (r.maxFrac !== r.minFrac) range("roundingIncrement value is out of range.");
  }
  return r;
}

// ---- one or many ----

const RULES = [byKey(G.plurals), byKey(G.ordinals)], rules = new Map();
function rulesOf(l, ordinal) {
  const k = l + ordinal;
  let r = rules.get(k);
  if (r) return r;
  let t; for (let x = l; t === undefined; x = parentOf(x)) { t = RULES[+ordinal].get(x); if (x === "und") break; }
  // "one:i = 1 and v = 0;few:…" becomes a function for each.
  r = (t ? t.split(";") : []).map((x) => {
    const [name, cond] = x.split(":");
    const any = cond.split(" or ").map((a) => a.split(" and ").map((c) => {
      const [, v, mod, not, set] = /^([nivwftce])(?: % (\d+))? (!?=) (.+)$/.exec(c);
      const all = set.split(",").map((y) => y.split("..").map(Number));
      return (o) => { let y = o[v]; if (mod) y %= +mod; return all.some(([a, b = a]) => y >= a && y <= b && Number.isInteger(y)) !== (not === "!="); };
    }));
    return [name, (o) => any.some((a) => a.every((c) => c(o)))];
  });
  rules.set(k, r);
  return r;
}
/// The kind of number something is, from its digits.
function pluralOf(l, int, frac, ordinal = false, c = 0) {
  if (c) { const all = int + frac; int = (int + frac.slice(0, c)).padEnd(int.length + c, "0"); frac = frac.slice(c); void all; }
  const t = frac.replace(/0+$/, "");
  const big = int.length > 15 ? int.slice(-9) : int;
  const o = { i: Number(big) + (int.length > 15 ? 1e9 : 0), v: frac.length, w: t.length, f: Number(frac.slice(0, 15)), t: Number(t.slice(0, 15)), c, e: c };
  o.n = Number((big || "0") + (t ? "." + t : "")) + (int.length > 15 ? 1e9 : 0);
  for (const [name, is] of rulesOf(l, ordinal)) if (is(o)) return name;
  return "other";
}
const RANGES = byKey(G.ranges);
const rangeOf = (l, a, b) => { let t; for (let x = l; t === undefined; x = parentOf(x)) { t = RANGES.get(x); if (x === "und") break; } for (const r of t ? t.split(";") : []) { const [p, q, v] = r.split(" "); if (p === a && q === b) return v; } return "other"; };
Object.assign(L, {
  "PluralRules"(l, o) {
    o = looseOptions(o);
    const wanted = list(l);
    matcher(o);
    const s = { type: option(o, "type", "string", ["cardinal", "ordinal"], "cardinal"), notation: option(o, "notation", "string", ["standard", "scientific", "engineering", "compact"], "standard") };
    s.show = option(o, "compactDisplay", "string", ["short", "long"], "short");
    s.o = digitOptions(o, 0, 3, s.notation);
    Object.assign(s, resolve(wanted, {}, [], {}));
    return s;
  },
  "PluralRules.supportedLocalesOf": supported,
  "PluralRules.select": (s, v) => chosen(s, fromNumber(Number(v))),
  "PluralRules.selectRange"(s, a, b) {
    if (a === undefined || b === undefined) wrong("Both numbers are needed");
    a = Number(a); b = Number(b);
    if (a !== a || b !== b) range("Not a number");
    return rangeOf(s.data, chosen(s, fromNumber(a)), chosen(s, fromNumber(b)));
  },
  "PluralRules.resolvedOptions"(s) {
    const r = { locale: s.locale, type: s.type, notation: s.notation };
    if (s.notation === "compact") r.compactDisplay = s.show;
    showDigits(r, s.o);
    const all = new Set([...rulesOf(s.data, s.type === "ordinal").map((x) => x[0]), "other"]);
    r.pluralCategories = ["zero", "one", "two", "few", "many", "other"].filter((x) => all.has(x));
    r.roundingIncrement = s.o.step; r.roundingMode = s.o.mode; r.roundingPriority = s.o.priority; r.trailingZeroDisplay = s.o.trailing;
    return r;
  },
});
function chosen(s, n) {
  if (n.odd) return "other";
  if (s.notation === "compact") { const c = compacted(s, n, data(s.data, "p")[data(s.data, "n")[0]][s.show === "long" ? "L" : "S"], s.o); return pluralOf(s.data, c.int, c.frac, s.type === "ordinal", c.by); }
  const r = rounded(n, s.o);
  return pluralOf(s.data, r.int, r.frac, s.type === "ordinal");
}
function showDigits(r, o) {
  r.minimumIntegerDigits = o.minInt;
  if (o.minFrac !== undefined) { r.minimumFractionDigits = o.minFrac; r.maximumFractionDigits = o.maxFrac; }
  if (o.minSig !== undefined) { r.minimumSignificantDigits = o.minSig; r.maximumSignificantDigits = o.maxSig; }
}

// ---- Intl.NumberFormat ----

const UNITS = "acre bit byte celsius centimeter day degree fahrenheit fluid-ounce foot gallon gigabit gigabyte gram hectare hour inch kilobit kilobyte kilogram kilometer liter megabit megabyte meter microsecond mile mile-scandinavian milliliter millimeter millisecond minute month nanosecond ounce percent petabyte pound second stone terabit terabyte week yard year".split(" ");
const isUnit = (u) => { if (UNITS.includes(u)) return true; const i = u.indexOf("-per-"); return i > 0 && UNITS.includes(u.slice(0, i)) && UNITS.includes(u.slice(i + 5)); };
const NU = { nu: systems };
const cache = new Map();
/// Split a pattern like `¤#,##0.00;(¤#,##0.00)`.
function patternOf(p) {
  let r = cache.get(p);
  if (r) return r;
  const one = (x) => { const m = /^((?:[^#0]|'[^']*')*)([#0.,]+)(.*)$/s.exec(x); return [m[1].replace(/'([^']*)'/g, "$1"), m[2], m[3].replace(/'([^']*)'/g, "$1")]; };
  const [a, b] = p.split(";"), [pre, num, post] = one(a), int = num.split(".")[0], g = int.split(",");
  r = { pre, post, first: g.length > 1 ? g[g.length - 1].length : 0, next: g.length > 2 ? g[g.length - 2].length : g.length > 1 ? g[g.length - 1].length : 0 };
  if (b) { const [x, , y] = one(b); r.neg = [x, y]; }
  cache.set(p, r);
  return r;
}
function numberOptions(l, o, need = "any") {
  const wanted = list(l);
  o = looseOptions(o);
  matcher(o);
  const nu = typeOption(o, "numberingSystem");
  const s = resolve(wanted, { nu }, ["nu"], NU);
  s.style = option(o, "style", "string", ["decimal", "percent", "currency", "unit"], "decimal");
  const cur = option(o, "currency", "string");
  if (cur === undefined) { if (s.style === "currency") wrong("Currency code is required with currency style."); } else if (!/^[a-z]{3}$/i.test(cur)) range(`Invalid currency code : ${cur}`);
  const cd = option(o, "currencyDisplay", "string", ["code", "symbol", "narrowSymbol", "name"], "symbol"), cs = option(o, "currencySign", "string", ["standard", "accounting"], "standard");
  const unit = option(o, "unit", "string");
  if (unit === undefined) { if (s.style === "unit") wrong("Required option \"unit\" must not be undefined"); } else if (!isUnit(unit)) range(`Invalid unit argument for Intl.NumberFormat() '${unit}'`);
  const ud = option(o, "unitDisplay", "string", ["short", "narrow", "long"], "short");
  if (s.style === "currency") Object.assign(s, { currency: cur.toUpperCase(), currencyDisplay: cd, currencySign: cs });
  if (s.style === "unit") Object.assign(s, { unit, unitDisplay: ud });
  s.notation = option(o, "notation", "string", ["standard", "scientific", "engineering", "compact"], "standard");
  const cdig = s.style === "currency" ? moneyDigits(s.currency) : 0;
  const [mn, mx] = s.style === "currency" && s.notation === "standard" ? [cdig, cdig] : [0, s.style === "percent" ? 0 : 3];
  s.o = digitOptions(o, mn, mx, s.notation);
  const show = option(o, "compactDisplay", "string", ["short", "long"], "short");
  let g = o.useGrouping, usual = "auto";
  if (s.notation === "compact") { s.compactDisplay = show; usual = "min2"; }
  if (g === undefined) g = usual;
  else if (g === true) g = "always";
  else if (g === false || g === null || !g) g = false;
  else { g = String(g); if (g === "true" || g === "false") g = usual; else if (!["min2", "auto", "always"].includes(g)) range(`The value ${g} is out of range for option useGrouping`); }
  s.useGrouping = g;
  s.signDisplay = option(o, "signDisplay", "string", ["auto", "never", "always", "exceptZero", "negative"], "auto");
  return s;
}
const moneyDigits = (c) => (own(G.digits, c) ? G.digits[c] : 2);
// Arabic digits have signs of their own even where the language hasn't.
const ARABIC = { arab: { 0: "\u066B", 1: "\u066C", 2: "\u066A\u061C", 3: "\u061C+", 4: "\u061C-", 6: "\u0627\u0633" }, arabext: { 0: "\u066B", 1: "\u066C", 2: "\u066A", 3: "\u200E+\u200E", 4: "\u200E-\u200E", 6: "\u00D7\u06F1\u06F0^" } };
/// What is needed to write numbers of a language.
function writer(s) {
  if (s.w) return s.w;
  const n = data(s.data, "n"), sy = data(s.data, "s"), p = data(s.data, "p"), from = own(sy, s.nu) ? s.nu : "latn";
  const d = s.nu === "latn" ? null : digitsOf(s.nu);
  if (from !== s.nu && ARABIC[s.nu]) return (s.w = { sy: Object.assign(sy.latn.slice(), ARABIC[s.nu], { 11: "", 12: "" }), p: p.latn, min: n[2], put: (t) => t.replace(/\d/g, (c) => d[c]) });
  return (s.w = { sy: sy[from], p: p[from], min: n[2], put: d ? (t) => t.replace(/\d/g, (c) => d[c]) : (t) => t });
}
/// Find how a large number is written in short, like "1.2M".
function compacted(s, n, table, o, by = "s") {
  let forms = table[by] ?? table.s ?? {};
  if (forms !== table.s && table.s && forms.other) forms = Object.fromEntries(Object.entries(table.s).map(([k, v]) => { const own = (forms[k] ?? forms.other).split("|"); return [k, v.split("|").map((x, i) => own[i] || x).join("|")]; }));
  const at = (m) => { if (m < 3 || !forms.other) return null; const i = Math.min(m - 3, 11), p = forms.other.split("|")[i]; if (!p || p === "0") return null; const zeros = /0+/.exec(p)[0].length; return { i, less: Math.min(m, 14) + 1 - zeros, p }; };
  if (n.odd) return { ...rounded(n, o), by: 0 };
  let c = at(magnitude(n)), less = c ? c.less : 0, r = rounded({ ...n, e: n.d ? n.e - less : 0 }, o);
  // It may have become 1000.
  const c2 = r.n.d ? at(magnitude(r.n) + less) : null;
  if (c2 && c2.less !== less) { c = c2; less = c2.less; r = rounded({ ...n, e: n.e - less }, o); }
  let form;
  if (c) { form = c.p; const pl = pluralOf(s.data, r.int, r.frac, false, 0); if (forms[pl]) form = forms[pl].split("|")[c.i] || form; if (r.int === "1" && !r.frac && forms["1"]) form = forms["1"].split("|")[c.i] || form; }
  return { ...r, by: less, form };
}
function grouped(int, p, how, min) {
  if (how === false || !p.first) return [int];
  if (int.length < p.first + (how === "min2" ? Math.max(2, min) : how === "always" ? 1 : min)) return [int];
  const r = [int.slice(-p.first)];
  let i = int.length - p.first;
  while (i > 0) { r.unshift(int.slice(Math.max(0, i - p.next), i)); i -= p.next; }
  return r;
}
/// Whether a letter of the currency's sign would touch a digit.
const touches = (p, symbol) => { const [a, b] = [p.indexOf("¤"), p.search(/[#0]/)]; return a >= 0 && letterAt(symbol, a < b) === 2; };
const letterAt = (s, end) => { const c = end ? [...s].pop() : [...s][0]; return c !== undefined && /[^\p{S}\p{Z}\p{Cf}]/u.test(c) ? (/\p{L}/u.test(c) ? 2 : 1) : 0; };
function moneySign(s) {
  const c = data(s.data, "u")[s.currency] ?? {};
  if (s.currencyDisplay === "code") return s.currency;
  if (s.currencyDisplay === "narrowSymbol") return c.n ?? c.s ?? s.currency;
  return c.s ?? s.currency;
}
/// All of a number in parts: what comes before, its digits, what comes after.
function pieces(s, n) {
  const w = writer(s), money = s.style === "currency";
  const x = s.style === "percent" && !n.odd && n.d ? { ...n, e: n.e + 2 } : n;
  let r, exp = null, form, by = 0, symbol, named = money && s.currencyDisplay === "name";
  if (money && !named) symbol = moneySign(s);
  if (s.notation === "compact") {
    const table = money && !named && Object.keys(w.p.M ?? {}).length ? w.p.M : w.p[s.compactDisplay === "long" && !money ? "L" : "S"];
    const alpha = money && !named && !x.odd && s.nu !== "hanidec" && touches(w.p.c, symbol) ? "a" : "s";
    r = compacted(s, x, table, s.o, alpha); form = r.form; by = r.by;
    if (form && money && !named && !form.includes("¤")) form = null;
  } else if (s.notation !== "standard" && !x.odd) {
    const start = (y) => { const m = magnitude(y); return s.notation === "engineering" ? Math.floor(m / 3) * 3 : m; };
    exp = start(x); r = rounded({ ...x, e: x.d ? x.e - exp : 0 }, s.o);
    const over = r.n.d ? start({ ...r.n, e: r.n.e + exp }) : exp;
    if (over !== exp) { exp = over; r = rounded({ ...x, e: x.e - exp }, s.o); }
  } else r = rounded(x, s.o);
  const zero = !x.odd && !r.n.d, neg = x.neg;
  let sign = "";
  switch (s.signDisplay) {
    case "auto": if (neg) sign = "-"; break;
    case "always": sign = neg ? "-" : "+"; break;
    case "exceptZero": if (!zero && x.odd !== "nan") sign = neg ? "-" : "+"; break;
    case "negative": if (neg && !zero) sign = "-"; break;
  }
  // The pattern around it.
  let p;
  if (form) p = patternOf(form.replace(/0+/, "0"));
  else if (money && !named) { const alpha = symbol && !x.odd && s.nu !== "hanidec" && touches(w.p.c, symbol); const k = s.currencySign === "accounting" ? (alpha ? "A" : "a") : alpha ? "C" : "c"; p = patternOf(w.p[k]); } else p = patternOf(s.style === "percent" && s.notation !== "compact" ? w.p.p : w.p.d);
  let [pre, post] = [p.pre, p.post];
  if (money && !named && form && s.currencySign === "accounting" && sign === "-") { const a = patternOf(w.p.a); if (a.neg && a.neg[0].startsWith("(")) { pre = "(" + pre; post += ")"; sign = ""; } }
  if (sign) {
    if (p.neg && (sign === "-" || p.neg[0].includes("-") || p.neg[1].includes("-"))) [pre, post] = p.neg.map((t) => t.replace("-", sign));
    else if (p.neg) pre = sign + pre;
    else if (/[-+]/.test(pre + post)) [pre, post] = [pre, post].map((t) => t.replace(/[-+]/, sign)); else pre = sign + pre;
  } else if (/^-/.test(pre)) pre = pre.slice(1);
  const middle = [];
  if (r.n.odd || x.odd) middle.push({ type: x.odd, value: x.odd === "nan" ? w.sy[9] : w.sy[8] });
  else {
    const own = money && s.currencyDisplay !== "name", dot = (own && w.sy[11]) || w.sy[0], comma = (own && w.sy[12]) || w.sy[1];
    const gp = form ? patternOf(w.p.d) : p;
    grouped(r.int, gp, s.useGrouping, w.min).forEach((g, i) => { if (i) middle.push({ type: "group", value: comma }); middle.push({ type: "integer", value: w.put(g) }); });
    if (r.frac) middle.push({ type: "decimal", value: dot }, { type: "fraction", value: w.put(r.frac) });
    if (exp !== null) { middle.push({ type: "exponentSeparator", value: w.sy[6] }); if (exp < 0) middle.push({ type: "exponentMinusSign", value: w.sy[4] }); middle.push({ type: "exponentInteger", value: w.put(String(Math.abs(exp))) }); }
  }
  const plural = s.forced ? s.forced : x.odd ? "other" : pluralOf(s.data, r.int, r.frac, false, exp ?? 0);
  // What the signs of a pattern stand for.
  const around = (t, before) => {
    const out = [];
    let text = "";
    const flush = () => { if (text) { if (form && /[^\s\u00A0\u202F\u200E\u200F]/.test(text)) { const m = /^([\s\u200E\u200F]*)(.*?)([\s\u200E\u200F]*)$/s.exec(text); if (m[1]) out.push({ type: "literal", value: m[1] }); out.push({ type: "compact", value: m[2] }); if (m[3]) out.push({ type: "literal", value: m[3] }); } else out.push({ type: "literal", value: text }); text = ""; } };
    // Marks for the direction aren't part of a sign.
    const sign = (type, s) => { const [, a, b, c] = /^([\u200E\u200F\u061C]*)(.*?)([\u200E\u200F\u061C]*)$/s.exec(s); text += a; flush(); out.push({ type, value: b }); text += c; };
    const cs = [...t];
    cs.forEach((c, i) => {
      if (c === "-") sign("minusSign", w.sy[4]); else if (c === "+") sign("plusSign", w.sy[3]); else if (c === "%") sign("percentSign", w.sy[2]); else if (c === "¤") {
        flush();
        // A letter doesn't touch a digit.
        const near = before ? i === cs.length - 1 : i === 0;
        if (near && !before && !x.odd && s.nu !== "hanidec" && letterAt(symbol, false)) out.push({ type: "literal", value: "\u00A0" });
        out.push({ type: "currency", value: symbol });
        if (near && before && !x.odd && s.nu !== "hanidec" && letterAt(symbol, true)) out.push({ type: "literal", value: "\u00A0" });
      } else text += c;
    });
    flush();
    return out;
  };
  let a = around(pre, true), b = around(post, false), before = [], after = [];
  const wrap = (t, type) => {
    // `{0} km`: the number is where the {0} is.
    const i = t.indexOf("{0}");
    const cut = (x) => { const m = /^([\s\u00A0\u202F\u200E\u200F]*)(.*?)([\s\u00A0\u202F\u200E\u200F]*)$/s.exec(x), o = []; if (m[1]) o.push({ type: "literal", value: m[1] }); if (m[2]) o.push({ type, value: m[2] }); if (m[3]) o.push({ type: "literal", value: m[3] }); return o; };
    if (i < 0) { a = []; b = []; middle.length = 0; before = cut(t); return; }
    before = [...cut(t.slice(0, i)), ...before]; after = [...after, ...cut(t.slice(i + 3))];
  };
  if (named) {
    const c = data(s.data, "u")[s.currency] ?? {}, t = w.p.u[plural] ?? w.p.u.other;
    wrap(t.replace("{1}", c[plural] ?? c.other ?? c.d ?? s.currency), "currency");
  }
  if (s.style === "unit" && s.unit === "percent" && s.unitDisplay !== "long") { const q = patternOf(w.p.p), t = (x) => x.replace("%", w.sy[2]); wrap(t(q.pre) + "{0}" + t(q.post), "unit"); } else if (s.style === "unit") unitAround(s, plural, wrap);
  if (s.style === "percent" && s.notation === "compact") unitAround({ data: s.data, unit: "percent", unitDisplay: "short" }, plural, wrap);
  return { a: [...before, ...a], m: middle, b: [...b, ...after], plural, r, by, near: [a, b], far: [before, after] };
}
const WIDTH = { long: 0, short: 1, narrow: 2 };
function unitAround(s, plural, wrap) {
  const all = data(s.data, "t"), i = WIDTH[s.unitDisplay], form = (u) => { const x = all[u]?.[i]; return x && (x[plural] ?? x.other); };
  let t = form(s.unit);
  if (!t) {
    const [x, y] = s.unit.split("-per-");
    if (all[y][i].per) t = all[y][i].per.replace("{0}", form(x));
    else { const z = all[y][i]; t = all.per[i].replace("{0}", form(x)).replace("{1}", (z.one ?? z.other).replace("{0}", "").trim()); }
  }
  wrap(t, s.style ? "unit" : "percentSign");
}
const glue = (l) => { const r = []; for (const p of l) { const q = r[r.length - 1]; if (p.type === "literal" && q && q.type === "literal") q.value += p.value; else if (p.value !== "") r.push({ ...p }); } return r; };
const text = (l) => { let s = ""; for (const p of l) s += p.value; return s; };
const numberParts = (s, n) => { const x = pieces(s, n); return glue([...x.a, ...x.m, ...x.b]); };
const numberText = (s, n) => {
  // Most are plain whole numbers.
  const x = pieces(s, n);
  return text(x.a) + text(x.m) + text(x.b);
};
/// Two numbers with what they have in common written once.
function numberRange(s, a, b) {
  if (a.odd === "nan" || b.odd === "nan") range("Not a number");
  const x = pieces(s, a), y = pieces(s, b), w = writer(s), all = (p) => [...p.a, ...p.m, ...p.b];
  const tag = (l, source) => l.map((p) => ({ ...p, source }));
  if (text(all(x)) === text(all(y))) {
    const l = all(x), sign = { type: "approximatelySign", value: w.sy[5] };
    // It stands where a sign would.
    const i = l.findIndex((p) => p.type === "minusSign" || p.type === "plusSign");
    if (i >= 0) l.splice(i, 0, sign); else l.splice(s.style === "currency" && l[0].type === "currency" ? 0 : x.a.length && s.style !== "currency" ? 0 : 0, 0, sign);
    return tag(l, "shared");
  }
  // What is around both numbers is written once: a unit always, in the form
  // that is right for the two, and a sign with a currency if it is long.
  const far = x.far.some((p) => p.length) ? pieces({ ...s, forced: rangeOf(s.data, x.plural, y.plural) }, b).far : [[], []], near = [...x.near[0], ...x.near[1]], once = near.length > 0 && JSON.stringify(x.near) === JSON.stringify(y.near) && [...text(near)].length > 1;
  const each = (p) => (once ? p.m : [...p.near[0], ...p.m, ...p.near[1]]);
  let r = (w.p.r ?? "{0}–{1}").split(/\{[01]\}/);
  if (((near.length && !once) || s.notation === "scientific" || s.notation === "engineering") && !/\s/.test(r[1])) r = [r[0], ` ${r[1]} `, r[2]];
  const both = (l) => tag(l, "shared");
  return glueSourced([...both(far[0]), ...both(once ? x.near[0] : []), { type: "literal", value: r[0], source: "shared" }, ...tag(each(x), "startRange"), { type: "literal", value: r[1], source: "shared" }, ...tag(each(y), "endRange"), { type: "literal", value: r[2] ?? "", source: "shared" }, ...both(once ? x.near[1] : []), ...both(far[1])]);
}
const glueSourced = (l) => { const r = []; for (const p of l) { const q = r[r.length - 1]; if (p.type === "literal" && q && q.type === "literal" && q.source === p.source) q.value += p.value; else if (p.value !== "") r.push(p); } return r; };
const rangeEnds = (a, b) => { if (a === undefined || b === undefined) wrong("Both ends of the range are needed"); return [numeric(a), numeric(b)]; };
const bare2 = (l) => l.map(({ type, value, source }) => (source ? { type, value, source } : { type, value }));
Object.assign(L, {
  "NumberFormat": (l, o) => numberOptions(l, o),
  "NumberFormat.supportedLocalesOf": supported,
  "NumberFormat.format": (s) => (s.f ??= fn((v) => numberText(s, numeric(v)), "", 1)),
  "NumberFormat.formatToParts": (s, v) => numberParts(s, numeric(v)),
  "NumberFormat.formatRange": (s, a, b) => text(numberRange(s, ...rangeEnds(a, b))),
  "NumberFormat.formatRangeToParts": (s, a, b) => bare2(numberRange(s, ...rangeEnds(a, b))),
  "NumberFormat.resolvedOptions"(s) {
    const r = { locale: s.locale, numberingSystem: s.nu, style: s.style };
    for (const k of ["currency", "currencyDisplay", "currencySign", "unit", "unitDisplay"]) if (s[k] !== undefined) r[k] = s[k];
    showDigits(r, s.o);
    r.useGrouping = s.useGrouping; r.notation = s.notation;
    if (s.compactDisplay) r.compactDisplay = s.compactDisplay;
    r.signDisplay = s.signDisplay; r.roundingIncrement = s.o.step; r.roundingMode = s.o.mode; r.roundingPriority = s.o.priority; r.trailingZeroDisplay = s.o.trailing;
    return r;
  },
  // `toLocaleString` of numbers. What was asked last is kept.
  "number"(v, l, o) {
    if (o === undefined && (l === undefined || typeof l === "string")) { let s = quick.get(l); if (!s) { if (quick.size > 20) quick.clear(); quick.set(l, (s = numberOptions(l, o))); } return numberText(s, numeric(v)); }
    return numberText(numberOptions(l, o), numeric(v));
  },
});
const quick = new Map();
