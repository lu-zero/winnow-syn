use super::snapshot;
use crate::util::prelude::*;

#[allow(non_camel_case_types)]
#[derive(Copy, Clone)]
enum MacroKind {
    // The `builder` variant is constructed by `test_codegen!` when a case is
    // tagged `#[builder]`; no case currently is, but the macro still expands
    // the match arm that reads it.
    #[allow(dead_code)]
    builder,
    bon,
}

#[track_caller]
fn assert_builder_codegen(
    macro_kind: MacroKind,
    test_name: &'static str,
    params: TokenStream,
    item: TokenStream,
) {
    let sut = match macro_kind {
        MacroKind::builder => crate::builder::generate_from_attr,
        MacroKind::bon => crate::bon::generate,
    };

    let actual = sut(params, item);
    let actual = match winnow_syn::item::parse_items(actual.clone()) {
        Ok(items)
            if items
                .iter()
                .all(|item| crate::winnow_compat::validate_item_syntax(item).is_ok()) =>
        {
            super::pretty(quote!(#(#items)*))
        }
        // There is a syntax error, so we can't prettify it
        _ => actual.to_string(),
    };

    snapshot(test_name).assert_eq(&actual);
}

macro_rules! test_codegen {
    (
        #[$test_name:ident]
        #[$kind:ident$( ( $( $params:tt )* ) )?]
        $( $item:tt )*
    ) => {
        #[test]
        fn $test_name() {
            assert_builder_codegen(
                MacroKind::$kind,
                stringify!($test_name),
                quote!( $( $( $params )* )?),
                quote!( $( $item )* ),
            );
        }
    }
}

test_codegen! {
    #[bon_incomplete_if]
    #[bon]
    impl Sut {
        #[builder]
        fn sut() {
            if 1
        }
    }
}
