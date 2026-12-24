use domain::ports::oauth::OAuthError;
use oauth2::basic::BasicErrorResponseType;
use tracing::{instrument, warn};

/// Finds out why the refresh token was refused.
///
/// The OAuth error itself is the same for an expired token and a deleted account, they differ only
/// in the Entra error code at the beginning of the error description.
/// See https://learn.microsoft.com/en-us/entra/identity-platform/reference-error-codes
#[instrument(level = "trace", skip(description))]
pub fn map_refresh_error(error: &BasicErrorResponseType, description: Option<&str>) -> OAuthError {
    let code = description.and_then(get_entra_error_code);
    warn!(?error, code, "OAuth refresh token was refused");

    match code {
        // UserAccountNotFound; the latter is an undocumented variant for deleted accounts
        Some(50034 | 500341) => return OAuthError::AccountDeleted,
        // UserDisabled
        Some(50057) => return OAuthError::AccountDisabled,
        _ => {}
    }

    match error {
        // The refresh token is expired or revoked
        BasicErrorResponseType::InvalidGrant => OAuthError::TokenExpired,
        // The user has to sign in again, e.g. because of the multi-factor authentication
        BasicErrorResponseType::Extension(error)
            if ["interaction_required", "login_required", "consent_required"]
                .contains(&error.as_str()) =>
        {
            OAuthError::TokenExpired
        }
        _ => OAuthError::OAuthUnavailable,
    }
}

/// Parses the number out of e.g. `AADSTS50057: The user account is disabled.`
#[instrument(level = "trace", skip_all)]
fn get_entra_error_code(description: &str) -> Option<u32> {
    let (_, rest) = description.split_once("AADSTS")?;
    let code = rest.split(|c: char| !c.is_ascii_digit()).next()?;
    code.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinguishes_deleted_and_disabled_accounts_from_expired_tokens() {
        let invalid_grant = BasicErrorResponseType::InvalidGrant;

        for description in [
            "AADSTS50034: The user account {EUII Hidden} does not exist in the directory.",
            "AADSTS500341: The user account {EUII Hidden} has been deleted from the directory.",
        ] {
            assert!(matches!(
                map_refresh_error(&invalid_grant, Some(description)),
                OAuthError::AccountDeleted,
            ));
        }
        assert!(matches!(
            map_refresh_error(
                &invalid_grant,
                Some("AADSTS50057: The user account is disabled. Trace ID: 50034"),
            ),
            OAuthError::AccountDisabled,
        ));
        for description in [
            None,
            Some("AADSTS700082: The refresh token has expired due to inactivity."),
            Some("AADSTS50173: The provided grant has expired due to it being revoked."),
        ] {
            assert!(matches!(
                map_refresh_error(&invalid_grant, description),
                OAuthError::TokenExpired,
            ));
        }
    }

    #[test]
    fn required_interaction_means_expired_token() {
        let error = BasicErrorResponseType::Extension("interaction_required".to_string());

        assert!(matches!(
            map_refresh_error(&error, Some("AADSTS50076: You must use MFA.")),
            OAuthError::TokenExpired,
        ));
    }

    #[test]
    fn problem_on_our_side_says_nothing_about_the_user() {
        assert!(matches!(
            map_refresh_error(
                &BasicErrorResponseType::InvalidClient,
                Some("AADSTS7000222: The provided client secret keys are expired."),
            ),
            OAuthError::OAuthUnavailable,
        ));
    }
}
