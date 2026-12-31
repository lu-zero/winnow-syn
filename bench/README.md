# Benchmark

Compares derives built on syn with the same derives built on this repository's
crates. [RESULTS.md](./RESULTS.md) has the latest results.

```sh
just bench            # test the checks, run 7 rounds and write the results
just bench miette     # the same for one family; the others keep their saved results
just bench-quick      # one round; uncommitted changes are allowed, nothing is saved
just bench-self-test  # only test that unfair builds are refused
```

Each family in `RESULTS.md` says which commit it measured. A run of some families
is refused if the toolchain, the CPUs or the inputs differ from the saved results.

`just cpus=96-103 bench` pins the work to other CPUs. Use a quiet machine: the
results record the system load, but cannot correct for it. It needs Linux,
Python 3.10 or later, `git`, binutils and `taskset`. Only the first run needs
the network.

## Cases

Cases in a family export the same macros and are built as one proc-macro crate.

| family | syn | port, from `ports/` |
|---|---|---|
| winnow-args 0.6.8 derive | `args-syn`: the released derive, and syn's `full` feature | `args-native` |
| deser 0.10.2 derive | `deser-syn`: the released derive | `deser-native` |
| thiserror 2.0.21 derive | `thiserror-syn`: the released derive, with syn's default features | `thiserror-native` |
| miette 7.6.0 derive | `miette-syn`: the released derive, with syn's default features | `miette-native` |
| bon 3.10.3 derive | `bon-syn`: the released bon-macros, with syn 3 | `bon-native` |
| probe | `probe-syn`: syn without its grammar | `probe-compat` and `probe-native`, in `bench/cases/` |

### The probe

The other families compare whole derives. The probe measures what `winnow-syn-compat/`, our
reimplementation of syn's parsing API, costs. It is one small function-like
macro, which parses a made-up list of options and expands to a checksum of it:

| case | the macro | what its difference from `probe-syn` shows |
|---|---|---|
| `probe-syn` | `cases/probe.rs` on syn | |
| `probe-compat` | the same file on `winnow-syn-compat/` | the cost of the compatibility layer |
| `probe-native` | rewritten with winnow-syn's own API | what porting away from the layer gives |

All three accept the same input and expand to the same code. Error messages
differ. The macro is chosen to touch much of syn's parsing API, so its numbers
do not predict those of a real macro.

### The derives

`args-syn` needs `full` because some attributes accept any expression.

`thiserror-syn` builds as the released derive does: without `full`, it scans
format arguments with its own state machine, and so does `thiserror-native`. Both
are version 2.0.21, because the patch number names the runtime's private module.
`tools/thiserror-suite/run.sh` runs thiserror's own tests with `thiserror-native`.

`tools/miette-suite/run.sh` runs miette 7.6.0's tests with `miette-native`, from a
git clone, since the published crate has none. It also compares expansions and
error messages with the released derive on the cases in `tools/miette-suite/`.
The bench input has no `url(docsrs)`: it reads `CARGO_PKG_NAME`, which only
Cargo sets.

The ports always have open enums, so `deser-syn` turns them on too, which needs
syn's `full` feature. They are off by default in the released derive. The
results do not compare with that smaller build, because it does less.

`bon-syn` builds the released `bon-macros` against syn 3, with `darling` and
`prettyplease`, which it parses attributes and formats code with. The port
replaces both, so its parser crates include them. Its generated code refers to
the `bon` runtime crate, which `bench/runtime` depends on for the checks.

The winnow-args cases are both 0.6.8: `args-native` ports the released
derive's behavior, so the comparison is like for like; the differences that
remain are error message texts and spans, recorded in `docs/CHECKLIST.md`.
0.6.8 is the last release whose derive is syn-based - 0.6.9's derive is built
on winnow-syn - so `args-syn` cannot move past it. `bench/runtime` pins the
runtime separately, and that pin can follow a newer release.
The benchmark leaves
`WINNOW_ARGS_SPEC` unset, so the port's fragment emitter is compiled out, as
it is for users who do not write documentation fragments.

`bon-native` matches the released derive's runtime behavior and its
compile-fail UI diagnostics byte-for-byte: all 37 of bon's own cases
plus four fn-argument cases, diffed against the released bon-macros
3.10.3. The numbers are re-measured with those diagnostics in place.

