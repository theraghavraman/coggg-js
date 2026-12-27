
// ---- Intl.Segmenter ----

let B;
/// What each letter is to the rules on where words, letters and sentences end.
function breaks() {
  if (B) return B;
  B = {};
  for (const [k, [names, list]] of Object.entries(JSON.parse(nat.text("breaks")))) {
    const from = [], to = [], kind = [], n = names.split(" "), cache = new Map(); let c = 0;
    for (const r of list.split(" ")) { const [where, v] = r.split("."), [d, more] = where.split("-"); c += parseInt(d, 36); from.push(c); if (more) c += parseInt(more, 36); to.push(c); kind.push(n[parseInt(v, 36) - 1]); }
    B[k] = (x) => {
      let v = cache.get(x);
      if (v !== undefined) return v;
      let a = 0, b = from.length - 1; v = "";
      while (a <= b) { const m = (a + b) >> 1; if (x < from[m]) b = m - 1; else if (x > to[m]) a = m + 1; else { v = kind[m]; break; } }
      if (k === "g" && v === "" && x >= 0xac00 && x <= 0xd7a3) v = (x - 0xac00) % 28 === 0 ? "LV" : "LVT";
      cache.set(x, v);
      return v;
    };
  }
  return B;
}
/// Where the letters of a text begin, as a person sees them.
function letterEnds(text) {
  const { g, e, i: indic } = breaks(), out = [0], n = text.length;
  let at = 0, before = "", flags = 0, picture = 0, join = 0;
  while (at < n) {
    const c = text.codePointAt(at), k = g(c), pic = k === "" && e(c) !== "", in_ = c < 0x300 ? "" : indic(c);
    if (at > 0) {
      let stay = false;
      if (before === "CR") stay = k === "LF";
      else if (before === "LF" || before === "Control" || k === "CR" || k === "LF" || k === "Control") stay = false;
      else if (before === "L" && (k === "L" || k === "V" || k === "LV" || k === "LVT")) stay = true;
      else if ((before === "LV" || before === "V") && (k === "V" || k === "T")) stay = true;
      else if ((before === "LVT" || before === "T") && k === "T") stay = true;
      else if (k === "Extend" || k === "ZWJ" || k === "SpacingMark" || before === "Prepend") stay = true;
      else if (join === 2 && in_ === "Consonant") stay = true;
      else if (before === "ZWJ" && picture === 2 && pic) stay = true;
      else if (before === "Regional_Indicator" && k === "Regional_Indicator" && flags % 2 === 1) stay = true;
      if (!stay) out.push(at);
    }
    flags = k === "Regional_Indicator" ? flags + 1 : 0;
    // A picture, what follows it, and what joins it to the next.
    picture = pic ? 1 : picture && k === "Extend" ? 1 : picture === 1 && k === "ZWJ" ? 2 : 0;
    // A consonant that is joined to the next one.
    join = in_ === "Consonant" ? 1 : join && in_ === "Linker" ? 2 : join && in_ === "Extend" ? join : 0;
    before = k;
    at += c > 0xffff ? 2 : 1;
  }
  return out;
}
const LETTER = new Set(["ALetter", "Hebrew_Letter"]), GLUE = new Set(["Extend", "Format", "ZWJ"]), SOUTH = /[\p{Script=Thai}\p{Script=Lao}\p{Script=Khmer}\p{Script=Myanmar}]/u, KANJI = /[\p{Unified_Ideograph}\p{Script=Hiragana}\p{Script=Katakana}々]/u;
/// Where words begin, and which of them are words.
function wordEnds(text) {
  const { w, e } = breaks(), at = [], kind = [], south = [];
  // Marks count as part of what is before them.
  for (let i = 0; i < text.length; ) {
    const c = text.codePointAt(i), k = w(c), last = kind[kind.length - 1];
    const s = SOUTH.test(String.fromCodePoint(c));
    if (GLUE.has(k) && kind.length && last !== "CR" && last !== "LF" && last !== "Newline") {
      if (k === "ZWJ") kind[kind.length - 1] = last.replace(/!$/, "") + "!"; else if (last.endsWith("!")) kind[kind.length - 1] = last.slice(0, -1);
      if (last === "WSegSpace") kind[kind.length - 1] = "Other";
    } else { at.push(i); kind.push(s ? "South" : k); south.push(s); }
    i += c > 0xffff ? 2 : 1;
  }
  const n = at.length, out = n ? [0] : [], is = [], K = (i) => (kind[i] ?? "").replace(/!$/, ""), mid = (k) => k === "MidLetter" || k === "MidNumLet" || k === "Single_Quote", num = (k) => k === "MidNum" || k === "MidNumLet" || k === "Single_Quote";
  let flags = 0;
  const word = (i) => { const k = K(i); return LETTER.has(k) || k === "Numeric" || k === "Katakana" || k === "South" || KANJI.test(String.fromCodePoint(text.codePointAt(at[i]))); };
  let any = n ? word(0) : false;
  for (let i = 1; i < n; i++) {
    const a = K(i - 1), b = K(i), c = K(i + 1), z = K(i - 2);
    if (a === "Regional_Indicator") flags++; else flags = 0;
    let stay = false;
    if (a === "CR" && b === "LF") stay = true;
    else if (/^(CR|LF|Newline)$/.test(a) || /^(CR|LF|Newline)$/.test(b)) stay = false;
    else if (kind[i - 1].endsWith("!") && e(text.codePointAt(at[i])) !== "") stay = true;
    else if (a === "WSegSpace" && b === "WSegSpace") stay = true;
    else if (LETTER.has(a) && LETTER.has(b)) stay = true;
    else if (LETTER.has(a) && mid(b) && LETTER.has(c)) stay = true;
    else if (LETTER.has(z) && mid(a) && LETTER.has(b)) stay = true;
    else if (a === "Hebrew_Letter" && b === "Single_Quote") stay = true;
    else if (a === "Hebrew_Letter" && b === "Double_Quote" && c === "Hebrew_Letter") stay = true;
    else if (z === "Hebrew_Letter" && a === "Double_Quote" && b === "Hebrew_Letter") stay = true;
    else if ((a === "Numeric" || LETTER.has(a)) && b === "Numeric") stay = true;
    else if (a === "Numeric" && LETTER.has(b)) stay = true;
    else if (z === "Numeric" && num(a) && b === "Numeric") stay = true;
    else if (a === "Numeric" && num(b) && c === "Numeric") stay = true;
    else if (a === "Katakana" && b === "Katakana") stay = true;
    else if ((LETTER.has(a) || a === "Numeric" || a === "Katakana" || a === "ExtendNumLet") && b === "ExtendNumLet") stay = true;
    else if (a === "ExtendNumLet" && (LETTER.has(b) || b === "Numeric" || b === "Katakana")) stay = true;
    else if (a === "Regional_Indicator" && b === "Regional_Indicator" && flags % 2 === 1) stay = true;
    // Writing without spaces between words is left as it is.
    else if (a === "South" && b === "South") stay = true;
    if (!stay) { is.push(any); out.push(at[i]); any = false; }
    any ||= word(i);
  }
  if (n) is.push(any);
  return [out, is];
}
/// Where sentences begin.
function sentenceEnds(text) {
  const { s } = breaks(), at = [], kind = [];
  for (let i = 0; i < text.length; ) {
    const c = text.codePointAt(i), k = s(c), last = kind[kind.length - 1];
    if (!((k === "Extend" || k === "Format") && kind.length && last !== "Sep" && last !== "CR" && last !== "LF")) { at.push(i); kind.push(k); }
    i += c > 0xffff ? 2 : 1;
  }
  const out = at.length ? [0] : [], end = (k) => k === "Sep" || k === "CR" || k === "LF";
  // How far the end of a sentence has come: its mark, what closes it, spaces.
  let state = 0, dot = false, beforeDot = "";
  for (let i = 0; i < at.length; i++) {
    const k = kind[i];
    if (i > 0) {
      let stop = false;
      if (kind[i - 1] === "CR" && k === "LF") stop = false;
      else if (end(kind[i - 1])) stop = true;
      else if (state > 0) {
        if (dot && state === 1 && kind[i - 1] === "ATerm" && k === "Numeric") stop = false;
        else if (dot && state === 1 && kind[i - 1] === "ATerm" && (beforeDot === "Upper" || beforeDot === "Lower") && k === "Upper") stop = false;
        else if (k === "SContinue" || k === "ATerm" || k === "STerm") stop = false;
        else if (state < 3 && k === "Close" && state === 1) stop = false;
        else if (k === "Sp" || end(k)) stop = false;
        else if (dot) { let j = i; while (j < at.length && !["OLetter", "Upper", "Lower", "Sep", "CR", "LF", "STerm", "ATerm"].includes(kind[j])) j++; stop = kind[j] !== "Lower"; } else stop = true;
      }
      if (stop) out.push(at[i]);
    }
    if (k === "ATerm" || k === "STerm") { state = 1; dot = k === "ATerm"; beforeDot = kind[i - 1] ?? ""; } else if (state === 1 && k === "Close") state = 1; else if (state > 0 && k === "Sp") state = 2; else if (state > 0 && end(k)) state = 0; else state = 0;
  }
  return out;
}
function cuts(s) {
  if (!s.cuts) { const g = s.of.granularity; if (g === "word") [s.cuts, s.words] = wordEnds(s.text); else s.cuts = g === "sentence" ? sentenceEnds(s.text) : letterEnds(s.text); }
  return s.cuts;
}
const segment = (s, i) => { const c = cuts(s), r = { segment: s.text.slice(c[i], c[i + 1] ?? s.text.length), index: c[i], input: s.text }; if (s.words) r.isWordLike = s.words[i]; return r; };
Object.assign(L, {
  "Segmenter"(l, o) {
    const wanted = list(l);
    if (o !== undefined && (o === null || (typeof o !== "object" && typeof o !== "function"))) wrong("The options are not an object");
    o ??= Object.create(null);
    matcher(o);
    const s = resolve(wanted, {}, [], {});
    s.granularity = option(o, "granularity", "string", ["grapheme", "word", "sentence"], "grapheme");
    return s;
  },
  "Segmenter.supportedLocalesOf": supported,
  "Segmenter.resolvedOptions": (s) => ({ locale: s.locale, granularity: s.granularity }),
  "Segmenter.segment": (s, text) => nat.make(nat.class.Segments, { of: s, text: String(text) }),
  "Segments.containing"(s, at) {
    at = Number(at); at = at !== at ? 0 : Math.trunc(at);
    if (at < 0 || at >= s.text.length) return undefined;
    const c = cuts(s); let a = 0, b = c.length - 1;
    while (a < b) { const m = (a + b + 1) >> 1; if (c[m] <= at) a = m; else b = m - 1; }
    return segment(s, a);
  },
  "Segments.iterator": (s) => nat.make(nat.class.SegmentIterator, { s, i: 0 }),
  "SegmentIterator.next": (x) => (x.i < (x.s.text.length ? cuts(x.s).length : 0) ? { value: segment(x.s, x.i++), done: false } : { value: undefined, done: true }),
});
return L; }
