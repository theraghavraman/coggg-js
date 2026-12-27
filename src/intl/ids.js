// The library behind `Intl`, in several files that make up one function. It
// is loaded when a program first uses it. What programs see (`surface.txt`)
// is made by the engine, which looks at receivers and hands this library what
// it keeps about each object. `nat` has what only the engine can do.
(nat) => {
"use strict";
const { make, state, fn } = nat;
const own = (o, k) => Object.prototype.hasOwnProperty.call(o, k);
const bare = (o) => Object.assign(Object.create(null), o);
const range = (m) => { throw new RangeError(m); };
const wrong = (m) => { throw new TypeError(m); };
const plain = (x) => x !== null && typeof x === "object" && !Array.isArray(x);
const object = (v) => { if (v === null || (typeof v !== "object" && typeof v !== "function")) wrong("The options are not an object"); return v; };
/// What `undefined` as options means; and no other simple values are.
const optionsOf = (v) => (v === undefined ? Object.create(null) : object(v));
const looseOptions = (v) => (v === undefined ? Object.create(null) : v === null ? wrong("The options are null") : Object(v));
function option(o, k, type, values, usual) {
  let v = o[k];
  if (v === undefined) return usual;
  if (type === "boolean") v = Boolean(v);
  else if (type === "string") v = String(v);
  if (values && !values.includes(v)) range(`The value ${v} is out of range for option ${k}`);
  return v;
}
function within(v, k, min, max, usual) {
  if (v === undefined) return usual;
  v = Number(v);
  if (!(v >= min && v <= max)) range(`${k} value is out of range.`);
  return Math.floor(v);
}
const numberOption = (o, k, min, max, usual) => within(o[k], k, min, max, usual);

// ---- data ----

const G = JSON.parse(nat.text("general"));
/// Those there is data for, and names that mean one of them with its usual
/// region or script.
const LOCALES = new Set(G.locales.split(" ")), NAMES = new Set([...LOCALES, ...G.usual.split(" ")]);
const byKey = (list) => { const m = new Map(); for (const [keys, v] of list) for (const k of keys.split(" ")) m.set(k, v); return m; };
const parentOf = (l) => (own(G.parents, l) ? G.parents[l].replace("root", "und") : l.includes("-") ? l.slice(0, l.lastIndexOf("-")) : "und");
const texts = new Map(), known = new Map();
const textOf = (l) => { let t = texts.get(l); if (t === undefined) { t = nat.text(l); texts.set(l, (t = t === undefined ? {} : JSON.parse(t))); } return t; };
const merge = (a, b) => {
  if (a === undefined || !plain(a) || !plain(b)) return b === undefined ? a : b;
  const r = { ...a };
  for (const k of Object.keys(b)) r[k] = merge(own(a, k) ? a[k] : undefined, b[k]);
  return r;
};
/// The part `k` of what is known about a language, with what it has from the
/// more general ones.
function data(l, k) {
  const key = l + " " + k;
  let v = known.get(key);
  if (v === undefined) {
    v = textOf(l)[k];
    if (l !== "und") v = merge(data(parentOf(l), k), v);
    known.set(key, v);
  }
  return v;
}

// ---- names of languages ----

const pairs = (s) => new Map(s.split("|").map((x) => x.split("=")));
const ALIAS = { l: pairs(G.alias.l), s: pairs(G.alias.s), r: pairs(G.alias.r), v: pairs(G.alias.v), d: pairs(G.alias.d) };
const LIKELY = new Map(G.likely.split("|").map((x) => x.split(" ")));
const title = (s) => s[0].toUpperCase() + s.slice(1).toLowerCase();
const isLanguage = (s) => /^([a-z]{2,3}|[a-z]{5,8})$/i.test(s), isScript = (s) => /^[a-z]{4}$/i.test(s), isRegion = (s) => /^([a-z]{2}|\d{3})$/i.test(s), isVariant = (s) => /^([a-z\d]{5,8}|\d[a-z\d]{3})$/i.test(s);
const isType = (s) => /^[a-z\d]{3,8}(-[a-z\d]{3,8})*$/i.test(s);

/// The parts of a language tag, or `null` if it isn't one.
function parts(tag) {
  if (!/^[a-z\d]+(-[a-z\d]+)*$/i.test(tag)) return null;
  const p = tag.toLowerCase().split("-"), r = { variants: [], ext: [], u: null, t: null, x: null };
  let i = 0;
  if (!isLanguage(p[i])) return null;
  r.language = p[i++];
  if (i < p.length && isScript(p[i])) r.script = title(p[i++]);
  if (i < p.length && isRegion(p[i])) r.region = p[i++].toUpperCase();
  while (i < p.length && isVariant(p[i])) { if (r.variants.includes(p[i])) return null; r.variants.push(p[i++]); }
  const seen = new Set();
  while (i < p.length) {
    const k = p[i++];
    if (k.length !== 1 || seen.has(k)) return null;
    seen.add(k);
    const from = i;
    if (k === "x") { while (i < p.length) i++; if (i === from) return null; r.x = p.slice(from).join("-"); break; }
    while (i < p.length && p[i].length > 1) i++;
    if (i === from) return null;
    const list = p.slice(from, i);
    if (k === "u") {
      const u = { attributes: [], keys: new Map() };
      let j = 0;
      while (j < list.length && list[j].length > 2) u.attributes.push(list[j++]);
      while (j < list.length) {
        const key = list[j++], v = [];
        if (!/^[a-z\d][a-z]$/.test(key)) return null;
        while (j < list.length && list[j].length > 2) v.push(list[j++]);
        if (!u.keys.has(key)) u.keys.set(key, v.join("-"));
      }
      r.u = u;
    } else if (k === "t") {
      let j = 0, lang = null;
      if (list[0].length !== 2 || !/^[a-z]\d$/.test(list[0])) {
        const l = { variants: [] };
        if (!isLanguage(list[j])) return null;
        l.language = list[j++];
        if (j < list.length && isScript(list[j])) l.script = title(list[j++]);
        if (j < list.length && isRegion(list[j]) && !/^[a-z]\d$/.test(list[j])) l.region = list[j++].toUpperCase();
        while (j < list.length && isVariant(list[j])) { if (l.variants.includes(list[j])) return null; l.variants.push(list[j++]); }
        lang = l;
      }
      const f = [];
      while (j < list.length) {
        const key = list[j++], v = [];
        if (!/^[a-z]\d$/.test(key)) return null;
        while (j < list.length && !/^[a-z]\d$/.test(list[j])) { if (list[j].length < 3) return null; v.push(list[j++]); }
        if (!v.length) return null;
        f.push([key, v.join("-")]);
      }
      if (!lang && !f.length) return null;
      r.t = { lang, f };
    } else r.ext.push([k, list.join("-")]);
  }
  return r;
}
const base = (r) => [r.language, r.script, r.region, ...r.variants].filter(Boolean).join("-");
function write(r) {
  let s = base(r);
  const ext = r.ext.map(([k, v]) => [k, v]);
  if (r.t) ext.push(["t", [r.t.lang && base(r.t.lang).toLowerCase(), ...r.t.f.slice().sort((a, b) => (a[0] < b[0] ? -1 : 1)).map(([k, v]) => k + "-" + v)].filter(Boolean).join("-")]);
  if (r.u) ext.push(["u", [...r.u.attributes.slice().sort(), ...[...r.u.keys].sort((a, b) => (a[0] < b[0] ? -1 : 1)).map(([k, v]) => (v ? k + "-" + v : k))].join("-")]);
  ext.sort((a, b) => (a[0] < b[0] ? -1 : 1));
  for (const [k, v] of ext) if (v) s += "-" + k + "-" + v;
  return r.x ? s + "-x-" + r.x : s;
}
/// Replace names that are out of date.
function renew(r) {
  const apply = (to) => {
    const n = parts(to);
    if (n.language !== "und" || to.startsWith("und")) r.language = n.language;
    r.script ??= n.script; r.region ??= n.region;
    if (!r.variants.length) r.variants = n.variants;
  };
  for (let k = 0; k < 4; k++) {
    let hit = false;
    for (const v of r.variants) {
      for (const l of [r.language, "und"]) {
        for (const s of [r.region ? "-" + r.region : "", ""]) {
          const to = ALIAS.l.get(l + s + "-" + v);
          if (to && !hit) { r.variants = r.variants.filter((x) => x !== v); if (s) r.region = undefined; const n = parts(to); if (l !== "und" || n.language !== "und") r.language = n.language; r.script ??= n.script; r.region ??= n.region; r.variants.push(...n.variants.filter((x) => !r.variants.includes(x))); hit = true; }
        }
      }
    }
    const both = r.region && ALIAS.l.get(r.language + "-" + r.region);
    if (both && !hit) { r.region = undefined; apply(both); hit = true; }
    const one = ALIAS.l.get(r.language);
    if (one && !hit) { apply(one); hit = true; }
    if (!hit) break;
  }
  if (r.script && ALIAS.s.has(r.script)) r.script = ALIAS.s.get(r.script);
  if (r.region && ALIAS.r.has(r.region)) {
    const to = ALIAS.r.get(r.region).split(" ");
    if (to.length === 1) r.region = to[0];
    else { const m = maximize({ language: r.language, script: r.script, variants: [] }); r.region = to.includes(m.region) ? m.region : to[0]; }
  }
  r.variants = r.variants.map((v) => ALIAS.v.get(v) ?? v).sort();
  return r;
}
const TYPES = { ca: { "ethiopic-amete-alem": "ethioaa", islamicc: "islamic-civil" }, kb: { yes: "" }, kc: { yes: "" }, kh: { yes: "" }, kk: { yes: "" }, kn: { yes: "" }, ks: { primary: "level1", tertiary: "level3" }, ms: { imperial: "uksystem" }, tz: { cnckg: "cnsha", eire: "iedub", est: "papty", gmt0: "gmt", uct: "utc", zulu: "utc", aqams: "nzakl", cnhrb: "cnsha", usnavajo: "usden", caffs: "cawnp" } };
function canonicalize(r) {
  renew(r);
  if (r.u) for (const [k, v] of r.u.keys) {
    let w = v === "true" ? "" : v;
    if (TYPES[k] && own(TYPES[k], w)) w = TYPES[k][w];
    if (k === "rg" || k === "sd") { const d = ALIAS.d.get(w); if (d) { const x = d.split(" ")[0].toLowerCase(); w = x.length === 2 ? x + "zzzz" : x; } }
    r.u.keys.set(k, w);
  }
  if (r.t) {
    if (r.t.lang) renew(r.t.lang);
    r.t.f = r.t.f.map(([k, v]) => [k, k === "m0" && v === "names" ? "prprname" : v]);
  }
  return r;
}
function canonical(tag) {
  const r = parts(tag);
  if (!r) range(`Incorrect locale information provided`);
  return write(canonicalize(r));
}
function maximize(r) {
  const { language: l = "und", script: s, region: g } = r;
  for (const k of [s && g && `${l}-${s}-${g}`, g && `${l}-${g}`, s && `${l}-${s}`, l, s && `und-${s}`]) {
    const to = k && LIKELY.get(k);
    if (to) { const n = parts(to); return { ...r, language: l === "und" ? n.language : l, script: s ?? n.script, region: g ?? n.region }; }
  }
  return { ...r };
}
function minimize(r) {
  const m = maximize(r), is = (x) => { const n = maximize(x); return n.language === m.language && n.script === m.script && n.region === m.region; };
  for (const x of [{ language: m.language }, { language: m.language, region: m.region }, { language: m.language, script: m.script }]) if (is({ variants: [], ...x })) return { ...r, script: undefined, region: undefined, ...x };
  return m;
}

/// The canonical names in what a program gives as `locales`.
function list(v) {
  if (v === undefined) return [];
  if (typeof v === "string") return [canonical(v)];
  const s = state(v);
  if (s && s[0] === LOCALE) return [s[1].tag];
  if (v === null) wrong("Incorrect locale information provided");
  const o = Object(v), n = Math.min(Math.trunc(Number(o.length)) || 0, 2 ** 53 - 1), r = [];
  for (let i = 0; i < n; i++) {
    if (!(i in o)) continue;
    const x = o[i];
    if (typeof x !== "string" && (x === null || typeof x !== "object")) wrong("Incorrect locale information provided");
    const t = state(x), tag = t && t[0] === LOCALE ? t[1].tag : canonical(String(x));
    if (!r.includes(tag)) r.push(tag);
  }
  return r;
}
/// The one that is there and fits a name best, without its extensions.
function best(name, all = NAMES) {
  let l = name;
  while (l) {
    if (all.has(l)) return l;
    const i = l.lastIndexOf("-");
    if (i < 0) break;
    l = l.slice(0, i);
  }
  return undefined;
}
/// Names that leave out the script are what is usual where they are.
function there(name) {
  const r = parts(name);
  if (r && r.region && !r.script) {
    const m = maximize(r), d = maximize({ language: r.language, variants: [] });
    if (m.script !== d.script && LOCALES.has(`${r.language}-${m.script}`)) return LOCALES.has(`${r.language}-${m.script}-${r.region}`) ? `${r.language}-${m.script}-${r.region}` : `${r.language}-${m.script}`;
  }
  return best(name, LOCALES) ?? "und";
}
const withoutExtensions = (tag) => { const r = parts(tag); return base(r); };
let usual;
const usualLocale = () => { if (usual === undefined) { const t = nat.locale(); usual = "en-US"; try { const c = canonical(t); if (best(withoutExtensions(c))) usual = c; } catch {} } return usual; };

/// Which language it will be, and what the name says about the keys.
function resolve(locales, o, keys, allowed) {
  const wanted = list(locales);
  let name, u = new Map();
  for (const t of wanted) {
    const r = parts(t), b = best(base(r));
    if (b) { name = b; if (r.u) u = r.u.keys; break; }
  }
  if (!name) { const r = parts(usualLocale()); name = best(base(r)); if (r.u) u = r.u.keys; }
  const res = { data: there(name), locale: name }, said = [];
  for (const k of keys) {
    const values = allowed[k](res.data, name);
    let v = values[0], add = "";
    if (u.has(k)) {
      let w = u.get(k);
      if (w === "" && values.includes("true")) w = "true";
      if (values.includes(w)) { v = w; add = w === "true" ? k : w === "false" && k !== "kn" ? k + "-false" : k + "-" + w; }
    }
    if (o[k] !== undefined && o[k] !== null) {
      const w = String(o[k]);
      if (values.includes(w) && w !== v) { v = w; add = ""; }
    }
    res[k] = v;
    if (add) said.push(add);
  }
  if (said.length) res.locale += "-u-" + said.sort().join("-");
  return res;
}
const matcher = (o) => option(o, "localeMatcher", "string", ["lookup", "best fit"], "best fit");
const supported = (locales, o) => { const l = list(locales); if (o !== undefined) { o = Object(o === null ? wrong("The options are null") : o); matcher(o); } return l.filter((t) => best(withoutExtensions(t))); };
const typeOption = (o, k) => { const v = option(o, k, "string"); if (v !== undefined && !isType(v)) range(`The value ${v} is out of range for option ${k}`); return v; };

const SYSTEMS = new Map(Object.entries(G.systems));
const HANIDEC = "〇一二三四五六七八九";
const digitsOf = (ns) => (ns === "hanidec" ? [...HANIDEC] : Array.from({ length: 10 }, (_, i) => String.fromCodePoint(SYSTEMS.get(ns) + i)));
const isSystem = (ns) => ns === "hanidec" || SYSTEMS.has(ns);
const systems = (d) => { const [usual] = data(d, "n"); return [usual, ...[...SYSTEMS.keys(), "hanidec"].filter((x) => x !== usual)]; };
/// A number system that a program names: also the one a language has of old.
function system(d, name, u) {
  return name;
}

// ---- Intl.Locale and others ----

const COLLATIONS = ["compat", "emoji", "eor", "phonebk", "pinyin", "searchjl", "stroke", "trad", "zhuyin"];
const regionOf = (tag) => { const r = parts(tag), g = r.u && r.u.keys.get("rg"); return g && /^[a-z]{2}zzzz$/.test(g) ? g.slice(0, 2).toUpperCase() : r.region ?? maximize(r).region ?? "001"; };
const lookIn = (s, g) => { const m = new RegExp(`(?:^| )${g}([a-z\\d]+)`).exec(s); return m && m[1]; };
const DAYS = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];
const byRegion = (s, g) => lookIn(s, g) ?? lookIn(s, "001");
const weekOf = (tag) => { const g = regionOf(tag), r = parts(tag), fw = r.u && r.u.keys.get("fw"); return { first: 1 + DAYS.indexOf(DAYS.includes(fw) ? fw : byRegion(G.week.first, g)), min: +byRegion(G.week.min, g), start: 1 + DAYS.indexOf(byRegion(G.week.start, g)), end: 1 + DAYS.indexOf(byRegion(G.week.end, g)) }; };
const HOURS = new Map(G.hours.split("|").map((x) => { const [k, p, ...a] = x.split(" "); return [k, [p, a]]; }));
const hoursOf = (tag) => { const r = parts(tag), g = regionOf(tag); return HOURS.get(`${r.language}-${g}`) ?? HOURS.get(g) ?? HOURS.get("001"); };
const CALENDARS = ["buddhist", "chinese", "coptic", "dangi", "ethioaa", "ethiopic", "gregory", "hebrew", "indian", "islamic-civil", "islamic-tbla", "islamic-umalqura", "iso8601", "japanese", "persian", "roc"];
const CLDR = { gregory: "gregorian", ethioaa: "ethiopic-amete-alem" };
const calendarsOf = (tag) => { const g = regionOf(tag); return (own(G.calendars, g) ? G.calendars[g] : G.calendars["001"]).map((c) => (c === "gregorian" ? "gregory" : c === "ethiopic-amete-alem" ? "ethioaa" : c)); };
const L = {
  "Locale"(tag, o) {
    if (typeof tag !== "string" && (tag === null || typeof tag !== "object")) wrong("First argument to Intl.Locale constructor can't be empty or missing");
    const s = state(tag);
    tag = s && s[0] === LOCALE ? s[1].tag : String(tag);
    o = looseOptions(o);
    const r = parts(tag);
    if (!r) range("Incorrect locale information provided");
    const take = (k, test) => { const v = option(o, k, "string"); if (v !== undefined && !test(v)) range(`The value ${v} is out of range for option ${k}`); return v; };
    const l = take("language", isLanguage), c = take("script", isScript), g = take("region", isRegion);
    let v = option(o, "variants", "string");
    if (v !== undefined) { v = v.toLowerCase().split("-"); if (!v.every(isVariant) || new Set(v).size < v.length) range(`The value ${v.join("-")} is out of range for option variants`); }
    if (l) r.language = l.toLowerCase();
    if (c) r.script = title(c);
    if (g) r.region = g.toUpperCase();
    if (v) r.variants = v;
    canonicalize(r);
    const set = (k, v) => { if (v !== undefined) (r.u ??= { attributes: [], keys: new Map() }).keys.set(k, v.toLowerCase()); };
    set("ca", typeOption(o, "calendar")); set("co", typeOption(o, "collation"));
    let fw = option(o, "firstDayOfWeek", "string");
    if (fw !== undefined) { fw = { 0: "sun", 1: "mon", 2: "tue", 3: "wed", 4: "thu", 5: "fri", 6: "sat", 7: "sun" }[fw] ?? fw; if (!isType(fw)) range(`The value ${fw} is out of range for option firstDayOfWeek`); set("fw", fw); }
    set("hc", option(o, "hourCycle", "string", ["h11", "h12", "h23", "h24"])); set("kf", option(o, "caseFirst", "string", ["upper", "lower", "false"]));
    const kn = option(o, "numeric", "boolean"); if (kn !== undefined) set("kn", kn ? "" : "false");
    set("nu", typeOption(o, "numberingSystem"));
    canonicalize(r);
    return { tag: write(r), r };
  },
  "Locale.maximize": (s) => make(LOCALE, { tag: write(maximize(s.r)), r: maximize(s.r) }),
  "Locale.minimize": (s) => make(LOCALE, { tag: write(minimize(s.r)), r: minimize(s.r) }),
  "Locale.toString": (s) => s.tag,
  "Locale.baseName": (s) => base(s.r),
  "Locale.language": (s) => s.r.language, "Locale.script": (s) => s.r.script, "Locale.region": (s) => s.r.region, "Locale.variants": (s) => s.r.variants.join("-") || undefined,
  "Locale.calendar": (s) => key(s, "ca"), "Locale.collation": (s) => key(s, "co"), "Locale.hourCycle": (s) => key(s, "hc"), "Locale.caseFirst": (s) => key(s, "kf"), "Locale.numberingSystem": (s) => key(s, "nu"), "Locale.firstDayOfWeek": (s) => key(s, "fw"),
  "Locale.numeric": (s) => { const v = key(s, "kn"); return v === "" || v === "true"; },
  "Locale.getCalendars": (s) => (key(s, "ca") !== undefined ? [key(s, "ca")] : calendarsOf(s.tag)),
  "Locale.getCollations": (s) => (key(s, "co") !== undefined ? [key(s, "co")] : ["emoji", "eor", ...({ zh: ["pinyin", "stroke", "zhuyin"], de: ["phonebk"], es: ["trad"], sv: ["trad"] }[s.r.language] ?? [])]),
  "Locale.getHourCycles": (s) => (key(s, "hc") !== undefined ? [key(s, "hc")] : [...new Set(hoursOf(s.tag)[1].filter((x) => /^[hHkK]$/.test(x)).map((x) => ({ h: "h12", H: "h23", K: "h11", k: "h24" })[x]))]),
  "Locale.getNumberingSystems": (s) => (key(s, "nu") !== undefined ? [key(s, "nu")] : [data(there(base(s.r)), "n")[0]]),
  "Locale.getTimeZones": (s) => (s.r.region ? zonesIn(s.r.region) : undefined),
  "Locale.getTextInfo": (s) => ({ direction: data(there(base(maximize(s.r))), "y") ? "rtl" : "ltr" }),
  "Locale.getWeekInfo": (s) => { const w = weekOf(s.tag), weekend = []; for (let d = w.start; ; d = (d % 7) + 1) { weekend.push(d); if (d === w.end) break; } return { firstDay: w.first, weekend: weekend.sort() }; },
  "getCanonicalLocales": (l) => list(l),
  "supportedValuesOf"(k) {
    switch (k = String(k)) {
      case "calendar": return CALENDARS.filter((c) => c !== "chinese" && c !== "dangi");
      case "collation": return ["emoji", "eor", "phonebk", "pinyin", "stroke", "trad"];
      case "currency": return Object.keys(data("en", "u")).filter((c) => !/^(BU|X(XX|TS|UA|SU))/.test(c) || c === "BUK").sort();
      case "numberingSystem": return [...SYSTEMS.keys(), "hanidec"].sort();
      case "timeZone": return allZones();
      case "unit": return UNITS.slice().sort();
      default: return range(`Invalid key : ${k}`);
    }
  },
};
const key = (s, k) => (s.r.u ? s.r.u.keys.get(k) : undefined);
