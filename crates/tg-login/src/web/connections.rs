//! The page's connections to Telegram: one for each account, opened when it is first needed and
//! kept until the page lets go of it. Requests for one account wait for the same connection
//! instead of opening several, and switching accounts does not close the others.

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex, PoisonError};

use super::Failure;
use crate::TgClient;

type Slot = Arc<tokio::sync::Mutex<Option<Arc<TgClient>>>>;

#[derive(Default)]
pub(crate) struct Connections(Mutex<HashMap<String, Slot>>);

impl Connections {
    fn slot(&self, label: &str) -> Slot {
        let mut slots = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(slots.entry(label.to_owned()).or_default())
    }

    /// The client of `label`; `open` connects it when there is none.
    pub(crate) async fn get<F, Fut>(&self, label: &str, open: F) -> Result<Arc<TgClient>, Failure>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<Arc<TgClient>, Failure>>,
    {
        let slot = self.slot(label);
        let mut held = slot.lock().await;
        if let Some(client) = held.as_ref() {
            return Ok(Arc::clone(client));
        }
        let client = open().await?;
        *held = Some(Arc::clone(&client));
        Ok(client)
    }

    /// Uses `client` for `label` from now on.
    pub(crate) async fn put(&self, label: &str, client: Arc<TgClient>) {
        let old = self.slot(label).lock().await.replace(client);
        if let Some(old) = old {
            tokio::spawn(async move { old.disconnect().await });
        }
    }

    /// Hands out the client of `label` and forgets it.
    pub(crate) async fn take(&self, label: &str) -> Option<Arc<TgClient>> {
        self.slot(label).lock().await.take()
    }

    /// Closes every connection; the next request opens a new one.
    pub(crate) async fn close(&self) {
        let slots: Vec<Slot> = {
            let mut held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            held.drain().map(|(_, slot)| slot).collect()
        };
        for slot in slots {
            let client = slot.lock().await.take();
            if let Some(client) = client {
                client.disconnect().await;
            }
        }
    }

    /// How many accounts are connected.
    #[cfg(test)]
    pub(crate) async fn count(&self) -> usize {
        let slots: Vec<Slot> = {
            let held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            held.values().map(Arc::clone).collect()
        };
        let mut connected = 0;
        for slot in slots {
            connected += usize::from(slot.lock().await.is_some());
        }
        connected
    }
}
