//! Files of the Messages tab: pictures, videos and documents of messages, and uploads.
//!
//! A page cannot add the setup token to the request of an `<img>` or a download, so every file
//! has a link of its own, signed with a key that exists only in this process. A link names a
//! message, not a file of this computer, and on a server it works only in a browser that is
//! signed in. Files are passed through in pieces and never stored on disk.
//!
//! Anyone can send a file, so only pictures, video and sound are shown in the page. Everything
//! else, such as HTML or SVG, is handed out as a download that no browser runs.

use std::collections::HashMap;
use std::hash::Hash;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use axum::Json;
use axum::body::{Body, Bytes};
use axum::extract::{Path as UrlPath, RawQuery, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use futures::StreamExt as _;
use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::Sha256;
use tg_client::{Error, ResolveError};
use tl_api::{enums, functions, types};
use tokio::sync::{Semaphore, SemaphorePermit};

use super::view::{Info, size_of};
use super::{Reply, exact, peer_of, refused};
use crate::web::{App, Failure, chat_client};
use crate::{TgClient, text};

/// Files travel in pieces of this size: the largest Telegram sends or takes.
pub(super) const PIECE: usize = 512 * 1024;
/// Pieces of one file asked for ahead of the browser.
const AHEAD: usize = 3;
/// Pieces on the way at once, for all files together.
const AT_ONCE: usize = 8;
/// Pictures up to this size are kept in memory for the next time they are shown.
const SMALL: u64 = 2 * 1024 * 1024;
/// Memory for those pictures.
const KEPT_BYTES: usize = 48 * 1024 * 1024;
const KEPT_PICTURES: usize = 1_000;
/// Messages whose media is remembered, so showing a picture does not ask for its message.
const KEPT_MEDIA: usize = 2_000;
/// Telegram takes at most this many pieces of a file.
const MAX_PIECES: u64 = 4_000;
/// Files up to this size are sent with the request for small files.
const SMALL_UPLOAD: u64 = 10 * 1024 * 1024;
/// Uploaded files wait this long to be sent.
const UPLOAD_LIFE: Duration = Duration::from_hours(1);
const MAX_UPLOADS: usize = 100;

type HmacSha256 = Hmac<Sha256>;

/// What a link stands for: account, chat, its access hash, message and part of the message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Source(String, i64, Option<String>, i32, String);

/// A map that forgets what was not used for the longest time.
struct Recent<K, V> {
    items: HashMap<K, (u64, V)>,
    clock: u64,
    most: usize,
}

impl<K: Hash + Eq + Clone, V: Clone> Recent<K, V> {
    fn new(most: usize) -> Self {
        Self {
            items: HashMap::new(),
            clock: 0,
            most,
        }
    }

    fn get(&mut self, key: &K) -> Option<V> {
        self.clock += 1;
        let clock = self.clock;
        let (used, value) = self.items.get_mut(key)?;
        *used = clock;
        Some(value.clone())
    }

    fn put(&mut self, key: K, value: V) {
        self.clock += 1;
        self.items.insert(key, (self.clock, value));
        while self.items.len() > self.most && self.drop_oldest().is_some() {}
    }

    fn drop_oldest(&mut self) -> Option<V> {
        let oldest = self.items.iter().min_by_key(|(_, (used, _))| *used);
        let key = oldest.map(|(key, _)| key.clone())?;
        self.items.remove(&key).map(|(_, value)| value)
    }
}

struct Pictures {
    recent: Recent<String, (Bytes, &'static str)>,
    bytes: usize,
}

/// A file that was uploaded and not sent yet.
#[derive(Clone)]
pub(super) struct Uploaded {
    label: String,
    pub(super) file: enums::InputFile,
    pub(super) name: String,
    pub(super) mime: String,
    /// It is in the chat. Kept so that sending the same files again leaves it out.
    pub(super) sent: bool,
    at: Instant,
}

/// Links, remembered media and uploads.
pub(super) struct Files {
    key: [u8; 32],
    media: Mutex<Recent<(String, i64, i32), Arc<enums::MessageMedia>>>,
    pictures: Mutex<Pictures>,
    uploads: Mutex<HashMap<String, Uploaded>>,
    slots: Semaphore,
}

impl Files {
    /// # Errors
    /// The system has no random numbers for the key.
    pub(super) fn new() -> Result<Self, getrandom::Error> {
        let mut key = [0u8; 32];
        getrandom::fill(&mut key)?;
        Ok(Self {
            key,
            media: Mutex::new(Recent::new(KEPT_MEDIA)),
            pictures: Mutex::new(Pictures {
                recent: Recent::new(KEPT_PICTURES),
                bytes: 0,
            }),
            uploads: Mutex::default(),
            slots: Semaphore::new(AT_ONCE),
        })
    }

    fn mac(&self, text: &str) -> Option<HmacSha256> {
        let mut mac = <HmacSha256 as KeyInit>::new_from_slice(&self.key).ok()?;
        mac.update(text.as_bytes());
        Some(mac)
    }

    fn sign(&self, source: &Source, name: &str) -> String {
        let body = URL_SAFE_NO_PAD.encode(serde_json::to_vec(source).unwrap_or_default());
        let mac = self.mac(&body).map(|m| m.finalize().into_bytes());
        let mac = URL_SAFE_NO_PAD.encode(mac.unwrap_or_default());
        format!("/api/tg/file/{body}.{mac}/{}", quoted(name))
    }

    /// Reads a link made by [`Self::sign`].
    fn open(&self, token: &str) -> Option<Source> {
        let (body, mac) = token.split_once('.')?;
        let mac = URL_SAFE_NO_PAD.decode(mac).ok()?;
        self.mac(body)?.verify_slice(&mac).ok()?;
        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(body).ok()?).ok()
    }

    /// A link to `part` of the media of a message, saved as `name`.
    pub(super) fn link(
        &self,
        label: &str,
        chat: i64,
        hash: Option<i64>,
        id: i32,
        part: &str,
        name: &str,
    ) -> String {
        let hash = hash.map(|h| h.to_string());
        self.sign(
            &Source(label.to_owned(), chat, hash, id, part.to_owned()),
            name,
        )
    }

    /// A link to the picture of a person or chat.
    pub(super) fn avatar(&self, label: &str, peer: i64, hash: Option<i64>, photo: i64) -> String {
        self.link(
            label,
            peer,
            hash,
            0,
            &format!("avatar/{photo}"),
            "photo.jpg",
        )
    }

    /// Keeps the media of a message at hand for its links.
    pub(super) fn remember(&self, label: &str, chat: i64, id: i32, media: &enums::MessageMedia) {
        if !matches!(
            media,
            enums::MessageMedia::Photo(_)
                | enums::MessageMedia::Document(_)
                | enums::MessageMedia::WebPage(_)
        ) {
            return;
        }
        self.media
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .put((label.to_owned(), chat, id), Arc::new(media.clone()));
    }

    fn remembered(&self, source: &Source) -> Option<Arc<enums::MessageMedia>> {
        self.media
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&(source.0.clone(), source.1, source.3))
    }

    fn picture(&self, key: &str) -> Option<(Bytes, &'static str)> {
        self.pictures
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .recent
            .get(&key.to_owned())
    }

    fn keep_picture(&self, key: String, bytes: Bytes, mime: &'static str) {
        let mut kept = self.pictures.lock().unwrap_or_else(PoisonError::into_inner);
        if kept.recent.items.contains_key(&key) {
            return;
        }
        kept.bytes += bytes.len();
        kept.recent.put(key, (bytes, mime));
        while kept.bytes > KEPT_BYTES || kept.recent.items.len() >= KEPT_PICTURES {
            let Some((old, _)) = kept.recent.drop_oldest() else {
                break;
            };
            kept.bytes -= old.len();
        }
    }

    fn add_upload(&self, uploaded: Uploaded) -> Result<String, Failure> {
        let mut raw = [0u8; 16];
        getrandom::fill(&mut raw)
            .map_err(|_| Failure::unavailable("No random numbers are available."))?;
        let id = hex::encode(raw);
        let mut uploads = self.uploads.lock().unwrap_or_else(PoisonError::into_inner);
        uploads.retain(|_, u| u.at.elapsed() < UPLOAD_LIFE);
        if uploads.values().filter(|u| !u.sent).count() >= MAX_UPLOADS {
            return Err(Failure::conflict(
                "Too many files are waiting to be sent. Send them first.",
            ));
        }
        uploads.insert(id.clone(), uploaded);
        Ok(id)
    }

    /// The upload `id` of the account `label`.
    pub(super) fn upload(&self, label: &str, id: &str) -> Option<Uploaded> {
        self.uploads
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(id)
            .filter(|u| u.label == label && u.at.elapsed() < UPLOAD_LIFE)
            .cloned()
    }

    pub(super) fn mark_sent(&self, id: &str) {
        let mut uploads = self.uploads.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(upload) = uploads.get_mut(id) {
            upload.sent = true;
        }
    }

    /// Files wait for the ones that are still on their way.
    fn keep_uploads(&self) {
        let mut uploads = self.uploads.lock().unwrap_or_else(PoisonError::into_inner);
        for upload in uploads.values_mut() {
            upload.at = Instant::now();
        }
    }

    async fn slot(&self) -> Result<SemaphorePermit<'_>, Failure> {
        self.slots
            .acquire()
            .await
            .map_err(|_| Failure::unavailable("The page is stopping."))
    }
}

