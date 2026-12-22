CREATE TABLE IF NOT EXISTS reposted_gallery_artworks
(
    artwork_id  TEXT                        NOT NULL,
    reposted_at TIMESTAMP WITHOUT TIME ZONE NOT NULL DEFAULT (NOW() AT TIME ZONE 'UTC'),
    PRIMARY KEY (artwork_id)
);
