//! SecurityProfileService.refreshStale: what fills the security_profile rows the analysis reads.

use std::collections::{BTreeSet, HashMap};
use std::time::Duration;

use chrono::{DateTime, NaiveDate, Utc};
use rust_decimal::Decimal;

use crate::AppState;
use crate::accounts::security::{AssetType, WeightedSlice, get_insight};
use crate::error::AppResult;
use crate::ledger::instrument::is_isin;
use crate::ledger::sync_values::java_is_blank;

const PROFILE_REFRESH_AFTER_DAYS: i64 = 30;
const PROFILE_RETRY_FAILURE_DAYS: i64 = 3;
/// Between two tickers: the sources are rate-limited.
const PACING: Duration = Duration::from_millis(500);

#[derive(crate::db::DbFromRow)]
struct ProfileFreshness {
    ticker: String,
    status: String,
    refreshed_at: Option<DateTime<Utc>>,
    last_attempt_at: Option<DateTime<Utc>>,
    isin: Option<String>,
}

fn profile_is_due(
    row: Option<&ProfileFreshness>,
    success_cutoff: DateTime<Utc>,
    failure_cutoff: DateTime<Utc>,
) -> bool {
    let Some(p) = row else {
        return true;
    };
    if p.status == "FAILED" {
        return p.last_attempt_at.is_none_or(|at| at < failure_cutoff);
    }
    let Some(refreshed_at) = p.refreshed_at else {
        return true;
    };
    if refreshed_at >= success_cutoff {
        return false;
    }
    // An expired OK profile whose last retry failed transiently keeps its old refreshed_at and
    // status = 'OK'; wait failure_cutoff before retrying again.
    p.last_attempt_at
        .is_none_or(|at| at <= refreshed_at || at < failure_cutoff)
}

/// SecurityProfileService.refreshStale: refreshes the stale security_profile rows among `tickers`,
/// at most `limit` of them, from Yahoo, Boursorama and justETF, committing each ticker in its own
/// short transaction. Returns how many it refreshed.
pub async fn refresh_stale(state: &AppState, tickers: &BTreeSet<String>, limit: usize) -> usize {
    if tickers.is_empty() || limit == 0 {
        return 0;
    }
    let db = &state.db;
    let yahoo = state.market.yahoo();
    let upper: BTreeSet<String> = tickers
        .iter()
        .filter(|t| !java_is_blank(t) && crate::ledger::providers::has_security_profile(t))
        .map(|t| t.to_uppercase())
        .collect();
    if upper.is_empty() {
        return 0;
    }
    let keys: Vec<&str> = upper.iter().map(String::as_str).collect();
    let known: HashMap<String, ProfileFreshness> =
        match crate::db::query_as::<ProfileFreshness>(crate::db::sql!(
            "SELECT ticker, status, refreshed_at, last_attempt_at, isin \
         FROM security_profile WHERE ticker IN (SELECT value FROM json_each(?1))"
        ))
        .bind(keys.as_slice())
        .fetch_all(db)
        .await
        {
            Ok(rows) => rows
                .into_iter()
                .map(|r| (r.ticker.to_uppercase(), r))
                .collect(),
            Err(e) => {
                tracing::warn!("Could not load security profiles: {e}");
                return 0;
            }
        };

    let now = state.clock.now();
    let success_cutoff = now - chrono::Duration::days(PROFILE_REFRESH_AFTER_DAYS);
    let failure_cutoff = now - chrono::Duration::days(PROFILE_RETRY_FAILURE_DAYS);

    let mut due: Vec<String> = upper
        .into_iter()
        .filter(|t| profile_is_due(known.get(t), success_cutoff, failure_cutoff))
        .collect();
    // Prioritize never-fetched profiles (no row, NEVER_FETCHED, or NULL refreshed_at) ahead of
    // expired FAILED/NO_DATA and expired OK profiles so newly added holdings classify first.
    due.sort_by(|a, b| {
        let key = |t: &str| {
            let row = known.get(t);
            let tier: u8 = match row {
                None => 0,
                Some(p) if p.status == "NEVER_FETCHED" || p.refreshed_at.is_none() => 0,
                Some(p) if p.status == "FAILED" || p.status == "NO_DATA" => 1,
                Some(_) => 2,
            };
            let refreshed = row.and_then(|p| p.refreshed_at);
            (tier, refreshed)
        };
        key(a).cmp(&key(b)).then_with(|| a.cmp(b))
    });
    due.truncate(limit);

    let mut refreshed = 0usize;
    for (attempt, ticker) in due.iter().enumerate() {
        if yahoo.cooldown().active() {
            tracing::info!(
                "Yahoo cooldown active; pausing security profile refresh after {attempt} ticker(s)"
            );
            break;
        }
        if attempt > 0 {
            tokio::time::sleep(PACING).await;
        }
        let existing = known.get(ticker);
        let known_isin = existing.and_then(|p| p.isin.clone());
        let existing_status = existing.map(|p| p.status.as_str());
        match refresh_one(state, ticker, known_isin.as_deref(), existing_status).await {
            Ok(true) => refreshed += 1,
            Ok(false) => {}
            Err(e) => {
                tracing::warn!("Security profile refresh failed for {ticker}: {e}");
            }
        }
    }
    refreshed
}

