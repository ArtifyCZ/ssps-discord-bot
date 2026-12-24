use crate::authentication::school_account_status::SchoolAccountStatus;
use crate::authentication::user_authentication_request::UserAuthenticationRequest;
use crate::class::school_year::school_year;
use crate::ports::oauth::OAuthToken;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use domain_shared::discord::UserId;
use thiserror::Error;
use tracing::instrument;

#[derive(Debug)]
pub struct AuthenticatedUser {
    user_id: UserId,
    name: String,
    email: String,
    oauth_token: OAuthToken,
    /// The class the user attends now, as far as we know
    class_id: Option<String>,
    /// The last class we have seen the user in, kept even after they leave it
    last_class: Option<LastClass>,
    school_account_status: SchoolAccountStatus,
    authenticated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastClass {
    pub class_id: String,
    pub seen_at: DateTime<Utc>,
}

impl AuthenticatedUser {
    #[instrument(level = "trace", skip(self))]
    pub fn user_id(&self) -> UserId {
        self.user_id
    }

    #[instrument(level = "trace", skip(self))]
    pub fn name(&self) -> &str {
        &self.name
    }

    #[instrument(level = "trace", skip(self))]
    pub fn email(&self) -> &str {
        &self.email
    }

    #[instrument(level = "trace", skip(self))]
    pub fn update_user_info(&mut self, name: String, email: String) {
        self.name = name;
        self.email = email;
    }

    #[instrument(level = "trace", skip(self))]
    pub fn oauth_token(&self) -> &OAuthToken {
        &self.oauth_token
    }

    #[instrument(level = "trace", skip(self, oauth_token))]
    pub fn update_oauth_token(&mut self, oauth_token: OAuthToken) {
        self.oauth_token = oauth_token;
    }

    #[instrument(level = "trace", skip(self))]
    pub fn class_id(&self) -> Option<&str> {
        self.class_id.as_deref()
    }

    #[instrument(level = "trace", skip(self))]
    pub fn last_class(&self) -> Option<&LastClass> {
        self.last_class.as_ref()
    }

    #[instrument(level = "trace", skip(self))]
    pub fn school_account_status(&self) -> SchoolAccountStatus {
        self.school_account_status
    }

    /// Updates the class by what the user's readable school account says.
    #[instrument(level = "trace", skip(self))]
    pub fn update_class(&mut self, class_id: Option<String>, now: DateTime<Utc>) {
        self.school_account_status = SchoolAccountStatus::Active;
        if let Some(ref class_id) = class_id {
            self.last_class = Some(LastClass {
                class_id: class_id.clone(),
                seen_at: now,
            });
        }
        self.class_id = class_id;
    }

    /// Handles that the user's school account could not be read.
    ///
    /// An expired token says nothing about the class, so the user stays in it until the school year
    /// ends. After that, the class is outdated.
    #[instrument(level = "trace", skip(self))]
    pub fn mark_school_account_unreadable(
        &mut self,
        status: SchoolAccountStatus,
        now: DateTime<Utc>,
    ) {
        self.school_account_status = status;

        let class_is_current = self
            .last_class
            .as_ref()
            .is_some_and(|last_class| school_year(last_class.seen_at) == school_year(now));
        if status != SchoolAccountStatus::TokenExpired || !class_is_current {
            self.class_id = None;
        }
    }

    /// Takes over what we know about the same school account from its previous verification.
    #[instrument(level = "trace", skip(self, previous))]
    pub fn inherit_history(&mut self, previous: &AuthenticatedUser) {
        if self.last_class.is_none() {
            self.last_class = previous.last_class.clone();
        }
    }

    #[instrument(level = "trace", skip(self))]
    pub fn authenticated_at(&self) -> DateTime<Utc> {
        self.authenticated_at
    }
}

#[instrument(level = "trace", skip(request, oauth_token))]
pub fn create_user_from_successful_authentication(
    request: &UserAuthenticationRequest,
    name: String,
    email: String,
    oauth_token: OAuthToken,
) -> AuthenticatedUser {
    AuthenticatedUser {
        user_id: request.user_id(),
        name,
        email,
        oauth_token,
        class_id: None,
        last_class: None,
        school_account_status: SchoolAccountStatus::Active,
        authenticated_at: Utc::now(),
    }
}

impl AuthenticatedUser {
    #[instrument(level = "trace", skip(snapshot))]
    pub fn from_snapshot(snapshot: AuthenticatedUserSnapshot) -> Self {
        Self {
            user_id: snapshot.user_id,
            name: snapshot.name,
            email: snapshot.email,
            oauth_token: snapshot.oauth_token,
            class_id: snapshot.class_id,
            last_class: snapshot.last_class,
            school_account_status: snapshot.school_account_status,
            authenticated_at: snapshot.authenticated_at,
        }
    }

