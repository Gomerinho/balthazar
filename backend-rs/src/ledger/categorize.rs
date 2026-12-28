//! The ingestion subset of CategorizationService and CategoryService: default categories, the
//! rule and brand pipeline every import runs (enrich, rules, brand fallback). Rule CRUD, AI
//! categorization and retro-application belong to track T3.

use std::collections::HashMap;
use std::sync::Arc;

use crate::db::Db;
use chrono::{DateTime, Utc};
use rust_decimal::Decimal;

use super::merchants::{self, KnowledgeBase};
use super::model::{
    BudgetSettings, CATEGORY_COLUMNS, CATEGORY_RETURNING, CategorizationRule, Category,
    CategoryKind, NewTransaction, RuleMatchType, Transaction,
};
use super::sync_values::java_is_blank;
use crate::db::{AsDbHandle, DbExec, DbHandle};

struct DefaultCategory {
    slug: &'static str,
    name: &'static str,
    kind: CategoryKind,
    color: &'static str,
    icon: &'static str,
}

const fn default(
    slug: &'static str,
    name: &'static str,
    kind: CategoryKind,
    color: &'static str,
    icon: &'static str,
) -> DefaultCategory {
    DefaultCategory {
        slug,
        name,
        kind,
        color,
        icon,
    }
}

const DEFAULTS: &[DefaultCategory] = &[
    default(
        "courses",
        "Courses",
        CategoryKind::Expense,
        "#22c55e",
        "shopping-cart",
    ),
    default(
        "restaurants",
        "Restaurants",
        CategoryKind::Expense,
        "#f97316",
        "utensils",
    ),
    default(
        "transport",
        "Transport",
        CategoryKind::Expense,
        "#3b82f6",
        "car",
    ),
    default(
        "logement",
        "Logement",
        CategoryKind::Expense,
        "#8b5cf6",
        "house",
    ),
    default(
        "factures",
        "Factures & énergie",
        CategoryKind::Expense,
        "#eab308",
        "zap",
    ),
    default(
        "sante",
        "Santé",
        CategoryKind::Expense,
        "#ef4444",
        "heart-pulse",
    ),
    default(
        "loisirs",
        "Loisirs",
        CategoryKind::Expense,
        "#ec4899",
        "gamepad-2",
    ),
    default(
        "shopping",
        "Shopping",
        CategoryKind::Expense,
        "#14b8a6",
        "shopping-bag",
    ),
    default(
        "abonnements",
        "Abonnements",
        CategoryKind::Expense,
        "#6366f1",
        "repeat",
    ),
    default(
        "voyages",
        "Voyages",
        CategoryKind::Expense,
        "#06b6d4",
        "plane",
    ),
    default(
        "impots",
        "Impôts & taxes",
        CategoryKind::Expense,
        "#a16207",
        "landmark",
    ),
    default(
        "credit",
        "Crédit",
        CategoryKind::Expense,
        "#be123c",
        "hand-coins",
    ),
    default(
        "divers",
        "Divers",
        CategoryKind::Expense,
        "#94a3b8",
        "ellipsis",
    ),
    default(
        "salaire",
        "Salaire",
        CategoryKind::Income,
        "#16a34a",
        "wallet",
    ),
    default(
        "autres-revenus",
        "Autres revenus",
        CategoryKind::Income,
        "#65a30d",
        "hand-coins",
    ),
    default(
        "revenus-capital",
        "Revenus du capital",
        CategoryKind::Income,
        "#ca8a04",
        "coins",
    ),
    default(
        "remboursements",
        "Remboursements",
        CategoryKind::Income,
        "#0ea5e9",
        "undo-2",
    ),
    default(
        "epargne",
        "Épargne",
        CategoryKind::Transfer,
        "#0891b2",
        "piggy-bank",
    ),
    default(
        "investissement",
        "Investissement",
        CategoryKind::Transfer,
        "#7c3aed",
        "trending-up",
    ),
    default(
        "virement-interne",
        "Virement interne",
        CategoryKind::Transfer,
        "#64748b",
        "arrow-left-right",
    ),
];

/// The slug of the default internal-transfer category.
pub const TRANSFER_SLUG: &str = "virement-interne";

