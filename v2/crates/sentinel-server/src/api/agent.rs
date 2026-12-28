//! `POST /api/v2/agent`: everything an agent sends (phase 5). No sign-in: the
//! body is a signed frame, and so is the answer. Developer notes:
//! `v2/docs/dev/agent.md`.

use axum::body::Bytes;
use axum::extract::State;
use axum::http::header::CONTENT_TYPE;
use axum::response::IntoResponse;
use axum::routing::post;
use axum::{Extension, Router};
use sentinel_core::agent::frame::{KeyPair, Unverified, Verified, seal_answer};
use sentinel_core::agent::messages::{
    Answer, Ask, Done, Enroll, Late, Leave, Noted, Refusal, Report, Taken, Wait,
};

use super::security::ClientInfo;
use super::{ApiError, AppState};
use crate::agents::intake::Admitted;
use crate::agents::reports::{Sent, With};
use crate::agents::{AgentError, intake, server_key, silence};

/// Where agents send to.
pub const PATH: &str = "/api/v2/agent";
/// The type of a frame.
pub const FRAME: &str = "application/octet-stream";

/// The `/api/v2/agent` route.
pub fn routes() -> Router<AppState> {
    Router::new().route("/agent", post(speak))
}

fn internal(e: AgentError) -> ApiError {
    ApiError::internal(e)
}

/// Takes one signed message of an agent.
#[utoipa::path(
    post, path = "/api/v2/agent", tag = "agents",
    request_body(content = Vec<u8>, description = "A signed frame; see docs/dev/agent.md", content_type = "application/octet-stream"),
    responses(
        (status = 200, description = "A signed frame with the answer, also when the agent is refused", body = Vec<u8>, content_type = "application/octet-stream"),
        (status = 400, description = "Not a frame, or not signed for this server", body = super::ErrorBody),
        (status = 429, description = "Too many wrong messages or new agents from this address", body = super::ErrorBody),
    )
)]
pub async fn speak(
    State(state): State<AppState>,
    client: Option<Extension<ClientInfo>>,
    body: Bytes,
) -> Result<impl IntoResponse, ApiError> {
    let client = client.map(|Extension(c)| c).unwrap_or_default();
    // Shared with the guesses at push tokens: a stranger is a stranger.
    if state.push.miss_blocked(client.ip).is_some() {
        return Err(ApiError::RateLimited);
    }
    let wrong = |e: &dyn std::fmt::Display| {
        state.push.miss(client.ip);
        ApiError::BadRequest(format!("This is not for this server: {e}."))
    };
    let frame = Unverified::parse(&body).map_err(|e| wrong(&e))?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let me = server_key(&mut conn, state.settings.keys())
        .await
        .map_err(internal)?;
    drop(conn);
    let frame = frame.verify(&me.public()).map_err(|e| wrong(&e))?;

    let answer = match frame.header().kind {
        Enroll::KIND => enroll(&state, &client, &frame, &me).await?,
        Report::KIND => reports::<Report>(&state, &client, &frame, &me).await?,
        Late::KIND => reports::<Late>(&state, &client, &frame, &me).await?,
        Wait::KIND => wait(&state, &client, &frame, &me).await?,
        Leave::KIND => leave(&state, &client, &frame, &me).await?,
        Done::KIND => done(&state, &client, &frame, &me).await?,
        kind => return Err(wrong(&format!("messages of kind {kind} are not known"))),
    };
    Ok(([(CONTENT_TYPE, FRAME)], answer))
}

fn sealed<A: Ask>(
    frame: &Verified<'_>,
    me: &KeyPair,
    answer: &Answer<A::Reply>,
) -> Result<Vec<u8>, ApiError> {
    let now = jiff::Timestamp::now().as_millisecond();
    seal_answer::<A>(me, frame.header(), now, answer).map_err(ApiError::internal)
}

async fn enroll(
    state: &AppState,
    client: &ClientInfo,
    frame: &Verified<'_>,
    me: &KeyPair,
) -> Result<Vec<u8>, ApiError> {
    let answer = match frame.read::<Enroll>() {
        Ok(asked) => intake::enroll(&state.store, frame.header(), &asked, &client.audit_origin())
            .await
            .map_err(internal)?,
        Err(_) => Answer::Refused {
            reason: Refusal::Unreadable,
            last_number: None,
        },
    };
    // Anybody can make up keys, and tokens to go with them.
    if !matches!(answer, Answer::Ok(_)) {
        state.push.miss(client.ip);
    }
    sealed::<Enroll>(frame, me, &answer)
}

