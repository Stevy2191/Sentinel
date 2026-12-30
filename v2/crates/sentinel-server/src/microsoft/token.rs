//! Checks an ID token's signature (RS256, the only kind Microsoft signs
//! with) and reads its claims.

use aws_lc_rs::signature::{RSA_PKCS1_2048_8192_SHA256, RsaPublicKeyComponents};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::Deserialize;
use serde_json::Value;

/// What an ID token says.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Claims {
    /// Who made it.
    pub iss: String,
    /// The application it is for.
    pub aud: String,
    /// Until when it counts.
    pub exp: i64,
    /// From when it counts.
    pub nbf: Option<i64>,
    /// The organization.
    pub tid: String,
    /// The person, for good.
    pub oid: String,
    /// The random value of this sign-in.
    pub nonce: Option<String>,
    /// Sign-in name.
    pub preferred_username: Option<String>,
    /// Name.
    pub name: Option<String>,
    /// Email.
    pub email: Option<String>,
    /// Object ids of groups.
    pub groups: Option<Vec<String>>,
    /// There are more groups than fit.
    #[serde(default)]
    pub hasgroups: bool,
    /// Claims to be had elsewhere: groups, when there are too many.
    #[serde(rename = "_claim_names")]
    pub claim_names: Option<Value>,
    /// Who they are in the organization's own Active Directory (an optional
    /// claim that has to be added to the application).
    pub onprem_sid: Option<String>,
    /// How they signed in.
    #[serde(default)]
    pub amr: Vec<String>,
}

#[derive(Deserialize)]
struct Header {
    alg: String,
    kid: String,
}

/// The claims of a token signed by one of `keys` (a JSON Web Key Set).
pub fn verify(token: &str, keys: &Value) -> Result<Claims, String> {
    let bad = || "The ID token is damaged.".to_owned();
    let decode = |part: &str| URL_SAFE_NO_PAD.decode(part).map_err(|_| bad());
    let (signed, signature) = token.rsplit_once('.').ok_or_else(bad)?;
    let (header, body) = signed.split_once('.').ok_or_else(bad)?;
    let header: Header = serde_json::from_slice(&decode(header)?).map_err(|_| bad())?;
    if header.alg != "RS256" {
        return Err(format!(
            "The ID token is signed with {:?}, not RS256.",
            header.alg
        ));
    }
    let text = |k: &Value, name: &str| k.get(name).and_then(Value::as_str).map(str::to_owned);
    let key = keys
        .get("keys")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .find(|k| text(k, "kid").as_deref() == Some(&header.kid) && text(k, "kty").as_deref() == Some("RSA"))
        .ok_or("The ID token is signed with a key that Microsoft does not list.")?;
    let part = |name: &str| text(key, name).ok_or_else(bad).and_then(|v| decode(&v));
    RsaPublicKeyComponents {
        n: part("n")?,
        e: part("e")?,
    }
    .verify(
        &RSA_PKCS1_2048_8192_SHA256,
        signed.as_bytes(),
        &decode(signature)?,
    )
    .map_err(|_| "The signature of the ID token is wrong.".to_owned())?;
    serde_json::from_slice(&decode(body)?).map_err(|e| format!("The ID token lacks something: {e}."))
}
