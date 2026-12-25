//! Chats and messages as the Messages tab shows them: plain JSON, with a signed link for every
//! picture and file (see [`super::files`]).

use std::collections::HashMap;

use serde_json::{Map, Value, json};
use tg_client::dialogs::display_name;
use tg_client::messages::{entity_map, marked_peer_id};
use tg_client::text::markdown;
use tg_client::{Entity, Message};
use tl_api::{enums, types};

use super::files::Files;
use crate::web::chats::chat_view;

/// Telegram sends login codes from this chat.
pub(super) const LOGIN_CODES: i64 = 777_000;

/// Pictures are shown at most this wide in a chat; the viewer loads the full size.
const PREVIEW_SIDE: i32 = 800;

/// Everything a view needs besides the object itself.
pub(super) struct Views<'a> {
    pub(super) files: &'a Files,
    pub(super) label: &'a str,
    /// Users and chats of the answer, by marked id.
    pub(super) entities: HashMap<i64, Entity>,
    /// The page runs on a server: login codes are not shown.
    pub(super) hosted: bool,
}

/// What the account may do in a chat.
#[allow(clippy::struct_excessive_bools)]
#[derive(Clone, Copy)]
struct Rights {
    send: bool,
    media: bool,
    pin: bool,
    delete: bool,
}

const ALL: Rights = Rights {
    send: true,
    media: true,
    pin: true,
    delete: true,
};
const NONE: Rights = Rights {
    send: false,
    media: false,
    pin: false,
    delete: false,
};

fn admin(rights: Option<&enums::ChatAdminRights>) -> Option<&types::ChatAdminRights> {
    match rights? {
        enums::ChatAdminRights::ChatAdminRights(r) => Some(r),
        _ => None,
    }
}

fn banned(rights: Option<&enums::ChatBannedRights>) -> Option<&types::ChatBannedRights> {
    match rights? {
        enums::ChatBannedRights::ChatBannedRights(r) => Some(r),
        _ => None,
    }
}

/// The rights of a member under the chat's own rules and the ones for this account.
fn member(rules: [Option<&types::ChatBannedRights>; 2]) -> Rights {
    let denied =
        |of: fn(&types::ChatBannedRights) -> bool| rules.iter().flatten().any(|rule| of(rule));
    Rights {
        send: !denied(|r| r.view_messages || r.send_messages || r.send_plain),
        media: !denied(|r| r.view_messages || r.send_messages || r.send_media),
        pin: !denied(|r| r.pin_messages),
        delete: false,
    }
}

fn rights(entity: &Entity) -> Rights {
    match entity {
        Entity::User(u) => Rights {
            send: !u.deleted,
            media: !u.deleted,
            ..ALL
        },
        Entity::Chat(enums::Chat::Chat(c)) => {
            if c.left || c.deactivated {
                NONE
            } else if c.creator {
                ALL
            } else if let Some(a) = admin(c.admin_rights.as_ref()) {
                Rights {
                    delete: a.delete_messages,
                    ..ALL
                }
            } else {
                member([banned(c.default_banned_rights.as_ref()), None])
            }
        }
        Entity::Chat(enums::Chat::Channel(c)) => {
            let admin = admin(c.admin_rights.as_ref());
            if c.creator {
                ALL
            } else if c.broadcast {
                Rights {
                    send: admin.is_some_and(|a| a.post_messages),
                    media: admin.is_some_and(|a| a.post_messages),
                    pin: admin.is_some_and(|a| a.edit_messages),
                    delete: admin.is_some_and(|a| a.delete_messages),
                }
            } else if let Some(a) = admin {
                Rights {
                    pin: a.pin_messages,
                    delete: a.delete_messages,
                    ..ALL
                }
            } else if c.left && c.join_to_send {
                NONE
            } else {
                member([
                    banned(c.default_banned_rights.as_ref()),
                    banned(c.banned_rights.as_ref()),
                ])
            }
        }
        Entity::Chat(_) => NONE,
    }
}

/// The access hash of a user or channel, for requests after a reconnect.
fn access_hash(entity: &Entity) -> Option<i64> {
    match entity {
        Entity::User(u) if !u.min => u.access_hash,
        Entity::Chat(enums::Chat::Channel(c)) if !c.min => c.access_hash,
        _ => None,
    }
}

