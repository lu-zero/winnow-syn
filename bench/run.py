#!/usr/bin/env python3
"""Compares derives built on syn and on this repository's crates.

Use the `just` recipes.  See README.md for what is checked.
"""

import argparse
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

import report
from cases import (
    BENCH, CASES, LIB, assemble, commit, uncommitted, vendor_third_party,
)

EXPECTED = BENCH / "expected.json"
LOG = "BENCH_RUSTC_LOG"
PROFILES = ["dev", "release", "optimized"]
COPIES = 150
SHARED_CRATES = {"proc_macro2", "quote", "unicode_ident"}

APP_MANIFEST = """[package]
name = "app"
version = "0.0.0"
edition = "2021"

[dependencies]
# The only version in the case's vendored source.
{case} = "*"

[profile.optimized]
inherits = "release"

[profile.optimized.build-override]
opt-level = 3

[workspace]
"""

VENDORED = """[source.crates-io]
replace-with = "vendored"

[source.vendored]
directory = "{vendor}"
"""


class NotComparable(Exception):
    """The results would not be a fair comparison."""


# ---- the toolchain and environment ----


class Toolchain:
    """The real cargo and rustc, not rustup's proxies or wrappers in `PATH`."""

    def __init__(self):
        rustup = Path.home() / ".cargo/bin/rustc"
        rustc = rustup if rustup.exists() else "rustc"
        sysroot = subprocess.check_output([rustc, "--print", "sysroot"], text=True).strip()
        self.bin = Path(sysroot) / "bin"
        self.cargo, self.rustc = self.bin / "cargo", self.bin / "rustc"
        details = subprocess.check_output([self.rustc, "-vV"], text=True).splitlines()
        self.version = details[0]
        self.host = next(l for l in details if l.startswith("host: ")).split()[1]

    def environment(self, cargo_home=None):
        """Without settings from the caller, or from its cargo configuration."""
        env = {k: v for k, v in os.environ.items() if not k.startswith(("CARGO", "RUST"))}
        env["PATH"] = f"{self.bin}:/usr/bin:/bin"
        env["RUSTC"] = str(self.rustc)
        if cargo_home:
            env["CARGO_HOME"] = str(cargo_home)
        elif "CARGO_HOME" in os.environ:
            env["CARGO_HOME"] = os.environ["CARGO_HOME"]
        return env


# ---- what rustc was asked to do ----


def build_wrapper(toolchain, directory):
    """Compiles the rustc wrapper of recorded builds, which every build then uses."""
    toolchain.wrapper = directory / "rustc-wrapper"
    subprocess.run(
        [toolchain.rustc, "--edition=2021", "-O", BENCH / "wrapper.rs", "-o", toolchain.wrapper],
        check=True,
    )


# These name the crate, its files or its dependencies, or only affect output.
NOT_SETTINGS = {
    "--out-dir", "--extern", "-L", "-l", "--check-cfg", "--emit",
    "--error-format", "--json", "--diagnostic-width",
}
WITH_VALUE = NOT_SETTINGS | {
    "--crate-name", "--crate-type", "--edition", "--cfg", "--cap-lints", "-C", "--force-warn",
}


def parse_rustc_args(args):
    """Separates a crate's identity from its settings, which must match."""
    crate = {"features": [], "cfgs": [], "flags": []}
    args = iter(args)
    for arg in args:
        name, equals, value = arg.partition("=")
        if not equals and name in WITH_VALUE:
            value = next(args)
        if name == "--crate-name":
            crate["name"] = value
        elif name == "--crate-type":
            crate["type"] = value
        elif name == "--edition":
            crate["edition"] = value
        elif name == "--cfg" and value.startswith('feature="'):
            crate["features"].append(value.split('"')[1])
        elif name == "--cfg":
            crate["cfgs"].append(value)
        elif name in NOT_SETTINGS:
            pass
        elif name == "-C" and value.startswith(("metadata=", "extra-filename=")):
            pass
        elif name == "-C" and value.startswith("incremental="):
            crate["flags"].append("-C incremental")
        elif name in WITH_VALUE:
            crate["flags"].append(f"{name} {value}")
        elif not arg.startswith("-") and arg.endswith(".rs"):
            crate["source"] = arg
        else:
            crate["flags"].append(arg)
    for key in ("features", "cfgs", "flags"):
        crate[key].sort()
    return crate


