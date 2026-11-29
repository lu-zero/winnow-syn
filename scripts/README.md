# Generated figures

```
python3 scripts/bench_graph.py docs/performance.svg
```

- `svg_theme.py` is the palette from `../../winnow-args/scripts/svg_theme.py`,
  scoped to the figure so the same SVG works as an image and inline in the
  site. It follows the system light/dark scheme.
- `bench_graph.py` draws the derive-port figure in the README. The numbers are
  copied from the released-crate tables in
  `../deserde-test/{args-check,derive-check}/BENCH.md`; update them after a new
  measurement. **A** is the shim-based port, **B** the native winnow-syn port.
