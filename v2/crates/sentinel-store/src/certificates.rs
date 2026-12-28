//! TLS certificates that scans found (migration 0143). Developer notes:
//! `v2/docs/dev/discovery.md`.

use sqlx::PgConnection;

use crate::StoreError;

/// What a port showed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Certificate {
    /// Address.
    pub address: String,
    /// Port.
    pub port: i32,
    /// The name that was asked for.
    pub name: String,
    /// Whom it is for, as it says.
    pub subject: String,
    /// Who signed it.
    pub issuer: String,
    /// DNS names and addresses it is for.
    pub names: Vec<String>,
    /// When it ends (Unix seconds).
    pub not_after: i64,
    /// Such as `RSA 2048`.
    pub key: String,
    /// What is weak about it, in words.
    pub weak: Vec<String>,
    /// It signed itself.
    pub self_signed: bool,
    /// Why it is not trusted for that name.
    pub problem: Option<String>,
}

/// One that was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// Id.
    pub id: i64,
    /// What it showed.
    pub is: Certificate,
    /// The host with this address.
    pub host: Option<(i64, String)>,
    /// That host has a check for it.
    pub watched: bool,
    /// When it was seen last (Unix seconds).
    pub last_seen: i64,
}

/// Those found, the one that ends first on top; with `ids` only these.
pub async fn found(conn: &mut PgConnection, ids: Option<&[i64]>) -> Result<Vec<Row>, StoreError> {
    Ok(sqlx::query!(
        r#"SELECT c.id, host(c.address) AS "address!", c.port, c.name, c.subject, c.issuer, c.names,
                  extract(epoch FROM c.not_after)::BIGINT AS "not_after!", c.key, c.weak, c.self_signed, c.problem,
                  extract(epoch FROM c.last_seen)::BIGINT AS "last_seen!", h.id AS "host_id?", h.name AS "host?",
                  EXISTS (SELECT 1 FROM services s WHERE s.host_id = h.id AND s.kind = 'tls'
                          AND coalesce(s.params ->> 'port', '443') = c.port::TEXT) AS "watched!"
           FROM found_certificates c
           LEFT JOIN LATERAL (SELECT id, name FROM hosts WHERE address = c.address OR c.address = ANY(addresses)
                              ORDER BY address IS DISTINCT FROM c.address, id LIMIT 1) h ON true
           WHERE $1::BIGINT[] IS NULL OR c.id = ANY($1)
           ORDER BY c.not_after, c.address, c.port"#,
        ids
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| Row {
        id: r.id,
        host: r.host_id.zip(r.host),
        watched: r.watched,
        last_seen: r.last_seen,
        is: Certificate {
            address: r.address,
            port: r.port,
            name: r.name,
            subject: r.subject,
            issuer: r.issuer,
            names: r.names,
            not_after: r.not_after,
            key: r.key,
            weak: r.weak,
            self_signed: r.self_signed,
            problem: r.problem,
        },
    })
    .collect())
}

/// Keeps what a port showed, in place of what it showed before.
pub async fn keep(conn: &mut PgConnection, c: &Certificate, scan: i64, at: i64) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO found_certificates (address, port, name, subject, issuer, names, not_after, key, weak, self_signed,
                                         problem, scan_id, first_seen, last_seen)
         VALUES ($1::TEXT::INET, $2, $3, $4, $5, $6, to_timestamp($7::BIGINT), $8, $9, $10, $11,
                 (SELECT id FROM scans WHERE id = $12), to_timestamp($13::BIGINT), to_timestamp($13::BIGINT))
         ON CONFLICT (address, port) DO UPDATE SET name = excluded.name, subject = excluded.subject,
             issuer = excluded.issuer, names = excluded.names, not_after = excluded.not_after, key = excluded.key,
             weak = excluded.weak, self_signed = excluded.self_signed, problem = excluded.problem,
             scan_id = excluded.scan_id, last_seen = excluded.last_seen",
        c.address,
        c.port,
        c.name,
        c.subject,
        c.issuer,
        &c.names,
        c.not_after,
        c.key,
        &c.weak,
        c.self_signed,
        c.problem,
        scan,
        at
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Forgets those that nobody has seen for 30 days.
pub async fn purge(conn: &mut PgConnection, at: i64) -> Result<(), StoreError> {
    sqlx::query!(
        "DELETE FROM found_certificates WHERE last_seen < to_timestamp($1::BIGINT) - INTERVAL '30 days'",
        at
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// The DNS names of hosts, by their address.
pub async fn dns_names(conn: &mut PgConnection) -> Result<Vec<(String, String)>, StoreError> {
    Ok(sqlx::query!(
        r#"SELECT host(address) AS "address!", dns_name AS "name!" FROM hosts
           WHERE address IS NOT NULL AND dns_name IS NOT NULL"#
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| (r.address, r.name))
    .collect())
}
