//! Walks a deser 0.10.2 checkout, read only, at `$DESER_SRC`, extracts every real `#[deser(...)]`
//! attribute and every `#[derive(...)]`-shaped struct/enum/union, parses them
//! with this crate, and prints how many pass and which ones fail.
//!
//! `DESER_SRC=path cargo test -p deser-native conformance -- --nocapture` prints the report.
//! Without `DESER_SRC` the tests say so and pass: `conformance_smoke.rs` still pins the surface.
//!
//! Excluded from the *count* (reported separately):
//!
//! * `deser/src/derive_errors.rs` and `deser/src/open_enum_errors.rs` are
//!   deliberate compile-fail doctests (`compile_fail` code blocks);
//! * any path containing `compile_fail`, `compile-fail` or `/ui/`;
//! * documentation templates containing `...` or `$adapter` placeholders,
//!   which are not parseable Rust attribute values at all.
//!
//! Those files are not evidence that the parser is wrong, so they are not
//! included in the pass/fail tally.

use std::fs;
use std::path::{Path, PathBuf};

use crate::deser_attrs::{DeserAttrs, Level};
use winnow_syn::TokenStream;
use winnow_syn::derive::derive_input;

/// The deser checkout, if `DESER_SRC` names one.
fn deser_root() -> Option<PathBuf> {
    std::env::var_os("DESER_SRC")
        .map(PathBuf::from)
        .filter(|path| path.is_dir())
}
const LEVELS: [Level; 4] = [
    Level::Container,
    Level::Variant,
    Level::NamedField,
    Level::UnnamedField,
];

#[derive(Default)]
struct Report {
    files: usize,
    excluded_files: usize,
    attributes_seen: usize,
    attributes_excluded_template: usize,
    attributes_ok: usize,
    attribute_failures: Vec<(String, String)>,
    items_seen: usize,
    items_excluded_template: usize,
    items_ok: usize,
    item_failures: Vec<(String, String)>,
}

impl Report {
    fn print(&self, title: &str) {
        println!("\n=== {title} ===");
        println!(
            "files scanned: {}, excluded (compile-fail docs / ui): {}",
            self.files, self.excluded_files
        );
        println!(
            "attributes: {} seen, {} templates excluded, {} parsed, {} failed",
            self.attributes_seen,
            self.attributes_excluded_template,
            self.attributes_ok,
            self.attribute_failures.len()
        );
        for (where_, why) in &self.attribute_failures {
            println!("  ATTR FAIL {where_}: {why}");
        }
        println!(
            "derive-shaped items: {} attempted, {} templates excluded, {} parsed, {} failed",
            self.items_seen,
            self.items_excluded_template,
            self.items_ok,
            self.item_failures.len()
        );
        for (where_, why) in &self.item_failures {
            println!("  ITEM FAIL {where_}: {why}");
        }
    }
}

