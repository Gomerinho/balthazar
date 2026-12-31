//! The SQL text an expression can have, read from the sources: a literal, a constant, a `format!` of
//! them, the branches of an `if` or a `match`, a function that returns one of these, and a parameter
//! of a private function, from its callers. An expression can have several texts: each is one the
//! program may run. Anything else is an error that says what hides the text.

use std::collections::HashMap;
use std::rc::Rc;

use syn::punctuated::Punctuated;
use syn::visit::Visit;
use syn::{Block, Expr, ExprLit, FnArg, Lit, Pat, Signature, Stmt, Token};

/// More texts than this and the statement is not worth following.
const MOST_TEXTS: usize = 200;
/// A constant naming a constant, a function calling a function.
const DEEPEST: usize = 12;

#[derive(Clone, PartialEq)]
pub struct Text {
    pub sql: String,
    /// `sql!` or `sql_any_member!` has already checked it.
    pub checked: bool,
}

type Texts = Result<Vec<Text>, String>;

#[derive(Clone, Copy)]
pub struct Function<'a> {
    pub file: usize,
    pub signature: &'a Signature,
    pub block: &'a Block,
    pub private: bool,
}

struct Call<'a> {
    file: usize,
    from: Option<Function<'a>>,
    arguments: Vec<&'a Expr>,
}

#[derive(Default)]
pub struct Index<'a> {
    constants: HashMap<String, Vec<(usize, &'a Expr)>>,
    functions: HashMap<String, Vec<Function<'a>>>,
    calls: HashMap<String, Vec<Call<'a>>>,
}

#[derive(Clone)]
pub struct Scope<'a> {
    pub file: usize,
    pub function: Option<Function<'a>>,
    /// What a followed call gives the parameters of `function`.
    given: Option<Rc<[Texts]>>,
}

impl<'a> Scope<'a> {
    pub fn new(file: usize, function: Option<Function<'a>>) -> Self {
        Self {
            file,
            function,
            given: None,
        }
    }
}

impl<'a> Index<'a> {
    pub fn constant(&mut self, file: usize, name: &syn::Ident, value: &'a Expr) {
        let values = self.constants.entry(name.to_string()).or_default();
        values.push((file, value));
    }

    pub fn function(&mut self, function: Function<'a>) {
        let name = function.signature.ident.to_string();
        self.functions.entry(name).or_default().push(function);
    }

    pub fn call(&mut self, scope: &Scope<'a>, call: &'a syn::ExprCall) {
        if let Some(name) = last_name(&call.func) {
            self.calls.entry(name).or_default().push(Call {
                file: scope.file,
                from: scope.function,
                arguments: call.args.iter().collect(),
            });
        }
    }

