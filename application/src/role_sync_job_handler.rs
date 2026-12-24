use application_ports::role_sync_job_handler::{RoleSyncJobHandlerError, RoleSyncJobHandlerPort};
use chrono::{Duration, TimeDelta, Utc};
use domain::authentication::authenticated_user::{
    AuthenticatedUserRepository, AuthenticatedUserRepositoryError,
};
use domain::class::class_id::create_class_ids;
use domain::jobs::role_sync_job::{
    RoleSyncRequested, RoleSyncRequestedRepository, RoleSyncRequestedRepositoryError,
};
use domain::ports::discord::{DiscordError, DiscordPort};
use domain::roles::RolesDiffService;
use domain_shared::discord::RoleId;
use std::time::Instant;
use tracing::{error, info, instrument, warn};

/// How long it may take to notice that a class role was created or deleted
const ROLES_REFRESH_INTERVAL: std::time::Duration = std::time::Duration::from_secs(10 * 60);

pub struct RoleSyncJobHandler<
    TDiscordPort,
    TAuthenticatedUserRepository,
    TRoleSyncRequestedRepository,
> {
    discord_port: TDiscordPort,
    authenticated_user_repository: TAuthenticatedUserRepository,
    role_sync_requested_repository: TRoleSyncRequestedRepository,
    everyone_roles: Vec<RoleId>,
    additional_student_roles: Vec<RoleId>,
    roles_diff_service: Option<(RolesDiffService, Instant)>,
    unknown_class_role_id: RoleId,
    graduate_role_id: Option<RoleId>,
}

impl<TDiscordPort, TAuthenticatedUserRepository, TRoleSyncRequestedRepository>
    RoleSyncJobHandler<TDiscordPort, TAuthenticatedUserRepository, TRoleSyncRequestedRepository>
where
    TDiscordPort: DiscordPort + Send + Sync,
    TAuthenticatedUserRepository: AuthenticatedUserRepository + Send + Sync,
    TRoleSyncRequestedRepository: RoleSyncRequestedRepository + Send + Sync,
{
    #[instrument(level = "trace", skip_all)]
    pub fn new(
        discord_port: TDiscordPort,
        authenticated_user_repository: TAuthenticatedUserRepository,
        role_sync_requested_repository: TRoleSyncRequestedRepository,
        everyone_roles: Vec<RoleId>,
        additional_student_roles: Vec<RoleId>,
        unknown_class_role_id: RoleId,
        graduate_role_id: Option<RoleId>,
    ) -> Self {
        Self {
            discord_port,
            authenticated_user_repository,
            role_sync_requested_repository,
            everyone_roles,
            additional_student_roles,
            roles_diff_service: None,
            unknown_class_role_id,
            graduate_role_id,
        }
    }

    #[instrument(level = "info", skip(self))]
    async fn handle(&mut self, request: RoleSyncRequested) -> Result<(), RoleSyncJobHandlerError> {
        const MIN_DURATION_SINCE_QUEUED: TimeDelta = Duration::milliseconds(400);
        const WAIT_TICK_DURATION: TimeDelta = Duration::milliseconds(100);
        let can_sync_since = request.queued_at + MIN_DURATION_SINCE_QUEUED;
        loop {
            if can_sync_since <= chrono::Utc::now() {
                break;
            }

            tokio::time::sleep(WAIT_TICK_DURATION.to_std().unwrap()).await;
        }

        let is_outdated = self
            .roles_diff_service
            .as_ref()
            .is_none_or(|(_, created_at)| created_at.elapsed() >= ROLES_REFRESH_INTERVAL);
        if is_outdated {
            let roles_diff_service = self.create_roles_diff_service().await?;
            self.roles_diff_service = Some((roles_diff_service, Instant::now()));
        }
        let (roles_diff_service, _) = self.roles_diff_service.as_mut().ok_or_else(|| {
            error!("Unreachable: roles_diff_service is None, but it should be Some at this point");
            RoleSyncJobHandlerError::TemporaryUnavailable
        })?;

        let (assigned_roles, user) = tokio::try_join!(
            async {
                self.discord_port
                    .find_user_roles(request.user_id)
                    .await
                    .map_err(map_discord_err)
            },
            async {
                self.authenticated_user_repository
                    .find_by_user_id(request.user_id)
                    .await
                    .map_err(map_user_repo_err)
            }
        )?;
        let assigned_roles = match assigned_roles {
            None => return Ok(()), // User not found on the guild, nothing to do
            Some(assigned_roles) => assigned_roles,
        };

        let assigned_roles = assigned_roles.iter().map(|r| r.role_id).collect::<Vec<_>>();

        let class_without_role = user
            .as_ref()
            .and_then(|user| roles_diff_service.find_class_without_role(user, Utc::now()));
        if let Some(class_id) = class_without_role {
            match self
                .discord_port
                .find_or_create_role_by_name(&class_id, "Role for students of class")
                .await
            {
                Ok(role) => {
                    info!(class_id, role_id = role.role_id.0, "Class role is ready");
                    roles_diff_service
                        .class_id_to_role_id
                        .push((class_id, role.role_id));
                }
                // The user gets the unknown class role, the other roles have to be synced anyway
                Err(err) => warn!(class_id, "Failed to create class role: {}", err),
            }
        }

        let mut role_diff = roles_diff_service.diff_roles(user.as_ref(), Utc::now());
        role_diff.optimize_by_already_assigned_roles(&assigned_roles);

        self.discord_port
            .apply_role_diff(request.user_id, &role_diff, "Role sync job handler")
            .await
            .map_err(map_discord_err)?;

        info!(
            "Successfully synced roles for user {:?} with diff {:?}",
            request.user_id, role_diff,
        );

        Ok(())
    }

    #[instrument(level = "trace", skip(self))]
    async fn create_roles_diff_service(&self) -> Result<RolesDiffService, RoleSyncJobHandlerError> {
        let roles = self
            .discord_port
            .find_all_roles()
            .await
            .map_err(map_discord_err)?;

        let class_id_to_role_id = create_class_ids()
            .into_iter()
            .filter_map(|class_id| {
                let role = roles
                    .iter()
                    .find(|role| role.name.eq_ignore_ascii_case(&class_id))?;
                Some((class_id, role.role_id))
            })
            .collect();

        Ok(RolesDiffService {
            everyone_roles: self.everyone_roles.clone(),
            additional_student_roles: self.additional_student_roles.clone(),
            unknown_class_role_id: self.unknown_class_role_id,
            graduate_role_id: self.graduate_role_id,
            class_id_to_role_id,
        })
    }
}

