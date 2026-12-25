//! `partial!(v: Type => { ... })`

use crate::rewrite::{Rewriter, Var};
use proc_macro2::{Delimiter, Ident, Span, TokenStream, TokenTree};
use quote::{quote, quote_spanned};
use syn::ext::IdentExt;
use syn::parse::{ParseStream, Parser};
use syn::{Error, Expr, Path, Result, Token};

const USAGE: &str = "expected `partial!(var: Type => { .. })` or `partial!(name = expr: Type => { .. })`";

/// `name [= expr] : path`
struct Binding {
    name: Ident,
    expr: Option<Expr>,
    ty: Path,
}

fn binding(input: ParseStream) -> Result<Binding> {
    let usage = |e: Error| Error::new(e.span(), USAGE);
    let name = input.call(Ident::parse_any).map_err(usage)?;
    let expr = if input.peek(Token![=]) && !input.peek(Token![=>]) {
        input.parse::<Token![=]>()?;
        Some(input.parse()?)
    } else {
        None
    };
    input.parse::<Token![:]>().map_err(usage)?;
    let no_generics = "expected a type path without generic arguments, e.g. `my_mod::MyVec`";
    let ty = input.call(Path::parse_mod_style).map_err(|e| Error::new(e.span(), no_generics))?;
    if input.peek(Token![<]) || input.peek(Token![::]) {
        return Err(input.error(no_generics));
    }
    if ty.segments.last().is_some_and(|s| s.ident == "Self") {
        return Err(Error::new_spanned(
            &ty,
            "`Self` is understood only inside a #[partial_borrows] impl block (and only when the macro \
             is invoked as `partial!`); write the type name here",
        ));
    }
    Ok(Binding { name, expr, ty })
}

fn parse(input: ParseStream) -> Result<(Vec<Binding>, TokenStream)> {
    let mut bindings = Vec::new();
    loop {
        bindings.push(binding(input)?);
        if input.parse::<Option<Token![,]>>()?.is_none() || input.peek(Token![=>]) {
            break;
        }
    }
    let arrow = input.parse::<Token![=>]>().map_err(|e| Error::new(e.span(), USAGE))?;
    let body: TokenStream = input.parse()?;
    if body.is_empty() {
        return Err(Error::new_spanned(arrow, USAGE));
    }
    Ok((bindings, body))
}

pub fn expand(input: TokenStream) -> Result<TokenStream> {
    if input.is_empty() {
        return Err(Error::new(Span::call_site(), USAGE));
    }
    let (bindings, body) = parse.parse2(input)?;
    // After `=>`: a block (its statements are used) or a bare expression.
    let mut trees = body.clone().into_iter();
    let body = match (trees.next(), trees.next()) {
        (Some(TokenTree::Group(g)), None) if g.delimiter() == Delimiter::Brace => g.stream(),
        _ => body,
    };

    let mut lets = TokenStream::new();
    let mut vars: Vec<Var> = Vec::new();
    for Binding { name, expr, ty } in bindings {
        if vars.iter().any(|v| name == v.name) {
            return Err(Error::new(name.span(), "this name is bound twice"));
        }
        // The view takes the name of the variable it splits (`__self` for
        // `self`, which cannot be rebound), with the same hygiene. The compiler
        // then describes a conflict as "cannot borrow `*v.buf` as mutable ..",
        // which names the field; for a hygienic variable it says only "value".
        // It also means that a rebinding of the name inside the block
        // (`let v = ..`, `|v| ..`) takes the rewritten calls with it and they
        // fail to compile, instead of silently going to the outer object.
        let view = if name == "self" { Ident::new("__self", name.span()) } else { name.clone() };
        let object = match expr {
            Some(expr) => quote!((#expr)),
            None => quote!(#name),
        };
        lets.extend(quote_spanned!(name.span()=> let #view = #object.__as_partial_view();));

        let mut segments: Vec<&Ident> = ty.segments.iter().map(|s| &s.ident).collect();
        let ty_name = segments.pop().expect("a path has a segment").clone();
        let leading = &ty.leading_colon;
        vars.push(Var {
            name: name.to_string(),
            ty: quote!(#ty),
            module: quote!(#leading #(#segments ::)*),
            ty_name,
            view,
            declared: None,
        });
    }

    // `{ let v = v.__as_partial_view(); <user statements> }`. The view holds
    // `&'a mut Handle` references, and reborrowing through them is not tied to
    // the view variable itself, so the block's value may borrow for all of 'a.
    let body = Rewriter { vars }.rewrite(body);
    Ok(quote!({ #lets #body }))
}
