use crate::ports::discord::{CreateEmbed, CreateMessage};
use async_trait::async_trait;
use chrono::{DateTime, Duration, TimeDelta, Utc};
use thiserror::Error;
use tracing::instrument;

/// Anyone can upload to the gallery without an approval. This is the time its moderators have to
/// remove an artwork before it gets to Discord.
const MODERATION_DELAY: TimeDelta = Duration::hours(1);
/// Prevents flooding the channel with the whole gallery when the bot is started for the first time.
const MAX_AGE: TimeDelta = Duration::days(2);

const GALLERY_URL: &str = "https://spacegallery.cz/";
const DEFAULT_TITLE: &str = "Příspěvek z komunity";
const MAX_TITLE_LENGTH: usize = 256;
const MAX_DESCRIPTION_LENGTH: usize = 1000;
const MAX_AUTHOR_LENGTH: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GalleryArtwork {
    pub id: String,
    pub title: String,
    pub comment: String,
    pub author: String,
    pub image_url: String,
    pub uploaded_at: DateTime<Utc>,
}

/// Selects the artworks that should be on Discord by now, starting with the oldest one.
#[instrument(level = "trace", skip(artworks))]
pub fn select_artworks_to_repost(
    mut artworks: Vec<GalleryArtwork>,
    now: DateTime<Utc>,
) -> Vec<GalleryArtwork> {
    artworks.retain(|artwork| {
        let age = now - artwork.uploaded_at;
        age >= MODERATION_DELAY && age <= MAX_AGE
    });
    artworks.sort_by_key(|artwork| artwork.uploaded_at);
    artworks
}

/// The texts come from strangers, so they belong to the embed only, where mentions do not ping.
#[instrument(level = "trace")]
pub fn create_artwork_message(artwork: &GalleryArtwork) -> CreateMessage {
    let title = match artwork.title.trim() {
        "" => DEFAULT_TITLE,
        title => title,
    };
    let footer = match artwork.author.trim() {
        "" => "Space Gallery".to_string(),
        author => format!("Space Gallery • {}", truncate(author, MAX_AUTHOR_LENGTH)),
    };

    CreateMessage::default().embed(CreateEmbed {
        title: truncate(title, MAX_TITLE_LENGTH),
        url: GALLERY_URL.to_string(),
        description: truncate(artwork.comment.trim(), MAX_DESCRIPTION_LENGTH),
        image_url: artwork.image_url.clone(),
        footer,
        timestamp: artwork.uploaded_at,
    })
}

#[instrument(level = "trace", skip(text))]
fn truncate(text: &str, max_length: usize) -> String {
    if text.chars().count() <= max_length {
        return text.to_string();
    }

    text.chars()
        .take(max_length - 1)
        .chain(std::iter::once('…'))
        .collect()
}

#[cfg_attr(feature = "mock", mockall::automock)]
#[async_trait]
pub trait RepostedArtworkRepository {
    async fn is_reposted(&self, artwork_id: &str) -> Result<bool, RepostedArtworkRepositoryError>;
    async fn mark_reposted(&self, artwork_id: &str) -> Result<(), RepostedArtworkRepositoryError>;
}

#[derive(Debug, Error)]
pub enum RepostedArtworkRepositoryError {
    #[error("Service unavailable")]
    ServiceUnavailable,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn artwork(id: &str, uploaded_at: DateTime<Utc>) -> GalleryArtwork {
        GalleryArtwork {
            id: id.to_string(),
            title: String::new(),
            comment: String::new(),
            author: String::new(),
            image_url: "https://example.com/image".to_string(),
            uploaded_at,
        }
    }

    #[test]
    fn selects_moderated_and_recent_artworks_from_the_oldest() {
        let now = Utc::now();
        let artworks = vec![
            artwork("too new", now - Duration::minutes(59)),
            artwork("newer", now - Duration::hours(2)),
            artwork("older", now - Duration::hours(47)),
            artwork("too old", now - Duration::hours(49)),
        ];

        let selected = select_artworks_to_repost(artworks, now);

        let ids: Vec<_> = selected.iter().map(|artwork| artwork.id.as_str()).collect();
        assert_eq!(ids, ["older", "newer"]);
    }

    #[test]
    fn message_does_not_ping_and_fits_discord_limits() {
        let message = create_artwork_message(&GalleryArtwork {
            title: "@everyone".to_string(),
            comment: "ž".repeat(5000),
            author: "Autor".to_string(),
            ..artwork("id", Utc::now())
        });

        assert_eq!(message.content, None);
        let embed = message.embed.unwrap();
        assert_eq!(embed.title, "@everyone");
        assert_eq!(embed.description.chars().count(), MAX_DESCRIPTION_LENGTH);
        assert!(embed.description.ends_with('…'));
        assert_eq!(embed.footer, "Space Gallery • Autor");
    }

    #[test]
    fn untitled_artwork_has_default_title() {
        let message = create_artwork_message(&artwork("id", Utc::now()));

        assert_eq!(message.embed.unwrap().title, DEFAULT_TITLE);
    }
}
