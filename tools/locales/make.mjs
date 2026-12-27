// Makes `src/intl/locales.bin`, `zones.bin` and `breaks.bin` from data that
// others publish: run `node make.mjs FOLDER`. In the folder are the unpacked
// packages cldr-core, cldr-numbers-full, cldr-dates-full, cldr-misc-full,
// cldr-units-full, cldr-localenames-full and cldr-cal-…-full (48.2), @unicode/unicode-17.0.0
// and Python's `tzdata`, each under its name without a version.
import fs from "node:fs";
import path from "node:path";
import zlib from "node:zlib";

const from = path.resolve(process.argv[2]);
const here = path.dirname(new URL(import.meta.url).pathname);
const to = path.join(here, "../../src/intl");
const read = (p) => JSON.parse(fs.readFileSync(path.join(from, p), "utf8"));
const core = (n) => read(`cldr-core/supplemental/${n}.json`).supplemental;
const has = (p) => fs.existsSync(path.join(from, p));

// ---- which ones ----

const levels = read("cldr-core/coverageLevels.json").effectiveCoverageLevels || read("cldr-core/coverageLevels.json").coverageLevels;
const all = fs.readdirSync(path.join(from, "cldr-dates-full/main"));
const parents = core("parentLocales").parentLocales.parentLocale;
const parentOf = (l) => {
  if (l === "und") return null;
  if (parents[l]) return parents[l] === "root" ? "und" : parents[l];
  return l.includes("-") ? l.slice(0, l.lastIndexOf("-")) : "und";
};
const modern = new Set(Object.keys(levels).filter((l) => levels[l] === "modern").map((l) => l.split("-")[0]));
const locales = all.filter((l) => l === "und" || modern.has(l.split("-")[0]));

// ---- one locale ----

const CALENDARS = "buddhist roc japanese indian persian islamic hebrew coptic ethiopic".split(" ");
const UNITS = "acre bit byte celsius centimeter day degree fahrenheit fluid-ounce foot gallon gigabit gigabyte gram hectare hour inch kilobit kilobyte kilogram kilometer liter megabit megabyte meter microsecond mile mile-scandinavian milliliter millimeter millisecond minute month nanosecond ounce percent petabyte pound second stone terabit terabyte week yard year kilometer-per-hour mile-per-hour meter-per-second mile-per-gallon liter-per-kilometer".split(" ");
const plurals = (o, start) => {
  const r = {};
  for (const [k, v] of Object.entries(o)) if (k.startsWith(start) && !k.includes("alt")) r[k.slice(start.length)] = v;
  for (const k of Object.keys(r)) if (k !== "other" && r[k] === r.other) delete r[k];
  return r;
};
const months = (o) => Object.fromEntries(["wide", "abbreviated", "narrow"].map((w, i) => [i, Object.values(o[w]).join("|")]));
const days = (o) => Object.fromEntries(["wide", "abbreviated", "narrow", "short"].map((w, i) => [i, Object.values(o[w]).join("|")]));
const compact = (o) => {
  const r = {};
  for (const [k, v] of Object.entries(o || {})) {
    const m = /^(10*)-count-(\w+?)(-alt-alphaNextToNumber)?$/.exec(k);
    if (!m) continue;
    const [, n, c, alpha] = m;
    ((r[alpha ? "a" : "s"] ??= {})[c] ??= [])[n.length - 4] = v;
  }
  for (const t of Object.values(r)) for (const c of Object.keys(t)) { t[c] = Array.from(t[c], (x) => x ?? "").join("|"); if (c !== "other" && t[c] === t.other) delete t[c]; }
  if (r.a && JSON.stringify(r.a) === JSON.stringify(r.s)) delete r.a;
  return r;
};

