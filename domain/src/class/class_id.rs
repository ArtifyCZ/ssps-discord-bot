use domain_shared::authentication::UserGroup;
use tracing::instrument;

const FINAL_YEAR: u8 = 4;

/// Class naming per campus: (prefixes, suffixes). The year goes in between, e.g. `3GA` or `C2B`.
const CLASS_NAMING: [(&[&str], &[&str]); 2] = [
    // Smíchov
    (&[""], &["A", "B", "C", "G", "GA", "GB", "GC", "GD", "K"]),
    // Radlická
    (&["C", "G", "H", "L"], &["A", "B", "C", "D"]),
];

/// All the class IDs that may exist, not only those that are open this school year.
#[instrument(level = "trace")]
pub fn create_class_ids() -> Vec<String> {
    let mut class_ids = Vec::new();

    for (prefixes, suffixes) in CLASS_NAMING {
        for prefix in prefixes {
            for year in 1..=FINAL_YEAR {
                for suffix in suffixes {
                    class_ids.push(format!("{prefix}{year}{suffix}"));
                }
            }
        }
    }

    class_ids
}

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

/// Some fields of study at Radlická may take only three years. There is no way to tell them apart
/// by the class ID, so their graduates have to be marked by an administrator.
#[instrument(level = "trace")]
pub fn is_final_year_class(class_id: &str) -> bool {
    get_class_year(class_id) == Some(FINAL_YEAR)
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
    fn class_ids_cover_all_known_classes() {
        // The classes of the school year 2026/2027
        let known = [
            "1A", "1B", "1C", "1GA", "1GB", "1GC", "1GD", "1K", "2A", "2B", "2C", "2GA", "2GB",
            "2K", "3A", "3B", "3C", "3GA", "3GB", "3K", "4A", "4B", "4C", "4G", "4K", "C1A", "C2A",
            "C2B", "C3A", "C3B", "C3C", "C4A", "C4B", "C4C", "G2A", "G3A", "G3B", "H1A", "H1B",
            "H2A", "H2B", "H3A", "H3B", "H3C", "H3D", "H4A", "L1A", "L1B", "L2A",
        ];
        let class_ids = create_class_ids();

        for class_id in known {
            assert!(class_ids.contains(&class_id.to_string()), "{class_id}");
        }
    }

    #[test]
    fn class_ids_cover_next_school_year() {
        let class_ids = create_class_ids();

        for class_id in ["2GC", "2GD", "3GA", "4GA", "C2A", "G4B", "L2B", "L3A"] {
            assert!(class_ids.contains(&class_id.to_string()), "{class_id}");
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

    #[test]
    fn only_fourth_year_is_final() {
        assert!(is_final_year_class("4GA"));
        assert!(is_final_year_class("C4B"));
        assert!(!is_final_year_class("H3C"));
    }
}