    /// The function `name` of `file`, or with no file the only one there is, methods left out.
    pub fn free_function(&self, name: &str, file: Option<usize>) -> Option<Function<'a>> {
        let mut found = self.functions.get(name)?.iter().filter(|function| {
            function.signature.receiver().is_none() && file.is_none_or(|file| function.file == file)
        });
        found.next().filter(|_| found.next().is_none()).copied()
    }

    /// Whether `file` has a function of its own under that name.
    pub fn defines(&self, file: usize, name: &str) -> bool {
        self.functions
            .get(name)
            .is_some_and(|found| found.iter().any(|function| function.file == file))
    }

    pub fn texts(&self, expr: &Expr, scope: &Scope<'a>) -> Texts {
        let mut texts = self.eval(expr, scope, 0)?;
        let mut kept: Vec<Text> = Vec::new();
        texts.retain(|text| {
            let new = !kept.contains(text);
            if new {
                kept.push(text.clone());
            }
            new
        });
        Ok(texts)
    }

    fn eval(&self, expr: &Expr, scope: &Scope<'a>, depth: usize) -> Texts {
        let hidden = || Err(source(expr));
        if depth > DEEPEST {
            return hidden();
        }
        match expr {
            Expr::Lit(ExprLit { lit, .. }) => match lit {
                Lit::Str(text) => Ok(vec![plain(text.value())]),
                Lit::Int(number) => Ok(vec![plain(number.base10_digits().to_owned())]),
                _ => hidden(),
            },
            Expr::Reference(e) => self.eval(&e.expr, scope, depth),
            Expr::Paren(e) => self.eval(&e.expr, scope, depth),
            Expr::Group(e) => self.eval(&e.expr, scope, depth),
            Expr::Block(e) => self.tail(&e.block, scope, depth),
            Expr::If(e) => {
                let Some((_, other)) = &e.else_branch else {
                    return hidden();
                };
                let mut texts = self.tail(&e.then_branch, scope, depth)?;
                texts.extend(self.eval(other, scope, depth)?);
                Ok(texts)
            }
            Expr::Match(e) => {
                let mut texts = Vec::new();
                for arm in &e.arms {
                    texts.extend(self.eval(&arm.body, scope, depth)?);
                }
                Ok(texts)
            }
            Expr::Macro(e) => self.written(&e.mac, scope, depth),
            Expr::Path(e) => {
                let Some(name) = e.path.segments.last().map(|s| s.ident.to_string()) else {
                    return hidden();
                };
                if e.path.segments.len() == 1
                    && let Some(texts) = self.local(&name, scope, depth)
                {
                    return texts;
                }
                let (file, value) = one(self.constants.get(&name), scope.file, |c| c.0)
                    .ok_or_else(|| source(expr))?;
                self.eval(value, &Scope::new(*file, None), depth + 1)
            }
            Expr::MethodCall(e) => {
                let name = e.method.to_string();
                if ["to_owned", "to_string", "as_str", "into", "clone"].contains(&name.as_str()) {
                    return self.eval(&e.receiver, scope, depth);
                }
                self.returned(&name, &[], true, scope, depth)
                    .unwrap_or_else(hidden)
            }
            Expr::Call(e) => {
                let Some(name) = last_name(&e.func) else {
                    return hidden();
                };
                let arguments: Vec<&Expr> = e.args.iter().collect();
                let from_string = matches!(&*e.func, Expr::Path(p)
                    if p.path.segments.first().is_some_and(|s| s.ident == "String"));
                match (name.as_str(), &arguments[..]) {
                    ("new", []) if from_string => Ok(vec![plain(String::new())]),
                    ("from", [text]) if from_string => self.eval(text, scope, depth),
                    // `db::values_list(rows, columns)`: one row stands for all.
                    ("values_list", [_, columns]) => {
                        let columns = self.eval(columns, scope, depth)?;
                        let columns = columns.first().and_then(|c| c.sql.parse().ok());
                        let numbers: Vec<String> = (1..=columns.unwrap_or(0_usize))
                            .map(|n| format!("?{n}"))
                            .collect();
                        Ok(vec![plain(format!("({})", numbers.join(",")))])
                    }
                    _ => self
                        .returned(&name, &arguments, false, scope, depth)
                        .unwrap_or_else(hidden),
                }
            }
            _ => hidden(),
        }
    }

    /// The last expression of a block.
    fn tail(&self, block: &Block, scope: &Scope<'a>, depth: usize) -> Texts {
        match block.stmts.last() {
            Some(Stmt::Expr(last, None)) => self.eval(last, scope, depth),
            Some(Stmt::Macro(last)) if last.semi_token.is_none() => {
                self.written(&last.mac, scope, depth)
            }
            _ => Err("a block without a value".into()),
        }
    }

    /// What a call to the function `name` returns, when there is one such function.
    fn returned(
        &self,
        name: &str,
        arguments: &[&Expr],
        method: bool,
        scope: &Scope<'a>,
        depth: usize,
    ) -> Option<Texts> {
        let candidates: Vec<Function<'a>> = self
            .functions
            .get(name)?
            .iter()
            .filter(|f| f.signature.receiver().is_some() == method)
            .copied()
            .collect();
        let function = *one(Some(&candidates), scope.file, |f| f.file)?;
        if returns_early(function.block) {
            return None;
        }
        let given: Vec<Texts> = arguments
            .iter()
            .map(|argument| self.eval(argument, scope, depth + 1))
            .collect();
        let inside = Scope {
            file: function.file,
            function: Some(function),
            given: Some(given.into()),
        };
        Some(self.tail(function.block, &inside, depth + 1))
    }

    /// A variable or a parameter of the function; `None` when it has neither of that name.
    fn local(&self, name: &str, scope: &Scope<'a>, depth: usize) -> Option<Texts> {
        let function = scope.function?;
        let mut bindings = Bindings {
            name,
            values: Vec::new(),
            other: false,
        };
        bindings.visit_block(function.block);
        if bindings.other {
            return Some(Err(name.to_owned()));
        }
        let parameter = function
            .signature
            .inputs
            .iter()
            .filter_map(|input| match input {
                FnArg::Typed(typed) => Some(&*typed.pat),
                FnArg::Receiver(_) => None,
            })
            .position(|pat| matches!(pat, Pat::Ident(p) if p.ident == name));
        if bindings.values.is_empty() && parameter.is_none() {
            return None;
        }
        let mut texts = Vec::new();
        if let Some(at) = parameter {
            match self.argument(function, at, scope, depth) {
                Ok(found) => texts.extend(found),
                Err(hidden) => return Some(Err(hidden)),
            }
        }
        // Several `let` of one name: any of them may be the one in reach.
        for value in bindings.values {
            match self.eval(value, scope, depth + 1) {
                Ok(found) => texts.extend(found),
                Err(hidden) => return Some(Err(hidden)),
            }
        }
        Some(Ok(texts))
    }

    /// The parameter `at` of `function`: from the call being followed, or from every caller when the
    /// function is private to its file.
    fn argument(
        &self,
        function: Function<'a>,
        at: usize,
        scope: &Scope<'a>,
        depth: usize,
    ) -> Texts {
        let name = &function.signature.ident;
        let hidden = || format!("the parameter {} of `{name}`", at + 1);
        if let Some(given) = &scope.given {
            return given.get(at).cloned().unwrap_or_else(|| Err(hidden()));
        }
        let mut texts = Vec::new();
        for call in self.calls.get(&name.to_string()).into_iter().flatten() {
            if call.file == function.file {
                let argument = call.arguments.get(at).ok_or_else(hidden)?;
                let from = Scope::new(call.file, call.from);
                texts.extend(self.eval(argument, &from, depth + 1)?);
            }
        }
        if function.private && !texts.is_empty() {
            Ok(texts)
        } else {
            Err(hidden())
        }
    }

    fn written(&self, mac: &syn::Macro, scope: &Scope<'a>, depth: usize) -> Texts {
        let name = mac.path.segments.last().map(|s| s.ident.to_string());
        let arguments = mac
            .parse_body_with(Punctuated::<Expr, Token![,]>::parse_terminated)
            .map_err(|e| e.to_string())?;
        match name.as_deref() {
            Some("sql" | "sql_any_member") => match arguments.first() {
                Some(Expr::Lit(ExprLit {
                    lit: Lit::Str(text),
                    ..
                })) => Ok(vec![Text {
                    sql: text.value(),
                    checked: true,
                }]),
                _ => Err("sql!".into()),
            },
            Some("concat") => {
                let mut texts = vec![String::new()];
                for argument in &arguments {
                    texts = product(&texts, &self.eval(argument, scope, depth)?)?;
                }
                Ok(texts.into_iter().map(plain).collect())
            }
            Some("format") => self.formatted(&arguments, scope, depth),
            _ => Err(format!("{}!", name.unwrap_or_default())),
        }
    }

    fn formatted(
        &self,
        arguments: &Punctuated<Expr, Token![,]>,
        scope: &Scope<'a>,
        depth: usize,
    ) -> Texts {
        let mut arguments = arguments.iter();
        let Some(Expr::Lit(ExprLit {
            lit: Lit::Str(template),
            ..
        })) = arguments.next()
        else {
            return Err("format!".into());
        };
        let mut positional = Vec::new();
        let mut named = HashMap::new();
        for argument in arguments {
            match argument {
                Expr::Assign(a) => _ = named.insert(source(&a.left), &*a.right),
                other => positional.push(other),
            }
        }

        let template = template.value();
        let mut rest = template.as_str();
        let mut texts = vec![String::new()];
        let mut next = 0;
        while let Some(at) = rest.find(['{', '}']) {
            let (before, from) = rest.split_at(at);
            append(&mut texts, before);
            let (brace, inside) = from.split_at(1);
            if let Some(after) = inside.strip_prefix(brace) {
                append(&mut texts, brace);
                rest = after;
                continue;
            }
            let (hole, after) = inside.split_once('}').ok_or("format!")?;
            rest = after;
            let found = if hole.is_empty() {
                next += 1;
                positional.get(next - 1).copied()
            } else if let Ok(number) = hole.parse::<usize>() {
                positional.get(number).copied()
            } else {
                named.get(hole).copied()
            };
            let found = if let Some(argument) = found {
                self.eval(argument, scope, depth)?
            } else {
                let name: Expr = syn::parse_str(hole).map_err(|_| format!("{{{hole}}}"))?;
                self.eval(&name, scope, depth)?
            };
            texts = product(&texts, &found)?;
        }
        append(&mut texts, rest);
        Ok(texts.into_iter().map(plain).collect())
    }
}

