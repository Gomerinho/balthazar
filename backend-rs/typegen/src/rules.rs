//! `picsou-typegen rules <backend src>`: mistakes made here at least once, that clippy cannot express.
//! [`RULES`] lists them with what to do instead.
//!
//! `// allowed(rule): reason` on the line above lets one through. The reason says why this place is
//! right; an escape without one, or that no longer lets anything through, is an error too.
//!
//! It reads the syntax tree, with no types: a rule matches names. Code inside a macro is read when the
//! macro takes expressions, as `format!` and `join!` do, and not in `tokio::select!`, where only
//! `private-log` (`logs.rs`) looks.

use std::collections::BTreeMap;
use std::path::Path;

use quote::ToTokens;
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{Attribute, Block, Expr, ExprLit, Fields, Lit, Pat, Stmt, Token, Type};

use crate::sql;
use crate::statements::{Function, Index, Scope, last_name, source};

const INVENTED_ZERO: &str = "invented-zero";
const INVENTED_CURRENCY: &str = "invented-currency";
const LOCAL_DAY: &str = "local-day";
const SWALLOWED_DB_ERROR: &str = "swallowed-db-error";
const NETWORK_IN_TRANSACTION: &str = "network-in-transaction";
const CLIENT_FALLBACK: &str = "client-fallback";
const UNORDERED_ANSWER: &str = "unordered-answer";
const UNNAMED_ANSWER: &str = "unnamed-answer";
const UNCHECKED_SQL: &str = "unchecked-sql";
const ANY_MEMBER: &str = "any-member";
const PROVIDER_LABEL: &str = "provider-label";
const ROUTE_WITHOUT_AUTH: &str = "route-without-auth";
const PRIVATE_LOG: &str = "private-log";
const DECIMAL_PARSER: &str = "decimal-parser";

const RULES: [(&str, &str); 14] = [
    (
        INVENTED_ZERO,
        "an amount the bank did not give, or that cannot be read, becomes a plausible number: \
         keep the `Option`, or return the module's error",
    ),
    (
        INVENTED_CURRENCY,
        "an amount without a currency is taken for euros: return an error, or skip the line and say so",
    ),
    (
        LOCAL_DAY,
        "this is the day in UTC, the day before for whoever reads it after midnight: \
         `.with_timezone(&clock.zone())` first",
    ),
    (
        SWALLOWED_DB_ERROR,
        "a database error is taken for an absent row: write `.await?`, or log it and answer an error",
    ),
    (
        NETWORK_IN_TRANSACTION,
        "a transaction is open, and there is one writer: call the network before `begin()`, and use the \
         transaction rather than the pool",
    ),
    (
        CLIENT_FALLBACK,
        "the client that replaces this one has no timeout and follows redirects: return the error, or stop",
    ),
    (
        UNORDERED_ANSWER,
        "the order of this answer changes at each call: use a BTreeMap or a BTreeSet",
    ),
    (
        UNNAMED_ANSWER,
        "the frontend has no type for this answer: return a struct that derives Serialize, then `make types`",
    ),
    (
        UNCHECKED_SQL,
        "nothing checks this statement against the schema: write `sql!`, or put it together from constants \
         and literals only",
    ),
    (
        ANY_MEMBER,
        "it can reach the rows of every member: compare `member_id`, taken from `Auth`, in the WHERE \
         or ON of this very query, or say who checked whose row it is",
    ),
    (
        PROVIDER_LABEL,
        "`provider` is a label the user can edit: choose accounts by the prefix of `external_account_id`",
    ),
    (
        ROUTE_WITHOUT_AUTH,
        "nothing in it says who may call it: take `auth: Auth` and use its member, or `permit_all` the route \
         when anyone may",
    ),
    (
        PRIVATE_LOG,
        "a log holds no amount and no secret: say what happened without the value, or rename it when it is \
         neither",
    ),
    (
        DECIMAL_PARSER,
        "each reader of decimals ends up with its own idea of a blank, an exponent or a digit too many: call \
         `read_decimal::from_text` or `from_json`, once the format's own signs are taken off",
    ),
];

/// The one module that turns a text into a decimal.
const DECIMAL_READER: &str = "read_decimal.rs";

/// Where data comes from outside.
const OUTSIDE: [&str; 4] = ["connectors", "native_sidecars", "sync", "market"];

