#!/usr/bin/env python3
"""Run the official suites of JavaScript and WebAssembly and keep the score.

    scripts/conformance.py            run both and compare with what is recorded
    scripts/conformance.py --update   write the results down, for a release

The suites are fetched once, at the commits in tests/suites/versions.txt, into
target/suites. `wasm-tools` has to be on the PATH, in the version named there:

    cargo install wasm-tools --locked --version VERSION

The run fails when something goes wrong that tests/suites/known-failures.txt
doesn't have. --update writes that file and CONFORMANCE.md.
"""

import argparse
import collections
import os
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
HERE = ROOT / "tests" / "suites"
KNOWN = HERE / "known-failures.txt"
REPORT = ROOT / "CONFORMANCE.md"
WORK = ROOT / "target" / "suites"

AREAS = {
    "language": "The language",
    "built-ins": "The library",
    "built-ins/Temporal": "`Temporal`",
    "annexB": "Old habits of the web (annex B)",
    "intl402": "`Intl`",
    "intl402/Temporal": "`Temporal` with `Intl`",
}


def versions():
    found = {}
    for line in (HERE / "versions.txt").read_text().splitlines():
        parts = line.split("#")[0].split()
        if parts:
            found[parts[0]] = parts[1:]
    return found


def output(*args, cwd=ROOT):
    return subprocess.run(args, cwd=cwd, check=True, text=True, encoding="utf-8",
                          stdout=subprocess.PIPE).stdout


def fetch(name, source, commit):
    """The suite at exactly that commit."""
    folder = WORK / name
    if not (folder / ".git").exists():
        folder.mkdir(parents=True, exist_ok=True)
        output("git", "init", "-q", cwd=folder)
        output("git", "remote", "add", "origin", source, cwd=folder)
    head = subprocess.run(["git", "rev-parse", "-q", "--verify", "HEAD"], cwd=folder, text=True,
                          stdout=subprocess.PIPE).stdout.strip()
    if head != commit:
        output("git", "fetch", "-q", "--depth", "1", "origin", commit, cwd=folder)
        output("git", "checkout", "-q", "-f", "FETCH_HEAD", cwd=folder)
    return folder


def score(text):
    m = re.search(r"^(\d+) right, (\d+) wrong.*?, (\d+) left out$", text, re.M)
    if not m:
        raise SystemExit("the suite's program didn't get to its end")
    return [int(n) for n in m.groups()]


def test262(program, folder):
    text = output(str(program), str(folder))
    areas = {a: [0, 0, 0] for a in AREAS}
    for m in re.finditer(r"^ *(\d+) right +(\d+) wrong +(\d+) left out  (\S+)$", text, re.M):
        parts = m[4].split("/")
        area = "/".join(parts[:2]) if parts[1:2] == ["Temporal"] else parts[0]
        for i in range(3):
            areas[area][i] += int(m[i + 1])
    wrong = re.findall(r"^WRONG (\S+?)( \(strict\))?: ", text, re.M)
    left_out = collections.Counter(re.findall(r"^LEFT OUT \S+: (.+)$", text, re.M))
    total = score(text)
    assert total == [sum(a[i] for a in areas.values()) for i in range(3)]
    assert len(wrong) == total[1] and sum(left_out.values()) == total[2]
    return total, areas, {f"test262 {f}{strict}" for f, strict in wrong}, left_out


def wasm(program, folder, version):
    said = output("wasm-tools", "--version").split()[1]
    if said != version:
        raise SystemExit(f"wasm-tools is {said}, not {version}")
    made = WORK / f"wasm-json-{version}"
    files = sorted(folder.glob("*.wast"))
    for f in files:
        to = made / f.stem
        if not (to / "t.json").exists():
            to.mkdir(parents=True, exist_ok=True)
            output("wasm-tools", "json-from-wast", str(f), "-o", str(to / "part.json"),
                   "--wasm-dir", str(to))
            (to / "part.json").rename(to / "t.json")
    text = output(str(program), str(made))
    wrong = re.findall(r"^WRONG (\S+ \S+): ", text, re.M)
    return score(text), len(files), {f"wasm {w}" for w in wrong}


def share(right, wrong):
    """Never rounded up: 100 % is only what has nothing wrong."""
    return f"{int(10000 * right / max(right + wrong, 1)) / 100:.2f} %"


def release(engine):
    return f"[**{engine}**](https://github.com/theraghavraman/coggg-js/tree/v{engine})"


