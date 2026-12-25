//! The hidden last stage of a method call on a view.
//!
//! `partial!` and the helpers do not know which fields a method borrows; the
//! method's carrier does. The carrier adds that list to the call and passes
//! everything here, where the list meets the fields the caller can lend. So
//! this is the one place that can check the two against each other and say
//! what is missing in the caller's own terms, and the one place where the
//! borrow expressions are built, with the spans of the user's call on them.

use crate::names;
use proc_macro2::{Delimiter, Group, Ident, Span, TokenStream, TokenTree};
use quote::{quote, quote_spanned, ToTokens};
use syn::ext::IdentExt;
use syn::parse::{Parse, ParseStream, Parser};
use syn::punctuated::Punctuated;
use syn::{bracketed, parenthesized, Error, Result, Token};

/// `[method arity] [needs] [type] [view] [caller: its fields] [receiver method] [turbofish] (args)`
struct Call {
    /// The method's name as declared (the carrier's token).
    declared: Ident,
    /// Number of parameters after `self`.
    arity: usize,
    /// `None` for `#[borrows(*)]`.
    needs: Option<Vec<(Ident, bool)>>,
    ty: TokenStream,
    /// The variable that holds the handles: `*view.field` is a handle.
    view: Ident,
    /// For a call inside a helper: the calling method and what its
    /// `#[borrows]` lists. `None` in `partial!`, where the view has every
    /// field mutably.
    caller: Option<(Ident, Vec<(Ident, bool)>)>,
    /// The receiver and the method name as written at the call site.
    receiver: Ident,
    method: Ident,
    turbofish: TokenStream,
    args: TokenStream,
    args_span: Span,
}

fn field(input: ParseStream) -> Result<(Ident, bool)> {
    let mutable = input.parse::<Option<Token![mut]>>()?.is_some();
    Ok((input.parse()?, mutable))
}

impl Parse for Call {
    fn parse(input: ParseStream) -> Result<Self> {
        let content;
        bracketed!(content in input);
        let declared = content.call(Ident::parse_any)?;
        let arity = content.parse::<syn::LitInt>()?.base10_parse()?;

        let content;
        bracketed!(content in input);
        let needs = if content.parse::<Option<Token![*]>>()?.is_some() {
            None
        } else {
            Some(content.parse_terminated(field, Token![,])?.into_iter().collect())
        };

        let content;
        bracketed!(content in input);
        let ty = content.parse()?;

        let content;
        bracketed!(content in input);
        let view = content.call(Ident::parse_any)?;

        let content;
        bracketed!(content in input);
        let caller = if content.is_empty() {
            None
        } else {
            let method = content.call(Ident::parse_any)?;
            content.parse::<Token![:]>()?;
            Some((method, content.parse_terminated(field, Token![,])?.into_iter().collect()))
        };

        let content;
        bracketed!(content in input);
        let (receiver, method) = (content.call(Ident::parse_any)?, content.call(Ident::parse_any)?);

        let content;
        bracketed!(content in input);
        let turbofish = content.parse()?;

        let content;
        let paren = parenthesized!(content in input);
        Ok(Call {
            declared,
            arity,
            needs,
            ty,
            view,
            caller,
            receiver,
            method,
            turbofish,
            args: content.parse()?,
            args_span: paren.span.join(),
        })
    }
}

fn show(name: &Ident, mutable: bool) -> String {
    format!("{}{}", if mutable { "mut " } else { "" }, names::plain(name))
}

pub fn expand(input: TokenStream) -> Result<TokenStream> {
    let call: Call = syn::parse2(input)?;
    let (receiver, method) = (&call.receiver, &call.method);
    // An error about the call as a whole points to `receiver.method`.
    let site = quote!(#receiver #method);

    let Some(needs) = &call.needs else {
        return Err(Error::new_spanned(
            site,
            format!(
                "method `{}` is declared #[borrows(*)]: it needs the whole `self` and cannot be called \
                 through a partial view",
                call.declared
            ),
        ));
    };

    // The helper has extra parameters, so the compiler's own count in "this
    // function takes N arguments" would be off. (Arguments that do not parse
    // as expressions are left for the compiler to report.)
    let parse_args = Punctuated::<syn::Expr, Token![,]>::parse_terminated;
    if let Ok(args) = parse_args.parse2(call.args.clone()) {
        if args.len() != call.arity {
            let plural = |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
            return Err(Error::new(
                call.args_span,
                format!(
                    "method `{}` takes {} but {} supplied",
                    call.declared,
                    plural(call.arity, "argument", "arguments"),
                    plural(args.len(), "was", "were")
                ),
            ));
        }
    }

    // What the caller can lend has to cover what the method borrows.
    if let Some((caller, fields)) = &call.caller {
        let missing: Vec<String> = needs
            .iter()
            .filter(|(name, mutable)| !fields.iter().any(|(have, have_mut)| have == name && (*have_mut || !mutable)))
            .map(|(name, mutable)| format!("`{}`", show(name, *mutable)))
            .collect();
        if !missing.is_empty() {
            let have: Vec<String> = fields.iter().map(|(name, mutable)| show(name, *mutable)).collect();
            return Err(Error::new_spanned(
                site,
                format!(
                    "method `{}` borrows {}, which `{caller}` does not have: it declares #[borrows({})]",
                    call.declared,
                    missing.join(", "),
                    have.join(", ")
                ),
            ));
        }
    }

    // `Type::__partial_method::<..>(witness, args.., &mut *handle, ..)`. The
    // borrow of a field spans `receiver.method` in the user's code, and so
    // does everything else that is not the user's own token.
    let (start, end) = (receiver.span(), method.span());
    let ty = names::relocate(call.ty.clone(), start);
    let helper = Ident::new(&names::helper(&call.declared), end);
    let turbofish = &call.turbofish;
    let mut args = call.args.clone();
    if !args.is_empty() && !ends_with_comma(&args) {
        args.extend(quote_spanned!(end=> ,));
    }
    let view = names::relocate(call.view.to_token_stream(), start);
    let borrows = needs.iter().map(|(name, mutable)| {
        let mutability = mutable.then(|| quote_spanned!(start=> mut));
        let name = Ident::new(&name.to_string(), end);
        quote_spanned!(start=> & #mutability * #view . #name ,)
    });
    let witness = Ident::new(names::WITNESS, start);
    let witness = quote_spanned!(start=> #view . #witness ,);
    let mut call_args = Group::new(Delimiter::Parenthesis, quote!(#witness #args #(#borrows)*));
    call_args.set_span(call.args_span);
    Ok(quote_spanned!(end=> #ty :: #helper #turbofish #call_args))
}

fn ends_with_comma(ts: &TokenStream) -> bool {
    matches!(ts.clone().into_iter().last(), Some(TokenTree::Punct(p)) if p.as_char() == ',')
}

/// `__no_field! { name "message with {}" }`: the last arm of a struct's field
/// macro, for a name in `#[borrows(..)]` that is not a field of the struct.
pub fn no_field(input: TokenStream) -> Result<TokenStream> {
    let parser = |input: ParseStream| Ok((input.call(Ident::parse_any)?, input.parse::<syn::LitStr>()?));
    let (name, message) = parser.parse2(input)?;
    Err(Error::new(name.span(), message.value().replace("{}", &names::plain(&name))))
}
