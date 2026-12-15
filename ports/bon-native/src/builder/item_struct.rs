use super::builder_gen::MacroOutput;
use super::builder_gen::input_struct::StructInputCtx;
use crate::util::prelude::*;

pub(crate) fn generate(orig_struct: winnow_syn::derive::DeriveInput) -> Result<TokenStream> {
    let struct_ident = orig_struct.ident.clone();
    let ctx = StructInputCtx::new(orig_struct)?;

    let MacroOutput {
        mut start_fn,
        other_items,
    } = ctx.into_builder_gen_ctx()?.output()?;

    let impl_generics = match &mut start_fn.kind {
        winnow_syn::item::ItemKind::Fn(fn_item) => std::mem::take(&mut fn_item.sig.generics),
        _ => bail!(
            &start_fn.span,
            "internal error: the generated start function is not a function"
        ),
    };

    let (generics_decl, generic_args, where_clause) =
        winnow_syn::emit::generics_for_impl(&impl_generics);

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
