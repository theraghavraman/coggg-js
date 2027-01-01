//! `Intl` and `Temporal`. What programs see is made here, from the list in
//! `intl/surface.txt`; what it does is written in JavaScript and loaded when
//! it is needed for the first time.
//!
//! An object of one of these classes is a [`Kind::Held`]: the number of its
//! class, and something the library keeps about it.

use super::*;
use crate::date;
use crate::inflate::Pack;
use crate::string::JsStr;
use std::sync::{Mutex, OnceLock};

const INTL: &str = concat!(
    include_str!("../intl/ids.js"),
    include_str!("../intl/numbers.js"),
    include_str!("../intl/names.js"),
    include_str!("../intl/calendars.js"),
    include_str!("../intl/zones.js"),
    include_str!("../intl/dates.js"),
    include_str!("../intl/sort.js"),
    include_str!("../intl/segments.js"),
);
const TEMPORAL: &str = concat!(
    "(nat) => {\n\"use strict\";\n",
    include_str!("../intl/calendars.js"),
    include_str!("../intl/zones.js"),
    include_str!("../intl/temporal.js"),
);

fn locales() -> &'static Pack {
    static P: OnceLock<Pack> = OnceLock::new();
    P.get_or_init(|| Pack::new(include_bytes!("../intl/locales.bin"), Some("en")))
}
fn others(name: &str) -> &'static Pack {
    static Z: OnceLock<Pack> = OnceLock::new();
    static B: OnceLock<Pack> = OnceLock::new();
    static O: OnceLock<Pack> = OnceLock::new();
    match name {
        "breaks" => B.get_or_init(|| Pack::new(include_bytes!("../intl/breaks.bin"), None)),
        "order" => O.get_or_init(|| Pack::new(include_bytes!("../intl/order.bin"), None)),
        _ => Z.get_or_init(|| Pack::new(include_bytes!("../intl/zones.bin"), None)),
    }
}

static LOCALE: Mutex<String> = Mutex::new(String::new());

/// The language to use where a program names none, like `hi-IN`.
pub fn set_locale(name: &str) {
    if let Ok(mut l) = LOCALE.lock() {
        *l = name.into();
    }
}

/// The language that a program asks for with `v`, or else the usual one, if
/// that can be told without looking anything up.
fn language(v: &Value) -> Option<String> {
    let name = match v.get() {
        V::Undefined => LOCALE.lock().ok()?.clone(),
        V::Str(s) => s.to_string(),
        _ => return None,
    };
    Some(if name.is_empty() {
        "en-US".into()
    } else {
        name
    })
}

/// Whether numbers and dates are to be written as in America.
pub fn is_american(v: &Value) -> bool {
    language(v).is_some_and(|l| l == "en" || l == "en-US")
}

/// The order of signs, digits and letters in most languages.
const ORDER: &[u8] = b" _-,;:!?.'\"()[]{}@*/\\&#%`^+<=>|~$0123456789aAbBcCdDeEfFgGhHiIjJkKlLmMnNoOpPqQrRsStTuUvVwWxXyYzZ";

/// Compare two texts of plain English letters where the language has nothing
/// of its own to say about them.
pub fn compare_plain(a: &JsStr, b: &JsStr, language_of: &Value) -> Option<i32> {
    use crate::string::Flat;
    const SAME: &str =
        " en hi bn ta te mr gu pa kn ml ur de fr es it pt nl ru uk bg ja ko zh id ms he el fa ";
    let l = language(language_of)?;
    if l.contains("-u-") || !SAME.contains(&format!(" {} ", l.split('-').next()?)) {
        return None;
    }
    static PLACES: OnceLock<[u8; 128]> = OnceLock::new();
    let places = PLACES.get_or_init(|| {
        let mut t = [0; 128];
        for (i, c) in ORDER.iter().enumerate() {
            // A capital letter is in the place of the small one.
            t[*c as usize] = i as u8 + 1 - c.is_ascii_uppercase() as u8;
        }
        t
    });
    let (a, b) = match (a.flat(), b.flat()) {
        (Flat::L(a), Flat::L(b)) => (a, b),
        _ => return None,
    };
    let place = |c: &u8| places.get(*c as usize).copied().unwrap_or(0);
    if a.iter().chain(b).any(|c| place(c) == 0) {
        return None;
    }
    let o = a.iter().map(place).cmp(b.iter().map(place));
    // Small letters come before capital ones.
    let o = o.then_with(|| b.cmp(a));
    Some(o as i32)
}

