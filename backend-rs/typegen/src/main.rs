//! Writes `frontend/src/types/api.gen.ts`: a TypeScript type for each Rust type the backend
//! serializes, and for each body or query a handler takes. It reads the sources, so the backend does not have to compile.
//!
//! `picsou-typegen <backend src> <output> [--check]`
//!
//! It also holds the check of the backend's layers (`layers.rs`) and the rules clippy cannot express
//! (`rules.rs`), which read the same sources.

mod layers;
mod logs;
mod rules;
#[path = "../../macros/src/sql.rs"]
mod sql;
mod statements;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use quote::ToTokens;
use syn::punctuated::Punctuated;
use syn::{Attribute, Fields, GenericArgument, Item, Meta, PathArguments, Token, Type, UseTree};

/// Types of banks, files and storage: nothing the frontend receives.
const INTERNAL: [&str; 2] = ["native_sidecars", "db"];

/// Module names that say nothing about the type.
const VAGUE: [&str; 6] = ["api", "dto", "response", "model", "sync", "service"];

const HEADER: &str = "// Written by `make types` from the Rust sources. Never edit it: change the Rust type.\n\
    // An absent value is an absent field (`field?: T`) unless the type says `T | null`.\n\
    // In a request, both mean the same.\n";

type Module = Vec<String>;

#[derive(Clone)]
enum Shape {
    Struct(syn::ItemStruct),
    Enum(syn::ItemEnum),
    /// `string_enum!`, or a hand-written `impl Serialize` this file knows.
    Written(String),
    Alias(Box<Type>),
}

struct Def {
    module: Module,
    name: String,
    serialized: bool,
    deserialized: bool,
    shape: Shape,
}

#[derive(Default)]
struct Sources {
    defs: Vec<Def>,
    by_name: HashMap<String, Vec<usize>>,
    /// (module, local name) to the full path a `use` gives it.
    uses: HashMap<(Module, String), Module>,
    /// The `T` of each `Json<T>` or `Query<T>` a function takes.
    requests: Vec<(Module, String, Type)>,
}

#[expect(
    clippy::print_stderr,
    reason = "a command-line tool: what it prints is its answer"
)]
fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let checked = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["layers", root, table] => Some(layers::check(Path::new(root), Path::new(table))),
        ["rules", root] => Some(rules::check(Path::new(root))),
        _ => None,
    };
    if let Some(checked) = checked {
        return match checked {
            Ok(()) => ExitCode::SUCCESS,
            Err(errors) => {
                eprintln!("{errors}");
                ExitCode::FAILURE
            }
        };
    }
    let (Some(root), Some(output)) = (args.first(), args.get(1)) else {
        eprintln!("usage: picsou-typegen <backend src> <output> [--check]");
        return ExitCode::FAILURE;
    };
    let text = match generate(Path::new(root)) {
        Ok(text) => text,
        Err(errors) => {
            eprintln!("{errors}");
            return ExitCode::FAILURE;
        }
    };
    let current = std::fs::read_to_string(output).unwrap_or_default();
    if current == text {
        return ExitCode::SUCCESS;
    }
    if args.iter().any(|a| a == "--check") {
        eprintln!("{output} is older than the Rust types: run `make types`");
        return ExitCode::FAILURE;
    }
    match std::fs::write(output, text) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{output}: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Where `sql.rs` finds the schema.
#[expect(
    clippy::unnecessary_wraps,
    reason = "`sql.rs` calls the one of the macro too, which can fail"
)]
fn source_dir() -> Result<PathBuf, String> {
    Ok(Path::new(env!("CARGO_MANIFEST_DIR")).join("../src"))
}

fn generate(root: &Path) -> Result<String, String> {
    let mut sources = Sources::default();
    let mut files = Vec::new();
    list(root, &mut files).map_err(|e| format!("{}: {e}", root.display()))?;
    files.sort();
    for file in files {
        let text =
            std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        let parsed = syn::parse_file(&text).map_err(|e| format!("{}: {e}", file.display()))?;
        collect(&mut sources, &module_of(root, &file), parsed.items);
    }
    for (i, def) in sources.defs.iter().enumerate() {
        sources.by_name.entry(def.name.clone()).or_default().push(i);
    }
    Generator::new(&sources).run()
}

