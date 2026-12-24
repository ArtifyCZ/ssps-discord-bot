use application_ports::user_info_sync_job_handler::{
    UserInfoSyncJobHandlerError, UserInfoSyncJobHandlerPort,
};
use async_trait::async_trait;
use chrono::{Duration, TimeDelta, Utc};
use domain::authentication::authenticated_user::{
    AuthenticatedUser, AuthenticatedUserRepository, AuthenticatedUserRepositoryError,
};
use domain::authentication::school_account_status::SchoolAccountStatus;
use domain::class::class_group::find_class_id;
use domain::jobs::role_sync_job::{
    RoleSyncRequestedRepository, RoleSyncRequestedRepositoryError, request_role_sync,
};
use domain::jobs::user_info_sync_job::{
    UserInfoSyncRequested, UserInfoSyncRequestedRepository, UserInfoSyncRequestedRepositoryError,
};
use domain::ports::oauth::{OAuthError, OAuthPort};
use tracing::{error, info, instrument, warn};

pub struct UserInfoSyncJobHandler<
    TAuthenticatedUserRepository,
    TRoleSyncRequestedRepository,
    TUserInfoSyncRequestedRepository,
    TOAuthAdapter,
> {
    authenticated_user_repository: TAuthenticatedUserRepository,
    role_sync_requested_repository: TRoleSyncRequestedRepository,
    user_info_sync_requested_repository: TUserInfoSyncRequestedRepository,
    oauth_port: TOAuthAdapter,
}

impl<
    TAuthenticatedUserRepository,
    TRoleSyncRequestedRepository,
    TUserInfoSyncRequestedRepository,
    TOAuthAdapter,
>
    UserInfoSyncJobHandler<
        TAuthenticatedUserRepository,
        TRoleSyncRequestedRepository,
        TUserInfoSyncRequestedRepository,
        TOAuthAdapter,
    >
where
    TAuthenticatedUserRepository: AuthenticatedUserRepository + Send + Sync,
    TRoleSyncRequestedRepository: RoleSyncRequestedRepository + Send + Sync,
    TUserInfoSyncRequestedRepository: UserInfoSyncRequestedRepository + Send + Sync,
    TOAuthAdapter: OAuthPort + Send + Sync,
{
    #[instrument(level = "trace", skip_all)]
    pub fn new(
        authenticated_user_repository: TAuthenticatedUserRepository,
        role_sync_requested_repository: TRoleSyncRequestedRepository,
        user_info_sync_requested_repository: TUserInfoSyncRequestedRepository,
        oauth_port: TOAuthAdapter,
    ) -> Self {
        Self {
            authenticated_user_repository,
            role_sync_requested_repository,
            user_info_sync_requested_repository,
            oauth_port,
        }
    }

    #[instrument(level = "info", skip(self))]
    async fn handle(
        &self,
        request: UserInfoSyncRequested,
    ) -> Result<(), UserInfoSyncJobHandlerError> {
        const MIN_DURATION_SINCE_QUEUED: TimeDelta = Duration::milliseconds(400);
        const WAIT_TICK_DURATION: TimeDelta = Duration::milliseconds(100);
        let can_sync_since = request.queued_at + MIN_DURATION_SINCE_QUEUED;
        loop {
            if can_sync_since <= chrono::Utc::now() {
                break;
            }

            tokio::time::sleep(WAIT_TICK_DURATION.to_std().unwrap()).await;
        }

        let user = self
            .authenticated_user_repository
            .find_by_user_id(request.user_id)
            .await
            .map_err(map_user_repo_err)?;

        if let Some(mut user) = user {
            match self.handle_authenticated_user(&mut user).await {
                Ok(()) => {}
                Err(err) => {
                    // Handle the error gracefully to update the user's OAuth token and other info either way
                    error!(
                        user_id = user.user_id().0,
                        "User info sync job failed with error: {:?}", err,
                    );
                }
            };
            self.authenticated_user_repository
                .save(&user)
                .await
                .map_err(map_user_repo_err)?;
        }

        let request = request_role_sync(request.user_id);
        self.role_sync_requested_repository
            .save(&request)
            .await
            .map_err(map_role_sync_req_repo_err)?;

        Ok(())
    }

    #[instrument(level = "trace", skip(self))]
    async fn handle_authenticated_user(
        &self,
        user: &mut AuthenticatedUser,
    ) -> Result<(), UserInfoSyncJobHandlerError> {
        info!(
            user_id = user.user_id().0,
            "Periodically refreshing user's OAuth token",
        );
        let token = match self.oauth_port.refresh_token(user.oauth_token()).await {
            Ok(token) => token,
            Err(err) => {
                let status = match err {
                    OAuthError::OAuthUnavailable => {
                        return Err(UserInfoSyncJobHandlerError::TemporaryUnavailable);
                    }
                    OAuthError::TokenExpired => SchoolAccountStatus::TokenExpired,
                    OAuthError::AccountDisabled => SchoolAccountStatus::Disabled,
                    OAuthError::AccountDeleted => SchoolAccountStatus::Deleted,
                };
                warn!(
                    user_id = user.user_id().0,
                    ?status,
                    "User's school account is not readable",
                );
                user.mark_school_account_unreadable(status, Utc::now());
                return Ok(());
            }
        };

        user.update_oauth_token(token);

        let user_info = self
            .oauth_port
            .get_user_info(&user.oauth_token().access_token)
            .await
            .map_err(map_oauth_err)?;

        user.update_user_info(user_info.name, user_info.email);

        user.update_class(find_class_id(&user_info.groups), Utc::now());

        Ok(())
    }
}

