//! `/api/v2/maps/address-search`: the position of a site's address, for the
//! form of a site. Developer notes: `v2/docs/dev/folders.md`.

use axum::Json;
use axum::extract::State;
use sentinel_notify::Outbound;
use sentinel_probes::names::ExactNames;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::auth::{Caller, field_error};
use super::{ApiError, ApiJson, AppState};
use crate::access::Permission;
use crate::maps::search::{self, Found, LONGEST, SearchError, Service};

/// Whether addresses can be searched.
#[derive(Debug, Serialize, ToSchema)]
pub struct AddressSearch {
    /// Who gets the address; null when search is turned off.
    pub service: Option<Service>,
}

/// An address to look for.
#[derive(Debug, Deserialize, ToSchema)]
pub struct AddressQuery {
    /// The address (3 to 512 characters).
    pub address: String,
}

/// Whether addresses can be searched, and who is asked.
#[utoipa::path(
    get, path = "/api/v2/maps/address-search", tag = "maps",
    responses((status = 200, description = "Who is asked", body = AddressSearch))
)]
pub async fn read(State(state): State<AppState>, _: Caller) -> Result<Json<AddressSearch>, ApiError> {
    let service = search::service(&state.settings)
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(AddressSearch {
        service: service.map(|(who, _)| who),
    }))
}

/// Looks an address up at the service that the settings name. A POST, so
/// that the address is in no log of a proxy.
#[utoipa::path(
    post, path = "/api/v2/maps/address-search", tag = "maps",
    request_body = AddressQuery,
    responses(
        (status = 200, description = "At most 5 places, the best first", body = [Found]),
        (status = 403, description = "Needs Edit inventory everywhere, as changing a site does", body = super::ErrorBody),
        (status = 409, description = "Search is off, or the service did not answer", body = super::ErrorBody),
        (status = 422, description = "The address is too short or too long", body = super::ErrorBody),
    )
)]
pub async fn find(
    State(state): State<AppState>,
    user: Caller,
    ApiJson(body): ApiJson<AddressQuery>,
) -> Result<Json<Vec<Found>>, ApiError> {
    user.require_everywhere(Permission::InventoryEdit)?;
    if !(3..=LONGEST).contains(&body.address.trim().chars().count()) {
        return Err(field_error("address", "Type an address of 3 to 512 characters."));
    }
    let out = Outbound::new(ExactNames).map_err(ApiError::internal)?;
    match search::search(&state.settings, &out, &body.address).await {
        Ok(found) => Ok(Json(found)),
        Err(SearchError::Settings(e)) => Err(ApiError::internal(e)),
        Err(e) => Err(ApiError::Conflict(e.to_string())),
    }
}
