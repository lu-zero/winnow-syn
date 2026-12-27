#!/usr/bin/env bash
# release.sh — cut a winnow-syn release end to end.
#
# Usage: scripts/release.sh [--dry-run] [--yes] [--skip-push]
#   --dry-run      print the plan and validate packaging; change nothing
#   --yes, -y      skip the confirmation before the irreversible steps
#   --skip-push    origin/main already carries the `chore: release $VERSION` commit
#   --help, -h     show this help
#
# The version bump commit (`chore: release $VERSION` touching winnow-syn/Cargo.toml,
# CHANGELOG.md, ports/*/Cargo.toml, bench/cases/*/Cargo.toml and the lockfiles)
# is prepared BEFORE running this script. This script then: validates the tree
# (clean, changelog section present, just check green), pushes the release commit
# if local main is ahead and has no diverged commits, tags v$VERSION on the tip of
# origin/main, publishes winnow-syn to crates.io, renders the release card, and
# creates the GitHub release with the changelog section as notes and the card
# attached.
#
# Requires: cargo (logged in to crates.io), gh (authenticated), curl, jq, git, just.
# Safe to re-run after a partial failure: pushed commits, tags, published crates
# and existing releases are detected and skipped.
#
# CRITICAL SAFETY PROPERTY: this script NEVER runs `git reset --hard` or
# `git branch -f` when local main has commits that are not on origin/main.
# Unpushed local work is detected and left untouched. See sync_local_main.

set -euo pipefail

cd "$(dirname "$0")/.."

CRATE=winnow-syn
BRANCH=main
UA='winnow-syn-release-script (https://github.com/lu-zero/winnow-syn)'

DRY_RUN=no ASSUME_YES=no SKIP_PUSH=no

die() { echo "release.sh: $*" >&2; exit 1; }
log() { printf '  %s\n' "$*"; }

usage() { sed -n '2,/^$/p' "$0" | sed 's/^# \{0,1\}//'; }

parse_args() {
    while [ $# -gt 0 ]; do
        case "$1" in
            --dry-run)   DRY_RUN=yes; shift ;;
            --yes|-y)    ASSUME_YES=yes; shift ;;
            --skip-push) SKIP_PUSH=yes; shift ;;
            --help|-h)   usage; exit 0 ;;
            *)           die "unknown flag: $1 (try --help)" ;;
        esac
    done
}

# The crate version from winnow-syn/Cargo.toml [package] section.
crate_version() {
    awk '/^\[package\]/ {f=1; next}
         /^\[/ {f=0}
         f && /^version[[:space:]]*=/ {sub(/^[^=]*= */, ""); gsub(/"/, ""); print; exit}' \
        "$CRATE/Cargo.toml"
}

# The release notes are the version's section of CHANGELOG.md, heading excluded.
changelog_notes() { # $1=version $2=outfile
    awk -v v="$1" '
        index($0, "## " v " (") == 1 {f=1; next}
        /^## / {f=0}
        f {print}
    ' CHANGELOG.md > "$2"
    [ -s "$2" ] || die "no changelog section for $1 in CHANGELOG.md"
}

crate_newest() { # newest version on crates.io, empty on error
    curl -s -H "User-Agent: $UA" "https://crates.io/api/v1/crates/$CRATE" \
        | jq -r '.crate.newest_version // empty' 2>/dev/null || true
}

tag_exists() { git ls-remote --exit-code --tags origin "refs/tags/v$1" >/dev/null 2>&1; }

release_exists() { gh release view "v$1" >/dev/null 2>&1; }

# Classify a `cargo publish` failure: already / index-lag / other.
classify_failure() {
    if printf '%s' "$1" | grep -qiE 'already (published|exists)|409'; then echo already
    elif printf '%s' "$1" | grep -q "candidate versions found which didn't match"; then echo index-lag
    else echo other; fi
}

INDEX_LAG_RETRIES=${INDEX_LAG_RETRIES:-12}
INDEX_LAG_WAIT=${INDEX_LAG_WAIT:-30}

publish_crate() {
    local attempt=0 out kind
    local newest; newest=$(crate_newest)
    if [ "$newest" = "$VERSION" ]; then
        log "SKIP $CRATE $VERSION (already on crates.io)"
        return 0
    fi
    while :; do
        if out=$(CARGO_TARGET_DIR="$(mktemp -d)" cargo publish -p "$CRATE" 2>&1); then
            log "OK   $CRATE $VERSION published"
            return 0
        fi
        kind=$(classify_failure "$out")
        case "$kind" in
            already)
                log "SKIP $CRATE $VERSION (already on crates.io)"
                return 0
                ;;
            index-lag)
                attempt=$((attempt + 1))
                if [ "$attempt" -le "$INDEX_LAG_RETRIES" ]; then
                    log "WAIT $CRATE $VERSION: index lag, retry $attempt/$INDEX_LAG_RETRIES in ${INDEX_LAG_WAIT}s"
                    sleep "$INDEX_LAG_WAIT"
                    continue
                fi
                ;;
        esac
        log "FAIL $CRATE $VERSION"
        printf '%s\n' "$out" | sed 's/^/     /' >&2
        return 1
    done
}

packaging_dry_run() {
    local out kind
    # Use a temp target dir to avoid broken symlinks in the local environment.
    if out=$(CARGO_TARGET_DIR="$(mktemp -d)" cargo publish -p "$CRATE" --dry-run 2>&1); then
        log "OK   $CRATE $VERSION packaging valid"
        return 0
    fi
    kind=$(classify_failure "$out")
    case "$kind" in
        already)
            log "OK   $CRATE $VERSION already on crates.io (packaging was valid at publish time)"
            return 0
            ;;
        index-lag)
            log "OK   $CRATE $VERSION packaging valid (dep not on registry yet)"
            return 0
            ;;
    esac
    log "FAIL $CRATE $VERSION packaging invalid"
    printf '%s\n' "$out" | sed 's/^/     /' >&2
    return 1
}

