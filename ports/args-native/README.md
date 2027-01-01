# args-native

A port of [winnow-args-derive] 0.6.8, the derive behind
[winnow-args](https://github.com/lu-zero/winnow-args), from syn to winnow-syn.
0.6.8 is the last release whose derive is syn-based; 0.6.9's derive is built
on winnow-syn itself, so this port cannot follow upstream past it.

[winnow-args-derive]: https://crates.io/crates/winnow-args-derive/0.6.8

Upstream is MIT OR Apache-2.0. The port is `publish = false`: it exists to be
benchmarked against the released derive ([bench/](../../bench/README.md),
[results](../../bench/RESULTS.md)) and tested in this tree. The differences
that remain are error message texts and spans, recorded in
[docs/CHECKLIST.md](../../docs/CHECKLIST.md).
