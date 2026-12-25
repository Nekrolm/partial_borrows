//! Prototype: partial borrows of struct fields across method calls.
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
//!   type per field: `#[repr(transparent)] struct __S__f_a(.., A)` whose content
//!   is private to the module. `&mut S` is split into a *view* struct
//!   `__S__View { pub a: &mut __S__f_a, pub b: &mut __S__f_b }`. `*view.a` and
//!   `*view.b` are distinct places for the borrow checker, yet nobody outside
//!   the module can look inside a handle. (`&mut A` -> `&mut __S__f_a` is the
//!   only `unsafe` in the generated code: a cast to a transparent wrapper.)
//! * `#[partial_borrows] impl S` generates, for every `#[borrows(..)]` method
//!   `m`, a helper `S::__partial_m(args.., handles..)` taking only the listed
//!   handles, and a hidden `macro_rules!` "carrier" `__S__m_m!` that knows which
//!   fields to pass. The original method is left untouched. Every method with
//!   a `self` receiver in such a block must have `#[borrows(..)]`; a method
//!   that needs the whole `self` says `#[borrows(*)]` and stays as written.
//!   Inside such a block `partial!(x: Self => ..)` may name the type as `Self`.
//! * `partial!(v: S => { .. })` creates a hidden view of `v` and rewrites every
//!   `v.m(args)` into a carrier call and every `v.field` into a handle access.
//!   The view holds references with the lifetime of the borrow of `v`, so
//!   references obtained inside the block may leave it.
//!
//! The carrier is the only way to tell a call site which fields a method needs:
//! proc macros cannot see each other's input and have no type information.
//! There is one carrier per *method*, so any number of impl blocks works.
//!
//! No dependencies (no `syn`/`quote`): parsing is done on raw token trees and
//! is deliberately simple. See README for the known limitations.

extern crate proc_macro;

use proc_macro::{Delimiter, Group, Ident, Literal, Punct, Spacing, Span, TokenStream, TokenTree as TT};

type Res<T> = Result<T, (Span, String)>;

fn fail<T>(span: Span, msg: impl Into<String>) -> Res<T> {
    Err((span, msg.into()))
}

// ---------------------------------------------------------------------------
// Entry points
// ---------------------------------------------------------------------------

/// Put on a named-field `struct` and on its inherent `impl` blocks.
#[proc_macro_attribute]
pub fn partial_borrows(_attr: TokenStream, item: TokenStream) -> TokenStream {
    let toks: Vec<TT> = item.into_iter().collect();
    let kind = toks.iter().find_map(|t| match t {
        TT::Ident(i) => {
            let s = i.to_string();
            matches!(s.as_str(), "struct" | "impl" | "enum" | "union" | "fn" | "trait" | "mod").then_some(s)
        }
        _ => None,
    });
    let res = match kind.as_deref() {
        Some("struct") => expand_struct(&toks),
        Some("impl") => expand_impl(&toks),
        _ => fail(Span::call_site(), "#[partial_borrows] goes on a struct or on an inherent impl block"),
    };
    match res {
        Ok(ts) => ts,
        Err((span, msg)) => {
            // Keep the original item so that one error does not cascade.
            let mut out: TokenStream = strip_borrows_attrs(toks).into_iter().collect();
            out.extend(compile_error(span, &msg));
            out.extend(punct(';'));
            out
        }
    }
}

/// `partial!(v: Type => { ... })`, also with `self`, or
/// `partial!(name = expr: Type => { ... })` for an arbitrary place expression.
/// Several bindings may be given, separated by commas. The part after `=>`
/// is a block or a single expression; its value is the value of the macro.
#[proc_macro]
pub fn partial(input: TokenStream) -> TokenStream {
    match expand_block(input) {
        Ok(ts) => ts,
        Err((span, msg)) => compile_error(span, &msg),
    }
}

// ---------------------------------------------------------------------------
// Token helpers
// ---------------------------------------------------------------------------

fn is_punct(t: &TT, c: char) -> bool {
    matches!(t, TT::Punct(p) if p.as_char() == c)
}

fn punct_at(toks: &[TT], i: usize, c: char) -> bool {
    toks.get(i).is_some_and(|t| is_punct(t, c))
}

fn is_ident(t: &TT, s: &str) -> bool {
    matches!(t, TT::Ident(i) if i.to_string() == s)
}

fn group_at(toks: &[TT], i: usize, d: Delimiter) -> Option<&Group> {
    match toks.get(i) {
        Some(TT::Group(g)) if g.delimiter() == d => Some(g),
        _ => None,
    }
}

fn punct(c: char) -> TokenStream {
    TT::Punct(Punct::new(c, Spacing::Alone)).into()
}

fn ident(s: &str) -> TokenStream {
    TT::Ident(Ident::new(s, Span::call_site())).into()
}

fn stream(toks: &[TT]) -> TokenStream {
    toks.iter().cloned().collect()
}

/// Makes a comma-separated list end with a comma (unless it is empty).
fn with_trailing_comma(ts: TokenStream) -> TokenStream {
    let mut toks: Vec<TT> = ts.into_iter().collect();
    if toks.last().is_some_and(|t| !is_punct(t, ',')) {
        toks.push(TT::Punct(Punct::new(',', Spacing::Alone)));
    }
    toks.into_iter().collect()
}

fn span_of(toks: &[TT]) -> Span {
    toks.first().map_or_else(Span::call_site, |t| t.span())
}

fn compile_error(span: Span, msg: &str) -> TokenStream {
    let mut lit = Literal::string(msg);
    lit.set_span(span);
    let mut args = Group::new(Delimiter::Parenthesis, TT::Literal(lit).into());
    args.set_span(span);
    let mut bang = Punct::new('!', Spacing::Alone);
    bang.set_span(span);
    [TT::Ident(Ident::new("compile_error", span)), TT::Punct(bang), TT::Group(args)].into_iter().collect()
}

/// A tiny `quote!`: parses `template` and replaces `$name` with `vars[name]`.
/// `$x` sequences that are not in `vars` are kept, so `macro_rules!` bodies
/// can be written in templates.
fn q(template: &str, vars: &[(&str, &TokenStream)]) -> TokenStream {
    let ts: TokenStream = template.parse().expect("internal template");
    subst(ts, vars)
}

