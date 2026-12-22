pub mod reposted_artwork_repository;

use chrono::DateTime;
use domain::gallery::GalleryArtwork;
use domain::ports::gallery::{GalleryError, GalleryPort};
use reqwest::Client as HttpClient;
use serde::Deserialize;
use std::time::Duration;
use tracing::{instrument, warn};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

pub struct SpaceGalleryAdapter<'a> {
    http_client: HttpClient,
    state_url: &'a str,
}

/// The gallery has no RSS feed, this is what its website loads the uploaded artworks from.
#[derive(Deserialize)]
struct StateResponse {
    uploads: Vec<UploadResponse>,
}

#[derive(Deserialize)]
struct UploadResponse {
    id: String,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    comment: Option<String>,
    #[serde(default)]
    author: Option<String>,
    src: String,
    /// Unix timestamp in milliseconds
    ts: i64,
}

impl<'a> SpaceGalleryAdapter<'a> {
    #[instrument(level = "trace", skip_all)]
    pub fn new(state_url: &'a str) -> Self {
        let http_client = HttpClient::builder()
            .timeout(REQUEST_TIMEOUT)
            .build()
            .expect("HTTP client should be created");

        Self {
            http_client,
            state_url,
        }
    }
}

impl GalleryPort for SpaceGalleryAdapter<'_> {
    #[instrument(level = "debug", err, skip(self))]
    async fn find_artworks(&self) -> Result<Vec<GalleryArtwork>, GalleryError> {
        let body = async {
            self.http_client
                .get(self.state_url)
                .send()
                .await?
                .error_for_status()?
                .text()
                .await
        }
        .await
        .map_err(|err| {
            warn!("Failed to get artworks from the gallery: {:?}", err);
            GalleryError::GalleryUnavailable
        })?;

        parse_artworks(&body).map_err(|err| {
            warn!("Failed to parse artworks from the gallery: {:?}", err);
            GalleryError::GalleryUnavailable
        })
    }
}

#[instrument(level = "trace", skip_all)]
fn parse_artworks(body: &str) -> serde_json::Result<Vec<GalleryArtwork>> {
    let state: StateResponse = serde_json::from_str(body)?;

    Ok(state
        .uploads
        .into_iter()
        .filter_map(|upload| {
            Some(GalleryArtwork {
                id: upload.id,
                title: upload.title.unwrap_or_default(),
                comment: upload.comment.unwrap_or_default(),
                author: upload.author.unwrap_or_default(),
                image_url: upload.src,
                uploaded_at: DateTime::from_timestamp_millis(upload.ts)?,
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_uploaded_artworks() {
        let body = r#"{
            "votes": {"acc-001": 3},
            "uploads": [
                {
                    "id": "usr-1",
                    "title": "Název",
                    "comment": "Popis",
                    "author": "",
                    "ts": 1797506463167,
                    "src": "https://example.com/img/usr-1"
                },
                {"id": "usr-2", "title": null, "ts": 1797506463167, "src": "https://example.com/2"}
            ],
            "tickets": 43
        }"#;

        let artworks = parse_artworks(body).unwrap();

        assert_eq!(artworks.len(), 2);
        assert_eq!(artworks[0].title, "Název");
        assert_eq!(artworks[0].image_url, "https://example.com/img/usr-1");
        assert_eq!(artworks[0].uploaded_at.timestamp(), 1_797_506_463);
        assert_eq!(artworks[1].title, "");
    }
}
