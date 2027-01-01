# thiserror-native

A port of [thiserror](https://github.com/dtolnay/thiserror) 2.0.21, from syn
to winnow-syn. The derive's code lives in `thiserror-impl`, the proc-macro
crate of the same project. The version matches the runtime: its build script
names the private module `__private<patch>` after its own patch version, and
the port emits the same name from its own `CARGO_PKG_VERSION_PATCH`.

Upstream is MIT OR Apache-2.0. The port builds as the released derive does:
without syn's `full` feature, it scans format arguments with its own state
machine rather than parsing them as expressions.
[tools/thiserror-suite/run.sh](../../tools/thiserror-suite/run.sh) runs
thiserror's own tests with this port.

`publish = false`: it exists to be benchmarked against the released derive
([bench/](../../bench/README.md), [results](../../bench/RESULTS.md)) and tested
in this tree. Behavior differences are recorded in
[docs/CHECKLIST.md](../../docs/CHECKLIST.md).
