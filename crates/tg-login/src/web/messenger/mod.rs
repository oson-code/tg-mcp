//! The Messages tab: Telegram used from the page by the person who opened it, with the account
//! the server is logged in with. It has nothing to do with the chats AI apps may use.
//!
//! The page asks again every few seconds instead of listening for updates: Telegram sends those
//! to one connection of a session, and the server needs them.

mod files;
mod view;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tg_client::entity::{input_channel_of, input_peer_of, input_user_of};
use tg_client::messages::marked_peer_id;
use tg_client::text::markdown;
use tg_client::{Entity, Error, Message, PeerRef, ResolveError, SendOptions, random_id};
use tg_session::PeerKey;
use tg_session::peer::{InputPeerRef, PeerKind, resolve_id};
use tl_api::{enums, functions, types};

use super::{App, Failure, Reply, chat_client, now_secs};
use crate::{TgClient, text};
use files::Files;
use view::{LOGIN_CODES, Views};

/// Chats of one page of the list.
const CHATS: i32 = 50;
/// Messages loaded at once.
const MESSAGES: i32 = 40;
/// Most messages a request may name.
const MOST_IDS: usize = 100;
/// Files of one album.
const ALBUM: usize = 10;
/// Files of one send.
const MOST_FILES: usize = 50;

/// State of the Messages tab.
pub(super) struct Messenger {
    files: Files,
}

impl Messenger {
    pub(super) fn new() -> Result<Self, getrandom::Error> {
        Ok(Self {
            files: Files::new()?,
        })
    }
}

/// Requests of the page, which carry its token.
pub(super) fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/dialogs", post(dialogs))
        .route("/dialog", post(dialog))
        .route("/history", post(history))
        .route("/search", post(search))
        .route("/find", post(find))
        .route("/resolve", post(resolve))
        .route("/info", post(info))
        .route("/send", post(send))
        .route("/send_media", post(send_media))
        .route("/upload", post(files::upload))
        .route("/edit", post(edit))
        .route("/delete", post(delete))
        .route("/forward", post(forward))
        .route("/read", post(read))
        .route("/pin", post(pin))
        .route("/react", post(react))
        .route("/press", post(press))
        .route("/vote", post(vote))
        .route("/change", post(change))
}

/// Files, whose links carry their own signature.
pub(super) fn file_routes() -> Router<Arc<App>> {
    Router::new().route("/tg/file/{token}/{name}", get(files::file))
}

// ---------------------------------------------------------------------------------------------
// Errors

/// A failure in words for the person at the page.
fn refused(e: ResolveError) -> Failure {
    let rpc = match e {
        ResolveError::Rpc(Error::Rpc(rpc)) => rpc,
        ResolveError::Rpc(other) => {
            return Failure::unavailable(format!("Telegram could not be reached: {other}"));
        }
        other => return Failure::bad(other.to_string()),
    };
    if let Some(wait) = rpc.flood_wait_secs() {
        return Failure {
            status: StatusCode::TOO_MANY_REQUESTS,
            message: format!("Telegram asks to wait {wait} seconds."),
        };
    }
    let message = match rpc.message.as_str() {
        "AUTH_KEY_UNREGISTERED" | "SESSION_REVOKED" | "SESSION_EXPIRED" | "USER_DEACTIVATED" => {
            return Failure::conflict("The saved session is no longer valid. Log in again.");
        }
        "CHAT_WRITE_FORBIDDEN"
        | "CHAT_SEND_PLAIN_FORBIDDEN"
        | "CHAT_GUEST_SEND_FORBIDDEN"
        | "USER_BANNED_IN_CHANNEL" => "You cannot write in this chat.",
        "CHAT_SEND_MEDIA_FORBIDDEN"
        | "CHAT_SEND_PHOTOS_FORBIDDEN"
        | "CHAT_SEND_VIDEOS_FORBIDDEN"
        | "CHAT_SEND_DOCS_FORBIDDEN"
        | "CHAT_SEND_AUDIOS_FORBIDDEN" => "This chat does not allow such files.",
        "CHAT_ADMIN_REQUIRED" => "Only admins of the chat can do this.",
        "CHAT_FORWARDS_RESTRICTED" => "This chat does not allow forwarding.",
        "CHANNEL_PRIVATE" => "You are no longer in this chat.",
        "MESSAGE_TOO_LONG" | "MEDIA_CAPTION_TOO_LONG" => "This text is too long for one message.",
        "MESSAGE_EDIT_TIME_EXPIRED" => "This message is too old to edit.",
        "MESSAGE_AUTHOR_REQUIRED" => "Only your own messages can be edited.",
        "MESSAGE_DELETE_FORBIDDEN" => "You cannot delete this message.",
        "MESSAGE_ID_INVALID" => "This message is no longer there.",
        "REACTION_INVALID" | "REACTIONS_TOO_MANY" => "This chat does not allow that reaction.",
        "BOT_RESPONSE_TIMEOUT" => "The bot did not answer.",
        "PINNED_DIALOGS_TOO_MUCH" => "No more chats can be pinned. Unpin one first.",
        "USER_IS_BLOCKED" => "This person has blocked you.",
        "PEER_FLOOD" => "Telegram limits messages to people you do not know. Try again later.",
        "FILE_PARTS_INVALID" => "The file is too large for this account.",
        "PHOTO_INVALID_DIMENSIONS" | "PHOTO_EXT_INVALID" | "IMAGE_PROCESS_FAILED" => {
            "Telegram cannot send this picture as a photo. Send it as a file."
        }
        "INVITE_REQUEST_SENT" => "Your request to join was sent to the admins.",
        "INVITE_HASH_EXPIRED" | "INVITE_HASH_INVALID" => "This invite link no longer works.",
        _ => return Failure::bad(format!("Telegram refused: {}", rpc.message)),
    };
    Failure::bad(message)
}

fn rpc(e: Error) -> Failure {
    refused(ResolveError::Rpc(e))
}

fn strange() -> Failure {
    Failure::unavailable("Telegram sent an answer this page does not understand.")
}

fn no_codes() -> Failure {
    Failure::bad(
        "Login codes are not shown on a server. Open this chat in the Telegram app on your phone.",
    )
}

/// `true` when Telegram had nothing to change, which is what was asked for.
fn unchanged(e: &ResolveError) -> bool {
    matches!(e, ResolveError::Rpc(Error::Rpc(r))
        if matches!(r.message.as_str(), "MESSAGE_NOT_MODIFIED" | "CHAT_NOT_MODIFIED"))
}

