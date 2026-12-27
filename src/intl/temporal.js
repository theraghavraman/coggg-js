
// ---- Temporal ----

const own = (o, k) => Object.prototype.hasOwnProperty.call(o, k);
const range = (m) => { throw new RangeError(m); }, wrong = (m) => { throw new TypeError(m); };
const windowsZone = (n) => JSON.parse(nat.text("general")).windows[n];
const isObject = (v) => v !== null && (typeof v === "object" || typeof v === "function");
const CLASS = nat.class, T = {};
const stateOf = (v, c) => { const s = isObject(v) ? nat.state(v) : undefined; return s && s[0] === CLASS[c] ? s[1] : undefined; };
const make = (c, s) => nat.make(CLASS[c], s);

// ---- options and numbers ----

const optionsOf = (o) => (o === undefined ? Object.create(null) : isObject(o) ? o : wrong("The options are not an object"));
function choice(o, k, values, usual) {
  let v = o[k];
  if (v === undefined) { if (usual === null) range(`The option ${k} is needed`); return usual; }
  v = String(v);
  if (!values.includes(v)) range(`The value ${v} is out of range for option ${k}`);
  return v;
}
const overflowOf = (o) => choice(o, "overflow", ["constrain", "reject"], "constrain");
const disambiguationOf = (o) => choice(o, "disambiguation", ["compatible", "earlier", "later", "reject"], "compatible");
const offsetOption = (o, usual) => choice(o, "offset", ["prefer", "use", "ignore", "reject"], usual);
const MODES = ["ceil", "floor", "expand", "trunc", "halfCeil", "halfFloor", "halfExpand", "halfTrunc", "halfEven"];
const modeOf = (o, usual) => choice(o, "roundingMode", MODES, usual);
function whole(v) { v = +v; if (!Number.isFinite(v)) range("A whole number is needed"); return Math.trunc(v) + 0; }
function positive(v) { v = whole(v); if (v <= 0) range("A number above zero is needed"); return v; }
function exact(v) { v = +v; if (!Number.isInteger(v)) range(`${v} is not a whole number`); return v + 0; }
const optional = (v, usual = 0) => (v === undefined ? usual : whole(v));
function incrementOf(o) { const v = o.roundingIncrement; if (v === undefined) return 1; const n = whole(v); if (n < 1 || n > 1e9) range("roundingIncrement is out of range"); return n; }
function checkIncrement(n, most, same) { if (n > (same ? most : most - 1) || most % n !== 0) range(`roundingIncrement ${n} doesn't divide ${most}`); }
const UNITS = ["year", "month", "week", "day", "hour", "minute", "second", "millisecond", "microsecond", "nanosecond"], PLURAL = UNITS.map((u) => u + "s"), PLACE = Object.fromEntries(UNITS.map((u, i) => [u, i]));
const LENGTH = { day: 86400000000000n, hour: 3600000000000n, minute: 60000000000n, second: 1000000000n, millisecond: 1000000n, microsecond: 1000n, nanosecond: 1n };
const MOST = { hour: 24, minute: 60, second: 60, millisecond: 1000, microsecond: 1000, nanosecond: 1000 };
const isTime = (u) => PLACE[u] > 3, isLong = (u) => PLACE[u] < 3, larger = (a, b) => (PLACE[a] < PLACE[b] ? a : b);
/// A unit that a program names. `kind` is "date", "time" or "both".
function unitOf(o, k, kind, usual, more = []) {
  let v = o[k];
  if (v === undefined) { if (usual === null) range(`The option ${k} is needed`); return usual; }
  v = String(v);
  if (more.includes(v)) return v;
  const u = PLURAL.includes(v) ? v.slice(0, -1) : v;
  if (!own(PLACE, u) || (kind === "date" && isTime(u)) || (kind === "time" && !isTime(u))) range(`The value ${v} is out of range for option ${k}`);
  return u;
}
const DAY = 86400000000000, DAYN = 86400000000000n, abs = (x) => (x < 0n ? -x : x), signOf = (x) => (x < 0 ? -1 : x > 0 ? 1 : 0);
const floorDiv = (a, b) => { const q = a / b; return a % b < 0n ? q - 1n : q; };
/// Whether to go away from zero, for what is left of `half` twice over.
function away(mode, negative, twice, len, even) {
  if (twice === 0n) return false;
  switch (mode) {
    case "ceil": return !negative;
    case "floor": return negative;
    case "expand": return true;
    case "trunc": return false;
  }
  if (twice !== len) return twice > len;
  return mode === "halfExpand" || (mode === "halfCeil" && !negative) || (mode === "halfFloor" && negative) || (mode === "halfEven" && !even);
}
function rounded(x, step, mode) {
  const n = x < 0n, a = abs(x), q = a / step, r = a % step, up = away(mode, n, r * 2n, step, q % 2n === 0n), v = (up ? q + 1n : q) * step;
  return n ? -v : v;
}
/// For times on the line of all times, down is always towards the past.
const roundedLine = (x, step, mode) => { const base = floorDiv(x, step) * step, r = x - base, m = { trunc: "floor", expand: "ceil", halfTrunc: "halfFloor", halfExpand: "halfCeil" }[mode] ?? mode; return base + (away(m, false, r * 2n, step, floorDiv(x, step) % 2n === 0n) ? step : 0n); };

// ---- texts ----

const TIME = "(\\d\\d)(?::?(\\d\\d)(?::?(\\d\\d)(?:[.,](\\d{1,9}))?)?)?", ZONE = "([zZ]|[+-]\\d\\d(?::?\\d\\d(?::?\\d\\d(?:[.,]\\d{1,9})?)?)?)", NOTES = "((?:\\[!?[^\\]]*\\])*)";
const DATE_TEXT = new RegExp(`^([+-]\\d{6}|\\d{4})(?:-(\\d\\d)-(\\d\\d)|(\\d\\d)(\\d\\d))(?:[tT ]${TIME}${ZONE}?)?${NOTES}$`);
const TIME_TEXT = new RegExp(`^([tT]?)${TIME}${ZONE}?${NOTES}$`), MONTH_TEXT = new RegExp(`^([+-]\\d{6}|\\d{4})-?(\\d\\d)${NOTES}$`), DAY_TEXT = new RegExp(`^(?:--)?(\\d\\d)-?(\\d\\d)${NOTES}$`);
const evenColons = (t) => { const m = /[tT ]?(\d\d)(:?)(\d\d)(?:(:?)(\d\d))?/.exec(t); return !m || m[4] === undefined || m[2] === m[4]; };
/// What stands in brackets after a time: a zone and a calendar.
function notes(text) {
  const r = { zone: undefined, calendar: undefined }; let first = true, calendars = 0, strict = false;
  for (const m of text.matchAll(/\[(!?)([^\]]*)\]/g)) {
    const [, must, x] = m, k = /^([a-z_][a-z0-9_-]*)=([A-Za-z0-9]+(?:-[A-Za-z0-9]+)*)$/.exec(x);
    if (!k) { if (!first || x.includes("=") || !/^([+-]\d\d(:?\d\d)?|[A-Za-z._][A-Za-z0-9._+-]*(\/[A-Za-z._][A-Za-z0-9._+-]*)*)$/.test(x)) range(`Invalid annotation ${m[0]}`); r.zone = x; } else if (k[1] === "u-ca") { calendars++; strict ||= !!must; r.calendar ??= k[2]; } else if (must) range(`Unknown annotation ${m[0]}`);
    first = false;
  }
  if (calendars > 1 && strict) range("More than one calendar");
  return r;
}
function clock(h, m, s, f) {
  if (h === undefined) return undefined;
  const t = { hour: +h, minute: +(m ?? 0), second: Math.min(+(s ?? 0), 59), ms: 0, us: 0, ns: 0 };
  if (t.hour > 23 || t.minute > 59 || +(s ?? 0) > 60) range("Invalid time");
  if (f) { f = f.padEnd(9, "0"); t.ms = +f.slice(0, 3); t.us = +f.slice(3, 6); t.ns = +f.slice(6); }
  return t;
}
const yearText = (y) => { if (y === "-000000") range("Invalid year -000000"); return +y; };
const validDay = (y, m, d) => m >= 1 && m <= 12 && d >= 1 && d <= monthDays(y, m);
function parseDate(text) {
  const m = DATE_TEXT.exec(text);
  if (!m) return null;
  const [, y, m1, d1, m2, d2, h, mi, s, f, offset, more] = m, year = yearText(y), month = +(m1 ?? m2), day = +(d1 ?? d2);
  if (!validDay(year, month, day)) range(`Invalid date ${text}`);
  const at = text.search(/[tT ]/);
  if (h !== undefined && !evenColons(text.slice(at))) range(`Invalid time ${text}`);
  if (offset && !/^[zZ]$/.test(offset)) offsetNs(offset);
  return { year, month, day, time: clock(h, mi, s, f), utc: /^[zZ]$/.test(offset ?? ""), offset: /^[zZ]$/.test(offset ?? "") ? undefined : offset, ...notes(more) };
}
function offsetNs(text) {
  const m = /^([+-])(\d\d)(?:(:?)(\d\d)(?:(:?)(\d\d)(?:[.,](\d{1,9}))?)?)?$/.exec(text);
  if (!m || +m[2] > 23 || +(m[4] ?? 0) > 59 || +(m[6] ?? 0) > 59 || (m[6] !== undefined && m[3] !== m[5])) range(`Invalid offset ${text}`);
  return (m[1] === "-" ? -1 : 1) * ((+m[2] * 3600 + +(m[4] ?? 0) * 60 + +(m[6] ?? 0)) * 1e9 + +(m[7] ?? "").padEnd(9, "0"));
}
const two = (n) => String(n).padStart(2, "0"), yearOut = (y) => (y >= 0 && y <= 9999 ? String(y).padStart(4, "0") : (y < 0 ? "-" : "+") + String(Math.abs(y)).padStart(6, "0"));
const dateOut = (d) => `${yearOut(d.year)}-${two(d.month)}-${two(d.day)}`;
/// How many digits a program wants for the parts of a second.
function precision(o) {
  let digits = o.fractionalSecondDigits;
  if (digits === undefined) digits = "auto"; else if (typeof digits !== "number") { if (String(digits) !== "auto") range("fractionalSecondDigits is out of range"); digits = "auto"; } else { digits = Math.floor(digits); if (!(digits >= 0 && digits <= 9)) range("fractionalSecondDigits is out of range"); }
  return digits;
}
function secondsAs(unit, digits) {
  if (unit === "minute") return { digits: "minute", step: LENGTH.minute };
  const n = { second: 0, millisecond: 3, microsecond: 6, nanosecond: 9 }[unit] ?? digits;
  return n === "auto" ? { digits: n, step: 1n } : { digits: n, step: 10n ** BigInt(9 - n) };
}
const partsOut = (n, digits) => { let f = String(n).padStart(9, "0"); f = digits === "auto" ? f.replace(/0+$/, "") : f.slice(0, digits); return f ? "." + f : ""; };
const timeOut = (t, digits) => `${two(t.hour)}:${two(t.minute)}` + (digits === "minute" ? "" : `:${two(t.second)}${partsOut(t.ms * 1e6 + t.us * 1e3 + t.ns, digits)}`);
const showCalendar = (o) => choice(o, "calendarName", ["auto", "always", "never", "critical"], "auto");
const calendarOut = (c, show) => (show === "never" || (show === "auto" && c === "iso8601") ? "" : `[${show === "critical" ? "!" : ""}u-ca=${c}]`);

// ---- days and times ----

