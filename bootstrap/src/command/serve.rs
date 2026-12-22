use crate::locator;
use anyhow::anyhow;
use clap::Args;
use domain_shared::discord::{ChannelId, InviteLink, RoleId};
use infrastructure::oauth::{OAuthAdapterConfig, TenantId};
use oauth2::{ClientId, ClientSecret};
use presentation::api::run_api;
use presentation::discord::run_bot;
use serenity::all::{ClientBuilder, GuildId};
use url::Url;

use crate::args::CommonArgs;
use poise::serenity_prelude as serenity;
use presentation::worker::run_worker;
use tracing::{info, instrument};

#[derive(Args)]
pub struct ServeArgs {
    #[arg(long, env = "AUTHENTICATION_CALLBACK_URL")]
    pub authentication_callback_url: String,
    /// The token for the Discord bot
    #[arg(long, env = "DISCORD_BOT_TOKEN")]
    pub discord_bot_token: String,
    /// The ID of the Discord guild (server) for the bot to serve in
    #[arg(long, env = "DISCORD_GUILD_ID")]
    pub guild: u64,
    /// The client ID for the OAuth2 application
    #[arg(long, env = "OAUTH_CLIENT_ID")]
    pub oauth_client_id: String,
    /// The client secret for the OAuth2 application
    #[arg(long, env = "OAUTH_CLIENT_SECRET")]
    pub oauth_client_secret: String,
    /// The tenant ID for the Azure AD application
    #[arg(long, env = "TENANT_ID")]
    pub tenant_id: String,
    /// The invite link for the Discord server
    #[arg(long, env = "INVITE_LINK")]
    pub invite_link: String,
    #[arg(long, env = "EVERYONE_ROLES")]
    pub everyone_roles: String,
    #[arg(long, env = "ADDITIONAL_STUDENT_ROLES")]
    pub additional_student_roles: String,
    #[arg(long, env = "UNKNOWN_CLASS_ROLE_ID")]
    pub unknown_class_role_id: u64,
    /// The role for graduates, who are handled as students of an unknown class if not set
    #[arg(long, env = "GRADUATE_ROLE_ID")]
    pub graduate_role_id: Option<u64>,
    /// The channel to repost artworks from Space Gallery to, which is turned off if not set
    #[arg(long, env = "REPOST_CHANNEL_ID")]
    pub repost_channel_id: Option<u64>,
    /// The URL Space Gallery serves the list of uploaded artworks at
    #[arg(
        long,
        env = "SPACE_GALLERY_STATE_URL",
        default_value = "https://spacegallery-votes.74zxfk87sg.workers.dev/state"
    )]
    pub space_gallery_state_url: String,
}

#[instrument(level = "trace", skip(common_args, args))]
pub async fn run(common_args: CommonArgs, args: ServeArgs) -> anyhow::Result<()> {
    let CommonArgs {
        database_url,
        sentry_dsn: _,
        sentry_environment: _,
        sentry_sample_rate: _,
        sentry_traces_sample_rate: _,
    } = common_args;
    let ServeArgs {
        authentication_callback_url,
        discord_bot_token,
        guild,
        oauth_client_id,
        oauth_client_secret,
        tenant_id,
        invite_link,
        everyone_roles,
        additional_student_roles,
        unknown_class_role_id,
        graduate_role_id,
        repost_channel_id,
        space_gallery_state_url,
    } = args;
    let guild = GuildId::new(guild);
    let authentication_callback_url = Url::parse(&authentication_callback_url)?;
    let oauth_client_id = ClientId::new(oauth_client_id);
    let oauth_client_secret = ClientSecret::new(oauth_client_secret);
    let tenant_id = TenantId(tenant_id);
    let invite_link = InviteLink(invite_link);
    let everyone_roles: Vec<RoleId> = serde_json::from_str::<Vec<u64>>(&everyone_roles)?
        .into_iter()
        .map(RoleId)
        .collect();
    let additional_student_roles: Vec<RoleId> =
        serde_json::from_str::<Vec<u64>>(&additional_student_roles)?
            .into_iter()
            .map(RoleId)
            .collect();
    let unknown_class_role_id = RoleId(unknown_class_role_id);
    let graduate_role_id = graduate_role_id.map(RoleId);
    let repost_channel_id = repost_channel_id.map(ChannelId);

    let oauth_adapter_config = OAuthAdapterConfig {
        client_id: oauth_client_id,
        client_secret: oauth_client_secret,
        tenant_id,
        authentication_callback_url,
    };

    let intents = serenity::GatewayIntents::non_privileged();

    let database_connection = sqlx::PgPool::connect(&database_url).await?;
    let serenity_client = ClientBuilder::new(&discord_bot_token, intents).await?.http;

    let (role_sync_job_wake_tx, role_sync_job_wake_rx) = tokio::sync::mpsc::channel(24);
    let (user_info_sync_job_wake_tx, user_info_sync_job_wake_rx) = tokio::sync::mpsc::channel(24);

    let locator = locator::ApplicationPortLocator {
        everyone_roles: everyone_roles.clone(),
        additional_student_roles: additional_student_roles.clone(),
        unknown_class_role_id,
        graduate_role_id,
        repost_channel_id,
        space_gallery_state_url,
        invite_link: invite_link.clone(),
        guild_id: guild,
        oauth_adapter_config,

        postgres_pool: database_connection,
        serenity_client: serenity_client.clone(),

        role_sync_job_wake_tx,
        user_info_sync_job_wake_tx,
    };

    let api = tokio::spawn(run_api(locator.clone(), 8080));
    let bot = tokio::spawn(run_bot(locator.clone(), discord_bot_token, intents, guild));
    let worker = tokio::spawn(run_worker(
        locator,
        role_sync_job_wake_rx,
        user_info_sync_job_wake_rx,
    ));

    info!("Starting API and Discord bot...");

    api.await?.map_err(|e| anyhow!(e))?;
    bot.await?.map_err(|e| anyhow!(e))?;
    worker.await?.map_err(|e| anyhow!(e))?;

    Ok(())
}