/// The language of a list, if letters are made large and small in a way of
/// their own there.
pub fn own_case(vm: &mut Vm, v: &Value) -> Res<Option<&'static str>> {
    let mut l = match ((v).get(), language(v)) {
        (V::Undefined, l) => l.unwrap_or_default(),
        (_, Some(l)) if l == "en" || l == "en-US" => l,
        _ => {
            let r = library(vm, "getCanonicalLocales", std::slice::from_ref(v))?;
            match (r.obj().and_then(|o| vm.heap.obj(o).elems.first().cloned()))
                .as_ref()
                .map(|v| v.get())
            {
                Some(V::Str(s)) => s.to_string(),
                _ => String::new(),
            }
        }
    };
    l.truncate(l.find('-').unwrap_or(l.len()));
    Ok(["tr", "az", "lt"].into_iter().find(|x| *x == l))
}

#[derive(Clone, Copy, PartialEq)]
enum How {
    /// A method or a getter, for objects of the class.
    Method,
    Getter,
    /// A function that looks at no receiver.
    Plain,
    /// A constructor, with and without `new`.
    New,
    Both,
}

struct Entry {
    /// `Class.name`, which is also what the library calls it.
    name: String,
    /// The number of the class.
    class: usize,
    how: How,
    length: u32,
    temporal: bool,
}

struct Class {
    name: String,
    iterator: bool,
    /// Just an object with functions.
    object: bool,
    temporal: bool,
}

struct Surface {
    classes: Vec<Class>,
    entries: Vec<Entry>,
}

fn surface() -> &'static Surface {
    static S: OnceLock<Surface> = OnceLock::new();
    S.get_or_init(|| {
        let mut s = Surface {
            classes: Vec::new(),
            entries: Vec::new(),
        };
        let mut temporal = false;
        for line in include_str!("../intl/surface.txt").lines() {
            let w: Vec<&str> = line.split(' ').collect();
            let number = |i: usize| w.get(i).and_then(|x| x.parse().ok()).unwrap_or(0);
            let class = s.classes.len().wrapping_sub(1);
            let mut add = |name: String, class: usize, how: How, length: u32| {
                s.entries.push(Entry {
                    name,
                    class,
                    how,
                    length,
                    temporal,
                });
            };
            match w[0] {
                "Intl" => {}
                "Temporal" => temporal = true,
                "." => add(w[1].into(), usize::MAX, How::Plain, number(2)),
                "static" => {
                    let c = &s.classes[class].name;
                    add(format!("{c}.{}", w[1]), class, How::Plain, number(2));
                }
                "get" => {
                    for n in &w[1..] {
                        let c = &s.classes[class].name;
                        add(format!("{c}.{n}"), class, How::Getter, 0);
                    }
                }
                n if n.starts_with(|c: char| c.is_ascii_uppercase()) => {
                    let has = |x: &str| w[1..].contains(&x);
                    if !has("hidden") && !has("object") {
                        let how = if has("new") { How::New } else { How::Both };
                        add(n.into(), class.wrapping_add(1), how, number(1));
                    }
                    s.classes.push(Class {
                        name: n.into(),
                        iterator: has("iterator"),
                        object: has("object"),
                        temporal,
                    });
                }
                n => {
                    let c = &s.classes[class];
                    let how = if c.object { How::Plain } else { How::Method };
                    add(format!("{}.{n}", c.name), class, how, number(1));
                }
            }
        }
        s
    })
}