fn photo_id(entity: &Entity) -> Option<i64> {
    let chat = |photo: &enums::ChatPhoto| match photo {
        enums::ChatPhoto::ChatPhoto(p) => Some(p.photo_id),
        _ => None,
    };
    match entity {
        Entity::User(u) => match u.photo.as_ref()? {
            enums::UserProfilePhoto::UserProfilePhoto(p) => Some(p.photo_id),
            _ => None,
        },
        Entity::Chat(enums::Chat::Chat(c)) => chat(&c.photo),
        Entity::Chat(enums::Chat::Channel(c)) => chat(&c.photo),
        Entity::Chat(_) => None,
    }
}

/// When a user was last seen: a time, or how long ago when they hide it.
fn status(user: &types::User) -> Value {
    if user.bot || user.is_self || user.support {
        return Value::Null;
    }
    match &user.status {
        Some(enums::UserStatus::Online(s)) => json!({ "online": true, "until": s.expires }),
        Some(enums::UserStatus::Offline(s)) => json!({ "seen": s.was_online }),
        Some(enums::UserStatus::Recently(_)) => json!({ "text": "last seen recently" }),
        Some(enums::UserStatus::LastWeek(_)) => json!({ "text": "last seen within a week" }),
        Some(enums::UserStatus::LastMonth(_)) => json!({ "text": "last seen within a month" }),
        _ => Value::Null,
    }
}

fn is_muted(settings: &enums::PeerNotifySettings, now: u64) -> bool {
    let enums::PeerNotifySettings::PeerNotifySettings(s) = settings else {
        return false;
    };
    s.mute_until
        .and_then(|t| u64::try_from(t).ok())
        .is_some_and(|t| t > now)
}

fn plain(text: &enums::TextWithEntities) -> &str {
    match text {
        enums::TextWithEntities::TextWithEntities(t) => &t.text,
        _ => "",
    }
}

fn hex_of(bytes: &[u8]) -> String {
    hex::encode(bytes)
}

impl<'a> Views<'a> {
    pub(super) fn new(
        files: &'a Files,
        label: &'a str,
        hosted: bool,
        users: &[enums::User],
        chats: &[enums::Chat],
    ) -> Self {
        Self {
            files,
            label,
            entities: entity_map(users, chats),
            hosted,
        }
    }

