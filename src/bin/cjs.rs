//! Run JavaScript, TypeScript and WebAssembly from the command line.

use coggg_js::cli::{describe, Files};
use coggg_js::heap::{Args, NativeFn};
use coggg_js::value::Value;
use coggg_js::vm::{Halt, Res, Vm};
use std::io::{BufRead, Write};

#[cfg(feature = "jit")]
#[global_allocator]
static MEMORY: coggg_js::alloc::Quick = coggg_js::alloc::Quick;

const HELP: &str = "CoGgg JS

  cjs FILE [ARGUMENTS]   run a file (.js, .mjs, .ts, .mts, .wasm)
  cjs -e TEXT            run some text and show its value
  cjs                    ask for lines and run each

  --module   the file is a module, whatever its name
  --shell    the program finds what tests for engines' shells use: load, read,
             readFile, print, printErr, quit, gc, loadString and runString
  --time     say how long it took
  --no-jit   interpret everything: no machine code
";

fn main() {
    let r = std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(run)
        .map(|t| t.join());
    std::process::exit(match r {
        Ok(Ok(code)) => code,
        _ => 70,
    });
}

fn run() -> i32 {
    coggg_js::stack::set_room(240 << 20);
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut flag = |name: &str| {
        let i = args
            .iter()
            .take_while(|a| a.starts_with("--"))
            .position(|a| a == name);
        i.map(|i| args.remove(i)).is_some()
    };
    let interpret = flag("--no-jit");
    if flag("--help") {
        print!("{HELP}");
        return 0;
    }
    if flag("--version") {
        println!("{}", env!("CARGO_PKG_VERSION"));
        return 0;
    }
    let (module, time) = (flag("--module"), flag("--time"));
    let shell = flag("--shell");
    let start = std::time::Instant::now();
    let mut vm = Vm::new();
    vm.set_host(Box::new(Files::default()));
    if interpret {
        vm.jit.turn_off();
    }
    let code = match args.first().map(String::as_str) {
        None => talk(&mut vm),
        Some("-e") => {
            let text = args.get(1).cloned().unwrap_or_default();
            let r = vm.run_script(&text, "");
            let ok = finish(&mut vm, r.as_ref().map(|_| ()).map_err(Clone::clone));
            if let (Ok(v), 0) = (r, ok) {
                if !v.is_undefined() {
                    println!("{}", vm.inspect(&v));
                }
            }
            ok
        }
        Some(file) => {
            vm.set_arguments(&args[1..]);
            if shell {
                add_shell(&mut vm);
            }
            let r = vm.run_file(file, module);
            finish(&mut vm, r)
        }
    };
    #[cfg(feature = "stats")]
    coggg_js::stats::show();
    if time {
        eprintln!("{:.1} ms", start.elapsed().as_secs_f64() * 1000.0);
    }
    code
}

/// What engines' own shells have, by the names in JavaScriptCore's.
fn add_shell(vm: &mut Vm) {
    let g = vm.global;
    for (name, f) in [
        ("load", load as NativeFn),
        ("loadString", load_string),
        ("read", read),
        ("readFile", read),
        ("print", print),
        ("printErr", print_err),
        ("quit", quit),
        ("gc", gc),
        ("runString", run_string),
    ] {
        vm.add_fn(g, name, 1, f);
    }
}

fn file(vm: &mut Vm, a: Args) -> Res<(String, Vec<u8>)> {
    let path = vm.arg(a, 0);
    let path = vm.to_text(&path)?;
    match std::fs::read(&path) {
        Ok(b) => Ok((path, b)),
        Err(e) => vm.type_error(&format!("Cannot read '{path}': {e}")),
    }
}

fn load(vm: &mut Vm, a: Args) -> Res<Value> {
    let (path, bytes) = file(vm, a)?;
    vm.run_script(&String::from_utf8_lossy(&bytes), &path)
}

fn load_string(vm: &mut Vm, a: Args) -> Res<Value> {
    let text = vm.arg(a, 0);
    let text = vm.to_text(&text)?;
    vm.run_script(&text, "")
}

/// A file as text, or as bytes with `"binary"`.
fn read(vm: &mut Vm, a: Args) -> Res<Value> {
    let (_, bytes) = file(vm, a)?;
    let how = vm.arg(a, 1);
    if !how.is_undefined() && vm.to_text(&how)? == "binary" {
        return vm.bytes_value(&bytes);
    }
    Ok(Value::from(String::from_utf8_lossy(&bytes).into_owned()))
}

fn joined(vm: &mut Vm, a: Args) -> Res<String> {
    let all = vm.args_from(a, 0);
    let all: Res<Vec<String>> = all.iter().map(|v| vm.to_text(v)).collect();
    Ok(all?.join(" "))
}

fn print(vm: &mut Vm, a: Args) -> Res<Value> {
    println!("{}", joined(vm, a)?);
    Ok(Value::Undefined)
}

fn print_err(vm: &mut Vm, a: Args) -> Res<Value> {
    eprintln!("{}", joined(vm, a)?);
    Ok(Value::Undefined)
}

fn quit(vm: &mut Vm, a: Args) -> Res<Value> {
    let _ = std::io::stdout().flush();
    std::process::exit(vm.arg(a, 0).num().unwrap_or(0.0) as i32)
}

fn gc(vm: &mut Vm, _: Args) -> Res<Value> {
    vm.collect();
    Ok(Value::Undefined)
}

/// Run a text in a world of its own; gives that world's `globalThis`.
fn run_string(vm: &mut Vm, a: Args) -> Res<Value> {
    let text = vm.arg(a, 0);
    let text = if text.is_undefined() {
        String::new()
    } else {
        vm.to_text(&text)?
    };
    let near = vm.global;
    let r = vm.new_realm();
    let far = vm.in_realm(r, |vm| {
        vm.set_host(Box::new(Files::default()));
        add_shell(vm);
        vm.global
    });
    vm.guard(far);
    for name in [
        "setTimeout",
        "setInterval",
        "clearTimeout",
        "clearInterval",
        "queueMicrotask",
    ] {
        let k = vm.atom(name);
        let v = vm.get(near, k)?;
        vm.put(far, k, v)?;
    }
    vm.in_realm(r, |vm| vm.run_script(&text, ""))?;
    Ok(far.into())
}

/// Do what is left to do, and show errors.
fn finish(vm: &mut Vm, r: Result<(), Halt>) -> i32 {
    let r = r.and_then(|_| vm.run_until_idle());
    if let Err(h) = r {
        eprintln!("{}", describe(vm, &h));
        return 1;
    }
    let left = vm.take_unhandled();
    for v in &left {
        eprintln!("Uncaught (in promise) {}", vm.inspect(v));
    }
    !left.is_empty() as i32
}

fn talk(vm: &mut Vm) -> i32 {
    let input = std::io::stdin();
    let mut lines = input.lock().lines();
    loop {
        print!("> ");
        let _ = std::io::stdout().flush();
        let Some(Ok(line)) = lines.next() else {
            println!();
            return 0;
        };
        match vm.run_script(&line, "") {
            Ok(v) => println!("{}", vm.inspect(&v)),
            Err(h) => println!("{}", describe(vm, &h)),
        }
        finish(vm, Ok(()));
    }
}
