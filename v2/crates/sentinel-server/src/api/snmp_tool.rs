//! `/api/v2/hosts/{id}/tools/snmp`: asks a host's device for a value or for
//! everything below a name, and shows it with the names of the MIB library
//! (phase 3, G4). It needs `tools.use` on the host, only goes to the address
//! and with the credential that Sentinel uses for it, and only reads.
//! Developer notes: `v2/docs/dev/mibs.md`.

use std::net::SocketAddr;
use std::time::{Duration, Instant};

use axum::extract::{Path, State};
use axum::routing::post;
use axum::{Json, Router};
use sentinel_mibs::Mibs;
use sentinel_snmp::{Device, Limits, Oid, Value};
use sentinel_store::audit::{self, AuditEvent, Outcome};
use sentinel_store::snmp_devices;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::Semaphore;
use utoipa::ToSchema;

use super::auth::{Caller, field_error};
use super::{ApiError, ApiJson, AppState};
use crate::access::Permission;
use crate::{credentials, mibs};

/// At the same time, for everyone together.
static SLOTS: Semaphore = Semaphore::const_new(2);
/// How long one takes at most.
const LONGEST: Duration = Duration::from_secs(25);
/// Values in an answer.
const MOST: usize = 2_000;

/// Routes nested under `/api/v2/hosts`.
pub fn host_routes() -> Router<AppState> {
    Router::new().route("/{id}/tools/snmp", post(ask))
}

/// What to ask.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SnmpAsk {
    /// A number or a name: `1.3.6.1.2.1.1`, `sysDescr`, `IF-MIB::ifDescr.7`.
    pub at: String,
    /// Everything below it, and not only this value.
    #[serde(default)]
    pub walk: bool,
}

/// What came back.
#[derive(Debug, Serialize, ToSchema)]
pub struct SnmpReply {
    /// The device answered to the end.
    pub ok: bool,
    /// How it went.
    pub message: String,
    /// The credential.
    pub credential: String,
    /// How long it took (ms).
    pub took_ms: u64,
    /// The values, in the order of the device (2,000 at most).
    pub values: Vec<SnmpValue>,
    /// There is more than what is here.
    pub more: bool,
}

/// A value of a device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct SnmpValue {
    /// Its number.
    pub oid: String,
    /// Its name: `IF-MIB::ifDescr.7`.
    pub name: String,
    /// The value, as its MIB wants it shown.
    pub value: String,
    /// Its unit.
    pub unit: String,
    /// `number`, `counter`, `time`, `text`, `bytes`, `oid` or `address`.
    pub kind: String,
}

/// Bytes with colons between them, as for a MAC address.
fn hex(bytes: &[u8]) -> String {
    let all: Vec<String> = bytes.iter().map(|b| format!("{b:02x}")).collect();
    all.join(":")
}

/// Hundredths of a second in words.
fn time(ticks: u32) -> String {
    let s = ticks / 100;
    let (days, h, m, s) = (s / 86_400, s / 3_600 % 24, s / 60 % 60, s % 60);
    match days {
        0 => format!("{h}:{m:02}:{s:02}"),
        1 => format!("1 day {h}:{m:02}:{s:02}"),
        _ => format!("{days} days {h}:{m:02}:{s:02}"),
    }
}

fn is_text(bytes: &[u8]) -> bool {
    let bytes = bytes.strip_suffix(b"\0").unwrap_or(bytes);
    std::str::from_utf8(bytes).is_ok_and(|s| {
        s.chars()
            .all(|c| !c.is_control() || matches!(c, '\r' | '\n' | '\t'))
    })
}

