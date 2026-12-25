//! `#[partial_borrows] struct`: field handles, the views and the splits.

use crate::names;
use proc_macro2::{Group, Ident, Span, TokenStream, TokenTree};
use quote::{format_ident, quote, ToTokens};
use syn::{Error, Fields, GenericParam, ItemStruct, Result};

pub fn expand(item: &ItemStruct, unique: &str) -> Result<TokenStream> {
    let Fields::Named(named) = &item.fields else {
        return Err(Error::new_spanned(&item.fields, "#[partial_borrows] supports only structs with named fields"));
    };
    let name = &item.ident;
    let vis = &item.vis;
    let (impl_generics, ty_generics, where_clause) = item.generics.split_for_impl();
    let self_ty = quote!(#name #ty_generics);

    let fields: Vec<&Ident> = named.named.iter().map(|f| f.ident.as_ref().unwrap()).collect();
    let field_vis: Vec<_> = named.named.iter().map(|f| &f.vis).collect();
    // A field type may say `Self`; outside the struct that has to be spelled out.
    let field_tys: Vec<TokenStream> =
        named.named.iter().map(|f| replace_self(f.ty.to_token_stream(), &self_ty)).collect();
    let handles: Vec<Ident> = fields.iter().map(|f| Ident::new(&names::handle(name, f), Span::call_site())).collect();

    let view = Ident::new(&names::view(name), Span::call_site());
    let shared = Ident::new(&names::shared_view(name), Span::call_site());
    let witness = Ident::new(names::WITNESS, Span::call_site());
    let runtime = Ident::new(&names::runtime(name), Span::call_site());
    let field_macro = Ident::new(&names::field_macro(name), Span::call_site());
    let raw_field_macro = format_ident!("{}_{:016x}", field_macro, names::fnv(&format!("{unique}{field_macro}")));

    // The view has one more parameter: the lifetime of the borrow of the struct.
    let mut view_generics = item.generics.clone();
    view_generics.params.insert(0, syn::parse_quote!('__v));
    let (view_decl, _, _) = view_generics.split_for_impl();
    let args: Vec<TokenStream> = item
        .generics
        .params
        .iter()
        .map(|p| match p {
            GenericParam::Lifetime(l) => l.lifetime.to_token_stream(),
            GenericParam::Type(t) => t.ident.to_token_stream(),
            GenericParam::Const(c) => c.ident.to_token_stream(),
        })
        .collect();

    let field_list = fields.iter().map(|f| format!("`{}`", names::plain(f))).collect::<Vec<_>>().join(", ");
    let no_field = format!("struct `{}` has no field `{{}}`; its fields are: {}", names::plain(name), field_list);

    Ok(quote! {
        #item

        // One opaque handle type per field: a transparent wrapper around the
        // field, which keeps the field's own visibility. `*view.a` and
        // `*view.b` are distinct places for the borrow checker, yet a handle
        // gives no more access to the data than the struct itself does. The
        // `PhantomData` ties the handle to the struct's generic parameters
        // even if the field type does not mention them.
        #(
            #[doc(hidden)]
            #[allow(non_camel_case_types, dead_code, clippy::all)]
            #[repr(transparent)]
            #vis struct #handles #impl_generics #where_clause {
                __owner: ::core::marker::PhantomData<fn() -> #self_ty>,
                #field_vis #fields: #field_tys,
            }
        )*

        // The view: public members named like the original fields. The witness
        // lets a call site infer the struct's generic parameters even for a
        // method that borrows no fields at all.
        #[doc(hidden)]
        #[allow(non_camel_case_types, dead_code)]
        #vis struct #view #view_decl #where_clause {
            pub #witness: ::core::marker::PhantomData<fn() -> #self_ty>,
            pub __borrow: ::core::marker::PhantomData<&'__v mut ()>,
            #(pub #fields: &'__v mut #handles #ty_generics,)*
        }

        // The same split of a `&self`. Nothing but a method that delegates to
        // its helper uses it: `partial!` always splits a `&mut`.
        #[doc(hidden)]
        #[allow(non_camel_case_types, dead_code)]
        #vis struct #shared #view_decl #where_clause {
            pub #witness: ::core::marker::PhantomData<fn() -> #self_ty>,
            pub __borrow: ::core::marker::PhantomData<&'__v ()>,
            #(pub #fields: &'__v #handles #ty_generics,)*
        }

        // SAFETY (of the generated code, both functions): a handle is
        // `#[repr(transparent)]` over the field type (its other member is a
        // `PhantomData`), so the two have the same layout and the pointer
        // casts are valid. Each new reference has the lifetime of the
        // reference to the field it is made from, and is unique or shared as
        // that one is. These casts are the only `unsafe` the macros generate.
        // There is no `#[allow(unsafe_code)]` here on purpose: the lint does
        // not look into the output of a macro from another crate, while an
        // `allow` would be an error in a crate with `#![forbid(unsafe_code)]`.
        #[allow(dead_code)]
        impl #impl_generics #self_ty #where_clause {
            #[doc(hidden)]
            #[inline(always)]
            #vis const fn __as_partial_view(&mut self) -> #view<'_, #(#args),*> {
                #view {
                    #witness: ::core::marker::PhantomData,
                    __borrow: ::core::marker::PhantomData,
                    #(#fields: unsafe { &mut *(&mut self.#fields as *mut #field_tys as *mut #handles #ty_generics) },)*
                }
            }

            #[doc(hidden)]
            #[inline(always)]
            #vis const fn __as_shared_view(&self) -> #shared<'_, #(#args),*> {
                #shared {
                    #witness: ::core::marker::PhantomData,
                    __borrow: ::core::marker::PhantomData,
                    #(#fields: unsafe { &*(&self.#fields as *const #field_tys as *const #handles #ty_generics) },)*
                }
            }
        }

        // Generated macros reach the hidden proc macros of this crate through
        // this re-export, so a crate that only calls `partial!` on the type
        // needs no particular name for `partial_borrows`.
        #[doc(hidden)]
        #[allow(unused_imports)]
        #vis use ::partial_borrows as #runtime;

        // Field name -> handle type, for the helpers' signatures. A name in
        // `#[borrows(..)]` that is not a field ends up in the last arm. The
        // `@get` arms give a delegating method its handles out of a view; for
        // an unknown field they repeat the error of the last arm word for
        // word, and the compiler shows identical errors once.
        #[doc(hidden)]
        macro_rules! #raw_field_macro {
            #((@get [$($view:tt)*] #fields) => { $($view)*.#fields };)*
            (@get [$($view:tt)*] $other:ident) => { #runtime::__no_field! { $other #no_field } };
            #(([$($p:tt)*] #fields [$($g:tt)*]) => { $($p)* #handles <$($g)*> };)*
            ([$($p:tt)*] $other:ident [$($g:tt)*]) => { $($p)* #runtime::__no_field! { $other #no_field } };
        }
        #[doc(hidden)]
        #[allow(unused_imports)]
        pub(crate) use #raw_field_macro as #field_macro;
    })
}

fn replace_self(ts: TokenStream, self_ty: &TokenStream) -> TokenStream {
    ts.into_iter()
        .flat_map(|t| match t {
            TokenTree::Ident(ref i) if i == "Self" => self_ty.clone(),
            TokenTree::Group(g) => {
                let mut ng = Group::new(g.delimiter(), replace_self(g.stream(), self_ty));
                ng.set_span(g.span());
                TokenTree::Group(ng).into()
            }
            t => t.into(),
        })
        .collect()
}
