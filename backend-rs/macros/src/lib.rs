//! The macros of `crate::db`: `#[derive(DbFromRow)]`, `sql!` and `migrations!`.

mod sql;

use proc_macro::TokenStream;
use proc_macro2::{Span, TokenStream as TokenStream2};
use quote::quote;
use syn::{DeriveInput, Field, LitStr, parse_macro_input};

/// Reads each field from the column of the same name. `#[db(rename = "...")]` names another column,
/// `#[db(flatten)]` reads a struct from the same row, `#[db(skip)]` leaves the default.
#[proc_macro_derive(DbFromRow, attributes(db))]
pub fn derive_db_from_row(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    from_row(&input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

fn from_row(input: &DeriveInput) -> syn::Result<TokenStream2> {
    let syn::Data::Struct(syn::DataStruct {
        fields: syn::Fields::Named(fields),
        ..
    }) = &input.data
    else {
        let message = "DbFromRow needs a struct with named fields";
        return Err(syn::Error::new_spanned(&input.ident, message));
    };
    let reads = fields
        .named
        .iter()
        .map(read_field)
        .collect::<syn::Result<Vec<_>>>()?;
    let ident = &input.ident;
    let (impl_generics, ty_generics, where_clause) = input.generics.split_for_impl();
    Ok(quote! {
        impl #impl_generics crate::db::DbFromRow for #ident #ty_generics #where_clause {
            fn from_row(row: &crate::db::DbRow) -> crate::db::Result<Self> {
                ::core::result::Result::Ok(Self { #(#reads),* })
            }
        }
    })
}

fn read_field(field: &Field) -> syn::Result<TokenStream2> {
    let ident = field.ident.as_ref().expect("a named field");
    let name = ident.to_string();
    let mut column = name.trim_start_matches("r#").to_owned();
    let mut read = None;
    for attr in field.attrs.iter().filter(|a| a.path().is_ident("db")) {
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("rename") {
                column = meta.value()?.parse::<LitStr>()?.value();
            } else if meta.path.is_ident("flatten") {
                read = Some(quote!(crate::db::DbFromRow::from_row(row)?));
            } else if meta.path.is_ident("skip") {
                read = Some(quote!(::core::default::Default::default()));
            } else {
                return Err(meta.error("expected rename, flatten or skip"));
            }
            Ok(())
        })?;
    }
    let read = read.unwrap_or_else(|| quote!(row.named(#column)?));
    Ok(quote!(#ident: #read))
}

/// Returns its literal unchanged, after preparing it against the schema and every migration: an
/// unknown table or column, or a syntax error, stops the build at the query.
#[proc_macro]
pub fn sql(input: TokenStream) -> TokenStream {
    let literal = parse_macro_input!(input as LitStr);
    match sql::check(&literal.value()) {
        Ok(()) => quote!(#literal).into(),
        Err(message) => syn::Error::new(literal.span(), format!("SQL: {message}"))
            .to_compile_error()
            .into(),
    }
}

/// `&[(version, description, script)]` for `schema.sql` and every file of `migrations/`, by number.
#[proc_macro]
pub fn migrations(_: TokenStream) -> TokenStream {
    match sql::broken_schema().map_or_else(sql::scripts, Err) {
        Ok(scripts) => {
            let entries = scripts.iter().map(|(version, description, path)| {
                let version = version.to_string();
                quote!((#version, #description, include_str!(#path)))
            });
            quote!(&[#(#entries),*]).into()
        }
        Err(message) => syn::Error::new(Span::call_site(), message)
            .to_compile_error()
            .into(),
    }
}