/// Percent-encodes `text` for a path or a header, keeping only letters, digits and `-._~`.
fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(b));
        } else {
            out.push('%');
            out.push_str(&hex::encode_upper([b]));
        }
    }
    out
}

/// The type to show a file as in the page; `None` for what may only be downloaded.
fn shown_as(mime: &str) -> Option<&'static str> {
    Some(match mime.to_ascii_lowercase().as_str() {
        "image/jpeg" | "image/jpg" => "image/jpeg",
        "image/png" => "image/png",
        "image/webp" => "image/webp",
        "image/gif" => "image/gif",
        "video/mp4" | "video/quicktime" => "video/mp4",
        "video/webm" => "video/webm",
        "audio/mpeg" | "audio/mp3" => "audio/mpeg",
        "audio/mp4" | "audio/x-m4a" | "audio/m4a" => "audio/mp4",
        "audio/ogg" | "audio/opus" => "audio/ogg",
        "audio/wav" | "audio/x-wav" => "audio/wav",
        "audio/flac" | "audio/x-flac" => "audio/flac",
        _ => return None,
    })
}

/// Where a file is and what it is.
#[derive(Clone)]
struct Remote {
    location: enums::InputFileLocation,
    dc: i32,
    /// Not known for pictures of people and chats.
    size: Option<u64>,
    /// The type to show it as, if the page may.
    mime: Option<&'static str>,
}

