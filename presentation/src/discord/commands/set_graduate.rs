use crate::application_ports::Locator;
use crate::discord::{Context, Error, response};
use application_ports::user::UserError;
use application_ports::user::UserPort;
use domain_shared::discord::UserId;
use poise::CreateReply;
use poise::serenity_prelude as serenity;
use tracing::{info, instrument, warn};

#[derive(Debug, Clone, Copy, poise::ChoiceParameter)]
pub enum Graduate {
    #[name = "yes"]
    Yes,
    #[name = "no"]
    No,
    #[name = "detect automatically"]
    Auto,
}

#[poise::command(
    slash_command,
    rename = "set-graduate",
    required_permissions = "ADMINISTRATOR"
)]
#[instrument(level = "info", skip(ctx))]
pub async fn command<D: Sync + Locator>(
    ctx: Context<'_, D>,
    #[description = "Selected target"] target: serenity::User,
    #[description = "Whether the target is a graduate"] graduate: Graduate,
) -> Result<(), Error> {
    let mut user_port = ctx.data().create_user_port();

    info!(
        guild_id = ctx.guild_id().map(|id| id.get()),
        user_id = ctx.author().id.get(),
        "Setting graduate status for user {}",
        target.id.get(),
    );

    let graduate = match graduate {
        Graduate::Yes => Some(true),
        Graduate::No => Some(false),
        Graduate::Auto => None,
    };

    let reply = match user_port
        .set_graduate(UserId(target.id.get()), graduate)
        .await
    {
        Ok(()) => CreateReply::default()
            .reply(true)
            .ephemeral(true)
            .content("Graduate status set. In a few minutes, the roles will be updated."),
        Err(UserError::AuthenticatedUserNotFound) => CreateReply::default()
            .reply(true)
            .ephemeral(true)
            .content("The user is not verified, so the bot does not manage their graduate role. Assign it by hand."),
        Err(UserError::TemporaryUnavailable) => {
            warn!(
                "Failed to set graduate status for user {}: Service is temporarily unavailable",
                target.id.get(),
            );
            response::unavailable::temporary_unavailable()
        }
    };

    ctx.send(reply).await?;

    Ok(())
}