// ---------------------------------------------------------------------------------------------
// Accounts and chats

/// The account and chat a request is about.
#[derive(Deserialize)]
struct In {
    #[serde(default)]
    label: String,
    chat: i64,
    /// The access hash the page was given with the chat, as text: too large for a JavaScript
    /// number.
    #[serde(default)]
    hash: Option<String>,
}

struct Chat {
    label: String,
    client: Arc<TgClient>,
    id: i64,
    hash: Option<i64>,
    peer: enums::InputPeer,
}

impl Chat {
    fn as_ref(&self) -> PeerRef<'static> {
        exact(self.id)
    }
}

/// The chat with this marked id. A bare positive id could also name a channel or a group whose
/// own number is the same.
fn exact(id: i64) -> PeerRef<'static> {
    let (bare, kind) = resolve_id(id);
    PeerRef::Peer(kind, bare)
}

/// The input peer of a chat. A connection that was opened again does not know the chats it
/// showed before; it learns the chat from the access hash.
async fn peer_of(
    client: &TgClient,
    id: i64,
    hash: Option<i64>,
) -> Result<enums::InputPeer, Failure> {
    let (bare, kind) = resolve_id(id);
    let key = PeerKey::Peer(kind, bare);
    let known = client.store().session().resolve(key).is_some();
    if !known && let Some(access_hash) = hash {
        let input = match (bare, kind) {
            (user_id, PeerKind::User) => InputPeerRef::User {
                user_id,
                access_hash,
            },
            (channel_id, PeerKind::Channel) => InputPeerRef::Channel {
                channel_id,
                access_hash,
            },
            (chat_id, PeerKind::Chat) => InputPeerRef::Chat { chat_id },
        };
        Box::pin(client.entity_of_input(&input_peer_of(input)))
            .await
            .map_err(refused)?;
    }
    Box::pin(client.get_input_entity(exact(id)))
        .await
        .map_err(refused)
}

fn hides(app: &App, chat: i64) -> bool {
    app.hosted.is_some() && chat == LOGIN_CODES
}

async fn account(app: &Arc<App>, label: &str) -> Result<(String, Arc<TgClient>), Failure> {
    let label = text::canonical_label(label);
    let client = chat_client(app, &label).await?;
    Ok((label, client))
}

/// The chat of a request.
// TODO(assumption A-005): see ASSUMPTIONS.md
async fn open(app: &Arc<App>, input: &In) -> Result<Chat, Failure> {
    if hides(app, input.chat) {
        return Err(no_codes());
    }
    let (label, client) = account(app, &input.label).await?;
    let hash = input.hash.as_deref().and_then(|h| h.parse().ok());
    let peer = peer_of(&client, input.chat, hash).await?;
    Ok(Chat {
        label,
        client,
        id: input.chat,
        hash,
        peer,
    })
}

/// Messages with the people and chats they mention.
struct Found {
    messages: Vec<enums::Message>,
    users: Vec<enums::User>,
    chats: Vec<enums::Chat>,
    next_rate: Option<i32>,
}

fn unpack(answer: enums::messages::Messages) -> Found {
    use enums::messages::Messages as M;
    match answer {
        M::Messages(m) => Found {
            messages: m.messages,
            users: m.users,
            chats: m.chats,
            next_rate: None,
        },
        M::Slice(m) => Found {
            messages: m.messages,
            users: m.users,
            chats: m.chats,
            next_rate: m.next_rate,
        },
        M::ChannelMessages(m) => Found {
            messages: m.messages,
            users: m.users,
            chats: m.chats,
            next_rate: None,
        },
        _ => Found {
            messages: Vec::new(),
            users: Vec::new(),
            chats: Vec::new(),
            next_rate: None,
        },
    }
}

fn message_id(raw: &enums::Message) -> i32 {
    match raw {
        enums::Message::Message(m) => m.id,
        enums::Message::Service(m) => m.id,
        enums::Message::Empty(m) => m.id,
        _ => 0,
    }
}

fn message_chat(raw: &enums::Message) -> Option<i64> {
    match raw {
        enums::Message::Message(m) => marked_peer_id(&m.peer_id),
        enums::Message::Service(m) => marked_peer_id(&m.peer_id),
        _ => None,
    }
}

fn date_of(raw: &enums::Message) -> i32 {
    match raw {
        enums::Message::Message(m) => m.date,
        enums::Message::Service(m) => m.date,
        _ => 0,
    }
}

// ---------------------------------------------------------------------------------------------
// The chat list

#[derive(Deserialize)]
struct DialogsIn {
    #[serde(default)]
    label: String,
    #[serde(default)]
    archived: bool,
    /// Where the last page ended.
    #[serde(default)]
    after: Option<Cursor>,
}

#[derive(Deserialize)]
struct Cursor {
    date: i32,
    id: i32,
    chat: i64,
    #[serde(default)]
    hash: Option<String>,
}

/// The lines of the chat list for dialogs and their newest messages.
fn lines(views: &Views<'_>, dialogs: &[enums::Dialog], messages: &[enums::Message]) -> Vec<Value> {
    let tops: HashMap<(i64, i32), &enums::Message> = messages
        .iter()
        .filter_map(|m| Some(((message_chat(m)?, message_id(m)), m)))
        .collect();
    let now = now_secs();
    dialogs
        .iter()
        .filter_map(|d| {
            let enums::Dialog::Dialog(d) = d else {
                return None;
            };
            let id = marked_peer_id(&d.peer)?;
            views.dialog(d, tops.get(&(id, d.top_message)).copied(), now)
        })
        .collect()
}