function locale(l) {
  const get = (p, f) => { const q = `cldr-${p}-full/main/${l}/${f}.json`; return has(q) ? read(q).main[l] : null; };
  const L = {};
  const N = get("numbers", "numbers")?.numbers;
  if (N) {
    const native = N.otherNumberingSystems.native;
    L.n = [N.defaultNumberingSystem, native, +N.minimumGroupingDigits];
    L.s = {}; L.p = {};
    for (const s of Object.keys(N).filter((k) => k.startsWith("symbols-numberSystem-")).map((k) => k.slice(21))) {
      const y = N["symbols-numberSystem-" + s], c = N["currencyFormats-numberSystem-" + s], d = N["decimalFormats-numberSystem-" + s];
      if (!y) continue;
      L.s[s] = [y.decimal, y.group, y.percentSign, y.plusSign, y.minusSign, y.approximatelySign, y.exponential, y.perMille, y.infinity, y.nan, y.timeSeparator, y.currencyDecimal ?? "", y.currencyGroup ?? ""];
      L.p[s] = { d: d.standard, p: N["percentFormats-numberSystem-" + s].standard, e: N["scientificFormats-numberSystem-" + s].standard,
        c: c.standard, C: c["standard-alphaNextToNumber"] ?? c.standard, a: c.accounting, A: c["accounting-alphaNextToNumber"] ?? c.accounting,
        S: compact(d.short.decimalFormat), L: compact(d.long.decimalFormat), M: compact(c.short?.standard), u: plurals(c, "unitPattern-count-"),
        r: N["miscPatterns-numberSystem-" + s]?.range, x: N["miscPatterns-numberSystem-" + s]?.approximately };
    }
  }
  const cu = get("numbers", "currencies")?.numbers.currencies;
  if (cu) {
    L.u = {};
    for (const [k, v] of Object.entries(cu)) {
      const names = plurals(v, "displayName-count-");
      const r = {};
      if (v.symbol && v.symbol !== k) r.s = v.symbol;
      if (v["symbol-alt-narrow"]) r.n = v["symbol-alt-narrow"];
      if (v["symbol-alt-formal"] && !r.s) r.s = v["symbol-alt-formal"];
      if (v.displayName && v.displayName !== k) r.d = v.displayName;
      for (const [c, t] of Object.entries(names)) if (t !== v.displayName) r[c] = t;
      if (Object.keys(r).length) L.u[k] = r;
    }
  }
  const G = get("dates", "ca-gregorian")?.dates.calendars.gregorian, F = get("dates", "dateFields")?.dates.fields, T = get("dates", "timeZoneNames")?.dates.timeZoneNames, H = get("dates", "ca-generic")?.dates.calendars.generic;
  if (G) {
    const f = G.dateTimeFormats, styles = ["full", "long", "medium", "short"], row = (o) => styles.map((s) => o[s]);
    const av = {}, iv = {};
    for (const [k, v] of Object.entries(f.availableFormats)) if (!/count|alt/.test(k)) av[k] = v;
    for (const [k, v] of Object.entries(f.intervalFormats)) if (k !== "intervalFormatFallback" && !/alt/.test(k)) iv[k] = Object.fromEntries(Object.entries(v).filter(([x]) => !/alt/.test(x)));
    L.d = { M: { f: months(G.months.format), s: months(G.months["stand-alone"]) }, E: { f: days(G.days.format), s: days(G.days["stand-alone"]) }, Q: { f: months(G.quarters.format) },
      a: Object.fromEntries(["wide", "abbreviated", "narrow"].map((w, i) => [i, Object.fromEntries(Object.entries(G.dayPeriods.format[w]).filter(([k]) => !k.includes("alt")))])),
      G: { 0: [G.eras.eraNames[0], G.eras.eraNames[1]], 1: [G.eras.eraAbbr[0], G.eras.eraAbbr[1]], 2: [G.eras.eraNarrow[0], G.eras.eraNarrow[1]] },
      ds: row(G.dateFormats), ts: row(G.timeFormats), dt: row(f), at: row(G["dateTimeFormats-atTime"].standard), av, iv, if: f.intervalFormats.intervalFormatFallback, ap: Object.fromEntries(Object.entries(f.appendItems).filter(([, v]) => v !== "{0} {1}" && v !== "{0} ({2}: {1})")) };
    if (H) {
      const g = H.dateTimeFormats, av = {}, iv = {};
      for (const [k, v] of Object.entries(g.availableFormats)) if (!/count|alt/.test(k) && /[GyMdE]/.test(k)) av[k] = v;
      for (const [k, v] of Object.entries(g.intervalFormats)) if (k !== "intervalFormatFallback" && !/alt/.test(k) && !/[hH]/.test(k)) iv[k] = Object.fromEntries(Object.entries(v).filter(([x]) => !/alt/.test(x)));
      L.g = { ds: row(H.dateFormats), av, iv };
      // Other calendars, as far as they are different from that.
      L.k = {};
      for (const c of CALENDARS) {
        const x = Object.values(get("cal-" + c, "ca-" + c)?.dates.calendars ?? {})[0];
        if (!x) continue;
        const own = !["buddhist", "roc", "japanese"].includes(c), eras = Object.keys(x.eras.eraNames).filter((k) => !k.includes("alt") && (c !== "japanese" || k >= 232));
        const av = {}, iv = {}, g = x.dateTimeFormats;
        for (const [k, v] of Object.entries(g.availableFormats)) if (!/count|alt/.test(k) && /[GyMdE]/.test(k)) av[k] = v;
        for (const [k, v] of Object.entries(g.intervalFormats)) if (k !== "intervalFormatFallback" && !/alt/.test(k) && !/[hH]/.test(k)) iv[k] = Object.fromEntries(Object.entries(v).filter(([x]) => !/alt/.test(x)));
        L.k[c] = { G: { 0: eras.map((k) => x.eras.eraNames[k]), 1: eras.map((k) => x.eras.eraAbbr[k]), 2: eras.map((k) => x.eras.eraNarrow[k]) }, ...less({ ds: row(x.dateFormats), av, iv }, L.g) };
        if (own) L.k[c].M = { f: months(x.months.format), s: months(x.months["stand-alone"]) };
      }
    }
  }
  if (F) {
    L.r = {}; L.f = {};
    for (const u of ["second", "minute", "hour", "day", "week", "month", "quarter", "year"]) {
      L.r[u] = {};
      ["", "-short", "-narrow"].forEach((w, i) => {
        const x = F[u + w], r = {};
        for (const [k, v] of Object.entries(x)) { const m = /^relative-type-(-?\d+)$/.exec(k); if (m) r[m[1]] = v; }
        r.f = plurals(x["relativeTime-type-future"] || {}, "relativeTimePattern-count-");
        r.p = plurals(x["relativeTime-type-past"] || {}, "relativeTimePattern-count-");
        L.r[u][i] = r;
      });
    }
    for (const [k, n] of [["era", "era"], ["year", "year"], ["quarter", "quarter"], ["month", "month"], ["week", "weekOfYear"], ["weekday", "weekday"], ["day", "day"], ["dayperiod", "dayPeriod"], ["hour", "hour"], ["minute", "minute"], ["second", "second"], ["zone", "timeZoneName"]])
      L.f[n] = { 0: F[k]?.displayName, 1: F[k + "-short"]?.displayName, 2: F[k + "-narrow"]?.displayName };
  }
  if (T) {
    L.z = [T.gmtFormat, T.hourFormat, T.gmtZeroFormat, T.regionFormat, T["regionFormat-type-daylight"], T["regionFormat-type-standard"], T.fallbackFormat];
    L.m = {}; L.c = {}; L.o = {};
    const names = (x) => { const r = {}; for (const [w, i] of [["long", 0], ["short", 1]]) if (x[w]) r[i] = [x[w].generic ?? "", x[w].standard ?? "", x[w].daylight ?? ""]; return r; };
    for (const [k, v] of Object.entries(T.metazone || {})) L.m[k] = names(v);
    const walk = (o, at) => {
      for (const [k, v] of Object.entries(o)) {
        const id = at ? at + "/" + k : k;
        if (v._type === "zone" || v.exemplarCity || v.long || v.short) {
          if (v.exemplarCity && v.exemplarCity !== k.replace(/_/g, " ")) L.c[id] = v.exemplarCity;
          if (v.long || v.short) L.o[id] = names(v);
        } else if (typeof v === "object") walk(v, id);
      }
    };
    walk(T.zone || {}, "");
  }
  const P = get("misc", "listPatterns")?.listPatterns;
  if (P) {
    L.l = {};
    for (const [t, n] of [["standard", "c"], ["or", "d"], ["unit", "u"]]) L.l[n] = Object.fromEntries(["", "-short", "-narrow"].map((w, i) => { const x = P[`listPattern-type-${t}${w}`]; return [i, [x[2], x.start, x.middle, x.end]]; }));
  }
  const U = get("units", "units")?.units;
  if (U) {
    L.t = {};
    for (const [w, i] of [["long", 0], ["short", 1], ["narrow", 2]]) {
      const by = {};
      for (const [k, v] of Object.entries(U[w])) by[k.replace(/^[a-z]+-(?!per)/, "")] ??= v;
      by.percent = U[w]["concentr-percent"]; by.second = U[w]["duration-second"]; by.minute = U[w]["duration-minute"]; by.degree = U[w]["angle-degree"]; by.celsius = U[w]["temperature-celsius"]; by.fahrenheit = U[w]["temperature-fahrenheit"]; by.pound = U[w]["mass-pound"]; by.ounce = U[w]["mass-ounce"];
      for (const u of UNITS) {
        const x = by[u];
        if (!x) { if (l === "en") console.log("no unit", u); continue; }
        const r = plurals(x, "unitPattern-count-");
        if (x.perUnitPattern) r.per = x.perUnitPattern;
        (L.t[u] ??= {})[i] = r;
      }
      (L.t.per ??= {})[i] = U[w].per.compoundUnitPattern;
    }
  }
  const pick = (o, test) => Object.fromEntries(Object.entries(o || {}).filter(([k, v]) => !k.includes("alt") && v !== k && test(k)));
  const lang = get("localenames", "languages")?.localeDisplayNames.languages, terr = get("localenames", "territories")?.localeDisplayNames.territories, scr = get("localenames", "scripts")?.localeDisplayNames.scripts, D = get("localenames", "localeDisplayNames")?.localeDisplayNames;
  if (lang) {
    const yes = () => true, alt = (o, end) => Object.fromEntries(Object.entries(o || {}).filter(([k]) => k.endsWith(end)).map(([k, v]) => [k.slice(0, -end.length), v]));
    L.N = { l: pick(lang, yes), r: pick(terr, yes), s: pick(scr, yes), ls: alt(lang, "-alt-short"), rs: alt(terr, "-alt-short"), ss: alt(scr, "-alt-stand-alone"), c: pick(D?.types?.calendar, yes), p: D && [D.localeDisplayPattern.localePattern, D.localeDisplayPattern.localeSeparator] };
  }
  const Y = get("misc", "layout")?.layout?.orientation;
  if (Y) L.y = Y.characterOrder === "right-to-left" ? 1 : 0;
  return L;
}

