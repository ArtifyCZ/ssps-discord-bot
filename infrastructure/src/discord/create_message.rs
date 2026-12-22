use crate::discord::create_attachment::domain_to_serenity_create_attachment;
use crate::discord::create_button::domain_to_serenity_create_button;
use crate::discord::create_embed::domain_to_serenity_create_embed;
use domain::ports::discord::{CreateActionRow, CreateMessage};
use poise::serenity_prelude as serenity;
use tracing::instrument;

#[instrument(level = "trace", skip(message))]
pub fn domain_to_serenity_create_message(message: CreateMessage) -> serenity::CreateMessage {
    let CreateMessage {
        content,
        embed,
        attachments,
        action_rows,
    } = message;

    let mut message = serenity::CreateMessage::default();

    if let Some(content) = content {
        message = message.content(content);
    }

    if let Some(embed) = embed {
        message = message.embed(domain_to_serenity_create_embed(embed));
    }

    for attachment in attachments {
        let attachment = domain_to_serenity_create_attachment(attachment);
        message = message.add_file(attachment);
    }

    let action_rows = action_rows
        .into_iter()
        .map(|action_row| match action_row {
            CreateActionRow::Buttons { components } => {
                let components = components
                    .into_iter()
                    .map(domain_to_serenity_create_button)
                    .collect::<Vec<_>>();

                serenity::CreateActionRow::Buttons(components)
            }
        })
        .collect();

    message = message.components(action_rows);

    message
}
