use crate::authentication::authenticated_user::AuthenticatedUser;
use crate::class::class_id::create_class_ids;
use crate::ports::discord::RoleDiff;
use chrono::{DateTime, Utc};
use domain_shared::discord::RoleId;
use tracing::{instrument, warn};

pub struct RolesDiffService {
    pub everyone_roles: Vec<RoleId>,
    pub additional_student_roles: Vec<RoleId>,
    pub unknown_class_role_id: RoleId,
    /// Graduates are handled as students of an unknown class if there is no role for them
    pub graduate_role_id: Option<RoleId>,
    pub class_id_to_role_id: Vec<(String, RoleId)>,
}

impl RolesDiffService {
    #[instrument(level = "trace", skip_all)]
    pub fn diff_roles(&self, user: Option<&AuthenticatedUser>, now: DateTime<Utc>) -> RoleDiff {
        let mut diff = RoleDiff::default();

        self.diff_everyone_roles(&mut diff);
        self.diff_additional_student_roles(user, &mut diff);
        self.diff_class_roles(user, now, &mut diff);

        diff
    }

    /// Returns the ID of the user's class if they should have a role for it, but there is none.
    #[instrument(level = "trace", skip_all)]
    pub fn find_class_without_role(
        &self,
        user: &AuthenticatedUser,
        now: DateTime<Utc>,
    ) -> Option<String> {
        if user.is_former_student() {
            return None;
        }

        if self.graduate_role_id.is_some() && user.is_graduate(now) {
            return None;
        }

        let class_id = user.class_id()?;
        let has_role = self
            .class_id_to_role_id
            .iter()
            .any(|(c, _)| c.eq_ignore_ascii_case(class_id));
        if has_role {
            return None;
        }

        create_class_ids()
            .into_iter()
            .find(|c| c.eq_ignore_ascii_case(class_id))
    }

    #[instrument(level = "trace", skip_all)]
    fn diff_everyone_roles(&self, diff: &mut RoleDiff) {
        for everyone_role in &self.everyone_roles {
            diff.assign(*everyone_role);
        }
    }

    #[instrument(level = "trace", skip_all)]
    fn diff_additional_student_roles(&self, user: Option<&AuthenticatedUser>, diff: &mut RoleDiff) {
        let is_student = user.is_some_and(|user| !user.is_former_student());
        for additional_student_role in &self.additional_student_roles {
            if is_student {
                diff.assign(*additional_student_role);
            } else {
                diff.remove(*additional_student_role);
            }
        }
    }

    #[instrument(level = "trace", skip_all)]
    fn diff_class_roles(
        &self,
        user: Option<&AuthenticatedUser>,
        now: DateTime<Utc>,
        diff: &mut RoleDiff,
    ) {
        diff.remove(self.unknown_class_role_id);

        for (_, role_id) in &self.class_id_to_role_id {
            diff.remove(*role_id);
        }

        let Some(user) = user else {
            return;
        };

        if let Some(graduate_role_id) = self.graduate_role_id {
            if user.is_graduate(now) {
                diff.assign(graduate_role_id);
                return;
            }

            // Otherwise the role is left alone, as it may have been assigned by hand
            if user.graduate_override() == Some(false) || user.is_former_student() {
                diff.remove(graduate_role_id);
            }
        }

        if user.is_former_student() {
            return;
        }

        let class_role_id = self
            .get_class_role_id(user)
            .unwrap_or(self.unknown_class_role_id);

        diff.assign(class_role_id);
    }