impl<TDiscordPort, TAuthenticatedUserRepository, TRoleSyncRequestedRepository>
    RoleSyncJobHandlerPort
    for RoleSyncJobHandler<TDiscordPort, TAuthenticatedUserRepository, TRoleSyncRequestedRepository>
where
    TDiscordPort: DiscordPort + Send + Sync,
    TAuthenticatedUserRepository: AuthenticatedUserRepository + Send + Sync,
    TRoleSyncRequestedRepository: RoleSyncRequestedRepository + Send + Sync,
{
    #[instrument(level = "debug", skip_all)]
    async fn tick(&mut self) -> Result<(), RoleSyncJobHandlerError> {
        let high_priority = self
            .role_sync_requested_repository
            .pop_oldest(false)
            .await
            .map_err(map_sync_req_repo_err)?;

        if let Some(request) = high_priority {
            self.handle(request).await?;
            return Ok(());
        }

        let low_priority = self
            .role_sync_requested_repository
            .pop_oldest(true)
            .await
            .map_err(map_sync_req_repo_err)?;

        if let Some(request) = low_priority {
            self.handle(request).await?;
            return Ok(());
        }

        Err(RoleSyncJobHandlerError::NoRequestToHandle)
    }
}

#[instrument(level = "trace", skip_all)]
fn map_discord_err(err: DiscordError) -> RoleSyncJobHandlerError {
    match err {
        DiscordError::DiscordUnavailable => {
            error!("DiscordError::DiscordUnavailable");
            RoleSyncJobHandlerError::TemporaryUnavailable
        }
    }
}

#[instrument(level = "trace", skip_all)]
fn map_user_repo_err(err: AuthenticatedUserRepositoryError) -> RoleSyncJobHandlerError {
    match err {
        AuthenticatedUserRepositoryError::ServiceUnavailable => {
            error!("AuthenticatedUserRepositoryError::ServiceUnavailable");
            RoleSyncJobHandlerError::TemporaryUnavailable
        }
    }
}

