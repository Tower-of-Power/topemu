// SPDX-License-Identifier: MPL-2.0
use proc_macro::TokenStream;
use quote::quote;
use std::collections::BTreeSet;
use syn::{
    Data, DeriveInput, ExprRange, Fields, LitInt, Path, Token, parse_macro_input,
    punctuated::Punctuated,
};

#[proc_macro_derive(Pod, attributes(id, retired, index, range, since))]
pub fn derive(input: TokenStream) -> TokenStream {
    expand(&parse_macro_input!(input as DeriveInput))
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

fn expand(input: &DeriveInput) -> syn::Result<proc_macro2::TokenStream> {
    let name = &input.ident;
    let error = |msg| syn::Error::new_spanned(name, msg);
    if let Data::Enum(e) = &input.data {
        let repr = input
            .attrs
            .iter()
            .find(|a| a.path().is_ident("repr"))
            .ok_or_else(|| error("expected repr(u8) or repr(u16)"))?
            .parse_args::<syn::Ident>()?;
        if repr != "u8" && repr != "u16" {
            return Err(error("expected repr(u8) or repr(u16)"));
        }
        let mut variants = Vec::new();
        for v in &e.variants {
            let Some((_, syn::Expr::Lit(expr))) = &v.discriminant else {
                return Err(error("expected an explicit integer discriminant"));
            };
            let syn::Lit::Int(literal) = &expr.lit else {
                return Err(error("expected an integer discriminant"));
            };
            if !matches!(v.fields, Fields::Unit) {
                return Err(error("expected a fieldless enum"));
            }
            let ident = &v.ident;
            variants.push((literal.base10_parse::<u16>()?, quote!(#ident = #literal)));
        }
        variants.sort_by_key(|v| v.0);
        let rows = variants.iter().map(|v| &v.1);
        return Ok(quote!(::top_state::pod_enum!(#name: #repr { #(#rows),* });));
    }
    let Data::Struct(data) = &input.data else {
        return Err(error("expected a named scalar struct"));
    };
    let Fields::Named(fields) = &data.fields else {
        return Err(error("expected named fields"));
    };
    let mut used = BTreeSet::new();
    for attr in input.attrs.iter().filter(|a| a.path().is_ident("retired")) {
        for id in attr.parse_args_with(Punctuated::<LitInt, Token![,]>::parse_terminated)? {
            if !used.insert(id.base10_parse::<u16>()?) {
                return Err(error("duplicate retired id"));
            }
        }
    }
    let mut rows = Vec::new();
    for field in &fields.named {
        let ident = &field.ident;
        let ty = &field.ty;
        let mut ids = field.attrs.iter().filter(|a| a.path().is_ident("id"));
        let id = ids
            .next()
            .ok_or_else(|| error("missing field id"))?
            .parse_args::<LitInt>()?;
        let number = id.base10_parse::<u16>()?;
        if ids.next().is_some() || number == 0 || !used.insert(number) {
            return Err(error("duplicate, zero or retired field id"));
        }
        let mut range = None;
        for attr in &field.attrs {
            let bounds = if attr.path().is_ident("index") {
                let table = attr.parse_args::<Path>()?;
                quote!(; index(#table))
            } else if attr.path().is_ident("range") {
                let r = attr.parse_args::<ExprRange>()?;
                let (Some(lo), Some(hi), syn::RangeLimits::HalfOpen(_)) =
                    (r.start, r.end, r.limits)
                else {
                    return Err(error("expected half-open range"));
                };
                quote!(=> (#lo) .. (#hi))
            } else {
                continue;
            };
            if range.replace(bounds).is_some() {
                return Err(error("duplicate field range"));
            }
        }
        let mut since_attrs = field.attrs.iter().filter(|a| a.path().is_ident("since"));
        let since = since_attrs
            .next()
            .map(syn::Attribute::parse_args::<LitInt>)
            .transpose()?;
        if since_attrs.next().is_some()
            || since
                .as_ref()
                .is_some_and(|n| n.base10_parse::<u16>().map_or(true, |v| v == 0))
        {
            return Err(error("invalid since version"));
        }
        let since = since.map(|n| quote!(; since(#n)));
        rows.push((number, quote!(#id => #ident: #ty #range #since)));
    }
    rows.sort_by_key(|r| r.0);
    let rows = rows.into_iter().map(|r| r.1);
    let (_, args, clause) = input.generics.split_for_impl();
    if clause.is_some() {
        return Err(error("where clauses on scalar structs are unsupported"));
    }
    let params = &input.generics.params;
    Ok(quote!(::top_state::pod_struct!([#params] #name #args { #(#rows),* });))
}