    pub(super) fn name(&self, id: i64) -> String {
        self.entities
            .get(&id)
            .map(display_name)
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "Deleted account".to_owned())
    }

    fn avatar(&self, id: i64, entity: &Entity) -> Value {
        match photo_id(entity) {
            Some(photo) => json!(
                self.files
                    .avatar(self.label, id, access_hash(entity), photo)
            ),
            None => Value::Null,
        }
    }

    /// Who wrote something: id, name and picture.
    pub(super) fn person(&self, id: i64) -> Value {
        let photo = self
            .entities
            .get(&id)
            .map_or(Value::Null, |e| self.avatar(id, e));
        json!({ "id": id, "name": self.name(id), "photo": photo })
    }

    /// Whether messages of this chat may be shown.
    pub(super) fn is_locked(&self, chat: i64) -> bool {
        self.hosted && chat == LOGIN_CODES
    }

    /// A chat with what the account may do in it.
    pub(super) fn chat(&self, id: i64) -> Option<Map<String, Value>> {
        let entity = self.entities.get(&id)?;
        let base = chat_view(entity, id, self.name(id));
        let may = rights(entity);
        let locked = self.is_locked(id);
        let (members, forum, left, verified, protected, seen, join) = match entity {
            Entity::User(u) => (None, false, false, u.verified, false, status(u), false),
            Entity::Chat(enums::Chat::Chat(c)) => (
                Some(c.participants_count),
                false,
                c.left,
                false,
                c.noforwards,
                Value::Null,
                false,
            ),
            Entity::Chat(enums::Chat::Channel(c)) => (
                c.participants_count,
                c.forum,
                c.left,
                c.verified,
                c.noforwards,
                Value::Null,
                c.left,
            ),
            Entity::Chat(_) => (None, false, true, false, false, Value::Null, false),
        };
        let mut view = Map::new();
        for (key, value) in [
            ("id", json!(id)),
            ("hash", json!(access_hash(entity).map(|h| h.to_string()))),
            ("title", json!(base.title)),
            ("kind", json!(base.kind)),
            ("username", json!(base.username)),
            ("photo", self.avatar(id, entity)),
            ("members", json!(members)),
            ("status", seen),
            ("verified", json!(verified)),
            ("forum", json!(forum)),
            ("left", json!(left)),
            ("join", json!(join)),
            ("protected", json!(protected)),
            ("locked", json!(locked)),
            ("send", json!(may.send && !locked)),
            ("media", json!(may.media && !locked)),
            ("pin", json!(may.pin && !locked)),
            ("delete", json!(may.delete && !locked)),
        ] {
            view.insert(key.to_owned(), value);
        }
        Some(view)
    }

    /// A line of the chat list.
    pub(super) fn dialog(
        &self,
        dialog: &types::Dialog,
        top: Option<&enums::Message>,
        now: u64,
    ) -> Option<Value> {
        let id = marked_peer_id(&dialog.peer)?;
        if let Some(Entity::Chat(enums::Chat::Chat(c))) = self.entities.get(&id)
            && c.migrated_to.is_some()
        {
            // The group lives on as a supergroup, which has its own line.
            return None;
        }
        let mut view = self.chat(id)?;
        let last = match top {
            Some(raw) if !self.is_locked(id) => self.preview(raw, id),
            _ => Value::Null,
        };
        for (key, value) in [
            ("pinned", json!(dialog.pinned)),
            ("archived", json!(dialog.folder_id == Some(1))),
            ("muted", json!(is_muted(&dialog.notify_settings, now))),
            ("unread", json!(dialog.unread_count)),
            ("marked", json!(dialog.unread_mark)),
            ("mentions", json!(dialog.unread_mentions_count)),
            ("read_in", json!(dialog.read_inbox_max_id)),
            ("read_out", json!(dialog.read_outbox_max_id)),
            (
                "top",
                json!((!self.is_locked(id)).then_some(dialog.top_message)),
            ),
            ("last", last),
        ] {
            view.insert(key.to_owned(), value);
        }
        Some(Value::Object(view))
    }

    /// The newest message of a chat, in one line.
    fn preview(&self, raw: &enums::Message, chat: i64) -> Value {
        let message = Message::new(raw.clone(), &self.entities, None);
        let sender = message.sender_id().filter(|s| *s != chat);
        let from = match sender {
            Some(_) if message.out() => Some("You".to_owned()),
            Some(s) => Some(self.name(s)),
            None => None,
        };
        let service = message.as_service().is_some();
        json!({
            "id": message.id(),
            "date": message.date(),
            "out": message.out(),
            "from": if service { None } else { from },
            "text": self.summary(&message),
        })
    }

    /// A message in one line of plain text.
    pub(super) fn summary(&self, message: &Message) -> String {
        if let Some(service) = message.as_service() {
            return self.service(service);
        }
        let Some(m) = message.as_message() else {
            return String::new();
        };
        let kind = m.media.as_ref().and_then(media_name);
        let text = m.message.replace('\n', " ");
        let line = match (kind, text.is_empty()) {
            (Some(kind), true) => kind,
            (Some(kind), false) => format!("{kind}, {text}"),
            (None, _) => text,
        };
        line.chars().take(200).collect()
    }

    /// A message as the chat shows it.
    pub(super) fn message(
        &self,
        raw: &enums::Message,
        chat: i64,
        hash: Option<i64>,
    ) -> Option<Value> {
        let message = Message::new(raw.clone(), &self.entities, None);
        let mut view = Map::new();
        let mut set = |key: &str, value: Value| {
            view.insert(key.to_owned(), value);
        };
        set("id", json!(message.id()));
        set("date", json!(message.date()));
        set("out", json!(message.out()));
        if let Some(service) = message.as_service() {
            set("service", json!(self.service(service)));
            return Some(Value::Object(view));
        }
        let m = message.as_message()?;
        if let Some(sender) = message.sender_id() {
            set("from", self.person(sender));
        }
        set("text", json!(m.message));
        let entities = entities(m.entities.as_deref().unwrap_or_default());
        if !entities.is_empty() {
            set("entities", json!(entities));
        }
        if message.out()
            && let Some(source) = source(&m.message, m.entities.as_deref().unwrap_or_default())
        {
            set("edit", source);
        }
        if let Some(enums::MessageReplyHeader::MessageReplyHeader(r)) = &m.reply_to
            && let Some(id) = r.reply_to_msg_id
        {
            let elsewhere = r.reply_to_peer_id.is_some();
            // In a forum the first reply names the topic, not a message.
            if !r.forum_topic || r.reply_to_top_id.is_some() || r.quote {
                set(
                    "reply",
                    json!({ "id": if elsewhere { None } else { Some(id) }, "text": r.quote_text }),
                );
            }
        }
        if let Some(enums::MessageFwdHeader::MessageFwdHeader(f)) = &m.fwd_from {
            let from = f.from_id.as_ref().and_then(marked_peer_id);
            let name = from.map(|id| self.name(id)).or_else(|| f.from_name.clone());
            set(
                "forwarded",
                json!(name.unwrap_or_else(|| "a hidden account".to_owned())),
            );
        }
        if let Some(bot) = m.via_bot_id {
            set("via", json!(self.name(bot)));
        }
        if let Some(media) = &m.media {
            self.files.remember(self.label, chat, m.id, media);
            let view = media_view(media, &|part, name| {
                self.files.link(self.label, chat, hash, m.id, part, name)
            });
            if let Some(view) = view {
                set("media", view);
            }
        }
        if let Some(group) = m.grouped_id {
            set("group", json!(group.to_string()));
        }
        for (key, on) in [
            ("edited", m.edit_date.is_some() && !m.edit_hide),
            ("pinned", m.pinned),
            ("protected", m.noforwards),
            ("mentioned", m.mentioned),
        ] {
            if on {
                set(key, json!(true));
            }
        }
        if let Some(views) = m.views {
            set("views", json!(views));
        }
        if let Some(author) = &m.post_author {
            set("author", json!(author));
        }
        let reactions = reactions(m.reactions.as_ref());
        if !reactions.is_empty() {
            set("reactions", json!(reactions));
        }
        match &m.reply_markup {
            Some(enums::ReplyMarkup::ReplyInlineMarkup(markup)) => {
                set("buttons", json!(buttons(&markup.rows)));
            }
            Some(enums::ReplyMarkup::ReplyKeyboardMarkup(markup)) => {
                set("keyboard", json!(keyboard(&markup.rows)));
            }
            _ => {}
        }
        Some(Value::Object(view))
    }

    /// What happened, for messages that are events.
    fn service(&self, m: &types::MessageService) -> String {
        use enums::MessageAction as A;
        let actor = m
            .from_id
            .as_ref()
            .or(Some(&m.peer_id))
            .and_then(marked_peer_id);
        let who = actor.map_or_else(|| "Someone".to_owned(), |id| self.name(id));
        let names = |ids: &[i64]| {
            let names: Vec<String> = ids.iter().map(|id| self.name(*id)).collect();
            names.join(", ")
        };
        match &m.action {
            A::ChatCreate(a) => format!("{who} created the group “{}”", a.title),
            A::ChannelCreate(a) => format!("“{}” was created", a.title),
            A::ChatEditTitle(a) => format!("{who} changed the name to “{}”", a.title),
            A::ChatEditPhoto(_) => format!("{who} changed the photo"),
            A::ChatDeletePhoto => format!("{who} removed the photo"),
            A::ChatAddUser(a) if actor.is_some_and(|id| a.users == [id]) => {
                format!("{who} joined")
            }
            A::ChatAddUser(a) => format!("{who} added {}", names(&a.users)),
            A::ChatDeleteUser(a) if actor == Some(a.user_id) => format!("{who} left"),
            A::ChatDeleteUser(a) => format!("{who} removed {}", self.name(a.user_id)),
            A::ChatJoinedByLink(_) => format!("{who} joined with an invite link"),
            A::ChatJoinedByRequest => format!("{who} was accepted to the group"),
            A::ChatMigrateTo(_) | A::ChannelMigrateFrom(_) => {
                "The group became a supergroup".to_owned()
            }
            A::PinMessage => format!("{who} pinned a message"),
            A::HistoryClear => "The history was cleared".to_owned(),
            A::PhoneCall(a) => {
                let kind = if a.video { "Video call" } else { "Call" };
                match a.duration {
                    Some(s) if s >= 60 => format!("{kind}, {} min", s / 60),
                    Some(s) => format!("{kind}, {s} s"),
                    None => format!("Missed {}", kind.to_lowercase()),
                }
            }
            A::GroupCall(_) | A::GroupCallScheduled(_) | A::InviteToGroupCall(_) => {
                "Video chat".to_owned()
            }
            A::ScreenshotTaken => format!("{who} took a screenshot"),
            A::CustomAction(a) => a.message.clone(),
            A::ContactSignUp => format!("{who} joined Telegram"),
            A::SetMessagesTTL(a) if a.period == 0 => {
                format!("{who} turned off automatic deletion")
            }
            A::SetMessagesTTL(_) => format!("{who} changed automatic deletion"),
            A::TopicCreate(a) => format!("{who} created the topic “{}”", a.title),
            A::TopicEdit(_) => format!("{who} changed the topic"),
            A::SetChatTheme(_) | A::SetChatWallPaper(_) => {
                format!("{who} changed how the chat looks")
            }
            A::PaymentSent(_) | A::PaymentSentMe(_) | A::PaymentRefunded(_) => "Payment".to_owned(),
            A::GiftPremium(_) | A::GiftCode(_) | A::GiftStars(_) | A::StarGift(_) => {
                format!("{who} sent a gift")
            }
            _ => "Something changed in this chat".to_owned(),
        }
    }
}