fn list(dir: &Path, files: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            list(&path, files)?;
        } else if path.extension().is_some_and(|e| e == "rs") {
            files.push(path);
        }
    }
    Ok(())
}

fn module_of(root: &Path, file: &Path) -> Module {
    let relative = file.strip_prefix(root).unwrap_or(file).with_extension("");
    let mut module: Module = relative
        .iter()
        .map(|part| part.to_string_lossy().into_owned())
        .collect();
    if module
        .last()
        .is_some_and(|m| m == "mod" || m == "lib" || m == "main")
    {
        module.pop();
    }
    module
}

fn collect(sources: &mut Sources, module: &Module, items: Vec<Item>) {
    let mut by_hand = BTreeSet::new();
    let mut read_by_hand = BTreeSet::new();
    let mut found = Vec::new();
    for item in items {
        match item {
            Item::Struct(s) => {
                let serialized = derives(&s.attrs);
                found.push((s.ident.to_string(), serialized, Shape::Struct(s)));
            }
            Item::Enum(e) => {
                let serialized = derives(&e.attrs);
                found.push((e.ident.to_string(), serialized, Shape::Enum(e)));
            }
            Item::Type(t) => found.push((t.ident.to_string(), (false, false), Shape::Alias(t.ty))),
            Item::Impl(i) => {
                let name = i.trait_.as_ref().and_then(|(_, path, _)| last(path));
                if let Type::Path(p) = &*i.self_ty {
                    match name.as_deref() {
                        Some("Serialize") => by_hand.extend(last(&p.path)),
                        Some("Deserialize") => read_by_hand.extend(last(&p.path)),
                        _ => {}
                    }
                }
            }
            Item::Macro(m) if last(&m.mac.path).is_some_and(|s| s == "string_enum") => {
                if let Some((name, union)) = string_enum(&m.mac.tokens.to_string()) {
                    found.push((name, (true, true), Shape::Written(union)));
                }
            }
            Item::Fn(f) => {
                for input in &f.sig.inputs {
                    let syn::FnArg::Typed(input) = input else {
                        continue;
                    };
                    if let Some(body) = extracted(&input.ty) {
                        let place = f.sig.ident.to_string();
                        sources.requests.push((module.clone(), place, body.clone()));
                    }
                }
            }
            Item::Mod(m) => {
                if let Some((_, items)) = m.content {
                    let mut inner = module.clone();
                    inner.push(m.ident.to_string());
                    collect(sources, &inner, items);
                }
            }
            Item::Use(u) => record_use(sources, module, Vec::new(), &u.tree),
            _ => {}
        }
    }
    for (name, (serialized, deserialized), shape) in found {
        let shape = match name.as_str() {
            _ if !by_hand.contains(&name) && (serialized || !read_by_hand.contains(&name)) => shape,
            "JavaDouble" => Shape::Written("number".into()),
            "Integrations" => Shape::Written("Record<string, boolean>".into()),
            _ => Shape::Written("unknown".into()),
        };
        sources.defs.push(Def {
            module: module.clone(),
            serialized: serialized || by_hand.contains(&name),
            deserialized: deserialized || read_by_hand.contains(&name),
            name,
            shape,
        });
    }
}

/// `#[doc = "..."] Name { Variant = "TEXT", ... }`: the texts are what is serialized.
fn string_enum(tokens: &str) -> Option<(String, String)> {
    let (head, body) = tokens.rsplit_once('{')?;
    let name = head.split_whitespace().last()?.to_owned();
    let texts: Vec<String> = body
        .split('"')
        .skip(1)
        .step_by(2)
        .map(|text| format!("'{text}'"))
        .collect();
    Some((name, texts.join(" | ")))
}