def check_crates(build, crates):
    """Every crate must be an expected, vendored one that is not linted."""
    case = build.case
    expected = SHARED_CRATES | set(case.parser) | {LIB}
    built = {c["name"] for c in crates} - {"app", "build_script_build"}
    if built != expected:
        raise NotComparable(f"{case.name} built {sorted(built)}, not {sorted(expected)}")
    for crate in crates:
        if crate["name"] == "app":
            continue
        if not Path(crate["source"]).resolve().is_relative_to(build.vendor):
            raise NotComparable(f"{case.name}: {crate['source']} is not vendored")
        if "--cap-lints allow" not in crate["flags"]:
            raise NotComparable(f"{case.name}: {crate['name']} is linted")


def check_profile(profile, builds):
    """Returns the flags of each type of crate, which all cases must share."""
    flags, settings = {}, {}
    for name, crates in builds.items():
        for crate in crates:
            kind = "app" if crate["name"] == "app" else crate["type"]
            users = flags.setdefault(kind, {}).setdefault(tuple(crate["flags"]), [])
            users.append(f"{name}: {crate['name']}")
            if crate["name"] in SHARED_CRATES:
                values = {f"feature {f}" for f in crate["features"]}
                values |= {f"cfg {c}" for c in crate["cfgs"]}
                settings.setdefault(crate["name"], {})[name] = values
    for kind, variants in flags.items():
        if len(variants) != 1:
            raise NotComparable(f"{profile}: {kind} crates have different flags: {variants}")
    for crate, by_case in settings.items():
        if len(set(map(frozenset, by_case.values()))) != 1:
            raise NotComparable(f"{profile}: {crate} has different settings: {by_case}")
    return {kind: list(next(iter(variants))) for kind, variants in sorted(flags.items())}


# ---- building and running ----


def run(args, cwd, env, cpus):
    start = time.perf_counter()
    with tempfile.TemporaryFile() as stderr:
        process = subprocess.Popen(
            ["taskset", "-c", cpus, *map(str, args)],
            cwd=cwd, env=env, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=stderr,
        )
        _, status, usage = os.wait4(process.pid, 0)
        wall = time.perf_counter() - start
        process.returncode = os.waitstatus_to_exitcode(status)
        if process.returncode != 0:
            stderr.seek(0)
            raise SystemExit(f"{list(map(str, args))} failed:\n{stderr.read().decode()[-3000:]}")
    return {"wall": wall, "cpu": usage.ru_utime + usage.ru_stime}