fn photo_part(photo: &enums::Photo, size: &str, id: i64) -> Option<Remote> {
    let enums::Photo::Photo(p) = photo else {
        return None;
    };
    if p.id != id {
        return None;
    }
    let (kind, _, _, bytes) = p
        .sizes
        .iter()
        .filter_map(size_of)
        .find(|(kind, ..)| *kind == size)?;
    Some(Remote {
        location: enums::InputFileLocation::InputPhotoFileLocation(Box::new(
            types::InputPhotoFileLocation {
                id: p.id,
                access_hash: p.access_hash,
                file_reference: p.file_reference.clone(),
                thumb_size: kind.to_owned(),
            },
        )),
        dc: p.dc_id,
        size: u64::try_from(bytes).ok(),
        mime: Some("image/jpeg"),
    })
}

/// The file behind `part` of the media of a message: what it is, the size and the id of the file,
/// so that a link stops working when the message gets another file.
fn part_of(media: &enums::MessageMedia, part: &str) -> Option<Remote> {
    let mut names = part.splitn(3, '/');
    let (what, size) = (names.next()?, names.next()?);
    let id: i64 = names.next()?.parse().ok()?;
    match (what, media) {
        ("photo", enums::MessageMedia::Photo(p)) if p.ttl_seconds.is_none() => {
            photo_part(p.photo.as_ref()?, size, id)
        }
        ("page", enums::MessageMedia::WebPage(w)) => match &w.webpage {
            enums::WebPage::WebPage(page) => photo_part(page.photo.as_ref()?, size, id),
            _ => None,
        },
        ("doc", enums::MessageMedia::Document(d)) if d.ttl_seconds.is_none() => {
            let enums::Document::Document(doc) = d.document.as_ref()? else {
                return None;
            };
            if doc.id != id {
                return None;
            }
            let (bytes, mime) = if size.is_empty() {
                (doc.size, shown_as(&doc.mime_type))
            } else {
                let thumbs = doc.thumbs.as_deref().unwrap_or_default();
                let (.., bytes) = thumbs
                    .iter()
                    .filter_map(size_of)
                    .find(|(kind, ..)| *kind == size)?;
                let sticker = Info::of(doc).kind == "sticker";
                let mime = if sticker { "image/webp" } else { "image/jpeg" };
                (i64::from(bytes), Some(mime))
            };
            Some(Remote {
                location: enums::InputFileLocation::InputDocumentFileLocation(Box::new(
                    types::InputDocumentFileLocation {
                        id: doc.id,
                        access_hash: doc.access_hash,
                        file_reference: doc.file_reference.clone(),
                        thumb_size: size.to_owned(),
                    },
                )),
                dc: doc.dc_id,
                size: u64::try_from(bytes).ok(),
                mime,
            })
        }
        _ => None,
    }
}

