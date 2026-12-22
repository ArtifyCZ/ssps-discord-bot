use std::future::Future;
use thiserror::Error;

pub trait GalleryRepostHandlerPort {
    /// Reposts new artworks from the gallery to Discord.
    fn tick(&self) -> impl Future<Output = Result<(), GalleryRepostHandlerError>> + Send;
}

#[derive(Debug, Error)]
pub enum GalleryRepostHandlerError {
    #[error("Service is temporarily unavailable")]
    TemporaryUnavailable,
}
