//! Partial borrows of struct fields across method calls.
//!
//! ```ignore
//! #[partial_borrows]
//! pub struct MyVec<T> { buf: Vec<T>, len: usize }
//!
//! #[partial_borrows]
//! impl<T> MyVec<T> {
//!     #[borrows(mut buf)]
//!     pub fn first_mut(&mut self) -> Option<&mut T> { self.buf.first_mut() }
//!
//!     #[borrows(len)]
//!     pub fn len(&self) -> usize { self.len }
//! }
//!
//! partial!(v: MyVec => {
//!     let x = v.first_mut();
//!     let n = v.len();          // ok: `buf` and `len` are disjoint
//!     use_both(x, n);
//! });
//! ```
//!
//! Outside `partial!` the methods are ordinary methods: they borrow the whole
//! `self` and the usual borrow checker rules apply.
//!
//! How it works
//! ------------
//! * `#[partial_borrows] struct S { a: A, b: B }` generates one opaque *handle*
//!   type per field: `#[repr(transparent)] struct __S__f_a { .., a: A }`, whose
//!   member has the visibility of the field. `&mut S` is split into a *view*
//!   struct `__S__View { pub a: &mut __S__f_a, pub b: &mut __S__f_b }`.
//!   `*view.a` and `*view.b` are distinct places for the borrow checker, and a
//!   handle gives no more access than the struct does. (`&mut A` ->
//!   `&mut __S__f_a` is the only `unsafe` in the generated code: a cast to a
//!   transparent wrapper.)
//! * `#[partial_borrows] impl S` generates, for every `#[borrows(..)]` method
//!   `m`, a helper `S::__partial_m(args.., handles..)` taking only the listed
//!   handles, and a hidden `macro_rules!` "carrier" `__S__borrows_of_m!` that
//!   knows which fields to pass. The original method is left untouched. Every
//!   method with a `self` receiver in such a block must have `#[borrows(..)]`;
//!   a method that needs the whole `self` says `#[borrows(*)]` and stays as
//!   written. Inside such a block `partial!(x: Self => ..)` may name the type
//!   as `Self`.
//! * `partial!(v: S => { .. })` creates a hidden view of `v` and rewrites every
//!   `v.m(args)` into a carrier call and every `v.field` into a handle access.
//!   The view holds references with the lifetime of the borrow of `v`, so
//!   references obtained inside the block may leave it.
//! * A carrier adds the method's field list to the call and passes it to the
//!   hidden `__call!`, which checks the list against what the caller can lend
//!   and builds the actual call of the helper.
//!
//! The carrier is the only way to tell a call site which fields a method needs:
//! proc macros cannot see each other's input and have no type information.
//! There is one carrier per *method*, so any number of impl blocks works.
//!
//! See README for the known limitations.

extern crate proc_macro;

mod block;
mod call;
mod expand_impl;
mod expand_struct;
mod names;
mod rewrite;

use proc_macro::TokenStream;
use quote::quote;
use syn::{Error, Item};

/// Put on a named-field `struct` and on its inherent `impl` blocks.
#[proc_macro_attribute]
pub fn partial_borrows(attr: TokenStream, item: TokenStream) -> TokenStream {
    // Different for every use of the attribute: it keeps the names of the
    // generated `macro_rules!` apart.
    let span = item.clone().into_iter().next().map_or_else(proc_macro::Span::call_site, |t| t.span());
    let unique = format!("{:?}{}", span, span.file());

    let item: proc_macro2::TokenStream = item.into();
    let attr: proc_macro2::TokenStream = attr.into();
    let result = if attr.is_empty() {
        match syn::parse2::<Item>(item.clone()) {
            Ok(Item::Struct(s)) => expand_struct::expand(&s, &unique),
            Ok(Item::Impl(i)) => return expand_impl::expand(i, &unique).into(),
            Ok(_) => Err(Error::new(
                proc_macro2::Span::call_site(),
                "#[partial_borrows] goes on a struct or on an inherent impl block",
            )),
            Err(e) => Err(e),
        }
    } else {
        Err(Error::new_spanned(attr, "#[partial_borrows] takes no arguments"))
    };
    match result {
        Ok(ts) => ts.into(),
        Err(e) => {
            // Keep the original item so that one error does not cascade.
            let e = e.to_compile_error();
            quote!(#item #e).into()
        }
    }
}

/// `partial!(v: Type => { ... })`, also with `self`, or
/// `partial!(name = expr: Type => { ... })` for an arbitrary place expression.
/// Several bindings may be given, separated by commas. The part after `=>`
/// is a block or a single expression; its value is the value of the macro.
#[proc_macro]
pub fn partial(input: TokenStream) -> TokenStream {
    block::expand(input.into()).unwrap_or_else(Error::into_compile_error).into()
}

/// Implementation detail: the last stage of a method call on a view.
#[doc(hidden)]
#[proc_macro]
pub fn __call(input: TokenStream) -> TokenStream {
    call::expand(input.into()).unwrap_or_else(Error::into_compile_error).into()
}

/// Implementation detail: reports a name in `#[borrows(..)]` that is not a field.
#[doc(hidden)]
#[proc_macro]
pub fn __no_field(input: TokenStream) -> TokenStream {
    call::no_field(input.into()).unwrap_or_else(Error::into_compile_error).into()
}