async fn dialogs(State(app): State<Arc<App>>, Json(input): Json<DialogsIn>) -> Reply {
    use enums::messages::Dialogs as D;
    let (label, client) = account(&app, &input.label).await?;
    let (offset_date, offset_id, offset_peer) = match &input.after {
        Some(at) => {
            let hash = at.hash.as_deref().and_then(|h| h.parse().ok());
            (at.date, at.id, peer_of(&client, at.chat, hash).await?)
        }
        None => (0, 0, enums::InputPeer::Empty),
    };
    let answer = client
        .invoke(&functions::messages::GetDialogs {
            exclude_pinned: input.after.is_some(),
            folder_id: Some(i32::from(input.archived)),
            offset_date,
            offset_id,
            offset_peer,
            limit: CHATS,
            hash: 0,
        })
        .await
        .map_err(rpc)?;
    let (list, messages, users, chats, more) = match answer {
        D::Dialogs(d) => (d.dialogs, d.messages, d.users, d.chats, false),
        D::Slice(d) => {
            let more = !d.dialogs.is_empty();
            (d.dialogs, d.messages, d.users, d.chats, more)
        }
        _ => (Vec::new(), Vec::new(), Vec::new(), Vec::new(), false),
    };
    let views = Views::new(
        &app.messenger.files,
        &label,
        app.hosted.is_some(),
        &users,
        &chats,
    );
    // The next page starts after the last chat that has a message.
    let next = more
        .then(|| {
            list.iter().rev().find_map(|d| {
                let enums::Dialog::Dialog(d) = d else {
                    return None;
                };
                let chat = marked_peer_id(&d.peer)?;
                let top = messages
                    .iter()
                    .find(|m| message_id(m) == d.top_message && message_chat(m) == Some(chat))?;
                let hash = views.chat(chat)?.get("hash").cloned();
                Some(json!({ "date": date_of(top), "id": d.top_message, "chat": chat, "hash": hash }))
            })
        })
        .flatten();
    Ok(Json(
        json!({ "chats": lines(&views, &list, &messages), "next": next }),
    ))
}

/// The current line of one chat: what is read, how many messages wait, the newest one.
async fn line_of(app: &App, chat: &Chat) -> Result<Value, Failure> {
    let enums::messages::PeerDialogs::PeerDialogs(found) = chat
        .client
        .invoke(&functions::messages::GetPeerDialogs {
            peers: vec![dialog_peer(chat)],
        })
        .await
        .map_err(rpc)?
    else {
        return Err(strange());
    };
    let views = Views::new(
        &app.messenger.files,
        &chat.label,
        app.hosted.is_some(),
        &found.users,
        &found.chats,
    );
    Ok(lines(&views, &found.dialogs, &found.messages)
        .into_iter()
        .next()
        .unwrap_or(Value::Null))
}

fn dialog_peer(chat: &Chat) -> enums::InputDialogPeer {
    enums::InputDialogPeer::InputDialogPeer(Box::new(types::InputDialogPeer {
        peer: chat.peer.clone(),
    }))
}

async fn dialog(State(app): State<Arc<App>>, Json(input): Json<In>) -> Reply {
    let chat = open(&app, &input).await?;
    Ok(Json(json!({ "chat": line_of(&app, &chat).await? })))
}

// ---------------------------------------------------------------------------------------------
// Messages

#[derive(Deserialize)]
struct HistoryIn {
    #[serde(flatten)]
    chat: In,
    /// `older` than `id`, `newer`, or `around` it; without an id the newest messages.
    #[serde(default)]
    way: String,
    #[serde(default)]
    id: i32,
}

/// The views of messages of one chat, with the text of the messages they answer.
async fn views_of(app: &App, chat: &Chat, found: &Found) -> Vec<Value> {
    let hosted = app.hosted.is_some();
    let views = Views::new(
        &app.messenger.files,
        &chat.label,
        hosted,
        &found.users,
        &found.chats,
    );
    let mut list: Vec<Value> = found
        .messages
        .iter()
        .filter_map(|m| views.message(m, chat.id, chat.hash))
        .collect();
    let answered = |m: &Value| m.pointer("/reply/id").and_then(Value::as_i64);
    let mut quotes: HashMap<i64, Value> = found
        .messages
        .iter()
        .map(|m| (i64::from(message_id(m)), quote(&views, m)))
        .collect();
    let missing: Vec<i32> = list
        .iter()
        .filter_map(answered)
        .filter(|id| !quotes.contains_key(id))
        .collect::<HashSet<i64>>()
        .into_iter()
        .filter_map(|id| i32::try_from(id).ok())
        .collect();
    if !missing.is_empty()
        && let Ok(older) = by_id(chat, &missing).await
    {
        let views = Views::new(
            &app.messenger.files,
            &chat.label,
            hosted,
            &older.users,
            &older.chats,
        );
        for m in &older.messages {
            quotes.insert(i64::from(message_id(m)), quote(&views, m));
        }
    }
    for m in &mut list {
        let Some(original) = answered(m).and_then(|id| quotes.get(&id)) else {
            continue;
        };
        if let Some(reply) = m.get_mut("reply").and_then(Value::as_object_mut) {
            reply.insert("name".to_owned(), original["name"].clone());
            // A part of the message that was picked for the answer stays.
            if reply.get("text").is_none_or(Value::is_null) {
                reply.insert("text".to_owned(), original["text"].clone());
            }
        }
    }
    list
}

/// Name and first line of a message, for the answers to it.
fn quote(views: &Views<'_>, raw: &enums::Message) -> Value {
    let message = Message::new(raw.clone(), &views.entities, None);
    let name = message.sender_id().map(|id| views.name(id));
    json!({ "name": name, "text": views.summary(&message) })
}

/// Messages of a chat by id, as Telegram sends them.
async fn by_id(chat: &Chat, ids: &[i32]) -> Result<Found, Failure> {
    let id = ids
        .iter()
        .take(MOST_IDS)
        .map(|&id| enums::InputMessage::ID(Box::new(types::InputMessageID { id })))
        .collect();
    let answer = match input_channel_of(&chat.peer) {
        Some(channel) => {
            chat.client
                .invoke(&functions::channels::GetMessages { channel, id })
                .await
        }
        None => {
            chat.client
                .invoke(&functions::messages::GetMessages { id })
                .await
        }
    };
    let mut found = unpack(answer.map_err(rpc)?);
    found.messages.retain(|m| message_chat(m) == Some(chat.id));
    Ok(found)
}

/// Those of `ids` that are messages of this chat, in order. Outside channels a message id is
/// unique in the whole account and Telegram is not always told the chat, so an id of another
/// chat, the one with the login codes for example, must not get through.
async fn of_this_chat(chat: &Chat, ids: &[i32]) -> Result<Vec<i32>, Failure> {
    let mut here: Vec<i32> = by_id(chat, ids)
        .await?
        .messages
        .iter()
        .map(message_id)
        .collect();
    here.sort_unstable();
    if here.is_empty() {
        return Err(Failure::conflict("This message is no longer in the chat."));
    }
    Ok(here)
}

