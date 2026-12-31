//! What a log line says besides its own words: the names of the values it prints.
//!
//! It reads the arguments of a macro as `tracing` and `format!` write them: `{name}` in a text, a
//! value, `name = value`, `?name` and `%name`. A name is all it knows of a value.

use std::collections::BTreeSet;

use proc_macro2::{Delimiter, TokenStream, TokenTree};
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{Expr, Lit};

use crate::statements::last_name;

/// `tracing`, `log`, and what writes to the terminal, which the service manager keeps too.
const LOGS: [&str; 19] = [
    "trace",
    "debug",
    "info",
    "warn",
    "error",
    "event",
    "log",
    "span",
    "trace_span",
    "debug_span",
    "info_span",
    "warn_span",
    "error_span",
    "print",
    "println",
    "eprint",
    "eprintln",
    "dbg",
    "panic",
];

/// The words of a name that make its value one to keep out of the logs, in the singular.
const PRIVATE: [&str; 17] = [
    "amount",
    "balance",
    "total",
    "quantity",
    "price",
    "value",
    "valuation",
    "rate",
    "fee",
    "cost",
    "eur",
    "token",
    "password",
    "passphrase",
    "secret",
    "credential",
    "key",
];

/// The last word of a name that speaks of a figure or a secret without giving it: `token_id`.
const ABOUT: [&str; 6] = ["count", "id", "ids", "kind", "name", "type"];

/// The private values that `mac` prints, with their lines. Nothing for a macro that is not a log.
pub fn printed(mac: &syn::Macro) -> BTreeSet<(usize, String)> {
    let mut values = Values::default();
    let is_log = LOGS.iter().any(|log| last_segment_is(mac, log));
    if is_log {
        values.arguments(mac.tokens.clone());
    } else if last_segment_is(mac, "select") {
        values.logs_within(mac.tokens.clone());
    }
    values.0
}

fn last_segment_is(mac: &syn::Macro, name: &str) -> bool {
    mac.path.segments.last().is_some_and(|s| s.ident == name)
}

fn is_private(name: &str) -> bool {
    // `value` alone names anything, and a constant is written in the sources.
    if name == "value" || !name.chars().any(char::is_lowercase) {
        return false;
    }
    let words: Vec<&str> = name.split('_').collect();
    !words.last().is_some_and(|last| ABOUT.contains(last))
        && words
            .iter()
            .any(|word| PRIVATE.contains(word) || PRIVATE.contains(&word.trim_end_matches('s')))
}

/// A method or a function whose answer is a number of things, or yes or no.
fn only_counts(name: &str) -> bool {
    ["len", "count", "contains"].contains(&name)
        || name.starts_with("is_")
        || name.starts_with("has_")
}

#[derive(Default)]
struct Values(BTreeSet<(usize, String)>);

impl Values {
    fn name(&mut self, line: usize, name: &str) {
        if is_private(name) {
            self.0.insert((line, name.to_owned()));
        }
    }

    fn arguments(&mut self, tokens: TokenStream) {
        let mut argument = Vec::new();
        for token in tokens {
            if matches!(&token, TokenTree::Punct(p) if p.as_char() == ',') {
                self.argument(&argument);
                argument.clear();
            } else {
                argument.push(token);
            }
        }
        self.argument(&argument);
    }

    fn argument(&mut self, tokens: &[TokenTree]) {
        let is = |token: &TokenTree, wanted: &[char]| matches!(token, TokenTree::Punct(p) if wanted.contains(&p.as_char()));
        // `field.name = value`; in `a == b` the first `=` is followed by another.
        let assigned = tokens
            .iter()
            .position(|token| !matches!(token, TokenTree::Ident(_)) && !is(token, &['.']))
            .filter(|at| *at > 0 && is(&tokens[*at], &['=']))
            .filter(|at| !tokens.get(at + 1).is_some_and(|next| is(next, &['='])));
        let mut value = tokens;
        if let Some(at) = assigned {
            if let TokenTree::Ident(field) = &tokens[at - 1] {
                self.name(field.span().start().line, &field.to_string());
            }
            value = &tokens[at + 1..];
        }
        if let Some((sigil, rest)) = value.split_first()
            && is(sigil, &['?', '%'])
        {
            value = rest;
        }
        let stream: TokenStream = value.iter().cloned().collect();
        if let Ok(expr) = syn::parse2::<Expr>(stream.clone())
            && !matches!(expr, Expr::Block(_))
        {
            self.visit_expr(&expr);
        } else if let [TokenTree::Group(fields)] = value
            && fields.delimiter() == Delimiter::Brace
        {
            self.arguments(fields.stream());
        } else {
            self.every_name(stream);
        }
    }