// Only what is different from the parent.
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
const plain = (x) => x && typeof x === "object" && !Array.isArray(x);
function less(a, b) {
  const r = {};
  for (const k of Object.keys(a)) {
    if (a[k] === undefined || same(a[k], b?.[k])) continue;
    r[k] = plain(a[k]) && plain(b?.[k]) ? less(a[k], b[k]) : a[k];
  }
  for (const k of Object.keys(b || {})) if (a[k] === undefined) r[k] = null;
  return r;
}

// ---- for all ----

function general() {
  const G = {};
  const rules = (o) => Object.fromEntries(Object.entries(o).map(([l, r]) => [l, Object.entries(r).filter(([k]) => !k.endsWith("other")).map(([k, v]) => k.slice(17) + ":" + v.split("@")[0].trim()).join(";")]));
  const group = (o) => { const by = {}; for (const [k, v] of Object.entries(o)) (by[v] ??= []).push(k); return Object.entries(by).map(([v, k]) => [k.join(" "), v]); };
  G.plurals = group(rules(core("plurals")["plurals-type-cardinal"]));
  G.ordinals = group(rules(core("ordinals")["plurals-type-ordinal"]));
  G.ranges = group(Object.fromEntries(Object.entries(core("pluralRanges").plurals).map(([l, r]) => [l, Object.entries(r).map(([k, v]) => k.replace("pluralRange-start-", "").replace("-end-", " ") + " " + v).join(";")])));
  G.likely = Object.entries(core("likelySubtags").likelySubtags).map(([k, v]) => k + " " + v).join("|");
  G.parents = Object.fromEntries(Object.entries(parents).filter(([l]) => locales.includes(l)));
  const A = core("aliases").metadata.alias, alias = (o) => Object.entries(o).map(([k, v]) => k + "=" + v._replacement).join("|");
  G.alias = { l: alias(A.languageAlias), s: alias(A.scriptAlias), r: alias(A.territoryAlias), v: alias(A.variantAlias), d: alias(A.subdivisionAlias) };
  const W = core("weekData").weekData, short = (o) => Object.entries(o).filter(([k]) => !k.includes("alt")).map(([k, v]) => k + v).join(" ");
  G.week = { min: short(W.minDays), first: short(W.firstDay), start: short(W.weekendStart), end: short(W.weekendEnd) };
  G.hours = Object.entries(core("timeData").timeData).map(([k, v]) => k + " " + v._preferred + " " + v._allowed).join("|");
  G.calendars = core("calendarPreferenceData").calendarPreferenceData;
  const C = core("currencyData").currencyData.fractions;
  G.digits = Object.fromEntries(Object.entries(C).filter(([k, v]) => v._digits !== "2" && k !== "DEFAULT").map(([k, v]) => [k, +v._digits]));
  const now = {};
  for (const [r, l] of Object.entries(core("currencyData").currencyData.region)) for (const c of l) for (const [k, v] of Object.entries(c)) if (!v._to && v._tender !== "false") (now[r] ??= []).push(k);
  G.money = Object.entries(now).map(([k, v]) => k + v.join("")).join(" ");
  G.systems = Object.fromEntries(Object.entries(core("numberingSystems").numberingSystems).filter(([, v]) => v._type === "numeric").map(([k, v]) => [k, v._digits.codePointAt(0)]).filter(([k]) => k !== "hanidec"));
  const M = core("metaZones").metaZones, meta = {};
  const walk = (o, at) => { for (const [k, v] of Object.entries(o)) { const id = at ? at + "/" + k : k; if (Array.isArray(v)) meta[id] = v.map(({ usesMetazone: u }) => u._mzone + (u._to ? "<" + Date.parse(u._to.replace(" ", "T") + "Z") / 6e4 : "")).join(" "); else walk(v, id); } };
  walk(M.metazoneInfo.timezone, "");
  G.meta = group(meta);
  G.golden = {};
  for (const { mapZone: m } of M.metazones) (G.golden[m._other] ??= {})[m._territory] = m._type;
  // The zones of each country.
  G.places = fs.readFileSync(path.join(from, "tz/tzdata/zoneinfo/zone.tab"), "utf8").split("\n").filter((l) => l && l[0] !== "#").map((l) => l.split("\t")).map(([c, , z]) => c + " " + z).join("|");
  G.primary = core("primaryZones").primaryZones;
  G.periods = group(Object.fromEntries(Object.entries(core("dayPeriods").dayPeriodRuleSet).map(([l, r]) => [l, Object.entries(r).map(([k, v]) => k + " " + (v._at ? "@" + parseInt(v._at) : parseInt(v._from) + " " + parseInt(v._before))).join(";")])));
  const Z = core("windowsZones").windowsZones.mapTimezones;
  G.windows = Object.fromEntries(Z.map(({ mapZone: m }) => m).filter((m) => m._territory === "001").map((m) => [m._other, m._type]));
  G.usual = JSON.parse(fs.readFileSync(path.join(from, "cldr-core/defaultContent.json"), "utf8")).defaultContent.filter((l) => modern.has(l.split("-")[0])).join(" ");
  G.locales = locales.filter((l) => l !== "und").join(" ");
  return G;
}