async fn history(State(app): State<Arc<App>>, Json(input): Json<HistoryIn>) -> Reply {
    let chat = open(&app, &input.chat).await?;
    let (offset_id, add_offset) = match (input.way.as_str(), input.id) {
        (_, id) if id <= 0 => (0, 0),
        ("newer", id) => (id, -MESSAGES),
        ("around", id) => (id, -MESSAGES / 2),
        (_, id) => (id, 0),
    };
    let answer = chat
        .client
        .invoke(&functions::messages::GetHistory {
            peer: chat.peer.clone(),
            offset_id,
            offset_date: 0,
            add_offset,
            limit: MESSAGES,
            max_id: 0,
            min_id: 0,
            hash: 0,
        })
        .await
        .map_err(rpc)?;
    let found = unpack(answer);
    let full = found.messages.len() >= usize::try_from(MESSAGES).unwrap_or(0);
    let messages = Box::pin(views_of(&app, &chat, &found)).await;
    Ok(Json(json!({ "messages": messages, "more": full })))
}

#[derive(Deserialize)]
struct SearchIn {
    #[serde(default)]
    label: String,
    /// Without a chat, every chat is searched.
    #[serde(default)]
    chat: Option<i64>,
    #[serde(default)]
    hash: Option<String>,
    #[serde(default)]
    query: String,
    /// Only messages with `photos`, `files`, `links`, `audio`, `voice` or that are `pinned`.
    #[serde(default)]
    only: String,
    /// Messages before this one, for the next page.
    #[serde(default)]
    before: i32,
    #[serde(default)]
    rate: i32,
    /// The chat of `before`, when every chat is searched.
    #[serde(default)]
    before_chat: Option<Cursor>,
}

fn filter(name: &str) -> enums::MessagesFilter {
    use enums::MessagesFilter as F;
    match name {
        "photos" => F::InputMessagesFilterPhotoVideo,
        "files" => F::InputMessagesFilterDocument,
        "links" => F::InputMessagesFilterUrl,
        "audio" => F::InputMessagesFilterMusic,
        "voice" => F::InputMessagesFilterVoice,
        "pinned" => F::InputMessagesFilterPinned,
        _ => F::InputMessagesFilterEmpty,
    }
}

async fn search(State(app): State<Arc<App>>, Json(input): Json<SearchIn>) -> Reply {
    let Some(id) = input.chat else {
        return Box::pin(search_everywhere(&app, &input)).await;
    };
    let chat = In {
        label: input.label,
        chat: id,
        hash: input.hash,
    };
    let chat = open(&app, &chat).await?;
    let answer = chat
        .client
        .invoke(&functions::messages::Search {
            peer: chat.peer.clone(),
            q: input.query.trim().to_owned(),
            from_id: None,
            saved_peer_id: None,
            saved_reaction: None,
            top_msg_id: None,
            filter: filter(&input.only),
            min_date: 0,
            max_date: 0,
            offset_id: input.before,
            add_offset: 0,
            limit: MESSAGES,
            max_id: 0,
            min_id: 0,
            hash: 0,
        })
        .await
        .map_err(rpc)?;
    let found = unpack(answer);
    let full = found.messages.len() >= usize::try_from(MESSAGES).unwrap_or(0);
    let messages = Box::pin(views_of(&app, &chat, &found)).await;
    Ok(Json(json!({ "messages": messages, "more": full })))
}

/// Messages of every chat, each with the chat it is in.
async fn search_everywhere(app: &Arc<App>, input: &SearchIn) -> Reply {
    let (label, client) = account(app, &input.label).await?;
    let q = input.query.trim();
    if q.is_empty() {
        return Ok(Json(json!({ "results": [], "next": null })));
    }
    let (offset_id, offset_peer) = match &input.before_chat {
        Some(at) => {
            let hash = at.hash.as_deref().and_then(|h| h.parse().ok());
            (at.id, peer_of(&client, at.chat, hash).await?)
        }
        None => (0, enums::InputPeer::Empty),
    };
    let answer = client
        .invoke(&functions::messages::SearchGlobal {
            broadcasts_only: false,
            groups_only: false,
            users_only: false,
            folder_id: None,
            community: None,
            q: q.to_owned(),
            filter: enums::MessagesFilter::InputMessagesFilterEmpty,
            min_date: 0,
            max_date: 0,
            offset_rate: input.rate,
            offset_peer,
            offset_id,
            limit: MESSAGES,
        })
        .await
        .map_err(rpc)?;
    let found = unpack(answer);
    let views = Views::new(
        &app.messenger.files,
        &label,
        app.hosted.is_some(),
        &found.users,
        &found.chats,
    );
    let line = |raw: &enums::Message| {
        let id = message_chat(raw).filter(|id| !hides(app, *id))?;
        let message = Message::new(raw.clone(), &views.entities, None);
        let from = message.sender_id().filter(|s| *s != id);
        Some(json!({
            "chat": views.chat(id)?,
            "id": message.id(),
            "date": message.date(),
            "from": from.map(|s| if message.out() { "You".to_owned() } else { views.name(s) }),
            "text": views.summary(&message),
        }))
    };
    let results: Vec<Value> = found.messages.iter().filter_map(line).collect();
    let next = found
        .next_rate
        .zip(found.messages.last())
        .and_then(|(rate, last)| {
            let chat = message_chat(last)?;
            let hash = views.chat(chat)?.get("hash").cloned();
            Some(json!({
                "rate": rate,
                "before_chat": { "date": 0, "id": message_id(last), "chat": chat, "hash": hash },
            }))
        });
    Ok(Json(json!({ "results": results, "next": next })))
}

#[derive(Deserialize)]
struct FindIn {
    #[serde(default)]
    label: String,
    query: String,
}

/// People and chats with a matching name: the ones of the account first.
async fn find(State(app): State<Arc<App>>, Json(input): Json<FindIn>) -> Reply {
    let (label, client) = account(&app, &input.label).await?;
    let q = input.query.trim().trim_start_matches('@');
    if q.chars().count() < 2 {
        return Ok(Json(json!({ "mine": [], "public": [] })));
    }
    let enums::contacts::Found::Found(found) = client
        .invoke(&functions::contacts::Search {
            broadcasts: false,
            bots: false,
            q: q.to_owned(),
            limit: 30,
        })
        .await
        .map_err(rpc)?
    else {
        return Err(strange());
    };
    let views = Views::new(
        &app.messenger.files,
        &label,
        app.hosted.is_some(),
        &found.users,
        &found.chats,
    );
    let list = |peers: &[enums::Peer]| -> Vec<Map<String, Value>> {
        peers
            .iter()
            .filter_map(marked_peer_id)
            .filter_map(|id| views.chat(id))
            .collect()
    };
    Ok(Json(
        json!({ "mine": list(&found.my_results), "public": list(&found.results) }),
    ))
}

