//! The Messages tab, against a scripted Telegram.

use futures::StreamExt as _;
use std::time::Duration;

use super::*;

const PIECE: usize = 512 * 1024;
const TEAM: i64 = -1_000_000_000_200;
const NEWS: i64 = -1_000_000_000_100;

/// Requests of the tab with a body they accept, and what an unknown account gets.
pub(super) fn routes_of_the_tab() -> Vec<(Method, &'static str, Option<Value>, StatusCode)> {
    let list = [
        ("/api/tg/dialogs", json!({})),
        ("/api/tg/dialog", json!({})),
        ("/api/tg/history", json!({})),
        ("/api/tg/search", json!({ "query": "x" })),
        ("/api/tg/find", json!({ "query": "xx" })),
        ("/api/tg/resolve", json!({ "query": "xx" })),
        ("/api/tg/info", json!({})),
        ("/api/tg/send", json!({ "text": "x" })),
        ("/api/tg/send_media", json!({ "items": [] })),
        ("/api/tg/edit", json!({ "id": 1, "text": "x" })),
        ("/api/tg/delete", json!({ "ids": [1] })),
        ("/api/tg/forward", json!({ "ids": [1], "to": 5 })),
        ("/api/tg/read", json!({ "id": 1 })),
        ("/api/tg/pin", json!({ "id": 1, "on": true })),
        ("/api/tg/react", json!({ "id": 1, "emoji": "x" })),
        ("/api/tg/press", json!({ "id": 1, "data": "00" })),
        ("/api/tg/vote", json!({ "id": 1, "options": [] })),
        ("/api/tg/change", json!({ "what": "mute", "on": true })),
    ];
    let mut routes: Vec<_> = list
        .into_iter()
        .map(|(path, mut body)| {
            body["label"] = json!("nobody");
            body["chat"] = json!(88);
            (Method::POST, path, Some(body), StatusCode::CONFLICT)
        })
        .collect();
    routes.push((
        Method::POST,
        "/api/tg/upload",
        Some(json!({})),
        StatusCode::BAD_REQUEST,
    ));
    routes
}

fn people() -> Value {
    json!([
        me(),
        { "_": "user", "id": 89, "access_hash": 4, "first_name": "Bob",
          "photo": { "_": "userProfilePhoto", "photo_id": 900, "dc_id": 2 },
          "status": { "_": "userStatusOffline", "was_online": 1_700_000_000 } },
        { "_": "user", "id": 777_000, "access_hash": 9, "first_name": "Telegram", "verified": true },
    ])
}

fn chats() -> Value {
    json!([
        { "_": "channel", "id": 100, "access_hash": 1, "broadcast": true, "title": "News" },
        { "_": "channel", "id": 200, "access_hash": 2, "megagroup": true, "title": "Team",
          "participants_count": 12 },
        { "_": "chat", "id": 300, "title": "Old", "participants_count": 3,
          "migrated_to": { "_": "inputChannel", "channel_id": 200, "access_hash": 2 } },
    ])
}

fn text(id: i32, peer: &Value, from: Option<i64>, text: &str) -> Value {
    let mut m = json!({
        "_": "message", "id": id, "peer_id": peer, "date": 1_700_000_000 + id, "message": text,
    });
    if let Some(from) = from {
        m["from_id"] = json!({ "_": "peerUser", "user_id": from });
        m["out"] = json!(from == 77);
    }
    m
}

fn user(id: i64) -> Value {
    json!({ "_": "peerUser", "user_id": id })
}

fn channel(id: i64) -> Value {
    json!({ "_": "peerChannel", "channel_id": id })
}

fn found(messages: &Value) -> Value {
    json!({ "_": "messages.messages", "messages": messages, "topics": [],
            "chats": chats(), "users": people() })
}

fn line(peer: &Value, top: i32) -> Value {
    json!({ "_": "dialog", "peer": peer, "top_message": top, "read_outbox_max_id": 3,
            "unread_count": 2, "notify_settings": { "_": "peerNotifySettings" } })
}

fn dialogs() -> Value {
    let mut team = line(&channel(200), 8);
    team["pinned"] = json!(true);
    team["notify_settings"]["mute_until"] = json!(i32::MAX);
    json!({
        "_": "messages.dialogsSlice", "count": 90,
        "dialogs": [team, line(&user(89), 5), line(&user(777_000), 6),
                    line(&json!({ "_": "peerChat", "chat_id": 300 }), 1), line(&channel(100), 4)],
        "messages": [
            text(8, &channel(200), Some(89), "shall we\nstart?"),
            text(5, &user(89), Some(77), "**hello**"),
            text(6, &user(777_000), Some(777_000), "Login code: 12345"),
            text(4, &channel(100), None, "the news"),
        ],
        "chats": chats(), "users": people(),
    })
}

/// A page whose default account is logged in.
async fn page(tg: &MockTelegram) -> Page {
    let session = session();
    scripted(
        tg,
        "TELEGRAM_SESSION_STRING=@keychain\n",
        &[("TELEGRAM_SESSION_STRING", &session)],
    )
    .await
}