fn subst(ts: TokenStream, vars: &[(&str, &TokenStream)]) -> TokenStream {
    let mut out = Vec::new();
    let mut it = ts.into_iter().peekable();
    while let Some(t) = it.next() {
        match t {
            TT::Punct(p) if p.as_char() == '$' => {
                if let Some(TT::Ident(id)) = it.peek() {
                    let name = id.to_string();
                    if let Some((_, v)) = vars.iter().find(|(n, _)| *n == name) {
                        it.next();
                        out.extend((*v).clone());
                        continue;
                    }
                }
                out.push(TT::Punct(p));
            }
            TT::Group(g) => out.push(TT::Group(Group::new(g.delimiter(), subst(g.stream(), vars)))),
            t => out.push(t),
        }
    }
    out.into_iter().collect()
}

fn skip_attrs(toks: &[TT], i: &mut usize) {
    while punct_at(toks, *i, '#') && group_at(toks, *i + 1, Delimiter::Bracket).is_some() {
        *i += 2;
    }
}

fn take_vis(toks: &[TT], i: &mut usize) -> Vec<TT> {
    let mut vis = Vec::new();
    if toks.get(*i).is_some_and(|t| is_ident(t, "pub")) {
        vis.push(toks[*i].clone());
        *i += 1;
        if group_at(toks, *i, Delimiter::Parenthesis).is_some() {
            vis.push(toks[*i].clone());
            *i += 1;
        }
    }
    vis
}

/// `toks[i]` is `<`. Returns the tokens up to the matching `>` and the index after it.
fn take_angle(toks: &[TT], i: usize) -> Res<(Vec<TT>, usize)> {
    let mut depth = 0;
    let mut inner = Vec::new();
    let mut j = i;
    while j < toks.len() {
        let t = &toks[j];
        if is_punct(t, '-') && punct_at(toks, j + 1, '>') {
            inner.extend([t.clone(), toks[j + 1].clone()]);
            j += 2;
            continue;
        }
        if is_punct(t, '<') {
            depth += 1;
            if depth == 1 {
                j += 1;
                continue;
            }
        } else if is_punct(t, '>') {
            depth -= 1;
            if depth == 0 {
                return Ok((inner, j + 1));
            }
        }
        inner.push(t.clone());
        j += 1;
    }
    fail(toks[i].span(), "unbalanced `<`")
}

/// Splits on commas that are not nested inside `<...>`.
fn split_commas(toks: &[TT]) -> Vec<Vec<TT>> {
    let mut out = vec![Vec::new()];
    let mut depth = 0;
    let mut i = 0;
    while i < toks.len() {
        let t = &toks[i];
        if is_punct(t, '-') && punct_at(toks, i + 1, '>') {
            out.last_mut().unwrap().extend([t.clone(), toks[i + 1].clone()]);
            i += 2;
            continue;
        }
        if is_punct(t, '<') {
            depth += 1;
        } else if is_punct(t, '>') {
            depth -= 1;
        }
        if depth == 0 && is_punct(t, ',') {
            out.push(Vec::new());
        } else {
            out.last_mut().unwrap().push(t.clone());
        }
        i += 1;
    }
    out.retain(|p| !p.is_empty());
    out
}

#[derive(Default)]
struct Generics {
    /// Parameter declarations without defaults, each followed by a comma.
    decl: TokenStream,
    /// Parameter names, each followed by a comma.
    args: TokenStream,
}

fn parse_generics(inner: &[TT]) -> Generics {
    let mut g = Generics::default();
    for p in split_commas(inner) {
        let mut depth = 0;
        let mut end = p.len();
        for (k, t) in p.iter().enumerate() {
            if is_punct(t, '<') {
                depth += 1;
            } else if is_punct(t, '>') {
                depth -= 1;
            } else if depth == 0 && is_punct(t, '=') {
                end = k;
                break;
            }
        }
        g.decl.extend(stream(&p[..end]));
        g.decl.extend(punct(','));
        if is_punct(&p[0], '\'') {
            g.args.extend(stream(&p[..2]));
        } else if is_ident(&p[0], "const") {
            g.args.extend(stream(&p[1..2]));
        } else {
            g.args.extend(stream(&p[..1]));
        }
        g.args.extend(punct(','));
    }
    g
}

/// Name of the type-witness slot of a view.
const WITNESS: &str = "__ty";

fn plain(name: &str) -> &str {
    name.trim_start_matches("r#")
}
fn n_handle(ty: &str, field: &str) -> String {
    format!("__{}__f_{}", plain(ty), plain(field))
}
fn n_view(ty: &str) -> String {
    format!("__{}__View", plain(ty))
}
fn n_not_borrowed(ty: &str) -> String {
    format!("__{}__NotBorrowed", plain(ty))
}
fn n_carrier(ty: &str, method: &str) -> String {
    format!("__{}__m_{}", plain(ty), plain(method))
}
fn n_helper(method: &str) -> String {
    format!("__partial_{}", plain(method))
}
fn n_with(field: &str) -> String {
    format!("__with_{}", plain(field))
}

fn fnv(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3))
}

// ---------------------------------------------------------------------------
// #[partial_borrows] struct
// ---------------------------------------------------------------------------

