
// ---- time zones ----

let zoneTable;
/// Names of zones, in small letters: how they are written, their number, and
/// which one they are another name of.
function zones() {
  if (zoneTable) return zoneTable;
  zoneTable = new Map();
  for (const line of nat.text("names").split("\n")) { const [name, i, of] = line.split(" "); zoneTable.set(name.toLowerCase(), { name, i: +i, of: of ?? name }); }
  return zoneTable;
}
const offsetName = (min) => { const a = Math.abs(min); return (min < 0 ? "-" : "+") + String(div(a, 60)).padStart(2, "0") + ":" + String(a % 60).padStart(2, "0"); };
/// A zone by its name, or `null`. Besides those with names there are ones
/// that are always the same time ahead.
function zoneOf(name) {
  const m = /^([+-])([01]\d|2[0-3])(?::?([0-5]\d))?$/.exec(name);
  if (m) { const min = (m[1] === "-" ? -1 : 1) * (m[2] * 60 + +(m[3] ?? 0)); return { id: offsetName(min), min }; }
  const z = zones().get(name.toLowerCase());
  if (!z) return null;
  return UTC.has(z.name) ? { id: z.name, utc: true, i: z.i, of: "Etc/UTC" } : { id: z.name, i: z.i, of: z.of };
}
const UTC = new Set(["UTC", "Etc/UTC", "Etc/UCT", "Etc/Universal", "Etc/Zulu", "UCT", "Universal", "Zulu", "GMT", "Etc/GMT", "Etc/GMT0", "Etc/GMT+0", "Etc/GMT-0", "Etc/Greenwich", "GMT0", "GMT+0", "GMT-0", "Greenwich"]);
let homeName, homeZone;
/// The computer's own.
function home() {
  const n = nat.zone();
  if (homeZone && n === homeName) return homeZone;
  homeName = n;
  homeZone = n === undefined ? null : zoneOf(n) ?? zoneOf(windowsZone(n) ?? "");
  if (!homeZone) { const min = nat.offset(nat.now()); homeZone = min ? { id: offsetName(min), min } : zoneOf("UTC"); }
  return homeZone;
}
/// Seconds ahead of UTC at a time in milliseconds.
const ahead = (z, t) => (z.min !== undefined ? z.min * 60 : z.utc ? 0 : nat.ahead(z.i, Math.floor(t / 1000)));