/// The slug of the default taxes category.
pub const TAX_SLUG: &str = "impots";

/// The slug of the default capital-income category (interest, dividends).
pub const CAPITAL_INCOME_SLUG: &str = "revenus-capital";

/// The member's categories in display order, archived ones included or not.
pub async fn categories_of_member<'e>(
    db: impl DbExec<'e>,
    member_id: i64,
    include_archived: bool,
) -> sqlx::Result<Vec<Category>> {
    crate::db::query_as(&format!(
        "SELECT {CATEGORY_COLUMNS} FROM category c WHERE c.member_id = $1 AND ($2 OR c.archived = false) \
         ORDER BY c.sort_order, c.id"
    ))
    .bind(member_id)
    .bind(include_archived)
    .fetch_all(db)
    .await
}

pub async fn category_of_member<'e>(
    db: impl DbExec<'e>,
    id: i64,
    member_id: i64,
) -> sqlx::Result<Option<Category>> {
    crate::db::query_as(&format!(
        "SELECT {CATEGORY_COLUMNS} FROM category c WHERE c.id = $1 AND c.member_id = $2"
    ))
    .bind(id)
    .bind(member_id)
    .fetch_optional(db)
    .await
}

async fn insert_default<'e>(
    db: impl DbExec<'e>,
    member_id: i64,
    d: &DefaultCategory,
    sort_order: i32,
    now: DateTime<Utc>,
) -> sqlx::Result<Category> {
    crate::db::query_as(&format!(
        "INSERT INTO category (member_id, slug, name, kind, color, icon, is_default, archived, sort_order, \
         created_at, updated_at) VALUES ($1, $2, $3, $4::category_kind, $5, $6, true, false, $7, $8, $8) \
         RETURNING {CATEGORY_RETURNING}"
    ))
    .bind(member_id)
    .bind(d.slug)
    .bind(d.name)
    .bind(d.kind)
    .bind(d.color)
    .bind(d.icon)
    .bind(sort_order)
    .bind(now)
    .fetch_one(db)
    .await
}

/// CategoryService.ensureSeeded: gives a member without any category the defaults, in a
/// transaction of its own (REQUIRES_NEW) so the seed survives the caller's rollback.
pub async fn ensure_seeded(db: &Db, member_id: i64, now: DateTime<Utc>) -> sqlx::Result<()> {
    // Almost every call finds the categories already there: answer it on a read connection, so a
    // plain category read never waits behind SQLite's single writer (a sync, an import).
    let exists: bool = crate::db::query_scalar(crate::db::sql!(
        "SELECT EXISTS(SELECT 1 FROM category WHERE member_id = $1)"
    ))
    .bind(member_id)
    .fetch_one(db)
    .await?;
    if exists {
        return Ok(());
    }
    let mut tx = db.begin().await?;
    seed_if_empty(&mut tx.as_handle(), member_id, now).await?;
    tx.commit().await
}

/// Same as [`ensure_seeded`], reusing an already-open connection/transaction handle (required
/// when the caller already holds an active write transaction, so SQLite never deadlocks on its
/// single-writer gate).
pub async fn ensure_seeded_on(
    conn: &mut DbHandle<'_>,
    member_id: i64,
    now: DateTime<Utc>,
) -> sqlx::Result<()> {
    seed_if_empty(conn, member_id, now).await
}

async fn seed_if_empty(
    conn: &mut DbHandle<'_>,
    member_id: i64,
    now: DateTime<Utc>,
) -> sqlx::Result<()> {
    // Serializes two first reads of the same new member on PostgreSQL, which would otherwise both
    // see no category and collide on (member_id, slug). SQLite already has a single writer.
    crate::db::query(crate::db::sql!(
        "SELECT id FROM family_member WHERE id = $1 FOR UPDATE"
    ))
    .bind(member_id)
    .execute(&mut *conn)
    .await?;
    let exists: bool = crate::db::query_scalar(crate::db::sql!(
        "SELECT EXISTS(SELECT 1 FROM category WHERE member_id = $1)"
    ))
    .bind(member_id)
    .fetch_one(&mut *conn)
    .await?;
    if !exists {
        for (order, d) in (0..).zip(DEFAULTS) {
            insert_default(&mut *conn, member_id, d, order, now).await?;
        }
    }
    Ok(())
}

