// Random calls to `Temporal`. Another program, the one its authors wrote to try
// it out, gives the same.
function make_temp() {
let seed = globalThis.SEED; const rnd = () => { seed = (seed + 0x6D2B79F5) | 0; let t = Math.imul(seed ^ (seed >>> 15), 1 | seed); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; }, pick = (a) => a[Math.floor(rnd() * a.length)], maybe = (p) => rnd() < p, int = (a, b) => a + Math.floor(rnd() * (b - a + 1));
const p2 = (n) => String(n).padStart(2, "0"), CALS = globalThis.CALS ? ["gregory", "japanese", "buddhist", "roc", "indian", "persian", "islamic-civil", "islamic-tbla", "islamic-umalqura", "hebrew", "coptic", "ethiopic", "ethioaa"] : ["iso8601"];
const ZONES = ["UTC", "Asia/Kolkata", "America/New_York", "Europe/London", "+05:30", "America/St_Johns", "Australia/Lord_Howe", "Pacific/Apia", "America/Sao_Paulo", "Asia/Calcutta"];
const U = ["year", "month", "week", "day", "hour", "minute", "second", "millisecond", "microsecond", "nanosecond"], M = ["ceil", "floor", "expand", "trunc", "halfCeil", "halfFloor", "halfExpand", "halfTrunc", "halfEven"];
const y = () => maybe(.05) ? int(-271821, 275760) : maybe(.1) ? int(1, 4000) : int(1960, 2040);
const yy = (n) => n >= 0 && n <= 9999 ? String(n).padStart(4, "0") : (n < 0 ? "-" : "+") + String(Math.abs(n)).padStart(6, "0");
const date = () => { const a = y(), m = int(1, 12); return `${yy(a)}-${p2(m)}-${p2(maybe(.2) ? int(27, 31) : int(1, 28))}`; };
const time = () => { let s = p2(int(0, 23)) + ":" + p2(pick([0, 0, 30, 59, int(0, 59)])); if (maybe(.6)) { s += ":" + p2(pick([0, 59, int(0, 59)])); if (maybe(.4)) s += "." + String(int(0, 999999999)).padStart(9, "0").slice(0, pick([1, 3, 6, 9])); } return s; };
const dur = (kinds = U) => { const o = {}, s = maybe(.3) ? -1 : 1; for (const u of kinds) if (maybe(.35)) o[u + "s"] = s * (maybe(.1) ? int(0, 5000) : int(0, 40)); if (!Object.keys(o).length) o[pick(kinds) + "s"] = s * int(0, 30); return o; };
const opts = (us) => { const o = {}; const i = int(0, us.length - 1); if (maybe(.7)) o.smallestUnit = us[i] + (maybe(.1) ? "s" : ""); if (maybe(.5)) o.largestUnit = us[int(0, maybe(.1) ? us.length - 1 : i)]; if (maybe(.3)) o.roundingIncrement = pick([1, 2, 3, 5, 10, 15, 30, 7, 100]); if (maybe(.5)) o.roundingMode = pick(M); return o; };
const J = (x) => JSON.stringify(x, (k, v) => (typeof v === "bigint" ? v + "n" : v));
const show = (x) => (x === null || x === undefined ? String(x) : typeof x === "object" ? x.toString() : String(x));
const FIELDS = ["era", "eraYear", "year", "month", "monthCode", "day", "dayOfWeek", "dayOfYear", "weekOfYear", "yearOfWeek", "daysInWeek", "daysInMonth", "daysInYear", "monthsInYear", "inLeapYear", "hour", "minute", "second", "millisecond", "microsecond", "nanosecond", "offset", "hoursInDay", "epochMilliseconds", "offsetNanoseconds"];
const T = Temporal;
for (let i = 0; i < +(globalThis.COUNT ?? 1000); i++) {
  let what, f; const c = pick(CALS), ca = c === "iso8601" ? "" : `[u-ca=${c}]`, z = pick(ZONES);
  const D = () => date() + ca, DT = () => date() + "T" + time() + ca, ZT = () => { return `${date()}T${time()}[${z}]${ca}`; };
  const k = globalThis.WHAT ?? pick(["date", "datetime", "time", "instant", "zoned", "month", "day", "duration", "relative", "parse"]), op = pick(["add", "subtract", "until", "since", "round", "with", "fields", "string", "from", "convert"]);
  const ov = () => (maybe(.2) ? { overflow: pick(["reject", "constrain"]) } : undefined);
  const near = (a) => a; void near;
  if (k === "date" || k === "datetime" || k === "zoned") {
    const C = { date: T.PlainDate, datetime: T.PlainDateTime, zoned: T.ZonedDateTime }[k], S = { date: D, datetime: DT, zoned: ZT }[k], a = S(), us = k === "date" ? U.slice(0, 4) : U;
    if (op === "add" || op === "subtract") { const d = dur(), o = ov(); what = [a, op, d, o]; f = () => C.from(a)[op](d, o); }
    else if (op === "until" || op === "since") { const e = maybe(.5) ? dur() : null, b = e ? null : S(), o = opts(us); what = [a, op, e ?? b, o]; f = () => { const x = C.from(a); return x[op](e ? x.add(e) : b, o); }; }
    else if (op === "round" && k !== "date") { const o = opts(U.slice(3)); delete o.largestUnit; what = [a, op, o]; f = () => C.from(a).round(o); }
    else if (op === "with") { const w = {}; for (const [n, v] of [["year", int(1900, 2100)], ["month", int(1, 14)], ["day", int(1, 32)], ["hour", int(0, 25)], ["minute", int(0, 70)], ["monthCode", pick(["M01", "M05", "M05L", "M12", "M13", "M06"])]]) if (maybe(.3)) w[n] = v; const o = ov(); what = [a, op, w, o]; f = () => C.from(a).with(w, o); }
    else if (op === "string") { const o = {}; if (maybe(.4)) o.smallestUnit = pick(["minute", "second", "millisecond", "microsecond"]); if (maybe(.4)) o.fractionalSecondDigits = pick([0, 1, 3, 7, "auto"]); if (maybe(.3)) o.roundingMode = pick(M); if (maybe(.4)) o.calendarName = pick(["auto", "always", "never", "critical"]); if (maybe(.2)) o.offset = pick(["never", "auto"]); if (maybe(.2)) o.timeZoneName = pick(["never", "critical"]); what = [a, op, o]; f = () => C.from(a).toString(o); }
    else if (op === "convert") { const g = pick(["toPlainDate", "toPlainTime", "toPlainDateTime", "toPlainYearMonth", "toPlainMonthDay", "toInstant", "startOfDay", "toZonedDateTime", "next", "previous", "toJSON", "withCalendar"]), zz = pick(ZONES), cc = pick(CALS); what = [a, g, zz, cc]; f = () => { const x = C.from(a); return g === "next" || g === "previous" ? x.getTimeZoneTransition(g) : g === "withCalendar" ? x[g](cc) : g === "toZonedDateTime" ? x[g](zz) : x[g](); }; }
    else if (op === "from") { const o = {}; for (const [n, v] of [["year", int(1960, 2040)], ["month", int(1, 13)], ["day", int(1, 31)]]) if (maybe(.95)) o[n] = v; if (maybe(.2)) o.monthCode = "M" + p2(int(1, 13)); if (maybe(.3)) o.hour = int(0, 24); if (k === "zoned") o.timeZone = z; if (ca) o.calendar = c; const q = ov(); what = [k, "from", o, q]; f = () => C.from(o, q); }
    else { what = [a, "fields"]; f = () => { const x = C.from(a); return FIELDS.map((n) => x[n]).join(" "); }; }
  } else if (k === "time") {
    const a = time(), b = time(), d = dur(U.slice(4)), o = opts(U.slice(4)), g = pick(["add", "subtract", "until", "since", "round", "toString"]); if (g === "round") delete o.largestUnit; what = [a, g, b, d, o]; f = () => { const x = T.PlainTime.from(a); return g === "add" || g === "subtract" ? x[g](d) : g === "round" || g === "toString" ? x[g](o) : x[g](b, o); };
  } else if (k === "instant") {
    const mk = () => date() + "T" + time() + pick(["Z", "+05:30", "-03:30", "z", "+00:00:01"]), a = mk(), b = mk(), d = dur(maybe(.9) ? U.slice(4) : U), o = opts(U.slice(4)), g = pick(["add", "subtract", "until", "since", "round", "toString", "epochMilliseconds", "toZonedDateTimeISO"]); if (g === "round") delete o.largestUnit; if (g === "toString" && maybe(.4)) o.timeZone = z; what = [a, g, b, d, o, z]; f = () => { const x = T.Instant.from(a); return g === "epochMilliseconds" ? x[g] : g === "toZonedDateTimeISO" ? x[g](z) : g === "add" || g === "subtract" ? x[g](d) : g === "round" || g === "toString" ? x[g](o) : x[g](b, o); };
  } else if (k === "month") {
    const mk = () => (ca ? D() : date().replace(/-\d\d$/, "")), a = mk(), b = mk(), d = dur(U.slice(0, maybe(.9) ? 2 : 4)), o = opts(U.slice(0, 2)), g = pick(["add", "subtract", "until", "since", "toString", "toPlainDate", "with", "daysInMonth"]), w = maybe(.5) ? { month: int(1, 13) } : { year: int(1900, 2100) }, q = ov(); what = [a, g, b, d, o, w, q]; f = () => { const x = T.PlainYearMonth.from(a); return g === "daysInMonth" ? [x.year, x.month, x.monthCode, x.daysInMonth, x.daysInYear, x.monthsInYear, x.inLeapYear].join() : g === "with" ? x.with(w, q) : g === "toPlainDate" ? x[g]({ day: int(1, 31) }) : g === "add" || g === "subtract" ? x[g](d, q) : g === "toString" ? x[g]() : x[g](b, o); };
  } else if (k === "day") {
    const a = ca ? D() : date().slice(-5), g = pick(["toString", "with", "toPlainDate", "from"]), w = maybe(.5) ? { day: int(1, 31) } : { monthCode: "M" + p2(int(1, 13)) }, q = ov(), yr = int(1900, 2100), fr = { monthCode: "M" + p2(int(1, 13)), day: int(1, 31) }; if (ca) fr.calendar = c; if (maybe(.3)) fr.year = yr; what = [a, g, w, q, yr, fr]; f = () => { if (g === "from") return T.PlainMonthDay.from(fr, q); const x = T.PlainMonthDay.from(a); return g === "with" ? x.with(w, q) : g === "toPlainDate" ? x[g]({ year: yr }) : x[g]() + x.monthCode + x.day; };
  } else if (k === "duration") {
    const a = dur(maybe(.7) ? U.slice(3) : U), b = dur(U.slice(3)), o = opts(U.slice(maybe(.9) ? 3 : 0)), g = pick(["add", "subtract", "round", "total", "toString", "negated", "abs", "compare", "from"]), u = pick(U.slice(3)), so = maybe(.5) ? { fractionalSecondDigits: int(0, 9), roundingMode: pick(M) } : maybe(.5) ? { smallestUnit: pick(["second", "millisecond"]) } : {}, txt = pick(["P1Y2M3W4DT5H6M7.008009S", "PT1.5H", "-PT0.25M", "P1D", "PT", "P", "+P1W", "PT1H1.5M", "pt36h", "P1.5D", "PT1,5S", "PT1.5H3M"]); what = [a, g, b, o, u, so, txt]; f = () => { if (g === "from") return T.Duration.from(txt); if (g === "compare") return T.Duration.compare(a, b); const x = T.Duration.from(a); return g === "round" ? x.round(o) : g === "total" ? x.total(u) : g === "toString" ? x.toString(so) : g === "add" || g === "subtract" ? x[g](b) : x[g](); };
  } else if (k === "relative") {
    const a = dur(), b = dur(), o = opts(U), u = pick(U), r = pick([D, D, ZT, DT])(), g = pick(["round", "round", "total", "compare"]); what = [a, g, r, g === "compare" ? b : g === "total" ? u : o]; f = () => { const x = T.Duration.from(a); return g === "round" ? x.round({ ...o, relativeTo: r }) : g === "total" ? x.total({ unit: u, relativeTo: r }) : T.Duration.compare(a, b, { relativeTo: r }); };
  } else {
    const t = pick(["2020-02-30", "20200229", "2020-02-29T10", "2020-02-29T1030", "2020-02-29T10:30:60", "2020-02-29 10:30Z", "2020-02-29T10:30+0530", "2020-02-29T10:30+05:30[Asia/Kolkata]", "2020-02-29T10:30[Asia/Kolkata][u-ca=hebrew]", "2020-02-29[u-ca=iso8601][u-ca=hebrew]", "2020-02-29[!u-ca=iso8601][u-ca=hebrew]", "2020-02-29[foo=bar]", "2020-02-29[!foo=bar]", "-000000-01-01", "+002020-01-01", "2020-01", "202001", "01-31", "0131", "--01-31", "T10", "10", "1030", "12:30", "2020-02-29T24:00", "2020-2-9", "2020-02-29T10:3000", "2020-02-29T10:30:00.1234567891", "2020-02-29T10:30:00,5", "", "x", "2020-03-08T02:30[America/New_York]", "2020-11-01T01:30-05:00[America/New_York]", "2020-11-01T01:30-07:00[America/New_York]", "2020-02-29T10:30Z[Asia/Kolkata]", "T12:00[UTC]", "1970-01-01T00:00:00-00:00", "2020-02-29T10:30:00+05:30:30.5", "10:30+01:00", "2020-02-29T10:30[+05:30]", "2020-02-29T10:30[+05:30:01]", "0229", "1230", "1301", "202013", "2020-12", "1220"]), C = pick(["PlainDate", "PlainDateTime", "PlainTime", "PlainYearMonth", "PlainMonthDay", "Instant", "ZonedDateTime"]); what = [C, t]; f = () => T[C].from(t);
  }
  let r; try { r = show(f()); } catch (e) { r = e.name + (globalThis.MSG ? " " + e.message + e.stack : ""); }
  console.log(k + " " + J(what) + " → " + r);
}
}
// Of each kind.
globalThis.SEED = 1; globalThis.COUNT = 80; globalThis.WHAT='date';
make_temp();
delete globalThis.WHAT;
globalThis.SEED = 1; globalThis.COUNT = 80; globalThis.WHAT='datetime';
make_temp();
delete globalThis.WHAT;
globalThis.SEED = 1; globalThis.COUNT = 80; globalThis.WHAT='time';
make_temp();
delete globalThis.WHAT;
globalThis.SEED = 1; globalThis.COUNT = 80; globalThis.WHAT='instant';
make_temp();
delete globalThis.WHAT;
globalThis.SEED = 1; globalThis.COUNT = 80; globalThis.WHAT='zoned';
make_temp();
delete globalThis.WHAT;
globalThis.SEED = 1; globalThis.COUNT = 80; globalThis.WHAT='duration';
make_temp();
delete globalThis.WHAT;
globalThis.SEED = 1; globalThis.COUNT = 80; globalThis.WHAT='relative';
make_temp();
delete globalThis.WHAT;
globalThis.SEED = 1; globalThis.COUNT = 80; globalThis.WHAT='parse';
make_temp();
delete globalThis.WHAT;
globalThis.SEED = 1; globalThis.COUNT = 25; globalThis.WHAT='month';
make_temp();
delete globalThis.WHAT;
globalThis.SEED = 1; globalThis.COUNT = 25; globalThis.WHAT='day';
make_temp();
delete globalThis.WHAT;
