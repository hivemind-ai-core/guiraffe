use proc_macro_crate::{FoundCrate, crate_name};
use proc_macro2::{Ident, Span, TokenStream};
use quote::quote;

/// Resolve the consumer's GPUI API, preferring the GUIraffe facade over a direct engine.
pub(crate) fn gpui() -> syn::Result<TokenStream> {
    for package in ["guiraffe-gpui", "guiraffe-gpui-core"] {
        if let Ok(found) = crate_name(package) {
            return Ok(found_crate_path(found));
        }
    }
    Err(syn::Error::new(
        Span::call_site(),
        "IntoPlot requires a direct dependency on guiraffe-gpui or guiraffe-gpui-core",
    ))
}

fn found_crate_path(found: FoundCrate) -> TokenStream {
    match found {
        FoundCrate::Itself => quote!(crate),
        FoundCrate::Name(name) => {
            let ident = Ident::new(&name, Span::call_site());
            quote!(::#ident)
        }
    }
}

/// Resolve the `gpui-component` API exposed to the crate where a macro is
/// expanded, mirroring [`gpui`]: `guiraffe-gpui` consumers reach it as
/// `guiraffe_gpui::component`, standalone consumers as `gpui_component`, and the
/// crate itself as `crate`.
pub(crate) fn component() -> syn::Result<TokenStream> {
    match crate_name("guiraffe-gpui") {
        Ok(found) => {
            let kit = found_crate_path(found);
            Ok(quote!(#kit::component))
        }
        Err(kit_error) => crate_name("guiraffe-gpui-component").map(found_crate_path).map_err(
            |component_error| {
                syn::Error::new(
                    Span::call_site(),
                    format!(
                        "IntoPlot requires a direct dependency on `guiraffe-gpui` or `guiraffe-gpui-component`: \
                         guiraffe-gpui lookup failed: {kit_error}; guiraffe-gpui-component lookup failed: \
                         {component_error}"
                    ),
                )
            },
        ),
    }
}