/// CategoryService.findOrCreateDefault: the member's category of a default slug, recreated at
/// the end of the list if the member deleted it; None for an unknown slug or an archived one.
/// Everything happens in the caller's transaction: Java's inner ensureSeeded call is a
/// self-invocation, so its REQUIRES_NEW never applies there.
pub async fn find_or_create_default(
    conn: &mut DbHandle<'_>,
    member_id: i64,
    slug: &str,
    now: DateTime<Utc>,
) -> sqlx::Result<Option<Category>> {
    let Some(wanted) = DEFAULTS.iter().find(|d| d.slug == slug) else {
        return Ok(None);
    };
    seed_if_empty(&mut conn.as_handle(), member_id, now).await?;
    let existing = categories_of_member(&mut *conn, member_id, true).await?;
    if let Some(found) = existing.iter().find(|c| c.slug.as_deref() == Some(slug)) {
        return Ok((!found.archived).then(|| found.clone()));
    }
    let sort_order = existing.iter().map(|c| c.sort_order).max().unwrap_or(-1) + 1;
    Ok(Some(
        insert_default(conn, member_id, wanted, sort_order, now).await?,
    ))
}

/// CategorizationService.categoriesBySlug: the member's active categories keyed by slug (the
/// first one wins on a duplicate slug), seeding the defaults first.
pub async fn categories_by_slug(
    db: &Db,
    member_id: i64,
    now: DateTime<Utc>,
) -> sqlx::Result<HashMap<String, Category>> {
    ensure_seeded(db, member_id, now).await?;
    let mut by_slug = HashMap::new();
    for category in categories_of_member(db, member_id, false).await? {
        if let Some(slug) = category.slug.clone().filter(|s| !java_is_blank(s)) {
            by_slug.entry(slug).or_insert(category);
        }
    }
    Ok(by_slug)
}

/// Same as [`categories_by_slug`], reusing an already-open connection/transaction handle.
pub async fn categories_by_slug_on(
    conn: &mut DbHandle<'_>,
    member_id: i64,
    now: DateTime<Utc>,
) -> sqlx::Result<HashMap<String, Category>> {
    seed_if_empty(&mut *conn, member_id, now).await?;
    let mut by_slug = HashMap::new();
    for category in categories_of_member(&mut *conn, member_id, false).await? {
        if let Some(slug) = category.slug.clone().filter(|s| !java_is_blank(s)) {
            by_slug.entry(slug).or_insert(category);
        }
    }
    Ok(by_slug)
}

/// The member's rules, highest priority first.
pub async fn rules_of_member<'e>(
    db: impl DbExec<'e>,
    member_id: i64,
) -> sqlx::Result<Vec<CategorizationRule>> {
    crate::db::query_as(crate::db::sql!(
        "SELECT id, member_id, match_type, pattern, category_id, priority, source, created_at \
         FROM categorization_rule WHERE member_id = $1 ORDER BY priority DESC, id"
    ))
    .bind(member_id)
    .fetch_all(db)
    .await
}

/// BudgetSettingsRepository.findByMemberId.
pub async fn budget_settings_of_member<'e>(
    db: impl DbExec<'e>,
    member_id: i64,
) -> sqlx::Result<Option<BudgetSettings>> {
    crate::db::query_as(
        crate::db::sql!("SELECT id, member_id, cycle_start_day, logo_fetch_enabled, ai_categorization_enabled, ai_mode, \
         ai_confidence_threshold, updated_at FROM budget_settings WHERE member_id = $1"),
    )
    .bind(member_id)
    .fetch_optional(db)
    .await
}

/// What the pipeline needs for one member, loaded once per import.
#[derive(Debug, Clone)]
pub struct CategorizationContext {
    pub rules: Vec<CategorizationRule>,
    pub categories_by_slug: HashMap<String, Category>,
    pub knowledge_base: Arc<KnowledgeBase>,
}

