use crate::authentication::create_class_ids;
use domain_shared::authentication::UserGroup;
use tracing::instrument;

/// Returns the class ID in its canonical form (e.g. `C2B`) if the group is a class group.
#[instrument(level = "trace")]
pub fn get_class_id(group: &UserGroup) -> Option<String> {
    let (local_part, domain_part) = group.mail.as_ref()?.split_once('@')?;
    if !check_mail_domain_part(domain_part) {
        return None;
    }

    create_class_ids()
        .into_iter()
        .find(|class_id| class_id.eq_ignore_ascii_case(local_part.trim()))
}

#[instrument(level = "trace")]
pub fn get_class_year(class_id: &str) -> Option<u8> {
    class_id
        .chars()
        .find_map(|c| c.to_digit(10))
        .and_then(|year| year.try_into().ok())
}

/// Checks if the domain part of a mail address matches the school domain.
#[instrument(level = "trace")]
fn check_mail_domain_part(domain_part: &str) -> bool {
    let allowed_domain_parts = ["ssps.cz", "skola.ssps.cz"];

    allowed_domain_parts
        .iter()
        .any(|allowed| domain_part.trim().eq_ignore_ascii_case(allowed))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(mail: Option<&str>) -> UserGroup {
        UserGroup {
            id: "id".to_string(),
            name: None,
            mail: mail.map(|m| m.to_string()),
        }
    }

    #[test]
    fn class_id_is_normalized() {
        assert_eq!(
            get_class_id(&group(Some("c2b@SKOLA.ssps.cz"))).as_deref(),
            Some("C2B"),
        );
    }

    #[test]
    fn other_groups_are_not_classes() {
        for mail in [
            None,
            Some("ucitele@ssps.cz"),
            Some("3D@ssps.cz"),
            Some("1A-matematika@ssps.cz"),
            Some("1A@example.com"),
            Some("1A"),
        ] {
            assert_eq!(get_class_id(&group(mail)), None, "{mail:?}");
        }
    }
}
