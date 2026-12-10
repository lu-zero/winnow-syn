#!/usr/bin/env python3
"""Draws docs/performance.svg and docs/features.svg.

usage: tools/docs_svgs.py

The performance figure reads bench/results.json, so run `just bench` first.
The feature figure is the data in FEATURES and VARIANTS below, which comes from
docs/CHECKLIST.md: update both when the checklist changes.
"""

import json
import statistics
from pathlib import Path
from xml.sax.saxutils import escape

ROOT = Path(__file__).resolve().parent.parent
PERF_WIDTH = 1100
FEATURE_WIDTH = 1040
FONT = ("-apple-system, BlinkMacSystemFont, 'Segoe UI', Helvetica, Arial, "
        "'Liberation Sans', 'DejaVu Sans', sans-serif")
MONO = ("ui-monospace, SFMono-Regular, Menlo, Consolas, 'Liberation Mono', "
        "'DejaVu Sans Mono', monospace")
INK = "#1f2328"
MUTED = "#59636e"
GRID = "#d8dee4"

FAMILIES = [
    ("winnow-args", "args-syn", "args-b"),
    ("deser", "deser-syn", "deser-b"),
    ("thiserror", "thiserror-syn", "thiserror-b"),
    ("miette", "miette-syn", "miette-b"),
    ("facade probe", "probe-syn", "probe-compat"),
]
PROFILES = ["dev", "release", "optimized"]
METRICS = [
    ("clean_cpu", "clean build"),
    ("rebuild_cpu", "rebuild"),
    ("expand_cpu", "expansion"),
    ("stripped_kib", "dylib"),
]

# syn 3.0.6 variant counts against ours, from docs/CHECKLIST.md.
VARIANTS = [
    ("Expr", 40, 40),
    ("Item", 16, 15),
    ("Pat", 18, 15),
    ("Type", 15, 20),
    ("Lit", 9, 9),
]

# What the syn API has, and where. "facade" is compat/, "native" is the crate.
FEATURES = [
    ("parse_quote!", True, False),
    ("Punctuated", True, False),
    ("lookahead", False, False),
    ("visitors", False, False),
    ("syn::File", False, False),
]


def text(x, y, value, size=14, fill=INK, weight="normal", anchor="start", family=FONT):
    return (
        f'<text x="{x}" y="{y}" font-family="{family}" font-size="{size}" '
        f'font-weight="{weight}" fill="{fill}" text-anchor="{anchor}">{escape(value)}</text>'
    )


def rect(x, y, w, h, fill, rx=6, stroke=None):
    stroke_attr = f' stroke="{stroke}"' if stroke else ""
    return f'<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{rx}" fill="{fill}"{stroke_attr}/>'


def svg(width, height, body):
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" '
        f'viewBox="0 0 {width} {height}" role="img">\n'
        '<rect width="100%" height="100%" fill="#ffffff"/>\n' + "\n".join(body) + "\n</svg>\n"
    )


def delta(profile, syn, port, key):
    a = SAMPLES[profile][syn][key]
    b = SAMPLES[profile][port][key]
    if len(a) == 1:
        return (b[0] / a[0] - 1) * 100
    return statistics.median([(y / x - 1) * 100 for x, y in zip(a, b)])


def color(percent):
    if percent <= -20:
        return "#0b6b2f", "#ffffff"
    if percent <= -8:
        return "#1f883d", "#ffffff"
    if percent <= -3:
        return "#57ab5a", "#ffffff"
    if percent < 3:
        return "#eaeef2", INK
    if percent < 10:
        return "#d29922", "#1f2328"
    return "#cf222e", "#ffffff"


