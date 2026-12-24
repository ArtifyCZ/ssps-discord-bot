use crate::application_ports::Locator;
use crate::discord::Error;
use poise::Command;
use tracing::instrument;

pub mod refresh_user_roles;
pub mod set_former_student;
pub mod set_graduate;
pub mod update_information;
pub mod user_info;
pub mod verify;

#[instrument(level = "trace", skip())]
pub fn enabled_commands<L: Locator + Send + Sync + 'static>() -> Vec<Command<L, Error>> {
    vec![
        refresh_user_roles::command(),
        set_former_student::command(),
        set_graduate::command(),
        update_information::command(),
        user_info::command(),
        verify::command(),
    ]
}