/// Media with links to its files. `link` names a part of the message and the file.
fn media_view(media: &enums::MessageMedia, link: &dyn Fn(&str, &str) -> String) -> Option<Value> {
    use enums::MessageMedia as M;
    let other = |text: &str| Some(json!({ "kind": "other", "text": text }));
    match media {
        M::Empty => None,
        // What disappears once it is opened stays closed here.
        M::Photo(p) if p.ttl_seconds.is_some() || p.photo.is_none() => {
            other("A photo that disappears. Open it in the Telegram app.")
        }
        M::Document(d) if d.ttl_seconds.is_some() || d.document.is_none() => {
            other("A file that disappears. Open it in the Telegram app.")
        }
        M::Photo(p) => {
            let mut view = photo(p.photo.as_ref()?, "photo", link)?;
            view.insert("kind".to_owned(), json!("photo"));
            view.insert("spoiler".to_owned(), json!(p.spoiler));
            Some(Value::Object(view))
        }
        M::Document(d) => {
            let enums::Document::Document(doc) = d.document.as_ref()? else {
                return None;
            };
            let mut view = document(doc, d.round, link);
            view.insert("spoiler".to_owned(), json!(d.spoiler));
            Some(Value::Object(view))
        }
        M::WebPage(w) => {
            let enums::WebPage::WebPage(page) = &w.webpage else {
                return None;
            };
            let picture = page.photo.as_ref().and_then(|p| photo(p, "page", link));
            Some(json!({
                "kind": "page",
                "url": page.url,
                "site": page.site_name,
                "title": page.title,
                "text": page.description,
                "photo": picture,
            }))
        }
        M::Geo(g) => place(&g.geo, "Location", ""),
        M::GeoLive(g) => place(&g.geo, "Live location", ""),
        M::Venue(v) => place(&v.geo, &v.title, &v.address),
        M::Contact(c) => Some(json!({
            "kind": "contact",
            "name": format!("{} {}", c.first_name, c.last_name).trim(),
            "phone": c.phone_number,
        })),
        M::Dice(d) => Some(json!({ "kind": "dice", "emoji": d.emoticon, "value": d.value })),
        M::Poll(p) => poll(p),
        M::ToDo(t) => {
            let enums::TodoList::TodoList(list) = &t.todo else {
                return None;
            };
            let done: Vec<i32> = t
                .completions
                .iter()
                .flatten()
                .filter_map(|c| match c {
                    enums::TodoCompletion::TodoCompletion(c) => Some(c.id),
                    _ => None,
                })
                .collect();
            let items: Vec<Value> = list
                .list
                .iter()
                .filter_map(|i| match i {
                    enums::TodoItem::TodoItem(i) => {
                        Some(json!({ "text": plain(&i.title), "done": done.contains(&i.id) }))
                    }
                    _ => None,
                })
                .collect();
            Some(json!({ "kind": "list", "title": plain(&list.title), "items": items }))
        }
        _ => other(&format!(
            "{}. Open it in the Telegram app.",
            media_name(media).unwrap_or_else(|| "Something this page cannot show".to_owned())
        )),
    }
}