#[async_trait]
impl<
    TAuthenticatedUserRepository,
    TRoleSyncRequestedRepository,
    TUserInfoSyncRequestedRepository,
    TOAuthAdapter,
> UserInfoSyncJobHandlerPort
    for UserInfoSyncJobHandler<
        TAuthenticatedUserRepository,
        TRoleSyncRequestedRepository,
        TUserInfoSyncRequestedRepository,
        TOAuthAdapter,
    >
where
    TAuthenticatedUserRepository: AuthenticatedUserRepository + Send + Sync,
    TRoleSyncRequestedRepository: RoleSyncRequestedRepository + Send + Sync,
    TUserInfoSyncRequestedRepository: UserInfoSyncRequestedRepository + Send + Sync,
    TOAuthAdapter: OAuthPort + Send + Sync,
{
    #[instrument(level = "debug", skip_all)]
    async fn tick(&self) -> Result<(), UserInfoSyncJobHandlerError> {
        let high_priority = self
            .user_info_sync_requested_repository
            .pop_oldest(false)
            .await
            .map_err(map_sync_req_repo_err)?;

        if let Some(request) = high_priority {
            self.handle(request).await?;
            return Ok(());
        }

        let low_priority = self
            .user_info_sync_requested_repository
            .pop_oldest(true)
            .await
            .map_err(map_sync_req_repo_err)?;

        if let Some(request) = low_priority {
            self.handle(request).await?;
            return Ok(());
        }

        Err(UserInfoSyncJobHandlerError::NoRequestToHandle)
    }
}

#[instrument(level = "trace", skip_all)]
fn map_oauth_err(err: OAuthError) -> UserInfoSyncJobHandlerError {
    match err {
        OAuthError::OAuthUnavailable => {
            error!("OAuthError::OAuthUnavailable");
            UserInfoSyncJobHandlerError::TemporaryUnavailable
        }
        OAuthError::TokenExpired => {
            error!("User info sync job failed with expired token");
            UserInfoSyncJobHandlerError::TemporaryUnavailable
        }
        OAuthError::AccountDisabled | OAuthError::AccountDeleted => {
            error!("User info sync job failed with unreadable account");
            UserInfoSyncJobHandlerError::TemporaryUnavailable
        }
    }
}

#[instrument(level = "trace", skip_all)]
fn map_user_repo_err(err: AuthenticatedUserRepositoryError) -> UserInfoSyncJobHandlerError {
    match err {
        AuthenticatedUserRepositoryError::ServiceUnavailable => {
            error!("AuthenticatedUserRepositoryError::ServiceUnavailable");
            UserInfoSyncJobHandlerError::TemporaryUnavailable
        }
    }
}

#[instrument(level = "trace", skip_all)]
fn map_sync_req_repo_err(err: UserInfoSyncRequestedRepositoryError) -> UserInfoSyncJobHandlerError {
    match err {
        UserInfoSyncRequestedRepositoryError::ServiceUnavailable => {
            error!("UserInfoSyncRequestedRepositoryError::ServiceUnavailable");
            UserInfoSyncJobHandlerError::TemporaryUnavailable
        }
    }
}

