
const windowsZone = (n) => G.windows[n];
const allZones = () => [...zones().values()].filter((z) => z.of === z.name && (/^(Africa|America|Antarctica|Arctic|Asia|Atlantic|Australia|Europe|Indian|Pacific)\//.test(z.name) || z.name === "UTC" || z.name === "Etc/UTC")).map((z) => (z.name === "Etc/UTC" ? "UTC" : z.name)).sort();
const zonesIn = (region) => G.places.split("|").filter((p) => p.startsWith(region + " ")).map((p) => p.slice(3)).sort();

// What zones are called goes by groups of them, which have changed in time.
const META = byKey(G.meta);
let others;
/// What a zone is called in the data: some have older names there.
function dataName(z) {
  if (z.of === undefined || META.has(z.id)) return z.id;
  if (!others) { others = new Map(); for (const n of META.keys()) { const o = zones().get(n.toLowerCase())?.of; if (o && !others.has(o)) others.set(o, n); } }
  return others.get(z.of) ?? z.id;
}
let places;
/// The country a zone is in, when it has no other or this is the main one.
function placeOf(z) {
  if (!places) {
    places = new Map(); const by = new Map();
    for (const p of G.places.split("|")) { const [c, n] = p.split(" "), k = dataName(zoneOf(n)); if (!by.has(c)) by.set(c, []); by.get(c).push(k); }
    for (const [c, l] of by) if (l.length === 1) places.set(l[0], c);
    for (const [c, n] of Object.entries(G.primary)) places.set(dataName(zoneOf(n)), c);
  }
  return places.get(dataName(z));
}
function metaOf(z, t) {
  const s = z.of && META.get(dataName(z));
  if (!s) return undefined;
  const min = t / 6e4;
  for (const x of s.split(" ")) { const [name, to] = x.split("<"); if (to === undefined || min < +to) return name; }
  return undefined;
}
function gmt(s, sec, long) {
  const [form, hours] = data(s.data, "z"), a = Math.abs(sec), h = div(a, 3600), m = div(a % 3600, 60), x = a % 60, w = writer(s.nf);
  let t = hours.split(";")[sec < 0 ? 1 : 0];
  t = t.replace(/H+/, (k) => String(h).padStart(long ? 2 : 1, "0"));
  if (!long && !m && !x) t = t.replace(/[^\d]*mm.*$/, ""); else t = t.replace("mm", String(m).padStart(2, "0"));
  if (x) t += (/[^\d](?=\d\d$)/.exec(t)?.[0] ?? ":") + String(x).padStart(2, "0");
  return form.replace("{0}", w.put(t));
}
/// The name of a zone at a time, in one of the ways of `timeZoneName`.
function zoneName(s, z, t, how) {
  const sec = ahead(z, t), long = how.startsWith("long");
  if (how.endsWith("Offset")) return gmt(s, sec, long);
  if (z.utc && !how.endsWith("Generic")) { const n = data(s.data, "o")["Etc/UTC"]?.[long ? 0 : 1]?.[1]; if (n) return n; if (!long) return "UTC"; }
  const generic = how.endsWith("Generic"), w = long ? 0 : 1;
  if (z.i !== undefined && !(z.utc && generic)) {
    let summer = nat.summer(z.i, Math.floor(t / 1000));
    if (z.of === "Europe/Dublin") summer = !summer;
    const own = data(s.data, "o")[dataName(z)]?.[w], meta = metaOf(z, t), group = meta && data(s.data, "m")[meta]?.[w];
    const k = generic ? 0 : summer ? 2 : 1;
    let n = (own && own[k]) || (group && group[k]);
    if (!n && generic) {
      // Where there is no summer time, the usual name will do.
      const near = nat.change(z.i, Math.floor(t / 1000), 1), back = nat.change(z.i, Math.floor(t / 1000), -1), year = 184 * 86400;
      const still = (near === undefined || near - t / 1000 > year) && (back === undefined || t / 1000 - back > year);
      if (still && !summer) n = (own && own[1]) || (group && group[1]);
    }
    if (n) {
      if (generic && meta && G.golden[meta]) {
        // In other places of the group the time may be different.
        const g = zoneOf(G.golden[meta]["001"]);
        if (g && g.i !== z.i && ahead(g, t) !== sec) { const [, , , , , , fall] = data(s.data, "z"); return fall.replace("{1}", n).replace("{0}", city(s, z)); }
      }
      return n;
    }
    if (generic) return data(s.data, "z")[3].replace("{0}", country(s, z) ?? city(s, z));
  }
  return gmt(s, sec, long);
}
const city = (s, z) => data(s.data, "c")[dataName(z)] ?? z.id.split("/").pop().replaceAll("_", " ");
const country = (s, z) => { const r = placeOf(z); return r && data(s.data, "N").r[r]; };

// ---- patterns ----

const KINDS = { G: 0, y: 1, Y: 1, u: 1, U: 1, r: 1, Q: 2, q: 2, M: 3, L: 3, w: 4, W: 5, E: 6, e: 6, c: 6, d: 7, D: 8, F: 9, a: 10, b: 10, B: 10, h: 11, H: 11, k: 11, K: 11, m: 12, s: 13, S: 14, z: 15, v: 15, O: 15, V: 15, X: 15, x: 15 };
/// Fields and the text between them.
const patterns = new Map();
function cut(p) {
  let r = patterns.get(p);
  if (r) return r;
  r = []; let i = 0, lit = "";
  const flush = () => { if (lit) { r.push({ text: lit }); lit = ""; } };
  while (i < p.length) {
    const c = p[i];
    if (c === "'") {
      if (p[i + 1] === "'") { lit += "'"; i += 2; continue; }
      let j = i + 1;
      while (j < p.length) { if (p[j] === "'") { if (p[j + 1] === "'") { lit += "'"; j += 2; continue; } break; } lit += p[j++]; }
      i = j + 1;
    } else if (/[a-zA-Z]/.test(c)) { let j = i; while (p[j] === c) j++; flush(); r.push({ c, n: j - i }); i = j; } else { lit += c; i++; }
  }
  flush();
  patterns.set(p, r);
  return r;
}
const uncut = (l) => l.map((x) => (x.text === undefined ? x.c.repeat(x.n) : /[a-zA-Z']/.test(x.text) ? "'" + x.text.replaceAll("'", "''") + "'" : x.text)).join("");
// How much one way to write a field is like another: numbers are far from
// words, and words from one another a little.
const kindOf = (c, n) => {
  const wide = n === 5 ? -0x101 : n === 6 ? -0x102 : n === 4 ? -0x104 : -0x103;
  switch (c) {
    case "G": case "E": case "a": case "z": return wide;
    case "b": case "O": return wide - 0x10;
    case "v": return wide - 0x20;
    case "B": return wide - 0x30;
    case "c": return n < 3 ? 0x120 + n : wide - 0x20;
    case "e": return n < 3 ? 0x130 + n : wide - 0x30;
    case "M": case "Q": return n < 3 ? 0x100 + n : wide;
    case "L": case "q": return n < 3 ? 0x110 + n : wide - 0x10;
    case "K": case "Y": return 0x110 + n;
    case "H": return 0x1a0 + n;
    case "k": return 0x1b0 + n;
    default: return 0x100 + n;
  }
};
const skeletons = new Map();
function kinds(sk) { let r = skeletons.get(sk); if (!r) { r = new Array(16).fill(0); for (const x of cut(sk)) r[KINDS[x.c]] = { c: x.c, n: x.n, k: kindOf(x.c, x.n) };
  // Twelve hours always go with a part of the day.
  if (r[11] && (r[11].c === "h" || r[11].c === "K") && !r[10]) r[10] = { c: "a", n: 1, k: kindOf("a", 1), plain: true };
  skeletons.set(sk, r); } return r; }
const SIMPLE = ["G", "y", "Q", "M", "MMM", "w", "W", "E", "d", "D", "F", "a", "H", "m", "s", "S", "v"];
/// The pattern among `all` that is closest to what is wanted, with its
/// fields as long as they should be; and which fields it lacks.
function closest(all, want) {
  let best = null, least = Infinity;
  const look = (sk, p) => {
    const has = kinds(sk); let d = 0, missing = 0;
    for (let i = 0; i < 16; i++) {
      const a = want[i], b = has[i];
      if (!a && !b) continue;
      if (!a) d += 0x10000; else if (!b) { d += 0x1000; missing |= 1 << i; } else d += Math.abs(a.k - b.k);
    }
    if (d < least) { least = d; best = { p, has, missing }; }
  };
  for (const [sk, p] of all) look(sk, p);
  return best;
}
function adjust(p, want, has) {
  return uncut(cut(p).map((x) => {
    if (x.text !== undefined) return x;
    const i = KINDS[x.c], a = want[i], b = has && has[i];
    if (!a || a.plain || i === 12 || i === 13) return x;
    let n = a.n, c = x.c;
    if (b && c !== "a") {
      const words = x.n > 2 || "EGBzOv".includes(c), mine = b.k < 0;
      if (b.n === a.n || (i !== 11 && words !== mine)) n = x.n;
      else if (i === 11) n = a.n;
    }
    if (i === 10) { c = a.c; n = a.n; } else if (i === 11) c = a.c; else if (i === 15) { c = a.c; n = a.n; } else if (i === 6 && (c === "c" || c === "e")) n = Math.max(n, 3) === 3 && n < 3 ? x.n : n;
    return { c, n };
  }));
}
/// The skeletons of a language with their patterns. The first of several
/// that fit as well is taken, so the order counts.
function skeletonsOf(F) {
  const m = new Map(SIMPLE.map((c) => [c, c === "E" ? "ccc" : c === "M" ? "L" : c === "MMM" ? "LLL" : c])), bases = new Set();
  for (let i = 0; i < 4; i++) for (const p of [F.ds[i], F.ts[i]]) {
    const sk = cut(p).filter((x) => x.c && x.c !== "a").sort((a, b) => KINDS[a.c] - KINDS[b.c]).map((x) => x.c.repeat(x.n)).join(""), base = sk.replace(/(.)\1*/g, (x, c) => (c === "M" && x.length > 2 ? "MMM" : c));
    if (!m.has(sk) && !bases.has(base)) m.set(sk, p);
    bases.add(base);
  }
  for (const sk of Object.keys(F.av).sort()) m.set(sk, F.av[sk]);
  return m;
}
/// All of the formats of a language and calendar.
function formats(s) {
  const F = formatsOf(s);
  return { ...F, all: skeletonsOf(F) };
}
function formatsOf(s) {
  const d = data(s.data, "d");
  if (s.ca === "gregory" || s.ca === "iso8601") return d;
  const g = data(s.data, "g"), k = data(s.data, "k")[s.ca.startsWith("islamic") ? "islamic" : s.ca === "ethioaa" ? "ethiopic" : s.ca] ?? {};
  return { ...d, ds: k.ds ?? g.ds, av: { ...Object.fromEntries(Object.entries(d.av).filter(([x]) => !/[GyMdE]/.test(x))), ...g.av, ...k.av }, iv: { ...Object.fromEntries(Object.entries(d.iv).filter(([x]) => !/[GyMdE]/.test(x))), ...g.iv, ...k.iv }, G: k.G ?? d.G, M: k.M ?? d.M };
}
const ITEMS = ["Era", "Year", "Quarter", "Month", "Week", "Week", "Day-Of-Week", "Day", "Day", "Day-Of-Week", "", "Hour", "Minute", "Second", "Fraction", "Timezone"];
const FIELD = ["era", "year", "quarter", "month", "weekOfYear", "weekOfYear", "weekday", "day", "day", "weekday", "dayPeriod", "hour", "minute", "second", "second", "timeZoneName"];
/// The best pattern for a skeleton like "yMMMdjm".
function fitting(s, sk) {
  const F = s.F, want = kinds(sk), dates = want.map((x, i) => (i < 10 ? x : 0)), times = want.map((x, i) => (i >= 10 ? x : 0));
  const one = (w) => {
    if (!w.some(Boolean)) return "";
    let left = w, out = "";
    for (let k = 0; k < 6; k++) {
      // Parts of seconds come after the seconds.
      const frac = left[14] && left[13] ? left[14] : 0, l = left.map((x, i) => (i === 14 && frac ? 0 : x));
      const b = closest(F.all, l);
      let p = adjust(b.p, l, b.has);
      if (frac) p = p.replace(/s+/, (x) => x + writer(s.nf).sy[0] + "S".repeat(frac.n));
      const missing = b.missing & l.reduce((m, x, i) => (x ? m | (1 << i) : m), 0);
      if (out === "") out = p; else {
        const top = left.reduce((m, x, i) => (x && b.has[i] ? i : m), 0), name = data(s.data, "f")[FIELD[top]]?.[0] ?? FIELD[top];
        out = glueTime((F.ap[ITEMS[top]] ?? (top > 7 && top < 15 || top === 7 || top === 2 || top === 3 || top === 4 ? "{0} ({2}: {1})" : "{0} {1}")).replace("{2}", () => (name ? "'" + name.replaceAll("'", "''") + "'" : "")).replace("{0}", "{A}").replace("{1}", "{0}").replace("{A}", "{1}"), out, p);
      }
      if (!missing) break;
      left = left.map((x, i) => (missing & (1 << i) ? x : 0));
    }
    return out;
  };
  const whole = closest(F.all, want);
  if (!whole.missing && whole.has.every((x, i) => !x === !want[i])) return adjust(whole.p, want, whole.has);
  const a = one(dates), b = one(times);
  if (!a || !b) return a || b;
  const m = want[3], style = m && m.n === 4 ? (want[6] ? 0 : 1) : m && m.n === 3 ? 2 : 3;
  return glueTime(F.at[style], a, b);
}
const uncute = (t) => cut(t).map((x) => x.text ?? "").join("");
const glueTime = (t, date, time) => t.replace("{1}", () => "\u0001").replace("{0}", () => "\u0002").replace("\u0001", () => date).replace("\u0002", () => time);

// ---- Intl.DateTimeFormat ----

const PARTS = [["weekday", ["narrow", "short", "long"]], ["era", ["narrow", "short", "long"]], ["year", ["2-digit", "numeric"]], ["month", ["2-digit", "numeric", "narrow", "short", "long"]], ["day", ["2-digit", "numeric"]], ["dayPeriod", ["narrow", "short", "long"]], ["hour", ["2-digit", "numeric"]], ["minute", ["2-digit", "numeric"]], ["second", ["2-digit", "numeric"]], ["fractionalSecondDigits"], ["timeZoneName", ["short", "long", "shortOffset", "longOffset", "shortGeneric", "longGeneric"]]];
const NAMES_OF = { short: "z", long: "zzzz", shortOffset: "O", longOffset: "OOOO", shortGeneric: "v", longGeneric: "vvvv" };
const DT = { nu: systems, ca: (d, name) => { const l = calendarsOf(name), u = l.find((c) => CAL[c]) ?? "gregory"; return [u, ...Object.keys(CAL).filter((c) => c !== "gregorian")]; }, hc: () => [null, "h11", "h12", "h23", "h24"] };
const TEXT_WIDTH = { narrow: 5, short: 3, long: 4 };
function dateOptions(l, o, required, defaults, zone) {
  const wanted = list(l);
  o = looseOptions(o);
  matcher(o);
  const ca = typeOption(o, "calendar"), nu = typeOption(o, "numberingSystem"), h12 = option(o, "hour12", "boolean");
  let hc = option(o, "hourCycle", "string", ["h11", "h12", "h23", "h24"]);
  if (h12 !== undefined) hc = null;
  const calendar = ca === undefined ? undefined : ({ gregorian: "gregory", "ethiopic-amete-alem": "ethioaa", islamicc: "islamic-civil", islamic: "islamic-civil", "islamic-rgsa": "islamic-civil" })[ca.toLowerCase()] ?? ca.toLowerCase();
  const s = resolve(wanted, { ca: calendar, nu, hc }, ["ca", "hc", "nu"], DT);
  if (h12 !== undefined) s.locale = s.locale.replace(/-hc-h\d\d/, "").replace(/-u$/, "");
  let tz = o.timeZone;
  if (tz === undefined) s.zone = zone ?? home();
  else { if (zone) wrong("A time zone can't be given here"); tz = String(tz); s.zone = zoneOf(tz); if (!s.zone) range(`Invalid time zone specified: ${tz}`); }
  const f = {};
  for (const [k, values] of PARTS) { const v = k === "fractionalSecondDigits" ? numberOption(o, k, 1, 3, undefined) : option(o, k, "string", values); if (v !== undefined) f[k] = v; }
  option(o, "formatMatcher", "string", ["basic", "best fit"], "best fit");
  const ds = option(o, "dateStyle", "string", ["full", "long", "medium", "short"]), ts = option(o, "timeStyle", "string", ["full", "long", "medium", "short"]);
  s.explicit = { ...f }; s.dateStyle = ds; s.timeStyle = ts; s.required = required; s.defaults = defaults;
  if (ds !== undefined || ts !== undefined) {
    for (const k in f) wrong(`Can't set option ${k} when ${ds !== undefined ? "dateStyle" : "timeStyle"} is used`);
    if (required === "date" && ts !== undefined) wrong("timeStyle can't be used for a date");
    if (required === "time" && ds !== undefined) wrong("dateStyle can't be used for a time");
  } else {
    const has = (...k) => k.some((x) => f[x] !== undefined);
    let need = true;
    if (required !== "time" && has("weekday", "year", "month", "day")) need = false;
    if (required !== "date" && has("dayPeriod", "hour", "minute", "second", "fractionalSecondDigits")) need = false;
    if (need && defaults !== "time") f.year = f.month = f.day = "numeric";
    if (need && defaults !== "date") f.hour = f.minute = f.second = "numeric";
  }
  s.f = f;
  // Hours: as asked, or as usual where the language is spoken.
  const [usual, allowed] = hoursOf(s.locale), twelve = usual === "h" || usual === "K";
  if (h12 !== undefined) { const h11 = allowed.includes("K") && regionOf(s.locale) === "JP"; s.hour = h12 ? (h11 ? "h11" : "h12") : "h23"; } else s.hour = s.hc ?? (twelve ? (usual === "K" ? "h11" : "h12") : "h23");
  s.nf = { data: s.data, nu: s.nu, style: "decimal", notation: "standard", useGrouping: false, signDisplay: "auto", o: { minInt: 1, minFrac: 0, maxFrac: 0, type: "frac", mode: "trunc", step: 1 } };
  s.F = formats(s);
  s.pattern = makePattern(s, s.f, ds, ts);
  return s;
}
const HOUR = { h11: "K", h12: "h", h23: "H", h24: "k" };
/// Another way to count the hours than the pattern has.
function withHours(s, p) {
  const to = HOUR[s.hour];
  return uncut(cut(p).map((x) => (x.text === undefined && KINDS[x.c] === 11 ? { c: to, n: x.n } : x)));
}
function skeletonOf(s, f) {
  let k = "";
  if (f.era) k += "G".repeat(f.era === "short" ? 1 : TEXT_WIDTH[f.era]);
  if (f.year) k += f.year === "2-digit" ? "yy" : "y";
  if (f.month) k += "M".repeat({ "2-digit": 2, numeric: 1 }[f.month] ?? TEXT_WIDTH[f.month]);
  if (f.weekday) k += "E".repeat(f.weekday === "short" ? 1 : TEXT_WIDTH[f.weekday]);
  if (f.day) k += f.day === "2-digit" ? "dd" : "d";
  const twelve = s.hour === "h11" || s.hour === "h12";
  if (f.dayPeriod && (f.hour ? twelve : !f.minute && !f.second)) k += "B".repeat({ short: 1, long: 4, narrow: 5 }[f.dayPeriod]);
  if (f.hour) k += (twelve ? "h" : "H").repeat(f.hour === "2-digit" ? 2 : 1);
  if (f.minute) k += f.minute === "2-digit" ? "mm" : "m";
  // Parts of seconds bring the seconds with them where there are minutes.
  if (f.fractionalSecondDigits && f.minute && !f.second) k += "s";
  if (f.second) k += f.second === "2-digit" ? "ss" : "s";
  if (f.fractionalSecondDigits) k += "S".repeat(f.fractionalSecondDigits);
  if (f.timeZoneName) k += NAMES_OF[f.timeZoneName];
  return k;
}
const STYLES = ["full", "long", "medium", "short"];
function makePattern(s, f, ds, ts) {
  const F = s.F;
  if (ds === undefined && ts === undefined) return withHours(s, fitting(s, skeletonOf(s, f)));
  let date, time;
  if (ds !== undefined) date = F.ds[STYLES.indexOf(ds)];
  if (ts !== undefined) {
    time = F.ts[STYLES.indexOf(ts)];
    const has = cut(time).find((x) => x.text === undefined && KINDS[x.c] === 11), twelve = s.hour === "h11" || s.hour === "h12";
    if ((has.c === "h" || has.c === "K") !== twelve) time = fitting(s, cut(time).filter((x) => x.c && x.c !== "a" && x.c !== "B").map((x) => (KINDS[x.c] === 11 ? (twelve ? "h" : "H") : x.c).repeat(x.n)).join(""));
    time = withHours(s, time);
  }
  if (!date || !time) return date ?? time;
  const i = STYLES.indexOf(ds);
  return glueTime(F.at[i], date, time);
}

/// The fields of a time in a zone.
function fieldsAt(s, t) {
  const sec = ahead(s.zone, t), local = t + sec * 1000, day = Math.floor(local / 864e5), ms = local - day * 864e5;
  const [y, m, d] = CAL[s.ca].split(day), [, eraYear, era] = eraOf(s.ca === "iso8601" ? "gregory" : s.ca, y, day);
  return { t, day, y, m, d, era, eraYear, w: mod(day + 4, 7), h: div(ms, 36e5), min: div(ms, 6e4) % 60, s: div(ms, 1000) % 60, ms: ms % 1000 };
}
const PERIODS = byKey(G.periods);
function periodOf(s, x) {
  let r; for (let l = s.data; r === undefined; l = parentOf(l)) { r = PERIODS.get(l); if (l === "und") break; }
  let found;
  for (const p of (r ?? "").split(";")) {
    const m = /^(\S+) (?:@(\d+)|(\d+) (\d+))$/.exec(p);
    if (!m) continue;
    // Noon is exact as far as is shown.
    if (m[2] !== undefined) { if (m[1] === "noon" && x.h === 12 && !(s.shown?.includes("m") && x.min) && !(s.shown?.includes("s") && x.s)) return "noon"; continue; }
    const a = +m[3], b = +m[4];
    if (a < b ? x.h >= a && x.h < b : x.h >= a || x.h < b) found ??= m[1];
  }
  return found ?? (x.h < 12 ? "am" : "pm");
}
const nth = (list, i) => (list ? list.split("|")[i] : undefined);
function fieldText(s, c, n, x) {
  const w = writer(s.nf), num = (v, k) => w.put(String(Math.abs(v)).padStart(k, "0")), F = s.F, wide = n === 4 ? 0 : n === 5 ? 2 : 1;
  switch (c) {
    case "G": return ["era", (x.era < 0 ? data(s.data, "d").G : F.G)[wide]?.[x.era < 0 ? 2 + x.era : x.era] ?? ""];
    case "y": case "Y": { const y = s.F.usesEra || s.ca !== "gregory" ? x.eraYear : s.eraShown ? x.eraYear : x.y; if (c === "Y") return ["year", num(x.y, n)]; return ["year", n === 2 ? num(mod(y, 100), 2) : (y < 0 ? w.sy[4] : "") + num(y, n)]; }
    case "r": case "u": return ["relatedYear", num(x.y, n)];
    case "M": case "L": {
      let m = x.m, i = m - 1;
      if (n < 3) return ["month", num(m, n)];
      if (s.ca === "hebrew") { const leap = CAL.hebrew.months(x.y) === 13; if (!leap && m > 5) i++; const l = F.M[c === "M" ? "f" : "s"][wide].split("|"); return ["month", leap && m === 7 ? l[13] ?? l[6] : l[i]]; }
      return ["month", nth(F.M[c === "M" ? "f" : "s"][wide], i)];
    }
    case "Q": case "q": return ["quarter", n < 3 ? num(div(x.m + 2, 3), n) : nth(F.Q.f[wide], div(x.m - 1, 3))];
    case "E": return ["weekday", nth(F.E.f[n < 4 ? 1 : n === 4 ? 0 : n === 5 ? 2 : 3], x.w)];
    case "c": case "e": return ["weekday", nth(F.E.s[n < 4 ? 1 : n === 4 ? 0 : n === 5 ? 2 : 3], x.w)];
    case "d": return ["day", num(x.d, n)];
    case "a": return ["dayPeriod", F.a[wide === 1 ? 1 : wide][x.h < 12 ? "am" : "pm"]];
    case "b": case "B": { const p = c === "b" ? (x.h < 12 ? "am" : "pm") : periodOf(s, x), l = F.a[n === 4 ? 0 : n === 5 ? 2 : 1]; return ["dayPeriod", l[p] ?? (p === "noon" ? l.afternoon1 : undefined) ?? l[x.h < 12 ? "am" : "pm"]]; }
    case "h": return ["hour", num(x.h % 12 || 12, n)];
    case "K": return ["hour", num(x.h % 12, n)];
    case "H": return ["hour", num(x.h, n)];
    case "k": return ["hour", num(x.h || 24, n)];
    case "m": return ["minute", num(x.min, n)];
    case "s": return ["second", num(x.s, n)];
    case "S": return ["fractionalSecond", w.put(String(x.ms).padStart(3, "0").slice(0, n))];
    case "z": return ["timeZoneName", zoneName(s, s.zone, x.t, n === 4 ? "long" : "short")];
    case "O": return ["timeZoneName", zoneName(s, s.zone, x.t, n === 4 ? "longOffset" : "shortOffset")];
    case "v": return ["timeZoneName", zoneName(s, s.zone, x.t, n === 4 ? "longGeneric" : "shortGeneric")];
    default: return ["literal", ""];
  }
}
function written(s, p, x) {
  const l = cut(p), out = [];
  s.eraShown = l.some((q) => q.c === "G"); s.shown = l.map((q) => q.c ?? "").join("");
  // Minutes and seconds have two digits next to others.
  for (const q of l) { if (q.text !== undefined) out.push({ type: "literal", value: q.text }); else { const [type, value] = fieldText(s, q.c, q.n, x); out.push({ type, value }); } }
  return glue(out);
}

// ---- what is formatted ----

const TEMPORAL = Object.fromEntries(["Instant", "PlainDate", "PlainTime", "PlainDateTime", "PlainYearMonth", "PlainMonthDay", "ZonedDateTime"].map((k) => [nat.class[k], k]));
const temporal = (v) => { const s = state(v); return s && TEMPORAL[s[0]] ? [TEMPORAL[s[0]], s[1]] : null; };
const FITS = { PlainDate: ["weekday", "era", "year", "month", "day"], PlainYearMonth: ["era", "year", "month"], PlainMonthDay: ["month", "day"], PlainTime: ["dayPeriod", "hour", "minute", "second", "fractionalSecondDigits"], PlainDateTime: ["weekday", "era", "year", "month", "day", "dayPeriod", "hour", "minute", "second", "fractionalSecondDigits"] };
const FILLS = { PlainDate: ["year", "month", "day"], PlainYearMonth: ["year", "month"], PlainMonthDay: ["month", "day"], PlainTime: ["hour", "minute", "second"], PlainDateTime: ["year", "month", "day", "hour", "minute", "second"], Instant: ["year", "month", "day", "hour", "minute", "second"] };
const UTCZONE = { id: "UTC", utc: true };
/// A formatter and a time for what a program gives: a number, a `Date` or
/// one of the objects of `Temporal`.
function moment(s, v) {
  const x = temporal(v);
  if (!x) {
    let t = v === undefined ? nat.now() : nat.time(v) ?? Number(v);
    if (!(Math.abs(t) <= 8.64e15)) range("Invalid time value");
    return [s, Math.trunc(t) + 0, "Date"];
  }
  const [k, o] = x;
  if (k === "ZonedDateTime") wrong("A ZonedDateTime can't be formatted like this: use its toLocaleString");
  if (o.calendar !== undefined && o.calendar !== s.ca && (o.calendar !== "iso8601" || k === "PlainYearMonth" || k === "PlainMonthDay")) range(`The calendar of the ${k}, ${o.calendar}, is not ${s.ca}`);
  const one = (s.kinds ??= {})[k] ?? (s.kinds[k] = forKind(s, k));
  if (k === "Instant") return [one, Number(o.ns >= 0n ? o.ns / 1000000n : -((-o.ns + 999999n) / 1000000n)), k];
  const day = o.year === undefined ? 0 : daysOf(o.year, o.month, o.day), ms = o.hour === undefined ? (k === "PlainTime" ? 0 : 432e5) : o.hour * 36e5 + o.minute * 6e4 + o.second * 1e3 + o.ms;
  return [one, day * 864e5 + ms, k];
}
function forKind(s, k) {
  const r = { ...s, zone: k === "Instant" ? s.zone : UTCZONE, kinds: undefined };
  const { dateStyle: ds, timeStyle: ts } = s;
  if (ds !== undefined || ts !== undefined) {
    if (k === "Instant") return r;
    const date = k !== "PlainTime" && ds, time = (k === "PlainTime" || k === "PlainDateTime") && ts;
    if (!date && !time) wrong(`The options don't fit a ${k}`);
    if (k === "PlainYearMonth" || k === "PlainMonthDay") {
      // The style with only some of its fields.
      const keep = k === "PlainYearMonth" ? "GyM" : "Md", sk = cut(s.F.ds[STYLES.indexOf(ds)]).filter((x) => x.c && keep.includes(x.c.replace("L", "M"))).map((x) => x.c.replace("L", "M").repeat(x.n)).join("");
      r.pattern = fitting(s, sk);
    } else {
      r.pattern = makePattern(s, {}, date || undefined, time || undefined);
      if (time) r.pattern = uncut(cut(r.pattern).filter((x, i, l) => !(x.c === "z") && !(x.text !== undefined && l[i + 1]?.c === "z" && i + 2 === l.length)));
    }
    return r;
  }
  const f = {}; let any = false;
  if (k === "Instant") { Object.assign(f, s.explicit); any = ["weekday", "year", "month", "day", "dayPeriod", "hour", "minute", "second", "fractionalSecondDigits"].some((x) => f[x] !== undefined); } else {
    for (const x of FITS[k]) if (s.explicit[x] !== undefined) { f[x] = s.explicit[x]; if (x !== "era") any = true; }
    if (!any && Object.keys(s.explicit).some((x) => !["era", "timeZoneName"].includes(x))) wrong(`The options don't fit a ${k}`);
  }
  if (!any) for (const x of FILLS[k]) f[x] = "numeric";
  if (k !== "Instant") delete f.timeZoneName;
  r.pattern = makePattern(s, f);
  r.f = f;
  return r;
}
const dateParts = (s, v) => { const [f, t] = moment(s, v); return written(f, f.pattern, fieldsAt(f, t)); };

// From one time to another, with what is the same written once.
const ORDER = [["G", (x) => x.era], ["y", (x) => x.y], ["M", (x) => x.m], ["d", (x) => x.d], ["a", (x) => +(x.h >= 12)], ["B", (x, s) => periodOf(s, x)], ["h", (x) => x.h], ["m", (x) => x.min], ["s", (x) => x.s], ["S", (x) => x.ms]];
function dateRange(s, a, b) {
  if (a === undefined || b === undefined) wrong("Both ends of the range are needed");
  const p = temporal(a), q = temporal(b);
  if ((p && p[0]) !== (q && q[0])) wrong("The ends of the range are of different kinds");
  const [f, t] = moment(s, a), [, u] = moment(s, b), x = fieldsAt(f, t), y = fieldsAt(f, u), tag = (l, source) => l.map((z) => ({ ...z, source }));
  const l = cut(f.pattern), shows = (c) => l.some((z) => z.c && (KINDS[z.c] === KINDS[c]));
  const small = shows("S") ? 9 : shows("s") ? 8 : shows("m") ? 7 : shows("h") ? 6 : shows("a") ? 5 : shows("d") || shows("E") ? 3 : shows("M") ? 2 : shows("y") ? 1 : 0;
  // The largest field that is different.
  let k = null;
  for (let i = 0; i <= Math.max(small, 0); i++) { const [c, g] = ORDER[i]; if (g(x, f) !== g(y, f)) { if (c === "B" && !l.some((z) => z.c === "B")) continue; k = c; break; } }
  if (k === null) return tag(written(f, f.pattern, x), "shared");
  const F = f.F, w = { h11: "K", h12: "h", h23: "H", h24: "k" }[f.hour], twelve = w === "h" || w === "K";
  const sk = l.filter((z) => z.c && z.c !== "a").map((z) => ({ c: { L: "M", c: "E", K: "h", k: "H" }[z.c] ?? z.c, n: z.n }));
  const dates = sk.filter((z) => KINDS[z.c] < 10), times = sk.filter((z) => KINDS[z.c] >= 10), join = (v) => v.slice().sort((g, h) => KINDS[g.c] - KINDS[h.c]).map((z) => z.c.repeat(z.n)).join("");
  const find = (part, key) => {
    const want = kinds(join(part)); let best = null, least = Infinity;
    for (const [name, forms] of Object.entries(F.iv)) {
      const has = kinds(name); let d = 0;
      for (let i = 0; i < 16; i++) { if (!want[i] !== !has[i]) { if (i === 15 && want[i] && !has[i]) { d += 0x800; continue; } d = Infinity; break; } if (want[i]) d += Math.abs(want[i].k - has[i].k); }
      if (d < least) { least = d; best = [name, forms]; }
    }
    if (!best) return null;
    const p = best[1][key] ?? null;
    return p && adjustRange(p, want, kinds(best[0]));
  };
  const two = (form) => {
    // The second part begins where a field comes for the second time.
    const c = cut(form), seen = new Set(); let i = 0;
    for (; i < c.length; i++) if (c[i].c) { if (seen.has(KINDS[c[i].c])) break; seen.add(KINDS[c[i].c]); }
    return [c.slice(0, i), c.slice(i)];
  };
  f.eraShown = shows("G"); f.shown = l.map((z) => z.c ?? "").join("");
  // What is written from the first to the last of the fields is of one of the
  // times, and what is around them of both.
  const side = (part, v, source, from, to) => part.map((z, i) => {
    const mine = i >= from && i <= to;
    if (z.text !== undefined) return { type: "literal", value: z.text, source: mine ? source : "shared" };
    const [type, value] = fieldText(f, z.c, z.n, v);
    return { type, value, source: mine ? source : "shared" };
  });
  const whole = (p, v, source) => { const c = cut(p); return side(c, v, source, c.findIndex((z) => z.c), c.findLastIndex((z) => z.c)); };
  const between = (p) => { const g = F.if.split(/\{[01]\}/).map((value) => ({ type: "literal", value, source: "shared" })); return [g[0], ...whole(p, x, "startRange"), g[1], ...whole(p, y, "endRange"), g[2]]; };
  const isTime = ORDER.findIndex((z) => z[0] === k) >= 4;
  let form = null;
  const key = k === "h" && !twelve ? "H" : k === "a" && !twelve ? "H" : k;
  if (k !== "s" && k !== "S") {
    if (!times.length || !dates.length) form = find(sk, key);
    else if (isTime) { form = find(times, key); if (form) form = glueTime(F.dt[3], uncut(cut(fitting(f, join(dates)))), form); }
  }
  if (!form && dates.length && times.length && isTime) {
    // On one day: that is written once, before or after both times.
    const time = between(withHours(f, fitting(f, join(times)))), d = side(cut(fitting(f, join(dates))), x, "shared", 0, -1);
    return glueSourced(F.dt[3].split(/(\{[01]\})/).flatMap((t) => (t === "{0}" ? time : t === "{1}" ? d : [{ type: "literal", value: uncute(t), source: "shared" }])));
  }
  // Times on different days need the days.
  if (!form && !dates.length && !isTime) return glueSourced(between(glueTime(F.at[3], fitting(f, "yMd"), f.pattern)));
  if (!form) return glueSourced(between(f.pattern));
  form = withHours(f, form);
  const [one, rest] = two(form);
  // What stands on one side only holds for both.
  const both = new Set(rest.filter((z) => z.c).map((z) => KINDS[z.c])), first = new Set(one.filter((z) => z.c).map((z) => KINDS[z.c])), out = [];
  for (const [part, v, source, others] of [[one, x, "startRange", both], [rest, y, "endRange", first]]) { const twice = (z) => z.c && others.has(KINDS[z.c]); out.push(...side(part, v, source, part.findIndex(twice), part.findLastIndex(twice))); }
  return glueSourced(out);
}
function adjustRange(p, want, has) {
  return uncut(cut(p).map((x) => {
    if (x.text !== undefined) return x;
    const i = KINDS[x.c], a = want[i], b = has[i];
    if (i === 15 && a) return { c: a.c, n: a.n };
    if (!a || !b || (i >= 10 && i < 15) || i === 7) return x;
    const word = a.k < 0;
    if (a.n !== b.n && word === b.k < 0 && word === kindOf(x.c, x.n) < 0 && (word || i !== 3)) return { c: x.c, n: i === 6 && x.n < 4 && a.n < 4 ? x.n : a.n };
    return x;
  }));
}
Object.assign(L, {
  "DateTimeFormat": (l, o) => dateOptions(l, o, "any", "date"),
  "DateTimeFormat.supportedLocalesOf": supported,
  "DateTimeFormat.format": (s) => (s.bound ??= fn((v) => text(dateParts(s, v)), "", 1)),
  "DateTimeFormat.formatToParts": (s, v) => dateParts(s, v),
  "DateTimeFormat.formatRange": (s, a, b) => text(dateRange(s, a, b)),
  "DateTimeFormat.formatRangeToParts": (s, a, b) => bare2(dateRange(s, a, b)),
  "DateTimeFormat.resolvedOptions"(s) {
    const r = { locale: s.locale, calendar: s.ca, numberingSystem: s.nu, timeZone: s.zone.utc ? "UTC" : s.zone.id }, l = cut(s.pattern), of = (i) => l.find((x) => x.c && KINDS[x.c] === i);
    if (of(11)) { r.hourCycle = s.hour; r.hour12 = s.hour === "h11" || s.hour === "h12"; }
    if (s.dateStyle === undefined && s.timeStyle === undefined) {
      const words = (x) => (x.n === 4 ? "long" : x.n === 5 ? "narrow" : "short"), num = (x) => (x.n === 2 ? "2-digit" : "numeric");
      const put = (k, i, f) => { const x = of(i); if (x) r[k] = f(x); };
      put("weekday", 6, words); put("era", 0, words); put("year", 1, num); put("month", 3, (x) => (x.n > 2 ? words(x) : num(x))); put("day", 7, num);
      if (l.some((x) => x.c === "B")) r.dayPeriod = s.f.dayPeriod;
      put("hour", 11, num); put("minute", 12, num); put("second", 13, num); put("fractionalSecondDigits", 14, (x) => x.n);
      if (of(15)) r.timeZoneName = s.f.timeZoneName;
    }
    if (s.dateStyle !== undefined) r.dateStyle = s.dateStyle;
    if (s.timeStyle !== undefined) r.timeStyle = s.timeStyle;
    return r;
  },
  // `toLocaleString` of dates and of what `Temporal` has.
  "date"(t, l, o, required, defaults) {
    if (t !== t) return "Invalid Date";
    if (o === undefined && (l === undefined || typeof l === "string")) { const k = `${l} ${required} ${defaults} ${nat.zone()}`; let s = quickDates.get(k); if (!s) { if (quickDates.size > 20) quickDates.clear(); quickDates.set(k, (s = dateOptions(l, o, required, defaults))); } return text(dateParts(s, t)); }
    return text(dateParts(dateOptions(l, o, required, defaults), t));
  },
  "temporal"(v, l, o, required, defaults) { return text(dateParts(dateOptions(l, o, required, defaults), v)); },
  // A ZonedDateTime brings its own zone.
  "zoned"(ns, zone, calendar, l, o) {
    const z = zoneOf(zone), s = dateOptions(l, o, "any", "all", z);
    if (calendar !== "iso8601" && calendar !== s.ca) range(`The calendar, ${calendar}, is not ${s.ca}`);
    const f = Object.keys(s.explicit).some((k) => k !== "era" && k !== "timeZoneName") || s.dateStyle || s.timeStyle ? s : { ...s, pattern: makePattern(s, { ...s.f, timeZoneName: s.explicit.timeZoneName ?? "short" }) };
    return text(written(f, f.pattern, fieldsAt(f, Number(ns >= 0n ? ns / 1000000n : -((-ns + 999999n) / 1000000n)))));
  },
  "duration": (d, l, o) => text(durationParts(L.DurationFormat(l, o), d)),
});
const quickDates = new Map();
