# miette-native

A port of [miette-derive] 7.6.0, the derive behind
[miette](https://github.com/zkat/miette), from syn to winnow-syn.

[miette-derive]: https://crates.io/crates/miette-derive/7.6.0

Upstream is Apache-2.0. [tools/miette-suite/run.sh](../../tools/miette-suite/run.sh)
runs miette 7.6.0's own tests with this port, from a git clone since the
published crate has none, and compares expansions and error messages with the
released derive on the cases in `tools/miette-suite/`. The bench input has no
`url(docsrs)`: it reads `CARGO_PKG_NAME`, which only Cargo sets.

`publish = false`: it exists to be benchmarked against the released derive
([bench/](../../bench/README.md), [results](../../bench/RESULTS.md)) and tested
in this tree. Behavior differences are recorded in
[docs/CHECKLIST.md](../../docs/CHECKLIST.md).