// ---- writing ----

const words = (x) => { const b = Buffer.alloc(4); b.writeUInt32LE(x); return b; };
/// Names, then each one's text, made small with the help of `help`.
function pack(entries, help) {
  const parts = [], index = [];
  for (const [name, text] of entries) {
    const raw = Buffer.from(text);
    const b = zlib.deflateRawSync(raw, { level: 9, memLevel: 9, dictionary: help && name !== help.name ? help.text.subarray(-32768) : undefined });
    index.push(`${name} ${b.length} ${raw.length}`); parts.push(b);
  }
  const head = Buffer.from(index.join("\n"));
  return Buffer.concat([words(head.length), head, ...parts]);
}
const whole = new Map(locales.map((l) => [l, locale(l)]));
const texts = locales.map((l) => [l, JSON.stringify(l === "und" ? whole.get(l) : less(whole.get(l), whole.get(parentOf(l)) ?? whole.get("und")))]);
for (const l of locales) if (parentOf(l) && !whole.has(parentOf(l))) console.log("no parent", l, parentOf(l));
texts.sort((a, b) => (a[0] === "und" ? -1 : b[0] === "und" ? 1 : a[0] < b[0] ? -1 : 1));
const help = { name: "und", text: Buffer.from(texts.find((t) => t[0] === "en")[1]) };
fs.mkdirSync(to, { recursive: true });
const g = JSON.stringify(general());
// The help comes first and stands by itself.
const file = pack([["en", texts.find((t) => t[0] === "en")[1]], ["general", g], ...texts.filter((t) => t[0] !== "en")], { name: "en", text: help.text });
fs.writeFileSync(path.join(to, "locales.bin"), file);
console.log("locales", locales.length, file.length, "general", g.length, "largest", Math.max(...texts.map((t) => t[1].length)), "sum", texts.reduce((a, t) => a + t[1].length, 0));