fn expand_struct(input: &[TT]) -> Res<TokenStream> {
    let mut i = 0;
    skip_attrs(input, &mut i);
    let vis = stream(&take_vis(input, &mut i));
    i += 1; // `struct`
    let name = match input.get(i) {
        Some(TT::Ident(id)) => id.clone(),
        _ => return fail(Span::call_site(), "expected a struct name"),
    };
    i += 1;
    let gens = if punct_at(input, i, '<') {
        let (inner, next) = take_angle(input, i)?;
        i = next;
        parse_generics(&inner)
    } else {
        Generics::default()
    };
    let mut where_ = Vec::new();
    let body = loop {
        match input.get(i) {
            Some(TT::Group(g)) if g.delimiter() == Delimiter::Brace => break g.clone(),
            Some(TT::Group(g)) if g.delimiter() == Delimiter::Parenthesis && where_.is_empty() => {
                return fail(g.span(), "#[partial_borrows] supports only structs with named fields");
            }
            Some(t) if is_punct(t, ';') => {
                return fail(t.span(), "#[partial_borrows] supports only structs with named fields");
            }
            Some(t) => where_.push(t.clone()),
            None => return fail(name.span(), "expected a struct body"),
        }
        i += 1;
    };
    let where_ = stream(&where_);

    // Fields: [attrs] [vis] name : Type
    let ty_name = name.to_string();
    let name_ts: TokenStream = TT::Ident(name.clone()).into();
    let self_ty = q("$name<$args>", &[("name", &name_ts), ("args", &gens.args)]);
    let mut fields: Vec<(Ident, TokenStream)> = Vec::new();
    let body_toks: Vec<TT> = body.stream().into_iter().collect();
    for f in split_commas(&body_toks) {
        let mut k = 0;
        skip_attrs(&f, &mut k);
        take_vis(&f, &mut k);
        match (f.get(k), f.get(k + 1)) {
            (Some(TT::Ident(id)), Some(colon)) if is_punct(colon, ':') => {
                fields.push((id.clone(), replace_self(stream(&f[k + 2..]), &self_ty)));
            }
            _ => return fail(span_of(&f), "cannot parse this field"),
        }
    }

    let view = ident(&n_view(&ty_name));
    let nb = ident(&n_not_borrowed(&ty_name));
    let slot = |k: usize| ident(&format!("__S{k}"));
    let mut slots = TokenStream::new();
    let mut slot_fields = TokenStream::new();
    let mut all_nb = TokenStream::new();
    let mut empty_init = TokenStream::new();
    // Slot 0 is not a field: it is a zero-sized "type witness" that every
    // helper receives, so the struct's generics can be inferred at a call site
    // even when the method borrows no fields at all.
    let witness = (Ident::new(WITNESS, Span::call_site()), TokenStream::new());
    let slot_names: Vec<&Ident> = std::iter::once(&witness).chain(&fields).map(|(f, _)| f).collect();
    let mut handle_tys = q("&'static ::core::marker::PhantomData<fn() -> $self_ty>,", &[("self_ty", &self_ty)]);
    let mut view_init = q("$w: &::core::marker::PhantomData,", &[("w", &ident(WITNESS))]);
    for (k, f) in slot_names.iter().enumerate() {
        let f_ts: TokenStream = TT::Ident((*f).clone()).into();
        let handle = ident(&n_handle(&ty_name, &f.to_string()));
        let v: &[(&str, &TokenStream)] =
            &[("f", &f_ts), ("slot", &slot(k)), ("nb", &nb), ("handle", &handle), ("args", &gens.args)];
        slots.extend(q("$slot,", v));
        slot_fields.extend(q("pub $f: $slot,", v));
        all_nb.extend(q("$nb,", v));
        empty_init.extend(q("$f: $nb,", v));
        if k > 0 {
            let fty = &fields[k - 1].1;
            handle_tys.extend(q("&mut $handle<$args>,", v));
            // SAFETY (of the generated code): the handle is `#[repr(transparent)]`
            // over the field type (its other member is a `PhantomData`), so the
            // two have the same layout and the pointer cast is valid. The new
            // reference has the lifetime and uniqueness of `&mut self.field`.
            view_init.extend(q(
                "$f: unsafe { &mut *(&mut self.$f as *mut $fty as *mut $handle<$args>) },",
                &[("f", &f_ts), ("fty", fty), ("handle", &handle), ("args", &gens.args)],
            ));
        }
    }

    let mut out = stream(input);
    let common: Vec<(&str, &TokenStream)> = vec![
        ("vis", &vis),
        ("name", &name_ts),
        ("decl", &gens.decl),
        ("args", &gens.args),
        ("where", &where_),
        ("view", &view),
        ("nb", &nb),
        ("slots", &slots),
    ];

    // One opaque handle type per field: a transparent wrapper whose content is
    // private, so only the defining module (where the generated helpers live)
    // can reach the data. The `PhantomData` ties the handle to the struct's
    // generic parameters even if the field type does not mention them.
    for (f, fty) in &fields {
        let handle = ident(&n_handle(&ty_name, &f.to_string()));
        let mut v = common.clone();
        v.push(("handle", &handle));
        v.push(("fty", fty));
        out.extend(q(
            "#[doc(hidden)] #[allow(non_camel_case_types, dead_code)] #[repr(transparent)]
             $vis struct $handle<$decl>(
                 ::core::marker::PhantomData<fn() -> $name<$args>>,
                 $fty,
             ) $where;",
            &v,
        ));
    }

    // The view: public fields named like the original ones, generic slots.
    // In `partial!` every slot holds `&mut Handle`; inside a generated helper a
    // slot holds `&mut Handle`, `&Handle` or the `NotBorrowed` marker.
    let mut withs = TokenStream::new();
    for (k, f) in slot_names.iter().enumerate() {
        let mut ret_slots = TokenStream::new();
        let mut init = TokenStream::new();
        for (j, g) in slot_names.iter().enumerate() {
            let g_ts: TokenStream = TT::Ident((*g).clone()).into();
            if j == k {
                ret_slots.extend(q("__X,", &[]));
                init.extend(q("$g: __x,", &[("g", &g_ts)]));
            } else {
                ret_slots.extend(q("$s,", &[("s", &slot(j))]));
                init.extend(q("$g: self.$g,", &[("g", &g_ts)]));
            }
        }
        let with = ident(&n_with(&f.to_string()));
        let mut v = common.clone();
        v.extend([("with", &with), ("ret_slots", &ret_slots), ("init", &init)]);
        withs.extend(q(
            "#[doc(hidden)] #[inline(always)]
             $vis fn $with<__X>(self, __x: __X) -> $view<$ret_slots> { $view { $init } }",
            &v,
        ));
    }
    let mut v = common.clone();
    v.extend([
        ("slot_fields", &slot_fields),
        ("all_nb", &all_nb),
        ("empty_init", &empty_init),
        ("handle_tys", &handle_tys),
        ("view_init", &view_init),
        ("withs", &withs),
    ]);
    out.extend(q(
        "#[doc(hidden)] #[allow(non_camel_case_types, dead_code)]
         $vis struct $view<$slots> { $slot_fields }

         #[doc(hidden)] #[allow(non_camel_case_types, dead_code)]
         $vis struct $nb;

         #[allow(dead_code)]
         impl $view<$all_nb> {
             #[doc(hidden)] #[inline(always)]
             $vis fn __empty() -> Self { $view { $empty_init } }
         }

         #[allow(dead_code)]
         impl<$slots> $view<$slots> { $withs }

         #[allow(dead_code)]
         impl<$decl> $name<$args> $where {
             #[doc(hidden)] #[inline(always)] #[allow(unsafe_code)]
             $vis fn __partial_view(&mut self) -> $view<$handle_tys> { $view { $view_init } }
         }",
        &v,
    ));
    Ok(out)
}