/// The kind of media in a word or two, for lists and replies.
fn media_name(media: &enums::MessageMedia) -> Option<String> {
    use enums::MessageMedia as M;
    let name = match media {
        M::Empty | M::WebPage(_) => return None,
        M::Photo(_) => "Photo",
        M::Document(d) => {
            let Some(enums::Document::Document(doc)) = &d.document else {
                return Some("File".to_owned());
            };
            let info = Info::of(doc);
            return Some(match info.kind {
                "file" => info.name.unwrap_or_else(|| "File".to_owned()),
                "audio" => info.title.unwrap_or_else(|| "Audio".to_owned()),
                "sticker" => format!("{} Sticker", info.alt).trim().to_owned(),
                "gif" => "GIF".to_owned(),
                "voice" => "Voice message".to_owned(),
                "round" => "Video message".to_owned(),
                _ => "Video".to_owned(),
            });
        }
        M::Geo(_) | M::Venue(_) => "Location",
        M::GeoLive(_) => "Live location",
        M::Contact(_) => "Contact",
        M::Dice(d) => return Some(d.emoticon.clone()),
        M::Poll(p) => {
            let enums::Poll::Poll(p) = &p.poll else {
                return Some("Poll".to_owned());
            };
            return Some(format!("Poll: {}", plain(&p.question)));
        }
        M::ToDo(_) => "Checklist",
        M::Game(_) => "Game",
        M::Invoice(_) => "Invoice",
        M::Story(_) => "Story",
        M::Giveaway(_) | M::GiveawayResults(_) => "Giveaway",
        M::PaidMedia(_) => "Paid media",
        _ => "Something this page cannot show",
    };
    Some(name.to_owned())
}

