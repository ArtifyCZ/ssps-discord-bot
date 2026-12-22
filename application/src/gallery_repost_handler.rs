use application_ports::gallery_repost_handler::{
    GalleryRepostHandlerError, GalleryRepostHandlerPort,
};
use chrono::Utc;
use domain::gallery::{
    RepostedArtworkRepository, RepostedArtworkRepositoryError, create_artwork_message,
    select_artworks_to_repost,
};
use domain::ports::discord::DiscordPort;
use domain::ports::gallery::{GalleryError, GalleryPort};
use domain_shared::discord::ChannelId;
use tracing::{error, info, instrument};

pub struct GalleryRepostHandler<TDiscordPort, TGalleryPort, TRepostedArtworkRepository> {
    discord_port: TDiscordPort,
    gallery_port: TGalleryPort,
    reposted_artwork_repository: TRepostedArtworkRepository,
    channel_id: ChannelId,
}

impl<TDiscordPort, TGalleryPort, TRepostedArtworkRepository>
    GalleryRepostHandler<TDiscordPort, TGalleryPort, TRepostedArtworkRepository>
where
    TDiscordPort: DiscordPort + Send + Sync,
    TGalleryPort: GalleryPort + Send + Sync,
    TRepostedArtworkRepository: RepostedArtworkRepository + Send + Sync,
{
    #[instrument(level = "trace", skip_all)]
    pub fn new(
        discord_port: TDiscordPort,
        gallery_port: TGalleryPort,
        reposted_artwork_repository: TRepostedArtworkRepository,
        channel_id: ChannelId,
    ) -> Self {
        Self {
            discord_port,
            gallery_port,
            reposted_artwork_repository,
            channel_id,
        }
    }
}

impl<TDiscordPort, TGalleryPort, TRepostedArtworkRepository> GalleryRepostHandlerPort
    for GalleryRepostHandler<TDiscordPort, TGalleryPort, TRepostedArtworkRepository>
where
    TDiscordPort: DiscordPort + Send + Sync,
    TGalleryPort: GalleryPort + Send + Sync,
    TRepostedArtworkRepository: RepostedArtworkRepository + Send + Sync,
{
    #[instrument(level = "debug", skip_all)]
    async fn tick(&self) -> Result<(), GalleryRepostHandlerError> {
        let artworks = self
            .gallery_port
            .find_artworks()
            .await
            .map_err(map_gallery_err)?;

        for artwork in select_artworks_to_repost(artworks, Utc::now()) {
            let is_reposted = self
                .reposted_artwork_repository
                .is_reposted(&artwork.id)
                .await
                .map_err(map_repo_err)?;
            if is_reposted {
                continue;
            }

            let message = create_artwork_message(&artwork);
            if let Err(err) = self
                .discord_port
                .send_message(self.channel_id, message)
                .await
            {
                // Discord may refuse just this one, so do not let it block the others
                error!(
                    artwork_id = artwork.id,
                    "Failed to repost artwork from the gallery: {:?}", err,
                );
                continue;
            }

            self.reposted_artwork_repository
                .mark_reposted(&artwork.id)
                .await
                .map_err(map_repo_err)?;
            info!(artwork_id = artwork.id, "Reposted artwork from the gallery");
        }

        Ok(())
    }
}

#[instrument(level = "trace", skip_all)]
fn map_gallery_err(err: GalleryError) -> GalleryRepostHandlerError {
    match err {
        GalleryError::GalleryUnavailable => GalleryRepostHandlerError::TemporaryUnavailable,
    }
}

#[instrument(level = "trace", skip_all)]
fn map_repo_err(err: RepostedArtworkRepositoryError) -> GalleryRepostHandlerError {
    match err {
        RepostedArtworkRepositoryError::ServiceUnavailable => {
            GalleryRepostHandlerError::TemporaryUnavailable
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;
    use domain::gallery::{GalleryArtwork, MockRepostedArtworkRepository};
    use domain::ports::discord::MockDiscordPort;
    use domain::ports::gallery::MockGalleryPort;
    use mockall::predicate::eq;

    fn artwork(id: &str, hours_ago: i64) -> GalleryArtwork {
        GalleryArtwork {
            id: id.to_string(),
            title: id.to_string(),
            comment: String::new(),
            author: String::new(),
            image_url: "https://example.com/image".to_string(),
            uploaded_at: Utc::now() - Duration::hours(hours_ago),
        }
    }

    #[tokio::test]
    async fn reposts_each_artwork_once_and_skips_refused_ones() {
        let mut gallery = MockGalleryPort::new();
        gallery.expect_find_artworks().returning(|| {
            let artworks = vec![artwork("new", 2), artwork("refused", 3), artwork("old", 4)];
            Box::pin(async { Ok(artworks) })
        });
        let mut repository = MockRepostedArtworkRepository::new();
        repository
            .expect_is_reposted()
            .returning(|id| Ok(id == "old"));
        repository
            .expect_mark_reposted()
            .with(eq("new"))
            .times(1)
            .returning(|_| Ok(()));
        let mut discord = MockDiscordPort::new();
        discord
            .expect_send_message()
            .times(2)
            .returning(|channel_id, message| {
                assert_eq!(channel_id, ChannelId(1));
                let refused = message.embed.unwrap().title == "refused";
                Box::pin(async move {
                    if refused {
                        Err("Invalid image".into())
                    } else {
                        Ok(())
                    }
                })
            });

        let handler = GalleryRepostHandler::new(discord, gallery, repository, ChannelId(1));

        handler.tick().await.unwrap();
    }
}