const epochDays = (d) => daysOf(d.year, d.month, d.day), isoOf = (n) => { const [year, month, day] = dateOf(n); return { year, month, day }; };
const addDays = (d, n) => isoOf(epochDays(d) + n);
const timeNs = (t) => (t.hour * 3600 + t.minute * 60 + t.second) * 1e9 + t.ms * 1e6 + t.us * 1e3 + t.ns;
const clockOf = (n) => ({ hour: div(n, 3600e9), minute: div(n, 60e9) % 60, second: div(n, 1e9) % 60, ms: div(n, 1e6) % 1000, us: div(n, 1e3) % 1000, ns: n % 1000 });
const MIDNIGHT = clockOf(0), NOON = clockOf(12 * 3600e9);
const lineNs = (d) => BigInt(epochDays(d)) * DAYN + BigInt(d.hour === undefined ? 0 : timeNs(d));
const fromLine = (n) => { const d = floorDiv(n, DAYN); return { ...isoOf(Number(d)), ...clockOf(Number(n - d * DAYN)) }; };
const LAST = 8640000000000000000000n;
const checkInstant = (n) => (n >= -LAST && n <= LAST ? n : range("The time is out of range"));
function checkDay(d) { const n = d.year < -271830 || d.year > 275770 ? NaN : epochDays(d); if (!(n >= -100000001 && n <= 100000000)) range("The date is out of range"); return d; }
function checkMoment(d) { checkDay(d); const n = lineNs(d); if (n <= -LAST - DAYN || n >= LAST + DAYN) range("The date is out of range"); return d; }
function checkMonth(d) { const n = d.year * 12 + d.month; if (!(n >= -271821 * 12 + 4 && n <= 275760 * 12 + 9)) range("The month is out of range"); return d; }
const compareDays = (a, b) => signOf(a.year - b.year || a.month - b.month || a.day - b.day);
function regulateTime(t, overflow) {
  const most = { hour: 23, minute: 59, second: 59, ms: 999, us: 999, ns: 999 }, r = {};
  for (const k in most) { const v = t[k]; if (v < 0 || v > most[k]) { if (overflow === "reject") range("Invalid time"); r[k] = Math.min(Math.max(v, 0), most[k]); } else r[k] = v; }
  return r;
}
const dateIn = (y, m, d) => (validDay(y, m, d) ? { year: y, month: m, day: d } : range("Invalid date"));

// ---- calendars, as fields ----

const SAME = { islamicc: "islamic-civil", "ethiopic-amete-alem": "ethioaa" };
function calendarName(v) { const c = String(v).toLowerCase(), k = SAME[c] ?? c; if (!own(CAL, k) || k === "gregorian") range(`Invalid calendar ${v}`); return k; }
/// A calendar given to a constructor.
const calendarArgument = (v) => (v === undefined ? "iso8601" : typeof v === "string" ? calendarName(v) : wrong("The calendar is not a string"));
/// A calendar where also a text with a date or an object that has one will do.
function calendarLike(v) {
  if (isObject(v)) { for (const c of ["PlainDate", "PlainDateTime", "PlainMonthDay", "PlainYearMonth", "ZonedDateTime"]) { const s = stateOf(v, c); if (s) return s.calendar; } }
  if (typeof v !== "string") wrong("The calendar is not a string");
  if (own(CAL, SAME[v.toLowerCase()] ?? v.toLowerCase())) return calendarName(v);
  let x = parseDate(v);
  if (!x) for (const re of [MONTH_TEXT, DAY_TEXT, TIME_TEXT]) { const m = re.exec(v); if (m) { x = notes(m[m.length - 1]); break; } }
  return x ? calendarName(x.calendar ?? "iso8601") : calendarName(v);
}
const calendarOfBag = (o) => { for (const c of ["PlainDate", "PlainDateTime", "PlainMonthDay", "PlainYearMonth", "ZonedDateTime"]) { const s = stateOf(o, c); if (s) return s.calendar; } const c = o.calendar; return c === undefined ? "iso8601" : calendarLike(c); };
const codeOf = (c, y, m) => (c === "hebrew" ? (hebrewLeap(y) ? (m === 6 ? "M05L" : "M" + two(m > 6 ? m - 1 : m)) : "M" + two(m)) : "M" + two(m));
/// The month with a code, or 0 where a year doesn't have it.
function monthOf(c, y, code) {
  const n = +code.slice(1, 3), leap = code.length > 3;
  if (c === "hebrew") { if (leap ? n !== 5 : n < 1 || n > 12) return -1; return leap ? (hebrewLeap(y) ? 6 : 0) : hebrewLeap(y) && n > 5 ? n + 1 : n; }
  return leap || n < 1 || n > CAL[c].months(y) ? -1 : n;
}
const hasEras = (c) => c !== "iso8601", split = (d, c) => CAL[c].split(epochDays(d));
/// All the fields of a day in a calendar.
function fieldsOf(c, d) {
  const n = epochDays(d), k = CAL[c], [year, month, day] = c === "iso8601" ? [d.year, d.month, d.day] : k.split(n), [era, eraYear] = eraOf(c, year, n);
  return { era, eraYear, year, month, monthCode: codeOf(c, year, month), day };
}
const DAY_GETTERS = {
  dayOfWeek: (d) => mod(epochDays(d) + 3, 7) + 1, dayOfYear: (d, c) => epochDays(d) - CAL[c].join(split(d, c)[0], 1) + 1, daysInWeek: () => 7,
  weekOfYear: (d, c) => (c === "iso8601" ? week(d)[0] : undefined), yearOfWeek: (d, c) => (c === "iso8601" ? week(d)[1] : undefined),
  daysInMonth: (d, c) => { const [y, m] = split(d, c); return CAL[c].length(y, m); }, daysInYear: (d, c) => { const [y] = split(d, c); return CAL[c].join(y + 1, 1) - CAL[c].join(y, 1); },
  monthsInYear: (d, c) => CAL[c].months(split(d, c)[0]), inLeapYear: (d, c) => { const [y] = split(d, c); return c === "hebrew" ? hebrewLeap(y) : CAL[c].join(y + 1, 1) - CAL[c].join(y, 1) > (c.startsWith("islamic") ? 354 : 365); },
};
function week(d) { const n = epochDays(d), w = mod(n + 3, 7), th = n - w + 3, [y] = dateOf(th); return [div(th - daysOf(y, 1, 1), 7) + 1, y]; }
const ERAS = { gregory: { ce: (y) => y, ad: (y) => y, bce: (y) => 1 - y, bc: (y) => 1 - y }, japanese: { ce: (y) => y, ad: (y) => y, bce: (y) => 1 - y, bc: (y) => 1 - y, ...Object.fromEntries(REIGNS.map((r) => [r[0], (y) => y + r[2] - 1])) }, buddhist: { be: (y) => y }, roc: { roc: (y) => y, minguo: (y) => y, broc: (y) => 1 - y, "before-roc": (y) => 1 - y }, indian: { shaka: (y) => y }, persian: { ap: (y) => y }, hebrew: { am: (y) => y }, coptic: { am: (y) => y }, ethiopic: { am: (y) => y, aa: (y) => y - 5500 }, ethioaa: { aa: (y) => y } };
const erasOf = (c) => ERAS[c] ?? { ah: (y) => y, bh: (y) => 1 - y };
/// The year, from an era where that is given.
function yearFrom(c, f, needed = true) {
  let { era, eraYear, year } = f;
  if (hasEras(c)) {
    if ((era === undefined) !== (eraYear === undefined)) wrong("era and eraYear go together");
    if (era !== undefined) { const e = erasOf(c); if (!own(e, era)) range(`Invalid era ${era}`); const y = e[era](eraYear); if (year !== undefined && year !== y) range("year and eraYear don't agree"); year = y; }
  }
  if (year === undefined && needed) wrong("A year is needed");
  return year;
}
function monthFrom(c, y, f, overflow) {
  let m = f.month;
  if (f.monthCode !== undefined) {
    let k = monthOf(c, y, f.monthCode);
    if (k < 0) range(`Invalid monthCode ${f.monthCode}`);
    if (k === 0) { if (overflow === "reject") range(`The year has no month ${f.monthCode}`); k = 6; }
    if (m !== undefined && m !== k) range("month and monthCode don't agree");
    m = k;
  }
  if (m === undefined) wrong("A month is needed");
  const most = CAL[c].months(y);
  if (m > most) { if (overflow === "reject") range("Invalid month"); m = most; }
  return m;
}
/// The day that fields stand for.
function dayFrom(c, f, overflow) {
  const year = yearFrom(c, f);
  if (f.month === undefined && f.monthCode === undefined) wrong("A month is needed");
  if (f.day === undefined) wrong("A day is needed");
  if (Math.abs(year) > 1e6) range("The date is out of range");
  const month = monthFrom(c, year, f, overflow);
  let d = f.day; const most = CAL[c].length(year, month);
  if (d > most) { if (overflow === "reject") range("Invalid day"); d = most; }
  return checkDay(isoOf(CAL[c].join(year, month) + d - 1));
}
function monthStart(c, f, overflow) { return checkMonth(c === "iso8601" ? (() => { const y = yearFrom(c, f), m = monthFrom(c, y, f, overflow); return { year: y, month: m, day: 1 }; })() : (() => { const y = yearFrom(c, f); if (Math.abs(y) > 1e6) range("The month is out of range"); const m = monthFrom(c, y, f, overflow); return isoOf(CAL[c].join(y, m)); })()); }
/// The day of a month, in a year before 1973 that has it.
function dayOfMonth(c, f, overflow) {
  if (f.day === undefined) wrong("A day is needed");
  if (c === "iso8601") { if (f.monthCode === undefined && f.month === undefined) wrong("A month is needed"); const m = monthFrom(c, 1972, f, overflow), y = f.year ?? 1972; let d = f.day; const most = monthDays(y, m); if (d > most) { if (overflow === "reject") range("Invalid day"); d = most; } return { year: 1972, month: m, day: d }; }
  let { monthCode, day } = f;
  const y = yearFrom(c, f, false);
  if (y !== undefined) { if (Math.abs(y) > 1e6) range("The date is out of range"); const m = monthFrom(c, y, f, overflow), most = CAL[c].length(y, m); if (day > most) { if (overflow === "reject") range("Invalid day"); day = most; } monthCode = codeOf(c, y, m); checkDay(isoOf(CAL[c].join(y, m))); } else if (monthCode === undefined) wrong("A monthCode is needed");
  const top = CAL[c].split(daysOf(1972, 12, 31))[0];
  if (monthOf(c, top, monthCode) < 0) range(`Invalid monthCode ${monthCode}`);
  let best = 0;
  for (let i = 0; i < 400; i++) { const m = monthOf(c, top - i, monthCode); if (m > 0) { const most = CAL[c].length(top - i, m); if (day <= most) { const n = CAL[c].join(top - i, m) + day - 1; if (n <= daysOf(1972, 12, 31)) return isoOf(n); } best = Math.max(best, most); } }
  if (overflow === "reject" || !best) range("Invalid day");
  return dayOfMonth(c, { monthCode, day: best }, "constrain");
}
const READ = { year: whole, month: positive, day: positive, eraYear: whole, era: (v) => { if (typeof v !== "string" && !isObject(v)) wrong("era is not a string"); return String(v); }, monthCode: (v) => { v = isObject(v) ? v.toString() : v; if (typeof v !== "string") wrong("monthCode is not a string"); if (!/^M(0[1-9]|[1-9]\d|00(?=L))L?$/.test(v)) range(`Invalid monthCode ${v}`); return v; }, hour: whole, minute: whole, second: whole, millisecond: whole, microsecond: whole, nanosecond: whole, offset: (v) => { v = isObject(v) ? v.toString() : v; if (typeof v !== "string") wrong("offset is not a string"); offsetNs(v); return v; }, timeZone: (v) => zoneLike(v) };
/// Takes fields from an object, in the order of their names.
function take(o, names, needed) {
  const r = {}; let any = false;
  for (const k of [...names].sort()) { const v = o[k]; if (v !== undefined) { r[k] = READ[k](v); any = true; } else if (Array.isArray(needed) && needed.includes(k)) wrong(`${k} is needed`); }
  if (needed === "some" && !any) wrong("The object has none of the fields");
  return r;
}
const DATE = ["day", "month", "monthCode", "year"], CLOCK = ["hour", "minute", "second", "millisecond", "microsecond", "nanosecond"];
const withEras = (c, names) => (hasEras(c) && names.includes("year") ? [...names, "era", "eraYear"] : names);
const SHORT = { millisecond: "ms", microsecond: "us", nanosecond: "ns" };
const timeFields = (f, base = MIDNIGHT) => { const r = {}; for (const k of CLOCK) { const s = SHORT[k] ?? k; r[s] = f[k] ?? base[s]; } return r; };
/// Fields with some of them replaced: those that say the same go too.
function merged(c, old, f) {
  const r = { ...old };
  if (f.month !== undefined || f.monthCode !== undefined) { delete r.month; delete r.monthCode; }
  if (f.year !== undefined || f.era !== undefined || f.eraYear !== undefined) { delete r.year; delete r.era; delete r.eraYear; }
  if (c === "japanese" && (f.day !== undefined || f.month !== undefined || f.monthCode !== undefined)) { delete r.era; delete r.eraYear; }
  return Object.assign(r, f);
}
/// What can be changed with `with`: a plain object.
function changes(o) {
  if (!isObject(o)) wrong("An object with fields is needed");
  for (const c of ["PlainDate", "PlainDateTime", "PlainMonthDay", "PlainTime", "PlainYearMonth", "ZonedDateTime"]) if (stateOf(o, c)) wrong("A plain object with fields is needed");
  if (o.calendar !== undefined || o.timeZone !== undefined) wrong("The calendar and time zone can't be changed here");
  return o;
}