async fn refresh_one(
    state: &AppState,
    upper: &str,
    stored_isin: Option<&str>,
    existing_status: Option<&str>,
) -> AppResult<bool> {
    let db = &state.db;
    let yahoo = state.market.yahoo();
    let boursorama = state.market.boursorama();
    let now = state.clock.now();
    let mut isin = stored_isin
        .filter(|i| is_isin(i))
        .or_else(|| is_isin(upper).then_some(upper))
        .map(str::to_owned);

    let insight = get_insight(
        db,
        &state.accounts.analysis,
        yahoo,
        upper,
        None,
        isin.as_deref(),
        now,
    )
    .await?;

    let mut sector_key: Option<String> = None;
    let mut country_key: Option<String> = None;
    let mut source: Option<String> = None;
    let mut as_of: Option<NaiveDate> = None;
    let mut slices: Vec<(&'static str, String, Decimal)> = Vec::new();
    let mut replace_slices = false;
    let mut replace_all_slices = false;
    let mut ter_percent: Option<Decimal> = None;
    let mut distribution_policy: Option<String> = None;
    let mut replication: Option<String> = None;
    let mut domicile_country: Option<String> = None;

    let resolved = if let Some(comp) = insight.composition {
        source = comp.source;
        as_of = comp.as_of;
        collect_slices(&mut slices, "COMPANY", &comp.companies, None);
        collect_slices(
            &mut slices,
            "COUNTRY",
            &comp.countries,
            comp.countries_other,
        );
        collect_slices(&mut slices, "SECTOR", &comp.sectors, comp.sectors_other);
        if comp.dropped_substitution_basket {
            replace_slices = true;
            replace_all_slices = true;
        } else if !slices.is_empty() {
            replace_slices = true;
        }
        let has_facts = comp.facts.is_some();
        if let Some(facts) = comp.facts {
            ter_percent = facts.ter_percent;
            distribution_policy = facts.distribution_policy;
            replication = facts.replication;
            domicile_country = facts.domicile_country_key;
        }
        !slices.is_empty() || has_facts
    } else if insight.asset_type == AssetType::Stock {
        let mut sources: Vec<&'static str> = Vec::new();
        // The answer that said an ISIN is a share's carried its sector: it is not asked again.
        let mut sector = insight.listing_sector.clone();
        if sector.is_none() {
            sector = yahoo.equity_sector(upper).await;
        }
        if sector.is_none()
            && let Some(known_isin) = isin.as_deref().filter(|i| *i != upper)
        {
            // A ticker Yahoo does not chart has no search quote of its own; the ISIN's
            // listing names the same company.
            sector = yahoo.equity_sector(known_isin).await;
        }
        if let Some(sector) = sector {
            sector_key = Some(sector);
            sources.push("Yahoo Finance");
        }
        if let Some(known_isin) = isin.as_deref() {
            // ISIN is already known (even if supranational such as XS…): derive country from
            // its prefix without issuing a redundant Boursorama quote lookup.
            if let Some(code) = crate::market::boursorama::country_from_isin(known_isin) {
                country_key = Some(code);
                if sources.is_empty() {
                    sources.push("ISIN");
                }
            }
        } else if let Some(found_isin) = boursorama.fetch_equity_isin(upper).await {
            if let Some(code) = crate::market::boursorama::country_from_isin(&found_isin) {
                country_key = Some(code);
                sources.push("Boursorama");
            }
            isin = Some(found_isin);
        }
        if !sources.is_empty() {
            source = Some(sources.join(" · "));
        }
        let has_any = sector_key.is_some() || country_key.is_some();
        if has_any {
            replace_slices = true;
            replace_all_slices = true;
        }
        has_any
    } else {
        false
    };

    let last_error = insight.composition_error.as_deref();
    if last_error.is_some() && existing_status == Some("OK") {
        // A composition provider failed (e.g. page shape changed): never overwrite the stored
        // breakdown on an existing OK profile, and record last_error below so it retries cleanly.
        replace_slices = false;
        replace_all_slices = false;
    }

    if !resolved && last_error.is_none() && yahoo.cooldown().active() {
        match existing_status {
            None | Some("NEVER_FETCHED") => {
                tracing::debug!(
                    "Yahoo cooldown active; leaving new/never-fetched security profile untouched for {upper}"
                );
                return Ok(false);
            }
            Some("OK") => {
                // Fall through to the upsert below, which preserves status='OK',
                // refreshed_at, asset_type, and slices while recording last_attempt_at.
            }
            Some(_) => {
                crate::db::query(crate::db::sql!(
                    "UPDATE security_profile \
                        SET status = 'FAILED', \
                            last_error = ?2, \
                            last_attempt_at = ?3, \
                            updated_at = ?3 \
                      WHERE ticker = ?1 AND status <> 'OK'"
                ))
                .bind(upper)
                .bind("rate limited")
                .bind(now)
                .execute(db)
                .await?;
                return Ok(false);
            }
        }
    }

    let status = if last_error.is_some() && (!resolved || existing_status == Some("OK")) {
        "FAILED"
    } else if resolved {
        "OK"
    } else {
        "NO_DATA"
    };
    let refreshed_at = (status != "FAILED").then_some(now);
    let preserving_ok = status != "OK" && existing_status == Some("OK");
    let mut tx = db.begin().await?;
    let profile_id: i64 = crate::db::query_scalar(
        crate::db::sql!("INSERT INTO security_profile \
         (ticker, asset_type, isin, sector_key, country_key, source, as_of, status, last_error, \
          last_attempt_at, refreshed_at, ter_percent, distribution_policy, replication, domicile_country, \
          created_at, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?15, ?9, ?16, ?10, ?11, ?12, ?13, ?9, ?9) \
         ON CONFLICT (ticker) DO UPDATE SET \
          asset_type = CASE \
              WHEN EXCLUDED.asset_type = 'UNKNOWN' AND security_profile.asset_type <> 'UNKNOWN' THEN security_profile.asset_type \
              ELSE EXCLUDED.asset_type \
          END, \
          isin = COALESCE(security_profile.isin, EXCLUDED.isin), \
          sector_key = CASE \
              WHEN ?14 AND EXCLUDED.asset_type = 'STOCK' THEN COALESCE(EXCLUDED.sector_key, security_profile.sector_key) \
              WHEN ?14 THEN EXCLUDED.sector_key \
              ELSE security_profile.sector_key \
          END, \
          country_key = CASE \
              WHEN ?14 AND EXCLUDED.asset_type = 'STOCK' THEN COALESCE(EXCLUDED.country_key, security_profile.country_key) \
              WHEN ?14 THEN EXCLUDED.country_key \
              ELSE security_profile.country_key \
          END, \
          source = CASE \
              WHEN EXCLUDED.status = 'FAILED' AND security_profile.status = 'OK' THEN security_profile.source \
              ELSE COALESCE(EXCLUDED.source, security_profile.source) \
          END, \
          as_of = CASE \
              WHEN EXCLUDED.status = 'FAILED' AND security_profile.status = 'OK' THEN security_profile.as_of \
              ELSE COALESCE(EXCLUDED.as_of, security_profile.as_of) \
          END, \
          status = CASE \
              WHEN EXCLUDED.status IN ('NO_DATA', 'FAILED') AND security_profile.status = 'OK' THEN security_profile.status \
              ELSE EXCLUDED.status \
          END, \
          last_error = CASE \
              WHEN EXCLUDED.status = 'NO_DATA' AND security_profile.status = 'OK' THEN security_profile.last_error \
              ELSE EXCLUDED.last_error \
          END, \
          last_attempt_at = EXCLUDED.last_attempt_at, \
          refreshed_at = CASE \
              WHEN EXCLUDED.status = 'FAILED' THEN security_profile.refreshed_at \
              WHEN EXCLUDED.status = 'NO_DATA' AND security_profile.status = 'OK' THEN security_profile.refreshed_at \
              ELSE EXCLUDED.refreshed_at \
          END, \
          ter_percent = COALESCE(EXCLUDED.ter_percent, security_profile.ter_percent), \
          distribution_policy = COALESCE(EXCLUDED.distribution_policy, security_profile.distribution_policy), \
          replication = COALESCE(EXCLUDED.replication, security_profile.replication), \
          domicile_country = COALESCE(EXCLUDED.domicile_country, security_profile.domicile_country), \
          updated_at = EXCLUDED.updated_at \
         RETURNING id"),
    )
    .bind(upper)
    .bind(insight.asset_type)
    .bind(&isin)
    .bind(&sector_key)
    .bind(&country_key)
    .bind(&source)
    .bind(as_of)
    .bind(status)
    .bind(now)
    .bind(ter_percent)
    .bind(&distribution_policy)
    .bind(&replication)
    .bind(&domicile_country)
    .bind(replace_slices)
    .bind(last_error)
    .bind(refreshed_at)
    .fetch_one(&mut tx)
    .await?;

    if replace_slices {
        if replace_all_slices {
            crate::db::query(crate::db::sql!(
                "DELETE FROM security_composition_slice WHERE profile_id = ?1"
            ))
            .bind(profile_id)
            .execute(&mut tx)
            .await?;
        } else {
            let kinds: BTreeSet<&'static str> = slices.iter().map(|(k, _, _)| *k).collect();
            for kind in kinds {
                crate::db::query(crate::db::sql!(
                    "DELETE FROM security_composition_slice WHERE profile_id = ?1 AND kind = ?2"
                ))
                .bind(profile_id)
                .bind(kind)
                .execute(&mut tx)
                .await?;
            }
        }
        for (kind, label, percent) in &slices {
            crate::db::query(crate::db::sql!(
                "INSERT INTO security_composition_slice (profile_id, kind, label, percent) \
                 VALUES (?1, ?2, ?3, ?4)"
            ))
            .bind(profile_id)
            .bind(*kind)
            .bind(label)
            .bind(percent)
            .execute(&mut tx)
            .await?;
        }
    }
    tx.commit().await?;
    Ok(status != "FAILED" && !preserving_ok)
}

fn collect_slices(
    target: &mut Vec<(&'static str, String, Decimal)>,
    kind: &'static str,
    source: &[WeightedSlice],
    explicit_other: Option<Decimal>,
) {
    let mut index_by_label: HashMap<String, usize> = HashMap::new();
    let push_or_sum_other = |target: &mut Vec<(&'static str, String, Decimal)>,
                             index_by_label: &mut HashMap<String, usize>,
                             percent: Decimal| {
        if let Some(&pos) = index_by_label.get("other") {
            target[pos].2 += percent;
        } else {
            let pos = target.len();
            index_by_label.insert("other".to_owned(), pos);
            target.push((kind, "other".to_owned(), percent));
        }
    };
    for slice in source {
        let (label, percent) = (slice.label.as_str(), slice.percent);
        if java_is_blank(label) || percent <= Decimal::ZERO {
            continue;
        }
        if label == "other" && kind != "COMPANY" {
            push_or_sum_other(target, &mut index_by_label, percent);
            continue;
        }
        if index_by_label.contains_key(label) {
            // Parsers already sum distinct raw labels mapping to one canonical key and
            // disambiguate known collisions; never silently add a duplicate named slice here.
            if kind != "COMPANY" {
                tracing::debug!(
                    kind,
                    label,
                    "Unexpected duplicate canonical slice during persistence; routing to other"
                );
                push_or_sum_other(target, &mut index_by_label, percent);
            }
            continue;
        }
        let pos = target.len();
        index_by_label.insert(label.to_owned(), pos);
        target.push((kind, label.to_owned(), percent));
    }
    if let Some(other_pct) = explicit_other.filter(|p| *p > Decimal::ZERO)
        && kind != "COMPANY"
    {
        push_or_sum_other(target, &mut index_by_label, other_pct);
    }
}
