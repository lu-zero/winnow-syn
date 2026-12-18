//! Parse, emit and compare against syn 3, which says what the tokens should be.

use proc_macro2::{Delimiter, Group, TokenStream, TokenTree};
use quote::ToTokens;
use winnow_syn::derive::{derive_input, derive_input_with_helpers, Data, DeriveInput, Fields};
use winnow_syn::expr::{parse_expr, Expr, Lit};
use winnow_syn::ty::{parse_type, Type};
use winnow_syn::{emit, Result};

fn tokens(source: &str) -> TokenStream {
    source.parse().unwrap()
}

/// Both sides go through syn, so spacing compares equal.  Emission always adds
/// a trailing comma to struct literals and tuples, so sources need one too.
fn assert_same<T: syn::parse::Parse + ToTokens>(source: &str, emitted: TokenStream) {
    let want = syn::parse_str::<T>(source).unwrap().to_token_stream();
    let got = syn::parse2::<T>(emitted.clone())
        .unwrap_or_else(|e| panic!("`{source}` was emitted as `{emitted}`: {e}"))
        .to_token_stream();
    assert_eq!(got.to_string(), want.to_string(), "{source}");
}

fn assert_types(sources: &[&str]) {
    for source in sources {
        let ty = parse_type(tokens(source)).unwrap_or_else(|e| panic!("`{source}`: {e:?}"));
        assert_same::<syn::Type>(source, emit::type_tokens(&ty));
    }
}

fn assert_exprs(sources: &[&str]) {
    for source in sources {
        let expr = parse_expr(tokens(source)).unwrap_or_else(|e| panic!("`{source}`: {e:?}"));
        assert_same::<syn::Expr>(source, emit::expr_tokens(&expr));
    }
}

#[test]
fn parenthesized_trait_bounds_are_emitted() {
    assert_types(&[
        "Box<dyn Fn(u8) -> u8>",
        "impl FnOnce()",
        "dyn for<'a> Fn(&'a str) -> &'a str + Send",
    ]);
}

#[test]
fn lifetime_bounds_keep_their_apostrophe() {
    assert_types(&["Box<dyn Error + 'static>", "impl Iterator<Item = u8> + 'a"]);
}

#[test]
fn parentheses_are_not_a_tuple() {
    assert_types(&["(T)", "(T,)", "()", "&'a (dyn A + Send)"]);
}

#[test]
fn fn_pointers_keep_their_qualifiers() {
    assert_types(&[
        "unsafe extern \"C\" fn(u8) -> u8",
        "extern fn()",
        "HashMap<fn() -> A, B>",
    ]);
    let named = parse_type(tokens("fn(x: u8, _: a::B, y: ::a::B, a::B)")).unwrap();
    assert_same::<syn::Type>(
        "fn(x: u8, _: a::B, y: ::a::B, a::B)",
        emit::type_tokens(&named),
    );
    let variadic = parse_type(tokens("extern \"C\" fn(args: ...)")).unwrap();
    assert_same::<syn::Type>("extern \"C\" fn(args: ...)", emit::type_tokens(&variadic));
}

#[test]
fn fn_pointer_parameter_attributes_are_kept_opaque() {
    // `BareFnArg` has no attributes field, so an attributed parameter stays an
    // opaque type: its tokens are kept, but it is not compared by variant.
    let ty = parse_type(tokens("fn(#[allow(x)] u8)")).unwrap();
    let Type::BareFn { inputs, .. } = &ty else {
        panic!("expected a fn pointer");
    };
    assert!(matches!(inputs[0].ty, Type::Opaque(_)));
    assert_same::<syn::Type>("fn(#[allow(x)] u8)", emit::type_tokens(&ty));
}

#[test]
fn qualified_paths_keep_the_leading_colons_of_the_trait() {
    assert_types(&["<T as ::a::B>::C", "<T as a::B>::C", "<T>::C"]);
}

#[test]
fn unparsed_tokens_in_a_type_list_are_an_error() {
    assert!(parse_type(tokens("(A B)")).is_err());
    assert!(parse_type(tokens("fn(A B)")).is_err());
}

#[test]
fn expression_paths_use_a_turbofish() {
    assert_exprs(&[
        "Foo::<u8>::new()",
        "S::<u8> { a: 1, }",
        "<T as Tr>::f(x)",
        "<T>::g::<u8>()",
    ]);
}

#[test]
fn expression_keywords_and_punctuation_survive() {
    assert_exprs(&[
        "async move { x }",
        "|x: u8| -> Vec<u8> { x }",
        "'a: loop { break 'a; }",
        "'a: loop { continue 'a; }",
        "S { a, .. }",
        "S { a: 1, ..s }",
        "t.0.1",
    ]);
}