pub fn setup(vm: &mut Vm) {
    let s = surface();
    let intl = vm.new_object();
    let temporal = vm.new_object();
    vm.tag(intl, "Intl");
    vm.tag(temporal, "Temporal");
    let g = vm.global;
    for (name, o) in [("Intl", intl), ("Temporal", temporal)] {
        let k = vm.atom(name);
        vm.def(g, k, o, WC);
    }
    let space = |c: &Class| if c.temporal { temporal } else { intl };
    let mut protos = Vec::new();
    for c in &s.classes {
        let p = if c.iterator {
            let up = vm.heap.proto(P::Iterator);
            vm.heap.alloc(Some(up), Kind::Ordinary)
        } else {
            vm.new_object()
        };
        vm.guard(p);
        let tag = match c.name.as_str() {
            "SegmentIterator" => "Segmenter String Iterator".into(),
            n if c.temporal => format!("Temporal.{n}"),
            n => format!("Intl.{n}"),
        };
        if c.name != "Segments" {
            vm.tag(p, &tag);
        }
        if c.object {
            let k = vm.atom(&c.name);
            vm.def(space(c), k, p, WC);
        }
        protos.push(p);
    }
    let mut makers = vec![None; s.classes.len()];
    for (i, e) in s.entries.iter().enumerate() {
        let short = e.name.rsplit('.').next().unwrap_or_default();
        let shown = match e.how {
            How::Getter => format!("get {short}"),
            _ if short == "iterator" => "[Symbol.iterator]".into(),
            _ => short.into(),
        };
        let a = vm.atom(&shown);
        let f = vm.native(a, e.length, run, vec![Value::Num(i as f64)]);
        let k = vm.atom(short);
        let maker = |c: usize| -> Option<ObjId> { makers.get(c).copied().flatten() };
        match e.how {
            How::New | How::Both => {
                vm.heap.obj_mut(f).flags |= flag::CONSTRUCTOR;
                let p = protos[e.class];
                vm.def(f, n::PROTOTYPE, p, 0);
                vm.def(p, n::CONSTRUCTOR, f, WC);
                vm.def(space(&s.classes[e.class]), k, f, WC);
                makers[e.class] = Some(f);
            }
            How::Getter => {
                let v = Accessor {
                    get: Some(f),
                    set: None,
                };
                vm.def(protos[e.class], k, Value::Accessor(Rc::new(v)), C | ACC);
            }
            How::Plain => {
                let o = match e.class {
                    usize::MAX => intl,
                    c => maker(c).unwrap_or(protos[c]),
                };
                vm.def(o, k, f, WC);
            }
            How::Method if short == "iterator" => vm.def(protos[e.class], sym::ITERATOR, f, WC),
            How::Method => vm.def(protos[e.class], k, f, WC),
        }
    }
    let all = protos.into_iter().map(Value::Obj).collect();
    let all = Value::Obj(vm.new_array(all));
    vm.internal.insert("classes", all);
}

/// Any function of the two: it asks the library.
fn run(vm: &mut Vm, a: Args) -> Res<Value> {
    let V::Num(i) = (vm.data(a, 0)).get() else {
        return Ok(Value::Undefined);
    };
    let e = &surface().entries[i as usize];
    let mut args = Vec::with_capacity(a.n + 1);
    if let How::Method | How::Getter = e.how {
        let this = vm.this(a);
        match held(vm, &this) {
            Some((c, v)) if c as usize == e.class => args.push(v),
            _ => {
                let space = if e.temporal { "Temporal" } else { "Intl" };
                let name = e.name.replacen('.', ".prototype.", 1);
                return vm.wrong_this(a, &format!("{space}.{name}"));
            }
        }
    }
    args.extend((0..a.n).map(|i| vm.arg(a, i)));
    let mut proto = None;
    if let How::New | How::Both = e.how {
        let target = match a.target {
            Some(t) => t,
            None if e.how == How::Both => vm.callee(a),
            None => return vm.needs_new(&format!("Intl.{}", e.name)),
        };
        let p = vm.get(target, n::PROTOTYPE)?;
        proto = Some(match p.get() {
            V::Obj(p) => p,
            _ => {
                let realm = vm.realm_of(target);
                vm.in_realm(realm, |vm| class_proto(vm, e.class))
            }
        });
    }
    let r = ask(vm, e.temporal, Some(i as usize), "", &args)?;
    match proto {
        None => Ok(r),
        Some(p) => {
            let held = Kind::Held(Box::new((e.class as u32, r)));
            Ok(Value::Obj(vm.heap.alloc(Some(p), held)))
        }
    }
}

fn held(vm: &Vm, v: &Value) -> Option<(u32, Value)> {
    match &vm.heap.obj(v.obj()?).kind {
        Kind::Held(h) => Some((h.0, h.1.clone())),
        _ => None,
    }
}