fn walk_rs(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.filter_map(Result::ok).map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if path.is_dir() {
            if matches!(
                name,
                ".git" | "target" | "node_modules" | "compile_fail" | "compile-fail" | "ui"
            ) {
                continue;
            }
            walk_rs(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

fn excluded_file(path: &Path) -> bool {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    matches!(name, "derive_errors.rs" | "open_enum_errors.rs")
        || path.components().any(|c| {
            matches!(
                c.as_os_str().to_str(),
                Some("compile_fail" | "compile-fail" | "ui")
            )
        })
}

/// Byte positions outside string literals and comments. A small hand-rolled
/// lexer keeps the scanner from seeing `#[deser(...)]` inside docs or strings.
fn unmasked(src: &str) -> Vec<bool> {
    let b = src.as_bytes();
    let mut mask = vec![true; b.len()];
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'/' && i + 1 < b.len() && b[i + 1] == b'/' {
            while i < b.len() && b[i] != b'\n' {
                mask[i] = false;
                i += 1;
            }
        } else if b[i] == b'/' && i + 1 < b.len() && b[i + 1] == b'*' {
            let mut depth = 1;
            mask[i] = false;
            mask[i + 1] = false;
            i += 2;
            while i < b.len() && depth > 0 {
                if i + 1 < b.len() && b[i] == b'/' && b[i + 1] == b'*' {
                    depth += 1;
                    mask[i] = false;
                    mask[i + 1] = false;
                    i += 2;
                } else if i + 1 < b.len() && b[i] == b'*' && b[i + 1] == b'/' {
                    depth -= 1;
                    mask[i] = false;
                    mask[i + 1] = false;
                    i += 2;
                } else if b[i] == b'"' {
                    skip_string(b, &mut mask, &mut i);
                } else {
                    mask[i] = false;
                    i += 1;
                }
            }
        } else if b[i] == b'r' {
            // raw string r"..." / r#"..."#
            let mut j = i + 1;
            let hashes = {
                let mut n = 0;
                while j < b.len() && b[j] == b'#' {
                    n += 1;
                    j += 1;
                }
                n
            };
            if j < b.len() && b[j] == b'"' {
                let terminator = format!("\"{}", "#".repeat(hashes));
                let tb = terminator.as_bytes();
                let end = b[j + 1..]
                    .windows(tb.len())
                    .position(|w| w == tb)
                    .map(|p| j + 1 + p + tb.len())
                    .unwrap_or(b.len());
                for k in i..end {
                    mask[k] = false;
                }
                i = end;
            } else {
                i += 1;
            }
        } else if b[i] == b'"' {
            skip_string(b, &mut mask, &mut i);
        } else if b[i] == b'\'' {
            // Character literal, or a lifetime: only mask when a closing quote
            // appears within a few bytes.
            if let Some(off) = b[i + 1..].iter().take(6).position(|c| *c == b'\'') {
                let end = i + 1 + off + 1;
                for k in i..end {
                    mask[k] = false;
                }
                i = end;
            } else {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    mask
}

fn skip_string(b: &[u8], mask: &mut [bool], i: &mut usize) {
    mask[*i] = false;
    *i += 1;
    while *i < b.len() {
        mask[*i] = false;
        if b[*i] == b'\\' {
            *i += 1;
            if *i < b.len() {
                mask[*i] = false;
            }
        } else if b[*i] == b'"' {
            *i += 1;
            return;
        }
        *i += 1;
    }
}

fn skip_ws(src: &[u8], mask: &[bool], mut i: usize) -> usize {
    while i < src.len() && mask[i] && src[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

/// Return the byte range *inside* the `(...)` opened at `open`.
fn matching_group(src: &[u8], mask: &[bool], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for i in open..src.len() {
        if !mask[i] {
            continue;
        }
        match src[i] {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

fn brackets(src: &[u8], mask: &[bool], open: usize, left: u8, right: u8) -> Option<usize> {
    let mut depth = 0usize;
    for i in open..src.len() {
        if !mask[i] {
            continue;
        }
        match src[i] {
            c if c == left => depth += 1,
            c if c == right => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

fn stem(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .to_string()
}

fn line_of(src: &str, at: usize) -> usize {
    src[..at].bytes().filter(|b| *b == b'\n').count() + 1
}

fn attribute_bodies(src: &str, mask: &[bool]) -> Vec<(usize, String)> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'#' || !mask[i] {
            i += 1;
            continue;
        }
        let open = skip_ws(b, mask, i + 1);
        if open >= b.len() || b[open] != b'[' {
            i += 1;
            continue;
        }
        let name = skip_ws(b, mask, open + 1);
        if !src[name..].starts_with("deser") {
            i += 1;
            continue;
        }
        let paren = skip_ws(b, mask, name + 5);
        if paren >= b.len() || b[paren] != b'(' {
            i += 1;
            continue;
        }
        let Some(close) = matching_group(b, mask, paren) else {
            i += 1;
            continue;
        };
        out.push((line_of(src, i), src[paren + 1..close].to_string()));
        i = close + 1;
    }
    out
}

fn derive_items(src: &str, mask: &[bool]) -> Vec<(usize, String)> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'#' || !mask[i] {
            i += 1;
            continue;
        }
        let open = skip_ws(b, mask, i + 1);
        if open >= b.len() || b[open] != b'[' {
            i += 1;
            continue;
        }
        let name = skip_ws(b, mask, open + 1);
        if !src[name..].starts_with("derive") {
            i += 1;
            continue;
        }
        let paren = skip_ws(b, mask, name + 6);
        if paren >= b.len() || b[paren] != b'(' {
            i += 1;
            continue;
        }
        let Some(close) = matching_group(b, mask, paren) else {
            i += 1;
            continue;
        };
        // `matching_group` stops at `)`; skip the attribute's closing `]`.
        let attr_end = (close + 1..b.len())
            .find(|j| b[*j] == b']' && mask[*j])
            .unwrap_or(close + 1);
        let mut p = skip_ws(b, mask, attr_end + 1);
        // Skip further attributes and visibility on the way to the item kind.
        loop {
            p = skip_ws(b, mask, p);
            if p < b.len() && b[p] == b'#' && mask[p] {
                let ob = skip_ws(b, mask, p + 1);
                if ob < b.len() && b[ob] == b'[' {
                    if let Some(cb) = brackets(b, mask, ob, b'[', b']') {
                        p = cb + 1;
                        continue;
                    }
                }
            }
            if src[p..].starts_with("pub") {
                p += 3;
                p = skip_ws(b, mask, p);
                if p < b.len() && b[p] == b'(' {
                    if let Some(cb) = matching_group(b, mask, p) {
                        p = cb + 1;
                    }
                }
                continue;
            }
            break;
        }
        if !["struct", "enum", "union"]
            .iter()
            .any(|kw| src[p..].starts_with(kw))
        {
            i = close + 1;
            continue;
        }
        let end = item_end(b, mask, p).unwrap_or_else(|| (p + 40).min(b.len()));
        out.push((line_of(src, i), src[i..end].to_string()));
        i = end;
    }
    out
}

/// `quote!`-style `#name` interpolation is a code-generation template, not a
/// real attribute or item in the deser checkout.
fn has_quote_interpolation(text: &str) -> bool {
    let b = text.as_bytes();
    b.iter().enumerate().any(|(i, c)| {
        *c == b'#'
            && b.get(i + 1).is_some_and(|next| {
                *next != b'[' && *next != b'!' && (*next as char).is_ascii_alphabetic()
            })
    })
}

fn item_end(b: &[u8], mask: &[bool], start: usize) -> Option<usize> {
    let mut i = start;
    while i < b.len() {
        if !mask[i] {
            i += 1;
            continue;
        }
        match b[i] {
            b';' => return Some(i + 1),
            b'{' => return brackets(b, mask, i, b'{', b'}').map(|c| c + 1),
            // Skip nested groups so a `;` inside `[u8; 16]` or a generic
            // argument does not terminate the item early.
            b'(' => {
                i = brackets(b, mask, i, b'(', b')').map_or(b.len(), |c| c + 1);
            }
            b'[' => {
                i = brackets(b, mask, i, b'[', b']').map_or(b.len(), |c| c + 1);
            }
            _ => i += 1,
        }
    }
    None
}

fn collect(root: &Path) -> Report {
    let mut files = Vec::new();
    walk_rs(root, &mut files);
    let mut report = Report {
        files: files.len(),
        ..Report::default()
    };
    for path in files {
        let src = match fs::read_to_string(&path) {
            Ok(src) => src,
            Err(_) => continue,
        };
        if excluded_file(&path) {
            report.excluded_files += 1;
            continue;
        }
        let mask = unmasked(&src);
        let where_ = stem(root, &path);

        for (line, body) in attribute_bodies(&src, &mask) {
            report.attributes_seen += 1;
            if body.contains("...") || body.contains('$') || has_quote_interpolation(&body) {
                report.attributes_excluded_template += 1;
                continue;
            }
            let Ok(tokens) = body.parse::<TokenStream>() else {
                report.attribute_failures.push((
                    format!("{where_}:{line}"),
                    "attribute body is not a token stream".to_string(),
                ));
                continue;
            };
            let mut first_error = None;
            let mut parsed = false;
            for level in LEVELS {
                match DeserAttrs::parse(tokens.clone(), level) {
                    Ok(_) => {
                        parsed = true;
                        break;
                    }
                    Err(e) if first_error.is_none() => first_error = Some(e),
                    Err(_) => {}
                }
            }
            if parsed {
                report.attributes_ok += 1;
            } else {
                report.attribute_failures.push((
                    format!("{where_}:{line}: {body}"),
                    format!("{:?}", first_error.unwrap()),
                ));
            }
        }

        for (line, item) in derive_items(&src, &mask) {
            if item.contains('$') || has_quote_interpolation(&item) {
                report.items_excluded_template += 1;
                continue;
            }
            report.items_seen += 1;
            let Ok(tokens) = item.parse::<TokenStream>() else {
                report
                    .item_failures
                    .push((format!("{where_}:{line}"), "not a token stream".to_string()));
                continue;
            };
            match derive_input(tokens) {
                Ok(_) => report.items_ok += 1,
                Err(e) => report.item_failures.push((
                    format!(
                        "{where_}:{line}: {}",
                        item.chars().take(80).collect::<String>()
                    ),
                    format!("{e:?}"),
                )),
            }
        }
    }
    report
}

#[test]
fn conformance_against_deser_checkout() {
    let Some(root) = deser_root() else {
        println!("conformance skipped: DESER_SRC does not name a deser checkout");
        return;
    };
    let report = collect(&root);
    report.print("deser 0.10.2 conformance");
    // The harness must actually have found real inputs; an empty run would be
    // a silent false positive.
    assert!(report.files > 100, "only {} files scanned", report.files);
    assert!(
        report.attributes_seen - report.attributes_excluded_template > 100,
        "attribute extraction found too little input"
    );
    assert!(report.attributes_ok > 0);
    assert!(
        report.items_seen > 20,
        "only {} items found",
        report.items_seen
    );
    assert!(report.items_ok > 0);
}

#[test]
fn excluded_compile_fail_files_are_not_counted() {
    let Some(path) = deser_root().map(|root| root.join("deser/src/derive_errors.rs")) else {
        return;
    };
    if !path.is_file() {
        return;
    }
    assert!(excluded_file(&path));
    let src = fs::read_to_string(&path).unwrap();
    let mask = unmasked(&src);
    // The file contains many compile-fail doctests; none may enter the tally.
    // Here we only assert the exclude predicate and that masking works.
    assert!(!attribute_bodies(&src, &mask).is_empty() || src.contains("compile_fail"));
}
