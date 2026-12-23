use async_trait::async_trait;
use domain::authentication::authenticated_user::{
    AuthenticatedUser, AuthenticatedUserRepository, AuthenticatedUserRepositoryError,
    AuthenticatedUserSnapshot, LastClass,
};
use domain::authentication::school_account_status::SchoolAccountStatus;
use domain::ports::oauth::OAuthToken;
use domain_shared::authentication::{AccessToken, RefreshToken};
use domain_shared::discord::UserId;
use sqlx::{PgPool, query};
use tracing::{error, instrument, warn};

pub struct PostgresAuthenticatedUserRepository<'a> {
    pool: &'a PgPool,
}

impl<'a> PostgresAuthenticatedUserRepository<'a> {
    #[instrument(level = "trace", skip_all)]
    pub fn new(pool: &'a PgPool) -> Self {
        Self { pool }
    }
}

macro_rules! record_to_user {
    ($record:ident) => {{
        let school_account_status = SchoolAccountStatus::try_from(
            $record.school_account_status.as_str(),
        )
        .map_err(|err| {
            error!(user_id = $record.user_id, "{}", err);
            AuthenticatedUserRepositoryError::ServiceUnavailable
        })?;

        Ok(AuthenticatedUser::from_snapshot(
            AuthenticatedUserSnapshot {
                user_id: UserId($record.user_id as u64),
                name: $record.name,
                email: $record.email,
                oauth_token: OAuthToken {
                    access_token: AccessToken($record.access_token),
                    expires_at: $record.access_token_expires_at.and_utc(),
                    refresh_token: RefreshToken($record.refresh_token),
                },
                class_id: $record.class_id,
                last_class: $record.last_class_id.zip($record.last_class_seen_at).map(
                    |(class_id, seen_at)| LastClass {
                        class_id,
                        seen_at: seen_at.and_utc(),
                    },
                ),
                school_account_status,
                graduate_override: $record.graduate_override,
                former_student: $record.former_student,
                authenticated_at: $record.authenticated_at.and_utc(),
            },
        ))
    }};
}

#[async_trait]
impl<'a> AuthenticatedUserRepository for PostgresAuthenticatedUserRepository<'a> {
    #[instrument(level = "debug", err, skip(self, user))]
    async fn save(&self, user: &AuthenticatedUser) -> Result<(), AuthenticatedUserRepositoryError> {
        let AuthenticatedUserSnapshot {
            user_id,
            name,
            email,
            oauth_token:
                OAuthToken {
                    access_token,
                    expires_at: access_token_expires_at,
                    refresh_token,
                },
            class_id,
            last_class,
            school_account_status,
            graduate_override,
            former_student,
            authenticated_at,
        } = user.to_snapshot();
        let (last_class_id, last_class_seen_at) = last_class
            .map(|last_class| (last_class.class_id, last_class.seen_at.naive_utc()))
            .unzip();

        query!(
            "INSERT INTO authenticated_users
                (user_id, name, email, access_token, access_token_expires_at, refresh_token, class_id, authenticated_at, last_class_id, last_class_seen_at, school_account_status, graduate_override, former_student)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13)
            ON CONFLICT (user_id) DO UPDATE SET
                name = $2, email = $3, access_token = $4, access_token_expires_at = $5, refresh_token = $6, class_id = $7, authenticated_at = $8,
                last_class_id = $9, last_class_seen_at = $10, school_account_status = $11",
            user_id.0 as i64,
            name.clone(),
            email.clone(),
            access_token.0,
            access_token_expires_at.naive_utc(),
            refresh_token.0,
            class_id,
            authenticated_at.naive_utc(),
            last_class_id,
            last_class_seen_at,
            school_account_status.as_str(),
            graduate_override,
            former_student,
        ).execute(self.pool).await.map_err(map_err)?;

        Ok(())
    }

    #[instrument(level = "debug", err, skip(self))]
    async fn set_graduate_override(
        &self,
        user_id: UserId,
        graduate: Option<bool>,
    ) -> Result<bool, AuthenticatedUserRepositoryError> {
        let result = query!(
            "UPDATE authenticated_users SET graduate_override = $2 WHERE user_id = $1",
            user_id.0 as i64,
            graduate,
        )
        .execute(self.pool)
        .await
        .map_err(map_err)?;

        Ok(result.rows_affected() > 0)
    }

    #[instrument(level = "debug", err, skip(self))]
    async fn set_former_student(
        &self,
        user_id: UserId,
        former_student: bool,
    ) -> Result<bool, AuthenticatedUserRepositoryError> {
        let result = query!(
            "UPDATE authenticated_users SET former_student = $2 WHERE user_id = $1",
            user_id.0 as i64,
            former_student,
        )
        .execute(self.pool)
        .await
        .map_err(map_err)?;

        Ok(result.rows_affected() > 0)
    }

    #[instrument(level = "debug", err, skip(self))]
    async fn remove(&self, user_id: UserId) -> Result<(), AuthenticatedUserRepositoryError> {
        query!(
            "DELETE FROM authenticated_users WHERE user_id = $1",
            user_id.0 as i64,
        )
        .execute(self.pool)
        .await
        .map_err(map_err)?;

        Ok(())
    }

    #[instrument(level = "debug", err, skip(self))]
    async fn find_all(&self) -> Result<Vec<AuthenticatedUser>, AuthenticatedUserRepositoryError> {
        let rows = query!(
            "SELECT user_id, name, email, access_token, access_token_expires_at, refresh_token, class_id, last_class_id, last_class_seen_at, school_account_status, graduate_override, former_student, authenticated_at FROM authenticated_users",
        ).fetch_all(self.pool).await.map_err(map_err)?;
        rows.into_iter().map(|row| record_to_user!(row)).collect()
    }

    #[instrument(level = "debug", err, skip(self, user_id))]
    async fn find_by_user_id(
        &self,
        user_id: UserId,
    ) -> Result<Option<AuthenticatedUser>, AuthenticatedUserRepositoryError> {
        let row = query!(
            "SELECT user_id, name, email, access_token, access_token_expires_at, refresh_token, class_id, last_class_id, last_class_seen_at, school_account_status, graduate_override, former_student, authenticated_at FROM authenticated_users WHERE user_id = $1",
            user_id.0 as i64,
        ).fetch_optional(self.pool).await.map_err(map_err)?;

        row.map(|row| record_to_user!(row)).transpose()
    }

    #[instrument(level = "debug", err, skip(self, email))]
    async fn find_by_email(
        &self,
        email: &str,
    ) -> Result<Option<AuthenticatedUser>, AuthenticatedUserRepositoryError> {
        let row = query!(
            "SELECT user_id, name, email, access_token, access_token_expires_at, refresh_token, class_id, last_class_id, last_class_seen_at, school_account_status, graduate_override, former_student, authenticated_at FROM authenticated_users WHERE email = $1",
            email,
        ).fetch_optional(self.pool).await.map_err(map_err)?;

        row.map(|row| record_to_user!(row)).transpose()
    }
}