fn plain(sql: String) -> Text {
    Text {
        sql,
        checked: false,
    }
}

fn append(texts: &mut [String], more: &str) {
    for text in texts {
        text.push_str(more);
    }
}

fn product(texts: &[String], ends: &[Text]) -> Result<Vec<String>, String> {
    if texts.len() * ends.len() > MOST_TEXTS {
        return Err("too many variants".into());
    }
    Ok(texts
        .iter()
        .flat_map(|text| ends.iter().map(move |end| format!("{text}{}", end.sql)))
        .collect())
}

/// The one definition in `file`, or else the only one there is.
fn one<T>(found: Option<&Vec<T>>, file: usize, file_of: impl Fn(&T) -> usize) -> Option<&T> {
    let found = found?;
    let here: Vec<&T> = found.iter().filter(|d| file_of(d) == file).collect();
    match (&here[..], &found[..]) {
        ([only], _) => Some(only),
        ([], [only]) => Some(only),
        _ => None,
    }
}

pub fn last_name(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Path(e) => e.path.segments.last().map(|s| s.ident.to_string()),
        _ => None,
    }
}

pub fn source(tokens: &impl quote::ToTokens) -> String {
    let mut text = tokens.to_token_stream().to_string();
    if let Some((end, _)) = text.char_indices().nth(60) {
        text.truncate(end);
        text.push('…');
    }
    text
}