/// The same on a server; answers with the cookie of a browser that is signed in.
async fn served(tg: &MockTelegram) -> (Page, String) {
    let session = session();
    let file =
        format!("TELEGRAM_API_ID=5\nTELEGRAM_API_HASH={HASH}\nTELEGRAM_SESSION_STRING={session}\n");
    let page = Page::with(&Setup {
        file: Some(&file),
        telegram: Some(tg.clone()),
        hosted: Some(hosted),
        ..Setup::default()
    });
    let cookie = open_page(&page.app).await;
    (page, cookie)
}

async fn ask(page: &Page, cookie: &str, path: &str, body: Value) -> (StatusCode, Value) {
    let request = from_browser(&Method::POST, path, Some(cookie))
        .header("x-setup-token", "")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    send(&page.app, request).await
}

#[tokio::test]
async fn the_chat_list_shows_the_newest_messages() {
    let tg = telegram();
    tg.on("messages.getDialogs", &dialogs());
    let page = page(&tg).await;
    let (status, answer) = page.post("/api/tg/dialogs", json!({})).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let chats = answer["chats"].as_array().unwrap();
    let ids: Vec<i64> = chats.iter().map(|c| c["id"].as_i64().unwrap()).collect();
    // The group that became a supergroup has one line, not two.
    assert_eq!(ids, [TEAM, 89, 777_000, NEWS]);
    let [team, bob, codes, news] = chats.as_slice() else {
        panic!("{answer}");
    };
    assert_eq!(team["title"], "Team");
    assert_eq!(
        (&team["pinned"], &team["muted"]),
        (&json!(true), &json!(true))
    );
    assert_eq!(team["last"]["from"], "Bob");
    assert_eq!(team["last"]["text"], "shall we start?");
    assert_eq!((&team["unread"], &team["read_out"]), (&json!(2), &json!(3)));
    assert_eq!(bob["last"]["from"], "You");
    assert_eq!(bob["status"]["seen"], 1_700_000_000);
    assert_eq!((&bob["send"], &bob["muted"]), (&json!(true), &json!(false)));
    assert!(bob["photo"].as_str().unwrap().starts_with("/api/tg/file/"));
    // Only admins write in a channel.
    assert_eq!(news["send"], false);
    // On the own computer nothing is hidden.
    assert_eq!(codes["last"]["text"], "Login code: 12345");

    // The next page starts after the last chat and leaves out the pinned ones.
    let next = answer["next"].clone();
    assert_eq!(next["chat"], NEWS);
    page.post("/api/tg/dialogs", json!({ "after": next })).await;
    let asked = tg.sent("messages.getDialogs");
    assert_eq!(asked[1]["exclude_pinned"], true);
    assert_eq!(asked[1]["offset_id"], 4);
    assert_eq!(asked[1]["offset_peer"]["channel_id"], 100);
}

