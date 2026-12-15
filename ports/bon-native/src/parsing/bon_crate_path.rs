use crate::util::prelude::*;
use winnow_syn::meta::FromMeta;
use winnow_syn::path::Path;

#[derive(Debug, Clone, Default)]
pub(crate) enum BonCratePath {
    #[default]
    Default,
    Explicit(Path),
}

impl FromMeta for BonCratePath {
    fn from_nested_meta(meta: &winnow_syn::meta::NestedMeta) -> Result<Self> {
        let path = super::parse_path_mod_style(meta)?;

        let prefix = &path
            .segments
            .first()
            .ok_or_else(|| err!(&path.span(), "path must have at least one segment"))?
            .ident;

        let is_absolute = path.leading_colon || prefix == "crate" || prefix == "$crate";

        if is_absolute {
            return Ok(Self::Explicit(path));
        }

        if prefix == "super" || prefix == "self" {
            bail!(
                &path.span(),
                "path must not be relative; specify the path that starts with `crate::` \
                instead; if you want to refer to a reexport from an external crate then \
                use leading colons like `::crate_name::reexport::path::bon`"
            )
        }

        let path_str = path_to_string(&path);

        bail!(
            &path.span(),
            "path must be absolute; if you want to refer to a reexport from an external \
            crate then add leading colons like `::{path_str}`; if the path leads to a module \
            in the current crate, then specify the absolute path with `crate` like \
            `crate::reexport::path::bon` or `$crate::reexport::path::bon` (if within a macro)"
        );
    }
}

fn path_to_string(path: &Path) -> String {
    path.segments
        .iter()
        .map(|segment| segment.ident.to_string())
        .collect::<Vec<_>>()
        .join("::")
}

impl ToTokens for BonCratePath {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        match self {
            Self::Default => tokens.extend(quote!(::bon)),
            Self::Explicit(path) => path.to_tokens(tokens),
        }
    }
}
