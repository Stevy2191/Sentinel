//! The API's one error shape: `{"error": {"code", "message", "fields"?,
//! "request_id"?}}`, and the JSON body extractor that produces it.
//!
//! Every handler returns `Result<_, ApiError>`. Messages are written for the
//! person using the UI; internal details (database errors, panics) are
//! logged with the request id and never sent to the client.

use std::collections::BTreeMap;

use axum::extract::rejection::JsonRejection;
use axum::extract::{FromRequest, Request};
use axum::http::header::RETRY_AFTER;
use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde::de::DeserializeOwned;
use utoipa::ToSchema;

use super::request::current_request_id;

/// The body of every error response.
#[derive(Debug, Serialize, ToSchema)]
pub struct ErrorBody {
    /// The error.
    pub error: ErrorDetail,
}

/// What went wrong.
#[derive(Debug, Serialize, ToSchema)]
pub struct ErrorDetail {
    /// Stable machine-readable code, e.g. `not_found`, `validation_failed`.
    #[schema(example = "validation_failed")]
    pub code: &'static str,
    /// Human-readable message, safe to show in the UI.
    #[schema(example = "Some fields need attention.")]
    pub message: String,
    /// Per-field messages for `validation_failed`, keyed by field name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fields: Option<BTreeMap<String, String>>,
    /// The request's id (also in the `x-request-id` header); quote it when
    /// reporting a problem.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
}

/// The answer when a change was not made but waits for review.
#[derive(Debug, Serialize, ToSchema)]
pub struct HeldBody {
    /// The change, as `/api/v2/pending-changes` calls it.
    pub held: i64,
}

/// An error a handler can return.
#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    /// 202: not an error. The change waits for review instead of being made
    /// (`api::changes`).
    #[error("This change waits for review.")]
    Held(i64),
    /// 400: the request is malformed.
    #[error("{0}")]
    BadRequest(String),
    /// 422: one or more fields are invalid.
    #[error("Some fields need attention.")]
    Validation(BTreeMap<String, String>),
    /// 401: not signed in.
    #[error("Sign in to continue.")]
    Unauthorized,
    /// 401: the user name or password is wrong, or the account is locked.
    /// One message for both, so the answer does not reveal which accounts
    /// exist.
    #[error(
        "The user name or password is wrong, or the account is locked after too many \
         attempts. Try again, or wait 15 minutes."
    )]
    InvalidCredentials,
    /// 403: the account is disabled (said only after a correct password).
    #[error("This account is disabled. Ask an administrator to enable it.")]
    AccountDisabled,
    /// 403: a sign-in through Microsoft was refused; says why.
    #[error("{0}")]
    SignInRefused(String),
    /// 401: the password was right; the second step is still needed.
    #[error("Finish signing in with your authenticator app or a recovery code.")]
    MfaRequired,
    /// 403: this action needs a second step passed within the last minutes.
    #[error("Confirm it is you: enter a code from your authenticator app.")]
    StepUpRequired,
    /// 403: the user must choose a new password before doing anything else.
    #[error("Choose a new password to continue.")]
    PasswordChangeRequired,
    /// 403: signed in but not allowed.
    #[error("You do not have permission to do this.")]
    Forbidden,
    /// 403: a change was sent from another site's page (CSRF defense).
    #[error("This request came from another site and was refused.")]
    CrossSite,
    /// 404: the thing (or route) does not exist, or the caller may not see it.
    #[error("{0}")]
    NotFound(String),
    /// 405: the route exists but not for this method.
    #[error("This method is not allowed here.")]
    MethodNotAllowed,
    /// 409: conflicts with the current state (duplicate name, stale edit).
    #[error("{0}")]
    Conflict(String),
    /// 409: the caller has not said yet that this device may get their own
    /// password. The device's `kind`, `fingerprint` and `address` are in
    /// `fields`; send the fingerprint as `device_key` to say so.
    #[error(
        "You have not signed in to this device from Sentinel before. Check that it is yours: this sends it your password."
    )]
    UnknownDevice(BTreeMap<String, String>),
    /// 413: the body is too large.
    #[error("The request body is too large.")]
    PayloadTooLarge,
    /// 415: the body is not JSON.
    #[error("Send the request body as JSON (Content-Type: application/json).")]
    UnsupportedMediaType,
    /// 429: too many requests.
    #[error("Too many requests. Try again shortly.")]
    RateLimited,
    /// 429: too many failed sign-ins from this address; try again in this
    /// many seconds (also sent as `Retry-After`).
    #[error(
        "Too many failed sign-ins from this address. Try again in {} min.",
        .0.div_ceil(60)
    )]
    TooManySignIns(u64),
    /// 500: a bug or an outage. The detail is logged, never sent.
    #[error("Something went wrong on the server. Quote the request id when reporting it.")]
    Internal(String),
    /// 503: a dependency (the database) is unavailable.
    #[error("{0}")]
    Unavailable(String),
}