fn record_use(sources: &mut Sources, module: &Module, mut prefix: Module, tree: &UseTree) {
    match tree {
        UseTree::Path(p) => {
            prefix.push(p.ident.to_string());
            record_use(sources, module, prefix, &p.tree);
        }
        UseTree::Group(g) => {
            for tree in &g.items {
                record_use(sources, module, prefix.clone(), tree);
            }
        }
        UseTree::Name(n) => {
            let name = n.ident.to_string();
            if name != "self" {
                prefix.push(name.clone());
            }
            let local = prefix.last().cloned().unwrap_or(name);
            let full = absolute(module, &prefix);
            sources.uses.insert((module.clone(), local), full);
        }
        UseTree::Rename(r) => {
            prefix.push(r.ident.to_string());
            let full = absolute(module, &prefix);
            let local = r.rename.to_string();
            sources.uses.insert((module.clone(), local), full);
        }
        UseTree::Glob(_) => {}
    }
}

fn absolute(module: &Module, path: &[String]) -> Module {
    let mut full = module.clone();
    let mut rest = path;
    match path.first().map(String::as_str) {
        Some("crate") => {
            full.clear();
            rest = &path[1..];
        }
        Some("self") => rest = &path[1..],
        _ => {}
    }
    while rest.first().is_some_and(|s| s == "super") {
        full.pop();
        rest = &rest[1..];
    }
    full.extend(rest.iter().cloned());
    full
}

fn last(path: &syn::Path) -> Option<String> {
    path.segments.last().map(|s| s.ident.to_string())
}

/// Whether it derives `Serialize`, and `Deserialize`.
fn derives(attrs: &[Attribute]) -> (bool, bool) {
    let names: Vec<String> = attrs
        .iter()
        .filter(|attr| attr.path().is_ident("derive"))
        .filter_map(|attr| {
            attr.parse_args_with(Punctuated::<syn::Path, Token![,]>::parse_terminated)
                .ok()
        })
        .flatten()
        .filter_map(|path| last(&path))
        .collect();
    let has = |name: &str| names.iter().any(|n| n == name);
    (has("Serialize"), has("Deserialize"))
}

fn arguments(segment: &syn::PathSegment) -> Vec<&Type> {
    let PathArguments::AngleBracketed(args) = &segment.arguments else {
        return Vec::new();
    };
    args.args
        .iter()
        .filter_map(|a| match a {
            GenericArgument::Type(ty) => Some(ty),
            _ => None,
        })
        .collect()
}

fn extracted(ty: &Type) -> Option<&Type> {
    let Type::Path(p) = ty else { return None };
    let segment = p.path.segments.last()?;
    let inner = arguments(segment);
    match (segment.ident.to_string().as_str(), inner.as_slice()) {
        ("Json" | "AxumJson" | "JsonBody" | "ValidJson" | "Body" | "Query", [ty]) => Some(ty),
        ("Option" | "Result", [ty, ..]) => extracted(ty),
        _ => None,
    }
}

/// The `#[serde(...)]` options as text: `rename_all = "camelCase"` gives `camelCase`.
fn serde_options(attrs: &[Attribute]) -> BTreeMap<String, String> {
    let mut options = BTreeMap::new();
    for attr in attrs.iter().filter(|a| a.path().is_ident("serde")) {
        let Ok(metas) = attr.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
        else {
            continue;
        };
        for meta in metas {
            let key = last(meta.path()).unwrap_or_default();
            let value = match &meta {
                Meta::NameValue(nv) => nv.value.to_token_stream().to_string(),
                // rename(serialize = "x")
                Meta::List(list) => match list.tokens.to_string().split_once("serialize =") {
                    Some((before, after)) if !before.ends_with("de") => after.trim().to_owned(),
                    _ => continue,
                },
                Meta::Path(_) => String::new(),
            };
            options.insert(key, value.trim_matches('"').to_owned());
        }
    }
    options
}

