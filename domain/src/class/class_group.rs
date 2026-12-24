use crate::class::class_id::{get_class_id, get_class_year};
use domain_shared::authentication::UserGroup;
use tracing::{instrument, warn};

/// Finds the class the user attends by their groups.
///
/// If the user is still a member of their previous class, the class of the highest year wins.
#[instrument(level = "trace", skip_all)]
pub fn find_class_id(groups: &[UserGroup]) -> Option<String> {
    let class_id = groups
        .iter()
        .filter_map(get_class_id)
        .max_by_key(|class_id| get_class_year(class_id));

    if class_id.is_none() {
        warn!(
            groups = ?groups,
            "Should have found class group, but no class group found in user's groups",
        );
    }

    class_id
}

#[cfg(test)]
mod tests {
    use super::*;

    fn groups(mails: &[&str]) -> Vec<UserGroup> {
        mails
            .iter()
            .map(|mail| UserGroup {
                id: mail.to_string(),
                name: None,
                mail: Some(mail.to_string()),
            })
            .collect()
    }

    #[test]
    fn finds_class_among_other_groups() {
        let groups = groups(&["studenti@ssps.cz", "2k@ssps.cz", "1A-matematika@ssps.cz"]);

        assert_eq!(find_class_id(&groups).as_deref(), Some("2K"));
    }

    #[test]
    fn prefers_current_class_over_previous_one() {
        let expected = Some("C3A".to_string());

        assert_eq!(
            find_class_id(&groups(&["C2A@ssps.cz", "C3A@ssps.cz"])),
            expected
        );
        assert_eq!(
            find_class_id(&groups(&["C3A@ssps.cz", "C2A@ssps.cz"])),
            expected
        );
    }

    #[test]
    fn no_class_group() {
        assert_eq!(find_class_id(&groups(&["ucitele@ssps.cz"])), None);
    }
}