fn gone() -> Failure {
    Failure {
        status: StatusCode::NOT_FOUND,
        message: "This file is no longer in the chat.".to_owned(),
    }
}

/// A file on its way to the browser.
struct Transfer {
    app: Arc<App>,
    client: Arc<TgClient>,
    source: Source,
    remote: tokio::sync::Mutex<Remote>,
}

/// Finds the file of a link. `fresh` asks Telegram for the message even when it is remembered.
async fn locate(
    app: &App,
    client: &TgClient,
    source: &Source,
    fresh: bool,
) -> Result<Remote, Failure> {
    let Source(label, chat, hash, id, part) = source;
    let hash = hash.as_deref().and_then(|h| h.parse().ok());
    let peer = peer_of(client, *chat, hash).await?;
    if let Some(photo) = part.strip_prefix("avatar/") {
        let photo_id = photo.parse().map_err(|_| gone())?;
        return Ok(Remote {
            location: enums::InputFileLocation::InputPeerPhotoFileLocation(Box::new(
                types::InputPeerPhotoFileLocation {
                    big: false,
                    peer,
                    photo_id,
                },
            )),
            dc: 0,
            size: None,
            mime: Some("image/jpeg"),
        });
    }
    let files = &app.messenger.files;
    let known = files.remembered(source).filter(|_| !fresh);
    if let Some(remote) = known.and_then(|media| part_of(&media, part)) {
        return Ok(remote);
    }
    let found = client
        .get_messages_by_id(Some(exact(*chat)), &[*id])
        .await
        .map_err(refused)?;
    let message = found.into_iter().next().flatten().ok_or_else(gone)?;
    let media = message.as_message().and_then(|m| m.media.clone());
    let media = media.ok_or_else(gone)?;
    files.remember(label, *chat, *id, &media);
    part_of(&media, part).ok_or_else(gone)
}

/// One answer to `upload.getFile`, from the data center that has the file.
async fn get_file(
    client: &TgClient,
    remote: &mut Remote,
    offset: u64,
) -> Result<enums::upload::File, Error> {
    let request = functions::upload::GetFile {
        precise: false,
        cdn_supported: false,
        location: remote.location.clone(),
        offset: i64::try_from(offset).unwrap_or(i64::MAX),
        limit: i32::try_from(PIECE).unwrap_or(i32::MAX),
    };
    let home = client.home_dc().await;
    for _ in 0..3 {
        let answer = if remote.dc == 0 || Some(remote.dc) == home {
            client.invoke(&request).await
        } else {
            client.invoke_in_dc(remote.dc, &request).await
        };
        match answer {
            Err(Error::Rpc(rpc)) if rpc.class_name == "FileMigrateError" => {
                match rpc.migrate_dc() {
                    Some(dc) => remote.dc = dc,
                    None => return Err(Error::Rpc(rpc)),
                }
            }
            other => return other,
        }
    }
    if remote.dc == 0 || Some(remote.dc) == home {
        client.invoke(&request).await
    } else {
        client.invoke_in_dc(remote.dc, &request).await
    }
}