/// Every place of a function that gives `name` a value.
struct Bindings<'n, 'a> {
    name: &'n str,
    /// `let name = value`.
    values: Vec<&'a Expr>,
    /// A pattern, a loop, a closure, `let mut`: no one value to read.
    other: bool,
}

impl<'a> Visit<'a> for Bindings<'_, 'a> {
    fn visit_local(&mut self, local: &'a syn::Local) {
        let pat = match &local.pat {
            Pat::Type(typed) => &*typed.pat,
            pat => pat,
        };
        match (pat, &local.init) {
            (Pat::Ident(p), Some(init)) if p.mutability.is_none() && p.ident == self.name => {
                self.values.push(&init.expr);
                self.visit_expr(&init.expr);
            }
            _ => syn::visit::visit_local(self, local),
        }
    }

    fn visit_pat_ident(&mut self, pat: &'a syn::PatIdent) {
        self.other |= pat.ident == self.name;
    }

    // A constant of the function is in the index with the others.
    fn visit_item(&mut self, _: &'a syn::Item) {}
}

fn returns_early(block: &Block) -> bool {
    struct Returns(bool);
    impl<'a> Visit<'a> for Returns {
        fn visit_expr_return(&mut self, _: &'a syn::ExprReturn) {
            self.0 = true;
        }
        fn visit_expr_closure(&mut self, _: &'a syn::ExprClosure) {}
    }
    let mut returns = Returns(false);
    returns.visit_block(block);
    returns.0
}