// ---- adding and taking away ----

function addToDate(c, d, u, overflow) {
  let n;
  if (c === "iso8601" || !(u.years || u.months)) {
    let { year, month, day } = d;
    if (u.years || u.months) {
      const m = month - 1 + u.months; year += u.years + div(m, 12); month = mod(m, 12) + 1;
      if (Math.abs(year) > 1e6) range("The date is out of range");
      const most = monthDays(year, month); if (day > most) { if (overflow === "reject") range("Invalid day"); day = most; }
    }
    n = daysOf(year, month, day);
  } else {
    let [y, m, day] = split(d, c); const k = CAL[c];
    if (u.years) { const code = codeOf(c, y, m); y += u.years; if (Math.abs(y) > 1e6) range("The date is out of range"); m = monthOf(c, y, code); if (m === 0) { if (overflow === "reject") range(`The year has no month ${code}`); m = 6; } }
    [y, m] = stepMonths(c, y, m, u.months);
    if (Math.abs(y) > 1e6) range("The date is out of range");
    const most = k.length(y, m); if (day > most) { if (overflow === "reject") range("Invalid day"); day = most; }
    n = k.join(y, m) + day - 1;
  }
  n += u.weeks * 7 + u.days;
  if (!(Math.abs(n) < 2e8)) range("The date is out of range");
  return checkDay(isoOf(n));
}
const monthsBefore = (c, y) => (c === "hebrew" ? div(235 * y - 234, 19) : y * CAL[c].months(y));
function stepMonths(c, y, m, by) {
  if (!by) return [y, m];
  const n = monthsBefore(c, y) + m - 1 + by;
  if (c !== "hebrew") { const k = CAL[c].months(y); return [div(n, k), mod(n, k) + 1]; }
  let z = div(n * 19 + 234, 235); while (monthsBefore(c, z + 1) <= n) z++; while (monthsBefore(c, z) > n) z--;
  return [z, n - monthsBefore(c, z) + 1];
}
const NONE = { years: 0, months: 0, weeks: 0, days: 0 };
/// From one day to another, in years, months, weeks and days.
function between(c, a, b, largest) {
  const sign = compareDays(b, a);
  if (!sign) return { ...NONE };
  if (largest === "day" || largest === "week") { const n = epochDays(b) - epochDays(a), w = largest === "week" ? Math.trunc(n / 7) : 0; return { years: 0, months: 0, weeks: w + 0, days: n - w * 7 + 0 }; }
  const k = CAL[c], [y1, m1, d1] = split(a, c), [y2, m2, d2] = split(b, c), code = codeOf(c, y1, m1);
  const past = (y, m) => sign * (y - y2 || m - m2 || d1 - d2) > 0;
  let years = 0, y = y1, m = m1;
  if (largest === "year") {
    const at = (n) => { const x = monthOf(c, y1 + n, code); return x === 0 ? 6 : x; };
    years = y2 - y1;
    while (years * sign > 0 && past(y1 + years, at(years))) years -= sign;
    y = y1 + years; m = at(years);
  }
  let months = monthsBefore(c, y2) + m2 - monthsBefore(c, y) - m;
  while (months * sign > 0 && past(...stepMonths(c, y, m, months))) months -= sign;
  if (months * sign < 0) months = 0;
  [y, m] = stepMonths(c, y, m, months);
  const n = k.join(y, m) + Math.min(d1, k.length(y, m)) - 1;
  return { years: years + 0, months: months + 0, weeks: 0, days: epochDays(b) - n + 0 };
}

// ---- time zones ----

/// The offset of a zone, in nanoseconds, at a time on the line.
const offsetAt = (z, n) => (z.min !== undefined ? z.min * 60e9 : z.utc ? 0 : nat.ahead(z.i, Number(floorDiv(n, 1000000000n))) * 1e9);
function zoneNamed(text) { const z = /^[+-]/.test(text) && !/^[+-]\d\d(:?\d\d)?$/.test(text) ? null : zoneOf(text); if (!z) range(`Invalid time zone ${text}`); return z; }
const ZONED = new Map();
const zoneById = (id) => { let z = ZONED.get(id); if (!z) ZONED.set(id, (z = zoneOf(id))); return z; };
function zoneLike(v) {
  const s = stateOf(v, "ZonedDateTime");
  if (s) return s.zone;
  if (typeof v !== "string") wrong("The time zone is not a string");
  if (/^[A-Za-z._+-][A-Za-z0-9._+:/-]*$/.test(v) && !/^[+-]\d{4,}-/.test(v)) { if (/^[+-]\d\d:?\d\d:?\d\d/.test(v)) range(`Invalid time zone ${v}`); const z = zoneOf(v); if (z) return z.id; }
  const x = parseDate(v) ?? (() => { const m = TIME_TEXT.exec(v); return m && { ...notes(m[7]), utc: /^[zZ]$/.test(m[6] ?? ""), offset: m[6] }; })();
  if (!x) range(`Invalid time zone ${v}`);
  if (x.zone !== undefined) return zoneNamed(x.zone).id;
  if (x.utc) return "UTC";
  if (x.offset === undefined) range(`${v} has no time zone`);
  return zoneNamed(x.offset).id;
}
const sameZone = (a, b) => { if (a === b) return true; const x = zoneById(a), y = zoneById(b); return x.min !== undefined || y.min !== undefined ? x.min === y.min : x.of === y.of; };
/// The times that a clock in a zone shows `d`: none, one or two.
function possible(z, d) {
  const n = lineNs(d);
  if (z.min !== undefined || z.utc) return [n - BigInt(offsetAt(z, n))];
  const r = [];
  for (const o of new Set([offsetAt(z, n - DAYN), offsetAt(z, n + DAYN)])) { const t = n - BigInt(o); if (offsetAt(z, t) === o) r.push(t); }
  return r.sort((a, b) => (a < b ? -1 : 1));
}
function instantOf(z, d, how) {
  const l = possible(z, d);
  if (l.length === 1) return checkInstant(l[0]);
  if (l.length) { if (how === "reject") range("The clock shows this time twice"); return checkInstant(how === "later" ? l[1] : l[0]); }
  if (how === "reject") range("The clock never shows this time");
  const n = lineNs(d);
  return checkInstant(n - BigInt(offsetAt(z, how === "earlier" ? n + DAYN : n - DAYN)));
}
/// The first moment of a day.
function startOf(z, d) {
  const l = possible(z, { ...d, ...MIDNIGHT });
  if (l.length) return checkInstant(l[0]);
  const n = lineNs({ ...d, ...MIDNIGHT }), t = nat.change(z.i, Number(floorDiv(n - BigInt(offsetAt(z, n + DAYN)), 1000000000n)), 1);
  return checkInstant(BigInt(t) * 1000000000n);
}
const localOf = (z, n) => fromLine(n + BigInt(offsetAt(z, n)));
const zonedLocal = (s) => localOf(zoneById(s.zone), s.ns);
function offsetOut(o, full = true) { const a = Math.abs(o), s = div(a, 1e9), f = a % 1e9; if (!full) { const m = Math.round(a / 60e9); return (o < 0 && m ? "-" : "+") + two(div(m, 60)) + ":" + two(m % 60); } return (o < 0 ? "-" : "+") + two(div(s, 3600)) + ":" + two(div(s, 60) % 60) + (s % 60 || f ? ":" + two(s % 60) + partsOut(f, "auto") : ""); }

// ---- durations ----

const checkDuration = (d) => {
  let sign = 0;
  for (const k of PLURAL) { const v = d[k]; if (!Number.isFinite(v)) range("The duration is out of range"); if (v) { const s = v < 0 ? -1 : 1; if (sign && s !== sign) range("A duration can't be both forwards and back"); sign = s; } }
  if (Math.abs(d.years) >= 4294967296 || Math.abs(d.months) >= 4294967296 || Math.abs(d.weeks) >= 4294967296 || abs(spanOf(d) + BigInt(d.days) * DAYN) >= 9007199254740992000000000n) range("The duration is out of range");
  return d;
};
/// The part of a duration that is shorter than a day.
const spanOf = (d) => BigInt(d.hours) * LENGTH.hour + BigInt(d.minutes) * LENGTH.minute + BigInt(d.seconds) * LENGTH.second + BigInt(d.milliseconds) * LENGTH.millisecond + BigInt(d.microseconds) * LENGTH.microsecond + BigInt(d.nanoseconds);
const durationSign = (d) => { for (const k of PLURAL) if (d[k]) return d[k] < 0 ? -1 : 1; return 0; };
const largestIn = (d) => UNITS.find((u, i) => d[PLURAL[i]]) ?? "nanosecond";
const checkSpan = (n) => (abs(n) >= 9007199254740992000000000n ? range("The duration is out of range") : n);
/// A duration from its parts in days and longer, and the rest.
function durationFrom(date, n, largest) {
  const r = { years: 0, months: 0, weeks: 0, days: 0, hours: 0, minutes: 0, seconds: 0, milliseconds: 0, microseconds: 0, nanoseconds: 0, ...date }, neg = n < 0n;
  checkSpan(n);
  let x = abs(n), from = Math.max(PLACE[largest], 3);
  for (let i = from; i < 10; i++) { const l = LENGTH[UNITS[i]], q = x / l; x -= q * l; const v = Number(q) * (neg ? -1 : 1) + 0; if (i === 3) r.days += v; else r[PLURAL[i]] = v; }
  for (const k of PLURAL) r[k] += 0;
  return checkDuration(r);
}
const negated = (d) => { const r = {}; for (const k of PLURAL) r[k] = -d[k] + 0; return r; };
const DURATION_TEXT = /^([+-])?[pP](?:(\d+)[yY])?(?:(\d+)[mM])?(?:(\d+)[wW])?(?:(\d+)[dD])?(?:[tT](?:(\d+)(?:[.,](\d{1,9}))?[hH])?(?:(\d+)(?:[.,](\d{1,9}))?[mM])?(?:(\d+)(?:[.,](\d{1,9}))?[sS])?)?$/;
function durationText(text) {
  const m = DURATION_TEXT.exec(text);
  if (!m || !m.slice(2).some((x) => x !== undefined) || /[tT]$/.test(text)) range(`Invalid duration ${text}`);
  const [, sign, y, mo, w, d, h, hf, mi, mf, s, sf] = m;
  if ((hf && (mi || s)) || (mf && s)) range(`Invalid duration ${text}`);
  const part = (f, unit) => (f ? BigInt(f.padEnd(9, "0")) * (LENGTH[unit] / 1000000000n) : 0n), n = part(hf, "hour") + part(mf, "minute") + part(sf, "second");
  const r = { years: +(y ?? 0), months: +(mo ?? 0), weeks: +(w ?? 0), days: +(d ?? 0), hours: +(h ?? 0), minutes: +(mi ?? 0), seconds: +(s ?? 0), milliseconds: 0, microseconds: 0, nanoseconds: 0 };
  let x = n;
  for (const u of ["minute", "second", "millisecond", "microsecond", "nanosecond"]) { const q = x / LENGTH[u]; x -= q * LENGTH[u]; r[u + "s"] += Number(q); }
  return checkDuration(sign === "-" ? negated(r) : r);
}
function durationLike(v) {
  const s = stateOf(v, "Duration");
  if (s) return s;
  if (typeof v === "string") return durationText(v);
  if (!isObject(v)) wrong("A duration is needed");
  const r = {}; let any = false;
  for (const k of [...PLURAL].sort()) { const x = v[k]; if (x !== undefined) { r[k] = exact(x); any = true; } }
  if (!any) wrong("The object has no field of a duration");
  for (const k of PLURAL) r[k] ??= 0;
  return checkDuration(r);
}
function durationOut(d, digits) {
  const sign = durationSign(d), a = (k) => BigInt(Math.abs(d[k]));
  let date = "", time = "";
  for (const [k, c] of [["years", "Y"], ["months", "M"], ["weeks", "W"], ["days", "D"]]) if (d[k]) date += a(k) + c;
  if (d.hours) time += a("hours") + "H";
  if (d.minutes) time += a("minutes") + "M";
  const n = a("seconds") * LENGTH.second + a("milliseconds") * LENGTH.millisecond + a("microseconds") * 1000n + a("nanoseconds");
  if (n || digits !== "auto" || (!date && !time)) time += n / LENGTH.second + partsOut(Number(n % LENGTH.second), digits) + "S";
  return (sign < 0 ? "-" : "") + "P" + date + (time ? "T" + time : "");
}