# Verify origin/main tip is the release commit.
check_tip() {
    local subject
    subject=$(git log -1 --format=%s "origin/$BRANCH")
    [ "$subject" = "chore: release $VERSION" ] \
        || die "origin/$BRANCH tip is '$subject', expected 'chore: release $VERSION'"
}

# Push the release commit if local main is strictly ahead of origin/main.
# REFUSES to push if local main has diverged (has commits not on origin that
# are not the release commit). NEVER destroys local work.
push_release_commit() {
    git fetch -q origin "$BRANCH"

    local ahead behind
    ahead=$(git rev-list --count "origin/$BRANCH..$BRANCH" 2>/dev/null || echo 0)
    behind=$(git rev-list --count "$BRANCH..origin/$BRANCH" 2>/dev/null || echo 0)

    if [ "$ahead" -eq 0 ]; then
        log "local $BRANCH is up to date with origin/$BRANCH"
        return 0
    fi

    if [ "$behind" -gt 0 ]; then
        die "local $BRANCH has diverged from origin/$BRANCH ($ahead ahead, $behind behind). Rebase or merge first; this script will not destroy local work."
    fi

    # Local is strictly ahead. Verify the tip is the release commit.
    local subject
    subject=$(git log -1 --format=%s "$BRANCH")
    [ "$subject" = "chore: release $VERSION" ] \
        || die "local $BRANCH tip is '$subject', expected 'chore: release $VERSION'"

    # Verify ALL ahead commits are the release commit (should be exactly 1).
    [ "$ahead" -eq 1 ] \
        || die "local $BRANCH is $ahead commits ahead, expected exactly 1 (the release commit)"

    if [ "$DRY_RUN" = no ]; then
        git push -q origin "$BRANCH"
        log "pushed $BRANCH ($VERSION release commit)"
    else
        log "would push $BRANCH (dry-run)"
    fi
}

# Sync local main to origin/main AFTER the release is done.
# CRITICAL: never destroys unpushed local commits. If local main has unique
# commits, they are left untouched and a warning is printed.
sync_local_main() {
    git fetch -q origin "$BRANCH"
    git show-ref --verify --quiet "refs/heads/$BRANCH" || return 0

    if [ -n "$(git rev-list "origin/$BRANCH..$BRANCH" 2>/dev/null)" ]; then
        log "WARNING: local $BRANCH has unpushed commits; left untouched."
        log "         Inspect with: git log origin/$BRANCH..$BRANCH"
    elif [ "$(git rev-parse --abbrev-ref HEAD)" = "$BRANCH" ]; then
        git reset -q --hard "origin/$BRANCH"
        log "local $BRANCH synced to origin/$BRANCH"
    else
        git branch -f "$BRANCH" "origin/$BRANCH"
        log "local $BRANCH fast-forwarded to origin/$BRANCH"
    fi
}

tag_and_push() {
    if tag_exists "$VERSION"; then
        log "tag v$VERSION already pushed"
        return 0
    fi
    git tag -a "v$VERSION" -m "$CRATE $VERSION" "origin/$BRANCH"
    git push -q origin "v$VERSION"
    log "tagged v$VERSION on $(git rev-parse --short origin/$BRANCH) and pushed"
}

