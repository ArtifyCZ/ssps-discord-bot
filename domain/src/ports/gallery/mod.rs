use crate::gallery::GalleryArtwork;
use std::future::Future;
use thiserror::Error;

#[cfg_attr(feature = "mock", mockall::automock)]
pub trait GalleryPort {
    fn find_artworks(
        &self,
    ) -> impl Future<Output = Result<Vec<GalleryArtwork>, GalleryError>> + Send;
}

#[derive(Debug, Error)]
pub enum GalleryError {
    #[error("Gallery is unavailable")]
    GalleryUnavailable,
}