// ---- rounding of durations that begin somewhere ----

// Such a duration has whole days and longer (`date`) and the rest (`n`).
// `at` is where it begins, `z` the zone if it has one, `to` where it ends.
const lineOf = (z, d) => (z ? instantOf(z, d, "compatible") : lineNs(d));
function rounding(u, to, at, z, c, largest, step, unit, mode) {
  const sign = signOf(u.date.years || u.date.months || u.date.weeks || u.date.days || u.n) < 0 ? -1 : 1;
  let r = u, end, grew = false, total;
  const point = (date) => lineOf(z, { ...addToDate(c, at, date, "constrain"), ...clockPart(at) });
  if (isLong(unit) || (z && unit === "day")) {
    const { years, months, weeks, days } = u.date, cutTo = (v) => Math.trunc(v / step) * step;
    let a, one, two_;
    if (unit === "year") { a = cutTo(years); one = { ...NONE, years: a }; two_ = { ...NONE, years: a + step * sign }; } else if (unit === "month") { a = cutTo(months); one = { ...NONE, years, months: a }; two_ = { ...one, months: a + step * sign }; } else if (unit === "week") {
      const from = addToDate(c, at, { ...NONE, years, months }, "constrain"), more = between(c, from, addDays(from, days), "week"); a = cutTo(weeks + more.weeks); one = { ...NONE, years, months, weeks: a }; two_ = { ...one, weeks: a + step * sign };
    } else { a = cutTo(days); one = { years, months, weeks, days: a }; two_ = { ...one, days: a + step * sign }; }
    const from = a === 0 && !one.years && !one.months && !one.weeks && !one.days ? lineOf(z, at) : point(one), till = point(two_), len = abs(till - from), done = abs(to - from);
    if (len === 0n) range("The duration can't be rounded");
    total = [a, done, len, step * sign];
    const up = done >= len || away(mode, sign < 0, done * 2n, len, Math.abs(a / step) % 2 === 0);
    r = { date: up ? two_ : one, n: 0n }; end = up ? till : from; grew = up;
  } else if (z) {
    const first = { ...addToDate(c, at, u.date, "constrain"), ...clockPart(at) }, from = instantOf(z, first, "compatible"), till = instantOf(z, { ...addDays(first, sign), ...clockPart(at) }, "compatible"), len = till - from, s = LENGTH[unit] * BigInt(step);
    let n = rounded(u.n, s, mode); const beyond = n - len;
    if (signOf(beyond) !== -sign) { grew = true; n = rounded(beyond, s, mode); end = till + n; r = { date: { ...u.date, days: u.date.days + sign }, n }; } else { end = from + n; r = { date: u.date, n }; }
  } else {
    const all = u.n + BigInt(u.date.days) * DAYN, n = rounded(all, LENGTH[unit] * BigInt(step), mode), before = all / DAYN, after = n / DAYN;
    total = [0, abs(all), LENGTH[unit], sign];
    grew = signOf(after - before) === signOf(all) && all !== 0n; end = to + n - all;
    r = isTime(largest) ? { date: { ...u.date, days: 0 }, n } : { date: { ...u.date, days: Number(after) + 0 }, n: n - after * DAYN };
  }
  if (grew && unit !== "week") {
    // It may now be a whole one of a longer unit.
    for (let i = PLACE[larger(unit, "day")] - 1; i >= PLACE[largest]; i--) {
      const k = UNITS[i];
      if (k === "week" && largest !== "week") continue;
      const { years, months, weeks } = r.date, date = k === "year" ? { ...NONE, years: years + sign } : k === "month" ? { ...NONE, years, months: months + sign } : { ...NONE, years, months, weeks: weeks + sign };
      if (signOf(end - point(date)) === -sign) break;
      r = { date, n: 0n };
    }
  }
  return { ...r, total };
}
const clockPart = (d) => ({ hour: d.hour ?? 0, minute: d.minute ?? 0, second: d.second ?? 0, ms: d.ms ?? 0, us: d.us ?? 0, ns: d.ns ?? 0 });
/// A number of units, with what is left as a fraction.
function ratio([a, n, d, step]) {
  // The nearest number to a + n / d · step.
  const s = step < 0 ? -1 : 1, m = BigInt(Math.abs(step)), top = BigInt(Math.abs(a)) * d + n * m;
  return s * quotient(top, d) + 0;
}
function quotient(n, d) {
  if (n === 0n) return 0;
  const q = n / d;
  if (q * d === n) return Number(q);
  // With enough bits for any number, and one that says that there is more.
  const bits = (x) => x.toString(16).length * 4, shift = Math.max(0, 72 + bits(d) - bits(n)), top = n << BigInt(shift), x = top / d;
  return Number(x * d === top ? x : x | 1n) / 2 ** shift;
}
function plainBetween(c, a, b, largest) {
  let n = BigInt(timeNs(clockPart(b)) - timeNs(clockPart(a))), to = b;
  const s = signOf(n);
  if (s && s === compareDays(a, b)) { to = addDays(b, s); n -= BigInt(s) * DAYN; }
  const date = between(c, a, to, larger(largest, "day"));
  if (isTime(largest)) { n += BigInt(date.days) * DAYN; date.days = 0; }
  return { date, n };
}
function zonedBetween(z, c, a, b, largest) {
  if (a === b) return { date: { ...NONE }, n: 0n };
  const s = a < b ? 1 : -1, x = localOf(z, a), y = localOf(z, b);
  if (compareDays(x, y) === 0) return { date: { ...NONE }, n: b - a };
  let back = signOf(timeNs(y) - timeNs(x)) === -s ? 1 : 0, to, n;
  for (; ; back++) { to = addDays(y, -back * s); n = b - instantOf(z, { ...to, ...clockPart(x) }, "compatible"); if (signOf(n) !== -s) break; if (back > 2) range("The time zone is not consistent"); }
  return { date: between(c, x, to, larger(largest, "day")), n };
}
function settings(o, kind, back, less, smallestLargest, bad = []) {
  o = optionsOf(o);
  let largest = unitOf(o, "largestUnit", kind, "auto", ["auto"]);
  const step = incrementOf(o); let mode = modeOf(o, "trunc");
  const unit = unitOf(o, "smallestUnit", kind, less);
  if (bad.includes(largest) || bad.includes(unit)) range("This unit can't be used here");
  if (back) mode = { ceil: "floor", floor: "ceil", halfCeil: "halfFloor", halfFloor: "halfCeil" }[mode] ?? mode;
  const usual = larger(smallestLargest, unit);
  if (largest === "auto") largest = usual;
  if (larger(largest, unit) !== largest) range("largestUnit is smaller than smallestUnit");
  if (MOST[unit]) checkIncrement(step, MOST[unit], false);
  return { largest, step, mode, unit };
}
const result = (d, back) => make("Duration", back ? negated(d) : d);
const sameCalendar = (a, b) => { if (a.calendar !== b.calendar) range("The calendars are different"); };

// ---- what texts and objects stand for ----