const AMOUNTS: [&str; 11] = [
    "amount",
    "balance",
    "quantity",
    "price",
    "value",
    "valuation",
    "rate",
    "fee",
    "fees",
    "cost",
    "total",
];

struct Finding {
    file: usize,
    line: usize,
    rule: &'static str,
    /// Which part is wrong, when the line does not show it.
    detail: String,
}

/// An `allowed` comment, and the line it speaks of.
struct Escape {
    line: usize,
    rule: String,
    target: usize,
    used: bool,
}

pub fn check(root: &Path) -> Result<(), String> {
    if let Some(broken) = sql::broken_schema() {
        return Err(broken);
    }
    let mut paths = Vec::new();
    crate::list(root, &mut paths).map_err(|e| format!("{}: {e}", root.display()))?;
    paths.sort();

    let mut errors = Vec::new();
    let mut escapes = Vec::new();
    let mut files = Vec::new();
    for path in &paths {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        files.push(syn::parse_file(&text).map_err(|e| format!("{}: {e}", path.display()))?);
        escapes.push(read_escapes(path, &text, &mut errors));
    }

    let mut reader = Reader::default();
    for (at, file) in files.iter().enumerate() {
        reader.file = at;
        reader.outside = paths[at]
            .strip_prefix(root)
            .is_ok_and(|p| OUTSIDE.iter().any(|folder| p.starts_with(folder)));
        reader.reads_decimals = paths[at]
            .strip_prefix(root)
            .is_ok_and(|p| p == Path::new(DECIMAL_READER));
        reader.visit_file(file);
    }
    statements(&mut reader);
    routes(&mut reader, &paths);

    let mut findings = reader.findings;
    findings.sort_by_key(|f| (f.file, f.line));
    for finding in &findings {
        let escape = escapes[finding.file]
            .iter_mut()
            .find(|e| e.target == finding.line && e.rule == finding.rule);
        if let Some(escape) = escape {
            escape.used = true;
            continue;
        }
        let advice = RULES
            .iter()
            .find(|(rule, _)| *rule == finding.rule)
            .map_or("", |(_, advice)| advice);
        errors.push(format!(
            "{}:{}: {}: {}{advice}",
            paths[finding.file].display(),
            finding.line,
            finding.rule,
            finding.detail,
        ));
    }
    for (path, escapes) in paths.iter().zip(&escapes) {
        for escape in escapes.iter().filter(|e| !e.used) {
            errors.push(format!(
                "{}:{}: `allowed({})` lets nothing through on line {}: remove it, or put it on the line above \
                 the one reported",
                path.display(),
                escape.line,
                escape.rule,
                escape.target
            ));
        }
    }
    if errors.is_empty() {
        return Ok(());
    }
    errors
        .push("When a place is right as it is: `// allowed(rule): why`, on the line above.".into());
    Err(errors.join("\n"))
}

fn read_escapes(path: &Path, text: &str, errors: &mut Vec<String>) -> Vec<Escape> {
    let lines: Vec<&str> = text.lines().map(str::trim_start).collect();
    let mut escapes = Vec::new();
    for (at, line) in lines.iter().enumerate() {
        let Some(rest) = line.strip_prefix("// allowed(") else {
            continue;
        };
        let place = format!("{}:{}", path.display(), at + 1);
        let Some((rule, reason)) = rest.split_once(')') else {
            errors.push(format!("{place}: write `// allowed(rule): reason`"));
            continue;
        };
        if !RULES.iter().any(|(known, _)| *known == rule) {
            errors.push(format!("{place}: there is no rule `{rule}`"));
            continue;
        }
        if reason
            .strip_prefix(':')
            .is_none_or(|reason| reason.trim().is_empty())
        {
            errors.push(format!(
                "{place}: `allowed({rule})` needs a reason: `// allowed({rule}): why this place is right`"
            ));
            continue;
        }
        // The reason may go on over several lines of comment.
        let code = lines[at..].iter().position(|line| !line.starts_with("//"));
        escapes.push(Escape {
            line: at + 1,
            rule: rule.to_owned(),
            target: at + code.unwrap_or(0) + 1,
            used: false,
        });
    }
    escapes
}