fn entity_views<'a>(app: &'a App, label: &'a str, entity: Entity) -> (Option<i64>, Views<'a>) {
    let id = entity.marked_id();
    let mut views = Views::new(&app.messenger.files, label, app.hosted.is_some(), &[], &[]);
    if let Some(id) = id {
        views.entities.insert(id, entity);
    }
    (id, views)
}

/// The chat behind a username or a `t.me` link.
async fn resolve(State(app): State<Arc<App>>, Json(input): Json<FindIn>) -> Reply {
    let (label, client) = account(&app, &input.label).await?;
    let entity = Box::pin(client.get_entity(PeerRef::Text(input.query.trim())))
        .await
        .map_err(refused)?;
    let (id, views) = entity_views(&app, &label, entity);
    let chat = id.and_then(|id| views.chat(id));
    let chat = chat.ok_or_else(|| Failure::bad("There is no such chat."))?;
    Ok(Json(json!({ "chat": chat })))
}

/// The description, members and links of a chat.
async fn info(State(app): State<Arc<App>>, Json(input): Json<In>) -> Reply {
    let chat = open(&app, &input).await?;
    let hosted = app.hosted.is_some();
    let files = &app.messenger.files;
    if let Some(id) = input_user_of(&chat.peer) {
        let enums::users::UserFull::UserFull(found) = chat
            .client
            .invoke(&functions::users::GetFullUser { id })
            .await
            .map_err(rpc)?
        else {
            return Err(strange());
        };
        let enums::UserFull::UserFull(full) = &found.full_user else {
            return Err(strange());
        };
        let views = Views::new(files, &chat.label, hosted, &found.users, &found.chats);
        let phone = found.users.iter().find_map(|u| match u {
            enums::User::User(u) if u.id == full.id => u.phone.clone(),
            _ => None,
        });
        return Ok(Json(json!({
            "chat": views.chat(full.id),
            "about": full.about,
            "phone": phone.map(|p| format!("+{p}")),
            "blocked": full.blocked,
            "common": full.common_chats_count,
        })));
    }
    let found = if let Some(channel) = input_channel_of(&chat.peer) {
        chat.client
            .invoke(&functions::channels::GetFullChannel { channel })
            .await
    } else {
        let (chat_id, _) = resolve_id(chat.id);
        chat.client
            .invoke(&functions::messages::GetFullChat { chat_id })
            .await
    };
    let enums::messages::ChatFull::ChatFull(found) = found.map_err(rpc)? else {
        return Err(strange());
    };
    let mut users = found.users;
    let (about, members, online, people) = match &found.full_chat {
        enums::ChatFull::ChannelFull(full) => {
            // A channel shows its members to admins only; a group often to everyone.
            let people = if full.can_view_participants && !full.participants_hidden {
                Box::pin(members(&chat, &mut users)).await
            } else {
                Vec::new()
            };
            (
                full.about.clone(),
                full.participants_count,
                full.online_count,
                people,
            )
        }
        enums::ChatFull::ChatFull(full) => {
            let people: Vec<i64> = match &full.participants {
                enums::ChatParticipants::ChatParticipants(p) => {
                    p.participants.iter().filter_map(basic_member).collect()
                }
                _ => Vec::new(),
            };
            let count = i32::try_from(people.len()).ok().filter(|n| *n > 0);
            (full.about.clone(), count, None, people)
        }
        _ => (String::new(), None, None, Vec::new()),
    };
    let views = Views::new(files, &chat.label, hosted, &users, &found.chats);
    let people: Vec<Value> = people
        .into_iter()
        .filter(|id| views.entities.contains_key(id))
        .map(|id| views.person(id))
        .collect();
    Ok(Json(json!({
        "chat": views.chat(chat.id),
        "about": about,
        "members": members,
        "online": online,
        "people": people,
    })))
}

fn basic_member(member: &enums::ChatParticipant) -> Option<i64> {
    match member {
        enums::ChatParticipant::ChatParticipant(p) => Some(p.user_id),
        enums::ChatParticipant::Creator(p) => Some(p.user_id),
        enums::ChatParticipant::Admin(p) => Some(p.user_id),
        _ => None,
    }
}

