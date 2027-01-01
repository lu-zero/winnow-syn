#!/usr/bin/env python3
"""Draws docs/performance.svg and docs/features.svg.

usage: tools/docs_svgs.py

The performance figure reads bench/results.json, so run `just bench` first.
"""

import json
import statistics
from pathlib import Path
from xml.sax.saxutils import escape

ROOT = Path(__file__).resolve().parent.parent
FONT = ("-apple-system, BlinkMacSystemFont, 'Segoe UI', Helvetica, Arial, "
        "'Liberation Sans', 'DejaVu Sans', sans-serif")
MONO = ("ui-monospace, SFMono-Regular, Menlo, Consolas, 'Liberation Mono', "
        "'DejaVu Sans Mono', monospace")
INK = "#1f2328"
MUTED = "#59636e"

FAMILIES = [
    ("winnow-args", "args-syn", "args-native"),
    ("deser", "deser-syn", "deser-native"),
    ("thiserror", "thiserror-syn", "thiserror-native"),
    ("miette", "miette-syn", "miette-native"),
    ("bon", "bon-syn", "bon-native"),
]
PROFILES = ["dev", "release", "optimized"]
METRICS = [
    ("clean_cpu", "clean build"),
    ("rebuild_cpu", "rebuild"),
    ("expand_cpu", "expansion"),
    ("stripped_kib", "dylib"),
]

# The drawn extent of the current figure, so the SVG can be cropped to it.
BOUNDS = []


def drawn(x0, y0, x1, y1):
    BOUNDS.append((x0, y0, x1, y1))


def text(x, y, value, size=14, fill=INK, weight="normal", anchor="start", family=FONT):
    width = len(value) * size * (0.60 if family == MONO else 0.62)
    left = x - width / 2 if anchor == "middle" else x - width if anchor == "end" else x
    drawn(left, y - size * 0.8, left + width, y + size * 0.25)
    return (
        f'<text x="{x}" y="{y}" font-family="{family}" font-size="{size}" '
        f'font-weight="{weight}" fill="{fill}" text-anchor="{anchor}">{escape(value)}</text>'
    )


def rect(x, y, w, h, fill, rx=6):
    drawn(x, y, x + w, y + h)
    return f'<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{rx}" fill="{fill}"/>'


def svg(body):
    # One pixel past the estimated ink, so a bearing or a descender is not cut.
    x0 = int(min(b[0] for b in BOUNDS)) - 1
    y0 = int(min(b[1] for b in BOUNDS)) - 1
    x1 = int(max(b[2] for b in BOUNDS)) + 2
    y1 = int(max(b[3] for b in BOUNDS)) + 2
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{x1 - x0}" height="{y1 - y0}" '
        f'viewBox="{x0} {y0} {x1 - x0} {y1 - y0}" role="img">\n'
        f'<rect x="{x0}" y="{y0}" width="{x1 - x0}" height="{y1 - y0}" fill="#ffffff"/>\n'
        + "\n".join(body) + "\n</svg>\n"
    )


# The quick status: parsing states from docs/CHECKLIST.md, and the syn APIs.
PARSING = [
    ("derive input", "no differences from syn"),
    ("full grammar", "round-trips on 86 crates, 1.12M lines"),
]
APIS = [
    ("parse_quote!", True, True),
    ("Punctuated", True, True),
    ("lookahead", False, False),
    ("visitors", True, False),
    ("syn::File", False, False),
]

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
    BOUNDS.clear()
    body = [
        text(40, 44, "Where the derives stand against syn", 26, INK, "600"),
        text(40, 66, "Median change from syn over 7 rounds; negative is better.",
             14, MUTED),
    ]
    left, top, row_h, head_h, row_gap, family_gap = 40, 104, 26, 24, 3, 10
    label_w, cell_w, cell_gap = 170, 150, 12
    x0 = left + label_w + 20
    for column, (_, title) in enumerate(METRICS):
        body.append(text(x0 + column * (cell_w + cell_gap) + cell_w / 2, top - 10,
                         title, 13, MUTED, "600", "middle"))
    y = top
    for name, syn, port in FAMILIES:
        block = head_h + len(PROFILES) * (row_h + row_gap)
        body.append(rect(left, y, label_w, block, "#f6f8fa", 8))
        body.append(text(left + 12, y + 17, name, 15, INK, "600"))
        for row, profile in enumerate(PROFILES):
            ry = y + head_h + row * (row_h + row_gap)
            body.append(text(left + 12, ry + 17, profile, 12, MUTED))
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
        lx = left + i * 140
        body.append(rect(lx, y + 2, 14, 14, fill, 3))
        body.append(text(lx + 20, y + 14, label, 11, MUTED))
    return svg(body)


def features():
    BOUNDS.clear()
    body = [
        text(40, 44, "Coverage against syn 3.0.15", 26, INK, "600"),
        text(40, 66, "A quick status; docs/CHECKLIST.md has every open item.", 14, MUTED),
        text(40, 110, "Parsing", 17, INK, "600"),
    ]
    for i, (name, note) in enumerate(PARSING):
        y = 146 + i * 54
        body.append(f'<circle cx="46" cy="{y - 5}" r="5" fill="#d29922"/>')
        body.append(text(60, y, name, 14, INK, "600"))
        body.append(text(60, y + 20, note, 12, MUTED))
    x = 400
    body.append(text(x, 110, "syn APIs", 17, INK, "600"))
    body.append(text(x + 150, 124, "native", 12, MUTED, "600", "middle"))
    body.append(text(x + 250, 124, "facade", 12, MUTED, "600", "middle"))
    for i, (name, native, facade) in enumerate(APIS):
        y = 146 + i * 30
        body.append(text(x, y, name, 13, INK, family=MONO))
        for column, present in ((150, native), (250, facade)):
            cx = x + column - 11
            body.append(rect(cx, y - 14, 22, 20, "#1f883d" if present else "#eaeef2", 4))
            if present:
                body.append(
                    f'<path d="M {cx + 5} {y - 4} l 4 4 l 8 -9" fill="none" '
                    'stroke="#ffffff" stroke-width="2.5" stroke-linecap="round" '
                    'stroke-linejoin="round"/>'
                )
            else:
                body.append(f'<line x1="{cx + 6}" y1="{y - 4}" x2="{cx + 16}" '
                            f'y2="{y - 4}" stroke="{MUTED}" stroke-width="2.5" '
                            'stroke-linecap="round"/>')
    body.append(text(40, 320, "Ports: 5 derives ported and benchmarked.", 13, MUTED))
    return svg(body)


def main():
    global SAMPLES
    data = json.loads((ROOT / "bench" / "results.json").read_text())
    SAMPLES = data["samples"]
    (ROOT / "docs" / "performance.svg").write_text(performance())
    (ROOT / "docs" / "features.svg").write_text(features())


SAMPLES = {}
if __name__ == "__main__":
    main()
