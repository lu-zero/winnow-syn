#!/bin/sh
# Extract the crates.txt pins missing from a registry's src directory, so
# `just compare` compares the pinned versions. Each crate comes from the
# cargo cache when possible and from crates.io otherwise. No cargo markers
# are written: cargo re-extracts a directory without .cargo-ok when it needs
# one, so a later build heals the directory itself.
set -eu

if [ $# -lt 1 ]; then
    echo "usage: $0 REGISTRY [CRATES_LIST]" >&2
    exit 2
fi

registry=$1
list=${2:-"$(dirname "$0")/crates.txt"}
cache="$(dirname "$(dirname "$registry")")/cache/$(basename "$registry")"
tmp=
trap '[ -z "$tmp" ] || rm -f "$tmp"' EXIT

while read -r entry || [ -n "$entry" ]; do
    [ -z "$entry" ] && continue
    [ -d "$registry/$entry" ] && continue
    crate="$cache/$entry.crate"
    if [ ! -f "$crate" ]; then
        name="${entry%%-[0-9]*}"
        version="${entry#"$name"-}"
        echo "sync-registry: downloading $entry" >&2
        tmp=$(mktemp)
        curl -fsSL "https://crates.io/api/v1/crates/$name/$version/download" -o "$tmp"
        crate=$tmp
    fi
    tar xzf "$crate" -C "$registry"
    if [ -n "$tmp" ]; then
        rm -f "$tmp"
        tmp=
    fi
    if [ ! -d "$registry/$entry" ]; then
        echo "sync-registry: $entry did not extract" >&2
        exit 1
    fi
done < "$list"