#[test]
fn underscore_is_an_infer_expression() {
    assert_exprs(&["_"]);
    assert!(matches!(
        parse_expr(tokens("_")).unwrap(),
        Expr::Infer { .. }
    ));
}

#[test]
fn string_escapes_decode_like_syn() {
    for source in [r#""\x41\u{200b}\n""#, "\"a\\\n   b\"", r##"r#"\x41"#"##] {
        let want = syn::parse_str::<syn::LitStr>(source).unwrap().value();
        let parsed = parse_expr(tokens(source)).unwrap();
        assert_eq!(parsed.as_str(), Some(want.as_str()), "{source}");
    }
}

#[test]
fn commas_inside_an_argument_do_not_split_it() {
    assert_exprs(&[
        "f(g::<A, B>(1), 2)",
        "v.fold(0, |a, b| a + b)",
        "(x,)",
        "(x)",
    ]);
    let Expr::Call { args, .. } = parse_expr(tokens("f(g::<A, B>(1), 2)")).unwrap() else {
        panic!()
    };
    assert_eq!(args.len(), 2);
}

#[test]
fn numeric_literal_kinds_match_syn() {
    for source in [
        "1", "1usize", "1isize", "0xE5", "0x1f32", "0b1", "1e3", "1E-3", "1.5", "1f32", "1_f64",
    ] {
        let ours = match parse_expr(tokens(source)).unwrap() {
            Expr::Lit(Lit::Int(_)) => "int",
            Expr::Lit(Lit::Float(_)) => "float",
            other => panic!("{source}: {other:?}"),
        };
        let syns = match syn::parse_str::<syn::Lit>(source).unwrap() {
            syn::Lit::Int(_) => "int",
            syn::Lit::Float(_) => "float",
            _ => unreachable!(),
        };
        assert_eq!(ours, syns, "{source}");
    }
}

fn unspaced(tokens: TokenStream) -> String {
    tokens.to_string().replace(' ', "")
}

fn variants(source: &str) -> Vec<(String, Option<String>)> {
    let Data::Enum(variants) = derive_input(tokens(source)).unwrap().data else {
        panic!("{source}")
    };
    variants
        .into_iter()
        .map(|v| (v.ident.to_string(), v.discriminant.map(unspaced)))
        .collect()
}

#[test]
fn discriminants_end_at_their_own_comma() {
    for discriminant in [
        "1 << 2",
        "X << 2",
        "X < Y",
        "Foo::<A, B>::X",
        "<A as Tr<B, C>>::X",
        "1 << <A as Tr<B, C>>::X",
        "X as <A as Tr<B, C>>::T",
        "F::<fn() -> A, B>::X",
        "x as Foo<u8, u16>",
        "x as Foo<u8, u16> + 1",
    ] {
        let source = format!("enum E {{ A = {discriminant}, #[x] B(u8), C }}");
        let syn::Data::Enum(want) = syn::parse_str::<syn::DeriveInput>(&source).unwrap().data
        else {
            unreachable!()
        };
        let want: Vec<_> = want
            .variants
            .into_iter()
            .map(|v| {
                let discriminant = v.discriminant.map(|d| unspaced(d.1.to_token_stream()));
                (v.ident.to_string(), discriminant)
            })
            .collect();
        assert_eq!(variants(&source), want, "{source}");
    }
}

#[test]
fn arrows_do_not_close_angle_brackets() {
    let source = "struct S<F: Fn() -> u8, T>(HashMap<fn() -> F, T>, u8);";
    let Data::Struct(Fields::Unnamed(fields)) = derive_input(tokens(source)).unwrap().data else {
        panic!()
    };
    assert_eq!(fields.len(), 2);
}