/// CategorizationService.loadContext.
pub async fn load_context(
    db: &Db,
    knowledge_base: Arc<KnowledgeBase>,
    member_id: i64,
    now: DateTime<Utc>,
) -> sqlx::Result<CategorizationContext> {
    Ok(CategorizationContext {
        rules: rules_of_member(db, member_id).await?,
        categories_by_slug: categories_by_slug(db, member_id, now).await?,
        knowledge_base,
    })
}

/// Same as [`load_context`], reusing an already-open connection/transaction handle.
pub async fn load_context_on(
    conn: &mut DbHandle<'_>,
    knowledge_base: Arc<KnowledgeBase>,
    member_id: i64,
    now: DateTime<Utc>,
) -> sqlx::Result<CategorizationContext> {
    Ok(CategorizationContext {
        rules: rules_of_member(&mut *conn, member_id).await?,
        categories_by_slug: categories_by_slug_on(&mut *conn, member_id, now).await?,
        knowledge_base,
    })
}

/// The fields the pipeline reads and writes, on a row to insert or a stored one.
pub trait Categorizable {
    fn counterparty(&self) -> Option<&str>;
    fn description(&self) -> &str;
    fn merchant_label(&self) -> Option<&str>;
    fn amount(&self) -> Decimal;
    fn category_id(&self) -> Option<i64>;
    fn merchant_brand_id(&self) -> Option<i64>;
    fn set_merchant(&mut self, label: String, brand_id: Option<i64>);
    fn set_category_id(&mut self, category_id: i64);
}

macro_rules! categorizable {
    ($t:ty) => {
        impl Categorizable for $t {
            fn counterparty(&self) -> Option<&str> {
                self.counterparty.as_deref()
            }
            fn description(&self) -> &str {
                &self.description
            }
            fn merchant_label(&self) -> Option<&str> {
                self.merchant_label.as_deref()
            }
            fn amount(&self) -> Decimal {
                self.amount
            }
            fn category_id(&self) -> Option<i64> {
                self.category_id
            }
            fn merchant_brand_id(&self) -> Option<i64> {
                self.merchant_brand_id
            }
            fn set_merchant(&mut self, label: String, brand_id: Option<i64>) {
                self.merchant_label = Some(label);
                if brand_id.is_some() {
                    self.merchant_brand_id = brand_id;
                }
            }
            fn set_category_id(&mut self, category_id: i64) {
                self.category_id = Some(category_id);
            }
        }
    };
}

categorizable!(NewTransaction);
categorizable!(Transaction);

/// CategorizationService.autoCategorize: enrich, then (unless already categorized) the first
/// matching rule, then the brand's default category, then built-in deterministic fallbacks
/// (card top-ups and common digital brands absent from the DB seed). True when a category was
/// assigned.
pub fn auto_categorize(tx: &mut impl Categorizable, ctx: &CategorizationContext) -> bool {
    enrich(tx, &ctx.knowledge_base);
    if tx.category_id().is_some() {
        return false;
    }
    if apply(tx, &ctx.rules) {
        return true;
    }
    if apply_brand_fallback(tx, ctx) {
        return true;
    }
    apply_builtin_fallback(tx, ctx)
}

/// Stamps the clean merchant label and the knowledge-base brand.
pub fn enrich(tx: &mut impl Categorizable, knowledge_base: &KnowledgeBase) {
    let mut label = merchants::normalize(tx.counterparty(), Some(tx.description()));
    if label.is_empty() {
        return;
    }
    let brand = knowledge_base
        .find_match(&merchants::match_key(&label))
        .map(|b| b.id);
    // Match on the full name first. Case conversion can expand even a bounded input
    // beyond the merchant_label column on both new and edited transactions.
    if let Some((end, _)) = label.char_indices().nth(255) {
        label.truncate(end);
    }
    tx.set_merchant(label, brand);
}

/// The first rule (in priority order) that matches; never overrides an assigned category.
pub fn apply(tx: &mut impl Categorizable, rules: &[CategorizationRule]) -> bool {
    if tx.category_id().is_some() {
        return false;
    }
    let counterparty = lower(tx.counterparty());
    let description = lower(Some(tx.description()));
    let merchant_label = lower(tx.merchant_label());
    match rules
        .iter()
        .find(|r| matches(r, &counterparty, &description, &merchant_label))
    {
        Some(rule) => {
            tx.set_category_id(rule.category_id);
            true
        }
        None => false,
    }
}

