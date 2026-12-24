use crate::authentication::authenticated_user::AuthenticatedUser;
use crate::ports::discord::RoleDiff;
use domain_shared::discord::RoleId;
use tracing::{instrument, warn};

pub struct RolesDiffService {
    pub everyone_roles: Vec<RoleId>,
    pub additional_student_roles: Vec<RoleId>,
    pub unknown_class_role_id: RoleId,
    pub class_id_to_role_id: Vec<(String, RoleId)>,
}

impl RolesDiffService {
    #[instrument(level = "trace", skip_all)]
    pub fn diff_roles(&self, user: Option<&AuthenticatedUser>) -> RoleDiff {
        let mut diff = RoleDiff::default();

        self.diff_everyone_roles(&mut diff);
        self.diff_additional_student_roles(user, &mut diff);
        self.diff_class_roles(user, &mut diff);

        diff
    }

    #[instrument(level = "trace", skip_all)]
    fn diff_everyone_roles(&self, diff: &mut RoleDiff) {
        for everyone_role in &self.everyone_roles {
            diff.assign(*everyone_role);
        }
    }

    #[instrument(level = "trace", skip_all)]
    fn diff_additional_student_roles(&self, user: Option<&AuthenticatedUser>, diff: &mut RoleDiff) {
        for additional_student_role in &self.additional_student_roles {
            if let Some(_user) = user {
                diff.assign(*additional_student_role);
            } else {
                diff.remove(*additional_student_role);
            }
        }
    }

    #[instrument(level = "trace", skip_all)]
    fn diff_class_roles(&self, user: Option<&AuthenticatedUser>, diff: &mut RoleDiff) {
        diff.remove(self.unknown_class_role_id);

        for (_, role_id) in &self.class_id_to_role_id {
            diff.remove(*role_id);
        }

        let Some(user) = user else {
            return;
        };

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
    use chrono::Utc;
    use domain_shared::authentication::{AccessToken, RefreshToken};
    use domain_shared::discord::UserId;

    const EVERYONE: RoleId = RoleId(1);
    const STUDENT: RoleId = RoleId(2);
    const UNKNOWN_CLASS: RoleId = RoleId(3);
    const CLASS_4A: RoleId = RoleId(4);
    const CLASS_4B: RoleId = RoleId(5);

    fn service() -> RolesDiffService {
        RolesDiffService {
            everyone_roles: vec![EVERYONE],
            additional_student_roles: vec![STUDENT],
            unknown_class_role_id: UNKNOWN_CLASS,
            class_id_to_role_id: vec![("4A".to_string(), CLASS_4A), ("4B".to_string(), CLASS_4B)],
        }
    }

    fn user(class_id: Option<&str>) -> AuthenticatedUser {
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
            school_account_status: SchoolAccountStatus::Active,
            authenticated_at: Utc::now(),
        })
    }

    #[test]
    fn student_gets_only_their_class() {
        let user = user(Some("4A"));

        let diff = service().diff_roles(Some(&user));

        assert_eq!(diff.to_assign(), [EVERYONE, STUDENT, CLASS_4A]);
        assert_eq!(diff.to_remove(), [UNKNOWN_CLASS, CLASS_4B]);
    }

    #[test]
    fn class_without_discord_role_is_unknown() {
        let user = user(Some("4C"));

        let diff = service().diff_roles(Some(&user));

        assert_eq!(diff.to_assign(), [EVERYONE, STUDENT, UNKNOWN_CLASS]);
    }
}