fn doc(attrs: &[Attribute], indent: &str) -> String {
    let lines: Vec<String> = attrs
        .iter()
        .filter(|a| a.path().is_ident("doc"))
        .filter_map(|a| match &a.meta {
            Meta::NameValue(nv) => match &nv.value {
                syn::Expr::Lit(syn::ExprLit {
                    lit: syn::Lit::Str(s),
                    ..
                }) => Some(s.value().trim().replace("*/", "* /")),
                _ => None,
            },
            _ => None,
        })
        .collect();
    match lines.as_slice() {
        [] => String::new(),
        [line] => format!("{indent}/** {line} */\n"),
        lines => {
            let mut text = format!("{indent}/**\n");
            for line in lines {
                let _ = writeln!(text, "{}", format!("{indent} * {line}").trim_end());
            }
            text + indent + " */\n"
        }
    }
}

fn words(name: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    for part in name.split('_').filter(|p| !p.is_empty()) {
        let mut word = String::new();
        for c in part.chars() {
            if c.is_uppercase() && !word.is_empty() && name.chars().any(char::is_lowercase) {
                words.push(std::mem::take(&mut word));
            }
            word.push(c);
        }
        words.push(word);
    }
    words.into_iter().map(|w| w.to_lowercase()).collect()
}

fn capitalized(word: &str) -> String {
    let mut chars = word.chars();
    chars
        .next()
        .map_or_default(|c| c.to_uppercase().chain(chars).collect())
}

/// serde's `rename_all`, for a field or a variant.
fn renamed(name: &str, rule: Option<&String>) -> String {
    let words = words(name);
    match rule.map(String::as_str) {
        Some("camelCase") => {
            let pascal: String = words.iter().map(|w| capitalized(w)).collect();
            let mut chars = pascal.chars();
            chars
                .next()
                .map_or_default(|c| c.to_lowercase().chain(chars).collect())
        }
        Some("PascalCase") => words.iter().map(|w| capitalized(w)).collect(),
        Some("snake_case") => words.join("_"),
        Some("SCREAMING_SNAKE_CASE") => words.join("_").to_uppercase(),
        Some("kebab-case") => words.join("-"),
        Some("lowercase") => name.to_lowercase(),
        Some("UPPERCASE") => name.to_uppercase(),
        _ => name.to_owned(),
    }
}

fn key(name: &str) -> String {
    if name.chars().all(|c| c.is_alphanumeric() || c == '_') {
        name.to_owned()
    } else {
        format!("'{name}'")
    }
}

struct Generator<'a> {
    sources: &'a Sources,
    names: HashMap<usize, String>,
    errors: Vec<String>,
    /// Types a written one refers to, still to write.
    queue: Vec<usize>,
}

impl<'a> Generator<'a> {
    /// Twice: the names depend on which types are reached.
    fn new(sources: &'a Sources) -> Self {
        let names = (0..sources.defs.len())
            .map(|i| (i, format!("T{i}")))
            .collect();
        let mut first = Self {
            sources,
            names,
            errors: Vec::new(),
            queue: Vec::new(),
        };
        let reached: BTreeSet<usize> = first.types().into_keys().collect();
        Self {
            sources,
            names: names_of(sources, &reached),
            errors: Vec::new(),
            queue: Vec::new(),
        }
    }

    fn run(mut self) -> Result<String, String> {
        let types = self.types();
        if !self.errors.is_empty() {
            self.errors.sort();
            self.errors.dedup();
            return Err(self.errors.join("\n"));
        }
        let sorted: BTreeMap<&String, &String> = types
            .iter()
            .map(|(id, text)| (&self.names[id], text))
            .collect();
        let mut text = HEADER.to_owned();
        for body in sorted.values() {
            let _ = write!(text, "\n{body}");
        }
        Ok(text)
    }

