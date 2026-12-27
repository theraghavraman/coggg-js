// What `Intl` gives to other objects, and what no other program was asked
// about: calendars there and back, eras, and how things fail.
const show = (f) => { try { const v = f(); console.log(typeof v === "object" ? String(v) : v); } catch (e) { console.log(e.name); } };
const at = new Date(Date.UTC(2026, 11, 26, 18, 5, 9)), kolkata = { timeZone: "Asia/Kolkata" };

// ---- methods of numbers, dates and texts ----
for (const l of ["hi", "hi-IN", "en-IN", "de", "ar-EG", ["fr", "en"], "e", null, "hi-u-nu-deva"]) show(() => [(1234567.891).toLocaleString(l), 12345678901234567890n.toLocaleString(l), "a".localeCompare("B", l)].join(" | "));
show(() => at.toLocaleString("hi", kolkata)); show(() => at.toLocaleDateString("en-IN", kolkata)); show(() => at.toLocaleTimeString("en-US", { timeZone: "UTC", hour: "2-digit", minute: "2-digit" }));
show(() => at.toLocaleDateString("hi-IN", { timeZone: "UTC", weekday: "long", year: "numeric", month: "long", day: "numeric" })); show(() => at.toLocaleDateString("en", { timeStyle: "short" })); show(() => new Date(NaN).toLocaleString());
show(() => [1234.5, at, null, 1e6].toLocaleString("de", { timeZone: "UTC" })); show(() => new Float64Array([1234.5, 2]).toLocaleString("de"));
show(() => (1234567.5).toLocaleString("en-IN", { style: "currency", currency: "INR" })); show(() => (0.256).toLocaleString("en", { style: "percent" }));
show(() => ["ı i I İ".toLocaleUpperCase("tr"), "ISPARTA İĞNE I\u0307x".toLocaleLowerCase("tr-TR"), escape("Ì Í I\u0300 J\u0301".toLocaleLowerCase("lt")), "i\u0307x".toLocaleUpperCase("lt"), "Iß".toLocaleLowerCase("en"), "straße".toLocaleUpperCase("de"), "i".toLocaleUpperCase(["az", "de"])].join(" ")); show(() => "x".toLocaleUpperCase("zz-!")); show(() => "x".toLocaleUpperCase(null));
show(() => ["résumé", "resume", "Résumé", "Resume"].sort((a, b) => a.localeCompare(b)).join(" ")); show(() => ["z", "ä", "a"].sort((a, b) => a.localeCompare(b, "sv")).join(" ")); show(() => "a".localeCompare("A", "en", { sensitivity: "base" })); show(() => ["10", "9", "1"].sort((a, b) => a.localeCompare(b, "en", { numeric: true })).join(" "));
show(() => ["", " ", "a b", "ab", "A", "a", "_", "-", "1", "$", "aB", "Ab", "ab"].sort((a, b) => a.localeCompare(b, "en")).join(","));
show(() => ["ख", "क", "आ", "अ", "हिन्दी", "हिंदी", "क्षत्रिय", "कमल"].sort(new Intl.Collator("hi").compare).join(" "));

