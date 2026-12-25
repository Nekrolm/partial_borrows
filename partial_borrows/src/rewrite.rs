//! Rewriting `var.method(..)` and `var.field` in a token stream.
//!
//! This works on tokens and not on a parsed tree on purpose: the same rules
//! then apply inside macro calls (`assert_eq!(v.len(), 2)`), whose arguments a
//! syntax tree keeps as opaque tokens anyway.

use crate::names;
use proc_macro2::{Delimiter, Group, Ident, Span, TokenStream, TokenTree};
use quote::{quote, quote_spanned};
use syn::parse::Parser;
use syn::{AngleBracketedGenericArguments, Error};

/// A variable whose uses are rewritten: `self` in a method body, a bound name
/// in `partial!`.
pub struct Var {
    pub name: String,
    /// Path of the type, as it can be written at this site.
    pub ty: TokenStream,
    /// Path of the module that holds the generated macros, with a trailing
    /// `::` (may be empty).
    pub module: TokenStream,
    pub ty_name: Ident,
    /// The variable that stands for this one: a struct with a member per
    /// field, each a reference to the field's handle. In `partial!` it is the
    /// view, with every field; in a helper it has only the listed fields.
    pub view: Ident,
    /// In a helper: the method and the fields listed in its `#[borrows]`.
    pub declared: Option<Declared>,
}

pub struct Declared {
    pub method: Ident,
    /// Field name and whether it is borrowed mutably.
    pub fields: Vec<(Ident, bool)>,
}

pub struct Rewriter {
    pub vars: Vec<Var>,
}

fn is_punct(t: Option<&TokenTree>, c: char) -> bool {
    matches!(t, Some(TokenTree::Punct(p)) if p.as_char() == c)
}

impl Rewriter {
    pub fn rewrite(&self, ts: TokenStream) -> TokenStream {
        self.rewrite_changed(ts).0
    }

    /// Also tells whether anything was rewritten. An untouched group is
    /// emitted as it was, with its exact delimiter spans.
    fn rewrite_changed(&self, ts: TokenStream) -> (TokenStream, bool) {
        let toks: Vec<TokenTree> = ts.into_iter().collect();
        let mut out = TokenStream::new();
        let mut changed = false;
        let mut i = 0;
        while i < toks.len() {
            match &toks[i] {
                TokenTree::Group(g) => {
                    let (inner, inner_changed) = self.rewrite_changed(g.stream());
                    if inner_changed {
                        let mut ng = Group::new(g.delimiter(), inner);
                        ng.set_span(g.span());
                        out.extend([TokenTree::Group(ng)]);
                        changed = true;
                    } else {
                        out.extend([toks[i].clone()]);
                    }
                    i += 1;
                }
                TokenTree::Ident(id) => match self.var_at(&toks, i, id) {
                    Some(var) => {
                        i = self.rewrite_use(var, &toks, i, id, &mut out);
                        changed = true;
                    }
                    None => {
                        out.extend([toks[i].clone()]);
                        i += 1;
                    }
                },
                t => {
                    out.extend([t.clone()]);
                    i += 1;
                }
            }
        }
        (out, changed)
    }

    fn var_at(&self, toks: &[TokenTree], i: usize, id: &Ident) -> Option<&Var> {
        let prev = |n: usize| i.checked_sub(n).and_then(|k| toks.get(k));
        // `x.v` is a member of `x`, not our variable (but `..v` is a range bound).
        let member = is_punct(prev(1), '.') && !is_punct(prev(2), '.');
        // `'v` is a lifetime or a label.
        let lifetime = is_punct(prev(1), '\'');
        if member || lifetime {
            return None;
        }
        self.vars.iter().find(|v| id == &v.name)
    }

