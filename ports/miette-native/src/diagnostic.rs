use crate::code::Code;
use crate::diagnostic_arg::{self, DiagnosticArg};
use crate::diagnostic_source::DiagnosticSource;
use crate::error::{Error, Result};
use crate::forward::{Forward, WhichFn};
use crate::help::Help;
use crate::label::Labels;
use crate::related::Related;
use crate::severity::Severity;
use crate::source_code::SourceCode;
use crate::tokens::{is_punct, Parsed};
use crate::url::Url;
use proc_macro2::{Delimiter, Ident, TokenStream, TokenTree};
use quote::quote;
use winnow::combinator::{eof, terminated};
use winnow::prelude::*;
use winnow_syn::attrs::{list, AttrKind, Attribute};
use winnow_syn::derive::{Data, DeriveInput, Fields};
use winnow_syn::generics::Generics;
use winnow_syn::Tokens;

pub enum Diagnostic {
    Struct {
        generics: Generics,
        ident: Ident,
        fields: Fields,
        args: DiagnosticDefArgs,
    },
    Enum {
        ident: Ident,
        generics: Generics,
        variants: Vec<DiagnosticDef>,
    },
}

pub struct DiagnosticDef {
    pub ident: Ident,
    pub fields: Fields,
    pub args: DiagnosticDefArgs,
}

pub enum DiagnosticDefArgs {
    Transparent(Forward),
    Concrete(Box<DiagnosticConcreteArgs>),
}

impl DiagnosticDefArgs {
    pub(crate) fn forward_or_override_enum(
        &self,
        variant: &Ident,
        which_fn: WhichFn,
        mut f: impl FnMut(&DiagnosticConcreteArgs) -> Option<TokenStream>,
    ) -> Option<TokenStream> {
        match self {
            Self::Transparent(forward) => Some(forward.gen_enum_match_arm(variant, which_fn)),
            Self::Concrete(concrete) => f(concrete).or_else(|| {
                concrete
                    .forward
                    .as_ref()
                    .map(|forward| forward.gen_enum_match_arm(variant, which_fn))
            }),
        }
    }
}

#[derive(Default)]
pub struct DiagnosticConcreteArgs {
    pub code: Option<Code>,
    pub severity: Option<Severity>,
    pub help: Option<Help>,
    pub labels: Option<Labels>,
    pub source_code: Option<SourceCode>,
    pub url: Option<Url>,
    pub forward: Option<Forward>,
    pub related: Option<Related>,
    pub diagnostic_source: Option<DiagnosticSource>,
}

impl DiagnosticConcreteArgs {
    fn for_fields(fields: &Fields) -> Result<Self> {
        Ok(DiagnosticConcreteArgs {
            labels: Labels::from_fields(fields)?,
            source_code: SourceCode::from_fields(fields),
            related: Related::from_fields(fields),
            help: Help::from_fields(fields),
            diagnostic_source: DiagnosticSource::from_fields(fields),
            ..Default::default()
        })
    }

    fn add_args(
        &mut self,
        attr: &Attribute,
        args: impl Iterator<Item = DiagnosticArg>,
        errors: &mut Vec<Error>,
    ) {
        let set = |taken: bool, name: &str, errors: &mut Vec<Error>| {
            if taken {
                errors.push(Error::new_spanned(
                    attr,
                    format!("{name} has already been specified"),
                ));
            }
        };
        for arg in args {
            match arg {
                DiagnosticArg::Transparent => {
                    errors.push(Error::new_spanned(attr, "transparent not allowed"));
                }
                DiagnosticArg::Forward(to_field) => {
                    set(self.forward.is_some(), "forward", errors);
                    self.forward = Some(to_field);
                }
                DiagnosticArg::Code(new_code) => {
                    set(self.code.is_some(), "code", errors);
                    self.code = Some(new_code);
                }
                DiagnosticArg::Severity(sev) => {
                    set(self.severity.is_some(), "severity", errors);
                    self.severity = Some(sev);
                }
                DiagnosticArg::Help(hl) => {
                    set(self.help.is_some(), "help", errors);
                    self.help = Some(hl);
                }
                DiagnosticArg::Url(u) => {
                    set(self.url.is_some(), "url", errors);
                    self.url = Some(u);
                }
            }
        }
    }
}

