use crate::{crypto::Crypto, hub::NodeHub, runtime::Runtime};
use std::{ops::Deref, sync::Arc};

#[derive(Clone, Debug)]
pub struct Config {
    pub public_url: String,
    pub allow_signup: bool,
    pub default_image: String,
    pub desktop_image: String,
    pub node_image: String,
    pub release: Option<String>,
    pub update_dir: std::path::PathBuf,
    pub secure_cookies: bool,
    /// The official plugin repository (`owner/repo`), added to every organization.
    pub plugin_repo: Option<String>,
}

pub struct Inner {
    pub db: sqlx::PgPool,
    pub crypto: Crypto,
    pub hub: NodeHub,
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
