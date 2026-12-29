//! `picsou-typegen layers <backend src> <ARCHITECTURE.md> <frozen list>`: a top-level module of the
//! backend names only modules of its own layer and of the layers below, and inside a layer there
//! is no cycle. The layers are the table of the architecture page; the frozen list holds the
//! references that broke the rule before it was checked. Every module may name the assembled
//! application, except in the layers a sentence of the same page lists.
//!
//! It reads tokens, not the syntax tree, so that a path inside a macro call or an attribute is seen
//! too. Not seen: a path a macro builds when it expands, and what is reached through a value
//! (`state.field.method()`) without naming its module.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::fmt::Write as _;
use std::path::Path;

use proc_macro2::{Delimiter, TokenStream, TokenTree};

use crate::{Sources, list, module_of, record_use};

/// The assembled application: a handler may name it, outside the layers of [`WITHOUT`].
const ASSEMBLED: [&str; 2] = ["AppState", "Inner"];

/// The line of the architecture page that names, in backticks, the layers which do without it.
const WITHOUT: &str = "Layers without `AppState`:";

/// A module name, its layer's rank from the bottom and its layer's name.
type Layers = BTreeMap<String, (usize, String)>;

/// (file under the source folder, module it names) to the first line that does.
type References = BTreeMap<(String, String), usize>;

pub fn check(root: &Path, architecture: &Path, frozen_list: &Path) -> Result<(), String> {
    let page = read(architecture)?;
    let layers = layers(&page, architecture)?;
    let without = without_state(&page, architecture, &layers)?;
    let mut files = Vec::new();
    list(root, &mut files).map_err(|e| format!("{}: {e}", root.display()))?;
    files.sort();

    let modules: BTreeSet<String> = files
        .iter()
        .map(|file| top(&module_of(root, file)))
        .collect();
    let mut errors = Vec::new();
    for module in modules.iter().filter(|m| !layers.contains_key(*m)) {
        errors.push(format!(
            "module `{module}` is in no layer: add it to the table of {}",
            architecture.display()
        ));
    }
    for module in layers.keys().filter(|m| !modules.contains(*m)) {
        errors.push(format!(
            "{}: the layers list `{module}`, which does not exist: remove it",
            architecture.display()
        ));
    }
    if !errors.is_empty() {
        return Err(errors.join("\n"));
    }

    let crate_root = root_names(root, &modules)?;
    let mut references = References::new();
    for file in &files {
        let text = read(file)?;
        let tokens: TokenStream = text
            .parse()
            .map_err(|e| format!("{}: {e}", file.display()))?;
        let mut module = module_of(root, file);
        let from = top(&module);
        let relative = file
            .strip_prefix(root)
            .unwrap_or(file)
            .to_string_lossy()
            .into_owned();
        let mut found = Vec::new();
        walk(tokens, &mut module, &modules, &mut found);
        for (mut path, line) in found {
            let Some(first) = path.first().cloned() else {
                continue;
            };
            if first == "*" {
                return Err(format!(
                    "{}:{line}: a glob or an alias of the crate root hides which module is used: name the module",
                    file.display()
                ));
            }
            if !modules.contains(&first) {
                // Re-exported at the crate root, or else defined in `main.rs`.
                let full = crate_root
                    .get(&first)
                    .cloned()
                    .unwrap_or_else(|| vec!["main".into(), first]);
                path.splice(..1, full);
            }
            let to = path[0].clone();
            if to == "app"
                && let Some(name) = path.get(1).filter(|n| ASSEMBLED.contains(&n.as_str()))
            {
                let layer = &layers[&from].1;
                if without.contains(layer) {
                    errors.push(format!(
                        "{}:{line}: `{from}` names `{name}`, which the layer `{layer}` does without.\n    \
                         Pass the function what it uses (the database, the clock, the prices), \
                         or move it up.",
                        file.display()
                    ));
                }
            } else if to != from {
                let first_line = references.entry((relative.clone(), to)).or_insert(line);
                *first_line = line.min(*first_line);
            }
        }
    }

    let frozen = frozen(&read(frozen_list)?, frozen_list)?;
    judge(
        root,
        &layers,
        &references,
        &frozen,
        frozen_list,
        &mut errors,
    );
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("\n"))
    }
}

