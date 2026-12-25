//! Names of the generated items. They are part of the protocol between the
//! macros: `partial!` and the helpers find things by these names.

use proc_macro2::{Group, Ident, Span, TokenStream, TokenTree};
use syn::ext::IdentExt;

/// Name of the type-witness member of a view and of a helper's last parameter.
pub const WITNESS: &str = "__ty";

/// The identifier without `r#`.
pub fn plain(id: &Ident) -> String {
    id.unraw().to_string()
}

/// Opaque wrapper of one field: `__Type__f_field`.
pub fn handle(ty: &Ident, field: &Ident) -> String {
    format!("__{}__f_{}", plain(ty), plain(field))
}

/// The struct split into field handles: `__Type__View`.
pub fn view(ty: &Ident) -> String {
    format!("__{}__View", plain(ty))
}

/// The same split behind a shared reference: `__Type__Shared`.
pub fn shared_view(ty: &Ident) -> String {
    format!("__{}__Shared", plain(ty))
}

/// Carrier macro of a method. The name shows up in "cannot find macro"
/// errors when a method has no `#[borrows]`, so it is worded for that case.
pub fn carrier(ty: &Ident, method: &Ident) -> String {
    format!("__{}__borrows_of_{}", plain(ty), plain(method))
}

/// The copy of a method that takes field handles instead of `self`.
pub fn helper(method: &Ident) -> String {
    format!("__partial_{}", plain(method))
}

/// Macro that maps a field name to its handle type.
pub fn field_macro(ty: &Ident) -> String {
    format!("__{}__field", plain(ty))
}

/// Re-export of this crate next to the struct, so that generated macros can
/// reach the hidden proc macros from any crate.
pub fn runtime(ty: &Ident) -> String {
    format!("__{}__pb", plain(ty))
}

pub fn fnv(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3))
}

/// Moves every token to `at`, keeping its hygiene: diagnostics about the
/// generated code then point to the user's code that caused it.
pub fn relocate(ts: TokenStream, at: Span) -> TokenStream {
    ts.into_iter()
        .map(|mut t| {
            if let TokenTree::Group(g) = &t {
                let mut ng = Group::new(g.delimiter(), relocate(g.stream(), at));
                ng.set_span(g.span().located_at(at));
                return TokenTree::Group(ng);
            }
            t.set_span(t.span().located_at(at));
            t
        })
        .collect()
}
