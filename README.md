# SSPŠ Discord bot

A Discord bot implemented in Rust that provides custom features for the
[official Discord server](https://discord.com/invite/ePGN2XrkJU) of
the [Smíchov Secondary Technical School (SSPŠ)](https://ssps.cz).

## Features

- Updating the server's information channel
- Verification of students using the school's Azure Active Directory
- Assigning class roles and the graduate role by the student's school account
- Reposting new artworks from [Space Gallery](https://spacegallery.cz)
- Providing member information for server administrators

### Classes

The class is found by the e-mail address of the student's Microsoft 365 groups, e.g. `C2B@ssps.cz`. If there is no
role of the same name on the server, the bot creates it as soon as a verified student of the class needs it. The bot
needs the Manage Roles permission for that, otherwise the student gets the unknown class role.

When the bot loses access to a school account, the student stays in their class until the end of the school year. To
get a new class after that, they have to verify again. The `/user-info` command shows the state of the school account.
To see why students have no class, run:

```sql
SELECT school_account_status, COUNT(*) FROM authenticated_users WHERE class_id IS NULL GROUP BY 1;
```

### Graduates

If `GRADUATE_ROLE_ID` is set, a verified user without a class gets the graduate role instead of the class roles, if:

- they were last seen in a fourth-year class, and either the school year is over or their school account is deleted,
- or their school account is deleted, and the bot does not know their last class.

An administrator can override this using the `/set-graduate` command. The bot takes the role away only from the users
an administrator marked as non-graduates, so it is safe to assign it by hand to those who are not verified.

### Former students

An administrator can mark a verified user as no longer being a student using the `/set-former-student` command. The bot
takes the student and class roles away from them and does not give them back, even if their school account still works or
they verify again, until an administrator reverts it by the same command. They do not get the graduate role either,
unless an administrator assigns it to them using `/set-graduate`.

### Reposting

If `REPOST_CHANNEL_ID` is set, new artworks from Space Gallery are reposted to the channel. Uploads to the gallery are
not approved by anyone, so they are reposted after an hour to give its moderators time to remove the inappropriate
ones.

Reddit is not supported. It has shut down its RSS feeds and does not give out new API keys. To repost from a
subreddit, its moderator has to install an app that forwards new posts to a Discord webhook.

# Contributing

Contributions are welcome!

Please follow the set architecture and code style. The project uses `rustfmt` for formatting and `clippy` for linting.
All pull requests are required to pass the CI checks.

## Usage locally

To use the bot locally (for development purposes), you need to set up a `.env` file in the root directory of the project.
To find out what variables are required to be set, check the `.env.example` file, or the Ansible configuration.

## Usage remotely

To use the bot on a remote server (for production or testing purposes), you can use the provided
[Ansible playbook](ansible/deploy.yaml). You will need to define your own inventory file and variables.

# License

This project is licensed under the MIT license. For details see [LICENSE-MIT.txt](LICENSE-MIT.txt).
