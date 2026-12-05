#!/usr/bin/env python3
"""Runs a crate's tests with a ported derive, and compares what the port expands and
reports with the released derive, test file by test file.

usage: compare.py WORK --consumer DIR --dep NAME --port DIR [--features F]... [--edge FILE]...

  WORK        a new directory for the copies, the target directories and the output
  --consumer  the crate whose tests use the derive, such as miette for miette-derive.
              crates.io packages often have no tests: use `git archive TAG` of the repository.
  --dep       the name the consumer depends on the derive by, such as miette-derive
  --port      the ported derive's crate
  --features  a feature set to test with, such as `fancy` or `fancy,no-format-args-capture`;
              repeat it for each set.  The first one is used for the expansions.
  --edge      a file of extra cases, only expanded and compiled for its diagnostics: it does not need
              to type-check.  Each becomes a test target after the tests ran.  An empty expansion is
              an error, except for files named rejected*.rs

Writes WORK/out-released and WORK/out-port: NAME.rs is the expansion of each test target,
NAME.diag the diagnostics about the test file.  Exits 1 when any of them differ.
Expansions need nightly features, so RUSTC_BOOTSTRAP=1 is set for them.
"""

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import tomllib
from pathlib import Path

SOURCE_KEYS = {"version", "path", "git", "branch", "tag", "rev", "registry", "package"}


def die(message):
    sys.exit(f"compare.py: {message}")


def split_top(text):
    """Splits `a = 1, b = [2, 3]` at the commas outside brackets."""
    parts, depth, current = [], 0, ""
    for c in text:
        depth += c in "[{" or -(c in "]}")
        if c == "," and depth == 0:
            parts.append(current)
            current = ""
        else:
            current += c
    return [p.strip() for p in parts + [current] if p.strip()]


def point_at_port(manifest, dep, port, package):
    """Replaces where `dep` comes from with `port`, keeping its other keys, such as `optional`."""
    text = manifest.read_text()
    new_source = [f'path = "{port}"', f'package = "{package}"']
    sections = r"(?:target\.[^\]]+\.)?(?:dev-|build-)?dependencies"
    table = re.compile(rf"^\[{sections}\.{re.escape(dep)}\]\n((?:(?!\[).*\n?)*)", re.M)
    inline = re.compile(rf"^{re.escape(dep)}\s*=\s*(.+)$", re.M)
    changed = 0

    def keep(entries):
        return [e for e in entries if e.split("=")[0].strip() not in SOURCE_KEYS]

    def fix_table(match):
        lines = [line for line in match.group(1).splitlines() if line.strip()]
        if any(re.match(r"\s*workspace\s*=", line) for line in lines):
            die(f"{dep} comes from the workspace; point it at the port by hand")
        head = match.group(0).splitlines()[0]
        return "\n".join([head, *new_source, *keep(lines)]) + "\n\n"

    def fix_inline(match):
        value = match.group(1).strip()
        if value.startswith('"'):
            entries = []
        elif value.startswith("{") and value.endswith("}"):
            entries = split_top(value[1:-1])
            if any(e.startswith("workspace") for e in entries):
                die(f"{dep} comes from the workspace; point it at the port by hand")
        else:
            die(f"cannot read the line for {dep}: {match.group(0)}")
        return f"{dep} = {{ {', '.join(new_source + keep(entries))} }}"

    text, n = table.subn(fix_table, text)
    changed += n
    text, n = inline.subn(fix_inline, text)
    changed += n
    if changed == 0:
        die(f"no dependency named {dep} in {manifest}")
    manifest.write_text(text)
    tomllib.loads(text)


def add_tests(manifest, names):
    with manifest.open("a") as out:
        for name in names:
            out.write(f'\n[[test]]\nname = "{name}"\npath = "tests/{name}.rs"\n')


