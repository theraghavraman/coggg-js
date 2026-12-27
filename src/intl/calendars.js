
// ---- calendars ----

const div = (a, b) => Math.floor(a / b), mod = (a, b) => a - b * Math.floor(a / b);
/// Days since 1970 of a day in the usual calendar, and back.
function daysOf(y, m, d) {
  y += div(m - 1, 12); m = mod(m - 1, 12) + 1;
  const a = m > 2 ? y : y - 1, e = div(a, 400), o = a - e * 400;
  return e * 146097 + o * 365 + div(o, 4) - div(o, 100) + div(153 * (m > 2 ? m - 3 : m + 9) + 2, 5) + d - 1 - 719468;
}
function dateOf(n) {
  const z = n + 719468, e = div(z, 146097), o = z - e * 146097, y = div(o - div(o, 1460) + div(o, 36524) - div(o, 146096), 365), d = o - (365 * y + div(y, 4) - div(y, 100)), p = div(5 * d + 2, 153), m = p < 10 ? p + 3 : p - 9;
  return [y + e * 400 + (m <= 2 ? 1 : 0), m, d - div(153 * p + 2, 5) + 1];
}
const isLeap = (y) => mod(y, 4) === 0 && (mod(y, 100) !== 0 || mod(y, 400) === 0);
const monthDays = (y, m) => (m === 2 ? (isLeap(y) ? 29 : 28) : m === 4 || m === 6 || m === 9 || m === 11 ? 30 : 31);

// How long the months of the calendar of Mecca are, from the year 1300 on.
const MECCA = "5552ab9372b657636cb55aaa95649e95d2ba5b53aab4ba9652e2ad56db5a752f25e8ad16a56ab56b4da9b92b2564ba9b35a6d95d4da5d4aa955369752f46e96d46a953525d4bd9ba3b4b69" +
  "b2aa554ada5d2da6d9eaae94d2ac564aea6d56ad55d4aa9352ba5b53a6b5ea9d52d29a554ad56daea6e4ed1da2aaa95a2da5b9bb27646c95552ab4dbaba5b4da9d52aa592d26d8ed2daad5" +
  "aa5a4b4979372b6975d69d52c9592b25b4db9d55d2da5d4aa9554daad3aabd2bc4b89a9552d5adb6a6d4dc9d92aa69562ae56d36ab55aaa94d49d95d2ba5b55aad55a9a92e26e55dada6d4" +
  "6a5b27a4d4ad56db5a754f49e92d26a563566b5baab92b2568ba9b55aada5b4da9b52a9a536276575af26d46a95552ad4bd9ba574b69b52a9552da5d4daad96b2e95e2ac9692eaad56ad65" +
  "d4ad1562bc5b53a6b5db2d64d29a554ad96daea6e8ed1da4d4aa6a2da5b9b72b686d16554ab95b2ba5b5da9d52ca694e46e95d4daad5aaaa4d49b9374b6975d6ad52aa594b2ab55bad95d2" +
  "dc5d92b25555ab55b4ba97a2745593aab4d69d65d2ba5b4aa954ad15d2dd9da5b45a952d25b8b717656db6aacaa9652b15b2bb5b6daab94d46a8d52da9d55a755749f13e4aa965566b5baa" +
  "b94";
const MECCA_START = -31826;
let meccaYears;
const mecca = () => { if (!meccaYears) { meccaYears = [MECCA_START]; for (let i = 0; i < MECCA.length / 3; i++) { let n = 348, b = parseInt(MECCA.slice(i * 3, i * 3 + 3), 16); for (; b; b &= b - 1) n++; meccaYears.push(meccaYears[i] + n); } } return meccaYears; };
const meccaLong = (y, m) => (parseInt(MECCA.slice((y - 1300) * 3, (y - 1300) * 3 + 3), 16) >> (m - 1)) & 1;