/// The options of `#[diagnostic(...)]`, which syn reads in any delimiter.
fn parse_args(attr: &Attribute) -> Result<Vec<DiagnosticArg>> {
    let group = match attr.kind() {
        AttrKind::List(group) => group,
        AttrKind::Flag => {
            let path = body(attr)
                .into_iter()
                .next()
                .map_or(attr.span(), |token| token.span());
            return Err(Error::new(
                path,
                "expected attribute arguments in parentheses: #[diagnostic(...)]",
            ));
        }
        AttrKind::Value(_) => {
            let eq = body(attr).into_iter().find(|token| is_punct(token, '='));
            let span = eq.map_or(attr.span(), |token| token.span());
            return Err(Error::new(span, "expected parentheses: #[diagnostic(...)]"));
        }
    };
    if group.delimiter() == Delimiter::Parenthesis {
        return Ok(attr.parse_args(diagnostic_args)?);
    }
    let tokens = winnow_syn::token_vec(group.stream());
    Ok(diagnostic_args.parse_next(&mut Tokens::new(&tokens))?)
}

fn diagnostic_args(input: &mut Tokens<'_>) -> Parsed<Vec<DiagnosticArg>> {
    terminated(list(diagnostic_arg::parse), eof.context("`,`")).parse_next(input)
}

/// The tokens inside `#[...]`.
fn body(attr: &Attribute) -> Vec<TokenTree> {
    match attr.tokens().clone().into_iter().last() {
        Some(TokenTree::Group(group)) => winnow_syn::token_vec(group.stream()),
        _ => Vec::new(),
    }
}

impl DiagnosticDefArgs {
    fn parse(fields: &Fields, attrs: &[&Attribute], allow_transparent: bool) -> Result<Self> {
        let mut errors = Vec::new();

        // Handle the only condition where Transparent is allowed
        if allow_transparent && attrs.len() == 1 {
            if let Ok(args) = parse_args(attrs[0]) {
                if matches!(args.first(), Some(DiagnosticArg::Transparent)) {
                    let forward = Forward::for_transparent_field(fields)?;
                    return Ok(Self::Transparent(forward));
                }
            }
        }

        // Create errors for any appearances of Transparent
        let error_message = if allow_transparent {
            "diagnostic(transparent) not allowed in combination with other args"
        } else {
            "diagnostic(transparent) not allowed here"
        };

        let mut concrete = DiagnosticConcreteArgs::for_fields(fields)?;
        for attr in attrs {
            let args = match parse_args(attr) {
                Ok(args) => args,
                Err(error) => {
                    errors.push(error);
                    continue;
                }
            };

            if args
                .iter()
                .any(|arg| matches!(arg, DiagnosticArg::Transparent))
            {
                errors.push(Error::new_spanned(attr, error_message));
            }

            let args = args
                .into_iter()
                .filter(|arg| !matches!(arg, DiagnosticArg::Transparent));

            concrete.add_args(attr, args, &mut errors);
        }

        match errors.into_iter().reduce(|mut lhs, rhs| {
            lhs.combine(rhs);
            lhs
        }) {
            Some(error) => Err(error),
            None => Ok(DiagnosticDefArgs::Concrete(Box::new(concrete))),
        }
    }
}

fn diagnostic_attrs(attrs: &[Attribute]) -> impl Iterator<Item = &Attribute> {
    attrs.iter().filter(|attr| attr.path() == "diagnostic")
}

impl Diagnostic {
    pub fn from_derive_input(input: DeriveInput) -> Result<Self> {
        let input_attrs: Vec<&Attribute> = diagnostic_attrs(&input.attrs).collect();
        Ok(match input.data {
            Data::Struct(fields) => {
                let args = DiagnosticDefArgs::parse(&fields, &input_attrs, true)?;
                Diagnostic::Struct {
                    fields,
                    ident: input.ident,
                    generics: input.generics,
                    args,
                }
            }
            Data::Enum(variants) => {
                let mut vars = Vec::new();
                for var in variants {
                    let mut variant_attrs = input_attrs.clone();
                    variant_attrs.extend(diagnostic_attrs(&var.attrs));
                    let args = DiagnosticDefArgs::parse(&var.fields, &variant_attrs, true)?;
                    vars.push(DiagnosticDef {
                        ident: var.ident.clone(),
                        fields: var.fields.clone(),
                        args,
                    });
                }
                Diagnostic::Enum {
                    ident: input.ident,
                    generics: input.generics,
                    variants: vars,
                }
            }
            Data::Union(_) => {
                return Err(Error::new(
                    input.ident.span(),
                    "Can't derive Diagnostic for Unions",
                ))
            }
        })
    }

