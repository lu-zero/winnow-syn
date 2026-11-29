# Generated figures

```
python3 scripts/bench_graph.py docs/performance.svg
```

- `svg_theme.py` is the palette from the `winnow-args` project, scoped to the
  figure so the same SVG works as an image and inline in the site. It follows
  the system light/dark scheme.
- `bench_graph.py` draws the derive-port figure in the README. The numbers are
  copied from [docs/BENCH.md](../docs/BENCH.md); update them after a new
  measurement. **A** is the shim-based port, **B** the native winnow-syn port.