fn replace_self(ts: TokenStream, self_ty: &TokenStream) -> TokenStream {
    ts.into_iter()
        .flat_map(|t| match t {
            TT::Ident(ref i) if i.to_string() == "Self" => self_ty.clone(),
            TT::Group(g) => TT::Group(Group::new(g.delimiter(), replace_self(g.stream(), self_ty))).into(),
            t => t.into(),
        })
        .collect()
}

// ---------------------------------------------------------------------------
// #[partial_borrows] impl
// ---------------------------------------------------------------------------

fn borrows_attr(toks: &[TT], i: usize) -> Option<&Group> {
    if !punct_at(toks, i, '#') {
        return None;
    }
    let g = group_at(toks, i + 1, Delimiter::Bracket)?;
    g.stream().into_iter().next().filter(|t| is_ident(t, "borrows")).map(|_| g)
}

/// Used on the error path so that the stray helper attribute does not add noise.
fn strip_borrows_attrs(toks: Vec<TT>) -> Vec<TT> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        if borrows_attr(&toks, i).is_some() {
            i += 2;
            continue;
        }
        match &toks[i] {
            TT::Group(g) => {
                let inner = strip_borrows_attrs(g.stream().into_iter().collect());
                let mut ng = Group::new(g.delimiter(), inner.into_iter().collect());
                ng.set_span(g.span());
                out.push(TT::Group(ng));
            }
            t => out.push(t.clone()),
        }
        i += 1;
    }
    out
}

struct ImplCtx {
    ty_name: String,
    /// Path in front of the type name in `impl path::Type<..>` (usually empty).
    ty_prefix: TokenStream,
    /// Generic arguments of the self type, each followed by a comma.
    ty_args: TokenStream,
    unique: String,
}

fn expand_impl(input: &[TT]) -> Res<TokenStream> {
    let mut i = 0;
    skip_attrs(input, &mut i);
    if input.get(i).is_some_and(|t| is_ident(t, "unsafe")) {
        i += 1;
    }
    let impl_span = input.get(i).map_or_else(Span::call_site, |t| t.span());
    i += 1; // `impl`
    if punct_at(input, i, '<') {
        i = take_angle(input, i)?.1;
    }
    let mut self_ty = Vec::new();
    let mut depth = 0;
    let body_idx = loop {
        match input.get(i) {
            Some(TT::Group(g)) if g.delimiter() == Delimiter::Brace => break i,
            Some(t) if is_ident(t, "where") => {
                while group_at(input, i, Delimiter::Brace).is_none() {
                    if i >= input.len() {
                        return fail(impl_span, "expected an impl body");
                    }
                    i += 1;
                }
                break i;
            }
            Some(t) if depth == 0 && is_ident(t, "for") => {
                return fail(t.span(), "#[partial_borrows] supports only inherent impl blocks, not trait impls");
            }
            Some(t) => {
                if is_punct(t, '<') {
                    depth += 1;
                } else if is_punct(t, '>') {
                    depth -= 1;
                }
                self_ty.push(t.clone());
            }
            None => return fail(impl_span, "expected an impl body"),
        }
        i += 1;
    };

    // Self type: `path::Name` optionally followed by `<args>`.
    let lt = self_ty.iter().position(|t| is_punct(t, '<')).unwrap_or(self_ty.len());
    let (path, rest) = self_ty.split_at(lt);
    let ty_ident = match path.last() {
        Some(TT::Ident(id)) if path.iter().all(|t| matches!(t, TT::Ident(_)) || is_punct(t, ':')) => id.clone(),
        _ => return fail(span_of(&self_ty), "#[partial_borrows] expects `impl Type<..>` with a plain path"),
    };
    let mut ty_args = TokenStream::new();
    if !rest.is_empty() {
        for a in split_commas(&take_angle(rest, 0)?.0) {
            ty_args.extend(stream(&a));
            ty_args.extend(punct(','));
        }
    }
    let ctx = ImplCtx {
        ty_name: ty_ident.to_string(),
        ty_prefix: stream(&path[..path.len() - 1]),
        ty_args,
        unique: format!("{:?}{}", impl_span, impl_span.file()),
    };

    // Walk the items; an item ends at its `{..}` body or at `;`.
    let body = group_at(input, body_idx, Delimiter::Brace).unwrap();
    let mut new_body = TokenStream::new();
    let mut carriers = TokenStream::new();
    let mut cur: Vec<TT> = Vec::new();
    let self_path = q("$pfx $name", &[("pfx", &ctx.ty_prefix), ("name", &TT::Ident(ty_ident.clone()).into())]);
    for t in name_self_in_partial(body.stream(), &self_path) {
        let end = is_punct(&t, ';') || matches!(&t, TT::Group(g) if g.delimiter() == Delimiter::Brace);
        cur.push(t);
        if end {
            let item = std::mem::take(&mut cur);
            expand_item(&ctx, item, &mut new_body, &mut carriers)?;
        }
    }
    new_body.extend(cur);

    let mut out = stream(&input[..body_idx]);
    let mut g = Group::new(Delimiter::Brace, new_body);
    g.set_span(body.span());
    out.extend([TT::Group(g)]);
    out.extend(carriers);
    Ok(out)
}