/// Members of a supergroup or channel, the active ones first. None when they are not shown.
async fn members(chat: &Chat, users: &mut Vec<enums::User>) -> Vec<i64> {
    let Some(channel) = input_channel_of(&chat.peer) else {
        return Vec::new();
    };
    let found = chat
        .client
        .invoke(&functions::channels::GetParticipants {
            channel,
            filter: enums::ChannelParticipantsFilter::ChannelParticipantsRecent,
            offset: 0,
            limit: 100,
            hash: 0,
        })
        .await;
    let Ok(enums::channels::ChannelParticipants::ChannelParticipants(found)) = found else {
        return Vec::new();
    };
    users.extend(found.users);
    found
        .participants
        .iter()
        .filter_map(|p| match p {
            enums::ChannelParticipant::ChannelParticipant(p) => Some(p.user_id),
            enums::ChannelParticipant::ChannelParticipantSelf(p) => Some(p.user_id),
            enums::ChannelParticipant::Creator(p) => Some(p.user_id),
            enums::ChannelParticipant::Admin(p) => Some(p.user_id),
            _ => None,
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Writing

#[derive(Deserialize)]
struct SendIn {
    #[serde(flatten)]
    chat: In,
    text: String,
    #[serde(default)]
    reply_to: Option<i32>,
    #[serde(default)]
    silent: bool,
    /// A number the page made for this message. When the answer was lost and the page sends it
    /// again, Telegram knows that it has it.
    #[serde(default)]
    key: Option<i64>,
}

async fn send(State(app): State<Arc<App>>, Json(input): Json<SendIn>) -> Reply {
    let chat = open(&app, &input.chat).await?;
    let (text, entities) = markdown::parse(input.text.trim());
    if text.trim().is_empty() {
        return Err(Failure::bad("Write a message first."));
    }
    let options = SendOptions {
        entities,
        reply_to: input.reply_to,
        silent: input.silent,
        random_id: input.key,
        ..SendOptions::default()
    };
    match Box::pin(chat.client.send_message(chat.as_ref(), &text, options)).await {
        Err(ResolveError::Rpc(Error::Rpc(rpc))) if rpc.message == "RANDOM_ID_DUPLICATE" => {
            Ok(Json(json!({ "id": null })))
        }
        sent => Ok(Json(json!({ "id": sent.map_err(refused)?.id() }))),
    }
}

#[derive(Deserialize)]
struct Item {
    /// The id `/upload` answered with.
    upload: String,
    /// `photo`, `video`, `audio` or `file`: how the chat shows it.
    #[serde(rename = "as")]
    kind: String,
    #[serde(default)]
    w: i32,
    #[serde(default)]
    h: i32,
    #[serde(default)]
    duration: f64,
}

#[derive(Deserialize)]
struct SendMediaIn {
    #[serde(flatten)]
    chat: In,
    items: Vec<Item>,
    /// Caption of the first file.
    #[serde(default)]
    text: String,
    #[serde(default)]
    reply_to: Option<i32>,
    #[serde(default)]
    silent: bool,
}

fn media_of(item: &Item, uploaded: files::Uploaded) -> enums::InputMedia {
    if item.kind == "photo" {
        return enums::InputMedia::UploadedPhoto(Box::new(types::InputMediaUploadedPhoto {
            spoiler: false,
            live_photo: false,
            file: uploaded.file,
            stickers: None,
            ttl_seconds: None,
            video: None,
        }));
    }
    let mut attributes = vec![enums::DocumentAttribute::Filename(Box::new(
        types::DocumentAttributeFilename {
            file_name: uploaded.name,
        },
    ))];
    let duration = item.duration.clamp(0.0, 1e7);
    match item.kind.as_str() {
        "video" => attributes.push(enums::DocumentAttribute::Video(Box::new(
            types::DocumentAttributeVideo {
                round_message: false,
                supports_streaming: true,
                nosound: false,
                duration,
                w: item.w.clamp(0, 20_000),
                h: item.h.clamp(0, 20_000),
                preload_prefix_size: None,
                video_start_ts: None,
                video_codec: None,
            },
        ))),
        "audio" => {
            #[allow(clippy::cast_possible_truncation)]
            let duration = duration.round() as i32;
            attributes.push(enums::DocumentAttribute::Audio(Box::new(
                types::DocumentAttributeAudio {
                    voice: false,
                    duration,
                    title: None,
                    performer: None,
                    waveform: None,
                },
            )));
        }
        _ => {}
    }
    enums::InputMedia::UploadedDocument(Box::new(types::InputMediaUploadedDocument {
        nosound_video: false,
        force_file: item.kind == "file",
        spoiler: false,
        live_photo: false,
        file: uploaded.file,
        thumb: None,
        mime_type: uploaded.mime,
        attributes,
        stickers: None,
        video_cover: None,
        video_timestamp: None,
        ttl_seconds: None,
    }))
}

/// A stored file as an album needs it.
fn stored(media: enums::MessageMedia) -> Option<enums::InputMedia> {
    match media {
        enums::MessageMedia::Photo(p) => {
            let enums::Photo::Photo(p) = p.photo? else {
                return None;
            };
            Some(enums::InputMedia::Photo(Box::new(types::InputMediaPhoto {
                spoiler: false,
                live_photo: false,
                id: enums::InputPhoto::InputPhoto(Box::new(types::InputPhoto {
                    id: p.id,
                    access_hash: p.access_hash,
                    file_reference: p.file_reference,
                })),
                ttl_seconds: None,
                video: None,
            })))
        }
        enums::MessageMedia::Document(d) => {
            let enums::Document::Document(d) = d.document? else {
                return None;
            };
            Some(enums::InputMedia::Document(Box::new(
                types::InputMediaDocument {
                    spoiler: false,
                    id: enums::InputDocument::InputDocument(Box::new(types::InputDocument {
                        id: d.id,
                        access_hash: d.access_hash,
                        file_reference: d.file_reference,
                    })),
                    video_cover: None,
                    video_timestamp: None,
                    ttl_seconds: None,
                    query: None,
                },
            )))
        }
        _ => None,
    }
}

fn reply_header(id: Option<i32>) -> Option<enums::InputReplyTo> {
    Some(enums::InputReplyTo::Message(Box::new(
        types::InputReplyToMessage {
            reply_to_msg_id: id?,
            top_msg_id: None,
            reply_to_peer_id: None,
            quote_text: None,
            quote_entities: None,
            quote_offset: None,
            quote_rich: None,
            monoforum_peer_id: None,
            todo_item_id: None,
            poll_option: None,
        },
    )))
}

async fn send_media(State(app): State<Arc<App>>, Json(input): Json<SendMediaIn>) -> Reply {
    let chat = open(&app, &input.chat).await?;
    if input.items.is_empty() || input.items.len() > MOST_FILES {
        return Err(Failure::bad(format!("Send 1 to {MOST_FILES} files.")));
    }
    let files = &app.messenger.files;
    let mut ready = Vec::with_capacity(input.items.len());
    for item in &input.items {
        let uploaded = files
            .upload(&chat.label, &item.upload)
            .ok_or_else(|| Failure::conflict("The files waited too long. Send them again."))?;
        ready.push((item, uploaded));
    }
    // After a failure the page asks for the same files again; some of them may be in the chat.
    let all = ready.len();
    ready.retain(|(_, uploaded)| !uploaded.sent);
    let mut done = all - ready.len();
    // Pictures and videos make one album; files and music each their own.
    let album = |kind: &str| match kind {
        "photo" | "video" => 0,
        "audio" => 1,
        _ => 2,
    };
    ready.sort_by_key(|(item, _)| album(&item.kind));
    let (caption, entities) = markdown::parse(input.text.trim());
    let mut caption = (done == 0).then_some((caption, entities));
    for group in ready.chunk_by(|a, b| album(&a.0.kind) == album(&b.0.kind)) {
        for part in group.chunks(ALBUM) {
            let (text, entities) = caption.take().unwrap_or_default();
            let reply_to = reply_header(input.reply_to);
            Box::pin(send_album(
                &chat,
                part,
                text,
                entities,
                reply_to,
                input.silent,
            ))
            .await
            .map_err(|e| after_some(e, done, all))?;
            for (item, _) in part {
                files.mark_sent(&item.upload);
            }
            done += part.len();
        }
    }
    Ok(Json(json!({ "ok": true })))
}

/// Says how many of the files are in the chat already when the rest could not be sent.
fn after_some(failure: Failure, done: usize, all: usize) -> Failure {
    if done == 0 {
        return failure;
    }
    Failure {
        message: format!(
            "{} {done} of {all} files were sent. Send again for the rest.",
            failure.message
        ),
        ..failure
    }
}

/// Sends files as one message, or as an album when there are several.
async fn send_album(
    chat: &Chat,
    files: &[(&Item, files::Uploaded)],
    text: String,
    entities: Vec<enums::MessageEntity>,
    reply_to: Option<enums::InputReplyTo>,
    silent: bool,
) -> Result<(), Failure> {
    let entities = (!entities.is_empty()).then_some(entities);
    if let [(item, uploaded)] = files {
        chat.client
            .invoke(&functions::messages::SendMedia {
                silent,
                background: false,
                clear_draft: false,
                noforwards: false,
                update_stickersets_order: false,
                invert_media: false,
                allow_paid_floodskip: false,
                peer: chat.peer.clone(),
                reply_to,
                media: media_of(item, uploaded.clone()),
                message: text,
                random_id: random_id(),
                reply_markup: None,
                entities,
                schedule_date: None,
                schedule_repeat_period: None,
                send_as: None,
                quick_reply_shortcut: None,
                effect: None,
                allow_paid_stars: None,
                suggested_post: None,
            })
            .await
            .map_err(rpc)?;
        return Ok(());
    }
    let mut multi_media = Vec::with_capacity(files.len());
    let mut caption = Some((text, entities));
    for (item, uploaded) in files {
        let media = chat
            .client
            .invoke(&functions::messages::UploadMedia {
                business_connection_id: None,
                peer: chat.peer.clone(),
                media: media_of(item, uploaded.clone()),
            })
            .await
            .map_err(rpc)?;
        let media = stored(media)
            .ok_or_else(|| Failure::unavailable("Telegram did not keep one of the files."))?;
        let (message, entities) = caption.take().unwrap_or_default();
        multi_media.push(enums::InputSingleMedia::InputSingleMedia(Box::new(
            types::InputSingleMedia {
                media,
                random_id: random_id(),
                message,
                entities,
            },
        )));
    }
    chat.client
        .invoke(&functions::messages::SendMultiMedia {
            silent,
            background: false,
            clear_draft: false,
            noforwards: false,
            update_stickersets_order: false,
            invert_media: false,
            allow_paid_floodskip: false,
            peer: chat.peer.clone(),
            reply_to,
            multi_media,
            schedule_date: None,
            send_as: None,
            quick_reply_shortcut: None,
            effect: None,
            allow_paid_stars: None,
        })
        .await
        .map_err(rpc)?;
    Ok(())
}

#[derive(Deserialize)]
struct EditIn {
    #[serde(flatten)]
    chat: In,
    id: i32,
    text: String,
    /// The text is meant as it stands, with signs that look like Markdown.
    #[serde(default)]
    plain: bool,
}

async fn edit(State(app): State<Arc<App>>, Json(input): Json<EditIn>) -> Reply {
    let chat = open(&app, &input.chat).await?;
    let text = input.text.trim();
    let (text, entities) = if input.plain {
        (text.to_owned(), Vec::new())
    } else {
        markdown::parse(text)
    };
    let done = Box::pin(
        chat.client
            .edit_message(chat.as_ref(), input.id, &text, entities, true),
    )
    .await;
    match done {
        Err(e) if !unchanged(&e) => Err(refused(e)),
        _ => Ok(Json(json!({ "ok": true }))),
    }
}

#[derive(Deserialize)]
struct DeleteIn {
    #[serde(flatten)]
    chat: In,
    ids: Vec<i32>,
    /// For the other side too.
    #[serde(default)]
    everyone: bool,
}

fn some_ids(ids: &[i32]) -> Result<(), Failure> {
    if ids.is_empty() || ids.len() > MOST_IDS {
        return Err(Failure::bad(format!("Choose 1 to {MOST_IDS} messages.")));
    }
    Ok(())
}

async fn delete(State(app): State<Arc<App>>, Json(input): Json<DeleteIn>) -> Reply {
    some_ids(&input.ids)?;
    let chat = open(&app, &input.chat).await?;
    let ids = of_this_chat(&chat, &input.ids).await?;
    Box::pin(
        chat.client
            .delete_messages(Some(chat.as_ref()), &ids, input.everyone),
    )
    .await
    .map_err(refused)?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct ForwardIn {
    #[serde(flatten)]
    chat: In,
    ids: Vec<i32>,
    to: i64,
    #[serde(default)]
    to_hash: Option<String>,
}

async fn forward(State(app): State<Arc<App>>, Json(input): Json<ForwardIn>) -> Reply {
    some_ids(&input.ids)?;
    let chat = open(&app, &input.chat).await?;
    let to_hash = input.to_hash.as_deref().and_then(|h| h.parse().ok());
    peer_of(&chat.client, input.to, to_hash).await?;
    let ids = of_this_chat(&chat, &input.ids).await?;
    Box::pin(
        chat.client
            .forward_messages(exact(input.to), &ids, chat.as_ref(), false),
    )
    .await
    .map_err(refused)?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct ReadIn {
    #[serde(flatten)]
    chat: In,
    /// Everything up to this message was read.
    id: i32,
    /// Mentions wait in the part that was read.
    #[serde(default)]
    mentions: bool,
}

async fn read(State(app): State<Arc<App>>, Json(input): Json<ReadIn>) -> Reply {
    let chat = open(&app, &input.chat).await?;
    Box::pin(chat.client.send_read_acknowledge(chat.as_ref(), input.id))
        .await
        .map_err(refused)?;
    if input.mentions {
        chat.client
            .invoke(&functions::messages::ReadMentions {
                peer: chat.peer.clone(),
                top_msg_id: None,
            })
            .await
            .map_err(rpc)?;
    }
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct PinIn {
    #[serde(flatten)]
    chat: In,
    id: i32,
    on: bool,
}

async fn pin(State(app): State<Arc<App>>, Json(input): Json<PinIn>) -> Reply {
    if input.id <= 0 {
        return Err(Failure::bad("Choose a message."));
    }
    let chat = open(&app, &input.chat).await?;
    let done = Box::pin(
        chat.client
            .pin_message(chat.as_ref(), input.id, false, !input.on),
    )
    .await;
    match done {
        Err(e) if !unchanged(&e) => Err(refused(e)),
        _ => Ok(Json(json!({ "ok": true }))),
    }
}

#[derive(Deserialize)]
struct ReactIn {
    #[serde(flatten)]
    chat: In,
    id: i32,
    /// Without an emoji the reaction is taken back.
    #[serde(default)]
    emoji: Option<String>,
}

async fn react(State(app): State<Arc<App>>, Json(input): Json<ReactIn>) -> Reply {
    let chat = open(&app, &input.chat).await?;
    let reaction = input
        .emoji
        .map(|emoticon| enums::Reaction::Emoji(Box::new(types::ReactionEmoji { emoticon })));
    let done = chat
        .client
        .invoke(&functions::messages::SendReaction {
            big: false,
            add_to_recent: true,
            peer: chat.peer.clone(),
            msg_id: input.id,
            reaction: Some(reaction.into_iter().collect()),
        })
        .await
        .map_err(ResolveError::Rpc);
    match done {
        Err(e) if !unchanged(&e) => Err(refused(e)),
        _ => Ok(Json(json!({ "ok": true }))),
    }
}

#[derive(Deserialize)]
struct PressIn {
    #[serde(flatten)]
    chat: In,
    id: i32,
    /// The data of the button, in hex.
    data: String,
}

/// Presses a button of a bot; the answer is what the bot wants to show.
async fn press(State(app): State<Arc<App>>, Json(input): Json<PressIn>) -> Reply {
    let chat = open(&app, &input.chat).await?;
    let data = hex::decode(&input.data).map_err(|_| Failure::bad("This button cannot be used."))?;
    let enums::messages::BotCallbackAnswer::BotCallbackAnswer(answer) = chat
        .client
        .invoke(&functions::messages::GetBotCallbackAnswer {
            game: false,
            peer: chat.peer.clone(),
            msg_id: input.id,
            data: Some(data),
            password: None,
        })
        .await
        .map_err(rpc)?
    else {
        return Err(strange());
    };
    Ok(Json(
        json!({ "text": answer.message, "alert": answer.alert, "url": answer.url }),
    ))
}

#[derive(Deserialize)]
struct VoteIn {
    #[serde(flatten)]
    chat: In,
    id: i32,
    /// The chosen answers, in hex; none takes the vote back.
    options: Vec<String>,
}

async fn vote(State(app): State<Arc<App>>, Json(input): Json<VoteIn>) -> Reply {
    let chat = open(&app, &input.chat).await?;
    let options = input
        .options
        .iter()
        .map(hex::decode)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| Failure::bad("This answer cannot be chosen."))?;
    chat.client
        .invoke(&functions::messages::SendVote {
            peer: chat.peer.clone(),
            msg_id: input.id,
            options,
        })
        .await
        .map_err(rpc)?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct ChangeIn {
    #[serde(flatten)]
    chat: In,
    /// `mute`, `pin`, `archive`, `unread`, `member` or `history`.
    what: String,
    on: bool,
}

/// Changes a chat as a whole.
async fn change(State(app): State<Arc<App>>, Json(input): Json<ChangeIn>) -> Reply {
    let chat = open(&app, &input.chat).await?;
    let client = &chat.client;
    let peer = chat.peer.clone();
    match (input.what.as_str(), input.on) {
        ("mute", on) => {
            let settings = types::InputPeerNotifySettings {
                show_previews: None,
                silent: None,
                mute_until: Some(if on { i32::MAX } else { 0 }),
                sound: None,
                stories_muted: None,
                stories_hide_sender: None,
                stories_sound: None,
            };
            client
                .invoke(&functions::account::UpdateNotifySettings {
                    peer: enums::InputNotifyPeer::InputNotifyPeer(Box::new(
                        types::InputNotifyPeer { peer },
                    )),
                    settings: enums::InputPeerNotifySettings::InputPeerNotifySettings(Box::new(
                        settings,
                    )),
                })
                .await
                .map_err(rpc)?;
        }
        ("pin", pinned) => {
            client
                .invoke(&functions::messages::ToggleDialogPin {
                    pinned,
                    peer: dialog_peer(&chat),
                })
                .await
                .map_err(rpc)?;
        }
        ("archive", on) => {
            client
                .invoke(&functions::folders::EditPeerFolders {
                    folder_peers: vec![enums::InputFolderPeer::InputFolderPeer(Box::new(
                        types::InputFolderPeer {
                            peer,
                            folder_id: i32::from(on),
                        },
                    ))],
                })
                .await
                .map_err(rpc)?;
        }
        ("unread", unread) => {
            client
                .invoke(&functions::messages::MarkDialogUnread {
                    unread,
                    parent_peer: None,
                    peer: dialog_peer(&chat),
                })
                .await
                .map_err(rpc)?;
        }
        ("member", true) => {
            let channel = input_channel_of(&peer)
                .ok_or_else(|| Failure::bad("This chat cannot be joined from here."))?;
            client
                .invoke(&functions::channels::JoinChannel {
                    for_news: false,
                    channel,
                })
                .await
                .map_err(rpc)?;
        }
        ("member", false) => match input_channel_of(&peer) {
            Some(channel) => {
                client
                    .invoke(&functions::channels::LeaveChannel { channel })
                    .await
                    .map_err(rpc)?;
            }
            None if matches!(peer, enums::InputPeer::Chat(_)) => {
                let (chat_id, _) = resolve_id(chat.id);
                client
                    .invoke(&functions::messages::DeleteChatUser {
                        revoke_history: false,
                        chat_id,
                        user_id: enums::InputUser::InputUserSelf,
                    })
                    .await
                    .map_err(rpc)?;
            }
            None => return Err(Failure::bad("Only groups and channels can be left.")),
        },
        // Removes the conversation from this account; the other person keeps it.
        ("history", false) if input_user_of(&peer).is_some() => {
            client
                .invoke(&functions::messages::DeleteHistory {
                    just_clear: false,
                    revoke: false,
                    peer,
                    max_id: 0,
                    min_date: None,
                    max_date: None,
                })
                .await
                .map_err(rpc)?;
        }
        _ => return Err(Failure::bad("This cannot be changed here.")),
    }
    Ok(Json(json!({ "ok": true })))
}