// ---- time zones ----

const zi = path.join(from, "tz/tzdata/zoneinfo"), zones = new Map(), links = [];
const names = fs.readFileSync(path.join(from, "tz/tzdata/zones"), "utf8").trim().split("\n").sort();
const back = {};
for (const line of fs.readFileSync(path.join(zi, "tzdata.zi"), "utf8").split("\n")) { const m = /^L (\S+) (\S+)/.exec(line); if (m) back[m[2]] = m[1]; }
for (const n of names) {
  if (n === "Factory" || n === "localtime") continue;
  const b = fs.readFileSync(path.join(zi, n));
  let at = 20; const c = [0, 1, 2, 3, 4, 5].map((i) => b.readUInt32BE(at + i * 4));
  // Only the second part, with times of 64 bits.
  const skip = 44 + c[3] * 4 + c[3] + c[4] * 6 + c[5] + c[2] * 8 + c[1] + c[0];
  const key = b.subarray(skip).toString("latin1");
  if (back[n] === undefined && !zones.has(key)) zones.set(key, n);
  links.push([n, key]);
}
const list = [...zones.entries()];
for (const [, key] of links) if (!zones.has(key)) { zones.set(key, "?"); list.push([key, "?"]); }
const at = new Map(list.map(([k], i) => [k, i]));
const table = links.map(([n, k]) => n + " " + at.get(k) + (back[n] ? " " + back[n] : "")).join("\n");
const bytes = Buffer.concat(list.flatMap(([k]) => [words(k.length), Buffer.from(k, "latin1")]));
const tz = pack([["names", table], ["zones", bytes]]);
fs.writeFileSync(path.join(to, "zones.bin"), tz);
console.log("zones", links.length, list.length, tz.length, fs.readFileSync(path.join(zi, "tzdata.zi"), "utf8").split("\n")[0]);

