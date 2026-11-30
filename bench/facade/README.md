# Facade benchmark

Builds one function-like macro, `probe.rs`, against syn 3.0.6 and against
`winnow-syn-compat`. Only the `syn` dependency changes. The macro uses most of
the kernel: `Parse`, `Token!`, `peek`, the group macros, `Punctuated`, literals,
`parse_quote!`, errors and `parse_macro_input!`.

| version | what it depends on |
|---|---|
| `floor` | only `proc-macro2` and `quote`; it parses nothing |
| `syn-kernel` | syn with `clone-impls`, `parsing`, `printing` and `proc-macro`, **the fair comparison** |
| `syn-default` | syn with its default features, which add the derive grammar |
| `compat` | the facade, which has no grammar yet |

```sh
./run.py --rounds 15 --cpus 96-103 --json results.json
```

| profile | optimization |
|---|---|
| `dev` | none. Cargo's default for macros used as dependencies, even with `--release` |
| `optimized` | `opt-level = 3` for the macro and all of its dependencies |

`--release` is not used. For a macro that is built directly, it only optimizes
the macro and not its dependencies.

## Results, 2026-11-30

Medians of 15 rounds. rustc 1.100.0 on an Ampere-1a, 8 pinned cores of 128, on
a shared machine with a load of 45-92 and the `schedutil` governor. Every
version had the same conditions, and the order rotated each round. Ranges are
in `results.json`. Before any timing was reported, the three parsing versions
expanded the 4,000 test invocations to the same code.

| `dev` | floor | syn-kernel | compat | syn-default |
|---|---:|---:|---:|---:|
| clean build, wall (s) | 0.66 | 1.21 | 1.19 | 1.79 |
| clean build, CPU (s) | 0.92 | 1.59 | **2.06** | 2.40 |
| rebuild of the macro, wall (s) | 0.13 | 0.22 | 0.23 | 0.24 |
| 4,000 expansions, CPU (s) | 0.19 | 0.56 | **0.62** | 0.56 |
| code in the dylib (KiB) | 277 | 446 | 462 | 445 |
| target directory (MiB) | 4.3 | 8.7 | 11.7 | 13.2 |

| `optimized` | floor | syn-kernel | compat | syn-default |
|---|---:|---:|---:|---:|
| clean build, wall (s) | 1.32 | 2.06 | 2.06 | 3.75 |
| clean build, CPU (s) | 2.53 | 5.09 | **5.82** | 12.65 |
| rebuild of the macro, wall (s) | 0.21 | 0.41 | 0.40 | 0.42 |
| 4,000 expansions, CPU (s) | 0.18 | 0.29 | 0.29 | 0.30 |
| code in the dylib (KiB) | 249 | 345 | 346 | 345 |
| target directory (MiB) | 3.5 | 7.3 | 10.4 | 11.2 |

Stripped dylibs are the same size in all three parsing versions: 713 KiB in
`dev` and 521 KiB in `optimized`. Segments are padded to 64 KiB, so compare the
code instead. Expansion times include starting rustc. Peak memory is in
`results.json`, but it moves in steps of about 16 MB and does not separate
`syn-kernel` from `compat`.

Median CPU time to compile each crate, over 9 separate clean builds, in
seconds. The script does not measure this.

| | syn-kernel | compat | syn-default |
|---|---|---|---|
| `dev` | syn 0.58 | compat 0.52 + winnow 0.53 | syn 1.43 |
| `optimized` | syn 2.03 | compat 2.09 + winnow 0.71 | syn 9.77 |

## What it means

- **The kernel gains nothing over the same part of syn.** Wall time and
  rebuilds are about the same. A clean build uses 30% more CPU in `dev` and 14%
  more when optimized, and writes 3 MiB more to the target directory.
- **Compiling winnow is the extra cost.** The kernel compiles about as fast as
  syn's, and uses few of winnow's combinators.
- **Unoptimized expansion is slower**: 0.43 s above the floor instead of 0.37 s,
  about 16%. Optimized, there is no difference.
- **Dylibs are about the same size.** `compat` has 16 KiB more code in `dev` and
  1 KiB more when optimized. This macro gets no smaller without a grammar: the
  linker already drops the parts of syn that it does not use.
- **`compat` is faster than `syn-default` only because it has no grammar.** That
  is not a gain yet. It is the budget below.

Only the grammar could still save time. This is the CPU time it can take to
compile before the facade costs as much as default syn:

| | syn's derive grammar | budget for ours |
|---|---:|---:|
| `dev` | 0.85 s | 0.38 s (45%) |
| `optimized` | 7.74 s | 6.97 s (90%) |

For reference, the current winnow-syn library compiles in 0.70 s in `dev` and
3.59 s optimized with its `derive` feature, or 1.53 s and 7.82 s with `expr` and
`meta` too. That includes its own token helpers, which the facade would not
need twice. But it keeps less detail than syn's AST, which the facade has to
match. Neither makes the `dev` budget likely. Optimized, it depends on how much
of the expression grammar is needed.
