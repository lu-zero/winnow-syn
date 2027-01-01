"""The cases, and how each one's sources are put together.

Every case gets its own vendored crates.io source, so that Cargo builds all of
its crates as it does for a user.  Third-party crates come from `cargo vendor`,
which checks them against `Cargo.lock`.
"""

import hashlib
import re
import shutil
import subprocess
from dataclasses import dataclass
from pathlib import Path

BENCH = Path(__file__).resolve().parent
REPO = BENCH.parent
LIB = "derive_under_test"

# What a case is built from.  Changes anywhere else cannot affect the results.
BUILT_FROM = [
    "Cargo.toml", "winnow-syn", "ports", "winnow-syn-compat/Cargo.toml", "winnow-syn-compat/src",
    "bench/Cargo.toml", "bench/Cargo.lock", "bench/cases", "bench/checks", "bench/inputs",
    "bench/runtime", "bench/cases.py", "bench/run.py", "bench/wrapper.rs", "bench/expected.json",
]

SHARED = ["proc-macro2-1.0.113", "quote-1.0.47", "unicode-ident-1.0.27"]
# memchr is never built, but Cargo needs it to resolve winnow's features.
WINNOW = ["winnow-1.0.5", "memchr-2.8.3"]


@dataclass(frozen=True)
class Case:
    name: str
    family: str
    # Crates that only this kind of parser needs, as rustc names them.
    parser: tuple
    vendored: tuple
    # A crate in this repository that the case depends on.
    local: str | None = None
    # A released derive that the case starts from.
    released: str | None = None
    # Where its sources are, from the repository's root.
    directory: str = "bench/cases"
    reference: bool = False


SYN = dict(parser=("syn",), vendored=("syn-3.0.15",), reference=True)
LIBRARY = dict(
    parser=("winnow", "winnow_syn"), vendored=tuple(WINNOW), local="winnow-syn", directory="ports"
)
# bon-macros parses with darling and formats with prettyplease, on the same syn.
BON_SYN = dict(
    parser=(
        "darling", "darling_core", "darling_macro", "ident_case", "prettyplease", "strsim", "syn",
    ),
    vendored=(
        "syn-3.0.15", "darling-0.24.1", "darling_core-0.24.1", "darling_macro-0.24.1",
        "ident_case-1.0.1", "prettyplease-0.3.0", "strsim-0.11.1",
    ),
    reference=True,
)
BON_LIBRARY = dict(
    parser=("ident_case", "winnow", "winnow_syn"),
    vendored=(*WINNOW, "ident_case-1.0.1"),
    local="winnow-syn",
    directory="ports",
)

CASES = [
    Case("args-syn", "args", released="winnow-args-derive-0.6.8", **SYN),
    Case("args-native", "args", **LIBRARY),
    Case("deser-syn", "deser", released="deser-derive-0.10.2", **SYN),
    Case("deser-native", "deser", **LIBRARY),
    Case("thiserror-syn", "thiserror", released="thiserror-impl-2.0.21", **SYN),
    Case("thiserror-native", "thiserror", **LIBRARY),
    Case("miette-syn", "miette", released="miette-derive-7.6.0", **SYN),
    Case("miette-native", "miette", **LIBRARY),
    Case("bon-syn", "bon", released="bon-macros-3.10.3", **BON_SYN),
    Case("bon-native", "bon", **BON_LIBRARY),
    Case("probe-syn", "probe", **SYN),
    Case(
        "probe-compat", "probe", parser=("winnow", "winnow_syn_compat"),
        vendored=tuple(WINNOW), local="winnow-syn-compat",
    ),
    Case(
        "probe-native", "probe", parser=("winnow", "winnow_syn"),
        vendored=tuple(WINNOW), local="winnow-syn",
    ),
]

LOCAL_CRATES = {"winnow-syn": REPO / "winnow-syn", "winnow-syn-compat": REPO / "winnow-syn-compat"}


def vendor_third_party(cargo, env, destination):
    """Downloads what `Cargo.lock` lists and checks it, if it is not cached."""
    result = subprocess.run(
        [cargo, "vendor", "--locked", "--versioned-dirs", destination],
        cwd=BENCH, env=env, capture_output=True, text=True,
    )
    if result.returncode != 0:
        raise SystemExit(f"cargo vendor failed:\n{result.stderr}")


def tree_hash(path):
    digest = hashlib.sha256()
    for file in sorted(p for p in path.rglob("*") if p.is_file()):
        if file.name != ".cargo-checksum.json":
            digest.update(f"{file.relative_to(path)}\0".encode())
            digest.update(hashlib.sha256(file.read_bytes()).digest())
    return digest.hexdigest()


def published_manifest(text):
    """Like `cargo package`: no path dependencies, dev-dependencies or workspace."""
    text = re.split(r"^\[(?:dev-dependencies|workspace)\]", text, maxsplit=1, flags=re.M)[0]
    return re.sub(r',\s*path\s*=\s*"[^"]*"', "", text)


def copy_crate(source, destination):
    # Follows links, so that the vendored copy is complete.
    shutil.copytree(source / "src", destination / "src", symlinks=False)
    manifest = published_manifest((source / "Cargo.toml").read_text())
    (destination / "Cargo.toml").write_text(manifest)


def assemble(case, third_party, vendor):
    """Fills `vendor` for one case and returns a hash of each crate in it."""
    for name in [*SHARED, *case.vendored]:
        shutil.copytree(third_party / name, vendor / name)
    unchecked = [vendor / case.name]
    if case.local:
        unchecked.append(vendor / case.local)
        copy_crate(LOCAL_CRATES[case.local], vendor / case.local)

    source, crate = REPO / case.directory / case.name, vendor / case.name
    if case.released:
        shutil.copytree(third_party / case.released / "src", crate / "src")
        shutil.copy(source / "Cargo.toml", crate / "Cargo.toml")
        for patch in sorted(source.glob("*.patch")):
            # `git apply` allows no fuzz, and reports a patch that does nothing.
            subprocess.run(["git", "apply", "-p0", patch], cwd=crate, check=True)
    else:
        copy_crate(source, crate)

    for crate in unchecked:
        # These come from this repository, so there is no checksum to compare
        # with.  Their hashes are recorded instead.
        (crate / ".cargo-checksum.json").write_text('{"files":{},"package":null}')
    return {path.name: tree_hash(path) for path in sorted(vendor.iterdir())}


def uncommitted():
    return subprocess.check_output(
        ["git", "status", "--porcelain", "--untracked-files=all", "--", *BUILT_FROM],
        cwd=REPO, text=True,
    ).splitlines()


def commit():
    return subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=REPO, text=True).strip()