    #[instrument(level = "trace", skip(self))]
    pub fn to_snapshot(&self) -> AuthenticatedUserSnapshot {
        AuthenticatedUserSnapshot {
            user_id: self.user_id,
            name: self.name.clone(),
            email: self.email.clone(),
            oauth_token: self.oauth_token.clone(),
            class_id: self.class_id.clone(),
            last_class: self.last_class.clone(),
            school_account_status: self.school_account_status,
            authenticated_at: self.authenticated_at,
        }
    }
}

#[derive(Clone)]
pub struct AuthenticatedUserSnapshot {
    pub user_id: UserId,
    pub name: String,
    pub email: String,
    pub oauth_token: OAuthToken,
    pub class_id: Option<String>,
    pub last_class: Option<LastClass>,
    pub school_account_status: SchoolAccountStatus,
    pub authenticated_at: DateTime<Utc>,
}

#[cfg_attr(feature = "mock", mockall::automock)]
#[async_trait]
pub trait AuthenticatedUserRepository {
    async fn save(&self, user: &AuthenticatedUser) -> Result<(), AuthenticatedUserRepositoryError>;
    async fn remove(&self, user_id: UserId) -> Result<(), AuthenticatedUserRepositoryError>;
    async fn find_all(&self) -> Result<Vec<AuthenticatedUser>, AuthenticatedUserRepositoryError>;
    async fn find_by_user_id(
        &self,
        user_id: UserId,
    ) -> Result<Option<AuthenticatedUser>, AuthenticatedUserRepositoryError>;
    async fn find_by_email(
        &self,
        email: &str,
    ) -> Result<Option<AuthenticatedUser>, AuthenticatedUserRepositoryError>;
}

#[derive(Debug, Error)]
pub enum AuthenticatedUserRepositoryError {
    #[error("Service unavailable")]
    ServiceUnavailable,
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use domain_shared::authentication::{AccessToken, RefreshToken};

    fn at(year: i32, month: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(year, month, 15, 12, 0, 0).unwrap()
    }

    fn user() -> AuthenticatedUser {
        AuthenticatedUser {
            user_id: UserId(1),
            name: "Test".to_string(),
            email: "test@example.com".to_string(),
            oauth_token: OAuthToken {
                access_token: AccessToken("access".to_string()),
                expires_at: at(2026, 10),
                refresh_token: RefreshToken("refresh".to_string()),
            },
            class_id: None,
            last_class: None,
            school_account_status: SchoolAccountStatus::Active,
            authenticated_at: at(2026, 10),
        }
    }

    fn user_seen_in(class_id: &str, seen_at: DateTime<Utc>) -> AuthenticatedUser {
        let mut user = user();
        user.update_class(Some(class_id.to_string()), seen_at);
        user
    }

    #[test]
    fn expired_token_keeps_class_until_the_school_year_ends() {
        let mut user = user_seen_in("2B", at(2026, 10));

        user.mark_school_account_unreadable(SchoolAccountStatus::TokenExpired, at(2027, 6));
        assert_eq!(user.class_id(), Some("2B"));

        user.mark_school_account_unreadable(SchoolAccountStatus::TokenExpired, at(2027, 9));
        assert_eq!(user.class_id(), None);
    }

    #[test]
    fn deleted_or_disabled_account_has_no_class() {
        for status in [SchoolAccountStatus::Deleted, SchoolAccountStatus::Disabled] {
            let mut user = user_seen_in("2B", at(2026, 10));

            user.mark_school_account_unreadable(status, at(2026, 11));

            assert_eq!(user.class_id(), None, "{status:?}");
        }
    }

    #[test]
    fn repeated_verification_keeps_history() {
        let previous = user_seen_in("4A", at(2026, 6));
        let mut user = user();

        user.inherit_history(&previous);

        assert_eq!(user.last_class(), previous.last_class());
    }
}