/// A value as a person wants to see it, and its kind.
pub(super) fn show(library: &Mibs, oid: &[u32], value: &Value) -> SnmpValue {
    let number = |n: i64| library.show_number(oid, n).unwrap_or_else(|| n.to_string());
    let (text, kind) = match value {
        Value::Int(n) => (number(*n), "number"),
        Value::Gauge(n) => (i64::try_from(*n).map_or_else(|_| n.to_string(), number), "number"),
        Value::Float(f) => (f.to_string(), "number"),
        Value::Counter32(n) => (n.to_string(), "counter"),
        Value::Counter64(n) => (n.to_string(), "counter"),
        Value::Ticks(n) => (time(*n), "time"),
        Value::Ip(ip) => (ip.to_string(), "address"),
        Value::Oid(o) => (library.name(o.arcs()).to_string(), "oid"),
        Value::Bytes(b) => match library.show_bytes(oid, b) {
            Some(s) if !s.chars().any(char::is_control) => (s, "text"),
            _ if is_text(b) => (value.text().unwrap_or_default(), "text"),
            _ => (hex(b), "bytes"),
        },
    };
    let entry = library.entry_of(oid);
    let secret = sentinel_profiles::format::secret(oid);
    let called = |e: &sentinel_mibs::Entry| mibs::names_secret(&e.name);
    let hidden = secret.is_some() || matches!(value, Value::Bytes(_)) && entry.as_ref().is_some_and(called);
    // The row can be called by the password.
    let by_secret = |e: &sentinel_mibs::Entry| e.index.iter().any(|i| mibs::names_secret(i));
    let row = match &entry {
        Some(e) if by_secret(e) => library.name(oid).row.len(),
        _ => 0,
    };
    let oid = secret.unwrap_or_else(|| &oid[..oid.len() - row]);
    SnmpValue {
        oid: oid.iter().map(ToString::to_string).collect::<Vec<_>>().join("."),
        name: library.name(oid).to_string(),
        value: if hidden {
            "(hidden: this may be a password)".to_owned()
        } else {
            text.chars().take(2_000).collect()
        },
        unit: entry.map(|e| e.units).unwrap_or_default(),
        kind: kind.to_owned(),
    }
}

/// A host's device, ready to be asked with the credential that works for it.
pub(super) struct Reached {
    /// The device.
    pub device: Device,
    /// Its host's name.
    pub host: String,
    /// The credential's name.
    pub credential: String,
}

/// Connects to the device of a host as a poll would, and writes `event` to
/// the audit log. The caller has checked who may.
pub(super) async fn reach(
    state: &AppState,
    caller: &Caller,
    host: i64,
    (action, detail): (&str, serde_json::Value),
    limits: Limits,
) -> Result<Result<Reached, sentinel_snmp::SnmpError>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let known = snmp_devices::get(&mut conn, host)
        .await
        .map_err(ApiError::internal)?
        .and_then(|d| d.credential)
        .ok_or_else(|| {
            ApiError::Conflict("The device of this host has not answered over SNMP yet.".to_owned())
        })?;
    let trial = credentials::trial(&mut conn, &state.settings, host, known.0)
        .await
        .map_err(super::credentials::error)?;
    audit::audit(
        &mut conn,
        &caller.actor(),
        &caller.origin(),
        &AuditEvent {
            action,
            outcome: Outcome::Success,
            target: Some(("host", &host.to_string())),
            detail,
        },
    )
    .await
    .map_err(ApiError::internal)?;
    drop(conn);
    let address = sentinel_probes::resolve(&trial.to, Duration::from_secs(5))
        .await
        .map_err(|e| ApiError::Conflict(format!("{e}.")))?;
    let to = SocketAddr::new(address, trial.port);
    let device = state.snmp.device(to, &trial.login, limits).await;
    Ok(device.map(|device| Reached {
        device,
        host: trial.name,
        credential: known.1,
    }))
}

/// Asks the host's device for one value, or for everything below a name.
/// Nothing is kept.
#[utoipa::path(post, path = "/api/v2/hosts/{id}/tools/snmp", tag = "hosts", request_body = SnmpAsk,
    params(("id" = i64, Path, description = "Host id")),
    responses((status = 200, description = "What came back", body = SnmpReply),
              (status = 403, description = "Needs tools.use", body = super::ErrorBody),
              (status = 404, description = "No such host", body = super::ErrorBody),
              (status = 409, description = "The device never answered over SNMP", body = super::ErrorBody),
              (status = 422, description = "No such name", body = super::ErrorBody),
              (status = 503, description = "Too many at once", body = super::ErrorBody)))]