#[instrument(level = "trace", skip_all)]
fn map_sync_req_repo_err(err: RoleSyncRequestedRepositoryError) -> RoleSyncJobHandlerError {
    match err {
        RoleSyncRequestedRepositoryError::ServiceUnavailable => {
            error!("RoleSyncRequestedRepositoryError::ServiceUnavailable");
            RoleSyncJobHandlerError::TemporaryUnavailable
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::authentication::authenticated_user::{
        AuthenticatedUser, AuthenticatedUserSnapshot, MockAuthenticatedUserRepository,
    };
    use domain::authentication::school_account_status::SchoolAccountStatus;
    use domain::jobs::role_sync_job::MockRoleSyncRequestedRepository;
    use domain::ports::discord::{MockDiscordPort, Role};
    use domain::ports::oauth::OAuthToken;
    use domain_shared::authentication::{AccessToken, RefreshToken};
    use domain_shared::discord::UserId;

    const UNKNOWN_CLASS: RoleId = RoleId(1);
    const CLASS_1A: RoleId = RoleId(2);
    const NEW_ROLE: RoleId = RoleId(3);

    /// Syncs two students of the given class and returns what roles were assigned to them.
    async fn sync_two_students(
        class_id: &'static str,
        mut discord: MockDiscordPort,
    ) -> Vec<Vec<RoleId>> {
        let (assigned_tx, assigned_rx) = std::sync::mpsc::channel();
        discord.expect_find_all_roles().returning(|| {
            Box::pin(async {
                Ok(vec![Role {
                    role_id: CLASS_1A,
                    name: "1A".to_string(),
                }])
            })
        });
        discord
            .expect_find_user_roles()
            .returning(|_| Box::pin(async { Ok(Some(Vec::new())) }));
        discord
            .expect_apply_role_diff()
            .returning(move |_, role_diff, _| {
                assigned_tx.send(role_diff.to_assign().to_vec()).unwrap();
                Box::pin(async { Ok(()) })
            });
        let mut users = MockAuthenticatedUserRepository::new();
        users.expect_find_by_user_id().returning(move |user_id| {
            Ok(Some(AuthenticatedUser::from_snapshot(
                AuthenticatedUserSnapshot {
                    user_id,
                    name: "Test".to_string(),
                    email: "test@example.com".to_string(),
                    oauth_token: OAuthToken {
                        access_token: AccessToken("access".to_string()),
                        expires_at: Utc::now(),
                        refresh_token: RefreshToken("refresh".to_string()),
                    },
                    class_id: Some(class_id.to_string()),
                    last_class: None,
                    school_account_status: SchoolAccountStatus::Active,
                    graduate_override: None,
                    former_student: false,
                    authenticated_at: Utc::now(),
                },
            )))
        });
        let mut role_syncs = MockRoleSyncRequestedRepository::new();
        role_syncs.expect_pop_oldest().returning(|_| {
            Ok(Some(RoleSyncRequested {
                user_id: UserId(1),
                queued_at: Utc::now() - Duration::seconds(1),
                low_priority: false,
            }))
        });

        let mut handler = RoleSyncJobHandler::new(
            discord,
            users,
            role_syncs,
            Vec::new(),
            Vec::new(),
            UNKNOWN_CLASS,
            None,
        );
        handler.tick().await.unwrap();
        handler.tick().await.unwrap();

        assigned_rx.try_iter().collect()
    }

    #[tokio::test]
    async fn missing_class_role_is_created_once() {
        let mut discord = MockDiscordPort::new();
        discord
            .expect_find_or_create_role_by_name()
            .withf(|name, _| name == "C2B")
            .times(1)
            .returning(|name, _| {
                let name = name.to_string();
                Box::pin(async {
                    Ok(Role {
                        role_id: NEW_ROLE,
                        name,
                    })
                })
            });

        let assigned = sync_two_students("C2B", discord).await;

        assert_eq!(assigned, [[NEW_ROLE], [NEW_ROLE]]);
    }

    #[tokio::test]
    async fn existing_class_role_is_used() {
        // Creating a role would panic, as it is not expected
        let assigned = sync_two_students("1A", MockDiscordPort::new()).await;

        assert_eq!(assigned, [[CLASS_1A], [CLASS_1A]]);
    }

    #[tokio::test]
    async fn failed_creation_does_not_block_the_sync() {
        let mut discord = MockDiscordPort::new();
        discord
            .expect_find_or_create_role_by_name()
            .returning(|_, _| Box::pin(async { Err(DiscordError::DiscordUnavailable) }));

        let assigned = sync_two_students("C2B", discord).await;

        assert_eq!(assigned, [[UNKNOWN_CLASS], [UNKNOWN_CLASS]]);
    }
}
