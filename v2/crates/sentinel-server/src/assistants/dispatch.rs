//! Asks Sentinel's own API in the name of somebody, without the network. The
//! same handlers answer as for the web app, so nothing here decides who may
//! do what.

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode, header};
use futures_util::future::BoxFuture;
use serde_json::{Map, Value, json};
use tower::ServiceExt as _;

use super::spec::{BASE, reference};
use crate::api::auth::{ActAs, Caller};
use crate::api::{self, AppState};

/// The most an answer may be.
const MAX_ANSWER: usize = 16 * 1024 * 1024;

/// A request to the API.
#[derive(Debug, Clone, Default)]
pub struct Ask {
    /// `GET`, `POST`, ...
    pub method: String,
    /// Below `/api/v2`.
    pub path: String,
    /// The query, name by name.
    pub query: Map<String, Value>,
    /// The body.
    pub body: Option<Value>,
}

impl Ask {
    /// Reads something.
    pub fn get(path: impl Into<String>) -> Self {
        Self {
            method: "GET".to_owned(),
            path: path.into(),
            ..Self::default()
        }
    }

    /// With this in the query.
    pub fn with(mut self, name: &str, value: impl Into<Value>) -> Self {
        self.query.insert(name.to_owned(), value.into());
        self
    }

    fn uri(&self) -> String {
        let mut uri = format!("{BASE}{}", self.path);
        let mut query = url::form_urlencoded::Serializer::new(String::new());
        for (k, v) in &self.query {
            match v {
                Value::Null => {}
                Value::String(s) => {
                    query.append_pair(k, s);
                }
                other => {
                    query.append_pair(k, &other.to_string());
                }
            }
        }
        let query = query.finish();
        if !query.is_empty() {
            uri.push('?');
            uri.push_str(&query);
        }
        uri
    }
}

/// What the API said.
#[derive(Debug, Clone)]
pub struct Answer {
    /// The status.
    pub status: StatusCode,
    /// The body.
    pub body: Value,
}

impl Answer {
    /// It worked.
    pub fn ok(&self) -> bool {
        self.status.is_success()
    }

    /// Why not, in words, with what is wrong in which field.
    pub fn why(&self) -> String {
        let e = &self.body["error"];
        let mut why = e["message"]
            .as_str()
            .map_or_else(|| format!("Sentinel answered {}.", self.status), str::to_owned);
        for (field, wrong) in e["fields"].as_object().into_iter().flatten() {
            why.push_str(&format!(" {field}: {}", wrong.as_str().unwrap_or_default()));
        }
        why
    }
}

/// Asks. Boxed, because the API that answers has the endpoint in it that
/// calls this.
pub fn ask<'a>(state: &'a AppState, caller: &'a Caller, ask: &'a Ask) -> BoxFuture<'a, Answer> {
    Box::pin(async move {
        let failed = |status: StatusCode, why: &str| Answer {
            status,
            body: json!({ "error": { "code": "assistant", "message": why } }),
        };
        let mut req = Request::builder().method(ask.method.as_str()).uri(ask.uri());
        if ask.body.is_some() {
            req = req.header(header::CONTENT_TYPE, "application/json");
        }
        let body = ask
            .body
            .as_ref()
            .map_or_else(Body::empty, |b| Body::from(b.to_string()));
        let Ok(mut req) = req.body(body) else {
            return failed(StatusCode::BAD_REQUEST, "This is not a path of the API.");
        };
        req.extensions_mut().insert(caller.client.clone());
        req.extensions_mut().insert(ActAs(caller.clone()));
        let router: Router = Router::new().nest(BASE, api::routes()).with_state(state.clone());
        let Ok(res) = router.oneshot(req).await;
        let status = res.status();
        match to_bytes(res.into_body(), MAX_ANSWER).await {
            Ok(b) if b.is_empty() => Answer {
                status,
                body: Value::Null,
            },
            Ok(b) => Answer {
                status,
                body: serde_json::from_slice(&b)
                    .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&b).into_owned())),
            },
            Err(_) => failed(StatusCode::PAYLOAD_TOO_LARGE, "The answer is too large."),
        }
    })
}

/// Puts what earlier steps made where `{step1.id}` stands.
pub fn fill(value: &Value, made: &[Value]) -> Result<Value, String> {
    Ok(match value {
        Value::String(s) => match reference(s) {
            Some((step, field)) => look_up(step, field, made)?,
            None => value.clone(),
        },
        Value::Array(items) => Value::Array(items.iter().map(|v| fill(v, made)).collect::<Result<_, _>>()?),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, v)| Ok((k.clone(), fill(v, made)?)))
                .collect::<Result<_, String>>()?,
        ),
        other => other.clone(),
    })
}

/// The same in a path. Only an id or a plain word may go in one.
pub fn fill_path(path: &str, made: &[Value]) -> Result<String, String> {
    path.split('/')
        .map(|s| match reference(s) {
            None => Ok(s.to_owned()),
            Some((step, field)) => match look_up(step, field, made)? {
                Value::Number(n) => Ok(n.to_string()),
                Value::String(w)
                    if !w.is_empty()
                        && w.bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') =>
                {
                    Ok(w)
                }
                _ => Err(format!("{s} is not an id.")),
            },
        })
        .collect::<Result<Vec<_>, _>>()
        .map(|s| s.join("/"))
}

fn look_up(step: usize, field: &str, made: &[Value]) -> Result<Value, String> {
    let of = made
        .get(step - 1)
        .ok_or_else(|| format!("Step {step} does not come before this one."))?;
    field
        .split('.')
        .try_fold(of, |v, part| match part.parse::<usize>() {
            Ok(i) if v.is_array() => v.get(i),
            _ => v.get(part),
        })
        .filter(|v| !v.is_null())
        .cloned()
        .ok_or_else(|| format!("Step {step} did not answer with {field}."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_step_made_goes_into_the_next() {
        let made = [json!({"id": 7, "name": "a/b", "hosts": [{"id": 9}]}), Value::Null];
        assert_eq!(
            fill(
                &json!({"folder_id": "{step1.id}", "hosts": ["{step1.hosts.0.id}"], "note": "{step1.id} no"}),
                &made
            ),
            Ok(json!({"folder_id": 7, "hosts": [9], "note": "{step1.id} no"}))
        );
        assert_eq!(
            fill_path("/hosts/{step1.id}/services", &made).as_deref(),
            Ok("/hosts/7/services")
        );
        assert!(fill_path("/hosts/{step1.name}", &made).is_err());
        assert!(fill_path("/hosts/{step2.id}", &made).is_err());
        assert!(fill_path("/hosts/{step3.id}", &made).is_err());
    }

    #[test]
    fn a_query_is_encoded() {
        let ask = Ask::get("/hosts")
            .with("q", "a&b=c")
            .with("limit", 5)
            .with("x", Value::Null);
        assert_eq!(ask.uri(), "/api/v2/hosts?limit=5&q=a%26b%3Dc");
    }
}