impl Transfer {
    /// The piece number `index`.
    async fn piece(&self, index: u64) -> Result<Bytes, Failure> {
        let _slot = self.app.messenger.files.slot().await?;
        // A long download is use of the page, even with the page itself in the background.
        self.app.seen();
        let mut remote = self.remote.lock().await.clone();
        let before = remote.dc;
        let offset = index * PIECE as u64;
        let mut answer = get_file(&self.client, &mut remote, offset).await;
        // Telegram lets a file be fetched for a while after its message was; then it has to be
        // asked for again.
        if let Err(Error::Rpc(rpc)) = &answer
            && rpc.message.starts_with("FILE_REFERENCE_")
        {
            remote = locate(&self.app, &self.client, &self.source, true).await?;
            answer = get_file(&self.client, &mut remote, offset).await;
            *self.remote.lock().await = remote;
        } else if remote.dc != before {
            self.remote.lock().await.dc = remote.dc;
        }
        match answer.map_err(|e| refused(ResolveError::Rpc(e)))? {
            enums::upload::File::File(f) => Ok(Bytes::from(f.bytes)),
            _ => Err(Failure::unavailable(
                "Telegram keeps this file where the page cannot reach it.",
            )),
        }
    }
}

/// The bytes a `Range` header asks for, first and last. `Err` when there are none.
fn range_of(headers: &HeaderMap, size: u64) -> Result<Option<(u64, u64)>, ()> {
    let Some(asked) = headers
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("bytes="))
        .filter(|v| !v.contains(','))
        .and_then(|v| v.split_once('-'))
    else {
        return Ok(None);
    };
    let last = size.checked_sub(1).ok_or(())?;
    let (from, to) = match asked {
        ("", count) => {
            let Ok(count) = count.parse::<u64>() else {
                return Ok(None);
            };
            (size.saturating_sub(count), last)
        }
        (from, to) => {
            let Ok(from) = from.parse::<u64>() else {
                return Ok(None);
            };
            let to = if to.is_empty() {
                last
            } else {
                match to.parse::<u64>() {
                    Ok(to) => to.min(last),
                    Err(_) => return Ok(None),
                }
            };
            (from, to)
        }
    };
    if from > to || from > last {
        return Err(());
    }
    Ok(Some((from, to)))
}

/// A value of the query part of an address.
fn asked(query: Option<&str>, name: &str) -> Option<String> {
    url::form_urlencoded::parse(query?.as_bytes())
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.into_owned())
}

fn set(response: &mut Response, name: header::HeaderName, value: &str) {
    if let Ok(value) = HeaderValue::from_str(value) {
        response.headers_mut().insert(name, value);
    }
}

/// Headers that keep a file someone sent from doing anything in the page.
fn dress(response: &mut Response, mime: Option<&'static str>, name: &str, download: bool) {
    let shown = mime.filter(|_| !download);
    set(
        response,
        header::CONTENT_TYPE,
        shown.unwrap_or("application/octet-stream"),
    );
    let how = if shown.is_some() {
        "inline"
    } else {
        "attachment"
    };
    set(
        response,
        header::CONTENT_DISPOSITION,
        &format!("{how}; filename*=UTF-8''{}", quoted(name)),
    );
    set(
        response,
        header::CONTENT_SECURITY_POLICY,
        "default-src 'none'; frame-ancestors 'none'; sandbox",
    );
    set(
        response,
        header::HeaderName::from_static("cross-origin-resource-policy"),
        "same-origin",
    );
}