def report(engine, pins, js, wa):
    total, areas, wrong, left_out = js
    (w_right, w_wrong, w_out), w_files, _ = wa
    files = len({w.split()[1] for w in wrong})
    lines = [
        "# The official suites",
        "",
        "<!-- Written by scripts/conformance.py --update -->",
        "",
        f"Engine: {release(engine)}, on x86-64 Linux, with machine code. Every number here is from",
        "this version; what fails is listed in",
        "[tests/suites/known-failures.txt](tests/suites/known-failures.txt).",
        "",
        "| Suite | Commit | Right | Wrong | Share | Left out |",
        "|---|---|--:|--:|--:|--:|",
        f"| [test262]({pins['test262'][0]}) | [`{pins['test262'][1][:10]}`]"
        f"({pins['test262'][0]}/tree/{pins['test262'][1]}) | {total[0]:,} | {total[1]:,} | "
        f"{share(*total[:2])} | {total[2]:,} files |",
        f"| [WebAssembly]({pins['wasm'][0]}) | [`{pins['wasm'][1][:10]}`]"
        f"({pins['wasm'][0]}/tree/{pins['wasm'][1]}) | {w_right:,} | {w_wrong:,} | "
        f"{share(w_right, w_wrong)} | {w_out:,} checks |",
        "",
        "## JavaScript (test262)",
        "",
        "A file counts twice when it is to be run in strict mode as well, and once when it is",
        f"left out. The {total[1]:,} runs that go wrong are of {files:,} files.",
        "",
        "| Part | Right | Wrong | Share | Files left out |",
        "|---|--:|--:|--:|--:|",
    ]
    for a, name in AREAS.items():
        right, bad, out = areas[a]
        lines.append(f"| {name} (`{a}`) | {right:,} | {bad:,} | {share(right, bad)} | {out:,} |")
    lines += [
        "",
        "Left out, by the first reason that applies (the list is at the top of",
        "`src/bin/test262.rs`). The folders `test/staging` and `test/harness` aren't run at",
        "all and aren't counted.",
        "",
        "| Needs | Files |",
        "|---|--:|",
    ]
    lines += [f"| {why} | {n:,} |" for why, n in sorted(left_out.items(), key=lambda x: (-x[1], x[0]))]
    lines += [
        "",
        "## WebAssembly",
        "",
        f"The {w_files} files at the top of the suite, made into binary modules by wasm-tools",
        f"{pins['wasm-tools'][0]}. Left out:",
        "",
        f"- {w_out:,} checks that a module in the text format is refused: the engine reads the",
        "  binary format only. Up to 0.5.0 `wasmspec` counted these as right without trying them.",
        "- The folder `proposals`, which isn't part of the standard yet. It isn't counted.",
        "",
    ]
    return "\n".join(lines)


def main():
    p = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    p.add_argument("--update", action="store_true",
                   help="write CONFORMANCE.md and tests/suites/known-failures.txt")
    args = p.parse_args()

    pins = versions()
    engine = re.search(r'^version = "(.+)"$', (ROOT / "Cargo.toml").read_text(), re.M)[1]
    output("cargo", "build", "--release", "--locked", "--bin", "test262", "--bin", "wasmspec")
    programs = ROOT / "target" / "release"
    end = ".exe" if os.name == "nt" else ""
    js = test262(programs / f"test262{end}", fetch("test262", *pins["test262"]))
    wa = wasm(programs / f"wasmspec{end}", fetch("wasm", *pins["wasm"]), pins["wasm-tools"][0])
    text = report(engine, pins, js, wa)
    print(text)
    if os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as f:
            f.write(text)

    wrong = js[2] | wa[2]
    if args.update:
        KNOWN.write_text("".join(f"{w}\n" for w in sorted(wrong)), encoding="utf-8")
        REPORT.write_text(text, encoding="utf-8")
        return
    known = set(KNOWN.read_text(encoding="utf-8").splitlines())
    for w in sorted(known - wrong):
        print(f"now right: {w}")
    for w in sorted(wrong - known):
        print(f"NEWLY WRONG: {w}")
    if known - wrong:
        print("Run scripts/conformance.py --update to write this down.")
    if f"Engine: {release(engine)}," not in REPORT.read_text(encoding="utf-8"):
        sys.exit(f"CONFORMANCE.md isn't about {engine}: run scripts/conformance.py --update")
    if wrong - known:
        sys.exit(1)


if __name__ == "__main__":
    main()
