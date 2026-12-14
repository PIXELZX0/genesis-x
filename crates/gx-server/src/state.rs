use crate::{crypto::Crypto, devices::DeviceHub, hub::NodeHub, runtime::Runtime};
use std::{ops::Deref, sync::Arc};

#[derive(Clone, Debug)]
pub struct Config {
    pub public_url: String,
    pub allow_signup: bool,
    pub default_image: String,
    pub desktop_image: String,
    pub kali_image: String,
    pub kali_desktop_image: String,
    pub node_image: String,
    pub release: Option<String>,
    pub update_dir: std::path::PathBuf,
    pub secure_cookies: bool,
    /// The official plugin repository (`owner/repo`), added to every organization.
    pub plugin_repo: Option<String>,
    /// iOS apps that may use passkeys for this domain (`GX_IOS_APP_IDS`).
    pub ios_app_ids: Vec<String>,
}

pub struct Inner {
    pub db: sqlx::PgPool,
    /// Live messages of people's chats (see `api::rooms`).
    pub rooms: RoomHub,
    pub crypto: Crypto,
    pub hub: NodeHub,
    /// People's iPhones and iPads connected through the app (see `devices`).
    pub devices: DeviceHub,
    pub runtime: Runtime,
    pub cfg: Config,
}

#[derive(Clone)]
pub struct AppState(pub Arc<Inner>);

impl Deref for AppState {
    type Target = Inner;
    fn deref(&self) -> &Inner {
        &self.0
    }
}

/// A chat event and the people it goes to.
pub struct RoomEvent {
    pub users: Vec<uuid::Uuid>,
    pub event: serde_json::Value,
}

/// Fans chat events out to every open chat connection; each keeps those for its user.
pub struct RoomHub(tokio::sync::broadcast::Sender<Arc<RoomEvent>>);

impl Default for RoomHub {
    fn default() -> Self {
        RoomHub(tokio::sync::broadcast::channel(1024).0)
    }
}

impl RoomHub {
    pub fn subscribe(&self) -> tokio::sync::broadcast::Receiver<Arc<RoomEvent>> {
        self.0.subscribe()
    }

    pub fn send(&self, users: Vec<uuid::Uuid>, event: serde_json::Value) {
        // Nobody connected is fine.
        let _ = self.0.send(Arc::new(RoomEvent { users, event }));
    }
}
