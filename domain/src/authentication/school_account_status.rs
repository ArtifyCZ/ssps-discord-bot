use thiserror::Error;
use tracing::instrument;

/// What the last attempt to read the user's school Microsoft account ended up with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SchoolAccountStatus {
    Active,
    /// The account may well exist, but the user has to verify again for us to read it.
    TokenExpired,
    Disabled,
    Deleted,
}

#[derive(Debug, Error)]
#[error("Unknown school account status: {0}")]
pub struct UnknownSchoolAccountStatus(String);

impl SchoolAccountStatus {
    #[instrument(level = "trace")]
    pub fn as_str(&self) -> &'static str {
        match self {
            SchoolAccountStatus::Active => "active",
            SchoolAccountStatus::TokenExpired => "token_expired",
            SchoolAccountStatus::Disabled => "disabled",
            SchoolAccountStatus::Deleted => "deleted",
        }
    }
}

impl TryFrom<&str> for SchoolAccountStatus {
    type Error = UnknownSchoolAccountStatus;

    #[instrument(level = "trace")]
    fn try_from(value: &str) -> Result<Self, Self::Error> {
        match value {
            "active" => Ok(SchoolAccountStatus::Active),
            "token_expired" => Ok(SchoolAccountStatus::TokenExpired),
            "disabled" => Ok(SchoolAccountStatus::Disabled),
            "deleted" => Ok(SchoolAccountStatus::Deleted),
            _ => Err(UnknownSchoolAccountStatus(value.to_string())),
        }
    }
}