async fn reports<A>(
    state: &AppState,
    client: &ClientInfo,
    frame: &Verified<'_>,
    me: &KeyPair,
) -> Result<Vec<u8>, ApiError>
where
    A: Ask<Reply = Taken> + Into<Sent>,
{
    let push = &state.push;
    let with = With {
        ingest: push.ingest.as_ref(),
        calls: &push.calls,
        keys: &state.settings.key_ring(),
    };
    let answer = push
        .reports
        .take::<A>(&state.store, with, frame, &client.audit_origin())
        .await
        .map_err(internal)?;
    stranger(state, client, &answer);
    sealed::<A>(frame, me, &answer)
}

/// Counts a message of an agent that nobody knows.
fn stranger<T>(state: &AppState, client: &ClientInfo, answer: &Answer<T>) {
    if matches!(
        answer,
        Answer::Refused {
            reason: Refusal::NotEnrolled,
            ..
        }
    ) {
        state.push.miss(client.ip);
    }
}

/// Whether an agent is trusted: its own and its host's id, or what it hears.
async fn known<T>(
    state: &AppState,
    client: &ClientInfo,
    frame: &Verified<'_>,
) -> Result<Result<(i64, i64), Answer<T>>, ApiError> {
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    let admitted = intake::admit(&mut tx, frame.header(), &client.audit_origin())
        .await
        .map_err(internal)?;
    tx.commit().await.map_err(ApiError::internal)?;
    if let Admitted::Yes { agent, host } = admitted {
        let over = state.push.calls.over(agent);
        return Ok(over.map_or(Ok((agent, host)), |seconds| Err(Answer::Later { seconds })));
    }
    let answer = admitted.answer().unwrap_or(Answer::Later { seconds: 60 });
    stranger(state, client, &answer);
    Ok(Err(answer))
}

fn unreadable<T>() -> Answer<T> {
    Answer::Refused {
        reason: Refusal::Unreadable,
        last_number: None,
    }
}

/// Holds a waiting request until there is something to do.
async fn wait(
    state: &AppState,
    client: &ClientInfo,
    frame: &Verified<'_>,
    me: &KeyPair,
) -> Result<Vec<u8>, ApiError> {
    let answer = match (known(state, client, frame).await?, frame.read::<Wait>()) {
        (Err(answer), _) => answer,
        (_, Err(_)) => unreadable(),
        (Ok(who), Ok(asked)) => {
            let calls = &state.push.calls;
            calls
                .wait(&state.store, who, asked)
                .await
                .map_err(ApiError::internal)?
        }
    };
    sealed::<Wait>(frame, me, &answer)
}

/// Writes down that an agent stops, and why.
async fn leave(
    state: &AppState,
    client: &ClientInfo,
    frame: &Verified<'_>,
    me: &KeyPair,
) -> Result<Vec<u8>, ApiError> {
    let answer = match (known(state, client, frame).await?, frame.read::<Leave>()) {
        (Err(answer), _) => answer,
        (_, Err(_)) => unreadable(),
        (Ok((agent, _)), Ok(leave)) => {
            let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
            sentinel_store::agents::left(&mut conn, agent, Some(silence::word(leave.why)))
                .await
                .map_err(ApiError::internal)?;
            Answer::Ok(Noted {})
        }
    };
    sealed::<Leave>(frame, me, &answer)
}

/// Takes what came of an instruction.
async fn done(
    state: &AppState,
    client: &ClientInfo,
    frame: &Verified<'_>,
    me: &KeyPair,
) -> Result<Vec<u8>, ApiError> {
    let answer = match (known(state, client, frame).await?, frame.read::<Done>()) {
        (Err(answer), _) => answer,
        (_, Err(_)) => unreadable(),
        (Ok((_, host)), Ok(done)) => {
            state.push.calls.finish(host, done.id, done.outcome);
            Answer::Ok(Noted {})
        }
    };
    sealed::<Done>(frame, me, &answer)
}
