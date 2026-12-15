// We must make sure this code never panics. It must be able to handle all possible inputs.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unreachable,
    clippy::unimplemented,
    clippy::todo,
    clippy::exit
)]

use crate::util::prelude::*;
use proc_macro2::TokenTree;
use winnow_syn::Ident;
use winnow_syn::attrs::{AttrPath, NestedMeta};
use winnow_syn::meta::parse_nested_meta_recovering;
use winnow_syn::path::Path;

pub(crate) fn parse_comma_separated_meta(tokens: TokenStream) -> Vec<NestedMeta> {
    parse_nested_meta_recovering(tokens).entries
}

fn paths_from_meta(meta: &[NestedMeta]) -> Vec<AttrPath> {
    meta.iter()
        .map(|meta| meta.path.clone())
        .filter(|path| {
            // A keyword such as `const` is not a valid `use` path. syn's meta
            // parser used to reject it, leaving `Meta::None`; the recovering
            // winnow parser keeps it, so drop it here.
            let Some(first) = path.segments.first() else {
                return true;
            };
            let name = first.to_string();
            !is_keyword(&name) || matches!(name.as_str(), "crate" | "self" | "super")
        })
        .collect()
}

fn is_keyword(name: &str) -> bool {
    matches!(
        name,
        "as" | "break"
            | "const"
            | "continue"
            | "crate"
            | "dyn"
            | "else"
            | "enum"
            | "extern"
            | "false"
            | "fn"
            | "for"
            | "if"
            | "impl"
            | "in"
            | "let"
            | "loop"
            | "match"
            | "mod"
            | "move"
            | "mut"
            | "pub"
            | "ref"
            | "return"
            | "self"
            | "Self"
            | "static"
            | "struct"
            | "super"
            | "trait"
            | "true"
            | "type"
            | "unsafe"
            | "use"
            | "where"
            | "while"
            | "async"
            | "await"
            | "abstract"
            | "become"
            | "box"
            | "do"
            | "final"
            | "macro"
            | "override"
            | "priv"
            | "try"
            | "typeof"
            | "unsized"
            | "virtual"
            | "yield"
            | "gen"
            | "raw"
    )
}

/// This is a highly experimental function that attempts to generate code that
/// can be used by IDEs to provide hints and completions for attributes in macros.
///
/// The idea is that we parse a potentially incomplete syntax of the macro invocation
/// and then we generate a set of modules that contain `use` statements with the
/// identifiers passed to the macro.
///
/// By placing these input identifiers in the right places inside of `use` statements
/// we can hint the IDEs to provide completions for the attributes based on what's
/// available in the module the use statement references.
pub(crate) fn generate_completion_triggers(meta: Vec<NestedMeta>) -> TokenStream {
    let bon = meta
        .iter()
        .find_map(|meta| {
            if !meta.is("crate") {
                return None;
            }
            winnow_syn::path::parse_path(meta.value()?.tokens.clone()).ok()
        })
        .unwrap_or_else(|| winnow_syn::parse_quote!(::bon));

    let completions = CompletionsSchema::with_children(
        "builder_top_level",
        vec![
            CompletionsSchema::leaf("builder_type"),
            CompletionsSchema::leaf("start_fn"),
            CompletionsSchema::leaf("finish_fn"),
            CompletionsSchema::leaf("state_mod"),
            CompletionsSchema::leaf("on").set_custom_filter(|meta| {
                if let Some(first) = meta.first() {
                    if first.is_flag()
                        && (first.is("into") || first.is("required") || first.is("overwritable"))
                    {
                        return;
                    }

                    meta.remove(0);
                }
            }),
            CompletionsSchema::leaf("derive"),
        ],
    );

    let completion_triggers = completions.generate_completion_triggers(&bon, meta, &[]);

    quote! {
        // The special `rust_analyzer` CFG is enabled only when Rust Analyzer is
        // running its code analysis. This allows us to provide code that is
        // useful only for Rust Analyzer for it to provide hints and completions.
        #[allow(unexpected_cfgs)]
        const _: () = {
            #[cfg(rust_analyzer)]
            {
                #completion_triggers
            }
        };
    }
}

struct CompletionsSchema {
    key: &'static str,
    children: Vec<Self>,
    custom_filter: Option<fn(&mut Vec<NestedMeta>)>,
}

impl CompletionsSchema {
    fn leaf(key: &'static str) -> Self {
        Self {
            key,
            children: vec![],
            custom_filter: None,
        }
    }

    fn with_children(key: &'static str, children: Vec<Self>) -> Self {
        Self {
            key,
            children,
            custom_filter: None,
        }
    }

    fn set_custom_filter(mut self, custom_filter: fn(&mut Vec<NestedMeta>)) -> Self {
        self.custom_filter = Some(custom_filter);
        self
    }

    fn generate_completion_triggers(
        &self,
        bon: &Path,
        mut meta: Vec<NestedMeta>,
        module_prefix: &[Ident],
    ) -> TokenStream {
        if let Some(custom_filter) = self.custom_filter {
            custom_filter(&mut meta);
        }

        let module_suffix = Ident::new(self.key, Span::call_site());
        let module_name = module_prefix
            .iter()
            .cloned()
            .chain([module_suffix.clone()])
            .collect::<Vec<_>>();

        let child_completion_triggers = self
            .children
            .iter()
            .map(|child| {
                let child_metas = meta
                    .iter()
                    .filter_map(|meta| {
                        if !matches!(meta.kind, winnow_syn::meta::NestedMetaKind::List(_)) {
                            return None;
                        }

                        if !meta.is(child.key) {
                            return None;
                        }

                        let (_, tokens) = winnow_syn::meta::meta_group_tokens(meta)?;
                        Some(parse_comma_separated_meta(tokens))
                    })
                    .flatten()
                    .collect();

                child.generate_completion_triggers(bon, child_metas, &module_name)
            })
            .collect::<Vec<_>>();

        let paths = paths_from_meta(&meta);
        let module_name_snake_case = Ident::new(
            &module_name
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("_"),
            Span::call_site(),
        );

        quote! {
            mod #module_name_snake_case {
                // We separately import everything from the IDE hints module
                // and then put the `paths` in the `use self::{ ... }` statement
                // to avoid Rust Analyzer from providing completions for the
                // `self` keyword in the `use` statement. It works because
                // `use self::self` is not a valid syntax.
                use #bon::__::ide #(::#module_name)* ::*;
                use self::{ #( #paths as _, )* };
            }

            #(#child_completion_triggers)*
        }
    }
}

#[allow(dead_code)]
fn first_token(tokens: TokenStream) -> Option<TokenTree> {
    tokens.into_iter().next()
}