fn class_proto(vm: &mut Vm, class: usize) -> ObjId {
    let all = vm.internal.get("classes").and_then(|v| v.obj());
    let p = all.and_then(|a| vm.heap.obj(a).elems.get(class)?.obj());
    p.unwrap_or_else(|| vm.heap.proto(P::Object))
}

/// Call a function of the library: one that programs see, by its number, or
/// one for the engine, by its name.
fn ask(vm: &mut Vm, temporal: bool, i: Option<usize>, name: &str, args: &[Value]) -> Res<Value> {
    let (lib, list, text) = match temporal {
        false => ("intl", "intl functions", INTL),
        true => ("temporal", "temporal functions", TEMPORAL),
    };
    if !vm.internal.contains_key(list) {
        load(vm, lib, list, text)?;
    }
    let f = match i {
        Some(i) => {
            let all = vm.internal.get(list).and_then(|v| v.obj());
            all.and_then(|a| vm.heap.obj(a).elems.get(i).cloned())
        }
        None => {
            let all = vm.internal.get(lib).and_then(|v| v.obj());
            let k = vm.atom(name);
            match all {
                Some(o) => Some(vm.get(o, k)?),
                None => None,
            }
        }
    };
    let f = f.unwrap_or_default();
    vm.call(&f, &Value::Undefined, args)
}

/// Something of `Intl` that methods of other objects need.
pub fn library(vm: &mut Vm, name: &str, args: &[Value]) -> Res<Value> {
    ask(vm, false, None, name, args)
}

fn load(vm: &mut Vm, lib: &'static str, list: &'static str, text: &str) -> Res<()> {
    // For work on the library itself.
    #[cfg(feature = "stats")]
    let text = &match std::env::var("CJS_INTL") {
        Ok(dir) => {
            let read = |f: &str| std::fs::read_to_string(format!("{dir}/{f}.js")).unwrap();
            match lib {
                "intl" => "ids numbers names calendars zones dates sort segments"
                    .split(' ')
                    .map(read)
                    .collect(),
                _ => format!(
                    "(nat) => {{\n\"use strict\";\n{}{}{}",
                    read("calendars"),
                    read("zones"),
                    read("temporal")
                ),
            }
        }
        Err(_) => text.to_string(),
    };
    let nat = vm.new_object();
    vm.guard(nat);
    vm.add_fns(nat, NATIVES);
    let classes = vm.new_object();
    let k = vm.atom("class");
    vm.def(nat, k, classes, WEC);
    for (i, c) in surface().classes.iter().enumerate() {
        let k = vm.atom(&c.name);
        vm.def(classes, k, i, WEC);
    }
    let all = vm.internal_fn(lib, text, &[Value::Obj(nat)])?;
    let V::Obj(all) = all.get() else {
        return vm.type_error("The library is broken");
    };
    let mut fns = Vec::new();
    for e in &surface().entries {
        let k = vm.atom(&e.name);
        fns.push(vm.get(all, k)?);
    }
    let fns = Value::Obj(vm.new_array(fns));
    vm.internal.insert(list, fns);
    Ok(())
}

fn string(vm: &mut Vm, a: Args, i: usize) -> Res<String> {
    let v = vm.arg(a, i);
    Ok(vm.to_str(&v)?.to_rust())
}
fn number(vm: &mut Vm, a: Args, i: usize) -> f64 {
    match (vm.arg(a, i)).get() {
        V::Num(x) => x,
        _ => f64::NAN,
    }
}