#[instrument(level = "trace", skip_all)]
fn map_err(err: sqlx::Error) -> AuthenticatedUserRepositoryError {
    warn!(
        error = ?err,
        "Failed to fetch authenticated user",
    );
    AuthenticatedUserRepositoryError::ServiceUnavailable
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{DateTime, Utc};

    fn user(class_id: Option<&str>) -> AuthenticatedUser {
        let at = |timestamp| DateTime::<Utc>::from_timestamp(timestamp, 0).unwrap();

        AuthenticatedUser::from_snapshot(AuthenticatedUserSnapshot {
            user_id: UserId(1),
            name: "Test".to_string(),
            email: "test@example.com".to_string(),
            oauth_token: OAuthToken {
                access_token: AccessToken("access".to_string()),
                expires_at: at(1_790_000_000),
                refresh_token: RefreshToken("refresh".to_string()),
            },
            class_id: class_id.map(|c| c.to_string()),
            last_class: Some(LastClass {
                class_id: "4A".to_string(),
                seen_at: at(1_780_000_000),
            }),
            school_account_status: SchoolAccountStatus::Deleted,
            graduate_override: None,
            former_student: false,
            authenticated_at: at(1_770_000_000),
        })
    }

    #[sqlx::test]
    async fn saves_and_finds_user(pool: PgPool) {
        let repository = PostgresAuthenticatedUserRepository::new(&pool);

        repository.save(&user(Some("4A"))).await.unwrap();
        repository.save(&user(None)).await.unwrap();

        let found = repository.find_by_user_id(UserId(1)).await.unwrap();
        let found = found.unwrap();
        assert_eq!(found.class_id(), None);
        assert_eq!(found.last_class(), user(None).last_class());
        assert_eq!(found.school_account_status(), SchoolAccountStatus::Deleted);
        assert_eq!(repository.find_all().await.unwrap().len(), 1);
    }

    #[sqlx::test]
    async fn running_sync_does_not_revert_graduate_override(pool: PgPool) {
        let repository = PostgresAuthenticatedUserRepository::new(&pool);
        let user_loaded_by_sync = user(None);
        repository.save(&user_loaded_by_sync).await.unwrap();

        let found = repository
            .set_graduate_override(UserId(1), Some(true))
            .await;
        assert!(found.unwrap());
        repository.save(&user_loaded_by_sync).await.unwrap();

        let found = repository.find_by_user_id(UserId(1)).await.unwrap();
        assert_eq!(found.unwrap().graduate_override(), Some(true));
        let found = repository
            .set_graduate_override(UserId(2), Some(true))
            .await;
        assert!(!found.unwrap());
    }

    #[sqlx::test]
    async fn only_administrator_makes_former_student_a_student_again(pool: PgPool) {
        let repository = PostgresAuthenticatedUserRepository::new(&pool);
        let student = user(Some("4A"));
        repository.save(&student).await.unwrap();
        let is_former_student = async || {
            let found = repository.find_by_user_id(UserId(1)).await.unwrap();
            found.unwrap().is_former_student()
        };

        assert!(
            repository
                .set_former_student(UserId(1), true)
                .await
                .unwrap()
        );
        // Both a running sync and a verification by another school account save such a user
        repository.save(&student).await.unwrap();
        assert!(is_former_student().await);

        // Verification by the same school account
        let previous = repository.find_by_email("test@example.com").await.unwrap();
        repository.remove(UserId(1)).await.unwrap();
        let mut verified_again = user(Some("4A"));
        verified_again.inherit_history(&previous.unwrap());
        repository.save(&verified_again).await.unwrap();
        assert!(is_former_student().await);

        assert!(
            repository
                .set_former_student(UserId(1), false)
                .await
                .unwrap()
        );
        assert!(!is_former_student().await);
        assert!(
            !repository
                .set_former_student(UserId(2), true)
                .await
                .unwrap()
        );
    }
}