function dateLike(v, o) {
  if (isObject(v)) {
    let s = stateOf(v, "PlainDate");
    if (s) { overflowOf(optionsOf(o)); return s; }
    if ((s = stateOf(v, "ZonedDateTime"))) { overflowOf(optionsOf(o)); const { year, month, day } = zonedLocal(s); return { year, month, day, calendar: s.calendar }; }
    if ((s = stateOf(v, "PlainDateTime"))) { overflowOf(optionsOf(o)); return { year: s.year, month: s.month, day: s.day, calendar: s.calendar }; }
    const c = calendarOfBag(v), f = take(v, withEras(c, DATE), ["day", ...(hasEras(c) ? [] : ["year"])]);
    return { ...dayFrom(c, f, overflowOf(optionsOf(o))), calendar: c };
  }
  if (typeof v !== "string") wrong("A date is needed");
  const x = parseDate(v);
  if (!x || x.utc) range(`Invalid date ${v}`);
  const calendar = calendarName(x.calendar ?? "iso8601");
  overflowOf(optionsOf(o));
  return { ...checkDay({ year: x.year, month: x.month, day: x.day }), calendar };
}
function timeLike(v, o) {
  if (isObject(v)) {
    let s = stateOf(v, "PlainTime");
    if (s) { overflowOf(optionsOf(o)); return s; }
    if ((s = stateOf(v, "PlainDateTime"))) { overflowOf(optionsOf(o)); return clockPart(s); }
    if ((s = stateOf(v, "ZonedDateTime"))) { overflowOf(optionsOf(o)); return clockPart(zonedLocal(s)); }
    const f = take(v, CLOCK, "some");
    return regulateTime(timeFields(f), overflowOf(optionsOf(o)));
  }
  if (typeof v !== "string") wrong("A time is needed");
  const t = timeText(v);
  overflowOf(optionsOf(o));
  return t;
}
function timeText(v) {
  const x = parseDate(v);
  if (x) { if (x.utc || !x.time) range(`Invalid time ${v}`); return x.time; }
  const m = TIME_TEXT.exec(v);
  if (!m || !evenColons(v)) range(`Invalid time ${v}`);
  const [, t, h, mi, s, f, offset, more] = m, r = clock(h, mi, s, f);
  if (/^[zZ]$/.test(offset ?? "")) range(`Invalid time ${v}`);
  if (offset) offsetNs(offset);
  notes(more);
  if (!t) {
    // It could also be a month or a day.
    const bare = v.replace(/\[.*$/, ""), a = /^(\d\d)-?(\d\d)$/.exec(bare), b = /^(\d{4})-?(\d\d)$/.exec(bare);
    if ((a && validDay(1972, +a[1], +a[2])) || (b && +b[2] >= 1 && +b[2] <= 12)) range(`${v} may be a date too`);
  }
  return r;
}
function momentLike(v, o) {
  if (isObject(v)) {
    let s = stateOf(v, "PlainDateTime");
    if (s) { overflowOf(optionsOf(o)); return s; }
    if ((s = stateOf(v, "ZonedDateTime"))) { overflowOf(optionsOf(o)); return { ...zonedLocal(s), calendar: s.calendar }; }
    if ((s = stateOf(v, "PlainDate"))) { overflowOf(optionsOf(o)); return checkMoment({ ...s, ...MIDNIGHT }); }
    const c = calendarOfBag(v), f = take(v, [...withEras(c, DATE), ...CLOCK], ["day", ...(hasEras(c) ? [] : ["year"])]), how = overflowOf(optionsOf(o));
    return checkMoment({ ...dayFrom(c, f, how), ...regulateTime(timeFields(f), how), calendar: c });
  }
  if (typeof v !== "string") wrong("A date and time are needed");
  const x = parseDate(v);
  if (!x || x.utc) range(`Invalid date and time ${v}`);
  const calendar = calendarName(x.calendar ?? "iso8601");
  overflowOf(optionsOf(o));
  return checkMoment({ year: x.year, month: x.month, day: x.day, ...(x.time ?? MIDNIGHT), calendar });
}
function monthLike(v, o) {
  if (isObject(v)) {
    const s = stateOf(v, "PlainYearMonth");
    if (s) { overflowOf(optionsOf(o)); return s; }
    const c = calendarOfBag(v), f = take(v, withEras(c, ["month", "monthCode", "year"]), hasEras(c) ? [] : ["year"]);
    return { ...monthStart(c, f, overflowOf(optionsOf(o))), calendar: c };
  }
  if (typeof v !== "string") wrong("A year and month are needed");
  const m = MONTH_TEXT.exec(v); let x;
  if (m && +m[2] >= 1 && +m[2] <= 12) { x = { year: yearText(m[1]), month: +m[2], day: 1, ...notes(m[3]) }; if ((x.calendar ?? "iso8601").toLowerCase() !== "iso8601") range(`Invalid month ${v}`); } else x = parseDate(v);
  if (!x || x.utc) range(`Invalid year and month ${v}`);
  const calendar = calendarName(x.calendar ?? "iso8601");
  overflowOf(optionsOf(o));
  if (calendar === "iso8601") return { ...checkMonth({ year: x.year, month: x.month, day: 1 }), calendar };
  const [year, month] = split(checkDay(x), calendar);
  return { ...checkMonth(isoOf(CAL[calendar].join(year, month))), calendar };
}
function yearDayLike(v, o) {
  if (isObject(v)) {
    const s = stateOf(v, "PlainMonthDay");
    if (s) { overflowOf(optionsOf(o)); return s; }
    const c = calendarOfBag(v), f = take(v, withEras(c, DATE), ["day"]);
    return { ...dayOfMonth(c, f, overflowOf(optionsOf(o))), calendar: c };
  }
  if (typeof v !== "string") wrong("A month and day are needed");
  const m = DAY_TEXT.exec(v); let x;
  if (m && validDay(1972, +m[1], +m[2])) { x = { year: 1972, month: +m[1], day: +m[2], ...notes(m[3]) }; if ((x.calendar ?? "iso8601").toLowerCase() !== "iso8601") range(`Invalid day ${v}`); } else x = parseDate(v);
  if (!x || x.utc) range(`Invalid month and day ${v}`);
  const calendar = calendarName(x.calendar ?? "iso8601");
  overflowOf(optionsOf(o));
  if (calendar === "iso8601") return { year: 1972, month: x.month, day: x.day, calendar };
  const [y, mo, day] = split(checkDay(x), calendar);
  return { ...dayOfMonth(calendar, { monthCode: codeOf(calendar, y, mo), day }, "constrain"), calendar };
}
function instantLike(v) {
  if (isObject(v)) { const s = stateOf(v, "Instant") ?? stateOf(v, "ZonedDateTime"); if (s) return s.ns; v = v[Symbol.toPrimitive] ? v[Symbol.toPrimitive]("string") : v.toString(); }
  if (typeof v !== "string") wrong("An instant is needed");
  const x = parseDate(v);
  if (!x || !x.time || (!x.utc && x.offset === undefined)) range(`Invalid instant ${v}`);
  return checkInstant(lineNs({ year: x.year, month: x.month, day: x.day, ...x.time }) - BigInt(x.utc ? 0 : offsetNs(x.offset)));
}
/// The time that a date, a clock and an offset stand for in a zone.
function settle(z, d, t, offset, behaviour, how, minutes) {
  if (!t) return startOf(z, d);
  const m = { ...d, ...t };
  if (behaviour === "wall" || how.offset === "ignore") return instantOf(z, m, how.disambiguation);
  if (behaviour === "exact" || how.offset === "use") return checkInstant(lineNs(m) - BigInt(offset));
  checkMoment(m);
  for (const n of possible(z, m)) { const o = Number(lineNs(m) - n); if (o === offset || (minutes && Math.round(o / 60e9) * 60e9 === offset)) return checkInstant(n); }
  if (how.offset === "reject") range("The offset doesn't fit the time zone");
  return instantOf(z, m, how.disambiguation);
}
const howOf = (o, usual) => { o = optionsOf(o); const disambiguation = disambiguationOf(o), offset = offsetOption(o, usual), overflow = overflowOf(o); return { disambiguation, offset, overflow }; };
function zonedLike(v, o) {
  if (isObject(v)) {
    const s = stateOf(v, "ZonedDateTime");
    if (s) { howOf(o, "reject"); return s; }
    const c = calendarOfBag(v), f = take(v, [...withEras(c, DATE), ...CLOCK, "offset", "timeZone"], ["day", "timeZone", ...(hasEras(c) ? [] : ["year"])]), how = howOf(o, "reject");
    const d = dayFrom(c, f, how.overflow), t = regulateTime(timeFields(f), how.overflow);
    return { ns: settle(zoneById(f.timeZone), d, t, f.offset === undefined ? 0 : offsetNs(f.offset), f.offset === undefined ? "wall" : "option", how, false), zone: f.timeZone, calendar: c };
  }
  if (typeof v !== "string") wrong("A date and time with a zone are needed");
  const x = parseDate(v);
  if (!x || x.zone === undefined) range(`Invalid date and time with a zone ${v}`);
  const z = zoneNamed(x.zone), calendar = calendarName(x.calendar ?? "iso8601"), how = howOf(o, "reject");
  const seconds = x.offset !== undefined && x.offset.replace(/\D/g, "").length > 4;
  return { ns: settle(z, { year: x.year, month: x.month, day: x.day }, x.time, x.offset === undefined ? 0 : offsetNs(x.offset), x.utc ? "exact" : x.offset === undefined ? "wall" : "option", how, !seconds), zone: z.id, calendar };
}

// ---- Temporal.Instant ----

const big = (v) => { if (typeof v === "number") wrong("A BigInt is needed"); return BigInt(v); };
function roundTo(o, name) {
  if (o === undefined) wrong("How to round is needed");
  if (typeof o === "string") { const s = o; o = Object.create(null); o[name] = s; } else o = optionsOf(o);
  return o;
}
Object.assign(T, {
  "Instant": (n) => ({ ns: checkInstant(big(n)) }),
  "Instant.from": (v) => make("Instant", { ns: instantLike(v) }),
  "Instant.fromEpochMilliseconds": (n) => { n = +n; if (!Number.isInteger(n)) range("A whole number is needed"); return make("Instant", { ns: checkInstant(BigInt(n) * 1000000n) }); },
  "Instant.fromEpochNanoseconds": (n) => make("Instant", { ns: checkInstant(big(n)) }),
  "Instant.compare": (a, b) => { a = instantLike(a); b = instantLike(b); return a < b ? -1 : a > b ? 1 : 0; },
  "Instant.epochMilliseconds": (s) => Number(floorDiv(s.ns, 1000000n)),
  "Instant.epochNanoseconds": (s) => s.ns,
  "Instant.add": (s, d) => addInstant(s, d, 1n), "Instant.subtract": (s, d) => addInstant(s, d, -1n),
  "Instant.until": (s, v, o) => instantUntil(s, v, o, false), "Instant.since": (s, v, o) => instantUntil(s, v, o, true),
  "Instant.round"(s, o) {
    o = roundTo(o, "smallestUnit");
    const step = incrementOf(o), mode = modeOf(o, "halfExpand"), unit = unitOf(o, "smallestUnit", "time", null);
    checkIncrement(step, Number(DAYN / LENGTH[unit]), true);
    return make("Instant", { ns: checkInstant(roundedLine(s.ns, LENGTH[unit] * BigInt(step), mode)) });
  },
  "Instant.equals": (s, v) => s.ns === instantLike(v),
  "Instant.toString"(s, o) {
    o = optionsOf(o);
    const digits = precision(o), mode = modeOf(o, "trunc"), unit = unitOf(o, "smallestUnit", "time", undefined), z = o.timeZone;
    if (unit === "hour") range("smallestUnit is out of range");
    const p = secondsAs(unit, digits), zone = z === undefined ? undefined : zoneById(zoneLike(z)), n = checkInstant(roundedLine(s.ns, p.step, mode));
    return instantText(n, zone, p.digits);
  },
  "Instant.toLocaleString": (s, l, o) => nat.intl("temporal", make("Instant", s), l, o, "any", "all"),
  "Instant.toJSON": (s) => instantText(s.ns, undefined, "auto"),
  "Instant.valueOf": () => wrong("Use compare() to compare instants"),
  "Instant.toZonedDateTimeISO": (s, z) => make("ZonedDateTime", { ns: s.ns, zone: zoneLike(z), calendar: "iso8601" }),
});
const instantText = (n, zone, digits) => { const d = zone ? localOf(zone, n) : fromLine(n); return dateOut(d) + "T" + timeOut(d, digits) + (zone ? offsetOut(offsetAt(zone, n), false) : "Z"); };
function addInstant(s, v, sign) { const d = durationLike(v); if (d.years || d.months || d.weeks || d.days) range("Days and longer units can't be added to an instant"); return make("Instant", { ns: checkInstant(s.ns + sign * spanOf(d)) }); }
function spanBetween(a, b, x) { return durationFrom({}, rounded(b - a, LENGTH[x.unit] * BigInt(x.step), x.mode), x.largest); }
function instantUntil(s, v, o, back) { const n = instantLike(v), x = settings(o, "time", back, "nanosecond", "second"); return result(spanBetween(s.ns, n, x), back); }

// ---- Temporal.PlainDate ----

const getters = (c, names, day) => { for (const k of names) T[`${c}.${k}`] = (s) => { const d = day(s); return own(DAY_GETTERS, k) ? DAY_GETTERS[k](d, s.calendar) : fieldsOf(s.calendar, d)[k]; }; T[`${c}.calendarId`] = (s) => s.calendar; };
const FIELD_NAMES = ["era", "eraYear", "year", "month", "monthCode", "day"];
getters("PlainDate", [...FIELD_NAMES, ...Object.keys(DAY_GETTERS)], (s) => s);
getters("PlainDateTime", [...FIELD_NAMES, ...Object.keys(DAY_GETTERS)], (s) => s);
getters("ZonedDateTime", [...FIELD_NAMES, ...Object.keys(DAY_GETTERS)], zonedLocal);
getters("PlainYearMonth", ["era", "eraYear", "year", "month", "monthCode", "daysInYear", "daysInMonth", "monthsInYear", "inLeapYear"], (s) => s);
getters("PlainMonthDay", ["monthCode", "day"], (s) => s);
for (const [c, clockIn] of [["PlainTime", (s) => s], ["PlainDateTime", (s) => s], ["ZonedDateTime", zonedLocal]]) for (const k of CLOCK) T[`${c}.${k}`] = (s) => clockIn(s)[SHORT[k] ?? k];
const cal = (o) => ({ year: o.year, month: o.month, day: o.day });
const compareWith = (like, order) => (a, b) => { a = like(a); b = like(b); return order(a, b); };
const compareMoments = (a, b) => compareDays(a, b) || signOf(timeNs(a) - timeNs(b));
function dateUntil(s, v, o, back) {
  const t = dateLike(v); sameCalendar(s, t);
  const x = settings(o, "date", back, "day", "day");
  if (compareDays(s, t) === 0) return result(durationFrom({}, 0n, "day"), false);
  let u = { date: between(s.calendar, s, t, x.largest), n: 0n };
  if (x.unit !== "day" || x.step !== 1) u = rounding(u, lineNs(cal(t)), { ...cal(s), ...MIDNIGHT }, null, s.calendar, x.largest, x.step, x.unit, x.mode);
  return result(durationFrom(u.date, u.n, "day"), back);
}
function addDate(s, v, o, sign) { let d = durationLike(v); if (sign < 0) d = negated(d); const how = overflowOf(optionsOf(o)); return make("PlainDate", { ...addToDate(s.calendar, s, { ...d, days: d.days + Number(spanOf(d) / DAYN) }, how), calendar: s.calendar }); }
Object.assign(T, {
  "PlainDate"(y, m, d, c) { y = whole(y); m = whole(m); d = whole(d); c = calendarArgument(c); return { ...checkDay(dateIn(y, m, d)), calendar: c }; },
  "PlainDate.from": (v, o) => make("PlainDate", dateLike(v, o)),
  "PlainDate.compare": compareWith(dateLike, compareDays),
  "PlainDate.toPlainYearMonth": (s) => make("PlainYearMonth", { ...monthStart(s.calendar, monthFields(s), "constrain"), calendar: s.calendar }),
  "PlainDate.toPlainMonthDay": (s) => { const { monthCode, day } = fieldsOf(s.calendar, s); return make("PlainMonthDay", { ...dayOfMonth(s.calendar, { monthCode, day }, "constrain"), calendar: s.calendar }); },
  "PlainDate.add": (s, d, o) => addDate(s, d, o, 1), "PlainDate.subtract": (s, d, o) => addDate(s, d, o, -1),
  "PlainDate.with"(s, v, o) { const c = s.calendar, f = take(changes(v), withEras(c, DATE), "some"); return make("PlainDate", { ...dayFrom(c, merged(c, yearFields(s), f), overflowOf(optionsOf(o))), calendar: c }); },
  "PlainDate.withCalendar": (s, c) => make("PlainDate", { ...cal(s), calendar: calendarLike(c) }),
  "PlainDate.until": (s, v, o) => dateUntil(s, v, o, false), "PlainDate.since": (s, v, o) => dateUntil(s, v, o, true),
  "PlainDate.equals": (s, v) => { const t = dateLike(v); return compareDays(s, t) === 0 && s.calendar === t.calendar; },
  "PlainDate.toPlainDateTime": (s, t) => make("PlainDateTime", checkMoment({ ...cal(s), ...(t === undefined ? MIDNIGHT : timeLike(t)), calendar: s.calendar })),
  "PlainDate.toZonedDateTime"(s, v) {
    let zone, t;
    if (isObject(v) && !stateOf(v, "ZonedDateTime")) { const z = v.timeZone; if (z === undefined) zone = zoneLike(v); else { zone = zoneLike(z); t = v.plainTime; } } else zone = zoneLike(v);
    const z = zoneById(zone);
    return make("ZonedDateTime", { ns: t === undefined ? startOf(z, cal(s)) : instantOf(z, checkMoment({ ...cal(s), ...timeLike(t) }), "compatible"), zone, calendar: s.calendar });
  },
  "PlainDate.toString": (s, o) => dateOut(s) + calendarOut(s.calendar, showCalendar(optionsOf(o))),
  "PlainDate.toLocaleString": (s, l, o) => nat.intl("temporal", make("PlainDate", s), l, o, "date", "date"),
  "PlainDate.toJSON": (s) => dateOut(s) + calendarOut(s.calendar, "auto"),
  "PlainDate.valueOf": () => wrong("Use compare() to compare dates"),
});
const yearFields = (s) => { const { year, monthCode, day } = fieldsOf(s.calendar, s); return { year, monthCode, day }; };
const monthFields = (s) => { const { year, monthCode } = fieldsOf(s.calendar, s); return { year, monthCode }; };

// ---- Temporal.PlainTime ----

function addTime(s, v, sign) { const d = durationLike(v), n = (BigInt(timeNs(s)) + sign * spanOf(d)) % DAYN; return make("PlainTime", clockOf(Number(n < 0n ? n + DAYN : n))); }
function timeUntil(s, v, o, back) { const t = timeLike(v), x = settings(o, "time", back, "nanosecond", "hour"); return result(spanBetween(BigInt(timeNs(s)), BigInt(timeNs(t)), x), back); }
const timeShown = (o) => { o = optionsOf(o); const digits = precision(o), mode = modeOf(o, "trunc"), unit = unitOf(o, "smallestUnit", "time", undefined); if (unit === "hour") range("smallestUnit is out of range"); return { ...secondsAs(unit, digits), mode }; };
Object.assign(T, {
  "PlainTime"(h, m, s, ms, us, ns) { const t = { hour: optional(h), minute: optional(m), second: optional(s), ms: optional(ms), us: optional(us), ns: optional(ns) }; return regulateTime(t, "reject"); },
  "PlainTime.from": (v, o) => make("PlainTime", timeLike(v, o)),
  "PlainTime.compare": compareWith(timeLike, (a, b) => signOf(timeNs(a) - timeNs(b))),
  "PlainTime.add": (s, d) => addTime(s, d, 1n), "PlainTime.subtract": (s, d) => addTime(s, d, -1n),
  "PlainTime.with"(s, v, o) { const f = take(changes(v), CLOCK, "some"); return make("PlainTime", regulateTime(timeFields(f, s), overflowOf(optionsOf(o)))); },
  "PlainTime.until": (s, v, o) => timeUntil(s, v, o, false), "PlainTime.since": (s, v, o) => timeUntil(s, v, o, true),
  "PlainTime.round"(s, o) { o = roundTo(o, "smallestUnit"); const step = incrementOf(o), mode = modeOf(o, "halfExpand"), unit = unitOf(o, "smallestUnit", "time", null); checkIncrement(step, MOST[unit], false); return make("PlainTime", clockOf(Number(rounded(BigInt(timeNs(s)), LENGTH[unit] * BigInt(step), mode) % DAYN))); },
  "PlainTime.equals": (s, v) => timeNs(s) === timeNs(timeLike(v)),
  "PlainTime.toString": (s, o) => { const p = timeShown(o); return timeOut(clockOf(Number(rounded(BigInt(timeNs(s)), p.step, p.mode) % DAYN)), p.digits); },
  "PlainTime.toLocaleString": (s, l, o) => nat.intl("temporal", make("PlainTime", s), l, o, "time", "time"),
  "PlainTime.toJSON": (s) => timeOut(s, "auto"),
  "PlainTime.valueOf": () => wrong("Use compare() to compare times"),
});

// ---- Temporal.PlainDateTime ----

const roundMoment = (d, step, mode) => { const n = Number(rounded(BigInt(timeNs(d)), step, mode)); return { ...(n >= DAY ? addDays(d, 1) : cal(d)), ...clockOf(n % DAY) }; };
function addMoment(s, v, o, sign) {
  let d = durationLike(v); if (sign < 0) d = negated(d);
  const how = overflowOf(optionsOf(o)), n = BigInt(timeNs(s)) + spanOf(d), days = floorDiv(n, DAYN);
  return make("PlainDateTime", { ...checkMoment({ ...addToDate(s.calendar, s, { ...d, days: d.days + Number(days) }, how), ...clockOf(Number(n - days * DAYN)) }), calendar: s.calendar });
}
function momentUntil(s, v, o, back) {
  const t = momentLike(v); sameCalendar(s, t);
  const x = settings(o, "both", back, "nanosecond", "day");
  if (compareMoments(s, t) === 0) return result(durationFrom({}, 0n, "day"), false);
  return result(momentRounded(s, t, s.calendar, x), back);
}
function momentRounded(s, t, c, x) {
  checkMoment(s); checkMoment(t);
  let u = plainBetween(c, s, t, x.largest);
  if (x.unit !== "nanosecond" || x.step !== 1) u = rounding(u, lineNs(t), s, null, c, x.largest, x.step, x.unit, x.mode);
  return durationFrom(u.date, u.n, x.largest);
}
const dayRound = (o) => { o = roundTo(o, "smallestUnit"); const step = incrementOf(o), mode = modeOf(o, "halfExpand"), unit = unitOf(o, "smallestUnit", "time", null, ["day", "days"]).replace("days", "day"); if (unit === "day") checkIncrement(step, 1, true); else checkIncrement(step, MOST[unit], false); return { step, mode, unit }; };
Object.assign(T, {
  "PlainDateTime"(y, m, d, h, mi, s, ms, us, ns, c) { y = whole(y); m = whole(m); d = whole(d); const t = { hour: optional(h), minute: optional(mi), second: optional(s), ms: optional(ms), us: optional(us), ns: optional(ns) }; c = calendarArgument(c); return checkMoment({ ...dateIn(y, m, d), ...regulateTime(t, "reject"), calendar: c }); },
  "PlainDateTime.from": (v, o) => make("PlainDateTime", momentLike(v, o)),
  "PlainDateTime.compare": compareWith(momentLike, compareMoments),
  "PlainDateTime.with"(s, v, o) { const c = s.calendar, f = take(changes(v), [...withEras(c, DATE), ...CLOCK], "some"), how = overflowOf(optionsOf(o)); const t = timeFields(f, s); return make("PlainDateTime", checkMoment({ ...dayFrom(c, merged(c, yearFields(s), f), how), ...regulateTime(t, how), calendar: c })); },
  "PlainDateTime.withPlainTime": (s, t) => make("PlainDateTime", checkMoment({ ...s, ...(t === undefined ? MIDNIGHT : timeLike(t)) })),
  "PlainDateTime.withCalendar": (s, c) => make("PlainDateTime", { ...s, calendar: calendarLike(c) }),
  "PlainDateTime.add": (s, d, o) => addMoment(s, d, o, 1), "PlainDateTime.subtract": (s, d, o) => addMoment(s, d, o, -1),
  "PlainDateTime.until": (s, v, o) => momentUntil(s, v, o, false), "PlainDateTime.since": (s, v, o) => momentUntil(s, v, o, true),
  "PlainDateTime.round"(s, o) { const x = dayRound(o); return make("PlainDateTime", checkMoment({ ...roundMoment(s, LENGTH[x.unit] * BigInt(x.step), x.mode), calendar: s.calendar })); },
  "PlainDateTime.equals": (s, v) => { const t = momentLike(v); return compareMoments(s, t) === 0 && s.calendar === t.calendar; },
  "PlainDateTime.toString"(s, o) { o = optionsOf(o); const show = showCalendar(o), p = timeShown(o), d = checkMoment(roundMoment(s, p.step, p.mode)); return dateOut(d) + "T" + timeOut(d, p.digits) + calendarOut(s.calendar, show); },
  "PlainDateTime.toLocaleString": (s, l, o) => nat.intl("temporal", make("PlainDateTime", s), l, o, "any", "all"),
  "PlainDateTime.toJSON": (s) => dateOut(s) + "T" + timeOut(s, "auto") + calendarOut(s.calendar, "auto"),
  "PlainDateTime.valueOf": () => wrong("Use compare() to compare dates and times"),
  "PlainDateTime.toZonedDateTime"(s, z, o) { const zone = zoneLike(z), how = disambiguationOf(optionsOf(o)); return make("ZonedDateTime", { ns: instantOf(zoneById(zone), s, how), zone, calendar: s.calendar }); },
  "PlainDateTime.toPlainDate": (s) => make("PlainDate", { ...cal(s), calendar: s.calendar }),
  "PlainDateTime.toPlainTime": (s) => make("PlainTime", clockPart(s)),
});

// ---- Temporal.PlainYearMonth and PlainMonthDay ----

function addMonth(s, v, o, sign) {
  let d = durationLike(v); if (sign < 0) d = negated(d);
  const how = overflowOf(optionsOf(o));
  if (d.weeks || d.days || spanOf(d)) range("Only years and months can be added to a month");
  const c = s.calendar, first = cal(s);
  checkDay(first);
  const [y, m] = split(addToDate(c, first, d, how), c);
  return make("PlainYearMonth", { ...monthStart(c, { year: y, month: m }, how), calendar: c });
}
function monthUntil(s, v, o, back) {
  const t = monthLike(v); sameCalendar(s, t);
  const x = settings(o, "date", back, "month", "year", ["week", "day"]), c = s.calendar;
  if (compareDays(s, t) === 0) return result(durationFrom({}, 0n, "day"), false);
  const from = checkDay(firstOf(s)), to = checkDay(firstOf(t));
  let u = { date: { ...between(c, from, to, x.largest), weeks: 0, days: 0 }, n: 0n };
  if (x.unit !== "month" || x.step !== 1) u = rounding(u, lineNs(to), { ...from, ...MIDNIGHT }, null, c, x.largest, x.step, x.unit, x.mode);
  return result(durationFrom(u.date, 0n, "day"), back);
}
const firstOf = (s) => { const [y, m] = split(s, s.calendar); return isoOf(CAL[s.calendar].join(y, m)); };
Object.assign(T, {
  "PlainYearMonth"(y, m, c, d) { y = whole(y); m = whole(m); c = calendarArgument(c); d = d === undefined ? 1 : whole(d); return { ...checkMonth(dateIn(y, m, d)), calendar: c }; },
  "PlainYearMonth.from": (v, o) => make("PlainYearMonth", monthLike(v, o)),
  "PlainYearMonth.compare": compareWith(monthLike, compareDays),
  "PlainYearMonth.with"(s, v, o) { const c = s.calendar, f = take(changes(v), withEras(c, ["month", "monthCode", "year"]), "some"); return make("PlainYearMonth", { ...monthStart(c, merged(c, monthFields(s), f), overflowOf(optionsOf(o))), calendar: c }); },
  "PlainYearMonth.add": (s, d, o) => addMonth(s, d, o, 1), "PlainYearMonth.subtract": (s, d, o) => addMonth(s, d, o, -1),
  "PlainYearMonth.until": (s, v, o) => monthUntil(s, v, o, false), "PlainYearMonth.since": (s, v, o) => monthUntil(s, v, o, true),
  "PlainYearMonth.equals": (s, v) => { const t = monthLike(v); return compareDays(s, t) === 0 && s.calendar === t.calendar; },
  "PlainYearMonth.toString": (s, o) => monthOut(s, showCalendar(optionsOf(o))),
  "PlainYearMonth.toLocaleString": (s, l, o) => nat.intl("temporal", make("PlainYearMonth", s), l, o, "date", "date"),
  "PlainYearMonth.toJSON": (s) => monthOut(s, "auto"),
  "PlainYearMonth.valueOf": () => wrong("Use compare() to compare months"),
  "PlainYearMonth.toPlainDate"(s, v) { if (!isObject(v)) wrong("An object with a day is needed"); const c = s.calendar, f = take(v, ["day"], ["day"]); return make("PlainDate", { ...dayFrom(c, { ...monthFields(s), ...f }, "constrain"), calendar: c }); },
  "PlainMonthDay"(m, d, c, y) { m = whole(m); d = whole(d); c = calendarArgument(c); y = y === undefined ? 1972 : whole(y); return { ...checkDay(dateIn(y, m, d)), calendar: c }; },
  "PlainMonthDay.from": (v, o) => make("PlainMonthDay", yearDayLike(v, o)),
  "PlainMonthDay.with"(s, v, o) { const c = s.calendar, f = take(changes(v), withEras(c, DATE), "some"), { monthCode, day } = fieldsOf(c, s); return make("PlainMonthDay", { ...dayOfMonth(c, merged(c, { monthCode, day }, f), overflowOf(optionsOf(o))), calendar: c }); },
  "PlainMonthDay.equals": (s, v) => { const t = yearDayLike(v); return compareDays(s, t) === 0 && s.calendar === t.calendar; },
  "PlainMonthDay.toString": (s, o) => dayOut(s, showCalendar(optionsOf(o))),
  "PlainMonthDay.toLocaleString": (s, l, o) => nat.intl("temporal", make("PlainMonthDay", s), l, o, "date", "date"),
  "PlainMonthDay.toJSON": (s) => dayOut(s, "auto"),
  "PlainMonthDay.valueOf": () => wrong("Use equals() to compare days"),
  "PlainMonthDay.toPlainDate"(s, v) { if (!isObject(v)) wrong("An object with a year is needed"); const c = s.calendar, { monthCode, day } = fieldsOf(c, s), f = take(v, withEras(c, ["year"]), hasEras(c) ? [] : ["year"]); return make("PlainDate", { ...dayFrom(c, { monthCode, day, ...f }, "constrain"), calendar: c }); },
});
const monthOut = (s, show) => (s.calendar !== "iso8601" || show === "always" || show === "critical" ? dateOut(s) : `${yearOut(s.year)}-${two(s.month)}`) + calendarOut(s.calendar, show);
const dayOut = (s, show) => (s.calendar !== "iso8601" || show === "always" || show === "critical" ? dateOut(s) : `${two(s.month)}-${two(s.day)}`) + calendarOut(s.calendar, show);

// ---- Temporal.ZonedDateTime ----

const zoned = (s, ns) => make("ZonedDateTime", { ns: checkInstant(ns), zone: s.zone, calendar: s.calendar });
function zonedPlus(z, c, ns, d, how) {
  if (!(d.years || d.months || d.weeks || d.days)) return checkInstant(ns + spanOf(d));
  const x = localOf(z, ns), t = { ...addToDate(c, x, d, how), ...clockPart(x) };
  return checkInstant(instantOf(z, checkMoment(t), "compatible") + spanOf(d));
}
function addZoned(s, v, o, sign) { let d = durationLike(v); if (sign < 0) d = negated(d); return zoned(s, zonedPlus(zoneById(s.zone), s.calendar, s.ns, d, overflowOf(optionsOf(o)))); }
function zonedUntil(s, v, o, back) {
  const t = zonedLike(v); sameCalendar(s, t);
  const x = settings(o, "both", back, "nanosecond", "hour");
  if (isTime(x.largest)) return result(spanBetween(s.ns, t.ns, x), back);
  if (!sameZone(s.zone, t.zone)) range("The time zones are different");
  if (s.ns === t.ns) return result(durationFrom({}, 0n, "day"), false);
  return result(zonedRounded(zoneById(s.zone), s.calendar, s.ns, t.ns, x), back);
}
function zonedRounded(z, c, a, b, x) {
  if (isTime(x.largest)) return spanBetween(a, b, x);
  let u = zonedBetween(z, c, a, b, x.largest);
  if (x.unit !== "nanosecond" || x.step !== 1) u = rounding(u, b, localOf(z, a), z, c, x.largest, x.step, x.unit, x.mode);
  return durationFrom(u.date, u.n, "hour");
}
function zonedText(s, digits, show, zoneShow, offsetShow) {
  const z = zoneById(s.zone), d = localOf(z, s.ns);
  return dateOut(d) + "T" + timeOut(d, digits) + (offsetShow === "never" ? "" : offsetOut(offsetAt(z, s.ns), false)) + (zoneShow === "never" ? "" : `[${zoneShow === "critical" ? "!" : ""}${s.zone}]`) + calendarOut(s.calendar, show);
}
Object.assign(T, {
  "ZonedDateTime"(n, z, c) { n = checkInstant(big(n)); if (typeof z !== "string") wrong("The time zone is not a string"); return { ns: n, zone: zoneNamed(z).id, calendar: calendarArgument(c) }; },
  "ZonedDateTime.from": (v, o) => make("ZonedDateTime", zonedLike(v, o)),
  "ZonedDateTime.compare": compareWith(zonedLike, (a, b) => (a.ns < b.ns ? -1 : a.ns > b.ns ? 1 : 0)),
  "ZonedDateTime.timeZoneId": (s) => s.zone,
  "ZonedDateTime.epochMilliseconds": (s) => Number(floorDiv(s.ns, 1000000n)),
  "ZonedDateTime.epochNanoseconds": (s) => s.ns,
  "ZonedDateTime.hoursInDay"(s) { const z = zoneById(s.zone), d = localOf(z, s.ns); return Number(startOf(z, addDays(d, 1)) - startOf(z, cal(d))) / 3600e9; },
  "ZonedDateTime.offsetNanoseconds": (s) => offsetAt(zoneById(s.zone), s.ns),
  "ZonedDateTime.offset": (s) => offsetOut(offsetAt(zoneById(s.zone), s.ns)),
  "ZonedDateTime.with"(s, v, o) {
    const c = s.calendar, z = zoneById(s.zone), d = localOf(z, s.ns), f = take(changes(v), [...withEras(c, DATE), ...CLOCK, "offset"], "some"), how = howOf(o, "prefer");
    return zoned(s, settle(z, dayFrom(c, merged(c, yearFields({ ...cal(d), calendar: c }), f), how.overflow), regulateTime(timeFields(f, d), how.overflow), f.offset === undefined ? offsetAt(z, s.ns) : offsetNs(f.offset), "option", how, false));
  },
  "ZonedDateTime.withPlainTime"(s, t) { const z = zoneById(s.zone), d = cal(localOf(z, s.ns)); return zoned(s, t === undefined ? startOf(z, d) : instantOf(z, checkMoment({ ...d, ...timeLike(t) }), "compatible")); },
  "ZonedDateTime.withTimeZone": (s, z) => make("ZonedDateTime", { ...s, zone: zoneLike(z) }),
  "ZonedDateTime.withCalendar": (s, c) => make("ZonedDateTime", { ...s, calendar: calendarLike(c) }),
  "ZonedDateTime.add": (s, d, o) => addZoned(s, d, o, 1), "ZonedDateTime.subtract": (s, d, o) => addZoned(s, d, o, -1),
  "ZonedDateTime.until": (s, v, o) => zonedUntil(s, v, o, false), "ZonedDateTime.since": (s, v, o) => zonedUntil(s, v, o, true),
  "ZonedDateTime.round"(s, o) {
    const x = dayRound(o), z = zoneById(s.zone), d = localOf(z, s.ns);
    if (x.unit === "nanosecond" && x.step === 1) return zoned(s, s.ns);
    if (x.unit === "day") { const a = startOf(z, cal(d)), b = startOf(z, addDays(d, 1)); return zoned(s, a + rounded(s.ns - a, b - a, x.mode)); }
    const t = roundMoment(d, LENGTH[x.unit] * BigInt(x.step), x.mode);
    return zoned(s, settle(z, cal(t), clockPart(t), offsetAt(z, s.ns), "option", { disambiguation: "compatible", offset: "prefer" }, false));
  },
  "ZonedDateTime.equals": (s, v) => { const t = zonedLike(v); return s.ns === t.ns && sameZone(s.zone, t.zone) && s.calendar === t.calendar; },
  "ZonedDateTime.toString"(s, o) {
    o = optionsOf(o);
    const show = showCalendar(o), digits = precision(o), offset = choice(o, "offset", ["auto", "never"], "auto"), mode = modeOf(o, "trunc"), unit = unitOf(o, "smallestUnit", "time", undefined);
    if (unit === "hour") range("smallestUnit is out of range");
    const zone = choice(o, "timeZoneName", ["auto", "never", "critical"], "auto"), p = secondsAs(unit, digits);
    return zonedText({ ...s, ns: checkInstant(roundedLine(s.ns, p.step, mode)) }, p.digits, show, zone, offset);
  },
  "ZonedDateTime.toLocaleString"(s, l, o) { return nat.intl("zoned", s.ns, s.zone, s.calendar, l, o); },
  "ZonedDateTime.toJSON": (s) => zonedText(s, "auto", "auto", "auto", "auto"),
  "ZonedDateTime.valueOf": () => wrong("Use compare() to compare times"),
  "ZonedDateTime.startOfDay"(s) { const z = zoneById(s.zone); return zoned(s, startOf(z, cal(localOf(z, s.ns)))); },
  "ZonedDateTime.getTimeZoneTransition"(s, o) {
    if (o === undefined) wrong("A direction is needed");
    if (typeof o === "string") o = { direction: o }; else o = optionsOf(o);
    const way = choice(o, "direction", ["next", "previous"], null), z = zoneById(s.zone);
    if (z.min !== undefined || z.utc) return null;
    // A time in the middle of a second is after the change in that second.
    let t = Number(floorDiv(s.ns, 1000000000n)); const c = nat.change(z.i, way === "next" ? t : s.ns % 1000000000n ? t + 1 : t, way === "next" ? 1 : -1);
    return c === undefined || abs(BigInt(c) * 1000000000n) > LAST ? null : zoned(s, BigInt(c) * 1000000000n);
  },
  "ZonedDateTime.toInstant": (s) => make("Instant", { ns: s.ns }),
  "ZonedDateTime.toPlainDate": (s) => make("PlainDate", { ...cal(zonedLocal(s)), calendar: s.calendar }),
  "ZonedDateTime.toPlainTime": (s) => make("PlainTime", clockPart(zonedLocal(s))),
  "ZonedDateTime.toPlainDateTime": (s) => make("PlainDateTime", { ...zonedLocal(s), calendar: s.calendar }),
});

// ---- Temporal.Duration ----

/// What a duration is measured from: a day, or a time in a zone.
function relative(o) {
  const v = o.relativeTo;
  if (v === undefined) return {};
  if (isObject(v)) {
    let s = stateOf(v, "ZonedDateTime"); if (s) return { zoned: s };
    if ((s = stateOf(v, "PlainDate"))) return { plain: s };
    if ((s = stateOf(v, "PlainDateTime"))) return { plain: { ...cal(s), calendar: s.calendar } };
    const c = calendarOfBag(v), f = take(v, [...withEras(c, DATE), ...CLOCK, "offset", "timeZone"], ["day", ...(hasEras(c) ? [] : ["year"])]), d = dayFrom(c, f, "constrain"), t = regulateTime(timeFields(f), "constrain");
    if (f.timeZone === undefined) return { plain: { ...d, calendar: c } };
    return { zoned: { ns: settle(zoneById(f.timeZone), d, t, f.offset === undefined ? 0 : offsetNs(f.offset), f.offset === undefined ? "wall" : "option", { disambiguation: "compatible", offset: "reject" }, false), zone: f.timeZone, calendar: c } };
  }
  if (typeof v !== "string") wrong("relativeTo is not a date");
  const x = parseDate(v);
  if (!x) range(`Invalid date ${v}`);
  if (x.zone !== undefined) return { zoned: zonedLike(v) };
  if (x.utc) range(`${v} has no time zone`);
  return { plain: dateLike(v) };
}
/// Where a duration ends that begins on a day.
function endOf(p, d) { const n = spanOf(d), days = floorDiv(n, DAYN); return { ...addToDate(p.calendar, p, { ...d, days: d.days + Number(days) }, "constrain"), ...clockOf(Number(n - days * DAYN)) }; }
const allDays = (d) => { if (d.years || d.months || d.weeks) range("relativeTo is needed for years, months and weeks"); return spanOf(d) + BigInt(d.days) * DAYN; };
function addDurations(s, v, sign) {
  let d = durationLike(v); if (sign < 0) d = negated(d);
  const largest = larger(largestIn(s), largestIn(d));
  if (isLong(largest)) range("Years, months and weeks can't be added without a date");
  return make("Duration", durationFrom({}, checkSpan(allDays(s) + allDays(d)), largest));
}
Object.assign(T, {
  "Duration"(...a) { const r = {}; PLURAL.forEach((k, i) => (r[k] = a[i] === undefined ? 0 : exact(a[i]))); return checkDuration(r); },
  "Duration.from": (v) => make("Duration", durationLike(v)),
  "Duration.compare"(a, b, o) {
    a = durationLike(a); b = durationLike(b);
    const { zoned: z, plain: p } = relative(optionsOf(o));
    if (PLURAL.every((k) => a[k] === b[k])) return 0;
    const long = isLong(largestIn(a)) || isLong(largestIn(b)), days = PLACE[largestIn(a)] < 4 || PLACE[largestIn(b)] < 4;
    if (z && days) { const zone = zoneById(z.zone), x = zonedPlus(zone, z.calendar, z.ns, a, "constrain"), y = zonedPlus(zone, z.calendar, z.ns, b, "constrain"); return x < y ? -1 : x > y ? 1 : 0; }
    let m = a.days, n = b.days;
    if (long) { const at = p; if (!at) range("relativeTo is needed for years, months and weeks"); m = epochDays(addToDate(at.calendar, at, a, "constrain")) - epochDays(at); n = epochDays(addToDate(at.calendar, at, b, "constrain")) - epochDays(at); }
    const x = spanOf(a) + BigInt(m) * DAYN, y = spanOf(b) + BigInt(n) * DAYN;
    return x < y ? -1 : x > y ? 1 : 0;
  },
  ...Object.fromEntries(PLURAL.map((k) => [`Duration.${k}`, (s) => s[k]])),
  "Duration.sign": durationSign, "Duration.blank": (s) => durationSign(s) === 0,
  "Duration.with"(s, v) { if (!isObject(v)) wrong("An object with fields is needed"); const r = { ...s }; let any = false; for (const k of [...PLURAL].sort()) { const x = v[k]; if (x !== undefined) { r[k] = exact(x); any = true; } } if (!any) wrong("The object has no field of a duration"); return make("Duration", checkDuration(r)); },
  "Duration.negated": (s) => make("Duration", negated(s)),
  "Duration.abs": (s) => make("Duration", durationSign(s) < 0 ? negated(s) : s),
  "Duration.add": (s, d) => addDurations(s, d, 1), "Duration.subtract": (s, d) => addDurations(s, d, -1),
  "Duration.round"(s, o) {
    o = roundTo(o, "smallestUnit");
    let largest = unitOf(o, "largestUnit", "both", undefined, ["auto"]);
    const { zoned: z, plain: p } = relative(o), step = incrementOf(o), mode = modeOf(o, "halfExpand");
    let unit = unitOf(o, "smallestUnit", "both", undefined);
    if (unit === undefined && largest === undefined) range("smallestUnit or largestUnit is needed");
    unit ??= "nanosecond";
    const now = largestIn(s), usual = larger(now, unit);
    if (largest === undefined || largest === "auto") largest = usual;
    if (larger(largest, unit) !== largest) range("largestUnit is smaller than smallestUnit");
    if (MOST[unit]) checkIncrement(step, MOST[unit], false);
    if (step > 1 && !isTime(unit) && largest !== unit) range("Only one unit can be rounded to more than one");
    const x = { largest, step, mode, unit };
    if (z) { const zone = zoneById(z.zone); return make("Duration", zonedRounded(zone, z.calendar, z.ns, zonedPlus(zone, z.calendar, z.ns, s, "constrain"), x)); }
    if (p) { const at = { ...cal(p), ...MIDNIGHT }, to = endOf(p, s); return make("Duration", compareMoments(at, to) === 0 ? durationFrom({}, 0n, "day") : momentRounded(at, to, p.calendar, x)); }
    if (isLong(now) || isLong(largest)) range("relativeTo is needed for years, months and weeks");
    if (isLong(unit)) range("relativeTo is needed for years, months and weeks");
    return make("Duration", durationFrom({}, checkSpan(rounded(allDays(s), LENGTH[unit] * BigInt(step), mode)), largest));
  },
  "Duration.total"(s, o) {
    if (o === undefined) wrong("A unit is needed");
    if (typeof o === "string") o = { unit: o }; else o = optionsOf(o);
    const { zoned: z, plain: p } = relative(o), unit = unitOf(o, "unit", "both", null);
    if (z) {
      const zone = zoneById(z.zone), to = zonedPlus(zone, z.calendar, z.ns, s, "constrain");
      if (isTime(unit)) return part(to - z.ns, LENGTH[unit]);
      return to === z.ns ? 0 : ratio(rounding(zonedBetween(zone, z.calendar, z.ns, to, unit), to, localOf(zone, z.ns), zone, z.calendar, unit, 1, unit, "trunc").total);
    }
    if (p) {
      const at = { ...cal(p), ...MIDNIGHT }, to = endOf(p, s);
      if (compareMoments(at, to) === 0) return 0;
      checkMoment(at); checkMoment(to);
      if (!isLong(unit)) return part(lineNs(to) - lineNs(at), LENGTH[unit]);
      return ratio(rounding(plainBetween(p.calendar, at, to, unit), lineNs(to), at, null, p.calendar, unit, 1, unit, "trunc").total);
    }
    if (isLong(unit)) range("relativeTo is needed for years, months and weeks");
    return part(allDays(s), LENGTH[unit]);
  },
  "Duration.toString"(s, o) {
    o = optionsOf(o);
    const digits = precision(o), mode = modeOf(o, "trunc"), unit = unitOf(o, "smallestUnit", "time", undefined);
    if (unit === "hour" || unit === "minute") range("smallestUnit is out of range");
    const p = secondsAs(unit, digits);
    if (p.digits === "auto" || p.step === 1n) return durationOut(s, p.digits);
    const largest = larger(largestIn(s), "second"), t = durationFrom({}, rounded(spanOf(s), p.step, mode), isTime(largest) ? largest : "hour");
    return durationOut(checkDuration(isTime(largest) ? t : durationFrom({ years: s.years, months: s.months, weeks: s.weeks, days: s.days }, spanOf(t), "day")), p.digits);
  },
  "Duration.toJSON": (s) => durationOut(s, "auto"),
  "Duration.toLocaleString": (s, l, o) => nat.intl("duration", make("Duration", s), l, o),
  "Duration.valueOf": () => wrong("Use compare() to compare durations"),
});
const part = (n, d) => (n < 0n ? -quotient(-n, d) : quotient(n, d));

// ---- Temporal.Now ----

const nowNs = () => BigInt(nat.now()) * 1000000n, zoneOrHome = (z) => (z === undefined ? home().id : zoneLike(z)), nowIn = (z) => localOf(zoneById(z), nowNs());
Object.assign(T, {
  "Now.timeZoneId": () => home().id,
  "Now.instant": () => make("Instant", { ns: nowNs() }),
  "Now.plainDateTimeISO": (z) => make("PlainDateTime", { ...nowIn(zoneOrHome(z)), calendar: "iso8601" }),
  "Now.zonedDateTimeISO": (z) => make("ZonedDateTime", { ns: nowNs(), zone: zoneOrHome(z), calendar: "iso8601" }),
  "Now.plainDateISO": (z) => make("PlainDate", { ...cal(nowIn(zoneOrHome(z))), calendar: "iso8601" }),
  "Now.plainTimeISO": (z) => make("PlainTime", clockPart(nowIn(zoneOrHome(z)))),
});
return T; }