#[derive(Default)]
struct Reader<'a> {
    file: usize,
    outside: bool,
    reads_decimals: bool,
    function: Option<Function<'a>>,
    index: Index<'a>,
    /// The first argument of each `query`, `query_as` and `query_scalar`, and that name when no module
    /// comes before it.
    queries: Vec<(usize, &'a Expr, Scope<'a>, Option<String>)>,
    /// The literal of each `sql!` and `sql_any_member!`.
    checked: Vec<(usize, usize, String)>,
    /// Each call that registers a route or lets anonymous requests through.
    registered: Vec<(&'a syn::ExprMethodCall, Scope<'a>)>,
    findings: Vec<Finding>,
}

/// The rules on SQL, once every constant and function is known.
fn statements(reader: &mut Reader<'_>) {
    let mut found: BTreeMap<(usize, usize, &'static str), String> = BTreeMap::new();
    for (file, line, text) in &reader.checked {
        if chooses_by_provider(text) {
            found.insert((*file, *line, PROVIDER_LABEL), String::new());
        }
    }
    for (line, argument, scope, bare) in &reader.queries {
        // A module's own `query` is not the one of `db`.
        if bare
            .as_ref()
            .is_some_and(|name| reader.index.defines(scope.file, name))
        {
            continue;
        }
        let texts = match reader.index.texts(argument, scope) {
            Ok(texts) => texts,
            Err(hidden) => {
                let detail = format!("`{hidden}` is only known when it runs, and ");
                found.insert((scope.file, *line, UNCHECKED_SQL), detail);
                continue;
            }
        };
        for text in texts.iter().filter(|text| !text.checked) {
            if let Err(message) = sql::check(&text.sql) {
                reader.findings.push(Finding {
                    file: scope.file,
                    line: *line,
                    rule: "sql",
                    detail: format!("{message}\n    {}", text.sql),
                });
            }
            if let Some(table) = sql::unscoped(&text.sql) {
                found.insert((scope.file, *line, ANY_MEMBER), format!("`{table}`: "));
            }
            if chooses_by_provider(&text.sql) {
                found.insert((scope.file, *line, PROVIDER_LABEL), String::new());
            }
        }
    }
    for ((file, line, rule), detail) in found {
        reader.findings.push(Finding {
            file,
            line,
            rule,
            detail,
        });
    }
}

/// Every route `auth/layer.rs` keeps for a signed-in user takes `Auth`. That layer turns away an
/// anonymous request unless a `permit_all` matches, and whoever is not an admin under `/api/admin/`,
/// where the path says who may call; a GET outside its `is_backend_path` reaches the handler.
fn routes(reader: &mut Reader<'_>, paths: &[std::path::PathBuf]) {
    let mut permits = Vec::new();
    let mut handlers = Vec::new();
    let mut findings = Vec::new();
    for (call, scope) in &reader.registered {
        let name = call.method.to_string();
        let arguments: Vec<&Expr> = call.args.iter().collect();
        let (method, path, handler) = match (name.as_str(), &arguments[..]) {
            ("permit_all", [method, path]) => (source(method), path, None),
            ("route", [method, path, handler]) => (source(method), path, Some(handler)),
            (_, [path, handler]) => (name.to_uppercase(), path, Some(handler)),
            _ => continue,
        };
        let method = method
            .rsplit(|c: char| !c.is_alphanumeric())
            .find(|word| !word.is_empty())
            .unwrap_or_default()
            .to_owned();
        let line = call.method.span().start().line;
        let mut report = |detail| {
            findings.push(Finding {
                file: scope.file,
                line,
                rule: ROUTE_WITHOUT_AUTH,
                detail,
            });
        };
        // `hook::PATH` is the constant of that module.
        let of_module = module_of(paths, scope.file, path).map(|file| Scope::new(file, None));
        let path = reader
            .index
            .texts(path, of_module.as_ref().unwrap_or(scope));
        match (path, handler) {
            (Err(hidden), _) => report(format!(
                "the path `{hidden}` is only known when it runs, and "
            )),
            (Ok(texts), None) => {
                permits.extend(texts.into_iter().map(|text| (method.clone(), text.sql)));
            }
            (Ok(texts), Some(handler)) => {
                handlers.extend(
                    texts
                        .into_iter()
                        .map(|text| (method.clone(), text.sql, *handler, scope.file, line)),
                );
            }
        }
    }
    for (method, path, handler, file, line) in handlers {
        let open = permits.iter().any(|(permitted, pattern)| {
            (permitted == "None" || *permitted == method) && permits_path(pattern, &path)
        });
        if open || permits_path("/api/admin/**", &path) {
            continue;
        }
        let detail = match handler_of(&reader.index, paths, file, handler) {
            Some(function) if takes_auth(function.signature) => continue,
            Some(_) => format!("{method} {path}: "),
            None => format!(
                "{method} {path}: `{}` is not a function found here, and ",
                source(handler)
            ),
        };
        findings.push(Finding {
            file,
            line,
            rule: ROUTE_WITHOUT_AUTH,
            detail,
        });
    }
    reader.findings.extend(findings);
}

/// `pattern_matches` of `http/routes.rs`, for the path of a route: its `{id}` is any one segment.
fn permits_path(pattern: &str, path: &str) -> bool {
    let mut path = path.split('/');
    for expected in pattern.split('/') {
        match (expected, path.next()) {
            ("**", _) => return true,
            ("*", Some(_)) => {}
            (expected, Some(segment)) if expected == segment => {}
            _ => return false,
        }
    }
    path.next().is_none()
}

/// The function a route names: `add`, `hook::add`, or either with layers.
fn handler_of<'a>(
    index: &Index<'a>,
    paths: &[std::path::PathBuf],
    file: usize,
    handler: &Expr,
) -> Option<Function<'a>> {
    let handler = *chain(handler).last()?;
    let name = last_name(handler)?;
    match module_of(paths, file, handler) {
        Some(module) => index.free_function(&name, Some(module)),
        None if matches!(handler, Expr::Path(p) if p.path.segments.len() == 1) => index
            .free_function(&name, Some(file))
            .or_else(|| index.free_function(&name, None)),
        None => None,
    }
}

