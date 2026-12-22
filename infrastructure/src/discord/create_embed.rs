use domain::ports::discord::CreateEmbed;
use poise::serenity_prelude as serenity;
use tracing::instrument;

#[instrument(level = "trace", skip(embed))]
pub fn domain_to_serenity_create_embed(embed: CreateEmbed) -> serenity::CreateEmbed {
    let CreateEmbed {
        title,
        url,
        description,
        image_url,
        footer,
        timestamp,
    } = embed;

    serenity::CreateEmbed::new()
        .title(title)
        .url(url)
        .description(description)
        .image(image_url)
        .footer(serenity::CreateEmbedFooter::new(footer))
        .timestamp(serenity::Timestamp::from(timestamp))
}
