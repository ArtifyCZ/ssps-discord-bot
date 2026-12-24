use application_ports::authentication::{AuthenticationError, AuthenticationPort};
use chrono::Utc;
use domain::authentication::archived_authenticated_user::{
    ArchivedAuthenticatedUserRepository, ArchivedAuthenticatedUserRepositoryError,
    create_archived_authenticated_user_from_user,
};
use domain::authentication::authenticated_user::{
    AuthenticatedUserRepository, AuthenticatedUserRepositoryError,
    create_user_from_successful_authentication,
};
use domain::authentication::user_authentication_request::{
    UserAuthenticationRequestRepository, UserAuthenticationRequestRepositoryError,
    create_user_authentication_request,
};
use domain::class::class_group::find_class_id;
use domain::jobs::role_sync_job::{
    RoleSyncRequestedRepository, RoleSyncRequestedRepositoryError, request_role_sync,
};
use domain::jobs::user_info_sync_job::{
    UserInfoSyncRequestedRepository, UserInfoSyncRequestedRepositoryError, request_user_info_sync,
};
use domain::ports::oauth::{OAuthError, OAuthPort};
use domain_shared::authentication::{AuthenticationLink, ClientCallbackToken, CsrfToken};
use domain_shared::discord::UserId;
use tracing::{Span, error, info, instrument, warn};

pub struct AuthenticationService<
    TArchivedAuthenticatedUserRepository,
    TAuthenticatedUserRepository,
    TRoleSyncRequestedRepository,
    TUserAuthenticationRequestRepository,
    TUserInfoSyncRequestedRepository,
    TOAuthAdapter,
> {
    pub archived_authenticated_user_repository: TArchivedAuthenticatedUserRepository,
    pub authenticated_user_repository: TAuthenticatedUserRepository,
    pub role_sync_requested_repository: TRoleSyncRequestedRepository,
    pub user_authentication_request_repository: TUserAuthenticationRequestRepository,
    pub user_info_sync_requested_repository: TUserInfoSyncRequestedRepository,
    pub oauth_port: TOAuthAdapter,
}

impl<
    TArchivedAuthenticatedUserRepository,
    TAuthenticatedUserRepository,
    TRoleSyncRequestedRepository,
    TUserAuthenticationRequestRepository,
    TUserInfoSyncRequestedRepository,
    TOAuthAdapter,
> AuthenticationPort
    for AuthenticationService<
        TArchivedAuthenticatedUserRepository,
        TAuthenticatedUserRepository,
        TRoleSyncRequestedRepository,
        TUserAuthenticationRequestRepository,
        TUserInfoSyncRequestedRepository,
        TOAuthAdapter,
    >