fn expand_item(ctx: &ImplCtx, item: Vec<TT>, body: &mut TokenStream, carriers: &mut TokenStream) -> Res<()> {
    // Leading attributes; pull out #[borrows(..)].
    let mut i = 0;
    let mut borrows: Option<Group> = None;
    let mut kept_attrs = Vec::new(); // for the helper: everything except docs
    let mut original = Vec::new(); // the method as written, minus #[borrows]
    while punct_at(&item, i, '#') && group_at(&item, i + 1, Delimiter::Bracket).is_some() {
        let g = group_at(&item, i + 1, Delimiter::Bracket).unwrap();
        if let Some(b) = borrows_attr(&item, i) {
            if borrows.is_some() {
                return fail(b.span(), "duplicate #[borrows] attribute");
            }
            borrows = Some(b.clone());
        } else {
            original.extend([item[i].clone(), item[i + 1].clone()]);
            if !g.stream().into_iter().next().is_some_and(|t| is_ident(&t, "doc")) {
                kept_attrs.extend([item[i].clone(), item[i + 1].clone()]);
            }
        }
        i += 2;
    }
    let Some(borrows) = borrows else {
        // Associated functions and other items pass through; a method must
        // say what it borrows, so that it can be called on a view.
        if let Some(fn_pos) = item.iter().position(|t| is_ident(t, "fn")) {
            let params = item[fn_pos..].iter().find_map(|t| match t {
                TT::Group(g) if g.delimiter() == Delimiter::Parenthesis => Some(g),
                _ => None,
            });
            let first: Vec<TT> = params
                .map(|g| g.stream().into_iter().take_while(|t| !is_punct(t, ',')).collect())
                .unwrap_or_default();
            if first.iter().any(|t| is_ident(t, "self")) {
                let name = item.get(fn_pos + 1).unwrap_or(&item[fn_pos]);
                return fail(
                    name.span(),
                    format!(
                        "method `{name}` needs #[borrows(..)]: every method of a #[partial_borrows] impl \
                         block declares the fields it uses (`#[borrows(*)]` if it needs the whole `self`)"
                    ),
                );
            }
        }
        body.extend(item);
        return Ok(());
    };
    original.extend(item[i..].iter().cloned());

    // Signature: [vis] [qualifiers] fn name ...
    let sig = &item[i..];
    let Some(fn_pos) = sig.iter().position(|t| is_ident(t, "fn")) else {
        return fail(borrows.span(), "#[borrows] can only be applied to methods");
    };
    let exported = sig.first().is_some_and(|t| is_ident(t, "pub")) && group_at(sig, 1, Delimiter::Parenthesis).is_none();
    let name = match sig.get(fn_pos + 1) {
        Some(TT::Ident(id)) => id.clone(),
        _ => return fail(sig[fn_pos].span(), "expected a method name"),
    };

    // #[borrows(*)], #[borrows(mut a, b)]
    let mut fields: Vec<(Ident, bool)> = Vec::new();
    let attr: Vec<TT> = borrows.stream().into_iter().collect();
    if let Some(list) = group_at(&attr, 1, Delimiter::Parenthesis) {
        let list: Vec<TT> = list.stream().into_iter().collect();
        if matches!(list.as_slice(), [star] if is_punct(star, '*')) {
            // The whole `self`: an ordinary method, emitted as written. Its
            // carrier only explains why it cannot be called on a view.
            body.extend(original);
            let msg = Literal::string(&format!(
                "method `{name}` is declared #[borrows(*)]: it needs the whole `self` \
                 and cannot be called through a partial view"
            ));
            let arms = q("($($t:tt)*) => { ::core::compile_error!($msg) };", &[("msg", &TT::Literal(msg).into())]);
            carriers.extend(carrier(ctx, &name, exported, &arms));
            return Ok(());
        }
        for f in split_commas(&list) {
            match f.as_slice() {
                [TT::Ident(m), TT::Ident(id)] if m.to_string() == "mut" => fields.push((id.clone(), true)),
                [TT::Ident(id)] => fields.push((id.clone(), false)),
                _ => return fail(span_of(&f), "expected `field` or `mut field`"),
            }
            let (id, _) = fields.last().unwrap();
            if fields[..fields.len() - 1].iter().any(|(o, _)| o.to_string() == id.to_string()) {
                return fail(id.span(), "field listed twice in #[borrows]");
            }
        }
    } else if attr.len() > 1 {
        return fail(borrows.span(), "expected #[borrows(field, mut field, ..)] or #[borrows(*)]");
    }
    // The method itself may now be reachable only through its helper.
    body.extend(q("#[allow(dead_code)]", &[]));
    body.extend(original);

    // The rest of the signature: [<generics>] (params) [-> ret] [where ..] { body }
    let vis_quals = stream(&sig[..fn_pos]);
    let mut k = fn_pos + 2;
    let mut generics = TokenStream::new();
    if punct_at(sig, k, '<') {
        let (inner, next) = take_angle(sig, k)?;
        for p in split_commas(&inner) {
            generics.extend(stream(&p));
            generics.extend(punct(','));
        }
        k = next;
    }
    let Some(params) = group_at(sig, k, Delimiter::Parenthesis) else {
        return fail(name.span(), "expected a parameter list");
    };
    k += 1;
    let Some(TT::Group(fn_body)) = sig.last().filter(|t| matches!(t, TT::Group(g) if g.delimiter() == Delimiter::Brace))
    else {
        return fail(name.span(), "#[borrows] requires a method with a body");
    };
    let tail = &sig[k..sig.len() - 1];
    let where_pos = tail.iter().position(|t| is_ident(t, "where")).unwrap_or(tail.len());
    let (ret, where_) = tail.split_at(where_pos);

    // Receiver: `&self`, `&mut self`, `&'a self`, `&'a mut self`.
    let params: Vec<TT> = params.stream().into_iter().collect();
    let recv_end = params.iter().position(|t| is_punct(t, ',')).unwrap_or(params.len());
    let recv = &params[..recv_end];
    let rest_params = with_trailing_comma(stream(params.get(recv_end + 1..).unwrap_or(&[])));
    let bad_recv = || fail(span_of(recv), "#[borrows] requires a `&self` or `&mut self` receiver");
    if !punct_at(recv, 0, '&') {
        return bad_recv();
    }
    let mut r = 1;
    let mut self_lt = None;
    if punct_at(recv, r, '\'') {
        self_lt = Some(stream(&recv[r..r + 2]));
        r += 2;
    }
    let recv_mut = recv.get(r).is_some_and(|t| is_ident(t, "mut"));
    if recv_mut {
        r += 1;
    }
    if !(recv.get(r).is_some_and(|t| is_ident(t, "self")) && r + 1 == recv.len()) {
        return bad_recv();
    }
    if !recv_mut {
        if let Some((f, _)) = fields.iter().find(|(_, m)| *m) {
            return fail(f.span(), "`mut` borrow of a field requires a `&mut self` receiver");
        }
    }

    // Lifetime that stands for the borrow of `self`.
    let (lt, lt_decl) = match self_lt {
        Some(lt) => (lt, TokenStream::new()),
        None => (q("'__s", &[]), q("'__s,", &[])),
    };
    let lt_toks: Vec<TT> = lt.clone().into_iter().collect();

    let view = ident(&n_view(&ctx.ty_name));
    let mut field_params = TokenStream::new();
    let mut withs = TokenStream::new();
    let mut carrier_args = TokenStream::new();
    let mut field_check = TokenStream::new();
    for (f, is_mut) in &fields {
        let f_ts: TokenStream = TT::Ident(f.clone()).into();
        // Generated names carry the span of the field in `#[borrows(..)]`, so a
        // misspelled field is reported there and not on the attribute.
        let spanned = |name: String| -> TokenStream { TT::Ident(Ident::new(&name, f.span())).into() };
        let handle = spanned(n_handle(&ctx.ty_name, &f.to_string()));
        let param = ident(&format!("__f_{}", plain(&f.to_string())));
        let with = spanned(n_with(&f.to_string()));
        // An ordinary field access, never executed: for an unknown field the
        // compiler gives its usual "no field `x` on type `S`" with the list of
        // available fields.
        field_check.extend(q("let _ = &__s.$f;", &[("f", &f_ts)]));
        let mutability = if *is_mut { ident("mut") } else { TokenStream::new() };
        let v: &[(&str, &TokenStream)] = &[
            ("f", &f_ts),
            ("param", &param),
            ("lt", &lt),
            ("mut", &mutability),
            ("pfx", &ctx.ty_prefix),
            ("handle", &handle),
            ("args", &ctx.ty_args),
            ("with", &with),
        ];
        field_params.extend(q("$param: &$lt $mut $pfx $handle<$args>,", v));
        withs.extend(q(".$with($param)", v));
        // `$pre` is `* <view> .`: a slot of the view, dereferenced.
        carrier_args.extend(q("& $mut $($pre)* $f,", v));
    }

    let w = ident(WITNESS);
    let with_w = ident(&n_with(WITNESS));
    let v: &[(&str, &TokenStream)] = &[("w", &w), ("with", &with_w)];
    field_params.extend(q("$w: &'static ::core::marker::PhantomData<fn() -> Self>,", v));
    withs.extend(q(".$with($w)", v));
    carrier_args.extend(q("& $($pre)* $w", v));

    let declared: Vec<String> = fields.iter().map(|(f, _)| f.to_string()).collect();
    let rw = Rewriter {
        var: "self".into(),
        base: ident("__self"),
        pre: q("* __self .", &[]),
        ty: ident("Self"),
        carrier_prefix: ctx.ty_prefix.clone(),
        ty_name: ctx.ty_name.clone(),
        declared: Some(declared),
    };
    let new_fn_body = TT::Group(Group::new(Delimiter::Brace, rw.rewrite(fn_body.stream()))).into();
    let ret = stream(&rewrite_ret(ret, &lt_toks));
    let helper = ident(&n_helper(&name.to_string()));
    let v: &[(&str, &TokenStream)] = &[
        ("attrs", &stream(&kept_attrs)),
        ("vq", &vis_quals),
        ("helper", &helper),
        ("lt_decl", &lt_decl),
        ("generics", &generics),
        ("field_params", &field_params),
        ("params", &rest_params),
        ("ret", &ret),
        ("where", &stream(where_)),
        ("pfx", &ctx.ty_prefix),
        ("view", &view),
        ("withs", &withs),
        ("field_check", &field_check),
        ("body", &new_fn_body),
    ];
    body.extend(q(
        "#[doc(hidden)]
         #[allow(dead_code, unused_mut, unused_variables, clippy::all)]
         $attrs
         $vq fn $helper<$lt_decl $generics>($params $field_params) $ret $where {
             let _ = |__s: &Self| { $field_check };
             let mut __self = $pfx $view::__empty() $withs;
             $body
         }",
        v,
    ));

    // The carrier: a hidden macro that knows which fields this method needs.
    // Field handles go *after* the user's arguments, so the arguments are
    // evaluated before the fields are borrowed: `v.push(v.len())` works, as it
    // does with ordinary methods thanks to two-phase borrows.
    // It is re-exported next to the impl under a predictable name, so that it
    // can be reached by path from any module (and from other crates if `pub`).
    let arms = q(
        "([$($ty:tt)+] [$($pre:tt)*] [$($turbofish:tt)*] ($($call_args:tt)*)) => {
             $($ty)+ :: $helper $($turbofish)* ($($call_args)* $carrier_args)
         };",
        &[("helper", &helper), ("carrier_args", &carrier_args)],
    );
    carriers.extend(carrier(ctx, &name, exported, &arms));
    Ok(())
}