/// The file of `module::name`, next to `file`.
fn module_of(paths: &[std::path::PathBuf], file: usize, name: &Expr) -> Option<usize> {
    let Expr::Path(name) = name else {
        return None;
    };
    let mut names: Vec<String> = name
        .path
        .segments
        .iter()
        .map(|s| s.ident.to_string())
        .collect();
    names.pop();
    if names.is_empty() {
        return None;
    }
    let mut module = paths[file].parent()?.to_path_buf();
    module.extend(names);
    let files = [module.with_extension("rs"), module.join("mod.rs")];
    paths.iter().position(|path| files.contains(path))
}

/// `Option<Auth>` does not count: it lets an anonymous request in.
fn takes_auth(signature: &syn::Signature) -> bool {
    signature.inputs.iter().any(|input| {
        matches!(input, syn::FnArg::Typed(typed) if matches!(&*typed.ty, Type::Path(path)
            if path.path.segments.last().is_some_and(|s| s.ident == "Auth")))
    })
}

/// Whether a condition of `sql` on the table `account` compares `provider`.
fn chooses_by_provider(sql: &str) -> bool {
    let tokens = sql::tokens(sql);
    let reads_accounts = tokens
        .windows(2)
        .any(|pair| ["from", "join", "update"].contains(&pair[0].as_str()) && pair[1] == "account");
    let Some(condition) = tokens.iter().position(|token| token == "where") else {
        return false;
    };
    reads_accounts
        && tokens[condition..].windows(2).any(|pair| {
            pair[0] == "provider"
                && ["=", "<", "!", "in", "not", "like", "is"].contains(&pair[1].as_str())
        })
}

impl<'a> Reader<'a> {
    fn report(&mut self, at: &impl Spanned, rule: &'static str) {
        self.findings.push(Finding {
            file: self.file,
            line: at.span().start().line,
            rule,
            detail: String::new(),
        });
    }

    fn parses_decimal(&mut self, at: &impl Spanned) {
        if !self.reads_decimals {
            self.report(at, DECIMAL_PARSER);
        }
    }

    fn inside(&mut self, function: Function<'a>, visit: impl FnOnce(&mut Self)) {
        self.index.function(function);
        let outer = self.function.replace(function);
        visit(self);
        self.function = outer;
    }