fn judge(
    root: &Path,
    layers: &Layers,
    references: &References,
    frozen: &BTreeSet<(String, String)>,
    frozen_list: &Path,
    errors: &mut Vec<String>,
) {
    let from_of = |file: &str| top(&module_of(root, &root.join(file)));
    // Inside a layer: module to the modules it names, with every reference and without the frozen.
    let mut all: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut kept: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (reference @ (file, to), line) in references {
        let from = from_of(file);
        let (rank, layer) = &layers[&from];
        let (to_rank, to_layer) = &layers[to];
        if rank == to_rank {
            all.entry(from.clone()).or_default().insert(to.clone());
            if !frozen.contains(reference) {
                kept.entry(from).or_default().insert(to.clone());
            }
        } else if rank < to_rank && !frozen.contains(reference) {
            errors.push(format!(
                "{}:{line}: `{from}` uses `{to}`, which is in a higher layer ({layer} is below {to_layer}).\n    \
                 Move what both need into `{from}` or lower, or move the caller up.",
                root.join(file).display()
            ));
        }
    }

    let mut cycles = BTreeSet::new();
    for (from, targets) in &kept {
        for to in targets {
            let Some(back) = route(&kept, to, from) else {
                continue;
            };
            let mut members = back.clone();
            members.sort();
            if !cycles.insert(members) {
                continue;
            }
            let mut cycle = vec![from.clone()];
            cycle.extend(back);
            let mut text = format!(
                "cycle inside the layer `{}`: {}",
                layers[from].1,
                cycle.join(" -> ")
            );
            for hop in cycle.windows(2) {
                let places: Vec<String> = references
                    .iter()
                    .filter(|(reference @ (file, to), _)| {
                        *to == hop[1] && from_of(file) == hop[0] && !frozen.contains(*reference)
                    })
                    .map(|((file, _), line)| format!("{}:{line}", root.join(file).display()))
                    .collect();
                for place in places.iter().take(3) {
                    let _ = write!(text, "\n    {place}: `{}` uses `{}`", hop[0], hop[1]);
                }
                if places.len() > 3 {
                    let _ = write!(text, "\n    and {} more files", places.len() - 3);
                }
            }
            text.push_str(
                "\n    Break one of these: move what both need into one of the two, or into a lower layer.",
            );
            errors.push(text);
        }
    }

    for reference @ (file, to) in frozen {
        let still = references.contains_key(reference) && {
            let from = from_of(file);
            let (rank, to_rank) = (layers[&from].0, layers[to].0);
            rank < to_rank || (rank == to_rank && route(&all, to, &from).is_some())
        };
        if !still {
            errors.push(format!(
                "{}: `{file} {to}` is no longer a violation: delete that line.",
                frozen_list.display()
            ));
        }
    }
}

/// The shortest chain of references from `start` to `end`, both included.
fn route(
    graph: &BTreeMap<String, BTreeSet<String>>,
    start: &str,
    end: &str,
) -> Option<Vec<String>> {
    let mut came_from: HashMap<&str, &str> = HashMap::new();
    let mut queue = VecDeque::from([start]);
    while let Some(module) = queue.pop_front() {
        if module == end {
            let mut chain = vec![module.to_owned()];
            let mut at = module;
            while at != start {
                at = came_from[at];
                chain.push(at.to_owned());
            }
            chain.reverse();
            return Some(chain);
        }
        for next in graph.get(module).into_iter().flatten() {
            if next != start && !came_from.contains_key(next.as_str()) {
                came_from.insert(next, module);
                queue.push_back(next);
            }
        }
    }
    None
}