render_card() {
    if [ "$DRY_RUN" = yes ]; then
        log "would render release card (dry-run)"
        return 0
    fi
    just release-card "$VERSION" >/dev/null 2>&1 \
        || log "WARNING: release card rendering failed (resvg/rsvg-convert missing?)"
    [ -f release.png ] && log "release card rendered: release.png" \
        || log "WARNING: release.png not found"
}

create_release() {
    if release_exists "$VERSION"; then
        log "release v$VERSION already exists: $(gh release view "v$VERSION" --json url --jq .url)"
        return 0
    fi
    local notes
    notes=$(mktemp)
    changelog_notes "$VERSION" "$notes"
    if [ -f release.png ]; then
        gh release create "v$VERSION" --title "$CRATE $VERSION" --notes-file "$notes" release.png >/dev/null
    else
        gh release create "v$VERSION" --title "$CRATE $VERSION" --notes-file "$notes" >/dev/null
    fi
    rm -f "$notes"
    log "created release: $(gh release view "v$VERSION" --json url --jq .url)"
}

verify() {
    local newest
    newest=$(crate_newest)
    [ "$newest" = "$VERSION" ] || die "verify: $CRATE is $newest on crates.io, expected $VERSION"
    release_exists "$VERSION" || die "verify: GitHub release v$VERSION missing"
    log "verified: $CRATE at $VERSION on crates.io, release v$VERSION published"
}

print_plan() {
    local newest action tag_action rel_action push_action
    echo "Plan for $CRATE $VERSION:"
    if [ "$SKIP_PUSH" = yes ]; then
        log "skip push (--skip-push: origin/$BRANCH already has the release commit)"
    else
        push_action=$(git rev-list --count "origin/$BRANCH..$BRANCH" 2>/dev/null || echo "?")
        log "push release commit: $push_action commit(s) ahead of origin/$BRANCH"
    fi
    if tag_exists "$VERSION"; then tag_action=skip; else tag_action=create; fi
    if release_exists "$VERSION"; then rel_action=skip; else rel_action=create; fi
    log "tag v$VERSION on origin/$BRANCH: $tag_action"
    newest=$(crate_newest)
    if [ "$newest" = "$VERSION" ]; then action=skip; else action=publish; fi
    log "cargo publish -p $CRATE: $action (crates.io has ${newest:-none})"
    log "render release card: release.png"
    log "GitHub release '$CRATE $VERSION' on v$VERSION with changelog notes + card: $rel_action"
}

main() {
    parse_args "$@"

    local tool
    for tool in cargo gh curl jq git just; do
        command -v "$tool" >/dev/null 2>&1 || die "$tool not found in PATH"
    done
    [ -f "$CRATE/Cargo.toml" ] || die "no $CRATE/Cargo.toml — run from the repo root"

    # Untracked files (target/, todo/, this script) do not affect what gets released.
    [ -z "$(git status --porcelain --untracked-files=no)" ] \
        || die "working tree has uncommitted changes:
$(git status --porcelain --untracked-files=no)"

    local VERSION
    VERSION=$(crate_version)
    [ -n "$VERSION" ] || die "no version in $CRATE/Cargo.toml [package] section"

    # Fail early if the changelog lags the version.
    local notes
    notes=$(mktemp)
    changelog_notes "$VERSION" "$notes"
    rm -f "$notes"

    print_plan

    if [ "$DRY_RUN" = yes ]; then
        echo
        echo "Dry-run: validating packaging only, nothing is pushed, tagged, published or released."
        packaging_dry_run
        return $?
    fi

    if [ "$ASSUME_YES" = no ]; then
        echo
        echo "This pushes, tags, publishes to crates.io and creates a GitHub release."
        printf "Type 'yes' to proceed: "
        local ans
        read -r ans || die "no confirmation (stdin closed — pass --yes)"
        [ "$ans" = yes ] || { echo "aborted."; exit 1; }
    fi
    echo

    # Run the full check suite before anything irreversible.
    # Use a temp target dir to avoid broken symlinks in the local environment.
    log "running just check..."
    CARGO_TARGET_DIR="$(mktemp -d)" just check >/dev/null 2>&1 || die "just check failed — fix before releasing"
    log "just check passed"

    if [ "$SKIP_PUSH" = no ]; then
        push_release_commit
        git fetch -q origin "$BRANCH"
    fi
    check_tip

    tag_and_push
    publish_crate
    render_card
    create_release
    sync_local_main
    verify

    echo
    echo "Released $CRATE $VERSION: https://github.com/lu-zero/$CRATE/releases/tag/v$VERSION"
}

main "$@"
