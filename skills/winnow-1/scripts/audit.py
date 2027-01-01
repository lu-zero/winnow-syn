#!/usr/bin/env python3
"""Counts signs of stale or hand-written parsing in winnow code.

    audit.py [--lines] PATH...

Each match is a place to read, not a proven problem: the skill says when a
pattern is right.  `--lines` prints every match.  Code from the first
`#[cfg(test)]` in a column of its own to the end of the file is skipped.
"""

import re
import sys
from pathlib import Path

# Name, regex, and what to check.
PATTERNS = [
    ("old names", r"\b(PResult|IResult|unpeek|ErrorKind|from_error_kind)\b|\bLocated\b",
     "removed by 1.0; see references/migration.md"),
    ("errors built as ErrMode", r"ErrMode::(Backtrack|Cut|Incomplete)",
     "does anything use cut_err or Partial? if not, ErrMode can go"),
    ("modal types", r"\b(ModalResult|ModalParser)\b", "the same"),
    ("commits", r"\bcut_err\b|\.cut\(\)", "are there any, if the types are modal?"),
    ("&[T] as the input", r"type \w+<'(\w+)> = &'\1 \[", "use TokenSlice: &[T] clones each token"),
    ("owned token closures", r"\bany(::<[^>]*>)?\s*\.verify_map\(\s*(move )?\|\w+: (?!&)", "the same"),
    ("cursor moved by hand", r"\*?\b\w+ = &\*?\w+\[[^\]]*\.\.", "take, preceded, or another parser"),
    ("lookahead by hand", r"\.first\(\)|\.get\([012]\)|\b(input|sub|rest|tokens|i)\[[012]\]",
     "peek, opt, dispatch! or alt"),
    ("loops over the input", r"while (let Some\(\w+\) = \w+\.first\(\)|!\w+\.is_empty\(\))",
     "repeat, separated, take_while or take_till"),
    ("split before parsing", r"\bsplit_\w*(comma|punct)\w*\(", "separated"),
    ("copied, then parsed", r"parse_stream\(\w+\.clone\(\)|token_vec\(\w+\.clone\(\)\)",
     "parse from the borrowed slice"),
    ("parsers run", r"\.parse_next\(", ""),
]


def files(paths):
    for path in map(Path, paths):
        yield from sorted(path.rglob("*.rs")) if path.is_dir() else [path]


def main():
    args = sys.argv[1:]
    show = "--lines" in args
    paths = [a for a in args if a != "--lines"]
    if not paths:
        sys.exit(__doc__)
    counts = dict.fromkeys((name for name, _, _ in PATTERNS), 0)
    total = 0
    for file in files(paths):
        text = re.split(r"(?m)^#\[cfg\(test\)\]\s*$", file.read_text())[0]
        code = re.sub(r"(?m)//.*$", "", text)
        total += sum(bool(line.strip()) for line in code.splitlines())
        for name, regex, _ in PATTERNS:
            for match in re.finditer(regex, code):
                counts[name] += 1
                if show:
                    line = code.count("\n", 0, match.start()) + 1
                    print(f"{file}:{line}: {name}: {match.group().splitlines()[0]}")
    print(f"{total:6}  lines of code, without comments and blank lines")
    for name, _, hint in PATTERNS:
        print(f"{counts[name]:6}  {name}" + (f"  ({hint})" if hint and counts[name] else ""))


if __name__ == "__main__":
    main()
