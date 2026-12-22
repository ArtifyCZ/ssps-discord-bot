use async_trait::async_trait;
use domain::gallery::{RepostedArtworkRepository, RepostedArtworkRepositoryError};
use sqlx::{PgPool, query, query_scalar};
use tracing::{instrument, warn};

pub struct PostgresRepostedArtworkRepository<'a> {
    pool: &'a PgPool,
}

impl<'a> PostgresRepostedArtworkRepository<'a> {
    #[instrument(level = "trace", skip_all)]
    pub fn new(pool: &'a PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl RepostedArtworkRepository for PostgresRepostedArtworkRepository<'_> {
    #[instrument(level = "debug", err, skip(self))]
    async fn is_reposted(&self, artwork_id: &str) -> Result<bool, RepostedArtworkRepositoryError> {
        query_scalar!(
            r#"SELECT EXISTS(SELECT 1 FROM reposted_gallery_artworks WHERE artwork_id = $1) AS "exists!""#,
            artwork_id,
        )
        .fetch_one(self.pool)
        .await
        .map_err(map_err)
    }

    #[instrument(level = "debug", err, skip(self))]
    async fn mark_reposted(&self, artwork_id: &str) -> Result<(), RepostedArtworkRepositoryError> {
        query!(
            "INSERT INTO reposted_gallery_artworks (artwork_id) VALUES ($1) ON CONFLICT (artwork_id) DO NOTHING",
            artwork_id,
        )
        .execute(self.pool)
        .await
        .map_err(map_err)?;

        Ok(())
    }
}

#[instrument(level = "trace", skip_all)]
fn map_err(err: sqlx::Error) -> RepostedArtworkRepositoryError {
    warn!(error = ?err, "Failed to access reposted gallery artworks");
    RepostedArtworkRepositoryError::ServiceUnavailable
}

#[cfg(test)]
mod tests {
    use super::*;

    #[sqlx::test]
    async fn remembers_reposted_artworks(pool: PgPool) {
        let repository = PostgresRepostedArtworkRepository::new(&pool);

        assert!(!repository.is_reposted("usr-1").await.unwrap());
        repository.mark_reposted("usr-1").await.unwrap();
        repository.mark_reposted("usr-1").await.unwrap();

        assert!(repository.is_reposted("usr-1").await.unwrap());
        assert!(!repository.is_reposted("usr-2").await.unwrap());
    }
}