// Each one has the years, months and days of a day (`split`), and the first
// day of a month (`join`), both with months counted from 1; how many months
// a year has and how long they are.
const lunarStart = (y, m, epoch) => epoch + (y - 1) * 354 + div(3 + 11 * y, 30) + Math.ceil(29.5 * (m - 1));
const lunar = (epoch) => ({
  months: () => 12, length: (y, m) => (m % 2 || (m === 12 && mod(11 * y + 14, 30) < 11) ? 30 : 29),
  join: (y, m) => lunarStart(y, m, epoch),
  split(n) { let y = div(30 * (n - epoch) + 10646, 10631); while (lunarStart(y + 1, 1, epoch) <= n) y++; while (lunarStart(y, 1, epoch) > n) y--; let m = 12; while (m > 1 && lunarStart(y, m, epoch) > n) m--; return [y, m, n - lunarStart(y, m, epoch) + 1]; },
});
const CIVIL = lunar(-492148), TABLE = lunar(-492149);
const alexandria = (epoch) => ({
  months: () => 13, length: (y, m) => (m < 13 ? 30 : mod(y, 4) === 3 ? 6 : 5),
  join: (y, m) => epoch + 365 * (y - 1) + div(y, 4) + 30 * (m - 1),
  split(n) { const y = div(4 * (n - epoch) + 1463, 1461), r = n - (epoch + 365 * (y - 1) + div(y, 4)); return [y, div(r, 30) + 1, mod(r, 30) + 1]; },
});
const PERSIAN_ODD = [1502, 1601, 1634, 1667, 1700, 1733, 1766, 1799, 1832, 1865, 1898, 1931, 1964, 1997, 2030, 2059, 2063, 2096, 2129, 2158, 2162, 2191, 2195, 2224, 2228, 2257, 2261, 2290, 2294, 2323, 2327, 2356, 2360, 2389, 2393, 2422, 2426, 2455, 2459, 2488, 2492, 2521, 2525, 2554, 2558, 2587, 2591, 2620, 2624, 2653, 2657, 2686, 2690, 2719, 2723, 2748, 2752, 2756, 2781, 2785, 2789, 2818, 2822, 2847, 2851, 2855, 2880, 2884, 2888, 2913, 2917, 2921, 2946, 2950, 2954, 2979, 2983, 2987];
const persianLeap = (y) => (PERSIAN_ODD.includes(y) ? false : PERSIAN_ODD.includes(y - 1) ? true : mod(25 * y + 11, 33) < 8);
const persianYear = (y) => { let n = -492268 + 365 * (y - 1) + div(8 * y + 21, 33); if (PERSIAN_ODD.includes(y - 1)) n--; return n; };
const hebrewDays = (y) => { const m = div(235 * y - 234, 19), p = 12084 + 13753 * m, d = 29 * m + div(p, 25920); return mod(3 * (d + 1), 7) < 3 ? d + 1 : d; };
const hebrewYear = (y) => { const a = hebrewDays(y - 1), b = hebrewDays(y), c = hebrewDays(y + 1); return -2092590 + b + (c - b === 356 ? 2 : b - a === 382 ? 1 : 0); };
const hebrewLeap = (y) => mod(7 * y + 1, 19) < 7;
const HEBREW = {
  months: (y) => (hebrewLeap(y) ? 13 : 12),
  length(y, m) { const n = hebrewYear(y + 1) - hebrewYear(y), k = hebrewLeap(y) ? m : m > 5 ? m + 1 : m; if (k === 2) return n % 10 === 5 ? 30 : 29; if (k === 3) return n % 10 === 3 ? 29 : 30; if (k === 6) return 30; return k < 6 ? (k % 2 ? 30 : 29) : k % 2 ? 29 : 30; },
  join(y, m) { let n = hebrewYear(y); for (let i = 1; i < m; i++) n += HEBREW.length(y, i); return n; },
  split(n) { let y = div((n + 2092590) * 98496, 35975351) + 1; while (hebrewYear(y + 1) <= n) y++; while (hebrewYear(y) > n) y--; let m = 1, a = hebrewYear(y); while (n - a >= HEBREW.length(y, m)) a += HEBREW.length(y, m++); return [y, m, n - a + 1]; },
};
const USUAL = { months: () => 12, length: monthDays, join: (y, m) => daysOf(y, m, 1), split: dateOf };
const behind = (by) => ({ months: () => 12, length: (y, m) => monthDays(y + by, m), join: (y, m) => daysOf(y + by, m, 1), split: (n) => { const [y, m, d] = dateOf(n); return [y - by, m, d]; } });
const MECCAN = {
  months: () => 12, length: (y, m) => (y < 1300 || y > 1600 ? CIVIL.length(y, m) : 29 + meccaLong(y, m)),
  join(y, m) { if (y < 1300 || y > 1600) return CIVIL.join(y, m); let n = mecca()[y - 1300]; for (let i = 1; i < m; i++) n += 29 + meccaLong(y, i); return n; },
  split(n) { const t = mecca(); if (n < t[0] || n >= t[301]) return CIVIL.split(n); let y = div(n - t[0], 355); while (t[y + 1] <= n) y++; let m = 1, a = t[y]; while (n - a >= 29 + meccaLong(y + 1300, m)) a += 29 + meccaLong(y + 1300, m++); return [y + 1300, m, n - a + 1]; },
};
const CAL = {
  iso8601: USUAL, gregory: USUAL, buddhist: behind(-543), roc: behind(1911), japanese: USUAL,
  indian: {
    months: () => 12, length: (y, m) => (m === 1 ? (isLeap(y + 78) ? 31 : 30) : m < 7 ? 31 : 30),
    join: (y, m) => { const n = daysOf(y + 78, 3, isLeap(y + 78) ? 21 : 22); return m === 1 ? n : n + (isLeap(y + 78) ? 31 : 30) + (m - 2) * 30 + Math.min(m - 2, 5); },
    split(n) { const c = CAL.indian, y = dateOf(n)[0] - 78, a = c.join(y, 1) <= n ? y : y - 1; let m = 12; while (c.join(a, m) > n) m--; return [a, m, n - c.join(a, m) + 1]; },
  },
  persian: {
    months: () => 12, length: (y, m) => (m < 7 ? 31 : m < 12 || persianLeap(y) ? 30 : 29),
    join: (y, m) => persianYear(y) + (m < 8 ? (m - 1) * 31 : (m - 1) * 30 + 6),
    split(n) { let y = div(33 * (n + 492268) + 3, 12053) + 1; while (persianYear(y + 1) <= n) y++; while (persianYear(y) > n) y--; const r = n - persianYear(y), m = r < 186 ? div(r, 31) + 1 : div(r - 6, 30) + 1; return [y, m, n - CAL.persian.join(y, m) + 1]; },
  },
  "islamic-civil": CIVIL, "islamic-tbla": TABLE, "islamic-umalqura": MECCAN, hebrew: HEBREW, coptic: alexandria(-615558), ethiopic: alexandria(-716367),
  ethioaa: { months: () => 13, length: (y, m) => CAL.ethiopic.length(y - 5500, m), join: (y, m) => CAL.ethiopic.join(y - 5500, m), split: (n) => { const [y, m, d] = CAL.ethiopic.split(n); return [y + 5500, m, d]; } },
};
CAL.gregorian = USUAL;
const REIGNS = [["reiwa", 18017, 2019], ["heisei", 6947, 1989], ["showa", -15713, 1926], ["taisho", -20974, 1912], ["meiji", -36959, 1868]];
/// The era of a day: its name for programs, the year in it, and which one of
/// the names in a language it is.
function eraOf(c, y, n) {
  switch (c) {
    case "iso8601": return [undefined, undefined, 1];
    case "gregory": return y > 0 ? ["ce", y, 1] : ["bce", 1 - y, 0];
    case "japanese": { const i = REIGNS.findIndex((r) => r[1] <= n); return i < 0 ? (y > 0 ? ["ce", y, -1] : ["bce", 1 - y, -2]) : [REIGNS[i][0], y - REIGNS[i][2] + 1, 4 - i]; }
    case "buddhist": return ["be", y, 0];
    case "roc": return y > 0 ? ["roc", y, 1] : ["broc", 1 - y, 0];
    case "indian": return ["shaka", y, 0];
    case "persian": return ["ap", y, 0];
    case "hebrew": return ["am", y, 0];
    case "coptic": return ["am", y, 0];
    case "ethiopic": return y > 0 ? ["am", y, 1] : ["aa", y + 5500, 0];
    case "ethioaa": return ["aa", y, 0];
    default: return y > 0 ? ["ah", y, 0] : ["bh", 1 - y, 1];
  }
}
