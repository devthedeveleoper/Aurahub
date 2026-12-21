//! Shared app state — the cozy heartbeat carrying DB, cache, and config.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use redis::aio::ConnectionManager;
use sqlx::PgPool;
use tokio::sync::broadcast;
use uuid::Uuid;

use crate::courier::Courier;
use crate::forager::ForagerHandle;
use crate::lantern::Lantern;
use crate::pantry::Config;
use crate::velvet_rope::VelvetRope;

pub type WhisperHub = Arc<Mutex<HashMap<Uuid, broadcast::Sender<String>>>>;

#[derive(Clone)]
pub struct AppState {
    pub db: Option<PgPool>,
    pub cache: Option<ConnectionManager>,
    pub opensearch: Option<Lantern>,
    pub courier: Option<Courier>,
    pub forager: Arc<ForagerHandle>,
    pub config: Arc<Config>,
    pub limiter: VelvetRope,
    pub whispers: WhisperHub,
}

impl AppState {
    pub fn new(
        db: PgPool,
        cache: ConnectionManager,
        opensearch: Option<Lantern>,
        courier: Option<Courier>,
        config: Config,
    ) -> Self {
        let forager = Arc::new(ForagerHandle::new(&config));
        Self {
            db: Some(db),
            cache: Some(cache),
            opensearch,
            courier,
            forager,
            config: Arc::new(config),
            limiter: VelvetRope::new(),
            whispers: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Subscribes to real-time notification SSE events for a user.
    pub fn subscribe_whispers(&self, user_id: Uuid) -> broadcast::Receiver<String> {
        let mut map = self.whispers.lock().unwrap_or_else(|e| e.into_inner());
        map.entry(user_id)
            .or_insert_with(|| broadcast::channel(32).0)
            .subscribe()
    }

    /// Broadcasts a serialized notification event to a user's active SSE tabs (best-effort).
    pub fn send_whisper(&self, user_id: Uuid, payload: String) {
        let sender = {
            let map = self.whispers.lock().unwrap_or_else(|e| e.into_inner());
            map.get(&user_id).cloned()
        };
        if let Some(tx) = sender {
            let _ = tx.send(payload);
        }
    }
}
