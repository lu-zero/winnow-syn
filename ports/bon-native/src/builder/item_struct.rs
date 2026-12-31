use super::builder_gen::MacroOutput;
use super::builder_gen::StartFnGenerics;
use super::builder_gen::input_struct::StructInputCtx;
use crate::util::prelude::*;

pub(crate) fn generate(orig_struct: winnow_syn::derive::DeriveInput) -> Result<TokenStream> {
    let struct_ident = orig_struct.ident.clone();
    let ctx = StructInputCtx::new(orig_struct)?;

    let MacroOutput {
        start_fn,
        impl_generics,
        other_items,
    } = ctx
        .into_builder_gen_ctx()?
        .output(StartFnGenerics::OnImplHeader)?;

    let (generics_decl, generic_args, where_clause) =
        impl_generics.expect("the derive path moves the start fn generics to the impl header");

    Ok(quote! {
        #[automatically_derived]
        impl #generics_decl #struct_ident #generic_args
            #where_clause
        {
            #start_fn
        }

        #other_items
    })
}
