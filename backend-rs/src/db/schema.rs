//! The tables and columns the migrations create, one line each (`schema.tsv`): what
//! `SqliteDb::verify_schema` checks a database against, and where decimal scales come from.

/// The schema an empty database has after every migration.
pub const EXPECTED: &str = include_str!("schema.tsv");

#[cfg(test)]
mod tests {
    /// Columns created before the rule; a new timestamp column is `timestamptz`.
    const LEGACY_TIMESTAMP: &[&str] = &[
        "account.deleted_at",
        "oauth2_authorization.access_token_expires_at",
        "oauth2_authorization.access_token_issued_at",
        "oauth2_authorization.authorization_code_expires_at",
        "oauth2_authorization.authorization_code_issued_at",
        "oauth2_authorization.device_code_expires_at",
        "oauth2_authorization.device_code_issued_at",
        "oauth2_authorization.oidc_id_token_expires_at",
        "oauth2_authorization.oidc_id_token_issued_at",
        "oauth2_authorization.refresh_token_expires_at",
        "oauth2_authorization.refresh_token_issued_at",
        "oauth2_authorization.user_code_expires_at",
        "oauth2_authorization.user_code_issued_at",
        "oauth2_registered_client.client_id_issued_at",
        "oauth2_registered_client.client_secret_expires_at",
    ];

    #[test]
    fn new_timestamp_columns_carry_a_time_zone() {
        let naive: Vec<String> = super::EXPECTED
            .lines()
            .filter_map(|line| match line.split('\t').collect::<Vec<_>>()[..] {
                ["column", table, column, "timestamp"] => Some(format!("{table}.{column}")),
                _ => None,
            })
            .collect();
        let new: Vec<&String> = naive
            .iter()
            .filter(|c| !LEGACY_TIMESTAMP.contains(&c.as_str()))
            .collect();
        assert!(
            new.is_empty(),
            "use TIMESTAMPTZ (docs/conventions/database.md): {new:?}"
        );
    }
}
