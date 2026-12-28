//! The days a recurring downtime is on, also when the clocks change.

use anyhow::Result;
use sentinel_store::testing::TestDb;

/// `YYYY-MM-DD HH:MM to HH:MM` in UTC, of a pattern between two days.
async fn days(db: &TestDb, pattern: &str, from: &str, to: &str) -> Result<Vec<String>> {
    // A pattern: repeats, days, week, from, to, time zone.
    let p: Vec<&str> = pattern.split(' ').collect();
    Ok(sqlx::query_scalar(
        "WITH s AS (
            INSERT INTO downtime_series (reason, repeats, days, week, from_time, to_time, time_zone,
                                         first_day, author)
            VALUES ('x', $1, string_to_array($2, ','), nullif($3, '-')::int, $4, $5, $6,
                    '2026-01-01', 'x')
            RETURNING *)
         SELECT d.day || ' ' || to_char(d.starts_at AT TIME ZONE 'UTC', 'DD HH24:MI') || ' to '
                || to_char(d.ends_at AT TIME ZONE 'UTC', 'DD HH24:MI')
         FROM s, downtime_series_days(s::downtime_series, $7::text::date, $8::text::date) d
         ORDER BY d.day",
    )
    .bind(p[0])
    .bind(p[1].trim_matches('-'))
    .bind(p[2])
    .bind(p[3])
    .bind(p[4])
    .bind(p[5])
    .bind(from)
    .bind(to)
    .fetch_all(db.store.pool())
    .await?)
}

#[tokio::test]
async fn days_and_clock_changes() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let cases: [(&str, &str, &str, &[&str]); 9] = [
        // 22:00 stays 22:00 when daylight saving time begins (March 8).
        (
            "daily - - 22:00 02:00 America/Chicago",
            "2026-03-06",
            "2026-03-08",
            &[
                "2026-03-06 07 04:00 to 07 08:00",
                "2026-03-07 08 04:00 to 08 08:00",
                "2026-03-08 09 03:00 to 09 07:00",
            ],
        ),
        // 02:00 to 03:00 does not happen that day.
        (
            "daily - - 02:15 02:45 America/Chicago",
            "2026-03-07",
            "2026-03-07",
            &["2026-03-07 07 08:15 to 07 08:45"],
        ),
        (
            "daily - - 02:30 03:00 America/Chicago",
            "2026-03-08",
            "2026-03-08",
            &[],
        ),
        // 01:00 to 02:00 happens twice on November 1: both are covered.
        (
            "daily - - 01:15 01:45 America/Chicago",
            "2026-11-01",
            "2026-11-02",
            &[
                "2026-11-01 01 06:15 to 01 07:45",
                "2026-11-02 02 07:15 to 02 07:45",
            ],
        ),
        // Until midnight.
        (
            "weekly mon,fri - 20:00 24:00 UTC",
            "2026-06-01",
            "2026-06-07",
            &[
                "2026-06-01 01 20:00 to 02 00:00",
                "2026-06-05 05 20:00 to 06 00:00",
            ],
        ),
        // The 2nd Tuesday, also when the month begins on one.
        (
            "monthly tue 2 22:00 02:00 UTC",
            "2026-08-01",
            "2026-09-30",
            &[
                "2026-08-11 11 22:00 to 12 02:00",
                "2026-09-08 08 22:00 to 09 02:00",
            ],
        ),
        // The last Sunday, the 4th or the 5th.
        (
            "monthly sun -1 01:00 02:00 UTC",
            "2026-02-01",
            "2026-03-31",
            &[
                "2026-02-22 22 01:00 to 22 02:00",
                "2026-03-29 29 01:00 to 29 02:00",
            ],
        ),
        // Not before its first day.
        (
            "daily - - 01:00 02:00 UTC",
            "2025-12-30",
            "2026-01-01",
            &["2026-01-01 01 01:00 to 01 02:00"],
        ),
        ("monthly tue 2 22:00 02:00 UTC", "2026-09-09", "2026-09-30", &[]),
    ];
    for (pattern, from, to, expected) in cases {
        assert_eq!(days(&db, pattern, from, to).await?, expected, "{pattern}");
    }
    db.drop_db().await?;
    Ok(())
}
