//! The macros of `crate::db`: `#[derive(DbFromRow)]`, `sql!` and `migrations!`.

mod sql;

use std::path::PathBuf;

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

/// The sources of the crate being compiled.
fn source_dir() -> Result<PathBuf, String> {
    let root = std::env::var("CARGO_MANIFEST_DIR").map_err(|e| e.to_string())?;
    Ok(PathBuf::from(root).join("src"))
}

/// Returns its literal unchanged, after preparing it against the schema and every migration: an
/// unknown table or column, or a syntax error, stops the build at the query. So does a statement on
/// rows of a member that does not filter on `member_id`, those of a table that only goes with such a
/// row (a transaction with its account) included: see [`sql_any_member`].
#[proc_macro]
pub fn sql(input: TokenStream) -> TokenStream {
    checked(input, |sql| match sql::unscoped(sql) {
        Some(table) => Err(format!(
            "`{table}` holds the rows of every member: compare `member_id`, taken from `Auth`, in the WHERE or \
             ON of this very query, an INSERT naming it in its columns and in its ON CONFLICT. A table \
             without `member_id` belongs to a member through its parent: join it (`JOIN account a ... \
             AND a.member_id = ?1`), or keep its rows with `EXISTS (SELECT ...)` or `IN (SELECT ...)` \
             filtered on `member_id`; an INSERT into it is an INSERT ... SELECT from such a query. When \
             the caller already checked whose row it is, or the job serves everyone, write `sql_any_member!`"
        )),
        None => Ok(()),
    })
}

/// [`sql`] for a statement that may reach the rows of any member: its caller has checked that the row
/// is the signed-in member's, or serves everyone, as a scheduler does.
#[proc_macro]
pub fn sql_any_member(input: TokenStream) -> TokenStream {
    checked(input, |sql| match sql::unscoped(sql) {
        Some(_) => Ok(()),
        None if sql::broken_schema().is_some() => Ok(()),
        None => Err("this statement is not in doubt: write `sql!`".to_owned()),
    })
}

fn checked(input: TokenStream, scope: impl Fn(&str) -> Result<(), String>) -> TokenStream {
    let literal = parse_macro_input!(input as LitStr);
    let sql = literal.value();
    match sql::check(&sql).and_then(|()| scope(&sql)) {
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