/// Emits the carrier macro of a method under its predictable name.
fn carrier(ctx: &ImplCtx, method: &Ident, exported: bool, arms: &TokenStream) -> TokenStream {
    let alias_name = n_carrier(&ctx.ty_name, &method.to_string());
    let raw = ident(&format!("{}_{:016x}", alias_name, fnv(&format!("{}{}", ctx.unique, alias_name))));
    let alias = ident(&alias_name);
    let (export, use_vis) = if exported {
        (q("#[macro_export]", &[]), q("pub", &[]))
    } else {
        (TokenStream::new(), q("pub(crate)", &[]))
    };
    q(
        "#[doc(hidden)] $export
         macro_rules! $raw { $arms }
         #[doc(hidden)] #[allow(unused_imports)]
         $use_vis use $raw as $alias;",
        &[("export", &export), ("raw", &raw), ("arms", arms), ("use_vis", &use_vis), ("alias", &alias)],
    )
}

/// `partial!(x: Self => ..)` cannot work on its own: the carrier names are
/// built from the type's name, and `partial!` sees only the token `Self`.
/// The attribute on the impl block does know the type, and it is expanded
/// first, so it replaces `Self` in the bindings of nested `partial!` calls.
fn name_self_in_partial(ts: TokenStream, ty: &TokenStream) -> TokenStream {
    let toks: Vec<TT> = ts.into_iter().collect();
    let mut out = TokenStream::new();
    for (i, t) in toks.iter().enumerate() {
        let TT::Group(g) = t else {
            out.extend([t.clone()]);
            continue;
        };
        let is_partial = i >= 2 && is_punct(&toks[i - 1], '!') && is_ident(&toks[i - 2], "partial");
        let mut inner: Vec<TT> = name_self_in_partial(g.stream(), ty).into_iter().collect();
        if is_partial {
            let arrow = (0..inner.len())
                .find(|&k| is_punct(&inner[k], '=') && punct_at(&inner, k + 1, '>'))
                .unwrap_or(0);
            let mut bindings = TokenStream::new();
            for k in 0..arrow {
                // `: Self` followed by `,` or `=>`
                let after_colon = k > 0
                    && matches!(&inner[k - 1], TT::Punct(p) if p.as_char() == ':' && p.spacing() == Spacing::Alone)
                    && !(k > 1 && is_punct(&inner[k - 2], ':'));
                if after_colon && is_ident(&inner[k], "Self") && (k + 1 == arrow || is_punct(&inner[k + 1], ',')) {
                    bindings.extend(ty.clone());
                } else {
                    bindings.extend([inner[k].clone()]);
                }
            }
            bindings.extend(inner.drain(arrow..));
            inner = bindings.into_iter().collect();
        }
        let mut ng = Group::new(g.delimiter(), inner.into_iter().collect());
        ng.set_span(g.span());
        out.extend([TT::Group(ng)]);
    }
    out
}

