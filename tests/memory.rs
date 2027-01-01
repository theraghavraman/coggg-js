//! Memory that programs no longer use is given back in time, also what
//! doesn't show in the sizes of their objects.

use coggg_js::heap::Obj;
use coggg_js::value::Value;
use coggg_js::vm::Vm;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

static USED: AtomicUsize = AtomicUsize::new(0);
static MOST: AtomicUsize = AtomicUsize::new(0);

struct Counting;

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let now = USED.fetch_add(l.size(), Ordering::Relaxed) + l.size();
        MOST.fetch_max(now, Ordering::Relaxed);
        System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        USED.fetch_sub(l.size(), Ordering::Relaxed);
        System.dealloc(p, l)
    }
}

#[global_allocator]
static MEMORY: Counting = Counting;

/// One test at a time: they count for the whole program.
static TURN: Mutex<()> = Mutex::new(());

/// A function that nobody calls is only its text, until somebody does.
#[test]
fn large_functions_that_wait() {
    let _turn = TURN.lock();
    let mut vm = Vm::new();
    MOST.store(0, Ordering::Relaxed);
    let begun = USED.load(Ordering::Relaxed);
    let program = "let all = ''; for (let i = 0; i < 5000; i++) all += `function f${i}(a, b) { return a * ${i} + b.length + outer; }\\n`;
         const outer = 1;
         for (let i = 0; i < 100; i++) (0, eval)(`const own${i} = ${i}; function test${i}(x = 1) { 'use strict'; ${all}; return [f7(2, 'ab'), own${i}, x, this === undefined, f${i}.name]; }`);
         [test0(), test57(5), test99()].join()";
    let v = vm.run_script(
        &program.replace("(x = 1) { 'use strict';", "(x) { "),
        "test.js",
    );
    let v = v.unwrap_or_else(|_| panic!("the script failed"));
    assert_eq!(
        vm.inspect(&v),
        "'17,0,,false,f0,17,57,5,false,f57,17,99,,false,f99'"
    );
    let most = MOST.load(Ordering::Relaxed).saturating_sub(begun);
    assert!(most < 250 << 20, "{} MB", most >> 20);
}

/// A function that runs keeps its machine code, also one that has several
/// versions of it and that nobody else has.
#[test]
fn a_function_that_runs_keeps_its_machine_code() {
    let _turn = TURN.lock();
    let mut vm = Vm::new();
    let program = "const out = new Set();
        for (let k = 0; k < 40; k++) out.add(new Function('n', `let s = 0, all = [];
            for (let i = 0; i < n; i++) {
              const at = (i >> 13) % 5;
              const v = at === 0 ? i : at === 1 ? i + 0.5 : at === 2 ? 't' + i : at === 3 ? { length: 3 } : [i];
              s += typeof v === 'number' ? v : v.length;
              all.push([v, s]);
              if (all.length > 2000) all = [];
            }
            return s;`)(100000));
        [...out].join()";
    let v = vm.run_script(program, "test.js");
    let v = v.unwrap_or_else(|_| panic!("the script failed"));
    assert_eq!(vm.inspect(&v), "'2416080832'");
}