### Where the ports come from

`args-native` and `deser-native` started as copies of the ports in the `deserde-test`
repository at `3740ee9`, with a new `src/lib.rs` for deser-native that joins the
library and its macros in one crate. thiserror-native and miette-native were ported here.
`bon-native` is a port of bon-macros 3.10.3, from a copy vendored with its repository.
The bench copies each port's `src/` and manifest from `ports/`, so its tests in
`tests/` are not part of what is measured. A change to a port also has to pass
the derive's full test suite.

To work on a port, use its workspace, for example
`cargo check --manifest-path ports/Cargo.toml -p args-native` from the repository's root.

## How it builds

Each case is the only dependency of a small app, as it would be for a user.

- Cargo gets every crate from a vendored copy of crates.io, so it treats all of
  them as released crates. None of them is linted.
- Third-party crates come from `cargo vendor --locked`, which checks them
  against `Cargo.lock`. A released derive is patched without fuzz.
- Builds do not use the caller's `CARGO*` and `RUST*` variables or cargo
  configuration. They run the toolchain's cargo and rustc directly, not
  wrappers found in `PATH`.

| profile | derive and its dependencies |
|---|---|
| `dev` | not optimized, with debug assertions |
| `release` | **not optimized**, without debug assertions; only the app is optimized |
| `optimized` | `opt-level = 3`, through `build-override` |

A `[profile.release]` section does not change how Cargo builds a macro for an
app. It does change a macro that is built directly, but not that macro's
dependencies. Derives that are split into crates differently then get different
settings. **This is why the benchmark never builds a derive directly.**

## What is checked

If one of these fails, the benchmark stops and saves nothing.

| check | what it prevents |
|---|---|
| rustc and the host are the ones in `expected.json` | results from another toolchain |
| every flag of every crate matches the other crates of its type in all cases | one case with another profile |
| the flags match `expected.json` | all cases with the same wrong setting |
| shared crates have the same features and build script settings | a difference in shared dependencies |
| only the expected crates are built, from the vendored sources, and none is linted | extra crates, local sources and lint time on one side |
| the timed clean build and rebuild produce exactly the dylib whose flags were checked, in every round | timing something else |
| the cases in a family export the same macros. Names from all of their sources are imported from each dylib, so a feature that is off cannot hide a difference | a case that has more or fewer macros |
| the cases print the same output in `checks/` | a case that is smaller because it does less |
| the cases expand `inputs/` to the same number of items, and the probe to the same code | the same |
| the sources are committed, and did not change during the run (`just bench` only) | results that cannot be reproduced |

The flags leave out what only names a crate, its files or its dependencies, and
output options. Features and editions come from each crate's own manifest, so
they can be different in the crates that are compared. `results.json` records
them.

`just bench` first runs the self-test. It makes five unfair builds and requires
each to be refused for the right reason: one case with another profile, one with
flags from a cargo configuration, every case with the same wrong flags, an
edited third-party crate, and one case with another macro.

The check for macros cannot see a difference inside a macro. Before you add a
case, compare the features of the released derive with the port's.

They show that the cases do the same work, but do not replace the full test
suites.

## What is measured

- **Clean build and rebuild**: CPU and elapsed time for cargo and everything it
  starts. Cargo does not look for changes in vendored crates, so a rebuild
  removes the derive's output first. It includes building the small app again.
- **Parser and derive crates**: CPU time of their rustc processes, from the
  same clean build, which also records the flags. Its rustc wrapper is the
  compiled `wrapper.rs`: it added about 15 ms to a clean build of miette's
  cases, about 1 ms for each rustc that Cargo starts.
- **Expansion**: CPU time for rustc to start and expand many copies of an input.
- **Size**: the stripped dylib, and the code in it. Dylibs are padded, so a small
  change in code can make a large difference in file size, or none.

The order of the cases changes every round. Each change from syn is calculated
within one round. In `RESULTS.md`, a time only counts as lower or higher if it is
so in every round, and only with 5 rounds or more. `just bench` does not accept
fewer.

## Moving to another toolchain

1. Run `just bench-accept-flags` with the new toolchain.
2. Review every change in `expected.json`, and find out why it changed.
3. Commit it on its own, then run `just bench`.