    fn types(&mut self) -> BTreeMap<usize, String> {
        let sources = self.sources;
        self.queue = (0..sources.defs.len())
            .filter(|&i| {
                let def = &sources.defs[i];
                let internal = def
                    .module
                    .first()
                    .is_some_and(|m| INTERNAL.contains(&m.as_str()));
                let read = def.deserialized && def.name.ends_with("Request");
                !internal && (def.serialized && Self::is_api(def) || read)
            })
            .collect();
        for (module, place, body) in &sources.requests {
            self.ty(module, place, body, false);
        }
        let mut written = BTreeMap::new();
        while let Some(id) = self.queue.pop() {
            if !written.contains_key(&id) {
                let name = self.names.get(&id).cloned().unwrap_or_default();
                written.insert(id, String::new());
                let text = self.write(id, &name);
                written.insert(id, text);
            }
        }
        written
    }

    /// What a route answers has camelCase fields, or says `Response`. The rest is reached from there.
    fn is_api(def: &Def) -> bool {
        match &def.shape {
            Shape::Struct(s) => {
                def.name.ends_with("Response")
                    || serde_options(&s.attrs)
                        .get("rename_all")
                        .is_some_and(|rule| rule == "camelCase")
            }
            _ => false,
        }
    }

    fn write(&mut self, id: usize, name: &str) -> String {
        let def = &self.sources.defs[id];
        match &def.shape {
            Shape::Struct(s) => {
                let docs = doc(&s.attrs, "");
                match &s.fields {
                    Fields::Named(_) => {
                        let skip_none = s
                            .attrs
                            .iter()
                            .any(|a| last(a.path()).is_some_and(|n| n == "skip_serializing_none"));
                        let rule = serde_options(&s.attrs).get("rename_all").cloned();
                        let (fields, flattened) =
                            self.fields(def, name, &s.fields, rule.as_ref(), skip_none, "  ");
                        let extends = if flattened.is_empty() {
                            String::new()
                        } else {
                            format!(" extends {}", flattened.join(", "))
                        };
                        format!("{docs}export interface {name}{extends} {{\n{fields}}}\n")
                    }
                    fields => {
                        let inner = self.tuple(&def.module, name, fields);
                        format!("{docs}export type {name} = {inner}\n")
                    }
                }
            }
            Shape::Enum(e) => {
                let docs = doc(&e.attrs, "");
                let union = self.union(def, name, e);
                format!("{docs}export type {name} = {union}\n")
            }
            Shape::Written(text) => format!("export type {name} = {text}\n"),
            Shape::Alias(_) => String::new(),
        }
    }

    fn tuple(&mut self, module: &Module, owner: &str, fields: &Fields) -> String {
        let types: Vec<String> = fields
            .iter()
            .map(|f| {
                self.ty(
                    module,
                    owner,
                    &f.ty,
                    serde_options(&f.attrs).contains_key("with"),
                )
            })
            .collect();
        match types.as_slice() {
            [one] => one.clone(),
            types => format!("[{}]", types.join(", ")),
        }
    }

    fn fields(
        &mut self,
        def: &Def,
        owner: &str,
        fields: &Fields,
        rule: Option<&String>,
        skip_none: bool,
        indent: &str,
    ) -> (String, Vec<String>) {
        let mut text = String::new();
        let mut flattened = Vec::new();
        for field in fields {
            let options = serde_options(&field.attrs);
            let request = !def.serialized;
            let hidden = if request {
                "skip_deserializing"
            } else {
                "skip_serializing"
            };
            if options.contains_key("skip") || options.contains_key(hidden) {
                continue;
            }
            let rust_name = field.ident.as_ref().map_or_default(ToString::to_string);
            let rust_name = rust_name.trim_start_matches("r#");
            let place = format!("{owner}.{rust_name}");
            let ty = self.ty(&def.module, &place, &field.ty, options.contains_key("with"));
            if options.contains_key("flatten") {
                flattened.push(ty);
                continue;
            }
            let name = options
                .get("rename")
                .cloned()
                .unwrap_or_else(|| renamed(rust_name, rule));
            let absent = options.contains_key("skip_serializing_if");
            let (mark, ty) = match ty.strip_suffix(" | null") {
                Some(_) if request => ("?", ty),
                None if request && options.contains_key("default") => ("?", ty),
                Some(inner) if skip_none || absent => ("?", inner.to_owned()),
                _ if absent => ("?", ty),
                _ => ("", ty),
            };
            let _ = write!(text, "{}", doc(&field.attrs, indent));
            let _ = writeln!(text, "{indent}{}{mark}: {ty}", key(&name));
        }
        (text, flattened)
    }