    #[instrument(level = "trace", skip_all)]
    fn get_class_role_id(&self, user: &AuthenticatedUser) -> Option<RoleId> {
        let class_id = user.class_id()?;
        let role_id = self
            .class_id_to_role_id
            .iter()
            .find(|(c, _)| c.eq_ignore_ascii_case(class_id))
            .map(|(_, role_id)| *role_id);

        if role_id.is_none() {
            warn!(
                user_id = user.user_id().0,
                class_id, "There is no Discord role for the user's class",
            );
        }

        role_id
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::authentication::authenticated_user::{AuthenticatedUserSnapshot, LastClass};
    use crate::authentication::school_account_status::SchoolAccountStatus;
    use crate::ports::oauth::OAuthToken;
    use domain_shared::authentication::{AccessToken, RefreshToken};
    use domain_shared::discord::UserId;

    const EVERYONE: RoleId = RoleId(1);
    const STUDENT: RoleId = RoleId(2);
    const UNKNOWN_CLASS: RoleId = RoleId(3);
    const GRADUATE: RoleId = RoleId(4);
    const CLASS_4A: RoleId = RoleId(5);
    const CLASS_4B: RoleId = RoleId(6);

    fn service(graduate_role_id: Option<RoleId>) -> RolesDiffService {
        RolesDiffService {
            everyone_roles: vec![EVERYONE],
            additional_student_roles: vec![STUDENT],
            unknown_class_role_id: UNKNOWN_CLASS,
            graduate_role_id,
            class_id_to_role_id: vec![("4A".to_string(), CLASS_4A), ("4B".to_string(), CLASS_4B)],
        }
    }

    fn user(class_id: Option<&str>, status: SchoolAccountStatus) -> AuthenticatedUser {
        AuthenticatedUser::from_snapshot(AuthenticatedUserSnapshot {
            user_id: UserId(1),
            name: "Test".to_string(),
            email: "test@example.com".to_string(),
            oauth_token: OAuthToken {
                access_token: AccessToken("access".to_string()),
                expires_at: Utc::now(),
                refresh_token: RefreshToken("refresh".to_string()),
            },
            class_id: class_id.map(|c| c.to_string()),
            last_class: Some(LastClass {
                class_id: "4A".to_string(),
                seen_at: Utc::now(),
            }),
            school_account_status: status,
            graduate_override: None,
            former_student: false,
            authenticated_at: Utc::now(),
        })
    }

    #[test]
    fn student_gets_only_their_class() {
        let user = user(Some("4A"), SchoolAccountStatus::Active);

        let diff = service(Some(GRADUATE)).diff_roles(Some(&user), Utc::now());

        assert_eq!(diff.to_assign(), [EVERYONE, STUDENT, CLASS_4A]);
        assert_eq!(diff.to_remove(), [UNKNOWN_CLASS, CLASS_4B]);
    }

    #[test]
    fn graduate_role_replaces_class_roles() {
        let user = user(None, SchoolAccountStatus::Deleted);

        let diff = service(Some(GRADUATE)).diff_roles(Some(&user), Utc::now());

        assert_eq!(diff.to_assign(), [EVERYONE, STUDENT, GRADUATE]);
        assert_eq!(diff.to_remove(), [UNKNOWN_CLASS, CLASS_4A, CLASS_4B]);
    }

    #[test]
    fn graduate_without_graduate_role_configured_has_unknown_class() {
        let user = user(None, SchoolAccountStatus::Deleted);

        let diff = service(None).diff_roles(Some(&user), Utc::now());

        assert_eq!(diff.to_assign(), [EVERYONE, STUDENT, UNKNOWN_CLASS]);
    }

    #[test]
    fn class_without_discord_role_is_unknown() {
        let user = user(Some("4C"), SchoolAccountStatus::Active);

        let diff = service(Some(GRADUATE)).diff_roles(Some(&user), Utc::now());

        assert_eq!(diff.to_assign(), [EVERYONE, STUDENT, UNKNOWN_CLASS]);
    }

    #[test]
    fn finds_only_existing_class_that_has_no_role() {
        let service = service(Some(GRADUATE));
        let find = |class_id| {
            let user = user(class_id, SchoolAccountStatus::Active);
            service.find_class_without_role(&user, Utc::now())
        };

        assert_eq!(find(Some("4c")).as_deref(), Some("4C"));
        assert_eq!(find(Some("4A")), None);
        assert_eq!(find(Some("Admin")), None);
        assert_eq!(find(None), None);
    }

    #[test]
    fn graduate_needs_no_class_role() {
        let user = AuthenticatedUser::from_snapshot(AuthenticatedUserSnapshot {
            graduate_override: Some(true),
            ..user(Some("4C"), SchoolAccountStatus::Active).to_snapshot()
        });

        assert_eq!(
            service(Some(GRADUATE)).find_class_without_role(&user, Utc::now()),
            None,
        );
    }

    #[test]
    fn former_student_has_no_student_roles_whatever_the_school_account_says() {
        for (class_id, status) in [
            (Some("4A"), SchoolAccountStatus::Active),
            (Some("4C"), SchoolAccountStatus::Active),
            (None, SchoolAccountStatus::Deleted),
        ] {
            let user = AuthenticatedUser::from_snapshot(AuthenticatedUserSnapshot {
                former_student: true,
                ..user(class_id, status).to_snapshot()
            });
            let service = service(Some(GRADUATE));

            let diff = service.diff_roles(Some(&user), Utc::now());

            assert_eq!(diff.to_assign(), [EVERYONE]);
            assert_eq!(
                diff.to_remove(),
                [STUDENT, UNKNOWN_CLASS, GRADUATE, CLASS_4A, CLASS_4B],
            );
            assert_eq!(service.find_class_without_role(&user, Utc::now()), None);
        }
    }

    #[test]
    fn former_student_marked_as_graduate_has_only_the_graduate_role() {
        let user = AuthenticatedUser::from_snapshot(AuthenticatedUserSnapshot {
            former_student: true,
            graduate_override: Some(true),
            ..user(Some("4A"), SchoolAccountStatus::Active).to_snapshot()
        });

        let diff = service(Some(GRADUATE)).diff_roles(Some(&user), Utc::now());

        assert_eq!(diff.to_assign(), [EVERYONE, GRADUATE]);
        assert_eq!(
            diff.to_remove(),
            [STUDENT, UNKNOWN_CLASS, CLASS_4A, CLASS_4B],
        );
    }

    #[test]
    fn graduate_role_assigned_by_hand_is_left_alone() {
        let diff = service(Some(GRADUATE)).diff_roles(None, Utc::now());

        assert!(!diff.to_remove().contains(&GRADUATE));
        assert!(diff.to_remove().contains(&STUDENT));
    }

    #[test]
    fn graduate_role_is_removed_by_administrator_decision() {
        let user = AuthenticatedUser::from_snapshot(AuthenticatedUserSnapshot {
            graduate_override: Some(false),
            ..user(None, SchoolAccountStatus::Deleted).to_snapshot()
        });

        let diff = service(Some(GRADUATE)).diff_roles(Some(&user), Utc::now());

        assert!(diff.to_remove().contains(&GRADUATE));
        assert!(diff.to_assign().contains(&UNKNOWN_CLASS));
    }
}