// ---- where words end ----

const ranges = async (kind, values) => {
  const r = [];
  for (const [i, v] of values.entries()) {
    const m = (await import(path.join(from, `unicode/${kind}/${v}/ranges.mjs`))).default;
    for (const x of m) r.push([x.begin, x.end - 1, i + 1]);
  }
  r.sort((a, b) => a[0] - b[0]);
  let last = 0;
  return r.map(([a, b, v]) => { const s = (a - last).toString(36) + (b > a ? "-" + (b - a).toString(36) : "") + "." + v.toString(36); last = b; return s; }).join(" ");
};
const kinds = (d) => fs.readdirSync(path.join(from, "unicode", d)).filter((x) => x !== "Other" && fs.existsSync(path.join(from, "unicode", d, x, "ranges.mjs"))).sort();
const breaks = {};
for (const [k, d] of [["g", "Grapheme_Cluster_Break"], ["w", "Word_Break"], ["s", "Sentence_Break"], ["i", "Indic_Conjunct_Break"]]) { const v = kinds(d).filter((x) => x !== "None" && x !== "LV" && x !== "LVT"); breaks[k] = [v.join(" "), await ranges(d, v)]; }
breaks.e = ["yes", await ranges("Binary_Property", ["Extended_Pictographic"])];
const bb = pack([["breaks", JSON.stringify(breaks)]]);
fs.writeFileSync(path.join(to, "breaks.bin"), bb);
console.log("breaks", bb.length);