    /// `tokio::select!` has its own syntax: find `warn!(…)` among its tokens.
    fn logs_within(&mut self, tokens: TokenStream) {
        let tokens: Vec<TokenTree> = tokens.into_iter().collect();
        for (at, token) in tokens.iter().enumerate() {
            let TokenTree::Group(group) = token else {
                continue;
            };
            let is_log = matches!(tokens[..at], [.., TokenTree::Ident(ref name), TokenTree::Punct(ref mark)]
                if mark.as_char() == '!' && LOGS.iter().any(|log| name == log));
            if is_log {
                self.arguments(group.stream());
            } else {
                self.logs_within(group.stream());
            }
        }
    }

    /// Not an expression, `target: "x"` or half of a turbofish: any name in it may be printed.
    fn every_name(&mut self, tokens: TokenStream) {
        for token in tokens {
            match token {
                TokenTree::Ident(name) => self.name(name.span().start().line, &name.to_string()),
                TokenTree::Group(group) => self.every_name(group.stream()),
                TokenTree::Punct(_) | TokenTree::Literal(_) => {}
            }
        }
    }

    /// The names a format string prints: `{name}` and `{name:?}`.
    fn captures(&mut self, line: usize, text: &str) {
        for part in text.replace("{{", "").split('{').skip(1) {
            let name = part.split(['}', ':']).next().unwrap_or_default();
            self.name(line, name.trim());
        }
    }
}

impl<'a> Visit<'a> for Values {
    fn visit_expr(&mut self, expr: &'a Expr) {
        match expr {
            Expr::Path(path) => {
                if let Some(name) = last_name(expr) {
                    self.name(path.span().start().line, &name);
                }
            }
            // `token.symbol` is a symbol. `pair.0` is what `pair` is.
            Expr::Field(field) => match &field.member {
                syn::Member::Named(name) => {
                    self.name(name.span().start().line, &name.to_string());
                }
                syn::Member::Unnamed(_) => self.visit_expr(&field.base),
            },
            Expr::MethodCall(call) => {
                let method = call.method.to_string();
                if only_counts(&method) {
                    return;
                }
                // The keys of a map are not secrets.
                if method != "keys" {
                    self.name(call.method.span().start().line, &method);
                }
                self.visit_expr(&call.receiver);
                for argument in &call.args {
                    if let Expr::Lit(key) = argument
                        && let Lit::Str(key) = &key.lit
                    {
                        self.name(key.span().start().line, &key.value());
                    }
                    self.visit_expr(argument);
                }
            }
            Expr::Call(call) if last_name(&call.func).is_some_and(|f| only_counts(&f)) => {}
            // The condition is not printed, only what it chooses.
            Expr::If(choice) => {
                self.visit_block(&choice.then_branch);
                if let Some((_, otherwise)) = &choice.else_branch {
                    self.visit_expr(otherwise);
                }
            }
            Expr::Match(choice) => {
                for arm in &choice.arms {
                    self.visit_expr(&arm.body);
                }
            }
            Expr::Binary(e)
                if matches!(
                    e.op,
                    syn::BinOp::Eq(_)
                        | syn::BinOp::Ne(_)
                        | syn::BinOp::Lt(_)
                        | syn::BinOp::Le(_)
                        | syn::BinOp::Gt(_)
                        | syn::BinOp::Ge(_)
                ) => {}
            Expr::Lit(literal) => {
                if let Lit::Str(text) = &literal.lit {
                    self.captures(text.span().start().line, &text.value());
                }
            }
            _ => visit::visit_expr(self, expr),
        }
    }

    fn visit_macro(&mut self, mac: &'a syn::Macro) {
        self.arguments(mac.tokens.clone());
    }
}
