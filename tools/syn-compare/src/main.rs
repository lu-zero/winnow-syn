//! Compares winnow-syn with syn on real sources; see the README.

mod normalize;

use std::collections::BTreeMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use normalize::normalize;
use proc_macro2::TokenStream;
use quote::{quote, ToTokens};
use syn::visit::{self, Visit};
use syn::visit_mut::{self, VisitMut};
use winnow_syn::derive::{self, derive_input, derive_input_with_helpers};
use winnow_syn::{emit, expr, item, pat, ty, PResult};

const MAX_EXAMPLES: usize = 10;
const MAX_EXAMPLE_LEN: usize = 400;

#[derive(Default)]
struct Options {
    derives_only: bool,
    helpers: Vec<String>,
    paths: Vec<PathBuf>,
}

impl Options {
    fn parse(mut args: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut options = Self::default();
        while let Some(arg) = args.next() {
            let mut value = || args.next().ok_or(format!("{arg} needs a value"));
            match arg.as_str() {
                "--derives-only" => options.derives_only = true,
                "--helper" => options.helpers.push(value()?),
                "--latest" => options.paths.extend(latest_crates(Path::new(&value()?))?),
                flag if flag.starts_with('-') => return Err(format!("unknown option {flag}")),
                path => options.paths.push(path.into()),
            }
        }
        if options.paths.is_empty() {
            return Err("no sources given; see tools/syn-compare/README.md".into());
        }
        Ok(options)
    }
}

/// The latest version of each `name-1.2.3` directory.  A release is later than
/// a pre-release of the same version.
fn latest_crates(registry: &Path) -> Result<Vec<PathBuf>, String> {
    let mut latest = BTreeMap::new();
    for dir in read_dir(registry)? {
        let name = dir.file_name().unwrap_or_default().to_string_lossy();
        let Some((krate, version)) = split_version(&name) else {
            continue;
        };
        let newest = latest
            .entry(krate.to_owned())
            .or_insert_with(|| (version.clone(), dir.clone()));
        if version > newest.0 {
            *newest = (version, dir.clone());
        }
    }
    Ok(latest.into_values().map(|(_, dir)| dir).collect())
}

type Version = ([u64; 3], bool, String);

fn split_version(dir: &str) -> Option<(&str, Version)> {
    dir.match_indices('-').find_map(|(at, _)| {
        let version = dir[at + 1..].split('+').next()?;
        let (numbers, pre) = version.split_once('-').unwrap_or((version, ""));
        let numbers: Vec<u64> = numbers
            .split('.')
            .map(|n| n.parse().ok())
            .collect::<Option<_>>()?;
        let numbers = numbers.try_into().ok()?;
        Some((&dir[..at], (numbers, pre.is_empty(), pre.to_owned())))
    })
}

fn read_dir(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let fail = |e| format!("{}: {e}", dir.display());
    let mut paths = std::fs::read_dir(dir)
        .map_err(fail)?
        .map(|entry| entry.map(|e| e.path()))
        .collect::<Result<Vec<_>, _>>()
        .map_err(fail)?;
    paths.sort();
    Ok(paths)
}

fn rust_files(path: &Path, files: &mut Vec<PathBuf>) -> Result<(), String> {
    if path.is_dir() {
        for path in read_dir(path)? {
            rust_files(&path, files)?;
        }
    } else if path.extension().is_some_and(|ext| ext == "rs") {
        files.push(path.to_owned());
    } else if !path.exists() {
        return Err(format!("{}: not found", path.display()));
    }
    Ok(())
}

/// What winnow-syn did with one node.
enum Outcome {
    Rejected,
    /// Parsed, and the node has no emitter to compare.
    Accepted,
    Emitted(String),
}

impl Outcome {
    fn emitted<T>(parsed: PResult<T>, emit: impl FnOnce(&T) -> String) -> Self {
        parsed.map_or(Self::Rejected, |node| Self::Emitted(emit(&node)))
    }

    fn accepted(accepted: bool) -> Self {
        if accepted {
            Self::Accepted
        } else {
            Self::Rejected
        }
    }
}

#[derive(Default)]
struct Stats {
    total: usize,
    rejected: usize,
    differ: usize,
    panicked: usize,
    examples: Vec<String>,
}

struct Comparison<'o> {
    options: &'o Options,
    file: String,
    stats: BTreeMap<&'static str, Stats>,
}