/// In a return type, gives elided reference lifetimes and `'_` the lifetime of
/// `self` (which is what elision meant before `self` was split into fields).
fn rewrite_ret(toks: &[TT], lt: &[TT]) -> Vec<TT> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        match &toks[i] {
            TT::Punct(p) if p.as_char() == '&' => {
                if punct_at(toks, i + 1, '\'') {
                    out.push(toks[i].clone());
                } else {
                    let mut amp = Punct::new('&', Spacing::Alone);
                    amp.set_span(p.span());
                    out.push(TT::Punct(amp));
                    out.extend(lt.iter().cloned());
                }
            }
            TT::Punct(p) if p.as_char() == '\'' && toks.get(i + 1).is_some_and(|t| is_ident(t, "_")) => {
                out.extend(lt.iter().cloned());
                i += 1;
            }
            // `Fn(&A) -> &B` and `fn(&A) -> &B` have their own elision scope: copy verbatim.
            TT::Ident(id)
                if matches!(id.to_string().as_str(), "Fn" | "FnMut" | "FnOnce" | "fn")
                    && group_at(toks, i + 1, Delimiter::Parenthesis).is_some() =>
            {
                out.extend([toks[i].clone(), toks[i + 1].clone()]);
                i += 2;
                if punct_at(toks, i, '-') && punct_at(toks, i + 1, '>') {
                    out.extend([toks[i].clone(), toks[i + 1].clone()]);
                    i += 2;
                    let mut depth = 0;
                    while let Some(t) = toks.get(i) {
                        if is_punct(t, '<') {
                            depth += 1;
                        } else if depth == 0 && (is_punct(t, '>') || is_punct(t, ',') || is_punct(t, '+')) {
                            break;
                        } else if is_punct(t, '>') {
                            depth -= 1;
                        }
                        out.push(t.clone());
                        i += 1;
                    }
                }
                continue;
            }
            TT::Group(g) => {
                let inner: Vec<TT> = g.stream().into_iter().collect();
                out.push(TT::Group(Group::new(g.delimiter(), stream(&rewrite_ret(&inner, lt)))));
            }
            t => out.push(t.clone()),
        }
        i += 1;
    }
    out
}

// ---------------------------------------------------------------------------
// Rewriting `var.method(..)` and `var.field`
// ---------------------------------------------------------------------------

struct Rewriter {
    /// The variable to look for: `self` in a method body, the bound name in `partial!`.
    var: String,
    /// The view that stands for the variable.
    base: TokenStream,
    /// Tokens put in front of a field name to get the place of its slot.
    pre: TokenStream,
    /// Path of the type, as it can be written at this site.
    ty: TokenStream,
    /// Path of the module that holds the carriers (may be empty).
    carrier_prefix: TokenStream,
    ty_name: String,
    /// Inside a method: the fields listed in #[borrows]. `None` in `partial!`.
    declared: Option<Vec<String>>,
}

impl Rewriter {
    fn rewrite(&self, ts: TokenStream) -> TokenStream {
        let toks: Vec<TT> = ts.into_iter().collect();
        let mut out = TokenStream::new();
        let mut i = 0;
        while i < toks.len() {
            match &toks[i] {
                TT::Group(g) => {
                    let mut ng = Group::new(g.delimiter(), self.rewrite(g.stream()));
                    ng.set_span(g.span());
                    out.extend([TT::Group(ng)]);
                    i += 1;
                }
                TT::Ident(id) if id.to_string() == self.var && !self.is_field_of_other(&toks, i) => {
                    i = self.rewrite_use(&toks, i, id, &mut out);
                }
                t => {
                    out.extend([t.clone()]);
                    i += 1;
                }
            }
        }
        out
    }

    /// `x.v` is a field of `x`, not our variable (but `..v` is a range bound).
    fn is_field_of_other(&self, toks: &[TT], i: usize) -> bool {
        i > 0 && is_punct(&toks[i - 1], '.') && !(i > 1 && is_punct(&toks[i - 2], '.'))
    }