fn apply_brand_fallback(tx: &mut impl Categorizable, ctx: &CategorizationContext) -> bool {
    let Some(brand_id) = tx.merchant_brand_id() else {
        return false;
    };
    let category = ctx
        .knowledge_base
        .find_by_id(brand_id)
        .and_then(|brand| ctx.categories_by_slug.get(&brand.default_category_slug));
    match category {
        Some(category) => {
            tx.set_category_id(category.id);
            true
        }
        None => false,
    }
}

/// Deterministic fallback for universal patterns and modern digital brands not seeded in V39.
/// Always runs after user rules and DB merchant brands so explicit user/DB choices win.
fn apply_builtin_fallback(tx: &mut impl Categorizable, ctx: &CategorizationContext) -> bool {
    let amount = tx.amount();
    let label_lower = lower(tx.merchant_label());
    let desc_lower = lower(Some(tx.description()));

    // Positive card/wallet top-ups (e.g. Revolut "Top-up by *6960", Apple/Google Pay top-up)
    // are always self-transfers into the wallet.
    if amount > Decimal::ZERO && is_card_topup(&label_lower, &desc_lower) {
        if let Some(transfer) = ctx
            .categories_by_slug
            .get(TRANSFER_SLUG)
            .filter(|c| c.kind == CategoryKind::Transfer)
        {
            tx.set_category_id(transfer.id);
            return true;
        }
        return false;
    }

    if amount < Decimal::ZERO {
        let label_key = tx
            .merchant_label()
            .map(merchants::match_key)
            .unwrap_or_default();
        let desc_key = merchants::match_key(tx.description());
        if let Some(slug) = builtin_expense_slug(&label_key, &desc_key)
            && let Some(category) = ctx.categories_by_slug.get(slug)
        {
            tx.set_category_id(category.id);
            return true;
        }
    }

    false
}

fn is_card_topup(label_lower: &str, desc_lower: &str) -> bool {
    const TOPUP_MARKERS: &[&str] = &[
        "top-up by ",
        "top up by ",
        "apple pay top-up",
        "apple pay top up",
        "google pay top-up",
        "google pay top up",
        "card top-up",
        "card top up",
        "rechargement par carte",
    ];
    [label_lower, desc_lower]
        .iter()
        .any(|s| TOPUP_MARKERS.iter().any(|m| s.contains(m)))
}

/// Exact single-token labels that are unambiguous only when they are the entire merchant label
/// (so e.g. "Virement Claude Dupont" or "Chez Claude" never falsely matches "Claude").
const EXACT_EXPENSE_BRANDS: &[(&str, &str)] = &[
    ("claude", "abonnements"),
    ("cursor", "abonnements"),
    ("proton", "abonnements"),
];

/// Whole-word/whole-phrase brands and French tax authorities absent from the V39 seed.
const PHRASE_EXPENSE_BRANDS: &[(&str, &str)] = &[
    ("anthropic", "abonnements"),
    ("claude ai", "abonnements"),
    ("chatgpt", "abonnements"),
    ("cursor ai", "abonnements"),
    ("cursor ide", "abonnements"),
    ("anysphere", "abonnements"),
    ("midjourney", "abonnements"),
    ("perplexity", "abonnements"),
    ("elevenlabs", "abonnements"),
    ("mistral ai", "abonnements"),
    ("github", "abonnements"),
    ("gitlab", "abonnements"),
    ("vercel", "abonnements"),
    ("netlify", "abonnements"),
    ("cloudflare", "abonnements"),
    ("hetzner", "abonnements"),
    ("ovh", "abonnements"),
    ("ovhcloud", "abonnements"),
    ("scaleway", "abonnements"),
    ("digitalocean", "abonnements"),
    ("railway", "abonnements"),
    ("supabase", "abonnements"),
    ("notion", "abonnements"),
    ("figma", "abonnements"),
    ("linear", "abonnements"),
    ("boosteroid", "abonnements"),
    ("geforce now", "abonnements"),
    ("protonmail", "abonnements"),
    ("protonvpn", "abonnements"),
    ("proton ag", "abonnements"),
    ("nordvpn", "abonnements"),
    ("expressvpn", "abonnements"),
    ("1password", "abonnements"),
    ("bitwarden", "abonnements"),
    ("icloud", "abonnements"),
    ("google one", "abonnements"),
    ("canva", "abonnements"),
    ("discord", "abonnements"),
    ("deepl", "abonnements"),
    ("molotov", "abonnements"),
    ("epic games", "loisirs"),
    ("riot games", "loisirs"),
    ("blizzard", "loisirs"),
    ("ubisoft", "loisirs"),
    ("dgfip", "impots"),
    ("impots gouv", "impots"),
    ("direction generale des finances publiques", "impots"),
    ("tresor public", "impots"),
];

