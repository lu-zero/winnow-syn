#!/usr/bin/env python3
"""Measures build time, size and expansion time of the probe macro.

    ./run.py [--rounds N] [--cpus LIST] [--json FILE]

Runs the real cargo and rustc in ~/.cargo/bin, not wrappers found in PATH.
Builds and expansions are pinned to the given CPUs, and the order of the
versions rotates each round.  Nothing is reported unless the three parsing
versions expand the same input to the same code.
"""

import argparse
import hashlib
import json
import os
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
BIN = Path.home() / ".cargo/bin"
VERSIONS = ["floor", "syn-kernel", "syn-default", "compat"]
PROFILES = ["dev", "optimized"]
INVOCATIONS = 4000

OPTION = """probe::options! {{
    pub verbose{i}: _ {{ short = 'v'; long = "verbose"; hidden = false; }},
    r#type{i}: [json | toml | yaml] {{ default = "json\\n"; aliases("kind", r"format",); }},
    level{i}: u8 {{ range 0..=0x{i:x}; default = {i}; nested(a: _, b: &'a str {{ long = "b"; }}); }},
    path{i}: &'static Path {{ long = "path"; range 1_0..2_0; default = -1.5; }},
}}
"""


def run(args, cpus, env=None):
    """Returns wall time, CPU time of the whole process tree, and the peak
    memory of its largest process."""
    start = time.perf_counter()
    process = subprocess.Popen(
        ["taskset", "-c", cpus, *map(str, args)],
        cwd=HERE,
        env={**os.environ, **(env or {})},
        stdout=subprocess.DEVNULL,
        stderr=subprocess.PIPE,
    )
    stderr = process.stderr.read()
    _, status, usage = os.wait4(process.pid, 0)
    wall = time.perf_counter() - start
    process.returncode = os.waitstatus_to_exitcode(status)
    if process.returncode != 0:
        sys.exit(f"{args} failed:\n{stderr.decode()[:2000]}")
    return {
        "wall_s": wall,
        "cpu_s": usage.ru_utime + usage.ru_stime,
        "peak_mb": usage.ru_maxrss / 1024,
    }


def build(version, profile, target, cpus):
    jobs = str(cpu_count(cpus))
    args = [BIN / "cargo", "build", "--offline", "--locked", "-j", jobs]
    args += ["--profile", profile, "-p", f"probe-{version}"]
    return run(args, cpus, {"CARGO_TARGET_DIR": str(target)})


def cpu_count(cpus):
    count = 0
    for part in cpus.split(","):
        first, _, last = part.partition("-")
        count += int(last or first) - int(first) + 1
    return count


def find_dylib(target):
    """Cargo may hard-link the dylib in more than one place."""
    dylibs = {path.stat().st_ino: path for path in target.rglob("libprobe*.so")}
    if len(dylibs) != 1:
        sys.exit(f"expected one dylib in {target}, found {list(dylibs.values())}")
    return next(iter(dylibs.values()))


def sizes(target):
    dylib = find_dylib(target)
    stripped = target / "stripped.so"
    subprocess.run(["strip", "-o", stripped, dylib], check=True)
    sections = subprocess.run(
        ["size", "-A", stripped], check=True, capture_output=True, text=True
    ).stdout
    text = next(line for line in sections.splitlines() if line.startswith(".text "))
    result = {
        "code_kb": int(text.split()[1]) / 1024,
        "stripped_kb": stripped.stat().st_size / 1024,
    }
    stripped.unlink()
    disk = {p.stat().st_ino: p.stat().st_size for p in target.rglob("*") if p.is_file()}
    result["target_mb"] = sum(disk.values()) / 1024**2
    return result


def expand(dylib, source, output, cpus, extra=()):
    args = [BIN / "rustc", "--edition=2021", "--crate-type=lib", "--crate-name=app"]
    args += ["--emit=metadata", "-o", output, "--extern", f"probe={dylib}", *extra, source]
    return run(args, cpus, {"RUSTC_BOOTSTRAP": "1"} if extra else None)


def expansion_hash(dylib, source, output, cpus):
    expand(dylib, source, output, cpus, ["-Zunpretty=expanded"])
    return hashlib.sha256(output.read_bytes()).hexdigest()


def summary(samples):
    return {
        "median": statistics.median(samples),
        "min": min(samples),
        "max": max(samples),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--rounds", type=int, default=9)
    parser.add_argument("--cpus", default="0-7")
    parser.add_argument("--json", type=Path)
    options = parser.parse_args()

    results = {}
    load = [os.getloadavg()[0]]

    def record(profile, version, metric, sample):
        for name, value in sample.items():
            key = f"{profile}/{version}/{metric}.{name}"
            results.setdefault(key, []).append(value)

    with tempfile.TemporaryDirectory() as directory:
        directory = Path(directory)
        source = directory / "app.rs"
        source.write_text("".join(OPTION.format(i=i) for i in range(1, INVOCATIONS + 1)))
        output = directory / "app.out"

        for round_ in range(options.rounds):
            shift = round_ % len(VERSIONS)
            order = VERSIONS[shift:] + VERSIONS[:shift]
            for profile in PROFILES:
                targets = {}
                for version in order:
                    target = directory / f"{profile}-{version}"
                    shutil.rmtree(target, ignore_errors=True)
                    targets[version] = target
                    record(profile, version, "clean", build(version, profile, target, options.cpus))
                if round_ == 0:
                    for version, target in targets.items():
                        record(profile, version, "size", sizes(target))
                    hashes = {
                        version: expansion_hash(
                            find_dylib(targets[version]), source, output, options.cpus
                        )
                        for version in VERSIONS[1:]
                    }
                    if len(set(hashes.values())) != 1:
                        sys.exit(f"{profile}: the expansions differ: {hashes}")
                for version in order:
                    dylib = find_dylib(targets[version])
                    record(profile, version, "expand", expand(dylib, source, output, options.cpus))
                for version in order:
                    crate_root = HERE / ("floor.rs" if version == "floor" else "probe.rs")
                    crate_root.touch()
                    sample = build(version, profile, targets[version], options.cpus)
                    record(profile, version, "rebuild", sample)
            load.append(os.getloadavg()[0])
            print(f"round {round_ + 1}/{options.rounds}, load {load[-1]:.0f}", file=sys.stderr)

    results = {key: summary(samples) for key, samples in results.items()}
    if options.json:
        data = {
            "rounds": options.rounds,
            "cpus": options.cpus,
            "invocations": INVOCATIONS,
            "load": {"min": min(load), "max": max(load)},
            "rustc": subprocess.check_output([BIN / "rustc", "-V"], text=True).strip(),
            "results": results,
        }
        options.json.write_text(json.dumps(data, indent=1) + "\n")

    print(f"{options.rounds} rounds on CPUs {options.cpus}, load {min(load):.0f}-{max(load):.0f}")
    print("median (min-max)")
    for profile in PROFILES:
        print(f"\n{profile:<20}" + "".join(f"{v:>24}" for v in VERSIONS))
        prefix = f"{profile}/{VERSIONS[0]}/"
        for metric in [k.removeprefix(prefix) for k in results if k.startswith(prefix)]:
            row = [results[f"{profile}/{version}/{metric}"] for version in VERSIONS]
            cells = []
            for r in row:
                cell = f"{r['median']:.2f}"
                if not metric.startswith("size"):
                    cell += f" ({r['min']:.2f}-{r['max']:.2f})"
                cells.append(f"{cell:>24}")
            print(f"{metric:<20}" + "".join(cells))


if __name__ == "__main__":
    main()
