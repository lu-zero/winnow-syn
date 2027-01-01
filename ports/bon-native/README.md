# bon-native

A port of [bon-macros] 3.10.3, the proc-macro crate behind
[bon](https://github.com/elastio/bon), from syn to winnow-syn. It matches the
released derive's runtime behavior and its compile-fail UI diagnostics
byte-for-byte: all 37 of bon's own cases plus four fn-argument cases, diffed
against the released bon-macros 3.10.3, and bon's 206 integration tests.

[bon-macros]: https://crates.io/crates/bon-macros/3.10.3

Parsing uses winnow-syn instead of syn, the meta-derive layer in
`winnow_syn::meta` replaces `darling`, and `winnow_syn::pretty` replaces
`prettyplease`. Upstream is MIT OR Apache-2.0; `LICENSE-MIT` and
`LICENSE-APACHE` are the upstream license files, [PROVENANCE.md](PROVENANCE.md)
records what was adapted and what changed, and [src/README.md](src/README.md)
is the upstream readme, kept verbatim.

`publish = false`: it exists to be benchmarked against the released derive
([bench/](../../bench/README.md), [results](../../bench/RESULTS.md)) and tested
in this tree.