impl ApiError {
    /// An internal error from anything displayable; the text is only logged.
    pub fn internal(e: impl std::fmt::Display) -> Self {
        Self::Internal(e.to_string())
    }

    /// The HTTP status.
    pub fn status(&self) -> StatusCode {
        match self {
            Self::Held(_) => StatusCode::ACCEPTED,
            Self::BadRequest(_) => StatusCode::BAD_REQUEST,
            Self::Validation(_) => StatusCode::UNPROCESSABLE_ENTITY,
            Self::Unauthorized | Self::InvalidCredentials | Self::MfaRequired => StatusCode::UNAUTHORIZED,
            Self::AccountDisabled | Self::PasswordChangeRequired | Self::StepUpRequired => {
                StatusCode::FORBIDDEN
            }
            Self::Forbidden | Self::CrossSite | Self::SignInRefused(_) => StatusCode::FORBIDDEN,
            Self::NotFound(_) => StatusCode::NOT_FOUND,
            Self::MethodNotAllowed => StatusCode::METHOD_NOT_ALLOWED,
            Self::Conflict(_) | Self::UnknownDevice(_) => StatusCode::CONFLICT,
            Self::PayloadTooLarge => StatusCode::PAYLOAD_TOO_LARGE,
            Self::UnsupportedMediaType => StatusCode::UNSUPPORTED_MEDIA_TYPE,
            Self::RateLimited | Self::TooManySignIns(_) => StatusCode::TOO_MANY_REQUESTS,
            Self::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
            Self::Unavailable(_) => StatusCode::SERVICE_UNAVAILABLE,
        }
    }

    /// The stable code in the body.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Held(_) => "held",
            Self::BadRequest(_) => "bad_request",
            Self::Validation(_) => "validation_failed",
            Self::Unauthorized => "unauthorized",
            Self::InvalidCredentials => "invalid_credentials",
            Self::AccountDisabled => "account_disabled",
            Self::SignInRefused(_) => "sign_in_refused",
            Self::PasswordChangeRequired => "password_change_required",
            Self::MfaRequired => "mfa_required",
            Self::StepUpRequired => "mfa_step_up_required",
            Self::Forbidden => "forbidden",
            Self::CrossSite => "cross_site_request",
            Self::NotFound(_) => "not_found",
            Self::MethodNotAllowed => "method_not_allowed",
            Self::Conflict(_) => "conflict",
            Self::UnknownDevice(_) => "unknown_device",
            Self::PayloadTooLarge => "payload_too_large",
            Self::UnsupportedMediaType => "unsupported_media_type",
            Self::RateLimited | Self::TooManySignIns(_) => "rate_limited",
            Self::Internal(_) => "internal",
            Self::Unavailable(_) => "unavailable",
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        if let Self::Internal(detail) = &self {
            tracing::error!(%detail, "internal error");
        }
        let status = self.status();
        if let Self::Held(held) = self {
            return (status, axum::Json(HeldBody { held })).into_response();
        }
        let retry_after = match &self {
            Self::TooManySignIns(seconds) => Some(HeaderValue::from(*seconds)),
            _ => None,
        };
        let fields = match &self {
            Self::Validation(f) | Self::UnknownDevice(f) => Some(f.clone()),
            _ => None,
        };
        let body = ErrorBody {
            error: ErrorDetail {
                code: self.code(),
                message: self.to_string(),
                fields,
                request_id: current_request_id(),
            },
        };
        let mut res = (status, axum::Json(body)).into_response();
        if let Some(seconds) = retry_after {
            res.headers_mut().insert(RETRY_AFTER, seconds);
        }
        res
    }
}

/// A JSON request body. Like `axum::Json`, but a bad body becomes an
/// [`ApiError`] in the API's error shape, and only `application/json` is
/// accepted (no form posts, which is part of the CSRF defense).
#[derive(Debug, Clone, Copy, Default)]
pub struct ApiJson<T>(pub T);

impl<T, S> FromRequest<S> for ApiJson<T>
where
    T: DeserializeOwned,
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        match axum::Json::<T>::from_request(req, state).await {
            Ok(axum::Json(v)) => Ok(Self(v)),
            Err(JsonRejection::MissingJsonContentType(_)) => Err(ApiError::UnsupportedMediaType),
            Err(JsonRejection::JsonSyntaxError(_)) => Err(ApiError::BadRequest(
                "The request body is not valid JSON.".to_owned(),
            )),
            Err(JsonRejection::JsonDataError(e)) => Err(ApiError::BadRequest(format!(
                "The request body does not have the expected fields: {}",
                e.body_text()
            ))),
            Err(JsonRejection::BytesRejection(e)) if e.status() == StatusCode::PAYLOAD_TOO_LARGE => {
                Err(ApiError::PayloadTooLarge)
            }
            Err(e) => Err(ApiError::BadRequest(e.body_text())),
        }
    }
}
