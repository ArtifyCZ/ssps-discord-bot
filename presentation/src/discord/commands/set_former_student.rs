use crate::application_ports::Locator;
use crate::discord::{Context, Error, response};
use application_ports::user::UserError;
use application_ports::user::UserPort;
use domain_shared::discord::UserId;
use poise::CreateReply;
use poise::serenity_prelude as serenity;
use tracing::{info, instrument, warn};

#[poise::command(
    slash_command,
    rename = "set-former-student",
    required_permissions = "ADMINISTRATOR"
)]
#[instrument(level = "info", skip(ctx))]
pub async fn command<D: Sync + Locator>(
    ctx: Context<'_, D>,
    #[description = "Selected target"] target: serenity::User,
    #[description = "True takes the student and class roles away for good, False gives them back"]
    former_student: bool,
) -> Result<(), Error> {
    let mut user_port = ctx.data().create_user_port();

    info!(
        guild_id = ctx.guild_id().map(|id| id.get()),
        user_id = ctx.author().id.get(),
        former_student,
        "Setting former student status for user {}",
        target.id.get(),
    );

    let reply = match user_port
        .set_former_student(UserId(target.id.get()), former_student)
        .await
    {
        Ok(()) => CreateReply::default()
            .reply(true)
            .ephemeral(true)
            .content(if former_student {
                "The user is no longer a student, even if they verify again. In a few minutes, the roles will be updated."
            } else {
                "The user is a student again. In a few minutes, the roles will be updated."
            }),
        Err(UserError::AuthenticatedUserNotFound) => CreateReply::default()
            .reply(true)
            .ephemeral(true)
            .content("Nothing was set, as the user is not verified. The bot gives no student roles to such users."),
        Err(UserError::TemporaryUnavailable) => {
            warn!(
                "Failed to set former student status for user {}: Service is temporarily unavailable",
                target.id.get(),
            );
            response::unavailable::temporary_unavailable()
        }
    };

    ctx.send(reply).await?;

    Ok(())
}