where
    TArchivedAuthenticatedUserRepository: ArchivedAuthenticatedUserRepository + Send + Sync,
    TAuthenticatedUserRepository: AuthenticatedUserRepository + Send + Sync,
    TRoleSyncRequestedRepository: RoleSyncRequestedRepository + Send + Sync,
    TUserAuthenticationRequestRepository: UserAuthenticationRequestRepository + Send + Sync,
    TUserInfoSyncRequestedRepository: UserInfoSyncRequestedRepository + Send + Sync,
    TOAuthAdapter: OAuthPort + Send + Sync,
{
    #[instrument(level = "info", skip(self))]
    async fn create_authentication_link(
        &mut self,
        user_id: UserId,
    ) -> Result<AuthenticationLink, AuthenticationError> {
        let (link, csrf_token) = self.oauth_port.create_authentication_link().await;

        let request = create_user_authentication_request(csrf_token, user_id);

        self.user_authentication_request_repository
            .save(&request)
            .await
            .map_err(map_auth_req_repo_err)?;

        info!(user_id = user_id.0, "Authentication link created");

        Ok(link)
    }

    #[instrument(level = "info", skip(self, csrf_token, client_callback_token))]
    async fn confirm_authentication(
        &mut self,
        csrf_token: CsrfToken,
        client_callback_token: ClientCallbackToken,
    ) -> Result<UserId, AuthenticationError> {
        let mut request = match self
            .user_authentication_request_repository
            .find_by_csrf_token(&csrf_token)
            .await
            .map_err(map_auth_req_repo_err)?
        {
            Some(request) => request,
            None => {
                warn!(
                    csrf_token = csrf_token.0,
                    "The user tried to authenticate with an invalid CSRF token",
                );
                return Err(AuthenticationError::AuthenticationRequestNotFound);
            }
        };

        if request.is_confirmed() {
            warn!(
                csrf_token = csrf_token.0,
                "The user tried to authenticate with an already confirmed CSRF token",
            );
            return Err(AuthenticationError::AuthenticationRequestAlreadyConfirmed);
        }

        let user_id = request.user_id();
        Span::current().record("user_id", user_id.0);

        let oauth_token = self
            .oauth_port
            .exchange_code_after_callback(client_callback_token)
            .await
            .map_err(|err| match err {
                OAuthError::OAuthUnavailable => AuthenticationError::TemporaryUnavailable,
                OAuthError::TokenExpired
                | OAuthError::AccountDisabled
                | OAuthError::AccountDeleted => {
                    error!(
                        user_id = user_id.0,
                        "User's OAuth token expired during authentication process: {}", err,
                    );
                    AuthenticationError::TemporaryUnavailable
                }
            })?;
        let user_info = self
            .oauth_port
            .get_user_info(&oauth_token.access_token)
            .await
            .map_err(|err| match err {
                OAuthError::OAuthUnavailable => AuthenticationError::TemporaryUnavailable,
                OAuthError::TokenExpired
                | OAuthError::AccountDisabled
                | OAuthError::AccountDeleted => {
                    error!(
                        user_id = user_id.0,
                        "User's OAuth token expired during authentication process: {}", err,
                    );
                    AuthenticationError::TemporaryUnavailable
                }
            })?;

        let previous_user = self
            .authenticated_user_repository
            .find_by_email(&user_info.email)
            .await
            .map_err(map_user_repo_err)?;
        if let Some(ref user) = previous_user {
            warn!(
                user_id = user_id.0,
                email = user.email(),
                "User tried to authenticate with an already used email"
            );
            let archived_user = create_archived_authenticated_user_from_user(user);
            self.archived_authenticated_user_repository
                .save(&archived_user)
                .await
                .map_err(map_archived_user_repo_err)?;
            self.authenticated_user_repository
                .remove(user.user_id())
                .await
                .map_err(map_user_repo_err)?;

            info!(
                user_id = user.user_id().0,
                email = user.email(),
                "Updating user's info due to a new user authenticating with the same email",
            );

            let user_info_request = request_user_info_sync(user.user_id());
            self.user_info_sync_requested_repository
                .save(&user_info_request)
                .await
                .map_err(map_user_info_sync_req_repo_err)?;
        }

        request.confirm();
        let mut user = create_user_from_successful_authentication(
            &request,
            user_info.name,
            user_info.email,
            oauth_token,
        );
        user.update_class(find_class_id(&user_info.groups), Utc::now());
        if let Some(ref previous_user) = previous_user {
            user.inherit_history(previous_user);
        }

        self.authenticated_user_repository
            .save(&user)
            .await
            .map_err(map_user_repo_err)?;
        self.user_authentication_request_repository
            .save(&request)
            .await
            .map_err(map_auth_req_repo_err)?;

        info!(
            user_id = user.user_id().0,
            "Assigning student roles by OAuth2 Azure AD authentication asynchronously",
        );

        let role_sync_request = request_role_sync(user.user_id());
        self.role_sync_requested_repository
            .save(&role_sync_request)
            .await
            .map_err(map_role_sync_req_repo_err)?;

        info!(user_id = user_id.0, "User successfully authenticated");

        Ok(user.user_id())
    }
}

#[instrument(level = "trace", skip_all)]
fn map_user_repo_err(err: AuthenticatedUserRepositoryError) -> AuthenticationError {
    match err {
        AuthenticatedUserRepositoryError::ServiceUnavailable => {
            AuthenticationError::TemporaryUnavailable
        }
    }
}

#[instrument(level = "trace", skip_all)]
fn map_archived_user_repo_err(
    err: ArchivedAuthenticatedUserRepositoryError,
) -> AuthenticationError {
    match err {
        ArchivedAuthenticatedUserRepositoryError::ServiceUnavailable => {
            AuthenticationError::TemporaryUnavailable
        }
    }
}

#[instrument(level = "trace", skip_all)]
fn map_auth_req_repo_err(err: UserAuthenticationRequestRepositoryError) -> AuthenticationError {
    match err {
        UserAuthenticationRequestRepositoryError::TemporaryUnavailable => {
            AuthenticationError::TemporaryUnavailable
        }
    }
}

#[instrument(level = "trace", skip_all)]
fn map_user_info_sync_req_repo_err(
    err: UserInfoSyncRequestedRepositoryError,
) -> AuthenticationError {
    match err {
        UserInfoSyncRequestedRepositoryError::ServiceUnavailable => {
            AuthenticationError::TemporaryUnavailable
        }
    }
}

#[instrument(level = "trace", skip_all)]
fn map_role_sync_req_repo_err(err: RoleSyncRequestedRepositoryError) -> AuthenticationError {
    match err {
        RoleSyncRequestedRepositoryError::ServiceUnavailable => {
            AuthenticationError::TemporaryUnavailable
        }
    }
}