    fn answer(&mut self, signature: &'a syn::Signature) {
        if let syn::ReturnType::Type(_, answer) = &signature.output
            && names_json_value(answer)
        {
            self.report(&signature.ident, UNNAMED_ANSWER);
        }
    }

    fn serialized(&mut self, attributes: &[Attribute], fields: &'a Fields) {
        if !derives_serialize(attributes) {
            return;
        }
        for field in fields {
            let skipped = field.attrs.iter().any(|a| {
                a.path().is_ident("serde") && {
                    let text = a.to_token_stream().to_string();
                    text.contains("skip") && !text.contains("skip_serializing_if")
                }
            });
            if !skipped && (mentions(&field.ty, "HashMap") || mentions(&field.ty, "HashSet")) {
                self.report(&field.ty, UNORDERED_ANSWER);
            }
        }
    }
}

impl<'a> Visit<'a> for Reader<'a> {
    fn visit_item_fn(&mut self, item: &'a syn::ItemFn) {
        self.answer(&item.sig);
        let function = Function {
            file: self.file,
            signature: &item.sig,
            block: &item.block,
            private: matches!(item.vis, syn::Visibility::Inherited),
        };
        self.inside(function, |reader| visit::visit_item_fn(reader, item));
    }

    fn visit_impl_item_fn(&mut self, item: &'a syn::ImplItemFn) {
        self.answer(&item.sig);
        let function = Function {
            file: self.file,
            signature: &item.sig,
            block: &item.block,
            // A trait makes its functions public whatever they say.
            private: false,
        };
        self.inside(function, |reader| visit::visit_impl_item_fn(reader, item));
    }

    fn visit_item_const(&mut self, item: &'a syn::ItemConst) {
        self.index.constant(self.file, &item.ident, &item.expr);
        visit::visit_item_const(self, item);
    }

    fn visit_impl_item_const(&mut self, item: &'a syn::ImplItemConst) {
        self.index.constant(self.file, &item.ident, &item.expr);
        visit::visit_impl_item_const(self, item);
    }

    fn visit_item_struct(&mut self, item: &'a syn::ItemStruct) {
        self.serialized(&item.attrs, &item.fields);
    }

    fn visit_item_enum(&mut self, item: &'a syn::ItemEnum) {
        for variant in &item.variants {
            self.serialized(&item.attrs, &variant.fields);
        }
    }

    fn visit_block(&mut self, block: &'a Block) {
        for (at, stmt) in block.stmts.iter().enumerate() {
            let Some(name) = opened_transaction(stmt) else {
                continue;
            };
            let mut inside = InTransaction {
                name,
                lines: Vec::new(),
            };
            inside.statements(&block.stmts[at + 1..]);
            for line in inside.lines {
                self.findings.push(Finding {
                    file: self.file,
                    line,
                    rule: NETWORK_IN_TRANSACTION,
                    detail: String::new(),
                });
            }
        }
        visit::visit_block(self, block);
    }

    fn visit_local(&mut self, local: &'a syn::Local) {
        if let (Pat::Type(typed), Some(init)) = (&local.pat, &local.init)
            && mentions(&typed.ty, "Decimal")
            && let Some(parse) = chain(&init.expr).into_iter().find_map(|link| match link {
                Expr::MethodCall(c) if c.method == "parse" && c.turbofish.is_none() => Some(c),
                _ => None,
            })
        {
            self.parses_decimal(&parse.method);
        }
        visit::visit_local(self, local);
    }

    fn visit_expr_path(&mut self, path: &'a syn::ExprPath) {
        let names: Vec<String> = path
            .path
            .segments
            .iter()
            .map(|s| s.ident.to_string())
            .collect();
        if let [.., of, name] = &names[..]
            && of == "Decimal"
            && (name.starts_with("from_str") || name.starts_with("from_scientific"))
        {
            self.parses_decimal(&path.path.segments.last());
        }
        visit::visit_expr_path(self, path);
    }

    fn visit_expr_call(&mut self, call: &'a syn::ExprCall) {
        let scope = Scope::new(self.file, self.function);
        self.index.call(&scope, call);
        let queries = ["query", "query_as", "query_scalar"];
        if let (Some(name), Some(first)) = (last_name(&call.func), call.args.first())
            && queries.contains(&name.as_str())
            && let Expr::Path(path) = &*call.func
        {
            let line = path.path.segments.last().span().start().line;
            let bare = (path.path.segments.len() == 1).then_some(name);
            self.queries.push((line, first, scope, bare));
        }
        visit::visit_expr_call(self, call);
    }

    fn visit_expr_method_call(&mut self, call: &'a syn::ExprMethodCall) {
        let method = call.method.to_string();
        if method == "parse"
            && call
                .turbofish
                .as_ref()
                .is_some_and(|t| mentions(t, "Decimal"))
        {
            self.parses_decimal(&call.method);
        }
        let registers = [
            "permit_all",
            "route",
            "get",
            "post",
            "put",
            "patch",
            "delete",
        ];
        if registers.contains(&method.as_str())
            && let Some(function) = self.function
            && function
                .signature
                .inputs
                .iter()
                .any(|input| mentions(input, "Routes"))
        {
            let scope = Scope::new(self.file, self.function);
            self.registered.push((call, scope));
        }
        let argument = call.args.first();
        let default = match method.as_str() {
            "unwrap_or" | "map_or" => argument.is_some_and(is_zero_or_one),
            "unwrap_or_default" => subjects(&call.receiver).iter().any(|name| is_amount(name)),
            _ => false,
        };
        if self.outside && default && !is_lookup(&call.receiver) {
            self.report(&call.method, INVENTED_ZERO);
        }
        if self.outside
            && ["unwrap_or", "unwrap_or_else", "map_or", "map_or_else"].contains(&method.as_str())
            && argument.is_some_and(is_euro)
        {
            self.report(&call.method, INVENTED_CURRENCY);
        }
        if ["date_naive", "naive_utc"].contains(&method.as_str())
            && !chain(&call.receiver).iter().any(|e| match e {
                Expr::MethodCall(c) => c.method == "with_timezone",
                e => last_name(e).is_some_and(|name| name.contains("local")),
            })
        {
            self.report(&call.method, LOCAL_DAY);
        }
        if ["ok", "unwrap_or", "unwrap_or_default", "unwrap_or_else"].contains(&method.as_str()) {
            if awaits_database(&call.receiver) {
                self.report(&call.method, SWALLOWED_DB_ERROR);
            }
            if builds_client(&call.receiver) {
                self.report(&call.method, CLIENT_FALLBACK);
            }
        }
        visit::visit_expr_method_call(self, call);
    }

    fn visit_macro(&mut self, mac: &'a syn::Macro) {
        for (line, value) in crate::logs::printed(mac) {
            self.findings.push(Finding {
                file: self.file,
                line,
                rule: PRIVATE_LOG,
                detail: format!("`{value}`: "),
            });
        }
        let name = mac.path.segments.last().map(|s| s.ident.to_string());
        if matches!(name.as_deref(), Some("sql" | "sql_any_member")) {
            if let Ok(text) = mac.parse_body::<syn::LitStr>() {
                let line = mac.path.span().start().line;
                self.checked.push((self.file, line, text.value()));
            }
            return;
        }
        // The nodes of a macro live as long as the program: it reads the sources once and ends.
        if let Ok(list) = mac.parse_body_with(Punctuated::<Expr, Token![,]>::parse_terminated) {
            for expr in &*Box::leak(Box::new(list)) {
                self.visit_expr(expr);
            }
        } else if let Ok(stmts) = mac.parse_body_with(Block::parse_within) {
            for stmt in &*Box::leak(Box::new(stmts)) {
                self.visit_stmt(stmt);
            }
        }
    }
}