/// Sends the file of a link; with `download` in the address, to be saved instead of shown.
pub(super) async fn file(
    State(app): State<Arc<App>>,
    UrlPath((token, name)): UrlPath<(String, String)>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Result<Response, Failure> {
    let files = &app.messenger.files;
    let source = files.open(&token).ok_or(Failure {
        status: StatusCode::NOT_FOUND,
        message: "This link no longer works. Reload the page.".to_owned(),
    })?;
    let download = asked(query.as_deref(), "download").is_some();
    let key = token.split('.').next().unwrap_or_default().to_owned();
    if let Some((bytes, mime)) = files.picture(&key) {
        let mut response = Response::new(Body::from(bytes));
        dress(&mut response, Some(mime), &name, download);
        return Ok(response);
    }
    let client = chat_client(&app, &source.0).await?;
    let remote = Box::pin(locate(&app, &client, &source, false)).await?;
    let (size, mime) = (remote.size, remote.mime);
    let transfer = Arc::new(Transfer {
        app: Arc::clone(&app),
        client,
        source,
        remote: tokio::sync::Mutex::new(remote),
    });
    let picture = mime.filter(|m| m.starts_with("image/"));
    let small = size.is_none_or(|s| s <= SMALL);
    if let Some(mime) = picture
        && small
    {
        let bytes = Box::pin(whole(&transfer)).await?;
        files.keep_picture(key, bytes.clone(), mime);
        let mut response = Response::new(Body::from(bytes));
        dress(&mut response, Some(mime), &name, download);
        return Ok(response);
    }
    let size = size.unwrap_or(0);
    if size == 0 {
        let mut response = Response::new(Body::empty());
        dress(&mut response, mime, &name, download);
        return Ok(response);
    }
    let Ok(range) = range_of(&headers, size) else {
        let mut response = StatusCode::RANGE_NOT_SATISFIABLE.into_response();
        set(
            &mut response,
            header::CONTENT_RANGE,
            &format!("bytes */{size}"),
        );
        return Ok(response);
    };
    let (from, to) = range.unwrap_or((0, size - 1));
    // The first piece comes before the answer, so a file that is gone is an error and not an
    // empty download.
    let piece = PIECE as u64;
    let first = Box::pin(transfer.piece(from / piece)).await?;
    let rest = futures::stream::iter(from / piece + 1..=to / piece)
        .map(move |index| {
            let transfer = Arc::clone(&transfer);
            let piece = Running(tokio::spawn(async move { transfer.piece(index).await }));
            async move { (index, piece.await) }
        })
        .buffered(AHEAD);
    let pieces = futures::stream::iter([(from / piece, Ok(first))]).chain(rest);
    let body = pieces.map(move |(index, bytes)| {
        let bytes = bytes.map_err(|e| std::io::Error::other(e.message))?;
        cut(&bytes, index * piece, from, to).ok_or_else(|| std::io::Error::other("a short file"))
    });
    let mut response = Response::new(Body::from_stream(body));
    if range.is_some() {
        *response.status_mut() = StatusCode::PARTIAL_CONTENT;
        set(
            &mut response,
            header::CONTENT_RANGE,
            &format!("bytes {from}-{to}/{size}"),
        );
    }
    set(
        &mut response,
        header::CONTENT_LENGTH,
        &(to - from + 1).to_string(),
    );
    set(&mut response, header::ACCEPT_RANGES, "bytes");
    dress(&mut response, mime, &name, download);
    Ok(response)
}

/// A piece that is fetched in a task of its own. A body is only asked for more while the browser
/// reads, and a piece that waits for that (a paused video) must not keep its slot from others.
struct Running(tokio::task::JoinHandle<Result<Bytes, Failure>>);

impl Future for Running {
    type Output = Result<Bytes, Failure>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        Pin::new(&mut self.0).poll(cx).map(|joined| {
            joined.unwrap_or_else(|e| Err(Failure::unavailable(format!("The file stopped: {e}"))))
        })
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// The part of a piece at `start` that lies between the bytes `from` and `to` of the file.
/// `None` when the piece ends before it should.
fn cut(piece: &Bytes, start: u64, from: u64, to: u64) -> Option<Bytes> {
    let begin = usize::try_from(from.saturating_sub(start)).ok()?;
    let end = usize::try_from((to - start + 1).min(PIECE as u64)).ok()?;
    (begin <= end && end <= piece.len()).then(|| piece.slice(begin..end))
}

/// All of a small file.
async fn whole(transfer: &Transfer) -> Result<Bytes, Failure> {
    let first = transfer.piece(0).await?;
    if first.is_empty() {
        return Err(gone());
    }
    if first.len() < PIECE {
        return Ok(first);
    }
    let mut all = first.to_vec();
    for index in 1..=SMALL / PIECE as u64 {
        let next = transfer.piece(index).await?;
        all.extend_from_slice(&next);
        if next.len() < PIECE {
            break;
        }
    }
    Ok(Bytes::from(all))
}

// ---------------------------------------------------------------------------------------------
// Uploads

/// A file name without folders or control characters.
fn clean_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let clean: String = last.chars().filter(|c| !c.is_control()).take(200).collect();
    let clean = clean.trim();
    if clean.is_empty() {
        "file".to_owned()
    } else {
        clean.to_owned()
    }
}

/// Passes the body on to Telegram and answers with an id to send it by. The address names the
/// account (`label`) and the file (`name`, `mime`).
pub(super) async fn upload(
    State(app): State<Arc<App>>,
    RawQuery(query): RawQuery,
    request: Request,
) -> Reply {
    let asked = |name| asked(query.as_deref(), name).unwrap_or_default();
    let size: u64 = request
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| Failure::bad("The size of the file is not known."))?;
    if size == 0 {
        return Err(Failure::bad("This file is empty."));
    }
    let pieces = size.div_ceil(PIECE as u64);
    if pieces > MAX_PIECES {
        return Err(Failure {
            status: StatusCode::PAYLOAD_TOO_LARGE,
            message: "Telegram takes files up to 2 GB.".to_owned(),
        });
    }
    let label = text::canonical_label(&asked("label"));
    let client = chat_client(&app, &label).await?;
    let id = tg_client::random_id();
    let parts = i32::try_from(pieces).unwrap_or(i32::MAX);
    let big = size > SMALL_UPLOAD;
    let mut body = request.into_body().into_data_stream();
    let mut waiting: Vec<u8> = Vec::with_capacity(PIECE);
    let mut sending = tokio::task::JoinSet::new();
    let (mut part, mut taken) = (0i32, 0u64);
    let broken = || Failure::bad("The upload was interrupted.");
    loop {
        let chunk = body.next().await.transpose().map_err(|_| broken())?;
        let done = chunk.is_none();
        let mut chunk = chunk.unwrap_or_default();
        taken += chunk.len() as u64;
        if taken > size || (done && taken < size) {
            return Err(broken());
        }
        loop {
            let room = (PIECE - waiting.len()).min(chunk.len());
            waiting.extend_from_slice(&chunk.split_to(room));
            let full = waiting.len() == PIECE || (done && !waiting.is_empty());
            if !full {
                break;
            }
            let bytes = std::mem::replace(&mut waiting, Vec::with_capacity(PIECE));
            while sending.len() >= AHEAD {
                sent(sending.join_next().await)?;
            }
            let (app, client) = (Arc::clone(&app), Arc::clone(&client));
            sending.spawn(async move { put(&app, &client, id, part, parts, big, bytes).await });
            part += 1;
            if chunk.is_empty() {
                break;
            }
        }
        if done {
            break;
        }
    }
    while !sending.is_empty() {
        sent(sending.join_next().await)?;
    }
    let name = clean_name(&asked("name"));
    let file = if big {
        enums::InputFile::Big(Box::new(types::InputFileBig {
            id,
            parts,
            name: name.clone(),
        }))
    } else {
        enums::InputFile::InputFile(Box::new(types::InputFile {
            id,
            parts,
            name: name.clone(),
            md5_checksum: String::new(),
        }))
    };
    let mime = asked("mime");
    let well_formed = mime.len() < 100
        && mime.contains('/')
        && mime
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'.' | b'+'));
    let id = app.messenger.files.add_upload(Uploaded {
        label,
        file,
        name,
        mime: if well_formed {
            mime
        } else {
            "application/octet-stream".to_owned()
        },
        sent: false,
        at: Instant::now(),
    })?;
    Ok(Json(json!({ "id": id })))
}