    fn union(&mut self, def: &Def, owner: &str, item: &syn::ItemEnum) -> String {
        let options = serde_options(&item.attrs);
        let rule = options.get("rename_all");
        let tag = options.get("tag");
        let content = options.get("content");
        let untagged = options.contains_key("untagged");
        let mut variants = Vec::new();
        for variant in &item.variants {
            let own = serde_options(&variant.attrs);
            if own.contains_key("skip") || own.contains_key("skip_serializing") {
                continue;
            }
            let ident = variant.ident.to_string();
            let name = own
                .get("rename")
                .cloned()
                .unwrap_or_else(|| renamed(&ident, rule));
            let body = match &variant.fields {
                Fields::Unit => None,
                Fields::Named(_) => {
                    let rule = own.get("rename_all").or(options.get("rename_all_fields"));
                    let (fields, _) = self.fields(def, owner, &variant.fields, rule, false, "");
                    Some(format!("{{ {} }}", fields.trim().replace('\n', "; ")))
                }
                fields @ Fields::Unnamed(_) => Some(self.tuple(&def.module, owner, fields)),
            };
            variants.push(match (body, tag) {
                (None, None) if untagged => "null".to_owned(),
                (Some(body), None) if untagged => body,
                (None, None) => format!("'{name}'"),
                (Some(body), None) => format!("{{ {}: {body} }}", key(&name)),
                (None, Some(tag)) => format!("{{ {tag}: '{name}' }}"),
                (Some(body), Some(tag)) => match content {
                    Some(content) => format!("{{ {tag}: '{name}'; {content}: {body} }}"),
                    None => format!("({{ {tag}: '{name}' }} & {body})"),
                },
            });
        }
        variants.join(" | ")
    }

    /// `with`: the field has its own serializer, which writes a `Decimal` as a JSON number.
    fn ty(&mut self, module: &Module, place: &str, ty: &Type, with: bool) -> String {
        match ty {
            Type::Reference(r) => self.ty(module, place, &r.elem, with),
            Type::Paren(p) => self.ty(module, place, &p.elem, with),
            Type::Slice(s) => array(&self.ty(module, place, &s.elem, with)),
            Type::Array(a) => array(&self.ty(module, place, &a.elem, with)),
            Type::Tuple(t) => {
                let types: Vec<String> = t
                    .elems
                    .iter()
                    .map(|ty| self.ty(module, place, ty, with))
                    .collect();
                format!("[{}]", types.join(", "))
            }
            Type::Path(p) => self.path(module, place, &p.path, with),
            other => self.unknown(place, &other.to_token_stream().to_string()),
        }
    }

    fn unknown(&mut self, place: &str, what: &str) -> String {
        self.errors
            .push(format!("{place}: no TypeScript type for `{what}`"));
        "unknown".into()
    }