fn read(file: &Path) -> Result<String, String> {
    std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))
}

fn top(module: &[String]) -> String {
    module.first().cloned().unwrap_or_else(|| "main".into())
}

/// The rows of the table headed `| Layer | Modules |`, lowest first, one name in backticks each.
fn layers(page: &str, file: &Path) -> Result<Layers, String> {
    let rows = page
        .lines()
        .skip_while(|line| line.trim() != "| Layer | Modules |")
        .skip(2)
        .take_while(|line| line.starts_with('|'));
    let mut layers = Layers::new();
    for (rank, row) in rows.enumerate() {
        let mut cells = row.split('|').skip(1);
        let layer = cells.next().unwrap_or_default().trim();
        let modules = cells.next().unwrap_or_default();
        for module in modules.split('`').skip(1).step_by(2) {
            if layers
                .insert(module.to_owned(), (rank, layer.to_owned()))
                .is_some()
            {
                return Err(format!("{}: `{module}` is in two layers", file.display()));
            }
        }
    }
    if layers.is_empty() {
        return Err(format!(
            "{}: no table headed `| Layer | Modules |`",
            file.display()
        ));
    }
    Ok(layers)
}

/// The layers of the line [`WITHOUT`] starts. A missing line or a name that is no layer of the
/// table is an error: either would let `AppState` back in unseen.
fn without_state(page: &str, file: &Path, layers: &Layers) -> Result<BTreeSet<String>, String> {
    let names: BTreeSet<String> = page
        .lines()
        .find_map(|line| line.strip_prefix(WITHOUT))
        .unwrap_or_default()
        .split('`')
        .skip(1)
        .step_by(2)
        .map(str::to_owned)
        .collect();
    if names.is_empty() {
        return Err(format!(
            "{}: no line `{WITHOUT}` followed by layer names",
            file.display()
        ));
    }
    if let Some(name) = names
        .iter()
        .find(|name| !layers.values().any(|(_, layer)| layer == *name))
    {
        return Err(format!(
            "{}: `{name}`, after `{WITHOUT}`, is no layer of the table",
            file.display()
        ));
    }
    Ok(names)
}

/// One `file module` per line; `#` starts a comment.
fn frozen(text: &str, file: &Path) -> Result<BTreeSet<(String, String)>, String> {
    let mut frozen = BTreeSet::new();
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let words: Vec<&str> = line.split_whitespace().collect();
        let [from, to] = words.as_slice() else {
            return Err(format!("{}: `{line}` is not `file module`", file.display()));
        };
        frozen.insert(((*from).to_owned(), (*to).to_owned()));
    }
    Ok(frozen)
}

/// What `main.rs` imports from a module, which every module can then name as `crate::Item`.
fn root_names(
    root: &Path,
    modules: &BTreeSet<String>,
) -> Result<HashMap<String, Vec<String>>, String> {
    let file = root.join("main.rs");
    let parsed = syn::parse_file(&read(&file)?).map_err(|e| format!("{}: {e}", file.display()))?;
    let mut sources = Sources::default();
    for item in parsed.items {
        if let syn::Item::Use(u) = item {
            record_use(&mut sources, &Vec::new(), Vec::new(), &u.tree);
        }
    }
    Ok(sources
        .uses
        .into_iter()
        .filter(|(_, full)| full.first().is_some_and(|first| modules.contains(first)))
        .map(|((_, name), full)| (name, full))
        .collect())
}