    /// Handles the variable at `toks[i]`; returns the index of the next token.
    fn rewrite_use(&self, var: &Var, toks: &[TokenTree], i: usize, id: &Ident, out: &mut TokenStream) -> usize {
        let member = match (toks.get(i + 1), toks.get(i + 2)) {
            (dot, Some(TokenTree::Ident(m))) if is_punct(dot, '.') && m != "await" => m,
            _ => {
                match &var.declared {
                    // The user's own variable, as written.
                    None => out.extend([toks[i].clone()]),
                    Some(_) => out.extend(
                        Error::new(
                            id.span(),
                            "a #[borrows] method cannot use `self` as a whole: only `self.<listed field>` and \
                             calls of other #[borrows] methods are allowed (a method that needs the whole \
                             `self` is declared #[borrows(*)])",
                        )
                        .to_compile_error(),
                    ),
                }
                return i + 1;
            }
        };
        let dot = toks[i + 1].span();

        // Optional turbofish, then the argument list => method call.
        let mut j = i + 3;
        let mut turbofish = TokenStream::new();
        if is_punct(toks.get(j), ':')
            && is_punct(toks.get(j + 1), ':')
            && is_punct(toks.get(j + 2), '<')
            && let Some((ts, len)) = parse_turbofish(&toks[j..])
        {
            turbofish = ts;
            j += len;
        }
        match toks.get(j) {
            Some(TokenTree::Group(args)) if args.delimiter() == Delimiter::Parenthesis => {
                out.extend(self.carrier_call(var, id, member, turbofish, args));
                return j + 1;
            }
            _ => {}
        }

        // Field access. `view.f` is a reference to the handle; the handle's
        // own member `f` is the field.
        let listed = var.declared.as_ref().is_none_or(|d| d.fields.iter().any(|(f, _)| f == member));
        if listed {
            let view = at(&var.view, id.span());
            let inner = Ident::new(&member.to_string(), member.span());
            out.extend(quote_spanned!(dot=> #view . #member . #inner));
        } else {
            out.extend(
                Error::new(member.span(), format!("field `{member}` is not listed in #[borrows(..)] of this method"))
                    .to_compile_error(),
            );
        }
        i + 3
    }

    /// `var.method::<T>(args)` becomes a call of the method's carrier, which
    /// adds the list of fields the method borrows and hands everything to the
    /// hidden `__call!`. The whole call keeps the spans of the user's tokens.
    fn carrier_call(&self, var: &Var, id: &Ident, method: &Ident, turbofish: TokenStream, args: &Group) -> TokenStream {
        let module = names::relocate(var.module.clone(), method.span());
        let carrier = Ident::new(&names::carrier(&var.ty_name, method), method.span());
        let runtime = Ident::new(&names::runtime(&var.ty_name), method.span());
        let ty = &var.ty;
        let view = &var.view;
        let declared = var.declared.as_ref().map(|d| {
            let method = &d.method;
            let list = d.fields.iter().map(|(name, mutable)| {
                let mutability = mutable.then(|| quote!(mut));
                quote!(#mutability #name)
            });
            quote!(#method: #(#list),*)
        });
        let args_inner = self.rewrite(args.stream());
        let mut call_args = Group::new(Delimiter::Parenthesis, args_inner);
        call_args.set_span(args.span());
        let mut input = Group::new(
            Delimiter::Parenthesis,
            quote!([#module #runtime] [#ty] [#view] [#declared] [#id #method] [#turbofish] #call_args),
        );
        input.set_span(args.span());
        quote_spanned!(method.span()=> #module #carrier ! #input)
    }
}

fn at(id: &Ident, span: Span) -> Ident {
    let mut id = id.clone();
    id.set_span(id.span().located_at(span));
    id
}

/// `toks` starts with `::<`. Returns the turbofish and its length in tokens.
fn parse_turbofish(toks: &[TokenTree]) -> Option<(TokenStream, usize)> {
    let parser = |input: syn::parse::ParseStream| {
        let turbofish = AngleBracketedGenericArguments::parse_turbofish(input)?;
        let rest: TokenStream = input.parse()?;
        Ok((turbofish, rest.into_iter().count()))
    };
    let (turbofish, rest) = parser.parse2(toks.iter().cloned().collect()).ok()?;
    Some((quote!(#turbofish), toks.len() - rest))
}