// ---- calendars, there and back ----
const calendars = ["gregory", "japanese", "buddhist", "roc", "indian", "persian", "islamic-civil", "islamic-tbla", "islamic-umalqura", "hebrew", "coptic", "ethiopic", "ethioaa"];
for (const calendar of calendars) {
  let wrong = 0, n = 0;
  for (let i = 0; i < 150; i++) {
    const day = Temporal.PlainDate.from("1600-01-01").add({ days: i * 1471 + (i % 29) }).withCalendar(calendar), { era, eraYear, year, month, monthCode, day: d } = day;
    for (const x of [{ year, month, day: d }, { year, monthCode, day: d }, { era, eraYear, monthCode, day: d }]) if (!Temporal.PlainDate.from({ ...x, calendar }, { overflow: "reject" }).equals(day)) wrong++;
    const later = day.add({ years: i % 7, months: i % 11, days: i % 40 });
    for (const largestUnit of ["years", "months", "weeks", "days"]) { const u = day.until(later, { largestUnit }); if (!day.add(u).equals(later)) wrong++; n++; }
    if (!day.toPlainYearMonth().toPlainDate({ day: d }).equals(day)) wrong++;
  }
  console.log(calendar, n, wrong, Temporal.PlainDate.from("2026-12-26").withCalendar(calendar).toLocaleString("en", { calendar, dateStyle: "long" }), Temporal.PlainDate.from({ calendar, monthCode: "M01", day: 1, year: 100 }).toString());
}
for (const d of ["2019-04-30", "2019-05-01", "1868-10-23", "1868-10-22", "-000043-03-15"]) { const x = Temporal.PlainDate.from(d + "[u-ca=japanese]"), y = x.withCalendar("gregory"); console.log(d, x.era, x.eraYear, x.year, y.era, y.eraYear); }
show(() => Temporal.PlainDate.from({ era: "reiwa", eraYear: 8, month: 1, day: 1, calendar: "japanese" })); show(() => Temporal.PlainDate.from({ era: "reiwa", eraYear: 8, year: 2025, month: 1, day: 1, calendar: "japanese" }));
show(() => Temporal.PlainDate.from({ year: 5784, monthCode: "M05L", day: 30, calendar: "hebrew" }).add({ years: 1 })); show(() => Temporal.PlainDate.from({ year: 5784, monthCode: "M05L", day: 30, calendar: "hebrew" }).add({ years: 1 }, { overflow: "reject" })); show(() => Temporal.PlainMonthDay.from({ monthCode: "M05L", day: 30, calendar: "hebrew" }));

// ---- times of Temporal in words ----
const zoned = Temporal.ZonedDateTime.from("2026-12-26T18:05:09[Asia/Kolkata]");
for (const l of ["en", "hi", "de"]) for (const x of [zoned, zoned.toInstant(), zoned.toPlainDateTime(), zoned.toPlainDate(), zoned.toPlainTime()]) show(() => x.toLocaleString(l, x === zoned || x instanceof Temporal.Instant ? undefined : { calendar: "gregory" }).replace(/GMT\S*/, "zone").length > 5);
show(() => zoned.toLocaleString("en")); show(() => zoned.toLocaleString("hi", { dateStyle: "full", timeStyle: "long" })); show(() => zoned.toPlainDate().toLocaleString("hi", { month: "long", day: "numeric" })); show(() => zoned.toPlainTime().toLocaleString("en", { dateStyle: "short" }));
show(() => new Intl.DateTimeFormat("en", { calendar: "iso8601", timeZone: "UTC" }).format(Temporal.PlainYearMonth.from("2026-12"))); show(() => new Intl.DateTimeFormat("en", { timeZone: "UTC" }).format(zoned)); show(() => new Intl.DateTimeFormat("en", { dateStyle: "medium" }).formatRange(Temporal.PlainDate.from("2026-12-26"), Temporal.PlainDate.from("2027-01-02")));
for (const l of ["en", "hi", "de"]) for (const style of ["long", "short", "narrow", "digital"]) console.log(l, style, new Intl.DurationFormat(l, { style }).format({ hours: 1, minutes: 2, seconds: 3, milliseconds: 40 }), "|", Temporal.Duration.from("P1Y2M3D").toLocaleString(l, { style }));

// ---- how it fails ----
for (const f of [() => Temporal.PlainDate(2020, 1, 1), () => new Temporal.PlainDate(2020, 2, 30), () => Temporal.PlainDate.from("2020-01-01") < 1, () => Temporal.PlainDate.prototype.add.call({}, "P1D"), () => new Temporal.Now(), () => Temporal.Instant.from("2020-01-01"), () => new Temporal.Duration(1, -1), () => new Intl.NumberFormat("en", { style: "currency" }), () => Intl.PluralRules(), () => new Intl.DateTimeFormat("en", { timeZone: "Mars/Base" }), () => new Intl.Locale("e"), () => new Intl.DisplayNames("en"), () => Temporal.PlainYearMonth.from("2026-12").add({ days: 1 }), () => new Intl.Segmenter("en", { granularity: "line" }), () => (1).toFixed.call("x"), () => Temporal.Duration.from({ years: 1 }).total("days")]) show(f);
console.log(Object.prototype.toString.call(Temporal), Object.prototype.toString.call(Intl), Object.prototype.toString.call(zoned), Object.prototype.toString.call(new Intl.NumberFormat()), Intl.DateTimeFormat.length, Temporal.PlainDate.length, Temporal.PlainDate.name, Temporal.PlainDate.prototype.add.name, Object.keys(Temporal).length, JSON.stringify({ zoned }));
