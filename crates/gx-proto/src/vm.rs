use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// A single operation executed by gx-vm inside a VM.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum VmRequest {
    /// Run a shell command with `bash -c`.
    Exec {
        command: String,
        #[serde(default)]
        cwd: Option<String>,
        #[serde(default)]
        timeout_ms: Option<u64>,
        #[serde(default)]
        env: HashMap<String, String>,
    },
    ReadFile {
        path: String,
        #[serde(default)]
        offset: Option<usize>,
        #[serde(default)]
        limit: Option<usize>,
    },
    WriteFile {
        path: String,
        content: String,
    },
    EditFile {
        path: String,
        old_string: String,
        new_string: String,
        #[serde(default)]
        replace_all: bool,
    },
    Glob {
        pattern: String,
        #[serde(default)]
        path: Option<String>,
    },
    Grep {
        pattern: String,
        #[serde(default)]
        path: Option<String>,
        #[serde(default)]
        glob: Option<String>,
        #[serde(default)]
        case_insensitive: bool,
    },
    ListDir {
        path: String,
    },
    Desktop {
        #[serde(flatten)]
        action: DesktopAction,
    },
    Browser {
        #[serde(flatten)]
        action: BrowserAction,
    },
    /// Start an MCP server over stdio inside the VM (if not running) and send it one
    /// JSON-RPC message; returns the JSON-RPC response.
    McpCall {
        server: String,
        command: String,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        env: HashMap<String, String>,
        message: serde_json::Value,
    },
    /// Stop a stdio MCP server started by McpCall (a connection test's), if it runs.
    McpStop {
        server: String,
    },
    Info,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum DesktopAction {
    Screenshot,
    Click {
        x: i32,
        y: i32,
        #[serde(default)]
        button: Option<String>,
        #[serde(default)]
        double: bool,
    },
    MouseMove {
        x: i32,
        y: i32,
    },
    Drag {
        from_x: i32,
        from_y: i32,
        to_x: i32,
        to_y: i32,
    },
    Type {
        text: String,
    },
    Key {
        /// xdotool key syntax, e.g. `ctrl+l`, `Return`.
        keys: String,
    },
    Scroll {
        x: i32,
        y: i32,
        direction: String,
        #[serde(default)]
        amount: Option<u32>,
    },
    /// Clicks (x, y) and types a secret from the vault into the window that has focus
    /// then, unless that window is a web browser (pages get secrets only through
    /// BrowserAction::Fill, which checks their site). The result never repeats the
    /// text. Only the control plane sends it, never the model.
    Fill {
        x: i32,
        y: i32,
        text: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum BrowserAction {
    Navigate {
        url: String,
    },
    Click {
        selector: String,
        /// The iframe the selector is in: its CSS selector in the page, and for frames in
        /// frames the selectors from the page down joined by `>>`. None is the page itself.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        frame: Option<String>,
    },
    Type {
        selector: String,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        frame: Option<String>,
    },
    Press {
        key: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        frame: Option<String>,
    },
    Screenshot,
    GetText {
        #[serde(default)]
        selector: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        frame: Option<String>,
    },
    Eval {
        script: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        frame: Option<String>,
    },
    Back,
    /// Types a secret from the vault into a field of the page or of one of its frames,
    /// at a person's pace, after checking that the page and every frame down to the
    /// field are on one of `sites` (host names; a subdomain matches its parent; empty
    /// allows any page). The result never repeats the text. Only the control plane
    /// sends it, never the model.
    Fill {
        selector: String,
        text: String,
        #[serde(default)]
        sites: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        frame: Option<String>,
    },
    /// The WebAuthn request (passkey sign-in or sign-up) the page or one of its frames
    /// is waiting on, if any, with the URLs of that frame and of the page as the browser
    /// reports them. Waits up to `wait_ms` for one.
    PasskeyRequest {
        #[serde(default)]
        wait_ms: Option<u64>,
    },
    /// Answers the waiting WebAuthn request: with the credential the vault made
    /// (`response`), or with an error (`error`, a DOMException name such as
    /// NotAllowedError). `frame` is the browsing context PasskeyRequest named, for a
    /// request from a frame.
    PasskeyRespond {
        #[serde(default)]
        response: Option<serde_json::Value>,
        #[serde(default)]
        error: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        frame: Option<String>,
    },
}

impl BrowserAction {
    /// Whether the model may ask for this action through the browser tool; the others
    /// carry vault secrets or credentials and only the control plane sends them.
    pub fn for_model(&self) -> bool {
        !matches!(self, Self::Fill { .. } | Self::PasskeyRequest { .. } | Self::PasskeyRespond { .. })
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Image {
    pub media_type: String,
    /// base64 encoded bytes
    pub data: String,
}

/// Uniform result of a VM operation. `text` is what the model sees.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VmOutput {
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<Image>,
    #[serde(default)]
    pub is_error: bool,
    /// Optional structured payload for the web panel (e.g. directory listings).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<serde_json::Value>,
}

impl VmOutput {
    pub fn text(text: impl Into<String>) -> Self {
        Self { text: text.into(), ..Default::default() }
    }
    pub fn error(text: impl Into<String>) -> Self {
        Self { text: text.into(), is_error: true, ..Default::default() }
    }
}

/// Control message sent as a WebSocket *text* frame on `/pty`. Binary frames carry raw
/// terminal bytes in both directions.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PtyControl {
    Resize { cols: u16, rows: u16 },
}

/// The host name of a URL, lower-cased, without user info, port or brackets. `None`
/// for URLs without a host (about:blank, data:, file:).
pub fn url_host(url: &str) -> Option<String> {
    let (_, rest) = url.split_once("://")?;
    let auth = rest.split(['/', '?', '#']).next().unwrap_or("");
    let auth = auth.rsplit_once('@').map_or(auth, |(_, h)| h);
    let host = if let Some(v6) = auth.strip_prefix('[') {
        v6.split(']').next().unwrap_or("")
    } else {
        auth.split(':').next().unwrap_or("")
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    (!host.is_empty()).then_some(host)
}

/// A site as people write it ("https://github.com/login", "*.example.com",
/// "Example.com:8443") as the host name it stands for.
pub fn normalize_site(s: &str) -> Option<String> {
    let s = s.trim();
    let with_scheme = if s.contains("://") { s.to_string() } else { format!("https://{s}") };
    let host = url_host(&with_scheme)?;
    let host = host.strip_prefix("*.").unwrap_or(&host).to_string();
    let ok =
        host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '_')) && !host.starts_with('.');
    ok.then_some(host)
}

/// Whether a page on `host` belongs to `site`: the same host, or a subdomain of it.
pub fn site_matches(host: &str, site: &str) -> bool {
    let (host, site) = (host.to_ascii_lowercase(), site.to_ascii_lowercase());
    !site.is_empty() && (host == site || host.ends_with(&format!(".{site}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_and_sites() {
        assert_eq!(
            url_host("https://user:pw@Accounts.Example.com:8443/login?x#y").as_deref(),
            Some("accounts.example.com")
        );
        assert_eq!(url_host("http://[::1]:8080/").as_deref(), Some("::1"));
        assert_eq!(url_host("about:blank"), None);
        assert_eq!(normalize_site("https://GitHub.com/login").as_deref(), Some("github.com"));
        assert_eq!(normalize_site("*.example.com").as_deref(), Some("example.com"));
        assert_eq!(normalize_site("example.com:8443").as_deref(), Some("example.com"));
        assert_eq!(normalize_site("exa mple.com"), None);
        assert!(site_matches("accounts.example.com", "example.com"));
        assert!(site_matches("example.com", "example.com"));
        assert!(!site_matches("badexample.com", "example.com"));
        assert!(!site_matches("example.com.evil.io", "example.com"));
        assert!(!site_matches("example.com", ""));
    }
}