impl Comparison<'_> {
    fn compare(
        &mut self,
        kind: &'static str,
        source: TokenStream,
        want: impl FnOnce() -> String,
        parse: impl FnOnce(TokenStream) -> Outcome,
    ) {
        let stats = self.stats.entry(kind).or_default();
        stats.total += 1;
        let tokens = source.clone();
        let problem = match catch_unwind(AssertUnwindSafe(|| parse(tokens))) {
            Ok(Outcome::Accepted) => return,
            Ok(Outcome::Rejected) => {
                stats.rejected += 1;
                return;
            }
            Ok(Outcome::Emitted(got)) => {
                let want = want();
                if got == want {
                    return;
                }
                stats.differ += 1;
                format!("want: {want}\n      got:  {got}")
            }
            Err(_) => {
                stats.panicked += 1;
                format!("panicked on: {source}")
            }
        };
        if stats.examples.len() < MAX_EXAMPLES {
            let problem: String = problem.chars().take(MAX_EXAMPLE_LEN).collect();
            stats
                .examples
                .push(format!("{}\n      {problem}", self.file));
        }
    }

    fn compare_derive_input(&mut self, source: TokenStream) {
        let Ok(mut input) = syn::parse2::<syn::DeriveInput>(source.clone()) else {
            return;
        };
        if !input.attrs.iter().any(|a| a.path().is_ident("derive")) {
            return;
        }
        ApplyDecisions.visit_derive_input_mut(&mut input);
        let helpers: Vec<&str> = self.options.helpers.iter().map(String::as_str).collect();
        self.compare(
            "derive input",
            source,
            || syn_summary(&input),
            |tokens| {
                let parsed = if helpers.is_empty() {
                    derive_input(tokens)
                } else {
                    derive_input_with_helpers(tokens, &helpers)
                };
                Outcome::emitted(parsed, winnow_summary)
            },
        );
    }
}

/// Applies to syn's AST the decisions that change winnow-syn's output.
struct ApplyDecisions;

impl VisitMut for ApplyDecisions {
    fn visit_type_fn_ptr_mut(&mut self, node: &mut syn::TypeFnPtr) {
        for arg in &mut node.inputs {
            arg.name = None;
        }
        visit_mut::visit_type_fn_ptr_mut(self, node);
    }