pub async fn ask(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<SnmpAsk>,
) -> Result<Json<SnmpReply>, ApiError> {
    caller
        .require_on_host(&state.store, Permission::ToolsUse, id)
        .await?;
    let library = mibs::current(&state.store).await.map_err(super::mibs::failed)?;
    let at = super::mibs::number(&library, &body.at)
        .filter(|n| n.len() > 1)
        .ok_or_else(|| {
            field_error(
                "at",
                "No MIB has this name. Add its MIB file, or give the number.",
            )
        })?;
    let _slot = SLOTS.try_acquire().map_err(|_| {
        ApiError::Unavailable("Other tools are still running. Try again in a few seconds.".to_owned())
    })?;
    let limits = Limits {
        deadline: LONGEST,
        values: MOST,
        ..Limits::quick()
    };
    let start = Instant::now();
    let detail = json!({ "at": library.name(&at).to_string(), "walk": body.walk });
    let mut reached = match reach(&state, &caller, id, ("tools.snmp", detail), limits).await? {
        Ok(r) => r,
        Err(e) => {
            return Ok(Json(SnmpReply {
                ok: false,
                message: e.to_string(),
                credential: String::new(),
                took_ms: 0,
                values: Vec::new(),
                more: false,
            }));
        }
    };
    let oid = Oid::from_slice(&at);
    let (got, more, error) = if body.walk {
        match reached.device.walk(&oid).await {
            Ok(w) => (w.values, !w.complete, None),
            Err(e) => (Vec::new(), false, Some(e)),
        }
    } else {
        // `sysDescr` means `sysDescr.0`.
        let mut single = at.clone();
        single.push(0);
        match reached.device.get(&[oid, Oid::from_slice(&single)]).await {
            Ok(v) => (v.into_iter().collect(), false, None),
            Err(e) => (Vec::new(), false, Some(e)),
        }
    };
    let message = match &error {
        Some(e) => e.to_string(),
        None if got.is_empty() && body.walk => format!("{} has nothing below it.", reached.host),
        None if got.is_empty() => {
            format!("{} has no value here. There may be some below it.", reached.host)
        }
        None if more => format!("{} has more. These are the first {}.", reached.host, got.len()),
        None if got.len() == 1 => format!("{} gave 1 value.", reached.host),
        None => format!("{} gave {} values.", reached.host, got.len()),
    };
    Ok(Json(SnmpReply {
        ok: error.is_none(),
        message,
        credential: reached.credential,
        took_ms: u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
        values: got.iter().map(|(o, v)| show(&library, o.arcs(), v)).collect(),
        more,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_shown_for_people() {
        let library = Mibs::read(&[]).expect("reads");
        let shown = |at: &str, v: Value| {
            let oid = super::super::mibs::number(&library, at).expect("known");
            let s = show(&library, &oid, &v);
            (s.value, s.unit, s.kind)
        };
        let is = |a: &str, b: &str, c: &str| (a.to_owned(), b.to_owned(), c.to_owned());
        assert_eq!(shown("ifOperStatus.3", Value::Int(1)), is("up (1)", "", "number"));
        assert_eq!(
            shown("sysUpTime.0", Value::Ticks(9_000_000)),
            is("1 day 1:00:00", "", "time")
        );
        assert_eq!(
            shown("ifPhysAddress.3", Value::Bytes(vec![0, 1, 2, 0xab, 4, 5])),
            is("00:01:02:ab:04:05", "", "text")
        );
        assert_eq!(
            shown("upsEstimatedMinutesRemaining.0", Value::Gauge(38)),
            is("38", "minutes", "number")
        );
        let sys = "1.3.6.1.2.1.31.1.1".parse::<Oid>().expect("an OID");
        assert_eq!(
            shown("sysObjectID.0", Value::Oid(sys)),
            is("IF-MIB::ifXTable", "", "oid")
        );
        // Nothing is known about these.
        assert_eq!(
            shown("1.3.6.1.4.1.99.1", Value::Bytes(vec![0xff, 0])),
            is("ff:00", "", "bytes")
        );
        assert_eq!(
            shown("1.3.6.1.4.1.99.1", Value::Bytes(b"Fan 1\0".to_vec())),
            is("Fan 1", "", "text")
        );
        // The communities of a device are nobody's business.
        for at in [
            "1.3.6.1.6.3.18.1.1.1.2.65",
            "1.3.6.1.6.3.16.1.2.1.3.2.65",
            "1.3.6.1.2.1.47.1.2.1.1.4.1",
        ] {
            let (value, ..) = shown(at, Value::Bytes(b"public@10".to_vec()));
            assert!(!value.contains("public"), "{value}");
        }
        // Nor the shared secrets of a switch, which no MIB here names.
        for at in [
            "4413.1.1.8.1.7.1.8.1",
            "4526.11.18.1.2.1.4.1",
            "4413.1.1.1.2.6.2.1.2.1",
        ] {
            let (value, ..) = shown(&format!("1.3.6.1.4.1.{at}"), Value::Bytes(b"example".to_vec()));
            assert!(value.contains("hidden"), "{at}: {value}");
        }
        let (value, ..) = shown("1.3.6.1.4.1.4413.1.1.1.1.1.3.0", Value::Bytes(b"ES-48".to_vec()));
        assert_eq!(value, "ES-48");
        // Nor what a row of such a table is called: "A" is 65.
        let at = "1.3.6.1.6.3.18.1.1.1.2.65".parse::<Oid>().expect("an OID");
        let s = show(&library, at.arcs(), &Value::Int(4));
        assert_eq!(
            (s.oid.as_str(), s.value.contains("hidden")),
            ("1.3.6.1.6.3.18", true)
        );
        assert!(!s.name.contains("65"), "{}", s.name);
    }

    const DOOR: &str = r#"EXAMPLE-DOOR-MIB DEFINITIONS ::= BEGIN
IMPORTS OBJECT-TYPE, Integer32, enterprises FROM SNMPv2-SMI
        DisplayString FROM SNMPv2-TC;
exDoor OBJECT IDENTIFIER ::= { enterprises 32473 8 }
exDoorServerKey OBJECT-TYPE
    SYNTAX DisplayString MAX-ACCESS read-only STATUS current
    DESCRIPTION "A password." ::= { exDoor 1 }
exDoorKeyLength OBJECT-TYPE
    SYNTAX Integer32 MAX-ACCESS read-only STATUS current
    DESCRIPTION "How long that is." ::= { exDoor 2 }
exDoorTable OBJECT-TYPE
    SYNTAX SEQUENCE OF ExDoorEntry MAX-ACCESS not-accessible STATUS current
    DESCRIPTION "By password." ::= { exDoor 3 }
exDoorEntry OBJECT-TYPE
    SYNTAX ExDoorEntry MAX-ACCESS not-accessible STATUS current
    DESCRIPTION "One." INDEX { exDoorSecret } ::= { exDoorTable 1 }
ExDoorEntry ::= SEQUENCE { exDoorSecret DisplayString, exDoorState Integer32 }
exDoorSecret OBJECT-TYPE
    SYNTAX DisplayString MAX-ACCESS not-accessible STATUS current
    DESCRIPTION "A password." ::= { exDoorEntry 1 }
exDoorState OBJECT-TYPE
    SYNTAX Integer32 MAX-ACCESS read-only STATUS current
    DESCRIPTION "How it is." ::= { exDoorEntry 2 }
END
"#;

    #[test]
    fn a_mib_can_name_a_password() {
        let door = sentinel_mibs::Text {
            file: "door.mib".to_owned(),
            modules: vec!["EXAMPLE-DOOR-MIB".to_owned()],
            text: DOOR.into(),
        };
        let library = Mibs::read(&[door]).expect("reads");
        let at = |below: &[u32]| [&[1, 3, 6, 1, 4, 1, 32473, 8], below].concat();
        let key = show(&library, &at(&[1, 0]), &Value::Bytes(b"example".to_vec()));
        assert!(key.value.contains("hidden"), "{key:?}");
        assert!(mibs::secret(&library, &at(&[1, 0])));
        assert_eq!(show(&library, &at(&[2, 0]), &Value::Int(7)).value, "7");
        assert!(!mibs::secret(&library, &at(&[2, 0])));
        // The row is called "AB", which is the password.
        let row = show(&library, &at(&[3, 1, 2, 2, 65, 66]), &Value::Int(1));
        assert_eq!(
            (row.value.as_str(), row.oid.as_str()),
            ("1", "1.3.6.1.4.1.32473.8.3.1.2")
        );
    }
}
