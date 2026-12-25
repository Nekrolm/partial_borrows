//! `#[partial_borrows] impl`: a helper and a carrier for every method. The
//! helper has the method's body; the method itself only calls the helper.

use crate::names;
use crate::rewrite::{Declared, Rewriter, Var};
use proc_macro2::{Group, Ident, Span, TokenStream, TokenTree};
use quote::{format_ident, quote, quote_spanned, ToTokens};
use syn::parse::{ParseStream, Parser};
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::visit_mut::{self, VisitMut};
use syn::{
    Attribute, Error, FnArg, GenericArgument, GenericParam, ImplItem, ImplItemFn, ItemImpl, Lifetime, Meta, Pat,
    PathArguments, Receiver, ReceiverKind, Result, ReturnType, Safety, Token, Type, Visibility,
};

struct ImplCtx {
    ty_name: Ident,
    /// Path in front of the type name in `impl path::Type<..>`, with its
    /// trailing `::` (usually empty).
    ty_prefix: TokenStream,
    /// Generic arguments of the self type.
    ty_args: TokenStream,
    unique: String,
}

pub fn expand(mut item: ItemImpl, unique: &str) -> TokenStream {
    let ctx = match impl_ctx(&item, unique) {
        Ok(ctx) => ctx,
        Err(e) => {
            // Keep the original item so that one error does not cascade.
            strip_borrows(&mut item);
            let e = e.to_compile_error();
            return quote!(#item #e);
        }
    };
    let self_path = {
        let (prefix, name) = (&ctx.ty_prefix, &ctx.ty_name);
        quote!(#prefix #name)
    };

    let mut body = TokenStream::new();
    let mut carriers = TokenStream::new();
    let mut errors = TokenStream::new();
    for it in std::mem::take(&mut item.items) {
        let ImplItem::Fn(mut f) = it else {
            body.extend(name_self_in_partial(it.into_token_stream(), &self_path));
            continue;
        };
        let borrows = take_borrows(&mut f.attrs);
        // The method as written. A failed method is still emitted, so that its
        // error is the only one.
        let original = name_self_in_partial(f.to_token_stream(), &self_path);
        match expand_method(&ctx, &f, borrows, &self_path) {
            Ok(Method { method, helper, carrier }) => {
                if helper.is_some() {
                    // The method itself may be unused: `partial!` calls the helper.
                    body.extend(quote!(#[allow(dead_code)]));
                }
                body.extend(method.unwrap_or(original));
                body.extend(helper);
                carriers.extend(carrier);
            }
            Err(e) => {
                body.extend(original);
                errors.extend(e.to_compile_error());
            }
        }
    }
    item.items = vec![ImplItem::Verbatim(body)];
    quote!(#item #carriers #errors)
}

fn impl_ctx(item: &ItemImpl, unique: &str) -> Result<ImplCtx> {
    if let Some((_, for_token)) = &item.trait_ {
        let msg = "#[partial_borrows] supports only inherent impl blocks, not trait impls";
        return Err(Error::new(for_token.span, msg));
    }
    let bad_type = || Error::new_spanned(&item.self_ty, "#[partial_borrows] expects `impl Type<..>` with a plain path");
    let Type::Path(ty) = &*item.self_ty else { return Err(bad_type()) };
    if ty.qself.is_some() {
        return Err(bad_type());
    }
    let mut segments: Vec<_> = ty.path.segments.iter().collect();
    let last = segments.pop().ok_or_else(bad_type)?;
    if segments.iter().any(|s| !s.arguments.is_none()) {
        return Err(bad_type());
    }
    let ty_args = match &last.arguments {
        PathArguments::None => TokenStream::new(),
        PathArguments::AngleBracketed(a) => a.args.to_token_stream(),
        PathArguments::Parenthesized(_) => return Err(bad_type()),
    };
    let leading = &ty.path.leading_colon;
    let idents = segments.iter().map(|s| &s.ident);
    Ok(ImplCtx {
        ty_name: last.ident.clone(),
        ty_prefix: quote!(#leading #(#idents ::)*),
        ty_args,
        unique: unique.to_string(),
    })
}

fn is_borrows(a: &Attribute) -> bool {
    a.path().is_ident("borrows")
}

fn take_borrows(attrs: &mut Vec<Attribute>) -> Vec<Attribute> {
    let (borrows, rest) = std::mem::take(attrs).into_iter().partition(is_borrows);
    *attrs = rest;
    borrows
}

fn is_inline_never(a: &Attribute) -> bool {
    a.path().is_ident("inline") && a.parse_args::<Ident>().is_ok_and(|arg| arg == "never")
}

/// Used on the error path so that the stray helper attribute does not add noise.
fn strip_borrows(item: &mut ItemImpl) {
    for it in &mut item.items {
        if let ImplItem::Fn(f) = it {
            take_borrows(&mut f.attrs);
        }
    }
}

struct Method {
    /// The method rewritten to call its helper; `None` leaves it as written.
    method: Option<TokenStream>,
    helper: Option<TokenStream>,
    carrier: Option<TokenStream>,
}

/// `#[borrows(*)]` or `#[borrows(mut a, b)]`.
enum Spec {
    Whole,
    Fields(Vec<(Ident, bool)>),
}

fn parse_spec(attr: &Attribute) -> Result<Spec> {
    const USAGE: &str = "expected #[borrows(field, mut field, ..)] or #[borrows(*)]";
    let list = match &attr.meta {
        Meta::Path(_) => return Ok(Spec::Fields(Vec::new())),
        Meta::List(list) if matches!(list.delimiter, syn::MacroDelimiter::Paren(_)) => list,
        _ => return Err(Error::new_spanned(attr, USAGE)),
    };
    let parser = |input: ParseStream| -> Result<Spec> {
        if input.peek(Token![*]) {
            input.parse::<Token![*]>()?;
            if !input.is_empty() {
                return Err(input.error("`*` stands for the whole `self` and cannot be combined with fields"));
            }
            return Ok(Spec::Whole);
        }
        let field = |input: ParseStream| -> Result<(Ident, bool)> {
            let mutable = input.parse::<Option<Token![mut]>>()?.is_some();
            let name = input.parse::<Ident>().map_err(|e| Error::new(e.span(), "expected `field` or `mut field`"))?;
            Ok((name, mutable))
        };
        let fields: Vec<_> = Punctuated::<_, Token![,]>::parse_terminated_with(input, field)?.into_iter().collect();
        for (k, (name, _)) in fields.iter().enumerate() {
            if fields[..k].iter().any(|(other, _)| other == name) {
                return Err(Error::new(name.span(), "field listed twice in #[borrows]"));
            }
        }
        Ok(Spec::Fields(fields))
    };
    parser.parse2(list.tokens.clone())
}

fn expand_method(ctx: &ImplCtx, f: &ImplItemFn, borrows: Vec<Attribute>, self_path: &TokenStream) -> Result<Method> {
    let name = &f.sig.ident;
    let receiver = f.sig.receiver();
    let attr = match borrows.as_slice() {
        [] => {
            // Associated functions pass through; a method must say what it
            // borrows, so that it can be called on a view.
            if receiver.is_some() {
                return Err(Error::new(
                    name.span(),
                    format!(
                        "method `{name}` needs #[borrows(..)]: every method of a #[partial_borrows] impl \
                         block declares the fields it uses (`#[borrows(*)]` if it needs the whole `self`)"
                    ),
                ));
            }
            return Ok(Method { method: None, helper: None, carrier: None });
        }
        [attr] => attr,
        [_, second, ..] => return Err(Error::new_spanned(second, "duplicate #[borrows] attribute")),
    };
    let exported = matches!(f.vis, Visibility::Public(_));
    let spec = match parse_spec(attr)? {
        // The whole `self`: an ordinary method, emitted as written. Its
        // carrier only lets `__call!` explain why it cannot be called on a view.
        Spec::Whole => {
            let carrier = Some(carrier(ctx, &f.sig, exported, quote!(*)));
            return Ok(Method { method: None, helper: None, carrier });
        }
        Spec::Fields(fields) => fields,
    };
    let Some(receiver) = receiver else {
        return Err(Error::new_spanned(attr, "#[borrows] can only be applied to methods with a `self` receiver"));
    };
    let self_ref = self_reference(receiver, name)?;
    if !self_ref.mutable
        && let Some((field, _)) = spec.iter().find(|(_, mutable)| *mutable)
    {
        return Err(Error::new(
            field.span(),
            "`mut` borrow of a field requires a `&mut self` receiver; this method takes `self` by shared reference",
        ));
    }

    // Lifetime that stands for the borrow of `self`.
    let mut sig = f.sig.clone();
    let lt = match self_ref.lifetime.clone() {
        Some(lt) => lt,
        None => {
            sig.generics.params.insert(0, syn::parse_quote!('__s));
            Lifetime::new("'__s", Span::call_site())
        }
    };

    // The helper: the method with `self` replaced by a type witness and one
    // handle per listed field. The witness comes first: it fixes the struct's
    // generic parameters before the arguments are checked, as a receiver
    // would, so a wrong argument is reported as such and not as a mismatch of
    // the handles. The handles go *after* the user's parameters, so the
    // arguments are evaluated before the fields are borrowed: `v.push(v.len())`
    // works, as it does with ordinary methods thanks to two-phase borrows.
    sig.ident = Ident::new(&names::helper(name), name.span());
    let witness = Ident::new(names::WITNESS, Span::call_site());
    let user_params = sig.inputs.into_iter().filter(|a| !matches!(a, FnArg::Receiver(_)));
    sig.inputs = std::iter::once::<FnArg>(syn::parse_quote!(#witness: ::core::marker::PhantomData<fn() -> Self>))
        .chain(user_params)
        .collect();
    let (prefix, args) = (&ctx.ty_prefix, &ctx.ty_args);
    let field_macro = Ident::new(&names::field_macro(&ctx.ty_name), Span::call_site());
    let mut params = Vec::new();
    let mut fields = Vec::new();
    for (field, mutable) in spec {
        let param = format_ident!("__f_{}", names::plain(&field), span = field.span());
        let mutability = mutable.then(|| quote!(mut));
        // The macro maps the field to its handle type and reports an unknown
        // field at its name in the attribute.
        sig.inputs.push(syn::parse_quote!(#param: &#lt #mutability #prefix #field_macro!([#prefix] #field [#args])));
        params.push(param);
        fields.push((field, mutable));
    }
    ElideToSelf(&lt).visit_return_type_mut(&mut sig.output);
    let method = delegate(ctx, f, receiver, &self_ref, &fields, &sig.ident);

    // In the body the handles sit in a local struct, the helper's own small
    // view: `self.a` becomes `__self.a.a`, the same shape as in `partial!`.
    // (A place behind a struct member also keeps the compiler from suggesting
    // `&mut` for a handle parameter, which would point into the attribute.)
    // It has the span of the user's `self`, not of this macro: the compiler
    // names a variable in its messages only if it does not come from a macro.
    let view = Ident::new("__self", receiver.self_token.span);
    let members: Vec<&Ident> = fields.iter().map(|(f, _)| f).collect();
    let slots: Vec<Ident> = (0..members.len()).map(|k| format_ident!("__S{k}")).collect();
    let prelude = quote! {
        #[allow(non_camel_case_types)]
        struct __Self<__W, #(#slots),*> { #witness: __W, #(#members: #slots),* }
        let #view = __Self { #witness, #(#members: #params),* };
    };

    let carrier_spec = fields.iter().map(|(name, mutable)| {
        let mutability = mutable.then(|| quote!(mut));
        quote!(#mutability #name)
    });
    let carrier_spec = quote!(#(#carrier_spec),*);
    let rewriter = Rewriter {
        vars: vec![Var {
            name: "self".into(),
            ty: quote!(Self),
            module: ctx.ty_prefix.clone(),
            ty_name: ctx.ty_name.clone(),
            view,
            declared: Some(Declared { method: name.clone(), fields }),
        }],
    };
    let stmts: TokenStream = f.block.stmts.iter().map(ToTokens::to_token_stream).collect();
    let stmts = rewriter.rewrite(name_self_in_partial(stmts, self_path));
    let mut body = Group::new(proc_macro2::Delimiter::Brace, stmts);
    body.set_span(f.block.brace_token.span.join());
    // A delegating method already has an explicit future; so can its helper.
    let content = match future_output(&sig).filter(|_| method.is_some()) {
        Some(output) => explicit_future(&mut sig, &output, prelude, &body),
        None => {
            let stmts = body.stream();
            quote!(#prelude #stmts)
        }
    };
    let mut body = Group::new(proc_macro2::Delimiter::Brace, content);
    body.set_span(f.block.brace_token.span.join());

    // Everything except docs is kept on the helper (`#[cfg]`, `#[inline]`, ..).
    // The body is the user's and normally it is compiled only here, so its
    // lints stay on. The ones allowed are those that the added parameters
    // could trigger, and those about the types in a signature, which the
    // method reports for the same types. If the method keeps its own copy of
    // the body, that copy has the warnings and this one stays quiet.
    let attrs = f.attrs.iter().filter(|a| !a.path().is_ident("doc"));
    let (vis, defaultness) = (&f.vis, &f.modifiers.defaultness);
    let lints = match method {
        Some(_) => quote! {
            clippy::too_many_arguments, clippy::needless_lifetimes, clippy::extra_unused_lifetimes,
            clippy::borrowed_box, clippy::box_collection, clippy::vec_box, clippy::rc_buffer, clippy::rc_mutex,
            clippy::redundant_allocation, clippy::option_option, clippy::linkedlist, clippy::type_complexity
        },
        None => quote!(dead_code, unused_mut, unused_variables, clippy::all),
    };
    let helper = quote! {
        #[doc(hidden)]
        #[allow(#lints)]
        #(#attrs)*
        #vis #defaultness #sig #body
    };

    Ok(Method { method, helper: Some(helper), carrier: Some(carrier(ctx, &f.sig, exported, carrier_spec)) })
}

/// The method as the user declared it, with a body that splits `self` and
/// calls the helper, so that the user's body exists (and is compiled, and
/// reports its errors) once. `None` if the call cannot be written: the method
/// then keeps its own copy of the body.
fn delegate(
    ctx: &ImplCtx,
    f: &ImplItemFn,
    receiver: &Receiver,
    self_ref: &SelfRef,
    fields: &[(Ident, bool)],
    helper: &Ident,
) -> Option<TokenStream> {
    let shape = self_ref.shape.as_ref()?;
    if f.sig.variadic.is_some() {
        return None;
    }
    // Names of this function's own: they cannot collide with the parameters.
    let site = Span::mixed_site();
    let mut sig = f.sig.clone();
    let mut args = Vec::new();
    for (k, input) in sig.inputs.iter_mut().enumerate() {
        match input {
            FnArg::Receiver(r) => r.mutability = None,
            // `#[cfg]` on a parameter: an argument cannot be removed the same way.
            FnArg::Typed(p) if !p.attrs.is_empty() => return None,
            FnArg::Typed(p) => args.push(match &mut *p.pat {
                Pat::Ident(id) if id.by_ref.is_none() && id.subpat.is_none() => {
                    id.mutability = None;
                    id.ident.clone()
                }
                // A pattern is matched in the helper; here it gets a name.
                pat => {
                    let name = format_ident!("__arg{k}", span = site);
                    *pat = syn::parse_quote!(#name);
                    name
                }
            }),
        }
    }

    // From the receiver to a plain reference to `Self`. A smart pointer behind
    // the reference is left to deref coercion at the call below. Out of a
    // `Pin`, a `&mut` comes only for `Self: Unpin`, which is what assigning to
    // a field through the `Pin` would require as well.
    let any_mut = fields.iter().any(|(_, mutable)| *mutable);
    let self_token = &receiver.self_token;
    let at = receiver.span();
    let pin = quote_spanned!(at=> ::core::pin::Pin);
    let this = match (shape, any_mut, self_ref.mutable) {
        (Shape::Reference, ..) => quote!(#self_token),
        (Shape::Pinned, true, _) => quote_spanned!(at=> #pin::get_mut(#self_token)),
        (Shape::Pinned, false, true) => quote_spanned!(at=> #pin::get_ref(#pin::into_ref(#self_token))),
        (Shape::Pinned, false, false) => quote_spanned!(at=> #pin::get_ref(#self_token)),
    };
    // A method that changes no field splits a `&Self`.
    let split = if any_mut { quote_spanned!(at=> __as_partial_view) } else { quote_spanned!(at=> __as_shared_view) };
    let (this_var, view) = (Ident::new("__this", site.located_at(at)), Ident::new("__view", site));
    // The struct's macro takes a handle out of the view, so that a name that
    // is not a field gets the macro's own error and not the compiler's as well.
    let prefix = &ctx.ty_prefix;
    let field_macro = Ident::new(&names::field_macro(&ctx.ty_name), Span::call_site());
    let handles = fields.iter().map(|(field, mutable)| {
        let handle = quote!(#prefix #field_macro!(@get [#view] #field));
        match (any_mut, mutable) {
            (false, _) => handle,
            (true, true) => quote!(&mut *#handle),
            (true, false) => quote!(&*#handle),
        }
    });

    // Type and const parameters are passed on by name: one that appears only
    // in the body could not be inferred. Lifetimes are inferred.
    let generics: Vec<&Ident> = sig
        .generics
        .params
        .iter()
        .filter_map(|p| match p {
            GenericParam::Type(t) => Some(&t.ident),
            GenericParam::Const(c) => Some(&c.ident),
            GenericParam::Lifetime(_) => None,
        })
        .collect();
    let turbofish = (!generics.is_empty()).then(|| quote!(::<#(#generics),*>));
    let mut call = quote!(Self::#helper #turbofish (::core::marker::PhantomData, #(#args,)* #(#handles),*));
    if matches!(sig.safety, Safety::Unsafe(_)) {
        call = quote!(unsafe { #call });
    }
    // An `async` method returns the helper's future as it is. Awaiting it here
    // would wrap it in a second future with its own copy of the handles.
    match async_output(&sig) {
        Some(output) => return_future(&mut sig, &output),
        None if sig.asyncness.is_some() => call = quote!(#call.await),
        None => {}
    }

    // The method is a thin wrapper now; let other crates inline it.
    // `#[inline(never)]` is about the user's body, which is in the helper: on
    // the wrapper too it would turn every call into two.
    let attrs: Vec<_> = f.attrs.iter().filter(|a| !is_inline_never(a)).collect();
    let inline = (!attrs.iter().any(|a| a.path().is_ident("inline"))).then(|| quote!(#[inline]));
    let (vis, defaultness) = (&f.vis, &f.modifiers.defaultness);
    Some(quote! {
        #(#attrs)*
        #inline
        // The helper shares the method's attributes, `#[deprecated]` included.
        #[allow(deprecated)]
        #vis #defaultness #sig {
            let #this_var = #this;
            let #view = Self::#split(#this_var);
            #call
        }
    })
}

/// The type an `async fn` resolves to, if `impl Future<Output = ..>` can name
/// it: `!` is unstable there.
fn async_output(sig: &syn::Signature) -> Option<Type> {
    sig.asyncness.as_ref()?;
    match &sig.output {
        ReturnType::Default => Some(syn::parse_quote!(())),
        ReturnType::Type(_, ty) if matches!(**ty, Type::Never(_)) => None,
        ReturnType::Type(_, ty) => Some((**ty).clone()),
    }
}

/// The same, if a `let` in the body can name it too: `impl Trait` cannot be
/// written there.
fn future_output(sig: &syn::Signature) -> Option<Type> {
    struct HasImpl(bool);
    impl VisitMut for HasImpl {
        fn visit_type_impl_trait_mut(&mut self, _: &mut syn::TypeImplTrait) {
            self.0 = true;
        }
        // A type macro may expand to anything.
        fn visit_type_macro_mut(&mut self, _: &mut syn::TypeMacro) {
            self.0 = true;
        }
    }
    let mut output = async_output(sig)?;
    let mut has_impl = HasImpl(false);
    has_impl.visit_type_mut(&mut output);
    (!has_impl.0).then_some(output)
}

/// `async fn f() -> T` to `fn f() -> impl Future<Output = T>`. Like an
/// `async fn`, the result captures every lifetime in scope, elided ones
/// included: that is the rule of edition 2024, and the edition is that of the
/// `impl` token, so of this crate and not of the user's.
fn return_future(sig: &mut syn::Signature, output: &Type) {
    sig.asyncness = None;
    sig.output = syn::parse_quote!(-> impl ::core::future::Future<Output = #output>);
}

/// Turns the signature of an `async` helper into that of a plain `fn` and
/// returns its new body. An `async fn` stores every parameter twice, as an
/// argument and as a local, which for the handles is a pointer per field for
/// nothing. An `async` block uses the handles right where it captured them.
fn explicit_future(sig: &mut syn::Signature, output: &Type, prelude: TokenStream, body: &Group) -> TokenStream {
    return_future(sig, output);
    // The user's own parameters are moved into the block the way an `async fn`
    // does it, so that they are dropped at the same time and in the same order.
    let site = Span::mixed_site();
    let mut params = TokenStream::new();
    for (k, input) in sig.inputs.iter_mut().enumerate() {
        let FnArg::Typed(p) = input else { continue };
        match &mut *p.pat {
            Pat::Ident(id) if id.ident == names::WITNESS || id.ident.to_string().starts_with("__f_") => {}
            Pat::Ident(id) if id.by_ref.is_none() && id.subpat.is_none() => {
                let pat = id.clone();
                id.mutability = None;
                let name = &id.ident;
                params.extend(quote!(let #pat = #name;));
            }
            pat => {
                let name = format_ident!("__arg{k}", span = site);
                params.extend(quote!(let #name = #name; let #pat = #name;));
                *pat = syn::parse_quote!(#name);
            }
        }
    }
    // Unlike an `async fn`, a block does not know its type in advance, and
    // coercions in the body (`Box<T>` to `Box<dyn Trait>`) would fail. The
    // first `return` tells it, before the compiler gets to the user's code.
    // An error about the type points to that `return`: it has the span of the
    // declared type.
    let at = output.span();
    let ret = Ident::new("__ret", at);
    let hint = quote_spanned!(at=> return #ret;);
    let block = quote! {
        if let ::core::option::Option::Some(#ret) = ::core::option::Option::<#output>::None {
            #hint
        }
        #params
        let #ret: #output = #body;
        #[allow(unreachable_code)]
        return #ret;
    };
    // The block has the span of the user's body: for a block that comes from a
    // macro the compiler does not name what it captured, `__self.a.a` included.
    let at = body.span();
    let mut block = Group::new(proc_macro2::Delimiter::Brace, block);
    block.set_span(at);
    let block = quote_spanned!(at=> async move #block);
    quote!(#prelude #block)
}

/// The carrier: a hidden macro that knows which fields a method borrows. It is
/// the only channel from the method's declaration to a call site, where
/// `partial!` sees just the method's name. It is re-exported next to the impl
/// under a predictable name, so that it can be reached by path from any module
/// (and from other crates if the method is `pub`).
fn carrier(ctx: &ImplCtx, sig: &syn::Signature, exported: bool, spec: TokenStream) -> TokenStream {
    let method = &sig.ident;
    // For "takes N arguments but M were supplied": the helper's own count is
    // not the method's.
    let arity = sig.inputs.iter().filter(|a| matches!(a, FnArg::Typed(_))).count();
    let arity = proc_macro2::Literal::usize_unsuffixed(arity);
    let alias = Ident::new(&names::carrier(&ctx.ty_name, method), Span::call_site());
    let raw = format_ident!("{}_{:016x}", alias, names::fnv(&format!("{}{}", ctx.unique, alias)));
    let (export, use_vis) =
        if exported { (quote!(#[macro_export]), quote!(pub)) } else { (quote!(), quote!(pub(crate))) };
    quote! {
        #[doc(hidden)]
        #export
        macro_rules! #raw {
            ([$($runtime:tt)*] $($call:tt)*) => {
                $($runtime)*::__call! { [#method #arity] [#spec] $($call)* }
            };
        }
        #[doc(hidden)]
        #[allow(unused_imports)]
        #use_vis use #raw as #alias;
    }
}

/// The reference through which a method receives `self`.
struct SelfRef {
    /// A named lifetime of the reference, if it has one.
    lifetime: Option<Lifetime>,
    mutable: bool,
    /// Where the reference is in the receiver type, if that is a place from
    /// which a reference to `Self` can be taken out.
    shape: Option<Shape>,
}

enum Shape {
    /// `&self`, `self: &Self`, `self: &mut Box<Self>`: the reference is outermost.
    Reference,
    /// `self: Pin<&mut Self>`, `self: Pin<&Box<Self>>`.
    Pinned,
}

/// Field borrows make sense for a receiver that borrows `self`: `&self`,
/// `&mut self` and the typed forms with one reference in them, such as
/// `self: &Self`, `self: &mut Box<Self>` or `self: Pin<&mut Self>`. The
/// compiler elides return lifetimes to that reference in all of these.
fn self_reference(receiver: &Receiver, method: &Ident) -> Result<SelfRef> {
    let (lifetime, mutable, shape) = match &receiver.kind {
        ReceiverKind::Reference(_, lifetime, mutability) => {
            (lifetime.clone(), mutability.is_some(), Some(Shape::Reference))
        }
        ReceiverKind::Typed(_, ty) => {
            let mut refs = Vec::new();
            references(ty, &mut refs);
            match refs.as_slice() {
                [(lifetime, mutable)] => (lifetime.clone(), *mutable, shape(ty)),
                [] => return Err(by_value(receiver, method)),
                _ => {
                    return Err(Error::new_spanned(
                        ty,
                        "#[borrows] cannot tell which reference in this receiver type borrows `self`; \
                         use a receiver with one reference or declare the method #[borrows(*)]",
                    ))
                }
            }
        }
        _ => return Err(by_value(receiver, method)),
    };
    Ok(SelfRef { lifetime: lifetime.filter(|l| l.ident != "_"), mutable, shape })
}

fn shape(ty: &Type) -> Option<Shape> {
    match ty {
        Type::Paren(p) => shape(&p.elem),
        Type::Group(g) => shape(&g.elem),
        Type::Reference(_) => Some(Shape::Reference),
        Type::Path(p) => {
            let last = p.path.segments.last()?;
            let PathArguments::AngleBracketed(args) = &last.arguments else { return None };
            match args.args.first() {
                Some(GenericArgument::Type(inner)) if last.ident == "Pin" && args.args.len() == 1 => {
                    matches!(shape(inner), Some(Shape::Reference)).then_some(Shape::Pinned)
                }
                _ => None,
            }
        }
        _ => None,
    }
}

fn by_value(receiver: &Receiver, method: &Ident) -> Error {
    Error::new_spanned(
        receiver,
        format!(
            "method `{method}` takes `self` by value, so it consumes the whole object and cannot borrow \
             single fields: declare it #[borrows(*)]"
        ),
    )
}

/// Collects the references in a receiver type, looking through `Box<..>`,
/// `Pin<..>` and other generic wrappers.
fn references(ty: &Type, out: &mut Vec<(Option<Lifetime>, bool)>) {
    match ty {
        Type::Reference(r) => {
            out.push((r.lifetime.clone(), r.mutability.is_some()));
            references(&r.elem, out);
        }
        Type::Paren(p) => references(&p.elem, out),
        Type::Group(g) => references(&g.elem, out),
        Type::Path(p) => {
            for segment in &p.path.segments {
                if let PathArguments::AngleBracketed(args) = &segment.arguments {
                    for arg in &args.args {
                        if let GenericArgument::Type(t) = arg {
                            references(t, out);
                        }
                    }
                }
            }
        }
        _ => {}
    }
}

/// In a return type, gives elided reference lifetimes and `'_` the lifetime of
/// `self` (which is what elision meant before `self` was split into fields).
struct ElideToSelf<'a>(&'a Lifetime);

impl VisitMut for ElideToSelf<'_> {
    fn visit_type_reference_mut(&mut self, r: &mut syn::TypeReference) {
        if r.lifetime.is_none() {
            r.lifetime = Some(lifetime_at(self.0, r.and_token.span()));
        }
        visit_mut::visit_type_reference_mut(self, r);
    }

    fn visit_lifetime_mut(&mut self, lt: &mut Lifetime) {
        if lt.ident == "_" {
            *lt = lifetime_at(self.0, lt.span());
        }
    }

    // `fn(&A) -> &B` and `Fn(&A) -> &B` have their own elision scope.
    fn visit_type_fn_ptr_mut(&mut self, _: &mut syn::TypeFnPtr) {}
    fn visit_parenthesized_generic_arguments_mut(&mut self, _: &mut syn::ParenthesizedGenericArguments) {}
}

fn lifetime_at(lt: &Lifetime, span: Span) -> Lifetime {
    let mut lt = lt.clone();
    lt.apostrophe = lt.apostrophe.located_at(span);
    lt.ident.set_span(lt.ident.span().located_at(span));
    lt
}

/// `partial!(x: Self => ..)` cannot work on its own: the carrier names are
/// built from the type's name, and `partial!` sees only the token `Self`.
/// The attribute on the impl block does know the type, and it is expanded
/// first, so it replaces `Self` in the bindings of nested `partial!` calls.
fn name_self_in_partial(ts: TokenStream, ty: &TokenStream) -> TokenStream {
    let toks: Vec<TokenTree> = ts.into_iter().collect();
    let is_punct = |t: Option<&TokenTree>, c: char| matches!(t, Some(TokenTree::Punct(p)) if p.as_char() == c);
    let mut out = TokenStream::new();
    for (i, t) in toks.iter().enumerate() {
        let TokenTree::Group(g) = t else {
            out.extend([t.clone()]);
            continue;
        };
        let is_partial = i >= 2
            && is_punct(toks.get(i - 1), '!')
            && matches!(&toks[i - 2], TokenTree::Ident(id) if id == "partial");
        let mut inner: Vec<TokenTree> = name_self_in_partial(g.stream(), ty).into_iter().collect();
        if is_partial {
            let arrow = (0..inner.len())
                .find(|&k| is_punct(inner.get(k), '=') && is_punct(inner.get(k + 1), '>'))
                .unwrap_or(0);
            let mut named = Vec::new();
            for k in 0..inner.len() {
                // `: Self` followed by `,` or `=>`
                let after_colon =
                    k > 0 && is_punct(inner.get(k - 1), ':') && !(k > 1 && is_punct(inner.get(k - 2), ':'));
                let is_self = matches!(&inner[k], TokenTree::Ident(id) if id == "Self");
                if k < arrow && after_colon && is_self && (k + 1 == arrow || is_punct(inner.get(k + 1), ',')) {
                    named.extend(names::relocate(ty.clone(), inner[k].span()));
                } else {
                    named.push(inner[k].clone());
                }
            }
            inner = named;
        }
        let mut ng = Group::new(g.delimiter(), inner.into_iter().collect());
        ng.set_span(g.span());
        out.extend([TokenTree::Group(ng)]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The `inline` attributes of the method `m` and of its helper.
    fn inline_attrs(attr: TokenStream) -> [Vec<String>; 2] {
        let item = syn::parse_quote! {
            impl S {
                #attr
                #[borrows(mut a)]
                fn m(&mut self) { self.a += 1; }
            }
        };
        let file: syn::File = syn::parse2(expand(item, "test")).unwrap();
        let Some(syn::Item::Impl(block)) = file.items.first() else { panic!("no impl block") };
        ["m", "__partial_m"].map(|name| {
            let method = block.items.iter().find_map(|it| match it {
                ImplItem::Fn(f) if f.sig.ident == name => Some(f),
                _ => None,
            });
            let attrs = &method.unwrap().attrs;
            attrs.iter().filter(|a| a.path().is_ident("inline")).map(|a| a.to_token_stream().to_string()).collect()
        })
    }

    #[test]
    fn inline_never_stays_on_the_helper_only() {
        let text = |ts: TokenStream| vec![ts.to_string()];
        assert_eq!(inline_attrs(quote!(#[inline(never)])), [text(quote!(#[inline])), text(quote!(#[inline(never)]))]);
        assert_eq!(inline_attrs(quote!(#[inline(always)])), [text(quote!(#[inline(always)])), text(quote!(#[inline(always)]))]);
        assert_eq!(inline_attrs(quote!()), [text(quote!(#[inline])), vec![]]);
    }
}