/// `expr`, then what it is called on, down to the start of the chain.
fn chain(expr: &Expr) -> Vec<&Expr> {
    let mut links = vec![expr];
    let mut at = expr;
    loop {
        at = match at {
            Expr::MethodCall(e) => &e.receiver,
            Expr::Await(e) => &e.base,
            Expr::Try(e) => &e.expr,
            Expr::Field(e) => &e.base,
            Expr::Paren(e) => &e.expr,
            Expr::Reference(e) => &e.expr,
            Expr::Unary(e) => &e.expr,
            _ => return links,
        };
        links.push(at);
    }
}

fn is_zero_or_one(expr: &Expr) -> bool {
    match expr {
        Expr::Path(e) => {
            let names: Vec<String> = e
                .path
                .segments
                .iter()
                .map(|s| s.ident.to_string())
                .collect();
            let of_decimal = names.len() == 1 || names[names.len() - 2] == "Decimal";
            of_decimal && ["ZERO", "ONE"].contains(&names[names.len() - 1].as_str())
        }
        Expr::Macro(e) => {
            let number = e.mac.tokens.to_string();
            e.mac.path.segments.last().is_some_and(|s| s.ident == "dec")
                && ["0", "1", "0.0", "1.0"].contains(&number.as_str())
        }
        _ => false,
    }
}