/// What the library can ask of the engine.
const NATIVES: Methods = &[
    // A text about a language or another subject.
    ("text", 1, |vm, a| {
        let name = string(vm, a, 0)?;
        let t = match name.as_str() {
            "breaks" | "order" | "names" => others(&name).get(&name),
            _ => locales().get(&name),
        };
        Ok(match t {
            Some(t) => JsStr::from(&*String::from_utf8_lossy(&t)).into(),
            None => Value::Undefined,
        })
    }),
    // An object of a class, and what is held by one.
    ("make", 2, |vm, a| {
        let class = number(vm, a, 0) as u32;
        let p = class_proto(vm, class as usize);
        let v = vm.arg(a, 1);
        let k = Kind::Held(Box::new((class, v)));
        Ok(Value::Obj(vm.heap.alloc(Some(p), k)))
    }),
    ("state", 1, |vm, a| {
        let v = vm.arg(a, 0);
        Ok(match held(vm, &v) {
            Some((c, v)) => Value::Obj(vm.new_array(vec![Value::Num(c as f64), v])),
            None => Value::Undefined,
        })
    }),
    // A function that looks like one of the engine's.
    ("fn", 3, |vm, a| {
        let (f, name) = (vm.arg(a, 0), string(vm, a, 1)?);
        let (name, n) = (vm.atom(&name), number(vm, a, 2) as u32);
        let f = vm.native(
            name,
            n,
            |vm, a| {
                let f = vm.data(a, 0);
                let args: Vec<Value> = (0..a.n).map(|i| vm.arg(a, i)).collect();
                vm.call(&f, &Value::Undefined, &args)
            },
            vec![f],
        );
        Ok(Value::Obj(f))
    }),
    // Something of `Intl`, for `Temporal`.
    ("intl", 1, |vm, a| {
        let name = string(vm, a, 0)?;
        let args: Vec<Value> = (1..a.n).map(|i| vm.arg(a, i)).collect();
        library(vm, &name, &args)
    }),
    // The time in a `Date`.
    ("time", 1, |vm, a| {
        let v = vm.arg(a, 0);
        Ok(match v.obj().map(|o| &vm.heap.obj(o).kind) {
            Some(Kind::Date(t)) => Value::Num(*t),
            _ => Value::Undefined,
        })
    }),
    ("now", 0, |vm, _| {
        Ok(Value::Num(vm.with_host(|h, _| h.now()).floor()))
    }),
    ("locale", 0, |_, _| {
        let l = LOCALE.lock().map(|l| l.clone()).unwrap_or_default();
        Ok(if l.is_empty() {
            "en-US".into()
        } else {
            l.into()
        })
    }),
    ("zone", 0, |vm, _| {
        Ok(match vm.with_host(|h, _| h.zone_name()) {
            Some(n) => n.into(),
            None => Value::Undefined,
        })
    }),
    // Minutes local time is ahead, for a system that doesn't name its zone.
    ("offset", 1, |vm, a| {
        let t = number(vm, a, 0);
        Ok(vm.with_host(|h, _| h.offset_minutes(t, false)).into())
    }),
    // Seconds ahead of UTC in a zone, by its number.
    ("ahead", 2, |vm, a| {
        let (z, t) = (number(vm, a, 0), number(vm, a, 1));
        Ok(match zone(z as usize) {
            Some(z) => Value::Num(z.at(t as i64) as f64),
            None => Value::Undefined,
        })
    }),
    ("summer", 2, |vm, a| {
        let (z, t) = (number(vm, a, 0), number(vm, a, 1));
        Ok(zone(z as usize)
            .is_some_and(|z| z.is_summer(t as i64))
            .into())
    }),
    // When that changes next, or changed last.
    ("change", 3, |vm, a| {
        let (z, t) = (number(vm, a, 0), number(vm, a, 1));
        let forward = number(vm, a, 2) > 0.0;
        let c = zone(z as usize).and_then(|z| z.change(t as i64, forward));
        Ok(c.map_or(Value::Undefined, |c| Value::Num(c as f64)))
    }),
];

/// The rules of a time zone.
fn zone(i: usize) -> Option<&'static date::Zone> {
    static ALL: OnceLock<Vec<OnceLock<Option<date::Zone>>>> = OnceLock::new();
    static TEXT: OnceLock<(Vec<u8>, Vec<usize>)> = OnceLock::new();
    let (text, starts) = TEXT.get_or_init(|| {
        let text = others("zones").get("zones").unwrap_or_default();
        let (mut at, mut starts) = (0, vec![0]);
        while let Some(n) = text.get(at..at + 4) {
            at += 4 + u32::from_le_bytes([n[0], n[1], n[2], n[3]]) as usize;
            starts.push(at);
        }
        (text, starts)
    });
    let all = ALL.get_or_init(|| starts.iter().map(|_| OnceLock::new()).collect());
    let one = all.get(i)?;
    one.get_or_init(|| date::zone_from(text.get(starts[i] + 4..*starts.get(i + 1)?)?))
        .as_ref()
}

impl Vm {
    fn tag(&mut self, o: ObjId, tag: &str) {
        let tag = JsStr::from(tag);
        self.def(o, sym::TO_STRING_TAG, tag, C);
    }
}