    fn visit_generics_mut(&mut self, generics: &mut syn::Generics) {
        let mut outlives =
            syn::punctuated::Punctuated::<syn::WherePredicate, syn::Token![,]>::new();
        for param in generics.lifetimes_mut() {
            if !param.bounds.is_empty() {
                let (lifetime, bounds) = (&param.lifetime, &param.bounds);
                outlives.push(syn::parse_quote!(#lifetime: #bounds));
                param.bounds.clear();
                param.colon_token = None;
            }
        }
        if !outlives.is_empty() {
            let predicates = &mut generics.make_where_clause().predicates;
            outlives.extend(std::mem::take(predicates));
            *predicates = outlives;
        }
        visit_mut::visit_generics_mut(self, generics);
    }
}

/// Attributes must be emitted exactly as written, so they are not normalized.
fn with_attrs(attrs: &[impl ToTokens], name: Option<&proc_macro2::Ident>) -> String {
    quote!(#(#attrs)* #name).to_string()
}

/// Everything compared for a derive input, as tokens.
fn summary(
    attrs: String,
    generics: [TokenStream; 3],
    variants: impl IntoIterator<Item = (String, Vec<(String, TokenStream)>, TokenStream)>,
) -> String {
    let mut out = attrs + "\n" + &generics.map(normalize).join(" | ");
    for (name, fields, discriminant) in variants {
        out += &format!("\n{name} = {}", normalize(discriminant));
        for (field, ty) in fields {
            out += &format!("\n  {field}: {}", normalize(ty));
        }
    }
    out
}

fn syn_summary(input: &syn::DeriveInput) -> String {
    let (params, args, clause) = input.generics.split_for_impl();
    let fields = |fields: &syn::Fields| {
        fields
            .iter()
            .map(|f| {
                let name = with_attrs(&f.attrs, f.ident.as_ref());
                (name, f.ty.to_token_stream())
            })
            .collect::<Vec<_>>()
    };
    let item = |data| vec![(String::new(), data, TokenStream::new())];
    let variants = match &input.data {
        syn::Data::Struct(data) => item(fields(&data.fields)),
        syn::Data::Union(data) => item(fields(&syn::Fields::Named(data.fields.clone()))),
        syn::Data::Enum(data) => data
            .variants
            .iter()
            .map(|v| {
                let discriminant = v.discriminant.as_ref().map(|(_, expr)| expr);
                let discriminant = quote!(#discriminant);
                let name = with_attrs(&v.attrs, Some(&v.ident));
                (name, fields(&v.fields), discriminant)
            })
            .collect(),
    };
    summary(
        with_attrs(&input.attrs, None),
        [quote!(#params), quote!(#args), quote!(#clause)],
        variants,
    )
}

fn winnow_summary(input: &derive::DeriveInput) -> String {
    let (params, args, clause) = emit::generics_for_impl(&input.generics);
    let fields = |fields: &derive::Fields| {
        fields
            .iter()
            .map(|f| {
                let name = with_attrs(&f.attrs, f.ident.as_ref());
                (name, emit::type_tokens(&f.ty))
            })
            .collect::<Vec<_>>()
    };
    let variants = match &input.data {
        derive::Data::Struct(data) | derive::Data::Union(data) => {
            vec![(String::new(), fields(data), TokenStream::new())]
        }
        derive::Data::Enum(variants) => variants
            .iter()
            .map(|v| {
                let discriminant = v.discriminant.clone().unwrap_or_default();
                let name = with_attrs(&v.attrs, Some(&v.ident));
                (name, fields(&v.fields), discriminant)
            })
            .collect(),
    };
    summary(
        with_attrs(&input.attrs, None),
        [params, args, clause],
        variants,
    )
}

impl<'ast> Visit<'ast> for Comparison<'_> {
    fn visit_item(&mut self, node: &'ast syn::Item) {
        if matches!(
            node,
            syn::Item::Struct(_) | syn::Item::Enum(_) | syn::Item::Union(_)
        ) {
            self.compare_derive_input(node.to_token_stream());
        }
        if !self.options.derives_only && !matches!(node, syn::Item::Mod(_)) {
            self.compare("item", node.to_token_stream(), String::new, |tokens| {
                let parsed = item::parse_item_stream(tokens);
                Outcome::accepted(
                    parsed.is_ok_and(|i| !matches!(i.kind, item::ItemKind::Verbatim(_))),
                )
            });
        }
        visit::visit_item(self, node);
    }

    fn visit_type(&mut self, node: &'ast syn::Type) {
        if self.options.derives_only {
            return;
        }
        let want = || {
            let mut node = node.clone();
            ApplyDecisions.visit_type_mut(&mut node);
            normalize(node.into_token_stream())
        };
        self.compare("type", node.to_token_stream(), want, |tokens| {
            Outcome::emitted(ty::parse_type(tokens), |t| normalize(emit::type_tokens(t)))
        });
        visit::visit_type(self, node);
    }

    fn visit_pat(&mut self, node: &'ast syn::Pat) {
        if self.options.derives_only {
            return;
        }
        // winnow-syn reads `pat: Type` as part of a parameter, not a pattern.
        if !matches!(node, syn::Pat::Type(_)) {
            self.compare("pattern", node.to_token_stream(), String::new, |tokens| {
                let parsed = pat::parse_pattern(tokens);
                Outcome::accepted(parsed.is_ok_and(|p| !format!("{p:?}").contains("Opaque(")))
            });
        }
        visit::visit_pat(self, node);
    }

    /// Does not visit nested expressions: each would be counted again in every
    /// expression around it.
    fn visit_expr(&mut self, node: &'ast syn::Expr) {
        if self.options.derives_only {
            return;
        }
        let want = || {
            let mut node = node.clone();
            ApplyDecisions.visit_expr_mut(&mut node);
            normalize(node.into_token_stream())
        };
        self.compare("expression", node.to_token_stream(), want, |tokens| {
            Outcome::emitted(expr::parse_expr(tokens), |e| {
                normalize(emit::expr_tokens(e))
            })
        });
    }
}

fn run(options: &Options) -> Result<ExitCode, String> {
    let mut files = Vec::new();
    for path in &options.paths {
        let src = path.join("src");
        rust_files(if src.is_dir() { &src } else { path }, &mut files)?;
    }
    let mut comparison = Comparison {
        options,
        file: String::new(),
        stats: BTreeMap::new(),
    };
    let (mut parsed, mut lines) = (0, 0);
    for file in &files {
        // Crates ship templates and test inputs that are not valid Rust.
        let Some((source, ast)) = std::fs::read_to_string(file)
            .ok()
            .and_then(|source| syn::parse_file(&source).ok().map(|ast| (source, ast)))
        else {
            continue;
        };
        parsed += 1;
        lines += source.lines().count();
        comparison.file = file.display().to_string();
        comparison.visit_file(&ast);
        drop(ast);
        proc_macro2::extra::invalidate_current_thread_spans();
    }

    println!(
        "{parsed} of {} files parsed by syn, {lines} lines",
        files.len()
    );
    println!(
        "{:<14}{:>9}{:>10}{:>9}{:>10}",
        "", "total", "rejected", "differ", "panicked"
    );
    for (kind, s) in &comparison.stats {
        println!(
            "{kind:<14}{:>9}{:>10}{:>9}{:>10}",
            s.total, s.rejected, s.differ, s.panicked
        );
    }
    let mut status = ExitCode::SUCCESS;
    for (kind, stats) in &comparison.stats {
        for example in &stats.examples {
            println!("\n{kind}: {example}");
            status = ExitCode::FAILURE;
        }
    }
    Ok(status)
}

fn main() -> ExitCode {
    std::panic::set_hook(Box::new(|_| {}));
    // Both parsers recurse, and some crates nest very deeply.
    let worker = std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(|| run(&Options::parse(std::env::args().skip(1))?))
        .expect("spawning the worker thread");
    match worker.join() {
        Ok(Ok(status)) => status,
        Ok(Err(message)) => {
            eprintln!("error: {message}");
            ExitCode::from(2)
        }
        Err(_) => {
            eprintln!("error: syn-compare itself panicked");
            ExitCode::from(2)
        }
    }
}
