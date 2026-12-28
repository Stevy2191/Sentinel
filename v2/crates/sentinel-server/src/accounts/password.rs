//! Password hashing (Argon2id) and the password rules.
//!
//! Hashing is slow and memory-hungry on purpose, so it runs on the blocking
//! thread pool and at most a few hashes run at once (a flood of sign-in
//! attempts queues instead of exhausting memory).

use std::sync::{Arc, OnceLock};

use argon2::password_hash::phc::PasswordHash;
use argon2::password_hash::{PasswordHasher, PasswordVerifier};
use argon2::{Algorithm, Argon2, Params, Version};
use secrecy::{ExposeSecret, SecretString};
use serde::Serialize;
use tokio::sync::Semaphore;

/// Shortest password accepted (characters, not bytes).
pub const MIN_LENGTH: usize = 14;
/// Longest password accepted, so hashing cost stays bounded.
pub const MAX_LENGTH: usize = 256;

/// Something wrong with a new password. Shown to people as-is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PasswordProblem {
    /// Fewer than [`MIN_LENGTH`] characters.
    TooShort,
    /// More than [`MAX_LENGTH`] characters.
    TooLong,
    /// The same as the user name (or contains it).
    ContainsUsername,
    /// Found in a list of breached passwords.
    Breached,
    /// One of the user's last five passwords.
    Reused,
}

impl PasswordProblem {
    /// The message for people.
    pub fn message(self) -> String {
        match self {
            Self::TooShort => {
                format!("Use at least {MIN_LENGTH} characters. A short sentence is easy to remember.")
            }
            Self::TooLong => format!("Use at most {MAX_LENGTH} characters."),
            Self::ContainsUsername => "Do not use your user name in the password.".to_owned(),
            Self::Breached => {
                "This password has appeared in a data breach, so attackers try it. Choose another one."
                    .to_owned()
            }
            Self::Reused => "Choose a password you have not used for this account recently.".to_owned(),
        }
    }
}

/// The rules that need no lookup: length and user name.
pub fn local_problems(username: &str, password: &str) -> Vec<PasswordProblem> {
    let mut out = Vec::new();
    let len = password.chars().count();
    if len < MIN_LENGTH {
        out.push(PasswordProblem::TooShort);
    }
    if len > MAX_LENGTH {
        out.push(PasswordProblem::TooLong);
    }
    let name = username.trim().to_lowercase();
    if name.len() >= 3 && password.to_lowercase().contains(&name) {
        out.push(PasswordProblem::ContainsUsername);
    }
    out
}

/// The result of checking a password against a hash.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Verified {
    /// The password matches.
    pub ok: bool,
    /// The hash used older parameters; store a new one.
    pub needs_rehash: bool,
}

/// Hashing failed (bad stored hash, no randomness). Never includes the
/// password.
#[derive(Debug, thiserror::Error)]
#[error("password hashing failed: {0}")]
pub struct HashError(String);

/// Argon2id with OWASP's parameters (19 MiB, 2 passes, 1 lane), limited to
/// a few hashes at once.
#[derive(Debug, Clone)]
pub struct Hasher {
    params: Params,
    permits: Arc<Semaphore>,
}

impl Default for Hasher {
    fn default() -> Self {
        let lanes = std::thread::available_parallelism().map_or(2, |n| n.get().clamp(1, 8));
        Self {
            params: Params::default(),
            permits: Arc::new(Semaphore::new(lanes)),
        }
    }
}

impl Hasher {
    /// A hasher with other parameters (tests use cheap ones).
    pub fn with_params(m_cost_kib: u32, t_cost: u32) -> Result<Self, HashError> {
        let params = Params::new(m_cost_kib, t_cost, 1, None).map_err(|e| HashError(e.to_string()))?;
        Ok(Self {
            params,
            ..Self::default()
        })
    }

