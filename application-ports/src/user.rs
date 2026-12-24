use chrono::Duration;
use domain_shared::discord::UserId;
use std::future::Future;
use thiserror::Error;

pub trait UserPort {
    fn get_user_info(
        &mut self,
        user_id: UserId,
    ) -> impl Future<Output = Result<Option<AuthenticatedUserInfoDto>, UserError>> + Send;
    fn refresh_user_roles(
        &mut self,
        user_id: UserId,
    ) -> impl Future<Output = Result<(), UserError>> + Send;
    fn refresh_user_info(
        &mut self,
        user_id: UserId,
    ) -> impl Future<Output = Result<Duration, UserError>> + Send;
    /// Decides whether the user is a graduate. With None, the decision is left to the bot.
    fn set_graduate(
        &mut self,
        user_id: UserId,
        graduate: Option<bool>,
    ) -> impl Future<Output = Result<(), UserError>> + Send;
    /// Decides that the user is no longer a student, whatever their school account says.
    fn set_former_student(
        &mut self,
        user_id: UserId,
        former_student: bool,
    ) -> impl Future<Output = Result<(), UserError>> + Send;
}

#[derive(Debug, Error)]
pub enum UserError {
    #[error("Authenticated user not found")]
    AuthenticatedUserNotFound,
    #[error("Service is temporarily unavailable")]
    TemporaryUnavailable,
}

pub enum SchoolAccountStatusDto {
    Active,
    TokenExpired,
    Disabled,
    Deleted,
}

pub struct AuthenticatedUserInfoDto {
    pub user_id: UserId,
    pub name: String,
    pub email: String,
    pub class_id: Option<String>,
    pub last_class_id: Option<String>,
    pub school_account_status: SchoolAccountStatusDto,
    pub is_graduate: bool,
    pub is_former_student: bool,
    pub authenticated_at: chrono::DateTime<chrono::Utc>,
}
