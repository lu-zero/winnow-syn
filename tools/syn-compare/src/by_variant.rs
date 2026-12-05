//! `--by-variant`: every nested node parsed alone, counted by its syn variant.  A rejection is
//! blamed on the innermost rejected node whose own expressions, patterns and types all parse.

use std::collections::BTreeMap;
use std::fmt::{self, Write};
use std::panic::{catch_unwind, AssertUnwindSafe};

use proc_macro2::TokenStream;
use quote::{quote, ToTokens};
use syn::visit::{self, Visit};
use syn::visit_mut::VisitMut;
use winnow_syn::{emit, expr, item, pat, ty};

use crate::normalize::normalize;
use crate::{has_opaque, ApplyDecisions, ItemDecisions};

const EXAMPLES: usize = 5;
const EXAMPLE_LEN: usize = 200;

#[derive(Default)]
struct Row {
    total: usize,
    rejected: usize,
    culprit: usize,
    differ: usize,
    panicked: usize,
    /// The shortest culprits, then differences and panics, which fail the run.
    culprits: Vec<String>,
    problems: Vec<String>,
}

#[derive(Default)]
pub struct Tally {
    rows: BTreeMap<String, Row>,
    pub file: String,
}

enum Outcome {
    Rejected,
    Panicked,
    /// Emitted tokens, or `None` where there is no emission to compare.
    Accepted(Option<String>),
}

/// Stops formatting once it has the variant, so the `Debug` of a large node costs nothing.
struct Prefix(String);

impl Write for Prefix {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        self.0.push_str(s);
        if self.0.contains([' ', '(']) {
            Err(fmt::Error)
        } else {
            Ok(())
        }
    }
}

fn variant(prefix: &str, node: &impl fmt::Debug) -> String {
    let mut out = Prefix(String::new());
    let _ = write!(out, "{node:?}");
    let name = out.0.split([' ', '(']).next().unwrap_or_default();
    format!("{prefix}::{}", name.rsplit("::").next().unwrap_or(name))
}

fn guarded(parse: impl FnOnce() -> Option<Option<String>>) -> Outcome {
    match catch_unwind(AssertUnwindSafe(parse)) {
        Ok(Some(emitted)) => Outcome::Accepted(emitted),
        Ok(None) => Outcome::Rejected,
        Err(_) => Outcome::Panicked,
    }
}

