//! A password from the sign-in page, checked by the directory.
//!
//! Who may come in is settled before the password is tried: nobody can use
//! Sentinel to lock the accounts of people who have nothing to do with it.
//! Sentinel stops trying before the domain would lock the account, and
//! nobody learns from an answer whether a name exists.

use secrecy::ExposeSecret;
use sentinel_directory::PasswordAnswer;
use sentinel_store::StoreError;
use sentinel_store::audit::{Actor, Origin};
use sentinel_store::directory::{self as db, Try};
use sentinel_store::users::{self, User};

use super::people::{bring_in, out_reason, out_word, put_out, record_user_groups, user_groups_now};
use super::sync::ACTOR;
use super::{ActiveDirectory, DirectoryError, Password, memberships};
use crate::accounts::{LOCK_AFTER_FAILURES, LOCK_SECONDS};

/// What the directory says about someone who signs in. The words are the
/// reasons in the audit log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// The password is right. [`users::record_sign_in`] clears the count of
    /// wrong ones.
    Yes(User),
    /// Not this way; the person only learns that it did not work.
    No {
        /// Whose account it is, when there is one.
        user: Option<User>,
        /// Why.
        reason: String,
        /// This was the last try for so many seconds: (tries, seconds).
        locked: Option<(i32, i64)>,
    },
    /// The password is right, but the account cannot be used; says why.
    Tell {
        /// Whose account it is.
        user: User,
        /// Why.
        reason: &'static str,
        /// For the person.
        text: &'static str,
    },
}

/// After how many wrong passwords in a row Sentinel stops asking: two fewer
/// than the domain allows, so that a slip at Windows is left.
fn limit(domain: i32) -> i32 {
    match domain {
        ..=0 => LOCK_AFTER_FAILURES,
        n => (n - 2).clamp(1, LOCK_AFTER_FAILURES),
    }
}

impl ActiveDirectory {
    /// Checks a name and password.
    pub async fn sign_in(&self, typed: &str, password: &Password) -> Result<Answer, DirectoryError> {
        let no = |user, reason: &str| Answer::No {
            user,
            reason: reason.to_owned(),
            locked: None,
        };
        // The server would say "yes" to an empty password, and it cannot be
        // anybody's.
        if password.expose_secret().is_empty() || typed.trim().is_empty() || typed.len() > 256 {
            return Ok(no(None, "wrong_password"));
        }
        let all = self.groups().await?;
        if all.is_empty() {
            return Ok(no(None, "unknown_user"));
        }
        let directory = self.open().await?;
        let mut c = directory.connect().await?;
        let Some(person) = c.person(typed).await? else {
            c.close().await;
            return Ok(no(None, "unknown_user"));
        };
        let mine = memberships(&mut c, &person, &all).await?;
        let policy = c.lockout().await?;

        // What the directory says about them counts at once.
        let out = person
            .out_of_use
            .map(out_word)
            .or_else(|| mine.is_empty().then_some("no_group"));
        let user = self.up_to_date(&person, &mine, out).await?;
        if let Some(why) = out {
            c.close().await;
            return Ok(no(user, &out_reason(why)));
        }
        let user = user.ok_or_else(|| StoreError::from(sqlx::Error::RowNotFound))?;

        let limit = limit(policy.after);
        let seconds = LOCK_SECONDS.max(policy.window_seconds.min(3600));
        let connect = async || self.store.pool().acquire().await.map_err(StoreError::from);
        let last = match db::begin_try(&mut *connect().await?, user.id, limit, seconds).await? {
            Try::Go { last } => last,
            Try::Locked(_) => {
                c.close().await;
                return Ok(no(Some(user), "locked"));
            }
        };
        let answer = directory.check_password(&c, &person, password).await;
        c.close().await;
        let answer = match answer {
            Ok(a) => a,
            Err(e) => {
                db::undo_try(&mut *connect().await?, user.id, last, limit).await?;
                return Err(e.into());
            }
        };
        let tell = |reason, text| Answer::Tell {
            user: user.clone(),
            reason,
            text,
        };
        Ok(match answer {
            PasswordAnswer::Right => Answer::Yes(user),
            PasswordAnswer::MustChange => {
                db::undo_try(&mut *connect().await?, user.id, last, limit).await?;
                tell(
                    "must_change",
                    "Your Windows password has expired. Change it on a Windows computer, then sign in here.",
                )
            }
            PasswordAnswer::Refused => {
                db::undo_try(&mut *connect().await?, user.id, last, limit).await?;
                tell(
                    "directory_refused",
                    "Your Windows account cannot be used right now. Ask your administrator.",
                )
            }
            PasswordAnswer::Locked => no(Some(user), "directory_locked"),
            PasswordAnswer::Wrong => Answer::No {
                user: Some(user),
                reason: "wrong_password".to_owned(),
                locked: last.then_some((limit, seconds)),
            },
        })
    }

    /// Brings the account of one person up to date, making it if they may
    /// come in.
    async fn up_to_date(
        &self,
        person: &sentinel_directory::Entry,
        mine: &[i64],
        out: Option<&str>,
    ) -> Result<Option<User>, StoreError> {
        let (actor, origin) = (Actor::system(ACTOR), Origin::default());
        let mut tx = self.store.pool().begin().await?;
        db::lock(&mut tx).await?;
        let all = db::groups(&mut tx).await?;
        let were = user_groups_now(&mut tx).await?;
        let known = db::account(&mut tx, db::By::Guid(person.guid))
            .await?
            .map(|a| a.id);
        let mine: Vec<i64> = mine
            .iter()
            .copied()
            .filter(|id| all.iter().any(|g| g.id == *id))
            .collect();
        let id = match (out, known) {
            (None, _) => Some(bring_in(&mut tx, person, &mine, &all, &actor, &origin).await?),
            (Some(why), Some(id)) => {
                put_out(&mut tx, id, why, &all, &actor, &origin).await?;
                Some(id)
            }
            (Some(_), None) => None,
        };
        record_user_groups(&mut tx, &were, &actor, &origin).await?;
        let user = match id {
            Some(id) => users::get(&mut tx, id).await?,
            None => None,
        };
        tx.commit().await?;
        Ok(user)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stops_before_the_domain_does() {
        assert_eq!([0, 1, 3, 5, 10, 50].map(limit), [10, 1, 1, 3, 8, 10]);
    }
}