#[instrument(level = "trace", skip_all)]
fn map_role_sync_req_repo_err(
    err: RoleSyncRequestedRepositoryError,
) -> UserInfoSyncJobHandlerError {
    match err {
        RoleSyncRequestedRepositoryError::ServiceUnavailable => {
            error!("RoleSyncRequestedRepositoryError::ServiceUnavailable");
            UserInfoSyncJobHandlerError::TemporaryUnavailable
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::authentication::authenticated_user::{
        AuthenticatedUserSnapshot, LastClass, MockAuthenticatedUserRepository,
    };
    use domain::jobs::role_sync_job::MockRoleSyncRequestedRepository;
    use domain::jobs::user_info_sync_job::MockUserInfoSyncRequestedRepository;
    use domain::ports::oauth::{MockOAuthPort, OAuthToken, UserInfoDto};
    use domain_shared::authentication::{AccessToken, RefreshToken, UserGroup};
    use domain_shared::discord::UserId;

    fn token() -> OAuthToken {
        OAuthToken {
            access_token: AccessToken("access".to_string()),
            expires_at: Utc::now(),
            refresh_token: RefreshToken("refresh".to_string()),
        }
    }

    /// Syncs a user from the class 2B and returns what gets saved.
    async fn sync(oauth_port: MockOAuthPort) -> AuthenticatedUserSnapshot {
        let (saved_tx, saved_rx) = std::sync::mpsc::channel();
        let mut users = MockAuthenticatedUserRepository::new();
        users.expect_find_by_user_id().returning(|user_id| {
            Ok(Some(AuthenticatedUser::from_snapshot(
                AuthenticatedUserSnapshot {
                    user_id,
                    name: "Test".to_string(),
                    email: "test@example.com".to_string(),
                    oauth_token: token(),
                    class_id: Some("2B".to_string()),
                    last_class: Some(LastClass {
                        class_id: "2B".to_string(),
                        seen_at: Utc::now(),
                    }),
                    school_account_status: SchoolAccountStatus::Active,
                    graduate_override: None,
                    former_student: false,
                    authenticated_at: Utc::now(),
                },
            )))
        });
        users.expect_save().times(1).returning(move |user| {
            saved_tx.send(user.to_snapshot()).unwrap();
            Ok(())
        });
        let mut role_syncs = MockRoleSyncRequestedRepository::new();
        role_syncs.expect_save().times(1).returning(|_| Ok(()));
        let mut user_info_syncs = MockUserInfoSyncRequestedRepository::new();
        user_info_syncs.expect_pop_oldest().returning(|_| {
            Ok(Some(UserInfoSyncRequested {
                user_id: UserId(1),
                queued_at: Utc::now() - Duration::seconds(1),
                low_priority: false,
            }))
        });

        UserInfoSyncJobHandler::new(users, role_syncs, user_info_syncs, oauth_port)
            .tick()
            .await
            .unwrap();

        saved_rx.try_recv().unwrap()
    }

    fn unreadable_account(error: fn() -> OAuthError) -> MockOAuthPort {
        let mut oauth_port = MockOAuthPort::new();
        oauth_port
            .expect_refresh_token()
            .returning(move |_| Box::pin(async move { Err(error()) }));
        oauth_port
    }

    #[tokio::test]
    async fn expired_token_does_not_take_the_class_away() {
        let user = sync(unreadable_account(|| OAuthError::TokenExpired)).await;

        assert_eq!(user.class_id.as_deref(), Some("2B"));
        assert_eq!(
            user.school_account_status,
            SchoolAccountStatus::TokenExpired
        );
    }

    #[tokio::test]
    async fn deleted_account_loses_the_class_but_keeps_the_last_one() {
        let user = sync(unreadable_account(|| OAuthError::AccountDeleted)).await;

        assert_eq!(user.class_id, None);
        assert_eq!(user.last_class.unwrap().class_id, "2B");
        assert_eq!(user.school_account_status, SchoolAccountStatus::Deleted);
    }

    #[tokio::test]
    async fn outage_changes_nothing() {
        let user = sync(unreadable_account(|| OAuthError::OAuthUnavailable)).await;

        assert_eq!(user.class_id.as_deref(), Some("2B"));
        assert_eq!(user.school_account_status, SchoolAccountStatus::Active);
    }

    #[tokio::test]
    async fn readable_account_updates_the_class() {
        let mut oauth_port = MockOAuthPort::new();
        oauth_port
            .expect_refresh_token()
            .returning(|_| Box::pin(async { Ok(token()) }));
        oauth_port.expect_get_user_info().returning(|_| {
            Box::pin(async {
                Ok(UserInfoDto {
                    name: "Test".to_string(),
                    email: "test@example.com".to_string(),
                    groups: vec![UserGroup {
                        id: "id".to_string(),
                        name: None,
                        mail: Some("3b@ssps.cz".to_string()),
                    }],
                })
            })
        });

        let user = sync(oauth_port).await;

        assert_eq!(user.class_id.as_deref(), Some("3B"));
        assert_eq!(user.last_class.unwrap().class_id, "3B");
    }
}
