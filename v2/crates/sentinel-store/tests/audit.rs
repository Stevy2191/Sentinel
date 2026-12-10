//! Database tests for the audit log hash chain and the change helper.

use anyhow::Result;
use sentinel_store::audit::{
    Actor, AuditEvent, ChainBreak, Change, ChangeAction, Origin, Outcome, REDACTED, record_change,
};
use sentinel_store::testing::TestDb;
use serde_json::{Value, json};

fn event(action: &str) -> AuditEvent<'_> {
    AuditEvent {
        action,
        outcome: Outcome::Success,
        target: Some(("host", "42")),
        detail: json!({"note": "test"}),
    }
}

async fn add(db: &TestDb, n: usize) -> Result<()> {
    for i in 0..n {
        let action = format!("test.event{i}");
        db.store
            .audit(&Actor::system("test"), &Origin::default(), &event(&action))
            .await?;
    }
    Ok(())
}

/// Lets the test change rows the way an attacker with database access might.
async fn allow_tampering(db: &TestDb) -> Result<()> {
    sqlx::query("ALTER TABLE audit_log DISABLE TRIGGER audit_log_no_update_or_delete")
        .execute(db.store.pool())
        .await?;
    Ok(())
}

fn brk(seq: i64, problem: &str) -> Option<ChainBreak> {
    Some(ChainBreak {
        chain_seq: seq,
        problem: problem.to_owned(),
    })
}

