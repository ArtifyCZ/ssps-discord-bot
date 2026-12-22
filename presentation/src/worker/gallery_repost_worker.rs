use crate::application_ports::Locator;
use application_ports::gallery_repost_handler::{
    GalleryRepostHandlerError, GalleryRepostHandlerPort,
};
use std::time::Duration;
use tracing::{info, instrument, warn};

const INTERVAL: Duration = Duration::from_secs(5 * 60);

#[instrument(level = "debug", skip(locator))]
pub async fn run_gallery_repost_worker<L: Locator + Send + Sync + 'static>(locator: L) {
    let Some(handler) = locator.create_gallery_repost_handler_port() else {
        info!("Reposting from the gallery is turned off, no channel is configured");
        return;
    };

    loop {
        match handler.tick().await {
            Ok(()) => {}
            Err(GalleryRepostHandlerError::TemporaryUnavailable) => {
                warn!("Reposting from the gallery is temporarily unavailable");
            }
        }

        tokio::time::sleep(INTERVAL).await;
    }
}