/// Every path of `tokens` that starts at the crate root, with its line.
fn walk(
    tokens: TokenStream,
    module: &mut Vec<String>,
    modules: &BTreeSet<String>,
    found: &mut Vec<(Vec<String>, usize)>,
) {
    let tokens: Vec<TokenTree> = tokens.into_iter().collect();
    let mut at = 0;
    while at < tokens.len() {
        let token = &tokens[at];
        at += 1;
        match token {
            TokenTree::Ident(ident) => {
                let name = ident.to_string();
                let line = ident.span().start().line;
                if name == "mod"
                    && let (Some(TokenTree::Ident(inner)), Some(TokenTree::Group(body))) =
                        (tokens.get(at), tokens.get(at + 1))
                {
                    module.push(inner.to_string());
                    walk(body.stream(), module, modules, found);
                    module.pop();
                    at += 2;
                } else if name == "crate" && separator(&tokens, at) {
                    at += 2;
                    paths(&tokens, &mut at, Vec::new(), line, found);
                } else if name == "crate" && word(&tokens, at, "as") {
                    found.push((vec!["*".into()], line));
                } else if (name == "super" || name == "self") && separator(&tokens, at) {
                    // Only a path that climbs up to the root can name another module.
                    let mut base = module.clone();
                    if name == "super" {
                        base.pop();
                    }
                    at += 2;
                    while word(&tokens, at, "super") && separator(&tokens, at + 1) {
                        base.pop();
                        at += 3;
                    }
                    if base.is_empty() {
                        paths(&tokens, &mut at, base, line, found);
                    }
                } else if module.is_empty()
                    && modules.contains(&name)
                    && separator(&tokens, at)
                    && !(at >= 3 && separator(&tokens, at - 3))
                {
                    // In `main.rs` a module is also named without `crate::`.
                    at += 2;
                    paths(&tokens, &mut at, vec![name], line, found);
                }
            }
            TokenTree::Group(group) => walk(group.stream(), module, modules, found),
            // `#[serde(with = "crate::…")]`
            TokenTree::Literal(literal) => {
                let text = literal.to_string();
                let inner = text.trim_matches('"');
                if (inner.starts_with("crate::") || inner.starts_with("super::"))
                    && let Ok(stream) = inner.parse()
                {
                    let line = literal.span().start().line;
                    let mut inside = Vec::new();
                    walk(stream, module, modules, &mut inside);
                    found.extend(inside.into_iter().map(|(path, _)| (path, line)));
                }
            }
            TokenTree::Punct(_) => {}
        }
    }
}

/// The path or paths after a `::`: a `use` group gives one for each of its items.
fn paths(
    tokens: &[TokenTree],
    at: &mut usize,
    mut path: Vec<String>,
    line: usize,
    found: &mut Vec<(Vec<String>, usize)>,
) {
    match tokens.get(*at) {
        Some(TokenTree::Ident(ident)) => {
            *at += 1;
            let line = ident.span().start().line;
            match ident.to_string().as_str() {
                "super" => {
                    path.pop();
                }
                "self" => {}
                name => path.push(name.to_owned()),
            }
            if separator(tokens, *at) {
                *at += 2;
                paths(tokens, at, path, line, found);
            } else {
                // Nothing left of it: `use crate::{self as root}`.
                if path.is_empty() {
                    path.push("*".into());
                }
                found.push((path, line));
            }
        }
        Some(TokenTree::Group(group)) if group.delimiter() == Delimiter::Brace => {
            *at += 1;
            let items: Vec<TokenTree> = group.stream().into_iter().collect();
            for item in items.split(|t| matches!(t, TokenTree::Punct(p) if p.as_char() == ',')) {
                if !item.is_empty() {
                    paths(item, &mut 0, path.clone(), line, found);
                }
            }
        }
        Some(TokenTree::Punct(p)) if p.as_char() == '*' => {
            *at += 1;
            path.push("*".into());
            found.push((path, line));
        }
        // A turbofish: `crate::module::<T>`.
        _ => found.push((path, line)),
    }
}

fn separator(tokens: &[TokenTree], at: usize) -> bool {
    let colon = |i| matches!(tokens.get(i), Some(TokenTree::Punct(p)) if p.as_char() == ':');
    colon(at) && colon(at + 1)
}

fn word(tokens: &[TokenTree], at: usize, word: &str) -> bool {
    matches!(tokens.get(at), Some(TokenTree::Ident(i)) if i == word)
}