def test_targets(side):
    meta = subprocess.run(["cargo", "metadata", "--format-version", "1", "--no-deps"], cwd=side,
                          check=True, capture_output=True, text=True)
    root = json.loads(meta.stdout)["packages"]
    package = next(p for p in root if Path(p["manifest_path"]).parent == side.resolve())
    return sorted(t["name"] for t in package["targets"] if "test" in t["kind"])


def diagnostics(stderr):
    """Only blocks about the test files: the port can also warn about its own crates."""
    return "\n\n".join(b for b in stderr.split("\n\n") if "--> tests/" in b)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("work", type=Path)
    parser.add_argument("--consumer", type=Path, required=True)
    parser.add_argument("--dep", required=True)
    parser.add_argument("--port", type=Path, required=True)
    parser.add_argument("--features", action="append", default=[])
    parser.add_argument("--edge", type=Path, action="append", default=[])
    options = parser.parse_args()
    if options.work.exists():
        die(f"{options.work} exists; give a new directory")
    port = options.port.resolve()
    package = tomllib.loads((port / "Cargo.toml").read_text())["package"]["name"]
    feature_sets = options.features or [""]

    sides = {}
    for name in ("released", "port"):
        side = options.work / name
        shutil.copytree(options.consumer, side, ignore=shutil.ignore_patterns("target", ".git"))
        manifest = side / "Cargo.toml"
        if "[workspace]" not in manifest.read_text():
            with manifest.open("a") as out:
                out.write("\n[workspace]\n")
        sides[name] = side
    point_at_port(sides["port"] / "Cargo.toml", options.dep, port, package)

    def cargo(name, args, **kwargs):
        env = dict(os.environ, CARGO_TARGET_DIR=str((options.work / f"target-{name}").resolve()))
        env.update(kwargs.pop("env", {}))
        return subprocess.run(["cargo", *args], cwd=sides[name], env=env, text=True, **kwargs)

    failed = False
    for features in feature_sets:
        flags = ["--features", features] if features else []
        for name in ("released", "port"):
            print(f"== {name}: cargo test {' '.join(flags)}", flush=True)
            if cargo(name, ["test", "--quiet", *flags]).returncode != 0:
                print(f"   failed: {name}, features '{features}'")
                failed |= name == "port"
    # Added now, or Cargo would find them in tests/ and build them with the tests.
    for side in sides.values():
        (side / "tests").mkdir(exist_ok=True)
        for edge in options.edge:
            shutil.copy(edge, side / "tests" / edge.name)
        add_tests(side / "Cargo.toml", [edge.stem for edge in options.edge])
    rejected = {edge.stem for edge in options.edge if edge.stem.startswith("rejected")}

    flags = ["--features", feature_sets[0]] if feature_sets[0] else []
    print("== expansions and diagnostics", flush=True)
    outputs = {}
    for name in ("released", "port"):
        out = options.work / f"out-{name}"
        out.mkdir()
        for target in test_targets(sides[name]):
            run = cargo(name, ["rustc", "--quiet", "--profile", "test", "--test", target, *flags, "--",
                               "-Zunpretty=expanded"], capture_output=True, env={"RUSTC_BOOTSTRAP": "1"})
            (out / f"{target}.rs").write_text(run.stdout)
            (out / f"{target}.diag").write_text(diagnostics(run.stderr))
            outputs.setdefault(target, []).append(out)
    for target, outs in sorted(outputs.items()):
        if len(outs) != 2:
            print(f"only on one side: {target}")
            failed = True
            continue
        for kind in ("rs", "diag"):
            released, ported = ((o / f"{target}.{kind}").read_text() for o in outs)
            if released != ported:
                print(f"differs: {target}.{kind}  (diff {outs[0]}/{target}.{kind} {outs[1]}/{target}.{kind})")
                failed = True
        if target not in rejected and not (outs[1] / f"{target}.rs").read_text():
            print(f"empty expansion: {target}")
            failed = True
    print("different results" if failed else "same test results, expansions and diagnostics")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
