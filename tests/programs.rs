//! Whole programs, run by `cjs`. What each must print is in the file beside
//! it, and was compared with what Node and Chrome print.

use std::path::Path;
use std::process::Command;

fn cjs(args: &[&str]) -> (String, String) {
    run(args, &[])
}

fn run(args: &[&str], settings: &[(&str, &str)]) -> (String, String) {
    let here = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/programs");
    let mut c = Command::new(env!("CARGO_BIN_EXE_cjs"));
    c.args(args)
        .current_dir(here)
        .envs(settings.iter().copied());
    let out = c.output().unwrap();
    let text = |b: &[u8]| String::from_utf8_lossy(b).replace("\r\n", "\n");
    (text(&out.stdout), text(&out.stderr))
}

fn check(name: &str, want: &str) {
    let (out, err) = cjs(&[name]);
    assert_eq!(out, want.replace("\r\n", "\n"), "{name}: {err}");
    assert_eq!(err, "", "{name}");
}

macro_rules! programs {
    ($($test:ident $file:literal;)*) => {
        $(#[test]
        fn $test() {
            check($file, include_str!(concat!("programs/", $file, ".out")));
        })*
    };
}

programs! {
    classes "classes.js";
    deep_expressions "deep-expressions.js";
    errors "errors.js";
    generators_and_promises "generators.js";
    old_regular_expressions "old-regexps.js";
    regular_expressions "regexps.js";
    webassembly_kernels "kernels.js";
    webassembly_vectors "vectors.js";
    webassembly_objects "objects.js";
    private_names "private-names.js";
    data_views "views.js";
    values_and_library "values.js";
    machine_code "machine-code.js";
    array_stores "array-stores.js";
    promise_species "promise-species.js";
    private_fields "private-fields.js";
    long_functions "long-function.js";
    modules "main.mjs";
    typescript "typed.ts";
    intl "intl.js";
    temporal "temporal.js";
    local_methods_and_calendars "locals.js";
}

#[test]
fn webassembly() {
    let (out, err) = cjs(&["fib.wasm", "fib", "20"]);
    assert_eq!((out.trim(), err.as_str()), ("6765", ""));
}

/// Random programs do the same with and without machine code.
#[test]
fn random_programs() {
    same_without_machine_code("random.js", &(1..=30).collect::<Vec<_>>());
}

/// The same for programs of many small functions that call one another.
#[test]
fn random_calls() {
    let mut seeds: Vec<u32> = (1..=30).collect();
    // Deep recursion, with functions done in place at the end of the stack.
    seeds.push(6189);
    same_without_machine_code("random-calls.js", &seeds);
}

fn same_without_machine_code(maker: &str, seeds: &[u32]) {
    let name = format!("coggg-js-{}-{maker}", std::process::id());
    let dir = std::env::temp_dir().join(name);
    std::fs::create_dir_all(&dir).unwrap();
    for seed in seeds {
        let (program, _) = cjs(&[maker, &seed.to_string()]);
        let file = dir.join(format!("{seed}.js"));
        std::fs::write(&file, program).unwrap();
        let file = file.to_str().unwrap();
        let with = cjs(&[file]);
        let without = run(&[file], &[("COGGG_JS_NO_JIT", "1")]);
        assert!(with == without, "{maker} {seed}");
        assert!(with.0.lines().count() >= 2, "{maker} {seed}: {}", with.1);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// And random regular expressions.
#[test]
fn random_expressions() {
    for seed in 1..=8 {
        let args = ["random-regexps.js", &seed.to_string()];
        let with = cjs(&args);
        let without = run(&args, &[("COGGG_JS_NO_JIT", "1")]);
        assert!(with == without, "random-regexps.js {seed}");
        assert!(with.0.lines().count() > 5000, "{seed}: {}", with.1);
    }
}