/// Type, width, height and bytes of a picture size that can be downloaded.
pub(super) fn size_of(size: &enums::PhotoSize) -> Option<(&str, i32, i32, i32)> {
    match size {
        enums::PhotoSize::PhotoSize(s) => Some((&s.r#type, s.w, s.h, s.size)),
        enums::PhotoSize::Progressive(s) => Some((
            &s.r#type,
            s.w,
            s.h,
            s.sizes.iter().copied().max().unwrap_or(0),
        )),
        _ => None,
    }
}

/// The largest size, and the largest one that is not bigger than a chat needs.
fn best_sizes(sizes: &[enums::PhotoSize]) -> Option<[(&str, i32, i32, i32); 2]> {
    let mut all: Vec<_> = sizes.iter().filter_map(size_of).collect();
    all.sort_by_key(|(_, w, h, _)| i64::from(*w) * i64::from(*h));
    let full = *all.last()?;
    let preview = all
        .iter()
        .rfind(|(_, w, h, _)| *w <= PREVIEW_SIDE && *h <= PREVIEW_SIDE)
        .copied()
        .or_else(|| all.first().copied())?;
    Some([full, preview])
}

/// How the text of an own message goes into the editor when that is not simply the text: with its
/// formatting as Markdown, or marked as plain when its signs only look like Markdown. `loses`
/// says that some of the formatting cannot be written that way.
fn source(text: &str, entities: &[enums::MessageEntity]) -> Option<Value> {
    use enums::MessageEntity as E;
    let formatting: Vec<E> = entities
        .iter()
        .filter(|e| {
            // Telegram finds these by itself.
            !matches!(
                e,
                E::Url(_)
                    | E::Email(_)
                    | E::Phone(_)
                    | E::Mention(_)
                    | E::Hashtag(_)
                    | E::Cashtag(_)
                    | E::BotCommand(_)
                    | E::BankCard(_)
                    | E::Unknown(_)
            )
        })
        .cloned()
        .collect();
    if formatting.is_empty() {
        let (same, found) = markdown::parse(text);
        let plain = !found.is_empty() || same != text.trim();
        return plain.then(|| json!({ "text": text, "plain": true }));
    }
    let written = markdown::unparse(text, &formatting);
    let (same, found) = markdown::parse(&written);
    let kept = same == text
        && found.len() == formatting.len()
        && formatting.iter().all(|e| found.contains(e));
    Some(json!({ "text": written, "loses": !kept }))
}

fn photo(
    photo: &enums::Photo,
    part: &str,
    link: &dyn Fn(&str, &str) -> String,
) -> Option<Map<String, Value>> {
    let enums::Photo::Photo(p) = photo else {
        return None;
    };
    let [full, preview] = best_sizes(&p.sizes)?;
    let name = format!("photo_{}.jpg", p.date);
    let mut view = Map::new();
    for (key, value) in [
        ("w", json!(full.1)),
        ("h", json!(full.2)),
        ("size", json!(full.3)),
        ("name", json!(name)),
        (
            "src",
            json!(link(&format!("{part}/{}/{}", preview.0, p.id), &name)),
        ),
        (
            "full",
            json!(link(&format!("{part}/{}/{}", full.0, p.id), &name)),
        ),
    ] {
        view.insert(key.to_owned(), value);
    }
    Some(view)
}

/// What the attributes of a document say about it.
pub(super) struct Info {
    pub(super) kind: &'static str,
    pub(super) name: Option<String>,
    title: Option<String>,
    performer: Option<String>,
    alt: String,
    duration: Option<i64>,
    w: Option<i32>,
    h: Option<i32>,
}

impl Info {
    pub(super) fn of(doc: &types::Document) -> Self {
        use enums::DocumentAttribute as A;
        let mut info = Self {
            kind: "file",
            name: None,
            title: None,
            performer: None,
            alt: String::new(),
            duration: None,
            w: None,
            h: None,
        };
        let (mut animated, mut sticker, mut video, mut round) = (false, false, false, false);
        for attribute in &doc.attributes {
            match attribute {
                A::Filename(f) => info.name = Some(f.file_name.clone()),
                A::Animated => animated = true,
                A::Sticker(s) => {
                    sticker = true;
                    info.alt.clone_from(&s.alt);
                }
                A::ImageSize(s) => (info.w, info.h) = (Some(s.w), Some(s.h)),
                A::Video(v) => {
                    video = true;
                    round = v.round_message;
                    (info.w, info.h) = (Some(v.w), Some(v.h));
                    #[allow(clippy::cast_possible_truncation)]
                    let seconds = v.duration.round() as i64;
                    info.duration = Some(seconds);
                }
                A::Audio(a) => {
                    info.kind = if a.voice { "voice" } else { "audio" };
                    info.duration = Some(i64::from(a.duration));
                    info.title.clone_from(&a.title);
                    info.performer.clone_from(&a.performer);
                }
                _ => {}
            }
        }
        if sticker {
            info.kind = "sticker";
        } else if round {
            info.kind = "round";
        } else if animated && video {
            info.kind = "gif";
        } else if video {
            info.kind = "video";
        }
        info
    }

    /// The name to save the file under.
    pub(super) fn file_name(&self, doc: &types::Document) -> String {
        if let Some(name) = self.name.as_deref().map(str::trim)
            && !name.is_empty()
        {
            return name.to_owned();
        }
        let extension = match doc.mime_type.as_str() {
            "video/mp4" => "mp4",
            "video/webm" => "webm",
            "audio/ogg" => "ogg",
            "audio/mpeg" => "mp3",
            "audio/mp4" | "audio/x-m4a" => "m4a",
            "image/webp" => "webp",
            "image/jpeg" => "jpg",
            "image/png" => "png",
            "image/gif" => "gif",
            "application/pdf" => "pdf",
            "application/x-tgsticker" => "tgs",
            _ => "bin",
        };
        format!("{}_{}.{extension}", self.kind, doc.date)
    }
}

fn document(
    doc: &types::Document,
    round: bool,
    link: &dyn Fn(&str, &str) -> String,
) -> Map<String, Value> {
    let info = Info::of(doc);
    let name = info.file_name(doc);
    let thumb = doc
        .thumbs
        .as_deref()
        .and_then(best_sizes)
        .map(|[_, preview]| link(&format!("doc/{}/{}", preview.0, doc.id), "preview.jpg"));
    let kind = if round { "round" } else { info.kind };
    let mut view = Map::new();
    for (key, value) in [
        ("kind", json!(kind)),
        ("name", json!(name)),
        ("mime", json!(doc.mime_type)),
        ("size", json!(doc.size)),
        ("src", json!(link(&format!("doc//{}", doc.id), &name))),
        ("thumb", json!(thumb)),
        ("w", json!(info.w)),
        ("h", json!(info.h)),
        ("duration", json!(info.duration)),
        ("title", json!(info.title)),
        ("performer", json!(info.performer)),
        ("alt", json!(info.alt)),
    ] {
        if !value.is_null() && value != json!("") {
            view.insert(key.to_owned(), value);
        }
    }
    view
}

fn place(geo: &enums::GeoPoint, title: &str, address: &str) -> Option<Value> {
    let enums::GeoPoint::GeoPoint(g) = geo else {
        return None;
    };
    Some(json!({
        "kind": "place", "title": title, "address": address, "lat": g.lat, "long": g.long,
    }))
}

fn poll(media: &types::MessageMediaPoll) -> Option<Value> {
    let (enums::Poll::Poll(poll), enums::PollResults::PollResults(results)) =
        (&media.poll, &media.results)
    else {
        return None;
    };
    let voters = |option: &[u8]| {
        results.results.iter().flatten().find_map(|r| {
            let enums::PollAnswerVoters::PollAnswerVoters(r) = r else {
                return None;
            };
            (r.option == option).then(|| (r.voters.unwrap_or(0), r.chosen, r.correct))
        })
    };
    let answers: Vec<Value> = poll
        .answers
        .iter()
        .filter_map(|a| {
            let enums::PollAnswer::PollAnswer(a) = a else {
                return None;
            };
            let known = voters(&a.option);
            Some(json!({
                "text": plain(&a.text),
                "option": hex_of(&a.option),
                "voters": known.map(|k| k.0),
                "chosen": known.is_some_and(|k| k.1),
                "correct": known.is_some_and(|k| k.2),
            }))
        })
        .collect();
    Some(json!({
        "kind": "poll",
        "question": plain(&poll.question),
        "answers": answers,
        "total": results.total_voters,
        "closed": poll.closed,
        "multiple": poll.multiple_choice,
        "quiz": poll.quiz,
        "public": poll.public_voters,
    }))
}

fn reactions(reactions: Option<&enums::MessageReactions>) -> Vec<Value> {
    let Some(enums::MessageReactions::MessageReactions(r)) = reactions else {
        return Vec::new();
    };
    r.results
        .iter()
        .filter_map(|r| {
            let enums::ReactionCount::ReactionCount(r) = r else {
                return None;
            };
            let emoji = match &r.reaction {
                enums::Reaction::Emoji(e) => Some(e.emoticon.clone()),
                enums::Reaction::Paid => Some("⭐".to_owned()),
                // A picture of a sticker set; the page shows a mark instead.
                enums::Reaction::CustomEmoji(_) => None,
                _ => return None,
            };
            Some(json!({ "emoji": emoji, "count": r.count, "mine": r.chosen_order.is_some() }))
        })
        .collect()
}

/// Rows of the buttons under a message.
fn buttons(rows: &[enums::KeyboardInlineButtonRow]) -> Vec<Vec<Value>> {
    use enums::InlineButtonType as T;
    rows.iter()
        .filter_map(|row| match row {
            enums::KeyboardInlineButtonRow::KeyboardInlineButtonRow(row) => Some(row),
            _ => None,
        })
        .map(|row| {
            row.buttons
                .iter()
                .filter_map(|b| match b {
                    enums::KeyboardInlineButton::KeyboardInlineButton(b) => Some(b),
                    _ => None,
                })
                .map(|b| {
                    let mut view = json!({ "text": b.text });
                    let (key, value) = match &b.r#type {
                        T::Url(u) => ("url", json!(u.url)),
                        T::UrlAuth(u) => ("url", json!(u.url)),
                        T::Copy(c) => ("copy", json!(c.copy_text)),
                        T::Callback(c) if !c.requires_password => ("data", json!(hex_of(&c.data))),
                        // Games, payments and web apps need a Telegram app.
                        _ => ("app", json!(true)),
                    };
                    view[key] = value;
                    view
                })
                .collect()
        })
        .collect()
}

/// Rows of the answers a bot offers; pressing one sends its text.
fn keyboard(rows: &[enums::KeyboardButtonRow]) -> Vec<Vec<String>> {
    rows.iter()
        .filter_map(|row| match row {
            enums::KeyboardButtonRow::KeyboardButtonRow(row) => Some(row),
            _ => None,
        })
        .map(|row| {
            row.buttons
                .iter()
                .filter_map(|b| match b {
                    enums::KeyboardButton::KeyboardButton(b) => Some(b.text.clone()),
                    _ => None,
                })
                .collect()
        })
        .collect()
}

/// Formatting as `{type, offset, length}`, counted in UTF-16 units like JavaScript strings.
fn entities(entities: &[enums::MessageEntity]) -> Vec<Value> {
    use enums::MessageEntity as E;
    entities
        .iter()
        .filter_map(|e| {
            let at = |kind: &str, offset: i32, length: i32| {
                json!({ "type": kind, "offset": offset, "length": length })
            };
            Some(match e {
                E::Bold(e) => at("bold", e.offset, e.length),
                E::Italic(e) => at("italic", e.offset, e.length),
                E::Underline(e) => at("underline", e.offset, e.length),
                E::Strike(e) => at("strike", e.offset, e.length),
                E::Spoiler(e) => at("spoiler", e.offset, e.length),
                E::Code(e) => at("code", e.offset, e.length),
                E::Pre(e) => at("pre", e.offset, e.length),
                E::Blockquote(e) => at("quote", e.offset, e.length),
                E::Url(e) => at("url", e.offset, e.length),
                E::Email(e) => at("email", e.offset, e.length),
                E::Phone(e) => at("phone", e.offset, e.length),
                E::Mention(e) => at("mention", e.offset, e.length),
                E::Hashtag(e) => at("tag", e.offset, e.length),
                E::Cashtag(e) => at("tag", e.offset, e.length),
                E::BotCommand(e) => at("command", e.offset, e.length),
                E::TextUrl(e) => {
                    let mut view = at("link", e.offset, e.length);
                    view["url"] = json!(e.url);
                    view
                }
                E::MentionName(e) => {
                    let mut view = at("user", e.offset, e.length);
                    view["user"] = json!(e.user_id);
                    view
                }
                _ => return None,
            })
        })
        .collect()
}