/// A map read by key: nothing there yet is zero.
fn is_lookup(receiver: &Expr) -> bool {
    match receiver {
        Expr::MethodCall(e) if e.method == "copied" || e.method == "cloned" => {
            is_lookup(&e.receiver)
        }
        Expr::MethodCall(e) => e.method == "get" || e.method == "remove",
        _ => false,
    }
}

/// The names that say what a value is: its field, its variable, the functions it went through.
fn subjects(expr: &Expr) -> Vec<String> {
    match expr {
        Expr::MethodCall(e) => {
            let mut names = subjects(&e.receiver);
            names.push(e.method.to_string());
            names.extend(e.args.iter().filter_map(|argument| match argument {
                Expr::Lit(ExprLit {
                    lit: Lit::Str(key), ..
                }) => Some(key.value()),
                _ => None,
            }));
            names
        }
        Expr::Call(e) => e.args.iter().flat_map(subjects).collect(),
        Expr::Field(e) => vec![e.member.to_token_stream().to_string()],
        // `value` alone names any variable, a text as well as an amount.
        Expr::Path(_) => last_name(expr)
            .filter(|name| name != "value")
            .into_iter()
            .collect(),
        Expr::Await(e) => subjects(&e.base),
        Expr::Try(e) => subjects(&e.expr),
        Expr::Paren(e) => subjects(&e.expr),
        Expr::Reference(e) => subjects(&e.expr),
        _ => Vec::new(),
    }
}

fn is_amount(name: &str) -> bool {
    let mut spaced = String::new();
    for c in name.chars() {
        if c.is_uppercase() {
            spaced.push('_');
        }
        spaced.extend(c.to_lowercase());
    }
    let words: Vec<&str> = spaced.split('_').collect();
    !words.contains(&"count") && words.iter().any(|word| AMOUNTS.contains(word))
}

fn is_euro(expr: &Expr) -> bool {
    match expr {
        Expr::Closure(e) => is_euro(&e.body),
        Expr::Lit(ExprLit {
            lit: Lit::Str(text),
            ..
        }) => text.value() == "EUR",
        Expr::MethodCall(e) => is_euro(&e.receiver),
        Expr::Call(e) => e.args.first().is_some_and(is_euro),
        Expr::Path(_) => last_name(expr).is_some_and(|name| name == "EUR"),
        _ => false,
    }
}

/// Whether `expr` is the result of an awaited query, or of a function given the database, with no `?`
/// after it.
fn awaits_database(expr: &Expr) -> bool {
    let links = chain(expr);
    let Some(awaited) = links.iter().position(|e| matches!(e, Expr::Await(_))) else {
        return false;
    };
    if links[..awaited].iter().any(|e| matches!(e, Expr::Try(_))) {
        return false;
    }
    let is_database = |argument: &Expr| {
        let text = argument.to_token_stream().to_string().replace(' ', "");
        let text = text.trim_start_matches(['&', '*']);
        let text = text.strip_prefix("mut").unwrap_or(text);
        let text = text.trim_start_matches('*');
        ["db", "conn", "tx"].contains(&text)
            || text.rsplit('.').next() == Some("db")
            || text.contains(".db.pool_handle()")
    };
    links[awaited..].iter().any(|e| match e {
        Expr::MethodCall(c) => {
            let name = c.method.to_string();
            name.starts_with("fetch_") && c.args.len() == 1
                || name == "execute"
                || c.args.iter().any(is_database)
        }
        Expr::Call(c) => c.args.iter().any(is_database),
        _ => false,
    })
}