    /// Handles the variable at `toks[i]`; returns the index of the next token.
    fn rewrite_use(&self, toks: &[TT], i: usize, var: &Ident, out: &mut TokenStream) -> usize {
        let member = match (toks.get(i + 1), toks.get(i + 2)) {
            (Some(dot), Some(TT::Ident(m))) if is_punct(dot, '.') => Some(m),
            _ => None,
        };
        let Some(member) = member else {
            if self.declared.is_some() {
                out.extend(compile_error(
                    var.span(),
                    "a #[borrows] method cannot use `self` as a whole: only `self.<listed field>` \
                     and calls of other #[borrows] methods are allowed",
                ));
            } else {
                out.extend([TT::Ident(var.clone())]);
            }
            return i + 1;
        };

        // Optional turbofish, then the argument list => method call.
        let mut j = i + 3;
        let mut turbofish = TokenStream::new();
        if punct_at(toks, j, ':') && punct_at(toks, j + 1, ':') && punct_at(toks, j + 2, '<') {
            if let Ok((inner, next)) = take_angle(toks, j + 2) {
                turbofish = q("::<$inner>", &[("inner", &stream(&inner))]);
                j = next;
            }
        }
        if let Some(args) = group_at(toks, j, Delimiter::Parenthesis) {
            let carrier = TT::Ident(Ident::new(&n_carrier(&self.ty_name, &member.to_string()), member.span())).into();
            let v: &[(&str, &TokenStream)] = &[
                ("cp", &self.carrier_prefix),
                ("carrier", &carrier),
                ("ty", &self.ty),
                ("pre", &self.pre),
                ("turbofish", &turbofish),
                ("args", &with_trailing_comma(self.rewrite(args.stream()))),
            ];
            out.extend(q("$cp $carrier!([$ty] [$pre] [$turbofish] ($args))", v));
            return j + 1;
        }

        // Field access.
        let field = member.to_string();
        if self.declared.as_ref().is_some_and(|d| !d.contains(&field)) {
            out.extend(compile_error(
                member.span(),
                &format!("field `{field}` is not listed in #[borrows(..)] of this method"),
            ));
        } else {
            let f: TokenStream = TT::Ident(member.clone()).into();
            // Member 1 of the handle is the field itself.
            out.extend(q("($base.$f.1)", &[("base", &self.base), ("f", &f)]));
        }
        i + 3
    }
}

// ---------------------------------------------------------------------------
// partial!(v: Type => { ... })
// ---------------------------------------------------------------------------

fn expand_block(input: TokenStream) -> Res<TokenStream> {
    const USAGE: &str = "expected `partial!(var: Type => { .. })` or `partial!(name = expr: Type => { .. })`";
    let toks: Vec<TT> = input.into_iter().collect();
    let Some(arrow) = (0..toks.len()).find(|&k| is_punct(&toks[k], '=') && punct_at(&toks, k + 1, '>')) else {
        return fail(Span::call_site(), USAGE);
    };
    // After `=>`: a block (its statements are used) or a bare expression.
    let mut body = match &toks[arrow + 2..] {
        [] => return fail(toks[arrow].span(), USAGE),
        [TT::Group(g)] if g.delimiter() == Delimiter::Brace => g.stream(),
        expr => stream(expr),
    };

    let mut lets = TokenStream::new();
    let mut seen: Vec<String> = Vec::new();
    for b in split_commas(&toks[..arrow]) {
        // name [= expr] : path
        let colon = (0..b.len()).find(|&k| {
            matches!(&b[k], TT::Punct(p) if p.as_char() == ':' && p.spacing() == Spacing::Alone)
                && !(k > 0 && matches!(&b[k - 1], TT::Punct(p) if p.as_char() == ':' && p.spacing() == Spacing::Joint))
        });
        let Some(colon) = colon else { return fail(span_of(&b), USAGE) };
        let (lhs, path) = (&b[..colon], &b[colon + 1..]);
        let name = match lhs.first() {
            Some(TT::Ident(id)) => id.clone(),
            _ => return fail(span_of(&b), USAGE),
        };
        let expr = match lhs.len() {
            1 => stream(lhs),
            n if n > 2 && is_punct(&lhs[1], '=') => {
                TT::Group(Group::new(Delimiter::Parenthesis, stream(&lhs[2..]))).into()
            }
            _ => return fail(span_of(&b), USAGE),
        };
        if seen.contains(&name.to_string()) {
            return fail(name.span(), "this name is bound twice");
        }
        seen.push(name.to_string());
        let ty_ident = match path.last() {
            Some(TT::Ident(id)) if path.iter().all(|t| matches!(t, TT::Ident(_)) || is_punct(t, ':')) => id.clone(),
            _ => {
                return fail(
                    span_of(if path.is_empty() { &b } else { path }),
                    "expected a type path without generic arguments, e.g. `my_mod::MyVec`",
                )
            }
        };
        if ty_ident.to_string() == "Self" {
            return fail(
                ty_ident.span(),
                "`Self` is understood only inside a #[partial_borrows] impl block (and only when the macro \
                 is invoked as `partial!`); write the type name here",
            );
        }

        // The view lives in a variable that user code cannot name (macro
        // hygiene), so nothing is shadowed and `self` needs no renaming.
        let view: TokenStream =
            TT::Ident(Ident::new(&format!("__partial_view_{}", plain(&name.to_string())), Span::mixed_site())).into();
        lets.extend(q("let $view = $expr.__partial_view();", &[("view", &view), ("expr", &expr)]));
        let rw = Rewriter {
            var: name.to_string(),
            base: view.clone(),
            pre: q("* $view .", &[("view", &view)]),
            ty: stream(path),
            carrier_prefix: stream(&path[..path.len() - 1]),
            ty_name: ty_ident.to_string(),
            declared: None,
        };
        body = rw.rewrite(body);
    }

    // `{ let view = v.__partial_view(); <user statements> }`. The view holds
    // `&'a mut Handle` references, and reborrowing through them is not tied to
    // the view variable itself, so the block's value may borrow for all of 'a.
    lets.extend(body);
    Ok(TT::Group(Group::new(Delimiter::Brace, lets)).into())
}
