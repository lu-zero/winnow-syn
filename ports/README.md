# Ports

The crates in this directory are ports of released proc-macro crates, rebuilt
on winnow-syn instead of syn. Each one matches its upstream's observable
behavior — the generated code, the accepted attributes, the diagnostics — and
is benchmarked against the released derive as the only dependency of a small
app; [bench/README.md](../bench/README.md) explains how the comparison stays
fair and [bench/RESULTS.md](../bench/RESULTS.md) has the numbers.

![How the derives compare with syn](../docs/performance.svg)

| port | upstream | version matched | license |
|---|---|---|---|
| [args-native](args-native/README.md) | [winnow-args-derive](https://github.com/lu-zero/winnow-args) | 0.6.8 | MIT OR Apache-2.0 |
| [bon-native](bon-native/README.md) | [bon-macros](https://github.com/elastio/bon) | 3.10.3 | MIT OR Apache-2.0 |
| [deser-native](deser-native/README.md) | [deser-derive](https://github.com/mitsuhiko/deser) | 0.10.2 | Apache-2.0 |
| [miette-native](miette-native/README.md) | [miette-derive](https://github.com/zkat/miette) | 7.6.0 | Apache-2.0 |
| [thiserror-native](thiserror-native/README.md) | [thiserror](https://github.com/dtolnay/thiserror) | 2.0.21 | MIT OR Apache-2.0 |

All of them are `publish = false`: they exist to be benchmarked and tested in
this tree, not to be published. A port that adapts upstream source keeps the
upstream license files and credit; [bon-native/PROVENANCE.md](bon-native/PROVENANCE.md)
shows the format. Behavior differences that remain are recorded in
[docs/CHECKLIST.md](../docs/CHECKLIST.md).