#[tokio::test]
async fn entries_form_an_intact_chain() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    assert_eq!(db.store.verify_audit_chain().await?, None, "empty log is intact");
    assert_eq!(db.store.audit_chain_head().await?, None);

    let origin = Origin {
        ip: Some("10.20.0.15".parse()?),
        request_id: Some("req-0123456789".to_owned()),
    };
    db.store
        .audit(&Actor::user(7, "admin"), &origin, &event("auth.sign_in"))
        .await?;
    add(&db, 4).await?;
    assert_eq!(db.store.verify_audit_chain().await?, None);
    let head = db.store.audit_chain_head().await?.expect("head");
    assert_eq!(head.chain_seq, 5);
    assert_eq!(head.hash.len(), 64);

    let row: (String, String, Option<String>) =
        sqlx::query_as("SELECT actor_name, host(source_ip), request_id FROM audit_log WHERE chain_seq = 1")
            .fetch_one(db.store.pool())
            .await?;
    assert_eq!(
        row,
        ("admin".into(), "10.20.0.15".into(), Some("req-0123456789".into()))
    );
    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn a_changed_entry_is_detected() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    add(&db, 5).await?;
    allow_tampering(&db).await?;
    sqlx::query("UPDATE audit_log SET actor_name = 'someone else' WHERE chain_seq = 3")
        .execute(db.store.pool())
        .await?;
    assert_eq!(db.store.verify_audit_chain().await?, brk(3, "hash"));
    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn a_changed_detail_or_time_is_detected() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    add(&db, 3).await?;
    allow_tampering(&db).await?;
    sqlx::query("UPDATE audit_log SET detail = '{\"note\":\"edited\"}' WHERE chain_seq = 2")
        .execute(db.store.pool())
        .await?;
    assert_eq!(db.store.verify_audit_chain().await?, brk(2, "hash"));

    let Some(db2) = TestDb::migrated().await? else {
        return Ok(());
    };
    add(&db2, 3).await?;
    allow_tampering(&db2).await?;
    sqlx::query("UPDATE audit_log SET at = at - interval '1 day' WHERE chain_seq = 1")
        .execute(db2.store.pool())
        .await?;
    assert_eq!(db2.store.verify_audit_chain().await?, brk(1, "hash"));
    db2.drop_db().await?;
    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn a_removed_entry_is_detected() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    add(&db, 5).await?;
    allow_tampering(&db).await?;
    sqlx::query("DELETE FROM audit_log WHERE chain_seq = 2")
        .execute(db.store.pool())
        .await?;
    assert_eq!(db.store.verify_audit_chain().await?, brk(2, "gap"));
    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn a_rewritten_entry_breaks_the_next_link() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    add(&db, 5).await?;
    allow_tampering(&db).await?;
    // Change row 3 and recompute its own hash so it looks valid on its own;
    // row 4 still points at the old hash.
    sqlx::query("UPDATE audit_log SET actor_name = 'someone else' WHERE chain_seq = 3")
        .execute(db.store.pool())
        .await?;
    sqlx::query(
        "UPDATE audit_log a SET hash = sha256(a.prev_hash || audit_log_canonical(a)) WHERE chain_seq = 3",
    )
    .execute(db.store.pool())
    .await?;
    assert_eq!(db.store.verify_audit_chain().await?, brk(4, "link"));
    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn client_supplied_hashes_and_times_are_ignored() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    sqlx::query(
        "INSERT INTO audit_log (at, actor_kind, actor_name, action, outcome, prev_hash, hash, chain_seq)
         VALUES ('2000-01-01Z', 'system', 'x', 'forged', 'success', $1, $1, 99)",
    )
    .bind(vec![7u8; 32])
    .execute(db.store.pool())
    .await?;
    let (seq, year): (i64, f64) =
        sqlx::query_as("SELECT chain_seq, extract(year FROM at)::float8 FROM audit_log")
            .fetch_one(db.store.pool())
            .await?;
    assert_eq!(seq, 1);
    assert!(year > 2020.0);
    assert_eq!(db.store.verify_audit_chain().await?, None);
    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn concurrent_writers_keep_one_chain() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut tasks = Vec::new();
    for i in 0..40 {
        let store = db.store.clone();
        tasks.push(tokio::spawn(async move {
            let action = format!("test.concurrent{i}");
            store
                .audit(&Actor::system("test"), &Origin::default(), &event(&action))
                .await
        }));
    }
    for t in tasks {
        t.await??;
    }
    assert_eq!(db.store.verify_audit_chain().await?, None);
    assert_eq!(db.store.audit_chain_head().await?.map(|h| h.chain_seq), Some(40));
    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn record_change_writes_history_and_audit_in_the_callers_transaction() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let admin = Actor::user(1, "admin");
    let origin = Origin {
        ip: None,
        request_id: Some("req-abcdefgh".to_owned()),
    };
    let before = json!({"name": "core-sw-01", "interval": 60, "snmp": {"community": "public"}});
    let after = json!({"name": "core-sw-01", "interval": 30, "snmp": {"community": "s3cret"}});

    let mut tx = db.store.pool().begin().await?;
    let rec = record_change(
        &mut tx,
        &admin,
        &origin,
        &Change {
            object_type: "host",
            object_id: "42",
            action: ChangeAction::Update,
            before: Some(before.clone()),
            after: Some(after.clone()),
        },
    )
    .await?;
    tx.commit().await?;

    let change_id = rec.change_id.expect("recorded");
    let (b, a, d, req): (Value, Value, Value, Option<String>) =
        sqlx::query_as("SELECT before, after, diff, request_id FROM config_changes WHERE id = $1")
            .bind(change_id)
            .fetch_one(db.store.pool())
            .await?;
    assert_eq!(b["snmp"]["community"], REDACTED);
    assert_eq!(a["snmp"]["community"], REDACTED);
    assert!(!format!("{b}{a}{d}").contains("s3cret") && !format!("{b}{a}{d}").contains("public"));
    assert_eq!(
        d,
        json!([
            {"path": "interval", "before": 60, "after": 30},
            {"path": "snmp.community", "before": REDACTED, "after": REDACTED},
        ]),
        "the changed secret is listed without its value"
    );
    assert_eq!(req.as_deref(), Some("req-abcdefgh"));

    let (action, target, detail): (String, String, Value) =
        sqlx::query_as("SELECT action, target_type || ':' || target_id, detail FROM audit_log WHERE id = $1")
            .bind(rec.audit_id)
            .fetch_one(db.store.pool())
            .await?;
    assert_eq!(action, "host.update");
    assert_eq!(target, "host:42");
    assert_eq!(detail["change_id"], change_id);

    // Rolled back with the change: nothing is left behind.
    let mut tx = db.store.pool().begin().await?;
    record_change(
        &mut tx,
        &admin,
        &origin,
        &Change {
            object_type: "host",
            object_id: "43",
            action: ChangeAction::Delete,
            before: Some(before.clone()),
            after: None,
        },
    )
    .await?;
    tx.rollback().await?;
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM config_changes WHERE object_id = '43'")
        .fetch_one(db.store.pool())
        .await?;
    assert_eq!(n, 0);

    // An update that changes nothing records nothing.
    let mut conn = db.store.pool().acquire().await?;
    let none = record_change(
        &mut conn,
        &admin,
        &origin,
        &Change {
            object_type: "host",
            object_id: "42",
            action: ChangeAction::Update,
            before: Some(after.clone()),
            after: Some(after),
        },
    )
    .await?;
    assert_eq!(none.change_id, None);
    drop(conn);
    assert_eq!(db.store.verify_audit_chain().await?, None);
    Ok(db.drop_db().await?)
}