#[tokio::test]
async fn a_server_does_not_show_login_codes() {
    let tg = telegram();
    tg.on("messages.getDialogs", &dialogs());
    tg.on(
        "messages.searchGlobal",
        &found(&json!([
            text(6, &user(777_000), Some(777_000), "Login code: 12345"),
            text(5, &user(89), Some(89), "a code of my own"),
        ])),
    );
    let (page, cookie) = served(&tg).await;
    let (_, answer) = ask(&page, &cookie, "/api/tg/dialogs", json!({})).await;
    let codes = &answer["chats"][2];
    assert_eq!(
        (&codes["id"], &codes["locked"]),
        (&json!(777_000), &json!(true))
    );
    assert_eq!(
        (&codes["last"], &codes["send"]),
        (&Value::Null, &json!(false))
    );
    let (_, found) = ask(&page, &cookie, "/api/tg/search", json!({ "query": "code" })).await;
    assert_eq!(found["results"].as_array().unwrap().len(), 1, "{found}");
    assert!(!format!("{answer}{found}").contains("12345"));
    // Nothing else reaches the chat either.
    tg.clear_requests();
    for (_, path, body, _) in routes_of_the_tab() {
        let mut body = body.unwrap();
        if body.get("chat").is_none()
            || matches!(path, "/api/tg/find" | "/api/tg/resolve" | "/api/tg/dialogs")
        {
            continue;
        }
        body["label"] = json!("");
        body["chat"] = json!(777_000);
        let (status, answer) = ask(&page, &cookie, path, body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{path}");
        assert!(error(&answer).contains("Login codes"), "{path}: {answer}");
    }
    assert_eq!(tg.names(), Vec::<String>::new());
}

#[tokio::test]
async fn a_chat_shows_formatting_replies_and_events() {
    let tg = telegram();
    tg.on("messages.getDialogs", &dialogs());
    let mut answer = text(9, &channel(200), Some(77), "yes, see link");
    answer["reply_to"] = json!({ "_": "messageReplyHeader", "reply_to_msg_id": 2 });
    answer["entities"] = json!([
        { "_": "messageEntityBold", "offset": 0, "length": 3 },
        { "_": "messageEntityTextUrl", "offset": 9, "length": 4, "url": "https://example.com/" },
    ]);
    answer["edit_date"] = json!(1_700_000_100);
    answer["reactions"] = json!({ "_": "messageReactions", "results": [
        { "_": "reactionCount", "chosen_order": 0, "count": 3,
          "reaction": { "_": "reactionEmoji", "emoticon": "👍" } },
    ] });
    answer["reply_markup"] = json!({ "_": "replyInlineMarkup", "rows": [
        { "_": "keyboardInlineButtonRow", "buttons": [
            { "_": "keyboardInlineButton", "text": "Yes",
              "type": { "_": "inlineButtonTypeCallback", "data": "ok" } },
            { "_": "keyboardInlineButton", "text": "Site",
              "type": { "_": "inlineButtonTypeUrl", "url": "https://example.com" } },
        ] },
    ] });
    let joined = json!({
        "_": "messageService", "id": 7, "peer_id": channel(200), "date": 1_700_000_007,
        "from_id": user(89), "action": { "_": "messageActionChatAddUser", "users": [89] },
    });
    tg.on("messages.getHistory", &found(&json!([answer, joined])));
    tg.on(
        "channels.getMessages",
        &found(&json!([text(2, &channel(200), Some(89), "shall we?")])),
    );
    let page = page(&tg).await;
    page.post("/api/tg/dialogs", json!({})).await;
    let (status, shown) = page.post("/api/tg/history", json!({ "chat": TEAM })).await;
    assert_eq!(status, StatusCode::OK, "{shown}");
    let first = &shown["messages"][0];
    assert_eq!(first["from"]["name"], "Ann Lee");
    assert_eq!(
        first["reply"],
        json!({ "id": 2, "text": "shall we?", "name": "Bob" })
    );
    assert_eq!(
        first["entities"],
        json!([
            { "type": "bold", "offset": 0, "length": 3 },
            { "type": "link", "offset": 9, "length": 4, "url": "https://example.com/" },
        ])
    );
    assert_eq!(first["edited"], true);
    assert_eq!(
        first["reactions"],
        json!([{ "emoji": "👍", "count": 3, "mine": true }])
    );
    assert_eq!(
        first["buttons"],
        json!([[{ "text": "Yes", "data": "6f6b" }, { "text": "Site", "url": "https://example.com" }]])
    );
    assert_eq!(shown["messages"][1]["service"], "Bob joined");
    assert_eq!(shown["more"], false);

    // Newer messages and the ones around a message.
    for (way, offset) in [("older", 0), ("newer", -40), ("around", -20)] {
        page.post(
            "/api/tg/history",
            json!({ "chat": TEAM, "way": way, "id": 50 }),
        )
        .await;
        let asked = tg.sent("messages.getHistory").pop().unwrap();
        assert_eq!(asked["offset_id"], 50);
        assert_eq!(asked["add_offset"].as_i64().unwrap_or(0), offset, "{way}");
    }
}

#[tokio::test]
async fn a_new_connection_learns_the_chat_from_its_hash() {
    let tg = telegram();
    tg.on(
        "channels.getChannels",
        &json!({ "_": "messages.chats", "chats": [chats()[1]] }),
    );
    tg.on("messages.getHistory", &found(&json!([])));
    let page = page(&tg).await;
    // The list was loaded before the page let go of its connection.
    let body = json!({ "chat": TEAM, "hash": "2" });
    let (status, answer) = page.post("/api/tg/history", body).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let asked = tg.sent_once("channels.getChannels");
    assert_eq!(asked["id"][0]["access_hash"], 2);
    let asked = tg.sent_once("messages.getHistory");
    assert_eq!(asked["peer"]["access_hash"], 2);
}

#[tokio::test]
async fn writing_goes_to_telegram_as_typed() {
    let tg = telegram();
    tg.on("messages.getDialogs", &dialogs());
    let done = json!({ "_": "messages.affectedMessages", "pts": 1, "pts_count": 1 });
    let updates = json!({ "_": "updates", "updates": [], "users": [], "chats": [], "date": 1 });
    tg.on(
        "messages.sendMessage",
        &json!({ "_": "updateShortSentMessage", "out": true, "id": 31, "pts": 1, "pts_count": 1,
                 "date": 1_700_000_031 }),
    );
    tg.on("messages.deleteMessages", &done);
    tg.on(
        "messages.getMessages",
        &found(&json!([text(31, &user(89), Some(77), "hi there")])),
    );
    tg.on("messages.readHistory", &done);
    tg.on("messages.sendReaction", &updates);
    tg.fail("messages.editMessage", 400, "MESSAGE_NOT_MODIFIED");
    tg.on_fn("account.updateNotifySettings", |_| {
        Reply::Ok(0x9972_75b5_u32.to_le_bytes().to_vec())
    });
    let page = page(&tg).await;
    page.post("/api/tg/dialogs", json!({})).await;
    let (status, sent) = page
        .post(
            "/api/tg/send",
            json!({ "chat": 89, "text": " **hi** there ", "reply_to": 5 }),
        )
        .await;
    assert_eq!(
        (status, &sent["id"]),
        (StatusCode::OK, &json!(31)),
        "{sent}"
    );
    let asked = tg.sent_once("messages.sendMessage");
    assert_eq!(asked["message"], "hi there");
    assert_eq!(asked["entities"][0]["_"], "messageEntityBold");
    assert_eq!(asked["reply_to"]["reply_to_msg_id"], 5);
    let (status, answer) = page
        .post("/api/tg/send", json!({ "chat": 89, "text": "  " }))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");

    for (path, body) in [
        // Nothing to change is not an error.
        ("edit", json!({ "id": 31, "text": "hi there" })),
        ("delete", json!({ "ids": [31], "everyone": true })),
        ("read", json!({ "id": 5 })),
        ("react", json!({ "id": 5, "emoji": "👍" })),
        ("change", json!({ "what": "mute", "on": true })),
    ] {
        let mut body = body;
        body["chat"] = json!(89);
        let (status, answer) = page.post(&format!("/api/tg/{path}"), body).await;
        assert_eq!(status, StatusCode::OK, "{path}: {answer}");
    }
    assert_eq!(tg.sent_once("messages.deleteMessages")["revoke"], true);
    assert_eq!(tg.sent_once("messages.readHistory")["max_id"], 5);
    let asked = tg.sent_once("account.updateNotifySettings");
    assert_eq!(asked["settings"]["mute_until"], i32::MAX);

    // A refusal is told in words, a limit with its own status.
    tg.fail("messages.sendMessage", 403, "CHAT_WRITE_FORBIDDEN");
    let body = json!({ "chat": 89, "text": "hi" });
    let (_, answer) = page.post("/api/tg/send", body.clone()).await;
    assert_eq!(error(&answer), "You cannot write in this chat.");
    tg.fail("messages.sendMessage", 420, "FLOOD_WAIT_5000");
    let (status, answer) = page.post("/api/tg/send", body).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{answer}");
}

// ---------------------------------------------------------------------------------------------
// Files

fn document(size: usize, mime: &str, name: &str) -> Value {
    json!({
        "_": "messageMediaDocument",
        "document": {
            "_": "document", "id": 700, "access_hash": 701, "file_reference": "old", "date": 1,
            "mime_type": mime, "size": size, "dc_id": 2,
            "attributes": [{ "_": "documentAttributeFilename", "file_name": name }],
        },
    })
}

fn with_media(id: i32, media: &Value) -> Value {
    let mut m = text(id, &user(89), Some(89), "");
    m["media"] = media.clone();
    m
}

/// The bytes of the test file: every one tells its place.
fn bytes_at(from: usize, to: usize) -> Vec<u8> {
    (b'a'..=b'w')
        .cycle()
        .skip(from % 23)
        .take(to - from)
        .collect()
}

/// Answers `upload.getFile` from a file of `size` bytes.
fn give_file(tg: &MockTelegram, size: usize) {
    tg.on_fn("upload.getFile", move |request| {
        let number = |key: &str| {
            let n = request.params[key].as_u64().unwrap_or(0);
            usize::try_from(n).unwrap()
        };
        let (from, limit) = (number("offset"), number("limit"));
        let bytes = bytes_at(from.min(size), (from + limit).min(size));
        Reply::tl(&json!({
            "_": "upload.file", "type": { "_": "storage.fileUnknown" }, "mtime": 1,
            "bytes": String::from_utf8(bytes).unwrap(),
        }))
    });
}

struct Got {
    status: StatusCode,
    headers: axum::http::HeaderMap,
    body: Vec<u8>,
}

impl Got {
    fn header(&self, name: &str) -> &str {
        self.headers.get(name).map_or("", |v| v.to_str().unwrap())
    }
}

/// Follows a link the way an image or a download does: without the token.
async fn fetch(page: &Page, link: &str, range: Option<&str>) -> Got {
    let mut request = Request::builder().uri(link).header(header::HOST, HOST);
    if let Some(range) = range {
        request = request.header(header::RANGE, range);
    }
    let request = request.body(Body::empty()).unwrap();
    let response = routes(Arc::clone(&page.app))
        .oneshot(request)
        .await
        .unwrap();
    let (parts, body) = response.into_parts();
    Got {
        status: parts.status,
        headers: parts.headers,
        body: axum::body::to_bytes(body, usize::MAX)
            .await
            .unwrap()
            .to_vec(),
    }
}

/// The media of the only message of the chat with Bob.
async fn media_in_chat(page: &Page, tg: &MockTelegram, media: &Value) -> Value {
    tg.on("messages.getDialogs", &dialogs());
    tg.on(
        "messages.getHistory",
        &found(&json!([with_media(12, media)])),
    );
    page.post("/api/tg/dialogs", json!({})).await;
    let (status, shown) = page.post("/api/tg/history", json!({ "chat": 89 })).await;
    assert_eq!(status, StatusCode::OK, "{shown}");
    shown["messages"][0]["media"].clone()
}

#[tokio::test]
async fn a_large_file_is_passed_through_in_pieces() {
    let size = 3 * PIECE + 1234;
    let tg = telegram();
    give_file(&tg, size);
    let page = page(&tg).await;
    let media = media_in_chat(&page, &tg, &document(size, "video/mp4", "trip.mp4")).await;
    assert_eq!(
        (&media["name"], &media["size"]),
        (&json!("trip.mp4"), &json!(size))
    );
    let link = media["src"].as_str().unwrap().to_owned();

    let all = fetch(&page, &link, None).await;
    assert_eq!(all.status, StatusCode::OK);
    assert_eq!(all.body, bytes_at(0, size));
    assert_eq!(all.header("content-type"), "video/mp4");
    assert_eq!(all.header("content-length"), size.to_string());
    assert_eq!(all.header("accept-ranges"), "bytes");

    // A video player asks for the part it needs, and only the pieces around it are loaded.
    tg.clear_requests();
    let (from, to) = (PIECE + 10, 2 * PIECE + 5);
    let part = fetch(&page, &link, Some(&format!("bytes={from}-{to}"))).await;
    assert_eq!(part.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(
        part.header("content-range"),
        format!("bytes {from}-{to}/{size}")
    );
    assert_eq!(part.body, bytes_at(from, to + 1));
    let mut offsets: Vec<u64> = tg
        .sent("upload.getFile")
        .iter()
        .map(|r| r["offset"].as_u64().unwrap())
        .collect();
    offsets.sort_unstable();
    assert_eq!(offsets, [PIECE as u64, 2 * PIECE as u64]);
    let beyond = fetch(&page, &link, Some(&format!("bytes={size}-"))).await;
    assert_eq!(beyond.status, StatusCode::RANGE_NOT_SATISFIABLE);

    let saved = fetch(&page, &format!("{link}?download=1"), Some("bytes=0-9")).await;
    assert_eq!(saved.header("content-type"), "application/octet-stream");
    assert_eq!(
        saved.header("content-disposition"),
        "attachment; filename*=UTF-8''trip.mp4"
    );
}

#[tokio::test]
async fn a_file_that_could_run_in_the_page_is_only_downloaded() {
    for (mime, name) in [
        ("text/html", "x.html"),
        ("image/svg+xml", "x.svg"),
        ("application/pdf", "x.pdf"),
    ] {
        let tg = telegram();
        give_file(&tg, 100);
        let page = page(&tg).await;
        let media = media_in_chat(&page, &tg, &document(100, mime, name)).await;
        let got = fetch(&page, media["src"].as_str().unwrap(), None).await;
        assert_eq!(got.status, StatusCode::OK);
        assert_eq!(got.body, bytes_at(0, 100));
        assert_eq!(
            got.header("content-type"),
            "application/octet-stream",
            "{mime}"
        );
        assert!(got.header("content-disposition").starts_with("attachment;"));
        assert_eq!(got.header("x-content-type-options"), "nosniff");
        let policy = got.header("content-security-policy");
        assert!(
            policy.contains("sandbox") && policy.contains("default-src 'none'"),
            "{policy}"
        );
    }
}

#[tokio::test]
async fn an_old_file_is_asked_for_again() {
    let tg = telegram();
    let page = page(&tg).await;
    let media = media_in_chat(&page, &tg, &document(100, "application/zip", "a.zip")).await;
    let mut fresh = document(100, "application/zip", "a.zip");
    fresh["document"]["file_reference"] = json!("new");
    tg.on(
        "messages.getMessages",
        &found(&json!([with_media(12, &fresh)])),
    );
    give_file(&tg, 100);
    tg.once_fn("upload.getFile", |_| {
        Reply::error(400, "FILE_REFERENCE_EXPIRED")
    });
    let got = fetch(&page, media["src"].as_str().unwrap(), None).await;
    assert_eq!((got.status, got.body.len()), (StatusCode::OK, 100));
    let asked = tg.sent("upload.getFile");
    assert_eq!(asked[0]["location"]["file_reference"], hex::encode("old"));
    assert_eq!(asked[1]["location"]["file_reference"], hex::encode("new"));
}

#[tokio::test]
async fn pictures_are_loaded_once() {
    let photo = json!({
        "_": "messageMediaPhoto",
        "photo": {
            "_": "photo", "id": 600, "access_hash": 601, "file_reference": "f", "date": 1, "dc_id": 2,
            "sizes": [
                { "_": "photoStrippedSize", "type": "i", "bytes": "x" },
                { "_": "photoSize", "type": "m", "w": 320, "h": 200, "size": 50 },
                { "_": "photoSize", "type": "x", "w": 800, "h": 500, "size": 100 },
                { "_": "photoSizeProgressive", "type": "y", "w": 1280, "h": 800, "sizes": [9, 100] },
            ],
        },
    });
    let tg = telegram();
    give_file(&tg, 100);
    let page = page(&tg).await;
    let media = media_in_chat(&page, &tg, &photo).await;
    assert_eq!((&media["w"], &media["h"]), (&json!(1280), &json!(800)));
    for link in [&media["src"], &media["full"], &media["src"]] {
        let got = fetch(&page, link.as_str().unwrap(), None).await;
        assert_eq!((got.status, got.body.len()), (StatusCode::OK, 100));
        assert_eq!(got.header("content-type"), "image/jpeg");
    }
    let asked = tg.sent("upload.getFile");
    let sizes: Vec<&Value> = asked.iter().map(|r| &r["location"]["thumb_size"]).collect();
    assert_eq!(sizes, ["x", "y"]);

    // The picture of a person.
    let (_, list) = page.post("/api/tg/dialogs", json!({})).await;
    let got = fetch(&page, list["chats"][1]["photo"].as_str().unwrap(), None).await;
    assert_eq!(got.status, StatusCode::OK);
    let asked = tg.sent("upload.getFile").pop().unwrap();
    assert_eq!(asked["location"]["_"], "inputPeerPhotoFileLocation");
    assert_eq!(asked["location"]["photo_id"], 900);
}

#[tokio::test]
async fn a_link_works_only_as_it_was_given() {
    let tg = telegram();
    give_file(&tg, 100);
    let (page, cookie) = served(&tg).await;
    tg.on("messages.getDialogs", &dialogs());
    let media = document(100, "application/zip", "a.zip");
    tg.on(
        "messages.getHistory",
        &found(&json!([with_media(12, &media)])),
    );
    ask(&page, &cookie, "/api/tg/dialogs", json!({})).await;
    let (_, shown) = ask(&page, &cookie, "/api/tg/history", json!({ "chat": 89 })).await;
    let link = shown["messages"][0]["media"]["src"].as_str().unwrap();
    tg.clear_requests();
    let get = |link: &str, cookie: Option<&str>| {
        let request = from_browser(&Method::GET, link, cookie)
            .body(Body::empty())
            .unwrap();
        let app = Arc::clone(&page.app);
        async move { routes(app).oneshot(request).await.unwrap().status() }
    };
    // Without the passcode, and with a changed link.
    assert_eq!(get(link, None).await, StatusCode::UNAUTHORIZED);
    let (head, tail) = link.split_at("/api/tg/file/".len() + 5);
    let other = if tail.starts_with('A') { "B" } else { "A" };
    let forged = format!("{head}{other}{}", tail.get(1..).unwrap());
    assert_eq!(get(&forged, Some(&cookie)).await, StatusCode::NOT_FOUND);
    assert_eq!(tg.names(), Vec::<String>::new());
    assert_eq!(get(link, Some(&cookie)).await, StatusCode::OK);
}

/// Uploads `bytes` and returns the id to send them by.
async fn upload(page: &Page, name: &str, mime: &str, bytes: Vec<u8>) -> (StatusCode, Value) {
    let query = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("name", name)
        .append_pair("mime", mime)
        .finish();
    let request = Request::builder()
        .method(Method::POST)
        .uri(format!("/api/tg/upload?{query}"))
        .header(header::HOST, HOST)
        .header("x-setup-token", TOKEN)
        .header(header::CONTENT_LENGTH, bytes.len())
        .body(Body::from(bytes))
        .unwrap();
    send(&page.app, request).await
}

fn taken(tg: &MockTelegram) {
    for method in ["upload.saveFilePart", "upload.saveBigFilePart"] {
        tg.on_fn(method, |_| {
            Reply::Ok(0x9972_75b5_u32.to_le_bytes().to_vec())
        });
    }
    tg.on("messages.getDialogs", &dialogs());
    let updates = json!({ "_": "updates", "updates": [], "users": [], "chats": [], "date": 1 });
    tg.on("messages.sendMedia", &updates);
    tg.on("messages.sendMultiMedia", &updates);
}

#[tokio::test]
async fn uploads_reach_telegram_in_pieces() {
    let tg = telegram();
    taken(&tg);
    let page = page(&tg).await;
    page.post("/api/tg/dialogs", json!({})).await;
    let size = 21 * PIECE + 7;
    let (status, up) = upload(
        &page,
        "../notes ü.pdf",
        "application/pdf",
        bytes_at(0, size),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{up}");
    let mut parts = tg.sent("upload.saveBigFilePart");
    parts.sort_by_key(|p| p["file_part"].as_i64().unwrap());
    assert_eq!(parts.len(), 22);
    let sent: String = parts.iter().map(|p| p["bytes"].as_str().unwrap()).collect();
    assert!(
        sent == hex::encode(bytes_at(0, size)),
        "the file changed on the way"
    );
    assert!(parts.iter().all(|p| p["file_total_parts"] == 22));

    let body = json!({
        "chat": 89, "text": "see *this*", "items": [{ "upload": up["id"], "as": "file" }],
    });
    let (status, answer) = page.post("/api/tg/send_media", body.clone()).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let asked = tg.sent_once("messages.sendMedia");
    assert_eq!(asked["media"]["_"], "inputMediaUploadedDocument");
    assert_eq!(asked["media"]["mime_type"], "application/pdf");
    assert_eq!(asked["media"]["file"]["parts"], 22);
    assert_eq!(asked["media"]["attributes"][0]["file_name"], "notes ü.pdf");
    // What was sent is not sent twice.
    let (status, _) = page.post("/api/tg/send_media", body).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(tg.sent("messages.sendMedia").len(), 1);
    let unknown = json!({ "chat": 89, "items": [{ "upload": "none", "as": "file" }] });
    let (status, _) = page.post("/api/tg/send_media", unknown).await;
    assert_eq!(status, StatusCode::CONFLICT);

    let (status, answer) = upload(&page, "empty", "", Vec::new()).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");
}

#[tokio::test]
async fn pictures_go_out_as_an_album_and_files_on_their_own() {
    let tg = telegram();
    taken(&tg);
    tg.on(
        "messages.uploadMedia",
        &json!({ "_": "messageMediaPhoto", "photo": {
            "_": "photo", "id": 1, "access_hash": 2, "file_reference": "f", "date": 1,
            "sizes": [], "dc_id": 2 } }),
    );
    let page = page(&tg).await;
    page.post("/api/tg/dialogs", json!({})).await;
    let mut items = Vec::new();
    for (name, kind) in [("a.jpg", "photo"), ("b.zip", "file"), ("c.jpg", "photo")] {
        let (_, up) = upload(&page, name, "image/jpeg", bytes_at(0, 10)).await;
        items.push(json!({ "upload": up["id"], "as": kind }));
    }
    assert_eq!(tg.sent("upload.saveFilePart").len(), 3);
    let body = json!({ "chat": 89, "text": "**look**", "items": items });
    let (status, answer) = page.post("/api/tg/send_media", body).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let album = tg.sent_once("messages.sendMultiMedia");
    let album = album["multi_media"].as_array().unwrap();
    assert_eq!(album.len(), 2);
    assert_eq!(album[0]["message"], "look");
    assert_eq!(album[1]["message"], "");
    let alone = tg.sent_once("messages.sendMedia");
    assert_eq!(alone["media"]["attributes"][0]["file_name"], "b.zip");
    assert_eq!(alone["message"], "");
}

/// Reads the first `frames` parts of a file and keeps the answer open, as a paused video does.
async fn paused(page: &Page, link: &str, frames: usize) -> axum::body::BodyDataStream {
    let request = Request::builder()
        .uri(link)
        .header(header::HOST, HOST)
        .body(Body::empty())
        .unwrap();
    let app = Arc::clone(&page.app);
    let response = routes(app).oneshot(request).await.unwrap();
    let mut body = response.into_body().into_data_stream();
    for _ in 0..frames {
        body.next().await.unwrap().unwrap();
    }
    body
}

#[tokio::test]
async fn paused_downloads_do_not_hold_up_others() {
    let size = 20 * PIECE;
    let tg = telegram();
    give_file(&tg, size);
    let page = page(&tg).await;
    let media = media_in_chat(&page, &tg, &document(size, "video/mp4", "trip.mp4")).await;
    let link = media["src"].as_str().unwrap().to_owned();
    let mut open = Vec::new();
    for _ in 0..8 {
        open.push(paused(&page, &link, 2).await);
    }
    let other = fetch(&page, &link, Some("bytes=0-9"));
    let other = tokio::time::timeout(Duration::from_secs(5), other).await;
    assert_eq!(other.unwrap().body, bytes_at(0, 10));
    drop(open);
}

#[tokio::test]
async fn an_id_of_another_chat_is_not_accepted() {
    let tg = telegram();
    tg.on("messages.getDialogs", &dialogs());
    // Telegram finds messages of people by their id alone.
    tg.on(
        "messages.getMessages",
        &found(&json!([text(
            6,
            &user(777_000),
            Some(777_000),
            "Login code: 12345"
        )])),
    );
    let (page, cookie) = served(&tg).await;
    let (_, list) = ask(&page, &cookie, "/api/tg/dialogs", json!({})).await;
    assert_eq!(list["chats"][2]["top"], Value::Null, "{list}");
    for (path, body) in [
        ("forward", json!({ "chat": 89, "ids": [6], "to": 77 })),
        (
            "delete",
            json!({ "chat": 89, "ids": [6], "everyone": true }),
        ),
    ] {
        let (status, answer) = ask(&page, &cookie, &format!("/api/tg/{path}"), body).await;
        assert_eq!(status, StatusCode::CONFLICT, "{path}: {answer}");
    }
    // An answer to that message does not quote it.
    let mut reply = text(12, &user(89), Some(77), "yes");
    reply["reply_to"] = json!({ "_": "messageReplyHeader", "reply_to_msg_id": 6 });
    tg.on("messages.getHistory", &found(&json!([reply])));
    let (_, shown) = ask(&page, &cookie, "/api/tg/history", json!({ "chat": 89 })).await;
    assert!(!shown.to_string().contains("12345"), "{shown}");
    for method in ["messages.forwardMessages", "messages.deleteMessages"] {
        assert_eq!(tg.sent(method), Vec::<Value>::new());
    }
}

#[tokio::test]
async fn a_message_goes_to_the_person_and_not_to_a_channel_with_the_same_number() {
    let tg = telegram();
    let mut all = dialogs();
    let twin = json!({ "_": "channel", "id": 89, "access_hash": 5, "broadcast": true,
                       "title": "Twin" });
    all["chats"].as_array_mut().unwrap().push(twin);
    tg.on("messages.getDialogs", &all);
    tg.on(
        "messages.sendMessage",
        &json!({ "_": "updateShortSentMessage", "out": true, "id": 31, "pts": 1, "pts_count": 1,
                 "date": 1_700_000_031 }),
    );
    let page = page(&tg).await;
    page.post("/api/tg/dialogs", json!({})).await;
    let body = json!({ "chat": 89, "text": "hi", "key": 1234 });
    let (status, answer) = page.post("/api/tg/send", body.clone()).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let asked = tg.sent_once("messages.sendMessage");
    assert_eq!(asked["peer"]["_"], "inputPeerUser");
    assert_eq!(asked["peer"]["user_id"], 89);
    assert_eq!(asked["random_id"], 1234);

    // The answer to the first try was lost: Telegram has the message already.
    tg.fail("messages.sendMessage", 500, "RANDOM_ID_DUPLICATE");
    let (status, answer) = page.post("/api/tg/send", body).await;
    assert_eq!((status, &answer["id"]), (StatusCode::OK, &Value::Null));
}

#[tokio::test]
async fn sending_again_leaves_out_the_files_that_arrived() {
    let tg = telegram();
    taken(&tg);
    let page = page(&tg).await;
    page.post("/api/tg/dialogs", json!({})).await;
    let mut items = Vec::new();
    for (name, kind) in [("a.jpg", "photo"), ("b.zip", "file")] {
        let (_, up) = upload(&page, name, "image/jpeg", bytes_at(0, 10)).await;
        items.push(json!({ "upload": up["id"], "as": kind }));
    }
    let updates = json!({ "_": "updates", "updates": [], "users": [], "chats": [], "date": 1 });
    let tries = std::sync::atomic::AtomicUsize::new(0);
    tg.on_fn("messages.sendMedia", move |_| {
        // The picture arrives, then the file is refused once.
        match tries.fetch_add(1, std::sync::atomic::Ordering::Relaxed) {
            1 => Reply::error(400, "CHAT_SEND_DOCS_FORBIDDEN"),
            _ => Reply::tl(&updates),
        }
    });
    let body = json!({ "chat": 89, "text": "look", "items": items });
    let (status, answer) = page.post("/api/tg/send_media", body.clone()).await;
    assert_ne!(status, StatusCode::OK);
    assert!(
        error(&answer).ends_with("1 of 2 files were sent. Send again for the rest."),
        "{answer}"
    );
    tg.clear_requests();
    let (status, answer) = page.post("/api/tg/send_media", body).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let rest = tg.sent_once("messages.sendMedia");
    assert_eq!(rest["media"]["attributes"][0]["file_name"], "b.zip");
    assert_eq!(rest["message"], "");
}

#[tokio::test]
async fn editing_starts_from_the_formatting_of_the_message() {
    let tg = telegram();
    tg.on("messages.getDialogs", &dialogs());
    let formatted = |id: i32, body: &str, entities: Value| {
        let mut m = text(id, &user(89), Some(77), body);
        m["entities"] = entities;
        m
    };
    let bold = json!({ "_": "messageEntityBold", "offset": 0, "length": 2 });
    let under = json!({ "_": "messageEntityUnderline", "offset": 0, "length": 2 });
    let mention = json!({ "_": "messageEntityMention", "offset": 3, "length": 4 });
    tg.on(
        "messages.getHistory",
        &found(&json!([
            formatted(5, "hi there", json!([under])),
            formatted(4, "call __init__ first", json!([])),
            formatted(3, "hi there", json!([bold])),
            formatted(2, "hi @bob", json!([mention])),
            text(1, &user(89), Some(89), "**theirs**"),
        ])),
    );
    tg.on(
        "messages.editMessage",
        &json!({ "_": "updates", "updates": [], "users": [], "chats": [], "date": 1 }),
    );
    let page = page(&tg).await;
    page.post("/api/tg/dialogs", json!({})).await;
    let (_, shown) = page.post("/api/tg/history", json!({ "chat": 89 })).await;
    let edit = |id: i32| {
        let all = shown["messages"].as_array().unwrap();
        all.iter().find(|m| m["id"] == id).unwrap()["edit"].clone()
    };
    assert_eq!(edit(5), json!({ "text": "hi there", "loses": true }));
    assert_eq!(
        edit(4),
        json!({ "text": "call __init__ first", "plain": true })
    );
    assert_eq!(edit(3), json!({ "text": "**hi** there", "loses": false }));
    assert_eq!((edit(2), edit(1)), (Value::Null, Value::Null));

    let body = json!({ "chat": 89, "id": 4, "text": "call __init__ last", "plain": true });
    page.post("/api/tg/edit", body).await;
    let asked = tg.sent_once("messages.editMessage");
    assert_eq!(asked["message"], "call __init__ last");
}

#[tokio::test]
async fn a_message_with_a_new_file_does_not_show_the_old_one() {
    let tg = telegram();
    give_file(&tg, 100);
    let page = page(&tg).await;
    let old = media_in_chat(&page, &tg, &document(100, "application/zip", "a.zip")).await;
    let mut newer = document(100, "application/zip", "a.zip");
    newer["document"]["id"] = json!(4242);
    tg.on(
        "messages.getMessages",
        &found(&json!([with_media(12, &newer)])),
    );
    let new = media_in_chat(&page, &tg, &newer).await;
    assert_ne!(old["src"], new["src"]);
    let got = fetch(&page, new["src"].as_str().unwrap(), None).await;
    assert_eq!(got.status, StatusCode::OK);
    let asked = tg.sent_once("upload.getFile");
    assert_eq!(asked["location"]["id"], 4242);
    let got = fetch(&page, old["src"].as_str().unwrap(), None).await;
    assert_eq!(got.status, StatusCode::NOT_FOUND);
}
