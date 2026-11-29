#!/usr/bin/env python3
"""Write the derive-port benchmark figure: bench_graph.py docs/performance.svg

Numbers are from the released-crate re-measure in
../deserde-test/{args-check,derive-check}/BENCH.md. A is the shim-based port,
B the native winnow-syn port."""
import sys
from svg_theme import STYLE

FONT = "ui-sans-serif,system-ui,Segoe UI,Helvetica,Arial,sans-serif"
W, X0, PLOT, ROW, BAR, SIZE = 720, 116, 480, 28, 16, 13
PANELS = [
    ("derive rebuild, plain release (higher is better)", 1.5,
     ["0", "0.5×", "1.0× syn", "1.5×"],
     [("syn", 1.0, "1.00×", "muted"), ("A (shim)", 1.299, "1.30×", "green"),
      ("B (native)", 1.169, "1.17×", "partial"), ("syn", 1.0, "1.00×", "muted"),
      ("A (shim)", 1.403, "1.40×", "green"), ("B (native)", 1.386, "1.39×", "partial")]),
    ("stripped proc-macro dylib (lower is better)", 100.0,
     ["0", "25%", "50%", "75%", "100% syn"],
     [("syn", 100.0, "100%", "muted"), ("A (shim)", 71.5, "72%", "green"),
      ("B (native)", 67.7, "68%", "partial"), ("syn", 100.0, "100%", "muted"),
      ("A (shim)", 75.7, "76%", "green"), ("B (native)", 78.0, "78%", "partial")]),
]
out = []


def text(x, y, s, anchor="start", colour="muted", weight=None, centred=False):
    w = f' font-weight="{weight}"' if weight else ""
    c = ' dominant-baseline="central"' if centred else ""
    out.append(
        f'<text x="{x:.1f}" y="{y:.1f}" font-family="{FONT}" font-size="{SIZE}" '
        f'class="wa-{colour}" text-anchor="{anchor}"{c}{w}>{s}</text>')


y = 8
for title, maximum, ticks, rows in PANELS:
    text(10, y + 14, title, colour="accent", weight=600)
    top, bottom = y + 30, y + 30 + ROW * len(rows)
    for i, tick in enumerate(ticks):
        x = X0 + i * PLOT / (len(ticks) - 1)
        out.append(f'<line x1="{x:.1f}" y1="{top}" x2="{x:.1f}" y2="{bottom}" '
                   f'class="wa-grid" stroke-width="1"/>')
        text(x, bottom + 16, tick, "middle")
    for n, (name, value, label, colour) in enumerate(rows):
        ry = top + n * ROW + (ROW - BAR) // 2
        width = value / maximum * PLOT
        text(X0 - 8, ry + BAR / 2, name, "end", centred=True)
        out.append(f'<rect x="{X0}" y="{ry}" width="{width:.1f}" height="{BAR}" '
                   f'rx="2" class="wa-{colour}"/>')
        text(X0 + width + 6, ry + BAR / 2, label, centred=True)
    y = bottom + 36

text(X0 + PLOT / 2, y + 4, "args-derive above, deser-derive below; A = shim port, B = native port",
     "middle")
H = y + 16
svg = (f'<svg xmlns="http://www.w3.org/2000/svg" class="wa-figure" width="1024" '
       f'height="{round(H * 1024 / W)}" viewBox="0 0 {W} {H}" role="img" '
       f'aria-label="Derive rebuild speed and proc-macro dylib size: syn versus '
       f'winnow-syn ports A and B.">\n{STYLE}\n'
       f'<rect width="{W}" height="{H}" fill="none"/>\n' + "\n".join(out) + "\n</svg>\n")
open(sys.argv[1], "w").write(svg)
