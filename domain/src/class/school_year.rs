use chrono::{DateTime, Datelike, Utc};
use tracing::instrument;

/// The calendar year in which the school year containing the given moment started.
#[instrument(level = "trace")]
pub fn school_year(at: DateTime<Utc>) -> i32 {
    const SEPTEMBER: u32 = 9;

    if at.month() >= SEPTEMBER {
        at.year()
    } else {
        at.year() - 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn school_year_changes_in_september() {
        let august = Utc.with_ymd_and_hms(2026, 8, 31, 23, 59, 59).unwrap();
        let september = Utc.with_ymd_and_hms(2026, 9, 1, 0, 0, 0).unwrap();
        let january = Utc.with_ymd_and_hms(2027, 1, 1, 0, 0, 0).unwrap();

        assert_eq!(school_year(august), 2025);
        assert_eq!(school_year(september), 2026);
        assert_eq!(school_year(january), 2026);
    }
}