/// The impl header, with each side's where clause added to the same item.
fn assert_impl_header(source: &str, where_clause: &str) {
    let ours = derive_input(tokens(source)).unwrap();
    let (params, args, predicates) = emit::generics_for_impl(&ours.generics);
    let theirs = syn::parse_str::<syn::DeriveInput>(source).unwrap();
    let (want_params, want_args, _) = theirs.generics.split_for_impl();
    let want = format!(
        "impl {} T for S {} {where_clause} {{}}",
        params,
        want_args.to_token_stream()
    );
    assert_same::<syn::ItemImpl>(
        &want,
        quote::quote! { impl #params T for S #args #predicates {} },
    );
    if where_clause.is_empty() {
        // Through syn, so a written bound's original spacing does not matter.
        let ours = syn::parse2::<syn::Generics>(params.clone()).unwrap();
        let theirs = syn::parse2::<syn::Generics>(want_params.to_token_stream()).unwrap();
        assert_eq!(
            ours.to_token_stream().to_string(),
            theirs.to_token_stream().to_string()
        );
    }
}

#[test]
fn impl_generics_drop_defaults_and_keep_bounds() {
    assert_impl_header("struct S<T: Clone = u8>(T);", "");
    assert_impl_header("struct S<'d, R: Read<'d> = &'d [u8]>(&'d R);", "");
    assert_impl_header("struct S<F: Fn() -> u8, T>(F, T);", "");
    // A lifetime bound stays on its parameter, as syn prints it.
    let ours = derive_input(tokens("struct S<'a, 'b: 'a>(&'a u8, &'b u8);")).unwrap();
    let (params, args, predicates) = emit::generics_for_impl(&ours.generics);
    assert_eq!(
        params.to_string(),
        quote::quote! { <'a, 'b: 'a> }.to_string()
    );
    assert_eq!(args.to_string(), quote::quote! { <'a, 'b> }.to_string());
    assert_eq!(predicates.to_string(), "");
    assert_impl_header("struct S<'a, 'b: 'a>(&'a u8, &'b u8);", "");
    assert_impl_header(
        "struct S<'a, 'b: 'a, T>(&'a T, &'b T) where T: 'b;",
        "where T: 'b",
    );
}

#[test]
fn a_parenthesised_tuple_field_type_is_not_a_visibility() {
    for source in ["struct S(pub (u8, u16,));", "struct S(pub (crate::X));"] {
        let Data::Struct(fields) = derive_input(tokens(source)).unwrap().data else {
            panic!()
        };
        let field = fields.iter().next().unwrap();
        assert_eq!(field.vis.to_string(), "pub");
        let want = syn::parse_str::<syn::ItemStruct>(source).unwrap();
        let want = want.fields.iter().next().unwrap().ty.to_token_stream();
        assert_same::<syn::Type>(&want.to_string(), emit::type_tokens(&field.ty));
    }
}

#[test]
fn only_structs_have_tuple_or_unit_bodies() {
    for source in ["enum E(u8);", "enum E;", "union U(u8);", "union U;"] {
        assert!(derive_input(tokens(source)).is_err(), "{source}");
    }
}

fn invisible(source: &str) -> TokenStream {
    TokenTree::Group(Group::new(Delimiter::None, tokens(source))).into()
}

#[test]
fn macro_fragments_arrive_in_invisible_groups() {
    for vis in ["", "pub", "pub(crate)"] {
        let mut input = invisible(vis);
        input.extend(tokens("struct S;"));
        let parsed = derive_input(input).unwrap();
        assert_eq!(parsed.vis.to_string(), tokens(vis).to_string());
    }
    let meta = invisible("deser(rename = \"x\")");
    let parsed = derive_input(quote::quote! { #[#meta] struct S; }).unwrap();
    assert_eq!(parsed.attrs[0].path(), "deser");
    assert!(parsed.attrs[0].meta()[0].path.is("rename"));
}

fn with_deser(source: &str) -> Result<DeriveInput> {
    derive_input_with_helpers(tokens(source), &["deser"])
}

#[test]
fn helper_attributes_are_kept_as_tokens() {
    let source = r#"
        #[error("bad {0}")]
        #[deser(rename = "x")]
        enum E { #[error("a", 1)] A(#[regex("[a-z]+")] u8) }
    "#;
    assert!(derive_input(tokens(source)).is_err());
    let parsed = with_deser(source).unwrap();
    assert_eq!(parsed.attrs[0].path(), "error");
    assert!(parsed.attrs[0].meta().is_empty());
    // A helper is the derive's own: it keeps its tokens, and no meta is parsed.
    assert_eq!(parsed.attrs[1].path(), "deser");
    assert!(parsed.attrs[1].meta().is_empty());
    let items = winnow_syn::attrs::meta_list_tokens(parsed.attrs[1].args().unwrap()).unwrap();
    assert!(items[0].path.is("rename"));

    // Even contents that are not a meta list are kept for the helper's grammar.
    for source in [
        "#[deser(\"x\")] struct S;",
        "struct S { #[deser(1)] a: u8 }",
    ] {
        assert!(with_deser(source).is_ok(), "{source}");
    }
    // Only a first path segment counts as the helper's name.
    assert!(with_deser("#[a::deser(\"x\")] struct S;").is_err());
}
