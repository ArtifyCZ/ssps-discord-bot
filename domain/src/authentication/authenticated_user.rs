use crate::authentication::school_account_status::SchoolAccountStatus;
use crate::authentication::user_authentication_request::UserAuthenticationRequest;
use crate::class::class_id::is_final_year_class;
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
    /// Decision of an administrator, which takes precedence over the automatic detection
    graduate_override: Option<bool>,
    /// Decision of an administrator that the user is no longer a student, whatever their school
    /// account says
    former_student: bool,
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

    #[instrument(level = "trace", skip(self))]
    pub fn graduate_override(&self) -> Option<bool> {
        self.graduate_override
    }

    #[instrument(level = "trace", skip(self))]
    pub fn is_former_student(&self) -> bool {
        self.former_student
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
        self.graduate_override = previous.graduate_override;
        self.former_student = previous.former_student;
    }

    /// Unless an administrator decided otherwise, a graduate is a user without a class who either:
    /// - was last seen in a final-year class, and the school year is over or the account is deleted,
    /// - or has their account deleted, and we do not know what class they attended.
    ///
    /// Users with a deleted account who were last seen in a lower year left the school early.
    #[instrument(level = "trace", skip(self))]
    pub fn is_graduate(&self, now: DateTime<Utc>) -> bool {
        if let Some(graduate) = self.graduate_override {
            return graduate;
        }

        if self.former_student || self.class_id.is_some() {
            return false;
        }

        let account_deleted = self.school_account_status == SchoolAccountStatus::Deleted;
        match &self.last_class {
            Some(LastClass { class_id, seen_at }) => {
                let school_year_over = school_year(*seen_at) < school_year(now);
                is_final_year_class(class_id) && (school_year_over || account_deleted)
            }
            None => account_deleted,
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
        graduate_override: None,
        former_student: false,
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
            graduate_override: snapshot.graduate_override,
            former_student: snapshot.former_student,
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
            graduate_override: self.graduate_override,
            former_student: self.former_student,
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
    pub graduate_override: Option<bool>,
    pub former_student: bool,
    pub authenticated_at: DateTime<Utc>,
}

#[cfg_attr(feature = "mock", mockall::automock)]
#[async_trait]
pub trait AuthenticatedUserRepository {
    /// Does not update the graduate override and the former student flag of an already saved user, so
    /// that neither a running sync nor a repeated verification reverts the decision of an
    /// administrator.
    async fn save(&self, user: &AuthenticatedUser) -> Result<(), AuthenticatedUserRepositoryError>;
    /// Returns false if there is no such user.
    async fn set_graduate_override(
        &self,
        user_id: UserId,
        graduate: Option<bool>,
    ) -> Result<bool, AuthenticatedUserRepositoryError>;
    /// Returns false if there is no such user.
    async fn set_former_student(
        &self,
        user_id: UserId,
        former_student: bool,
    ) -> Result<bool, AuthenticatedUserRepositoryError>;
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
            graduate_override: None,
            former_student: false,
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
        assert!(!user.is_graduate(at(2027, 9)));
    }

    #[test]
    fn deleted_or_disabled_account_has_no_class() {
        for status in [SchoolAccountStatus::Deleted, SchoolAccountStatus::Disabled] {
            let mut user = user_seen_in("2B", at(2026, 10));

            user.mark_school_account_unreadable(status, at(2026, 11));

            assert_eq!(user.class_id(), None);
            assert!(!user.is_graduate(at(2026, 11)), "{status:?}");
        }
    }

    #[test]
    fn final_year_student_graduates_when_the_account_is_deleted() {
        let mut user = user_seen_in("4A", at(2027, 6));

        user.mark_school_account_unreadable(SchoolAccountStatus::Deleted, at(2027, 7));

        assert!(user.is_graduate(at(2027, 7)));
    }

    #[test]
    fn final_year_student_graduates_when_the_school_year_ends() {
        let mut user = user_seen_in("C4B", at(2027, 6));

        user.update_class(None, at(2027, 7));
        assert!(!user.is_graduate(at(2027, 7)));

        user.update_class(None, at(2027, 9));
        assert!(user.is_graduate(at(2027, 9)));
    }

    #[test]
    fn student_repeating_the_final_year_is_not_a_graduate() {
        let mut user = user_seen_in("4A", at(2027, 6));

        user.update_class(Some("4B".to_string()), at(2027, 9));

        assert!(!user.is_graduate(at(2027, 9)));
    }

    #[test]
    fn unknown_last_class_makes_a_graduate_only_if_the_account_is_deleted() {
        for (status, expected) in [
            (SchoolAccountStatus::Active, false),
            (SchoolAccountStatus::TokenExpired, false),
            (SchoolAccountStatus::Disabled, false),
            (SchoolAccountStatus::Deleted, true),
        ] {
            let mut user = user();
            user.school_account_status = status;

            assert_eq!(user.is_graduate(at(2026, 12)), expected, "{status:?}");
        }
    }

    #[test]
    fn administrator_has_the_last_word() {
        let mut user = user_seen_in("H3C", at(2027, 6));
        user.graduate_override = Some(true);
        assert!(user.is_graduate(at(2027, 7)));

        user.school_account_status = SchoolAccountStatus::Deleted;
        user.class_id = None;
        user.last_class = None;
        user.graduate_override = Some(false);
        assert!(!user.is_graduate(at(2027, 7)));
    }

    #[test]
    fn former_student_is_a_graduate_only_by_administrator_decision() {
        let mut user = user_seen_in("4A", at(2027, 6));
        user.mark_school_account_unreadable(SchoolAccountStatus::Deleted, at(2027, 7));
        user.former_student = true;
        assert!(!user.is_graduate(at(2027, 9)));

        user.graduate_override = Some(true);
        assert!(user.is_graduate(at(2027, 9)));
    }

    #[test]
    fn repeated_verification_keeps_history() {
        let mut previous = user_seen_in("4A", at(2026, 6));
        previous.graduate_override = Some(true);
        previous.former_student = true;
        let mut user = user();

        user.inherit_history(&previous);

        assert_eq!(user.last_class(), previous.last_class());
        assert_eq!(user.graduate_override(), Some(true));
        assert!(user.is_former_student());
    }
}