def performance():
    body = []
    body.append(text(40, 48, "Where the derives stand against syn", 26, INK, "600"))
    body.append(
        text(
            40, 72,
            "Each cell is the median change from syn over 7 rounds: negative is better. "
            "Green is faster, red is slower.",
            14, MUTED,
        )
    )
    left, top, row_h, head_h, row_gap, family_gap = 40, 112, 26, 26, 3, 10
    label_w, cell_w, cell_gap = 190, 190, 14
    x0 = left + label_w + 24
    for column, (_, title) in enumerate(METRICS):
        body.append(text(x0 + column * (cell_w + cell_gap) + cell_w / 2, top - 10,
                         title, 13, MUTED, "600", "middle"))
    y = top
    for name, syn, port in FAMILIES:
        block = head_h + len(PROFILES) * (row_h + row_gap)
        body.append(rect(left, y, label_w, block, "#f6f8fa", 8))
        body.append(text(left + 14, y + 18, name, 15, INK, "600"))
        for row, profile in enumerate(PROFILES):
            ry = y + head_h + row * (row_h + row_gap)
            body.append(text(left + 14, ry + 17, profile, 12, MUTED))
            for column, (key, _) in enumerate(METRICS):
                percent = delta(profile, syn, port, key)
                fill, ink = color(percent)
                cx = x0 + column * (cell_w + cell_gap)
                body.append(rect(cx, ry, cell_w, row_h, fill, 5))
                body.append(text(cx + cell_w / 2, ry + 18, f"{percent:+.1f}%",
                                 13, ink, "600", "middle", MONO))
        y += block + family_gap
    legend = [
        ("\u2264 -20%", "#0b6b2f"), ("-20 to -8%", "#1f883d"), ("-8 to -3%", "#57ab5a"),
        ("-3 to +3%", "#eaeef2"), ("+3 to +10%", "#d29922"), ("\u2265 +10%", "#cf222e"),
    ]
    for i, (label, fill) in enumerate(legend):
        lx = left + i * 150
        body.append(rect(lx, y + 4, 14, 14, fill, 3))
        body.append(text(lx + 20, y + 16, label, 11, MUTED))
    body.append(text(left, y + 44,
                     "The facade probe measures compat/, not a derive: it is the one family "
                     "where the port is behind.", 13, MUTED))
    body.append(text(left, y + 64,
                     "Source: bench/results.json, from `just bench`. Lower is better.",
                     12, MUTED))
    return svg(PERF_WIDTH, y + 84, body)


def features():
    body = []
    body.append(text(40, 48, "Feature comparison", 26, INK, "600"))
    body.append(text(40, 72, "winnow-syn against syn 3.0.6, as recorded in docs/CHECKLIST.md.",
                     14, MUTED))
    left = 40
    body.append(text(left, 116, "Syntax tree variants", 17, INK, "600"))
    body.append(text(left, 136, "Syn's count against ours. Equal counts do not mean equal coverage.", 12, MUTED))
    scale = 6.0
    bar_x, bar_max = left + 90, 260
    for i, (name, theirs, ours) in enumerate(VARIANTS):
        y = 162 + i * 34
        body.append(text(left, y + 15, name, 14, INK, "600", family=MONO))
        body.append(rect(bar_x, y, max(theirs * scale, 2), 12, "#d0d7de", 3))
        body.append(rect(bar_x, y + 14, max(ours * scale, 2), 12, "#0969da", 3))
        body.append(text(bar_x + bar_max + 16, y + 10, f"syn {theirs}", 12, MUTED, family=MONO))
        body.append(text(bar_x + bar_max + 16, y + 24, f"ours {ours}", 12, MUTED, family=MONO))
    body.append(rect(bar_x - 2, 330, 14, 10, "#d0d7de", 2))
    body.append(text(bar_x + 18, 339, "syn", 11, MUTED))
    body.append(rect(bar_x + 56, 330, 14, 10, "#0969da", 2))
    body.append(text(bar_x + 76, 339, "winnow-syn", 11, MUTED))

    x = 700
    body.append(text(x, 116, "API surface", 17, INK, "600"))
    body.append(text(x, 136, "syn has all of these.", 12, MUTED))
    body.append(text(x + 180, 160, "native", 12, MUTED, "600", "middle"))
    body.append(text(x + 280, 160, "facade", 12, MUTED, "600", "middle"))
    for i, (name, facade, native) in enumerate(FEATURES):
        y = 176 + i * 30
        body.append(text(x, y + 14, name, 13, INK, family=MONO))
        for column, present in ((180, native), (280, facade)):
            cx = x + column - 11
            body.append(rect(cx, y, 22, 20, "#1f883d" if present else "#eaeef2", 4))
            if present:
                body.append(
                    f'<path d="M {cx + 5} {y + 10} l 4 4 l 8 -9" fill="none" '
                    'stroke="#ffffff" stroke-width="2.5" stroke-linecap="round" '
                    'stroke-linejoin="round"/>'
                )
            else:
                body.append(f'<line x1="{cx + 6}" y1="{y + 10}" x2="{cx + 16}" '
                            f'y2="{y + 10}" stroke="{MUTED}" stroke-width="2.5" '
                            'stroke-linecap="round"/>')

    body.append(text(left, 380,
                     "Grammar coverage: derive input and the full grammar round-trip against syn "
                     "on real crates, with the gaps docs/CHECKLIST.md lists.", 13, MUTED))
    body.append(text(left, 402,
                     "Kept as tokens and parsed on demand: fn bodies, items in blocks, "
                     "const and static initializers, generic defaults, let and arm patterns.",
                     13, MUTED))
    return svg(FEATURE_WIDTH, 432, body)


def main():
    global SAMPLES
    data = json.loads((ROOT / "bench" / "results.json").read_text())
    SAMPLES = data["samples"]
    (ROOT / "docs" / "performance.svg").write_text(performance())
    (ROOT / "docs" / "features.svg").write_text(features())


SAMPLES = {}
if __name__ == "__main__":
    main()