fn parse_expr(node: &syn::Expr) -> Outcome {
    let tokens = node.to_token_stream();
    if in_condition(node) {
        return guarded(|| block_or_cond(quote!(if #tokens {})));
    }
    guarded(|| {
        let parsed = expr::parse_expr(tokens).ok().filter(|e| !has_opaque(e))?;
        Some(Some(normalize(emit::expr_tokens(&parsed))))
    })
}

/// `let`, alone or in a `&&` chain, is only an expression in a condition.
fn in_condition(node: &syn::Expr) -> bool {
    match node {
        syn::Expr::Let(_) => true,
        syn::Expr::Binary(b) if matches!(b.op, syn::BinOp::And(_)) => {
            in_condition(&b.left) || in_condition(&b.right)
        }
        _ => false,
    }
}

/// Accepted when it parses without an `Opaque` part; nothing is emitted to compare.
fn block_or_cond(tokens: TokenStream) -> Option<Option<String>> {
    expr::parse_expr(tokens)
        .ok()
        .filter(|e| !has_opaque(e))
        .map(|_| None)
}

fn parse_type(node: &syn::Type) -> Outcome {
    let tokens = node.to_token_stream();
    guarded(|| {
        let parsed = ty::parse_type(tokens).ok().filter(|t| !has_opaque(t))?;
        Some(Some(normalize(emit::type_tokens(&parsed))))
    })
}

fn parse_pat(node: &syn::Pat) -> Outcome {
    let tokens = node.to_token_stream();
    if matches!(node, syn::Pat::Guard(_)) {
        return guarded(|| {
            pat::parse_pattern_with_guard(tokens)
                .ok()
                .filter(|p| !has_opaque(p))
                .map(|_| None)
        });
    }
    guarded(|| {
        let parsed = pat::parse_pattern(tokens).ok().filter(|p| !has_opaque(p))?;
        Some(Some(normalize(emit::pat_tokens(&parsed))))
    })
}

fn emitted_item(parsed: Result<item::Item, winnow_syn::SpanError>) -> Option<Option<String>> {
    let parsed = parsed.ok().filter(|i| !has_opaque(i))?;
    Some(Some(normalize(emit::item_tokens(&parsed))))
}

/// The expressions, patterns and types directly inside a node.
#[derive(Default)]
struct Parts {
    exprs: Vec<syn::Expr>,
    pats: Vec<syn::Pat>,
    types: Vec<syn::Type>,
}

impl<'a> Visit<'a> for Parts {
    fn visit_expr(&mut self, node: &'a syn::Expr) {
        self.exprs.push(node.clone());
    }
    fn visit_pat(&mut self, node: &'a syn::Pat) {
        if !matches!(node, syn::Pat::Type(_)) {
            self.pats.push(node.clone());
        }
    }
    fn visit_type(&mut self, node: &'a syn::Type) {
        self.types.push(node.clone());
    }
    fn visit_item(&mut self, _: &'a syn::Item) {}
}

impl Parts {
    fn parse(&self) -> bool {
        let ok = |o: Outcome| matches!(o, Outcome::Accepted(_));
        self.exprs.iter().all(|e| ok(parse_expr(e)))
            && self.pats.iter().all(|p| ok(parse_pat(p)))
            && self.types.iter().all(|t| ok(parse_type(t)))
    }
}

fn example(tokens: &TokenStream, file: &str) -> String {
    let text: String = tokens.to_string().chars().take(EXAMPLE_LEN).collect();
    format!("{text}\n      {file}")
}

impl Tally {
    /// `parts` is only walked for a rejection, to decide if this node is the culprit.
    fn record(
        &mut self,
        kind: String,
        tokens: TokenStream,
        outcome: Outcome,
        want: impl FnOnce() -> String,
        parts: impl FnOnce() -> Parts,
    ) {
        let file = self.file.clone();
        let row = self.rows.entry(kind).or_default();
        row.total += 1;
        match outcome {
            Outcome::Accepted(None) => {}
            Outcome::Accepted(Some(got)) => {
                let want = want();
                if got != want {
                    row.differ += 1;
                    row.problems
                        .push(format!("want: {want}\n      got:  {got}\n      {file}"));
                }
            }
            Outcome::Panicked => {
                row.panicked += 1;
                row.problems
                    .push(format!("panicked on: {}", example(&tokens, &file)));
            }
            Outcome::Rejected => {
                row.rejected += 1;
                if parts().parse() {
                    row.culprit += 1;
                    row.culprits.push(example(&tokens, &file));
                    row.culprits.sort_by_key(String::len);
                    row.culprits.dedup();
                    row.culprits.truncate(EXAMPLES);
                }
            }
        }
        row.problems.truncate(EXAMPLES);
    }

    /// Prints the table and the examples; true if something differs or panicked.
    pub fn report(&self) -> bool {
        println!(
            "{:<20}{:>9}{:>10}{:>9}{:>9}{:>10}",
            "syn variant", "total", "rejected", "culprit", "differ", "panicked"
        );
        for (kind, r) in &self.rows {
            println!(
                "{kind:<20}{:>9}{:>10}{:>9}{:>9}{:>10}",
                r.total, r.rejected, r.culprit, r.differ, r.panicked
            );
        }
        for (kind, r) in &self.rows {
            for culprit in &r.culprits {
                println!("\nrejected {kind}: {culprit}");
            }
        }
        let mut failed = false;
        for (kind, r) in &self.rows {
            for problem in &r.problems {
                println!("\n{kind}: {problem}");
                failed = true;
            }
        }
        failed
    }
}

impl<'a> Visit<'a> for Tally {
    fn visit_expr(&mut self, node: &'a syn::Expr) {
        // syn's empty statement, a lone `;`, is an empty `Verbatim` expression.
        if matches!(node, syn::Expr::Verbatim(tokens) if tokens.is_empty()) {
            return;
        }
        let want = || {
            let mut node = node.clone();
            ApplyDecisions.visit_expr_mut(&mut node);
            normalize(node.into_token_stream())
        };
        let parts = || {
            let mut parts = Parts::default();
            visit::visit_expr(&mut parts, node);
            parts
        };
        self.record(
            variant("Expr", node),
            node.to_token_stream(),
            parse_expr(node),
            want,
            parts,
        );
        visit::visit_expr(self, node);
    }

    fn visit_type(&mut self, node: &'a syn::Type) {
        let want = || {
            let mut node = node.clone();
            ApplyDecisions.visit_type_mut(&mut node);
            normalize(node.into_token_stream())
        };
        let parts = || {
            let mut parts = Parts::default();
            visit::visit_type(&mut parts, node);
            parts
        };
        self.record(
            variant("Type", node),
            node.to_token_stream(),
            parse_type(node),
            want,
            parts,
        );
        visit::visit_type(self, node);
    }

    fn visit_pat(&mut self, node: &'a syn::Pat) {
        // winnow-syn reads `pat: Type` as part of a parameter, not a pattern.
        if !matches!(node, syn::Pat::Type(_)) {
            let parts = || {
                let mut parts = Parts::default();
                visit::visit_pat(&mut parts, node);
                parts
            };
            let want = || {
                let mut node = node.clone();
                ApplyDecisions.visit_pat_mut(&mut node);
                normalize(node.into_token_stream())
            };
            self.record(
                variant("Pat", node),
                node.to_token_stream(),
                parse_pat(node),
                want,
                parts,
            );
        }
        visit::visit_pat(self, node);
    }

    fn visit_stmt(&mut self, node: &'a syn::Stmt) {
        // Alone in a block, so that the statement's own grammar is what is tested.
        let tokens = quote!({ #node });
        let outcome = guarded(|| block_or_cond(tokens.clone()));
        let kind = match node {
            syn::Stmt::Local(local)
                if local
                    .init
                    .as_ref()
                    .is_some_and(|init| init.diverge.is_some()) =>
            {
                "Stmt::LetElse".to_string()
            }
            _ => variant("Stmt", node),
        };
        let parts = || {
            let mut parts = Parts::default();
            visit::visit_stmt(&mut parts, node);
            parts
        };
        self.record(kind, tokens, outcome, String::new, parts);
        visit::visit_stmt(self, node);
    }

    fn visit_item(&mut self, node: &'a syn::Item) {
        if !matches!(node, syn::Item::Mod(_)) {
            let want = || {
                let mut node = node.clone();
                ItemDecisions.visit_item_mut(&mut node);
                normalize(node.into_token_stream())
            };
            self.item(variant("Item", node), node.to_token_stream(), want);
        }
        visit::visit_item(self, node);
    }

    fn visit_impl_item(&mut self, node: &'a syn::ImplItem) {
        // Inside an impl, since some of an associated item's emission depends on it.
        let want = || {
            let mut node = node.clone();
            ItemDecisions.visit_impl_item_mut(&mut node);
            normalize(quote!(impl __Compare { #node }))
        };
        self.item(
            variant("ImplItem", node),
            quote!(impl __Compare { #node }),
            want,
        );
        visit::visit_impl_item(self, node);
    }

    fn visit_trait_item(&mut self, node: &'a syn::TraitItem) {
        let want = || {
            let mut node = node.clone();
            ItemDecisions.visit_trait_item_mut(&mut node);
            normalize(node.into_token_stream())
        };
        self.item(variant("TraitItem", node), node.to_token_stream(), want);
        visit::visit_trait_item(self, node);
    }
}

impl Tally {
    /// An item, associated or not: winnow-syn parses both with the item grammar.
    fn item(&mut self, kind: String, tokens: TokenStream, want: impl FnOnce() -> String) {
        let outcome = guarded(|| emitted_item(item::parse_item_stream(tokens.clone())));
        self.record(kind, tokens, outcome, want, Parts::default);
    }
}