    pub fn gen(&self) -> TokenStream {
        match self {
            Self::Struct {
                ident,
                fields,
                generics,
                args,
            } => {
                let (impl_generics, ty_generics, where_clause) =
                    winnow_syn::emit::generics_for_impl(generics);
                match args {
                    DiagnosticDefArgs::Transparent(forward) => {
                        let code_method = forward.gen_struct_method(WhichFn::Code);
                        let help_method = forward.gen_struct_method(WhichFn::Help);
                        let url_method = forward.gen_struct_method(WhichFn::Url);
                        let labels_method = forward.gen_struct_method(WhichFn::Labels);
                        let source_code_method = forward.gen_struct_method(WhichFn::SourceCode);
                        let severity_method = forward.gen_struct_method(WhichFn::Severity);
                        let related_method = forward.gen_struct_method(WhichFn::Related);
                        let diagnostic_source_method =
                            forward.gen_struct_method(WhichFn::DiagnosticSource);

                        quote! {
                            impl #impl_generics miette::Diagnostic for #ident #ty_generics #where_clause {
                                #code_method
                                #help_method
                                #url_method
                                #labels_method
                                #severity_method
                                #source_code_method
                                #related_method
                                #diagnostic_source_method
                            }
                        }
                    }
                    DiagnosticDefArgs::Concrete(concrete) => {
                        let forward = |which| {
                            concrete
                                .forward
                                .as_ref()
                                .map(|fwd| fwd.gen_struct_method(which))
                        };
                        let code_body = concrete
                            .code
                            .as_ref()
                            .and_then(|x| x.gen_struct())
                            .or_else(|| forward(WhichFn::Code));
                        let help_body = concrete
                            .help
                            .as_ref()
                            .and_then(|x| x.gen_struct(fields))
                            .or_else(|| forward(WhichFn::Help));
                        let sev_body = concrete
                            .severity
                            .as_ref()
                            .and_then(|x| x.gen_struct())
                            .or_else(|| forward(WhichFn::Severity));
                        let rel_body = concrete
                            .related
                            .as_ref()
                            .and_then(|x| x.gen_struct())
                            .or_else(|| forward(WhichFn::Related));
                        let url_body = concrete
                            .url
                            .as_ref()
                            .and_then(|x| x.gen_struct(ident, fields))
                            .or_else(|| forward(WhichFn::Url));
                        let labels_body = concrete
                            .labels
                            .as_ref()
                            .and_then(|x| x.gen_struct(fields))
                            .or_else(|| forward(WhichFn::Labels));
                        let src_body = concrete
                            .source_code
                            .as_ref()
                            .and_then(|x| x.gen_struct(fields))
                            .or_else(|| forward(WhichFn::SourceCode));
                        let diagnostic_source = concrete
                            .diagnostic_source
                            .as_ref()
                            .and_then(|x| x.gen_struct())
                            .or_else(|| forward(WhichFn::DiagnosticSource));
                        quote! {
                            impl #impl_generics miette::Diagnostic for #ident #ty_generics #where_clause {
                                #code_body
                                #help_body
                                #sev_body
                                #rel_body
                                #url_body
                                #labels_body
                                #src_body
                                #diagnostic_source
                            }
                        }
                    }
                }
            }
            Self::Enum {
                ident,
                generics,
                variants,
            } => {
                let (impl_generics, ty_generics, where_clause) =
                    winnow_syn::emit::generics_for_impl(generics);
                let code_body = Code::gen_enum(variants);
                let help_body = Help::gen_enum(variants);
                let sev_body = Severity::gen_enum(variants);
                let labels_body = Labels::gen_enum(variants);
                let src_body = SourceCode::gen_enum(variants);
                let rel_body = Related::gen_enum(variants);
                let url_body = Url::gen_enum(ident, variants);
                let diagnostic_source_body = DiagnosticSource::gen_enum(variants);
                quote! {
                    impl #impl_generics miette::Diagnostic for #ident #ty_generics #where_clause {
                        #code_body
                        #help_body
                        #sev_body
                        #labels_body
                        #src_body
                        #rel_body
                        #url_body
                        #diagnostic_source_body
                    }
                }
            }
        }
    }
}
