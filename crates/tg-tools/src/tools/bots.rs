//! Tools for the bots an account owns: check a username for a bot and change a bot's settings
//! (what `@BotFather` offers under "Bot Settings").

use tg_client::Entity;
use tg_client::entity::input_user_of;
use tg_core::sanitize::sanitize_name;
use tg_mcp::{Args, RegistryError, ToolContext, ToolError, ToolRegistry};
use tl_api::{enums, functions};

use super::groups::{Fail, check_arg, raw, reply, resolve};
use super::sessions::{refusal, username_arg, username_refusal};
use crate::app::{App, account_arg, with_account};
use crate::runtime::Account;

/// Registers the tools of this module.
///
/// # Errors
/// A duplicate registration.
pub fn register(reg: &mut ToolRegistry<App>) -> Result<(), RegistryError> {
    reg.register("check_bot_username", check_bot_username)?;
    reg.register("set_bot_settings", set_bot_settings)?;
    Ok(())
}

macro_rules! tool {
    ($name:ident, $body:ident, $readonly:expr) => {
        async fn $name(ctx: ToolContext<App>, args: Args) -> Result<String, ToolError> {
            let app = ctx.state();
            let args = &args;
            with_account(app, account_arg(args), $readonly, |acc| async move {
                $body(app, &acc, args).await
            })
            .await
        }
    };
}

tool!(check_bot_username, check_bot_username_on, true);

async fn check_bot_username_on(
    _app: &App,
    acc: &Account,
    args: &Args,
) -> Result<String, ToolError> {
    const T: &str = "check_bot_username";
    let raw_name: String = args.get("username")?;
    let additional: bool = args.get("additional")?;
    let username = match username_arg(&raw_name) {
        Ok(u) if u.is_empty() => {
            return Ok(refusal(T, "Error: pass the username to check."));
        }
        Ok(u) => u,
        Err(m) => return Ok(refusal(T, &m)),
    };
    let res = acc
        .client
        .invoke(&functions::bots::CheckUsername {
            additional,
            username: username.clone(),
        })
        .await;
    Ok(match res.map_err(Fail::from) {
        Ok(true) => format!("@{username} is available."),
        Ok(false) => format!("@{username} is taken."),
        Err(f) => username_refusal(&f, &username).unwrap_or_else(|| reply(T, &f)),
    })
}

/// The settings `set_bot_settings` takes, each with what it is called in the request.
const SETTINGS: [&str; 15] = [
    "inline_mode",
    "inline_placeholder",
    "inline_location",
    "inline_feedback",
    "join_groups",
    "read_group_messages",
    "connect_to_accounts",
    "manage_bots",
    "guest_queries",
    "guard",
    "topics",
    "users_create_topics",
    "topic_sidebar",
    "talk_to_bots",
    "callback_mode",
];

/// The request for the settings that were given; `None` when there are none.
fn settings_request(args: &Args) -> Result<Option<functions::bots::SetBotSettings>, ToolError> {
    if SETTINGS.iter().all(|name| args.is_null(name)) {
        return Ok(None);
    }
    let join_groups: Option<bool> = args.get("join_groups")?;
    let callback_mode: Option<String> = args.get("callback_mode")?;
    Ok(Some(functions::bots::SetBotSettings {
        bot: None,
        inline_mode: args.get("inline_mode")?,
        inline_placeholder: args.get("inline_placeholder")?,
        inline_geo: args.get("inline_location")?,
        inline_feedback: args.get("inline_feedback")?,
        // Telegram asks the opposite: whether the bot stays out of groups.
        nochats: join_groups.map(|on| !on),
        chat_history: args.get("read_group_messages")?,
        business: args.get("connect_to_accounts")?,
        can_manage_bots: args.get("manage_bots")?,
        guestchat: args.get("guest_queries")?,
        guard: args.get("guard")?,
        forum_view: args.get("topics")?,
        forum_can_manage_topics: args.get("users_create_topics")?,
        forum_sidebar: args.get("topic_sidebar")?,
        bot_to_bot_communication_mode: args.get("talk_to_bots")?,
        // The default has no name in the request.
        callback_mode: callback_mode.map(|m| if m == "default" { String::new() } else { m }),
    }))
}

tool!(set_bot_settings, set_bot_settings_on, false);

async fn set_bot_settings_on(app: &App, acc: &Account, args: &Args) -> Result<String, ToolError> {
    const T: &str = "set_bot_settings";
    let Some(mut req) = settings_request(args)? else {
        return Ok(refusal(
            T,
            &format!(
                "Error: pass at least one setting to change: {}.",
                SETTINGS.join(", ")
            ),
        ));
    };
    if req
        .inline_feedback
        .is_some_and(|n| ![0, 1, 10, 100, 1000].contains(&n))
    {
        return Ok(refusal(
            T,
            "Error: inline_feedback is one of 0, 1, 10, 100 and 1000.",
        ));
    }
    let raw_bot = raw(args, "bot_username");
    let target = match check_arg(app, acc, T, "bot_username", &raw_bot, false).await {
        Ok(t) => t,
        Err(text) => return Ok(text),
    };
    let entity = match resolve(app, acc, &target).await {
        Ok(e) => e,
        Err(f) => return Ok(reply(T, &f)),
    };
    let bot = match &entity {
        Entity::User(u) if u.bot => u,
        _ => return Ok(refusal(T, "Error: this is not a bot.")),
    };
    // A bot that changes its own settings does not name itself.
    if !bot.is_self {
        if !bot.bot_can_edit {
            return Ok(refusal(
                T,
                "Error: only the owner of a bot can change its settings, and this account does \
                 not own this bot.",
            ));
        }
        req.bot = entity.input_peer().as_ref().and_then(input_user_of);
        if req.bot.is_none() {
            return Ok(reply(T, &Fail::Other));
        }
    }
    let changed: Vec<&str> = SETTINGS
        .into_iter()
        .filter(|name| !args.is_null(name))
        .collect();
    let name = sanitize_name(bot.username.as_deref().unwrap_or("the bot"));
    Ok(match acc.client.invoke(&req).await {
        Ok(enums::User::User(_)) => {
            format!("Changed the settings of {name}: {}.", changed.join(", "))
        }
        Ok(_) => reply(T, &Fail::Other),
        Err(e) => reply(T, &Fail::from(e)),
    })
}
