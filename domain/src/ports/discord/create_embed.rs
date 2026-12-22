use chrono::{DateTime, Utc};

#[derive(Debug, PartialEq, Eq)]
pub struct CreateEmbed {
    pub title: String,
    pub url: String,
    pub description: String,
    pub image_url: String,
    pub footer: String,
    pub timestamp: DateTime<Utc>,
}