/// Machine code of functions that call each other, or themselves, goes with
/// them.
#[test]
fn functions_that_call_each_other() {
    let _turn = TURN.lock();
    let used = || USED.load(Ordering::Relaxed);
    drop(Vm::new());
    let begun = used();
    let mut vm = Vm::new();
    let mut round = |n: usize| {
        let program = format!(
            "for (let i = 0; i < {n}; i++) (0, eval)(`(() => {{
                 const even = (n) => n === 0 || odd(n - 1), odd = (n) => n !== 0 && even(n - 1);
                 const down = (n) => n > 0 ? down(n - 1) : even(20);
                 for (let k = 0; k < 3000; k++) down(k % 20);
                 return '${{'x'.repeat(1e6)}}';
             }})()`); 0"
        );
        let r = vm.run_script(&program, "test.js");
        assert!(r.is_ok(), "the script failed");
        vm.collect();
        used()
    };
    let before = round(5);
    let after = round(40);
    let more = after.saturating_sub(before);
    assert!(more < 8 << 20, "{} MB more", more >> 20);
    // And with the engine.
    drop(vm);
    let left = used().saturating_sub(begun);
    assert!(left < 2 << 20, "{} KB left", left >> 10);
}

/// Machine code stays while it runs, also after an older version of it.
#[test]
fn functions_that_run_while_memory_is_collected() {
    let _turn = TURN.lock();
    let mut vm = Vm::new();
    let g = vm.global;
    vm.add_fn(g, "gc", 0, |vm, _| {
        vm.collect();
        Ok(Value::Undefined)
    });
    // Each is made anew, so that no code is left but that which runs.
    let program = "let n = 0;
         const make = () => {
             const f = (o, d) => {
                 let t = 0;
                 for (let i = 0; i < 200; i++) t += o.x;
                 if (d > 0) t += f(d % 3 ? { x: 1 } : { q: d, x: 1.5 }, d - 1);
                 else gc();
                 for (let i = 0; i < 200; i++) t += o.x;
                 return t;
             };
             return f;
         };
         for (let k = 0; k < 60; k++) {
             const f = make();
             for (let i = 0; i < 30; i++) n += f({ x: 1 }, 40);
         }
         n";
    let v = vm.run_script(program, "test.js");
    assert!(v.is_ok_and(|v| vm.inspect(&v) == "34200000"));
}

/// Places for objects are kept, but not all with room for their values.
#[test]
fn after_a_great_many_objects() {
    let _turn = TURN.lock();
    let used = || USED.load(Ordering::Relaxed);
    let mut vm = Vm::new();
    let begun = used();
    let program = "let all = []; for (let i = 0; i < 1e6; i++) all.push({ a: i, b: i, c: [i] });
         let last = { a: 1 }; all.length + last.a";
    let r = vm.run_script(program, "test.js");
    assert!(r.is_ok_and(|v| vm.inspect(&v) == "1000001"));
    let most = used() - begun;
    let r = vm.run_script("all = 0; last.a", "test.js");
    assert!(r.is_ok());
    vm.collect();
    let left = used().saturating_sub(begun);
    // The places themselves stay, with room inside for a few properties each
    // (see `slots.rs`); what they held besides is gone: the arrays' elements,
    // and properties kept elsewhere.
    let places = vm.heap.objs.capacity() * std::mem::size_of::<Obj>();
    assert!(
        left < places + places / 16,
        "{} MB left, {} MB of places, {} MB at most",
        left >> 20,
        places >> 20,
        most >> 20
    );
    // They can be used again.
    let r = vm.run_script(program.replace("let ", "").as_str(), "test.js");
    assert!(r.is_ok_and(|v| vm.inspect(&v) == "1000001"));
}

/// A host that counts all of the memory helps to see what objects have besides
/// themselves.
#[test]
fn what_the_host_counts() {
    let _turn = TURN.lock();
    let used = || USED.load(Ordering::Relaxed);
    let mut vm = Vm::new();
    vm.limits.memory = Some((used, used() + (2 << 30)));
    MOST.store(0, Ordering::Relaxed);
    let begun = used();
    let program = "const large = new Uint8Array(200e6), some = [], filler = [];
         for (let i = 0; i < 4000; i++) {
             const own = { text: 'ab'.repeat(50000) + i };
             own.text.charCodeAt(5);
             some[i % 40] = own;
             for (let k = 0; k < 3000; k++) filler[k] = { k };
         }
         some.length + large[0]";
    let v = vm.run_script(program, "test.js");
    let v = v.unwrap_or_else(|_| panic!("the script failed"));
    assert_eq!(vm.inspect(&v), "40");
    let most = MOST.load(Ordering::Relaxed).saturating_sub(begun);
    assert!(most < 370 << 20, "{} MB", most >> 20);
}

#[test]
fn programs_that_are_read_again_and_again() {
    let _turn = TURN.lock();
    for code in ["(0, eval)(text)", "new Function(text)()"] {
        let mut vm = Vm::new();
        MOST.store(0, Ordering::Relaxed);
        let begun = USED.load(Ordering::Relaxed);
        let program = format!(
            "let all = ''; for (let i = 0; i < 5000; i++) all += `function f${{i}}(a, b) {{ return a * ${{i}} + b.length; }}\n`;
             for (let i = 0; i < 100; i++) {{ const text = `g = () => {{ ${{all}} return ${{i}}; }}`; {code}; }}
             g()"
        );
        let v = vm.run_script(&program, "test.js");
        let v = v.unwrap_or_else(|_| panic!("the script failed"));
        assert_eq!(vm.inspect(&v), "99");
        let most = MOST.load(Ordering::Relaxed).saturating_sub(begun);
        assert!(most < 150 << 20, "{code}: {} MB", most >> 20);
    }
}

/// Machine code that called a function remembers it, to know when it is
/// gone. When it is gone and the places for objects behind the last one in
/// use are given back, that must not look for it among them.
#[test]
fn functions_called_from_machine_code_may_be_gone_with_their_places() {
    let _turn = TURN.lock();
    let mut vm = Vm::new();
    // `g` is made first and `f` last, behind many others: when `f` and those
    // are gone, `f`'s place is behind all that are left, and given back,
    // while `g`'s machine code still has `f` as the function it calls.
    let program = r#"
        var g = function (n) { var s = 0; for (var i = 0; i < n; i++) s = f(s); return s; };
        var many = [];
        for (var i = 0; i < 300000; i++) many.push({ i: i });
        var f = function (x) { for (var k = 0; k < 1; k++) x = x + 1; return x; };
        var a = 0;
        for (var j = 0; j < 50; j++) a += g(2000);
        a
    "#;
    let v = vm.run_script(program, "test.js");
    assert_eq!(v.ok().and_then(|v| v.num()), Some(100000.0));
    let r = vm.run_script("many = f = null; 0", "test.js");
    assert!(r.is_ok());
    let before = vm.heap.objs.len();
    vm.collect();
    vm.collect();
    assert!(vm.heap.objs.len() < before / 2, "places were given back");
    let r = vm.run_script("var f = function (x) { return x + 2; }; g(10)", "test.js");
    assert_eq!(r.ok().and_then(|v| v.num()), Some(20.0));
}