fn builds_client(expr: &Expr) -> bool {
    let links = chain(expr);
    let built = links
        .iter()
        .any(|e| matches!(e, Expr::MethodCall(c) if c.method == "build" && c.args.is_empty()));
    let of_client = links.iter().any(|e| match e {
        Expr::MethodCall(c) => ["timeout", "redirect", "user_agent", "cookie_provider"]
            .iter()
            .any(|name| c.method == name),
        Expr::Call(c) => c.func.to_token_stream().to_string().contains("Client"),
        _ => false,
    });
    built && of_client
}

fn derives_serialize(attributes: &[Attribute]) -> bool {
    attributes
        .iter()
        .any(|a| a.path().is_ident("derive") && mentions(a, "Serialize"))
}

fn mentions(tokens: &impl ToTokens, name: &str) -> bool {
    tokens
        .to_token_stream()
        .to_string()
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .any(|word| word == name)
}

/// `Json<Value>`, alone or inside a `Result` or a tuple.
fn names_json_value(answer: &Type) -> bool {
    struct Json(bool);
    impl<'a> Visit<'a> for Json {
        fn visit_path_segment(&mut self, segment: &'a syn::PathSegment) {
            if segment.ident.to_string().ends_with("Json")
                && let syn::PathArguments::AngleBracketed(arguments) = &segment.arguments
                && let Some(syn::GenericArgument::Type(Type::Path(inner))) = arguments.args.first()
                && inner
                    .path
                    .segments
                    .last()
                    .is_some_and(|s| s.ident == "Value")
            {
                self.0 = true;
            }
            visit::visit_path_segment(self, segment);
        }
    }
    let mut json = Json(false);
    json.visit_type(answer);
    json.0
}

/// The name `let mut name = db.begin().await?` gives a transaction.
fn opened_transaction(stmt: &Stmt) -> Option<&syn::Ident> {
    let Stmt::Local(local) = stmt else {
        return None;
    };
    let Pat::Ident(name) = &local.pat else {
        return None;
    };
    let init = chain(&local.init.as_ref()?.expr);
    init.iter()
        .any(|e| matches!(e, Expr::MethodCall(c) if c.method == "begin" && c.args.is_empty()))
        .then_some(&name.ident)
}

/// What runs until the transaction `name` ends.
struct InTransaction<'n> {
    name: &'n syn::Ident,
    lines: Vec<usize>,
}

impl InTransaction<'_> {
    fn statements(&mut self, stmts: &[Stmt]) {
        for stmt in stmts {
            self.visit_stmt(stmt);
            let mut ends = Ends {
                name: self.name,
                found: false,
            };
            ends.visit_stmt(stmt);
            if ends.found {
                return;
            }
        }
    }
}

impl<'a> Visit<'a> for InTransaction<'_> {
    fn visit_block(&mut self, block: &'a Block) {
        self.statements(&block.stmts);
    }

    fn visit_expr_method_call(&mut self, call: &'a syn::ExprMethodCall) {
        if call.method == "send" && call.args.is_empty() {
            self.lines.push(call.method.span().start().line);
        }
        if call.method == "begin" {
            return;
        }
        visit::visit_expr_method_call(self, call);
    }

    fn visit_expr_field(&mut self, field: &'a syn::ExprField) {
        let of = last_name(&field.base);
        if matches!(&field.member, syn::Member::Named(name) if name == "db")
            && matches!(of.as_deref(), Some("state" | "self"))
        {
            self.lines.push(field.member.span().start().line);
        }
        visit::visit_expr_field(self, field);
    }
}

/// Finds `name.commit()`, `name.rollback()` or `drop(name)` in a statement, outside its blocks: those
/// may not run.
struct Ends<'n> {
    name: &'n syn::Ident,
    found: bool,
}

impl<'a> Visit<'a> for Ends<'_> {
    fn visit_block(&mut self, _: &'a Block) {}

    fn visit_expr_method_call(&mut self, call: &'a syn::ExprMethodCall) {
        self.found |= (call.method == "commit" || call.method == "rollback")
            && last_name(&call.receiver).is_some_and(|name| self.name == name.as_str());
        visit::visit_expr_method_call(self, call);
    }

    fn visit_expr_call(&mut self, call: &'a syn::ExprCall) {
        self.found |= last_name(&call.func).is_some_and(|name| name == "drop")
            && call
                .args
                .first()
                .is_some_and(|argument| self.name == source(argument).as_str());
        visit::visit_expr_call(self, call);
    }
}