    fn path(&mut self, module: &Module, place: &str, path: &syn::Path, with: bool) -> String {
        let Some(segment) = path.segments.last() else {
            return self.unknown(place, "");
        };
        let args = arguments(segment);
        let name = segment.ident.to_string();
        match (name.as_str(), args.as_slice()) {
            (
                "String" | "str" | "char" | "Uuid" | "NaiveDate" | "NaiveDateTime" | "NaiveTime"
                | "DateTime",
                _,
            ) => "string".into(),
            ("bool", _) => "boolean".into(),
            (
                "i8" | "i16" | "i32" | "i64" | "u8" | "u16" | "u32" | "u64" | "usize" | "isize"
                | "f32" | "f64" | "Decimal",
                _,
            ) => "number".into(),
            ("Value", _) => "unknown".into(),
            ("Option", [inner]) => {
                let inner = self.ty(module, place, inner, with);
                format!("{} | null", inner.trim_end_matches(" | null"))
            }
            ("Box" | "Arc" | "Rc" | "Cow" | "Zeroizing", [inner]) => {
                self.ty(module, place, inner, with)
            }
            ("Vec" | "HashSet" | "BTreeSet" | "VecDeque", [inner]) => {
                array(&self.ty(module, place, inner, with))
            }
            ("HashMap" | "BTreeMap" | "IndexMap" | "Map", [key, value]) => {
                let key = self.ty(module, place, key, false);
                let value = self.ty(module, place, value, with);
                if key == "string" || key == "number" {
                    format!("Record<{key}, {value}>")
                } else {
                    format!("Partial<Record<{key}, {value}>>")
                }
            }
            _ => match self.resolve(module, path) {
                Some(id) => match &self.sources.defs[id].shape {
                    Shape::Alias(ty) => {
                        let target = self.sources.defs[id].module.clone();
                        self.ty(&target, place, ty, with)
                    }
                    _ if self.sources.defs[id].serialized || self.sources.defs[id].deserialized => {
                        self.queue.push(id);
                        self.names.get(&id).cloned().unwrap_or_default()
                    }
                    _ => self.unknown(place, &name),
                },
                None => self.unknown(place, &path.to_token_stream().to_string()),
            },
        }
    }

    fn resolve(&self, module: &Module, path: &syn::Path) -> Option<usize> {
        let mut written: Module = path.segments.iter().map(|s| s.ident.to_string()).collect();
        for _ in 0..4 {
            let imported = self.sources.uses.get(&(module.clone(), written[0].clone()));
            let full = match imported {
                Some(full) => {
                    let mut full = full.clone();
                    full.extend(written.iter().skip(1).cloned());
                    full
                }
                None => absolute(module, &written),
            };
            if let Some(id) = self.exact(&full) {
                return Some(id);
            }
            // A re-export: `pub use inner::Type` in the module the path names.
            let (name, parent) = full.split_last()?;
            match self.sources.uses.get(&(parent.to_vec(), name.clone())) {
                Some(next) => {
                    if let Some(id) = self.exact(next) {
                        return Some(id);
                    }
                    written = std::iter::once("crate".to_owned())
                        .chain(next.iter().cloned())
                        .collect();
                }
                None => break,
            }
        }
        // Reached through a glob import: fine while only one type has the name.
        match self.sources.by_name.get(&last(path)?)?.as_slice() {
            [id] => Some(*id),
            _ => None,
        }
    }

    fn exact(&self, full: &[String]) -> Option<usize> {
        let (name, module) = full.split_last()?;
        self.sources
            .by_name
            .get(name)?
            .iter()
            .copied()
            .find(|&i| self.sources.defs[i].module == module)
    }
}

/// A Rust name used in several modules takes the name of its module in front.
fn names_of(sources: &Sources, reached: &BTreeSet<usize>) -> HashMap<usize, String> {
    let mut names = HashMap::new();
    for (name, ids) in &sources.by_name {
        let ids: Vec<usize> = ids
            .iter()
            .copied()
            .filter(|i| reached.contains(i))
            .collect();
        for depth in usize::from(ids.len() > 1)..8 {
            let candidates: Vec<String> = ids
                .iter()
                .map(|&i| {
                    let parts: Vec<&String> = sources.defs[i]
                        .module
                        .iter()
                        .filter(|part| !VAGUE.contains(&part.as_str()))
                        .collect();
                    let prefix: String = parts[parts.len().saturating_sub(depth)..]
                        .iter()
                        .flat_map(|part| part.split('_').map(capitalized))
                        .collect();
                    prefix + name
                })
                .collect();
            if candidates.iter().collect::<BTreeSet<_>>().len() == ids.len() || depth == 7 {
                names.extend(ids.iter().copied().zip(candidates));
                break;
            }
        }
    }
    names
}

fn array(inner: &str) -> String {
    if inner.contains(' ') && !inner.starts_with(['[', '{']) {
        format!("({inner})[]")
    } else {
        format!("{inner}[]")
    }
}