def sha256(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def cpu_count(cpus):
    ranges = (part.partition("-") for part in cpus.split(","))
    return sum(int(last or first) - int(first) + 1 for first, _, last in ranges)


class Build:
    """One case, as the only dependency of an app."""

    def __init__(self, case, directory, third_party, toolchain, cpus, sabotage=None):
        self.case, self.cpus, self.toolchain = case, cpus, toolchain
        self.directory = directory / case.name
        self.vendor = self.directory / "vendor"
        self.vendor.mkdir(parents=True)
        self.sources = assemble(case, third_party, self.vendor)
        self.app = self.directory / "app"
        self.target = self.directory / "target"
        (self.app / "src").mkdir(parents=True)
        (self.app / "src/lib.rs").touch()
        (self.app / ".cargo").mkdir()
        (self.app / "Cargo.toml").write_text(APP_MANIFEST.format(case=case.name))
        (self.app / ".cargo/config.toml").write_text(VENDORED.format(vendor=self.vendor))
        if sabotage:
            sabotage(self)
        self.env = toolchain.environment(directory / "cargo-home")
        self.env["CARGO_TARGET_DIR"] = str(self.target)
        self.cargo("generate-lockfile", "--offline")

    def cargo(self, *args):
        result = subprocess.run(
            [self.toolchain.cargo, *args],
            cwd=self.app, env=self.env, capture_output=True, text=True,
        )
        if result.returncode != 0:
            raise SystemExit(f"cargo {' '.join(args)} failed:\n{result.stderr[-3000:]}")

    def clean(self):
        shutil.rmtree(self.target, ignore_errors=True)

    def build(self, profile, **env):
        args = [self.toolchain.cargo, "build", "--offline", "--locked"]
        args += ["-j", str(cpu_count(self.cpus)), "--profile", profile]
        return run(args, self.app, {**self.env, **env}, self.cpus)

    def build_recorded(self, profile):
        """Builds from scratch, and returns each crate with its CPU time, and the whole build's."""
        self.clean()
        log = self.directory / "rustc.log"
        log.unlink(missing_ok=True)
        timing = self.build(profile, RUSTC_WRAPPER=str(self.toolchain.wrapper), **{LOG: str(log)})
        crates = []
        for entry in map(json.loads, log.read_text().splitlines()):
            crates.append({**parse_rustc_args(entry["args"]), "cpu": entry["cpu"]})
        check_crates(self, crates)
        return crates, timing

    def forget_derive(self, profile):
        """Cargo does not look for changes in vendored crates, so a rebuild
        needs the derive's output to be removed instead."""
        self.cargo(
            "clean", "--offline", "--locked", "--profile", profile, "-p", self.case.name
        )

    def dylib(self):
        # Cargo can link one file into several places.
        found = {p.stat().st_ino: p for p in self.target.rglob(f"lib{LIB}*.so")}
        if len(found) != 1:
            raise NotComparable(f"{self.case.name}: expected one dylib, found {found}")
        return next(iter(found.values()))


def dylib_sizes(dylib, directory):
    stripped = directory / "stripped.so"
    subprocess.run(["strip", "-o", stripped, dylib], check=True)
    sections = subprocess.check_output(["size", "-A", stripped], text=True).splitlines()
    code = next(int(line.split()[1]) for line in sections if line.startswith(".text "))
    return {"code_kib": code / 1024, "stripped_kib": stripped.stat().st_size / 1024}


class Runtime:
    """The released runtime crates that generated code uses."""

    def __init__(self, directory, third_party, toolchain):
        self.toolchain = toolchain
        workspace = directory / "runtime"
        shutil.copytree(BENCH / "runtime", workspace)
        with (workspace / "Cargo.toml").open("a") as manifest:
            manifest.write("\n[workspace]\n")
        (workspace / ".cargo").mkdir()
        (workspace / ".cargo/config.toml").write_text(VENDORED.format(vendor=third_party))
        env = toolchain.environment(directory / "cargo-home")
        env["CARGO_TARGET_DIR"] = str(workspace / "target")
        result = subprocess.run(
            [toolchain.cargo, "build", "--offline", "--message-format=json"],
            cwd=workspace, env=env, capture_output=True, text=True,
        )
        if result.returncode != 0:
            raise SystemExit(f"building the runtime crates failed:\n{result.stderr[-3000:]}")
        wanted = {"bon", "deser", "deser_json", "miette", "thiserror", "winnow_args"}
        externs, directories = {}, set()
        for message in map(json.loads, result.stdout.splitlines()):
            if message["reason"] != "compiler-artifact":
                continue
            for file in map(Path, message["filenames"]):
                directories.add(file.parent)
                name = message["target"]["name"].replace("-", "_")
                if file.suffix == ".rlib" and name in wanted:
                    externs[name] = file
        if set(externs) != wanted:
            raise SystemExit(f"runtime crates not found: {wanted - set(externs)}")
        self.args = [f"-Ldependency={d}" for d in sorted(directories)]
        for name, file in sorted(externs.items()):
            self.args += ["--extern", f"{name}={file}"]

    def rustc(self, dylib, source, *args):
        return [
            self.toolchain.rustc, "--edition=2021", "--crate-name=input", *args, *self.args,
            "--extern", f"{LIB}={dylib}", source,
        ]


DECLARED_MACRO = re.compile(
    r"#\[proc_macro_derive\(\s*(\w+)"
    r"|#\[proc_macro(?:_attribute)?\]\s*(?:#\[[^\]]*\]\s*)*pub fn (\w+)"
)


def exported_macros(build, names, directory):
    """Which of `names` can be imported from the dylib."""
    source = directory / "imports.rs"
    source.write_text("".join(f"use {LIB}::{n} as m{i};\n" for i, n in enumerate(names)))
    result = subprocess.run(
        [
            build.toolchain.rustc, "--edition=2021", "--crate-type=lib", "--emit=metadata",
            "--error-format=json", "-Awarnings", "-o", directory / "imports.rmeta",
            "--extern", f"{LIB}={build.dylib()}", source,
        ],
        env=build.env, capture_output=True, text=True,
    )
    missing = set()
    for message in map(json.loads, result.stderr.splitlines()):
        if (message.get("code") or {}).get("code") == "E0432":
            missing |= {names[s["line_start"] - 1] for s in message["spans"] if s["is_primary"]}
        elif message.get("level") == "error" and message["spans"]:
            raise SystemExit(f"{build.case.name}: {message['message']}")
    if bool(missing) != bool(result.returncode):
        raise SystemExit(f"{build.case.name}: could not list its macros:\n{result.stderr}")
    return set(names) - missing


def check_macros(builds, directory):
    """A family's cases must export the same macros.  The names come from all
    of its sources, with any feature, but only the dylibs show what was built."""
    families = {}
    for build in builds:
        families.setdefault(build.case.family, []).append(build)
    macros = {}
    for family, members in families.items():
        names = set()
        for build in members:
            for file in (build.vendor / build.case.name / "src").rglob("*.rs"):
                names |= {a or b for a, b in DECLARED_MACRO.findall(file.read_text())}
        found = {b.case.name: exported_macros(b, sorted(names), directory) for b in members}
        if not all(found.values()) or len(set(map(frozenset, found.values()))) != 1:
            raise NotComparable(f"{family}: cases export different macros: {found}")
        macros[family] = sorted(next(iter(found.values())))
    return macros


def check_behavior(builds, runtime, directory):
    """Generated code must behave the same for every case in a family."""
    expected = {}
    checks = BENCH / "checks"
    sources = [(b, s) for b in builds for s in sorted(checks.glob(f"{b.case.family}*.rs"))]
    for build, source in sources:
        program = directory / "check"
        args = runtime.rustc(build.dylib(), source, "--crate-type=bin", "-Awarnings", "-o", program)
        run(args, directory, build.env, build.cpus)
        result = subprocess.run([program], capture_output=True, text=True)
        if result.returncode != 0 or not result.stdout:
            raise NotComparable(f"{build.case.name}: the check failed:\n{result.stderr}")
        key = build.case.family, source
        first, output = expected.setdefault(key, (build.case.name, result.stdout))
        if result.stdout != output:
            raise NotComparable(
                f"{build.case.name} and {first} behave differently:\n{result.stdout}\n{output}"
            )


def expand(build, runtime, source, output):
    args = runtime.rustc(
        build.dylib(), source, "--crate-type=lib", "-Zunpretty=expanded", "-o", output
    )
    return run(args, output.parent, {**build.env, "RUSTC_BOOTSTRAP": "1"}, build.cpus)


def check_expansions(expansions):
    """Cases in a family must generate the same number of items.  The probe's
    output must be the same, because every case is the same macro."""
    first = {}
    for build, text in expansions:
        items = sum("impl" in line and " for " in line for line in text.splitlines())
        items += text.count("const _: usize")
        if "compile_error!" in text or items < COPIES:
            raise NotComparable(f"{build.case.name}: expansion failed ({items} items)")
        value = text if build.case.family == "probe" else items
        name, expected = first.setdefault(build.case.family, (build.case.name, value))
        if value != expected:
            raise NotComparable(f"{build.case.name} and {name} expand differently")


# ---- the benchmark ----


def measure(builds, runtime, rounds, profiles, directory, save_flags):
    inputs = {}
    for family in {build.case.family for build in builds}:
        template = (BENCH / "inputs" / f"{family}.rs").read_text()
        inputs[family] = directory / f"{family}_input.rs"
        inputs[family].write_text("".join(template.replace("@", str(i)) for i in range(COPIES)))

    samples, dylibs, crates_built, flags = {}, {}, {}, {}
    load = [os.getloadavg()[0]]
    expected_flags = None if save_flags else json.loads(EXPECTED.read_text())["flags"]

    for round_ in range(rounds):
        shift = round_ % len(builds)
        order = builds[shift:] + builds[:shift]
        for profile in profiles:
            recorded, clean, expansions = {}, {}, []

            # Results only count once every build's flags are checked.
            for build in order:
                recorded[build.case.name], clean[build.case.name] = build.build_recorded(profile)
                digest = sha256(build.dylib())
                known = dylibs.setdefault(profile, {}).setdefault(build.case.name, digest)
                if digest != known:
                    raise NotComparable(f"{profile} {build.case.name}: the dylib changed")
            flags[profile] = check_profile(profile, recorded)
            if expected_flags is not None and flags[profile] != expected_flags[profile]:
                raise NotComparable(
                    f"{profile}: the flags are not the ones in {EXPECTED.name}.\n"
                    f"expected: {expected_flags[profile]}\nfound:    {flags[profile]}"
                )
            if round_ == 0:
                macros = check_macros(order, directory)
                check_behavior(order, runtime, directory)
                crates_built[profile] = {
                    name: [{k: c[k] for k in ("name", "type", "edition", "features", "cfgs")}
                           for c in crates]
                    for name, crates in recorded.items()
                }

            for build in order:
                name = build.case.name

                def record(**values):
                    metrics = samples.setdefault(profile, {}).setdefault(name, {})
                    for metric, value in values.items():
                        metrics.setdefault(metric, []).append(value)

                def same_dylib(when):
                    if sha256(build.dylib()) != dylibs[profile][name]:
                        raise NotComparable(
                            f"{profile} {name}: the dylib from the {when} is not the one "
                            "whose flags were checked"
                        )

                crates = recorded[name]
                record(
                    parser_cpu=sum(c["cpu"] for c in crates if c["name"] in build.case.parser),
                    derive_cpu=sum(c["cpu"] for c in crates if c["name"] == LIB),
                )

                record(clean_cpu=clean[name]["cpu"], clean_wall=clean[name]["wall"])
                if round_ == 0:
                    record(**dylib_sizes(build.dylib(), directory))

                output = directory / "expanded.rs"
                expansion = expand(build, runtime, inputs[build.case.family], output)
                record(expand_cpu=expansion["cpu"])
                expansions.append((build, output.read_text()))

                build.forget_derive(profile)
                rebuild = build.build(profile)
                same_dylib("rebuild")
                record(rebuild_cpu=rebuild["cpu"], rebuild_wall=rebuild["wall"])

            check_expansions(expansions)
        load.append(os.getloadavg()[0])
        print(f"round {round_ + 1}/{rounds}, load {load[-1]:.0f}", file=sys.stderr, flush=True)

    return {
        "samples": samples,
        "dylibs": dylibs,
        "crates": crates_built,
        "macros": macros,
        "flags": flags,
        "load": [min(load), max(load)],
    }


SETUP = ("rustc", "host", "cpus", "copies")


def merge(saved, data, families):
    """Replaces the results of `families` in `saved`, which must come from the same setup."""
    if "runs" not in saved:
        sys.exit("results.json predates runs of single families: run every family first")
    for key in SETUP:
        if saved[key] != data[key]:
            sys.exit(f"results.json has another {key}, {saved[key]}: run every family")
    order = [case.name for case in CASES]
    replaced = {case.name for case in CASES if case.family in families}
    for key in ("samples", "dylibs", "crates"):
        for profile, by_case in data[key].items():
            kept = {k: v for k, v in saved[key][profile].items() if k not in replaced}
            merged = kept | by_case
            saved[key][profile] = {name: merged[name] for name in order if name in merged}
    for key in ("macros", "runs"):
        merged = saved[key] | data[key]
        saved[key] = {family: merged[family] for family in report.TITLES if family in merged}
    sources = saved["sources"] | data["sources"]
    saved["sources"] = {name: sources[name] for name in order if name in sources}
    saved["flags"] = data["flags"]
    return saved


def self_test(directory, third_party, toolchain, cpus):
    """Makes builds that are not comparable, and requires each to be refused."""

    def append(path, text):
        with path.open("a") as file:
            file.write(text)

    def config(text):
        return lambda build: append(build.app / ".cargo/config.toml", text)

    def manifest(text):
        return lambda build: append(build.app / "Cargo.toml", text)

    def edit_vendored(build):
        append(build.vendor / "quote-1.0.47/src/lib.rs", "\n")

    def extra_macro(build):
        append(
            build.vendor / build.case.name / "src/lib.rs",
            "\n#[proc_macro]\npub fn extra(input: proc_macro::TokenStream)"
            " -> proc_macro::TokenStream {\n    input\n}\n",
        )

    one_codegen_unit = manifest("\n[profile.dev.build-override]\ncodegen-units = 1\n")
    optimized_config = config('\n[build]\nrustflags = ["-Copt-level=1"]\n')
    attempts = {
        "one case has another profile": ({"probe-compat": one_codegen_unit}, "different flags"),
        "one case has rustflags from a config": (
            {"probe-syn": optimized_config}, "different flags",
        ),
        "every case has the same wrong flags": (
            {name: optimized_config for name in ("probe-syn", "probe-compat", "probe-native")},
            "flags are not the ones",
        ),
        "a vendored crate was edited": ({"probe-syn": edit_vendored}, "checksum"),
        "one case has another macro": ({"probe-compat": extra_macro}, "different macros"),
    }
    cases = [case for case in CASES if case.family == "probe"]
    for i, (description, (sabotage, reason)) in enumerate(attempts.items()):
        attempt = directory / f"self-test-{i}"
        attempt.mkdir()
        try:
            builds = [
                Build(case, attempt, third_party, toolchain, cpus, sabotage.get(case.name))
                for case in cases
            ]
            measure(builds, None, 1, ["dev"], attempt, save_flags=False)
        except (NotComparable, SystemExit) as error:
            if reason not in str(error):
                raise SystemExit(f"self-test: {description}: refused for another reason: {error}")
        else:
            raise SystemExit(f"self-test: {description}: NOT refused")
        print(f"self-test: refused: {description}", file=sys.stderr, flush=True)
        shutil.rmtree(attempt)


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("mode", choices=["full", "quick", "self-test", "accept-flags"])
    parser.add_argument("--rounds", type=int, default=7)
    parser.add_argument("--cpus", default="0-7")
    parser.add_argument(
        "--family", action="append", choices=list(report.TITLES),
        help="measure only this family, and keep the others' saved results; can be repeated",
    )
    options = parser.parse_args()
    families = options.family or list(report.TITLES)
    if options.family and options.mode not in ("full", "quick"):
        sys.exit("--family only works with `full` and `quick`")

    toolchain = Toolchain()
    if options.mode != "accept-flags":
        expected = json.loads(EXPECTED.read_text())
        if (toolchain.version, toolchain.host) != (expected["rustc"], expected["host"]):
            sys.exit(
                f"needs {expected['rustc']} on {expected['host']}, but found "
                f"{toolchain.version} on {toolchain.host}.\n"
                "Select it with RUSTUP_TOOLCHAIN.  To move to another toolchain, see README.md."
            )
    if options.mode == "full" and options.rounds < report.MIN_ROUNDS:
        sys.exit(f"needs at least {report.MIN_ROUNDS} rounds")
    changes = uncommitted()
    if options.mode == "full" and changes:
        sys.exit("commit these first, or use `just bench-quick`:\n" + "\n".join(changes))
    identity = {"commit": commit(), "uncommitted": changes}

    with tempfile.TemporaryDirectory(prefix="winnow-syn-bench-") as directory:
        directory = Path(directory).resolve()
        third_party = directory / "third-party"
        vendor_third_party(toolchain.cargo, toolchain.environment(), third_party)
        build_wrapper(toolchain, directory)
        try:
            if options.mode in ("full", "self-test"):
                self_test(directory, third_party, toolchain, options.cpus)
            if options.mode == "self-test":
                return
            builds = [
                Build(case, directory, third_party, toolchain, options.cpus)
                for case in CASES if case.family in families
            ]
            runtime = Runtime(directory, third_party, toolchain)
            rounds = options.rounds if options.mode == "full" else 1
            save_flags = options.mode == "accept-flags"
            data = measure(builds, runtime, rounds, PROFILES, directory, save_flags)
        except NotComparable as error:
            sys.exit(f"not comparable, so there are no results: {error}")

    if options.mode == "accept-flags":
        accepted = {
            "rustc": toolchain.version, "host": toolchain.host, "flags": data["flags"],
        }
        EXPECTED.write_text(json.dumps(accepted, indent=2) + "\n")
        print(f"wrote {EXPECTED}; review the difference before committing it")
        return
    if options.mode == "full" and (uncommitted() or commit() != identity["commit"]):
        sys.exit("the sources changed during the run, so the results were not saved")

    run_info = identity | {"rounds": rounds, "load": data.pop("load")}
    data |= {
        "runs": {family: run_info for family in families},
        "rustc": toolchain.version,
        "host": toolchain.host,
        "cpus": options.cpus,
        "copies": COPIES,
        "sources": {build.case.name: build.sources for build in builds},
    }
    if options.mode == "full" and options.family:
        data = merge(json.loads((BENCH / "results.json").read_text()), data, families)
    text = report.render(data)
    if options.mode == "full":
        (BENCH / "results.json").write_text(json.dumps(data, indent=1) + "\n")
        (BENCH / "RESULTS.md").write_text(text)
        print(f"wrote {BENCH / 'RESULTS.md'} and results.json")
    else:
        print(text)
        print("This was one round and is not saved.  Use `just bench` for results.")


if __name__ == "__main__":
    main()