fn builtin_expense_slug(label_key: &str, desc_key: &str) -> Option<&'static str> {
    let label_norm = normalize_tokens(label_key);
    for &(exact, slug) in EXACT_EXPENSE_BRANDS {
        if label_norm == exact {
            return Some(slug);
        }
    }
    let desc_norm = normalize_tokens(desc_key);
    for &(phrase, slug) in PHRASE_EXPENSE_BRANDS {
        if contains_token_phrase(&label_norm, phrase) || contains_token_phrase(&desc_norm, phrase) {
            return Some(slug);
        }
    }
    None
}

/// Replaces punctuation separators (`.`, `-`, `/`, `_`) with spaces and collapses whitespace
/// so e.g. `claude.ai` becomes `claude ai` and `impots.gouv.fr` becomes `impots gouv fr`.
fn normalize_tokens(key: &str) -> String {
    let mut out = String::with_capacity(key.len());
    let mut prev_space = true;
    for ch in key.chars() {
        if ch.is_alphanumeric() {
            out.push(ch);
            prev_space = false;
        } else if !prev_space {
            out.push(' ');
            prev_space = true;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

fn contains_token_phrase(haystack: &str, phrase: &str) -> bool {
    if haystack.is_empty() || phrase.is_empty() {
        return false;
    }
    let mut start = 0;
    while let Some(rel) = haystack[start..].find(phrase) {
        let idx = start + rel;
        let end = idx + phrase.len();
        let left_ok = idx == 0 || haystack.as_bytes()[idx - 1] == b' ';
        let right_ok = end == haystack.len() || haystack.as_bytes()[end] == b' ';
        if left_ok && right_ok {
            return true;
        }
        start = idx + 1;
    }
    false
}

fn lower(value: Option<&str>) -> String {
    value.map(str::to_lowercase).unwrap_or_default()
}

/// Whether the rule matches the lower-cased fields.
pub fn matches(
    rule: &CategorizationRule,
    counterparty: &str,
    description: &str,
    merchant_label: &str,
) -> bool {
    let pattern = rule.pattern.to_lowercase();
    let sources = [counterparty, description, merchant_label];
    match rule.match_type {
        RuleMatchType::Counterparty => !counterparty.is_empty() && counterparty == pattern,
        RuleMatchType::Keyword => any_contains(&pattern, &sources),
        RuleMatchType::KeywordsAll => java_split_whitespace(&pattern)
            .iter()
            .all(|t| any_contains(t, &sources)),
        RuleMatchType::KeywordsAny => java_split_whitespace(&pattern)
            .iter()
            .any(|t| any_contains(t, &sources)),
    }
}

fn any_contains(sub: &str, sources: &[&str]) -> bool {
    sources.iter().any(|s| !s.is_empty() && s.contains(sub))
}

/// String.split("\\s+"): a leading empty token is kept, trailing ones are dropped.
fn java_split_whitespace(value: &str) -> Vec<&str> {
    let mut tokens: Vec<&str> = value
        .split([' ', '\t', '\n', '\u{0B}', '\u{0C}', '\r'])
        .collect();
    let leading_empty = tokens.first().is_some_and(|t| t.is_empty());
    let mut kept: Vec<&str> = Vec::with_capacity(tokens.len());
    for (i, token) in tokens.drain(..).enumerate() {
        if !token.is_empty() || (i == 0 && leading_empty) {
            kept.push(token);
        }
    }
    if kept.is_empty() {
        kept.push("");
    }
    kept
}