type Sent = Option<Result<Result<(), Failure>, tokio::task::JoinError>>;

fn sent(joined: Sent) -> Result<(), Failure> {
    match joined {
        None => Ok(()),
        Some(Ok(result)) => result,
        Some(Err(e)) => Err(Failure::unavailable(format!("The upload stopped: {e}"))),
    }
}

/// Sends one piece of an upload.
async fn put(
    app: &App,
    client: &TgClient,
    file_id: i64,
    file_part: i32,
    file_total_parts: i32,
    big: bool,
    bytes: Vec<u8>,
) -> Result<(), Failure> {
    let _slot = app.messenger.files.slot().await?;
    app.seen();
    app.messenger.files.keep_uploads();
    let taken = if big {
        client
            .invoke(&functions::upload::SaveBigFilePart {
                file_id,
                file_part,
                file_total_parts,
                bytes,
            })
            .await
    } else {
        client
            .invoke(&functions::upload::SaveFilePart {
                file_id,
                file_part,
                bytes,
            })
            .await
    };
    match taken {
        Ok(true) => Ok(()),
        Ok(false) => Err(Failure::unavailable("Telegram did not take the file.")),
        Err(e) => Err(refused(ResolveError::Rpc(e))),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn links_open_only_as_they_were_made() {
        let files = Files::new().unwrap();
        let link = files.link("work", -100, Some(5), 7, "doc", "a b/ü.pdf");
        let rest = link.strip_prefix("/api/tg/file/").unwrap();
        let (token, name) = rest.split_once('/').unwrap();
        assert_eq!(name, "a%20b%2F%C3%BC.pdf");
        assert_eq!(
            files.open(token),
            Some(Source(
                "work".into(),
                -100,
                Some("5".into()),
                7,
                "doc".into()
            ))
        );
        // Another message under the same signature, no signature, another page's key.
        let (_, mac) = token.split_once('.').unwrap();
        let other = files.link("work", -100, Some(5), 8, "doc", "x");
        let body = other.rsplit('/').nth(1).unwrap().split_once('.').unwrap().0;
        assert_eq!(files.open(&format!("{body}.{mac}")), None);
        assert_eq!(files.open(&format!("{body}.")), None);
        assert_eq!(files.open(body), None);
        assert_eq!(Files::new().unwrap().open(token), None);
    }

    #[test]
    fn only_pictures_and_media_are_shown_in_the_page() {
        for mime in ["image/jpeg", "IMAGE/PNG", "video/mp4", "audio/ogg"] {
            assert!(shown_as(mime).is_some(), "{mime}");
        }
        for mime in [
            "text/html",
            "image/svg+xml",
            "application/pdf",
            "application/xhtml+xml",
            "text/javascript",
            "",
        ] {
            assert_eq!(shown_as(mime), None, "{mime}");
        }
    }

    #[test]
    fn ranges_follow_the_size() {
        let ask = |range: &str| {
            let mut headers = HeaderMap::new();
            headers.insert(header::RANGE, range.parse().unwrap());
            range_of(&headers, 100)
        };
        assert_eq!(range_of(&HeaderMap::new(), 100), Ok(None));
        assert_eq!(ask("bytes=0-"), Ok(Some((0, 99))));
        assert_eq!(ask("bytes=10-19"), Ok(Some((10, 19))));
        assert_eq!(ask("bytes=90-500"), Ok(Some((90, 99))));
        assert_eq!(ask("bytes=-10"), Ok(Some((90, 99))));
        assert_eq!(ask("bytes=100-"), Err(()));
        assert_eq!(ask("bytes=20-10"), Err(()));
        for ignored in ["bytes=0-1,5-6", "items=0-1", "bytes=a-b", "bytes=-x"] {
            assert_eq!(ask(ignored), Ok(None), "{ignored}");
        }
    }

    #[test]
    fn what_was_used_last_is_kept() {
        let mut recent = Recent::new(2);
        recent.put("a", 1);
        recent.put("b", 2);
        assert_eq!(recent.get(&"a"), Some(1));
        recent.put("c", 3);
        assert_eq!(recent.get(&"b"), None);
        assert_eq!((recent.get(&"a"), recent.get(&"c")), (Some(1), Some(3)));
    }

    #[test]
    fn names_lose_folders_and_control_characters() {
        assert_eq!(clean_name("../../etc/passwd"), "passwd");
        assert_eq!(clean_name("C:\\x\\report.pdf"), "report.pdf");
        assert_eq!(clean_name("a\r\nb.txt"), "ab.txt");
        assert_eq!(clean_name("  "), "file");
        assert_eq!(clean_name("dir/"), "file");
    }
}
