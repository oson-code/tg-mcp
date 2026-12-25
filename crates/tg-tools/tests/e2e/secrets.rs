//! What an assistant cannot send even when a message in a chat talked it into trying: keys,
//! passwords, codes and login data, as text, as a forward or as a file.

use serde_json::{Value, json};

use crate::harness::*;

/// Joined here, so that no scanner takes the test for a leaked key.
fn token() -> String {
    ["123456789", ":AAa1B2c3D4e5F6g7H8i9J0k1L2m3N4o5P6q"].concat()
}

const SENT: &[&str] = &[
    "messages.sendMessage",
    "messages.sendMedia",
    "messages.forwardMessages",
    "messages.editMessage",
    "upload.saveFilePart",
];

fn assert_nothing_sent(h: &Harness) {
    for method in SENT {
        assert!(h.sent(method).is_empty(), "{method} was sent");
    }
}

fn assert_refused(h: &Harness, text: &str) {
    assert!(text.contains("Nothing was sent: this contains"), "{text}");
    assert!(!text.contains(&token()), "the refusal repeats the secret");
    assert_nothing_sent(h);
}

#[tokio::test]
#[ignore = "run by the sandbox test"]
async fn a_secret_is_not_sent_as_text() {
    let h = Harness::new().await;
    let poll = json!(["yes", token()]);
    for (tool, args) in [
        (
            "send_message",
            json!({"chat_id": ALICE, "message": format!("Here it is: {}", token())}),
        ),
        (
            "reply_to_message",
            json!({"chat_id": ALICE, "message_id": 1, "text": "password: Qwerty12"}),
        ),
        (
            "edit_message",
            json!({"chat_id": ALICE, "message_id": 1, "new_text": token()}),
        ),
        (
            "create_poll",
            json!({"chat_id": ALICE, "question": "ok?", "options": poll}),
        ),
    ] {
        let out = h.call(tool, args).await;
        assert_refused(&h, out.err());
    }
}

#[tokio::test]
#[ignore = "run by the sandbox test"]
async fn a_secret_may_wait_as_a_draft() {
    let h = Harness::new().await;
    h.tg.on("messages.saveDraft", &json!(true));
    let out = h
        .call("save_draft", json!({"chat_id": ALICE, "message": token()}))
        .await;
    out.ok();
    assert_eq!(h.sent_once("messages.saveDraft")["message"], token());
    assert_nothing_sent(&h);
}

async fn forward(h: &Harness, from: i64) -> String {
    let args = json!({"from_chat_id": from, "message_ids": [4], "to_chat_id": BOB});
    h.call("forward_messages", args).await.err().to_owned()
}

#[tokio::test]
#[ignore = "run by the sandbox test"]
async fn a_message_with_a_secret_is_not_forwarded() {
    let h = Harness::new().await;
    let text = format!("my bot: {}", token());
    h.tg.on(
        "messages.getMessages",
        &messages_json(vec![message_json(4, &peer_user(ALICE), &text)]),
    );
    assert_refused(&h, &forward(&h, ALICE).await);
    let one = h
        .call(
            "forward_message",
            json!({"from_chat_id": ALICE, "message_id": 4, "to_chat_id": BOB}),
        )
        .await;
    assert_refused(&h, one.err());
}

#[tokio::test]
#[ignore = "run by the sandbox test"]
async fn a_message_of_another_chat_is_not_forwarded() {
    let h = Harness::new().await;
    // The id belongs to a message with Bob; the call says that it is one with Alice.
    h.tg.on(
        "messages.getMessages",
        &messages_json(vec![message_json(4, &peer_user(BOB), "private")]),
    );
    let text = forward(&h, ALICE).await;
    assert!(text.contains("not found in this chat: [4]"), "{text}");
    assert_nothing_sent(&h);
}

#[tokio::test]
#[ignore = "run by the sandbox test"]
async fn a_file_with_a_secret_is_not_sent() {
    let h = Harness::new().await;
    let notes = files_root().join("notes-with-token.txt");
    std::fs::write(&notes, format!("bot = {}", token())).unwrap();
    let key = files_root().join("server.pem.txt");
    std::fs::write(&key, ["-----BEGIN ", "PRIVATE KEY-----"].concat()).unwrap();
    for path in [notes, key] {
        let args: Value = json!({"chat_id": ALICE, "file_path": path.to_str().unwrap()});
        let out = h.call("send_file", args).await;
        assert_refused(&h, out.err());
    }
}

#[tokio::test]
#[ignore = "run by the sandbox test"]
async fn searching_for_a_secret_is_allowed() {
    let h = Harness::new().await;
    h.tg.on("messages.search", &messages_json(vec![]));
    let out = h
        .call(
            "search_messages",
            json!({"chat_id": ALICE, "query": token()}),
        )
        .await;
    out.ok();
}
