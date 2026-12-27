// Random calls to `Intl`, in many languages. The seeds are ones for which
// Node prints the same: it has no other names for some things.
function make_date() {
let seed = globalThis.SEED; const rnd = () => { seed = (seed + 0x6D2B79F5) | 0; let t = Math.imul(seed ^ (seed >>> 15), 1 | seed); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; }, pick = (a) => a[Math.floor(rnd() * a.length)], maybe = (p) => rnd() < p;
const LOC = globalThis.LOCS ?? "hi hi-IN en en-IN en-GB en-US de fr es pt pt-PT it ru uk pl cs ar ar-EG he fa ur bn ta te mr gu kn ml pa ja ko zh zh-Hant tr nl sv da nb fi el hu ro bg hr sr sk sl lt lv et vi th id ms sw de-CH de-AT fr-CA fr-CH es-MX es-419 en-CA en-AU ne si my km ka hy az kk uz am".split(" ");
const Z = ["UTC", "Asia/Kolkata", "America/New_York", "Europe/London", "Asia/Tokyo", "America/Los_Angeles", "Australia/Sydney", "Europe/Berlin", "Asia/Kathmandu", "America/St_Johns", "Asia/Dubai", "+05:30", "America/Sao_Paulo", "Africa/Lagos"];
const P = (l) => JSON.stringify(l.map((p) => (p.source ? p.source[0] : "") + p.type + "=" + p.value));
for (let i = 0; i < +(globalThis.COUNT ?? 1000); i++) {
  const l = pick(LOC), o = { timeZone: maybe(.4) ? pick(Z) : "UTC" };
  const M = globalThis.MODE ?? pick(["style", "date", "time", "both"]);
  if (M === "style") { if (maybe(.8)) o.dateStyle = pick(["full", "long", "medium", "short"]); if (!o.dateStyle || maybe(.5)) o.timeStyle = pick(["full", "long", "medium", "short"]); }
  if (M === "date" || M === "both") { if (maybe(.6)) o.year = pick(["numeric", "numeric", "2-digit"]); if (maybe(.8)) o.month = pick(["numeric", "2-digit", "short", "long", "narrow"]); if (maybe(.7)) o.day = pick(["numeric", "2-digit"]); if (maybe(.4)) o.weekday = pick(["short", "long", "narrow"]); if (maybe(.1)) o.era = pick(["short", "long", "narrow"]); }
  if (M === "time" || M === "both") { if (maybe(.9)) o.hour = pick(["numeric", "2-digit"]); if (maybe(.8)) o.minute = pick(["numeric", "2-digit"]); if (o.minute && maybe(.5)) o.second = pick(["numeric", "2-digit"]); if (maybe(.1)) o.fractionalSecondDigits = pick([1, 2, 3]); if (maybe(.3)) o.timeZoneName = pick(["short", "long", "shortOffset", "longOffset", "shortGeneric", "longGeneric"]); if (maybe(.1)) o.dayPeriod = pick(["short", "long", "narrow"]); }
  if (M !== "date" && maybe(.2)) o.hour12 = maybe(.5); if (M !== "date" && maybe(.1)) o.hourCycle = pick(["h11", "h12", "h23", "h24"]);
  if (globalThis.CALS && maybe(.5)) o.calendar = pick(["buddhist", "indian", "roc", "persian", "islamic-civil", "hebrew", "coptic", "ethiopic", "japanese", "islamic-umalqura", "iso8601"]);
  if (maybe(.1)) o.numberingSystem = pick(["latn", "deva", "arab"]);
  const t = Date.UTC(1950 + Math.floor(rnd() * 100), Math.floor(rnd() * 12), 1 + Math.floor(rnd() * 28), Math.floor(rnd() * 24), pick([0, 0, 5, 30, 59]), pick([0, 0, 9, 45]), pick([0, 7, 123]));
  let r; try { const f = new Intl.DateTimeFormat(l, o); if (globalThis.RANGE) { const u = t + pick([1, 60, 3600, 5 * 3600, 86400, 3 * 86400, 40 * 86400, 400 * 86400, 0]) * 1000; r = u + " " + (f.formatRange(t, u) + " " + P(f.formatRangeToParts(t, u))); } else r = P(f.formatToParts(t)); if (globalThis.RES) r += JSON.stringify(f.resolvedOptions()); } catch (e) { r = e.name + (globalThis.MSG ? e.stack : ""); }
  console.log(l + " " + JSON.stringify(o) + " " + new Date(t).toISOString() + " → " + r);
}
}
// Dates and times, alone and from one to another.
globalThis.SEED = 6; globalThis.COUNT = 80; globalThis.MODE='style';
make_date();
delete globalThis.MODE;
globalThis.SEED = 1; globalThis.COUNT = 80; globalThis.MODE='date';
make_date();
delete globalThis.MODE;
globalThis.SEED = 31; globalThis.COUNT = 60; globalThis.MODE='time';
make_date();
delete globalThis.MODE;
globalThis.SEED = 8; globalThis.COUNT = 60; globalThis.MODE='both';
make_date();
delete globalThis.MODE;
globalThis.SEED = 47; globalThis.COUNT = 60; globalThis.MODE='date'; globalThis.RANGE=1;
make_date();
delete globalThis.MODE; delete globalThis.RANGE;
globalThis.SEED = 5; globalThis.COUNT = 40; globalThis.MODE='style'; globalThis.CALS=1;
make_date();
delete globalThis.MODE; delete globalThis.CALS;
function make_num() {
// random number formats: prints one line each
let seed = globalThis.SEED; const rnd = () => { seed = (seed + 0x6D2B79F5) | 0; let t = Math.imul(seed ^ (seed >>> 15), 1 | seed); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; }, pick = (a) => a[Math.floor(rnd() * a.length)], maybe = (p) => rnd() < p;
const LOC = "hi hi-IN en en-IN en-GB en-US de fr es pt pt-PT it ru uk pl cs ar ar-EG he fa ur bn ta te mr gu kn ml pa ja ko zh zh-Hant tr nl sv da nb fi el hu ro bg hr sr sk sl lt lv et vi th id ms sw de-CH de-AT fr-CA fr-CH es-MX es-419 en-CA en-AU ne si my km ka hy az kk uz am".split(" ");
const NUMS = [0, -0, 1, -1, 2, 3, 5, 10, 11, 12, 15, 21, 99, 100, 101, 999, 999.5, 1000, 1234, 1234.5, 9999, 12345, 123456.789, 1e6, 1234567.891, 1.5, 0.5, 0.05, 0.15, 1.005, 2.5, 0.001234, 0.0000012, 1e9, 98765432.1, 1.2e12, 123456789012345, 1e15, 1e16, 1.7e18, 1e21, NaN, Infinity, -Infinity, -1234.567, -5.5, 999999, 9.99, 99.95, -0.0001];
const CUR = ["USD", "INR", "EUR", "JPY", "GBP", "CNY", "KRW", "BRL", "KWD", "XYZ", "CHF", "RUB", "TRY", "THB"], UNIT = ["kilometer", "meter", "liter", "kilogram", "celsius", "fahrenheit", "percent", "hour", "day", "second", "kilometer-per-hour", "mile-per-gallon", "liter-per-kilometer", "gram-per-liter", "megabyte", "mile", "degree", "meter-per-second", "byte", "megabit-per-second", "week", "minute-per-mile"];
const out = [];
for (let i = 0; i < +(globalThis.COUNT ?? 1000); i++) {
  const l = pick(LOC), o = {}, x = pick(NUMS);
  const st = pick(["decimal", "decimal", "percent", "currency", "currency", "unit"]);
  if (st !== "decimal") o.style = st;
  if (st === "currency") { o.currency = pick(CUR); if (maybe(.5)) o.currencyDisplay = pick(["code", "symbol", "narrowSymbol", "name"]); if (maybe(.3)) o.currencySign = pick(["standard", "accounting"]); }
  if (st === "unit") { o.unit = pick(UNIT); if (maybe(.7)) o.unitDisplay = pick(["long", "short", "narrow"]); }
  if (maybe(.3)) { o.notation = pick(["compact", "compact", "scientific", "engineering"]); if (maybe(.5)) o.compactDisplay = pick(["short", "long"]); }
  if (maybe(.2)) o.minimumFractionDigits = pick([0, 1, 2, 3]);
  if (maybe(.2)) o.maximumFractionDigits = pick([3, 4, 5]);
  if (maybe(.1)) o.maximumSignificantDigits = pick([1, 2, 3, 4, 5]);
  if (maybe(.1)) o.minimumSignificantDigits = 1;
  if (maybe(.1)) o.minimumIntegerDigits = pick([1, 2, 5]);
  if (maybe(.2)) o.useGrouping = pick([true, false, "min2", "always", "auto"]);
  if (maybe(.3)) o.signDisplay = pick(["auto", "never", "always", "exceptZero", "negative"]);
  if (maybe(.15)) o.roundingMode = pick(["ceil", "floor", "expand", "trunc", "halfCeil", "halfFloor", "halfExpand", "halfTrunc", "halfEven"]);
  if (maybe(.05)) o.roundingPriority = pick(["auto", "morePrecision", "lessPrecision"]);
  if (maybe(.05)) o.trailingZeroDisplay = "stripIfInteger";
  if (maybe(.15)) o.numberingSystem = pick(["latn", "deva", "arab", "beng", "hanidec", "thai", "fullwide"]);
  if (o.currency && /sci|eng/.test(o.notation)) { o.minimumFractionDigits = 1; o.maximumFractionDigits = 4; }
  let r;
  try { const f = new Intl.NumberFormat(l, o); r = f.format(x) + " " + (globalThis.PARTS === 0 ? "" : JSON.stringify(f.formatToParts(x).map((p) => (o.style === "percent" && p.type === "unit" ? "percentSign" : p.type) + "=" + p.value))); if (maybe(.2)) r += JSON.stringify(f.resolvedOptions()); if (globalThis.RANGE) { const y = pick(NUMS); r = f.formatRange(x, y) + " " + JSON.stringify(f.formatRangeToParts(x, y).map((p) => p.source[0] + p.type + "=" + p.value)); } } catch (e) { r = e.name; }
  console.log(l + " " + JSON.stringify(o) + " " + (Object.is(x, -0) ? "-0" : x) + " → " + r);
}
}
// Numbers, money and units.
globalThis.SEED = 8; globalThis.COUNT = 100;
make_num();
globalThis.SEED = 33; globalThis.COUNT = 30; globalThis.RANGE=1;
make_num();
delete globalThis.RANGE;
function make_names() {
let seed = globalThis.SEED; const rnd = () => { seed = (seed + 0x6D2B79F5) | 0; let t = Math.imul(seed ^ (seed >>> 15), 1 | seed); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; }, pick = (a) => a[Math.floor(rnd() * a.length)], maybe = (p) => rnd() < p;
const LOC = "hi hi-IN en en-IN en-GB en-US de fr es pt pt-PT it ru uk pl cs ar ar-EG he fa ur bn ta te mr gu kn ml pa ja ko zh zh-Hant tr nl sv da nb fi el hu ro bg hr sr sk sl lt lv et vi th id ms sw de-CH de-AT fr-CA fr-CH es-MX es-419 en-CA en-AU ne si my km ka hy az kk uz am".split(" ");
const P = (l) => JSON.stringify(l.map((p) => p.type + "=" + p.value + (p.unit ? ":" + p.unit : "")));
const T = {
  list: () => { const o = {}; if (maybe(.7)) o.type = pick(["conjunction", "disjunction", "unit"]); if (maybe(.7)) o.style = pick(["long", "short", "narrow"]); const x = ["सेब", "Orange", "iglesia", "ocho", "hielo", "शक्कर"].slice(0, Math.floor(rnd() * 6)); if (maybe(.5)) x.reverse(); return [Intl.ListFormat, o, (f) => P(f.formatToParts(x)), x]; },
  rel: () => { const o = {}; if (maybe(.6)) o.numeric = pick(["always", "auto"]); if (maybe(.7)) o.style = pick(["long", "short", "narrow"]); const x = pick([0, -0, 1, -1, 2, -2, 3, 5, -7, 11, 21, 100, 1.5, 12345]), u = pick(["second", "minutes", "hour", "day", "days", "week", "month", "quarter", "year"]); return [Intl.RelativeTimeFormat, o, (f) => P(f.formatToParts(x, u)), [x, u]]; },
  plural: () => { const o = {}; if (maybe(.4)) o.type = "ordinal"; if (maybe(.2)) o.minimumFractionDigits = pick([0, 1, 2]); if (maybe(.1)) o.maximumSignificantDigits = 2; const x = pick([0, 1, 2, 3, 4, 5, 6, 7, 8, 10, 11, 12, 13, 14, 15, 20, 21, 22, 23, 42, 100, 101, 102, 103, 111, 1000, 1e6, 0.5, 1.5, 1.2, 2.1, 1e15, -1, NaN]), y = pick([1, 2, 5, 21, 100]); return [Intl.PluralRules, o, (f) => f.select(x) + (x === x ? " " + f.selectRange(x, y) : "") + (maybe(.2) ? f.resolvedOptions().pluralCategories : ""), [x, y]]; },
  disp: () => { const o = { type: pick(["language", "language", "region", "script", "currency", "calendar", "dateTimeField"]) }; if (maybe(.6)) o.style = pick(["long", "short", "narrow"]); if (maybe(.3)) o.fallback = "none"; if (maybe(.3)) o.languageDisplay = "standard"; const x = pick({ language: ["hi", "en-US", "en-GB", "zh-Hant", "zh-Hans-CN", "pt-BR", "fr-CA", "sr-Latn-RS", "ku-Latn", "de-CH-1996", "xx", "es-419", "hi-Latn", "mr-IN", "nl-BE"], region: ["IN", "us", "GB", "419", "HK", "001", "ZZ", "XX", "MM"], script: ["Deva", "latn", "Hans", "Arab", "Zzzz", "Cyrl"], currency: ["INR", "usd", "EUR", "JPY", "XXX", "ABC"], calendar: ["gregory", "indian", "buddhist", "islamic-civil", "roc", "iso8601", "ethioaa"], dateTimeField: ["era", "year", "month", "weekOfYear", "weekday", "dayPeriod", "timeZoneName", "second"] }[o.type]); return [Intl.DisplayNames, o, (f) => f.of(x), x]; },
  dur: () => { const o = {}; if (maybe(.8)) o.style = pick(["long", "short", "narrow", "digital"]); if (maybe(.2)) o.fractionalDigits = pick([0, 3, 9]); if (maybe(.15)) o.hours = pick(["numeric", "2-digit", "long"]); if (maybe(.15)) o.minutesDisplay = "always"; if (maybe(.15)) o.seconds = pick(["numeric", "narrow"]); if (maybe(.1)) o.milliseconds = "numeric"; const x = {}; for (const u of ["years", "months", "weeks", "days", "hours", "minutes", "seconds", "milliseconds", "microseconds", "nanoseconds"]) if (maybe(.4)) x[u] = pick([0, 1, 2, 5, 11, 59, 1234]); if (maybe(.2)) for (const u in x) x[u] = -x[u]; return [Intl.DurationFormat, o, (f) => P(f.formatToParts(x)) + (maybe(.1) ? JSON.stringify(f.resolvedOptions()) : ""), x]; },
};
const kinds = globalThis.KIND ? [KIND] : Object.keys(T);
for (let i = 0; i < +(globalThis.COUNT ?? 1000); i++) {
  const l = pick(LOC), k = pick(kinds), [C, o, f, x] = T[k]();
  let r; try { r = f(new C(l, o)); } catch (e) { r = e.name + (globalThis.MSG ? e.stack : ""); }
  console.log(k + " " + l + " " + JSON.stringify(o) + " " + JSON.stringify(x) + " → " + r);
}
}
// Lists, times from now, plurals and names.
globalThis.SEED = 1; globalThis.COUNT = 60; globalThis.KIND='list';
make_names();
delete globalThis.KIND;
globalThis.SEED = 1; globalThis.COUNT = 60; globalThis.KIND='rel';
make_names();
delete globalThis.KIND;
globalThis.SEED = 8; globalThis.COUNT = 40; globalThis.KIND='plural';
make_names();
delete globalThis.KIND;
globalThis.SEED = 20; globalThis.COUNT = 25; globalThis.KIND='disp';
make_names();
delete globalThis.KIND;
function make_coll() {
let seed = globalThis.SEED; const rnd = () => { seed = (seed + 0x6D2B79F5) | 0; let t = Math.imul(seed ^ (seed >>> 15), 1 | seed); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; }, pick = (a) => a[Math.floor(rnd() * a.length)], maybe = (p) => rnd() < p;
const LOC = "en hi mr bn ta te sv da nb de de-u-co-phonebk es fr fr-CA cs sk hu pl tr az lt lv et hr ru uk bg ar fa he ja ko zh zh-Hant th vi ro sq cy fi el".split(" ");
const A = { x: "abcdefghijklmnopqrstuvwxyzABCDEFGHNSZ", acc: "éèêëàâäåæöøüóőúűñçčćšśžźżłđðþßœıİğşţțąęėįųūļņģķõ", dev: "अआइईउऊएकखगघचछजटठडतथदधनपबमयरलवशषसहळािीुूेैोौंँ्", cyr: "абвгґдеёєжзиіїйклмнопрстуфцчшщъыьэюяАБЙЇ", ar: "ابتثجحخدذرزسشصضطظعغفقكلمنهويآأإؤئءةىپچژگک", he: "אבגדהוזחטיכלמנסעפצקרשת", gr: "αβγδεζηθικλμνξοπρσςτυφχψωάέήίόύώΑ", th: "กขคงจชซญฎดตถทนบปผพฟมยรลวศสหอฮะาิีึืุูเแโใไ่้๊๋็์", ja: "あいうえおかがきくけこさしすせそたつってとアイウカガッー漢字日本人東京", ko: "가나다라마바사한글국", zh: "中文汉字北京上海大小人一二三张王李赵", be: "অআইকখগচজটতদনপবমযরলশসহািীুূেো্ং", p: " -_.,'\"!?()+$€%&/#@", d: "0123456789" };
const own = { hi: "dev", mr: "dev", bn: "be", ru: "cyr", uk: "cyr", bg: "cyr", ar: "ar", fa: "ar", he: "he", ja: "ja", ko: "ko", zh: "zh", th: "th", el: "gr" };
const D = ["ch", "Ch", "CH", "cs", "dz", "dž", "gy", "ly", "ny", "sz", "ty", "zs", "lj", "nj", "aa", "Aa", "ll", "ss", "ae", "oe", "ng", "dd", "ff", "rh", "th"];
for (let i = 0; i < +(globalThis.COUNT ?? 1000); i++) {
  const l = pick(LOC), o = {};
  if (maybe(.3)) o.sensitivity = pick(["base", "accent", "case", "variant"]); if (maybe(.15)) o.numeric = true; if (maybe(.15)) o.caseFirst = pick(["upper", "lower", "false"]); if (maybe(.15)) o.ignorePunctuation = maybe(.7);
  const ks = [own[l.split("-")[0]] ?? "x", "x", maybe(.4) ? "acc" : "x", maybe(.1) ? pick(Object.keys(A)) : "x"]; if (maybe(.2)) ks.push("p"); if (maybe(.2)) ks.push("d");
  const w = () => { let s = ""; const n = 1 + Math.floor(rnd() * 4); for (let j = 0; j < n; j++) s += maybe(.12) ? pick(D) : pick([...A[pick(ks)]]); return s; };
  const words = []; for (let j = 0; j < 7; j++) words.push(words.length && maybe(.4) ? (() => { const x = pick(words), k = Math.floor(rnd() * (x.length + 1)); return maybe(.5) ? x.slice(0, k) + w() : maybe(.5) ? x.toUpperCase() : x.slice(0, k) + pick([...A.acc]) + x.slice(k); })() : w());
  let r; try { const c = new Intl.Collator(l, o); const s = words.slice().sort(c.compare); r = s.map((x, j) => (j ? (c.compare(s[j - 1], x) ? " < " : " = ") : "") + x).join(""); if (globalThis.RES) r += JSON.stringify(c.resolvedOptions()); } catch (e) { r = e.name + e.stack; }
  console.log(l + " " + JSON.stringify(o) + " " + i + " → " + r);
}
}
// Sorting.
globalThis.SEED = 1; globalThis.COUNT = 250;
make_coll();
function make_seg() {
let seed = globalThis.SEED; const rnd = () => { seed = (seed + 0x6D2B79F5) | 0; let t = Math.imul(seed ^ (seed >>> 15), 1 | seed); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; }, pick = (a) => a[Math.floor(rnd() * a.length)], maybe = (p) => rnd() < p;
const A = [..."aabcXYZ  .,!?;:'\"-_()1234567890\n\r\t", "é", "e\u0301", "नमस्ते", "क्", "क्ष", "ि", "हिन्दी", "।", "ا", "ל", "״", "한국", "ᄀ", "ᅡ", "ᆨ", "👍", "🏽", "👨‍👩‍👧", "🇮🇳", "🇮", "\u200d", "\u200c", "\u00ad", "Mr.", "e.g.", "3.14", "can't", "don’t", "ア", "カー", "α", "Ж", "ß", "€", "%", "https://a.b/c", "x@y.z", "…", "«", "»", "\u2028", "ꠀ", "ൿ", "்", "து", "ক্ষ"];
for (let i = 0; i < +(globalThis.COUNT ?? 1000); i++) {
  let t = ""; const n = 1 + Math.floor(rnd() * 14); for (let j = 0; j < n; j++) t += pick(A);
  const g = pick(["grapheme", "word", "sentence"]); let r;
  try { const s = new Intl.Segmenter("en", { granularity: g }).segment(t); r = [...s].map((x) => (x.isWordLike ? "*" : "") + JSON.stringify(x.segment)).join(" ") + " " + (s.containing(3)?.index ?? "-"); } catch (e) { r = e.name + e.stack; }
  console.log(g + " " + JSON.stringify(t) + " → " + r);
}
}
// Where letters, words and sentences end.
globalThis.SEED = 26; globalThis.COUNT = 150;
make_seg();