    fn argon(&self) -> Argon2<'static> {
        Argon2::new(Algorithm::Argon2id, Version::V0x13, self.params.clone())
    }

    async fn blocking<T: Send + 'static>(
        &self,
        f: impl FnOnce() -> Result<T, HashError> + Send + 'static,
    ) -> Result<T, HashError> {
        let _permit = self
            .permits
            .acquire()
            .await
            .map_err(|e| HashError(e.to_string()))?;
        tokio::task::spawn_blocking(f)
            .await
            .map_err(|e| HashError(e.to_string()))?
    }

    /// Hashes a password into a PHC string (`$argon2id$v=19$...`).
    pub async fn hash(&self, password: &SecretString) -> Result<String, HashError> {
        let argon = self.argon();
        let password = password.clone();
        self.blocking(move || {
            argon
                .hash_password(password.expose_secret().as_bytes())
                .map(|h| h.to_string())
                .map_err(|e| HashError(e.to_string()))
        })
        .await
    }

    /// Checks a password against a stored hash.
    pub async fn verify(&self, password: &SecretString, stored: &str) -> Result<Verified, HashError> {
        let argon = self.argon();
        let want = self.params.clone();
        let password = password.clone();
        let stored = stored.to_owned();
        self.blocking(move || {
            let parsed = PasswordHash::new(&stored).map_err(|e| HashError(e.to_string()))?;
            let ok = argon
                .verify_password(password.expose_secret().as_bytes(), &parsed)
                .is_ok();
            let current = parsed.algorithm.as_str() == "argon2id"
                && Params::try_from(&parsed).is_ok_and(|p| {
                    p.m_cost() == want.m_cost() && p.t_cost() == want.t_cost() && p.p_cost() == want.p_cost()
                });
            Ok(Verified {
                ok,
                needs_rehash: ok && !current,
            })
        })
        .await
    }

    /// Checks whether `password` matches any of `hashes` (password reuse).
    pub async fn matches_any(&self, password: &SecretString, hashes: &[String]) -> Result<bool, HashError> {
        for h in hashes {
            if self.verify(password, h).await?.ok {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Spends the same time as a real check, for user names that do not
    /// exist, so response times do not reveal which accounts exist.
    pub async fn verify_dummy(&self, password: &SecretString) -> Result<(), HashError> {
        static DUMMY: OnceLock<String> = OnceLock::new();
        let stored = match DUMMY.get() {
            Some(h) => h.clone(),
            None => {
                let h = self
                    .hash(&SecretString::from("sentinel dummy password, never valid"))
                    .await?;
                DUMMY.get_or_init(|| h).clone()
            }
        };
        self.verify(password, &stored).await.map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(p: &str) -> SecretString {
        SecretString::from(p)
    }

    #[test]
    fn length_and_user_name_rules() {
        assert_eq!(local_problems("admin", "short"), vec![PasswordProblem::TooShort]);
        assert!(local_problems("admin", "correct horse battery").is_empty());
        // Characters, not bytes: 14 accented letters are enough.
        assert!(local_problems("admin", &"é".repeat(14)).is_empty());
        assert_eq!(
            local_problems("admin", &"x".repeat(257)),
            vec![PasswordProblem::TooLong]
        );
        assert_eq!(
            local_problems("jsmith", "my name is JSmith ok"),
            vec![PasswordProblem::ContainsUsername]
        );
        for p in [
            PasswordProblem::TooShort,
            PasswordProblem::TooLong,
            PasswordProblem::ContainsUsername,
            PasswordProblem::Breached,
            PasswordProblem::Reused,
        ] {
            assert!(p.message().ends_with('.'));
        }
    }

    #[tokio::test]
    async fn hashes_are_argon2id_salted_and_verify() -> anyhow::Result<()> {
        let h = Hasher::default();
        let a = h.hash(&s("correct horse battery")).await?;
        let b = h.hash(&s("correct horse battery")).await?;
        assert!(a.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"), "{a}");
        assert_ne!(a, b, "salted");
        assert_eq!(
            h.verify(&s("correct horse battery"), &a).await?,
            Verified {
                ok: true,
                needs_rehash: false
            }
        );
        assert!(!h.verify(&s("correct horse batterY"), &a).await?.ok);
        assert!(h.verify(&s("x"), "not a hash").await.is_err());
        h.verify_dummy(&s("anything")).await?;
        Ok(())
    }

    #[tokio::test]
    async fn old_parameters_ask_for_a_rehash() -> anyhow::Result<()> {
        let old = Hasher::with_params(8 * 1024, 1)?;
        let stored = old.hash(&s("correct horse battery")).await?;
        let v = Hasher::default()
            .verify(&s("correct horse battery"), &stored)
            .await?;
        assert!(v.ok && v.needs_rehash);
        let v = Hasher::default()
            .verify(&s("wrong password here"), &stored)
            .await?;
        assert!(!v.ok && !v.needs_rehash);
        Ok(())
    }
}
