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
    /// A click with everything a click can have, at (x, y) or, without them, where the
    /// pointer is. `Click` stays for computers from before it.
    ClickWith {
        #[serde(default)]
        x: Option<i32>,
        #[serde(default)]
        y: Option<i32>,
        /// left (default), middle or right.
        #[serde(default)]
        button: Option<String>,
        /// 1 to 3.
        count: u32,
        /// Keys held during the click, e.g. `ctrl+shift`.
        #[serde(default)]
        modifiers: Option<String>,
    },
    /// Presses or releases the left button where the pointer is, or at (x, y).
    MouseButton {
        down: bool,
        #[serde(default)]
        x: Option<i32>,
        #[serde(default)]
        y: Option<i32>,
    },
    /// Holds a key or combination down for a while.
    HoldKey {
        keys: String,
        ms: u64,
    },
    /// A region of the screen, enlarged. The corners are in screenshot pixels.
    Zoom {
        x: i32,
        y: i32,
        to_x: i32,
        to_y: i32,
    },
    /// The open windows: id, app, title, place, and which has the focus.
    Windows,
    /// Brings a window to the front: its id from `Windows`, or a part of its title or app.
    FocusWindow {
        window: String,
    },
    /// The controls of the active window as its accessibility tree has them, each with
    /// where to click it. `query` keeps those whose line has all its words.
    Elements {
        #[serde(default)]
        query: Option<String>,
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

impl DesktopAction {
    /// Whether nodes and computers from before `FEATURE_GUI_TOOLS` do not know it.
    pub fn is_gui_tools(&self) -> bool {
        matches!(
            self,
            Self::ClickWith { .. }
                | Self::MouseButton { .. }
                | Self::HoldKey { .. }
                | Self::Zoom { .. }
                | Self::Windows
                | Self::FocusWindow { .. }
                | Self::Elements { .. }
        )
    }
}

/// Where a mouse action goes: an element, or a point in the page's viewport.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Spot {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selector: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<f64>,
}

/// What the browser does. A `selector` is a CSS selector or the ref (`e12`) a snapshot
/// gave an element; a ref also says which frame the element is in, so it needs no `frame`.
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
    Forward,
    Reload,
    /// The page's structure as text: headings, text and controls, each control with a ref.
    Snapshot {
        /// Only this element's part of the page.
        #[serde(default)]
        selector: Option<String>,
        /// Only the lines that have all these words.
        #[serde(default)]
        query: Option<String>,
        /// Only what can be clicked or typed into.
        #[serde(default)]
        interactive: bool,
        /// The first line to return, for a page longer than one result.
        #[serde(default)]
        offset: usize,
        #[serde(default)]
        frame: Option<String>,
    },
    /// A click with everything a click can have. `Click` stays for computers from before it.
    ClickWith {
        #[serde(flatten)]
        at: Spot,
        /// left (default), middle or right.
        #[serde(default)]
        button: Option<String>,
        /// 1 to 3.
        count: u32,
        /// Keys held during the click, e.g. `Control+Shift`.
        #[serde(default)]
        modifiers: Option<String>,
        #[serde(default)]
        frame: Option<String>,
    },
    /// `Type` that can replace what is in the field, press Enter after, or both. With an
    /// empty selector it types where the focus is.
    TypeWith {
        selector: String,
        text: String,
        #[serde(default)]
        clear: bool,
        #[serde(default)]
        submit: bool,
        #[serde(default)]
        frame: Option<String>,
    },
    /// Chooses options of a `<select>` by their value or text.
    Select {
        selector: String,
        values: Vec<String>,
        #[serde(default)]
        frame: Option<String>,
    },
    Hover {
        #[serde(flatten)]
        at: Spot,
        #[serde(default)]
        frame: Option<String>,
    },
    Drag {
        from: Spot,
        to: Spot,
        #[serde(default)]
        frame: Option<String>,
    },
    /// Turns the wheel over the page or an element, or with no `direction` brings the
    /// element into view. `amount` is in screenfuls.
    Scroll {
        #[serde(default)]
        selector: Option<String>,
        #[serde(default)]
        direction: Option<String>,
        #[serde(default)]
        amount: Option<f64>,
        #[serde(default)]
        frame: Option<String>,
    },
    /// Waits until everything given holds: the text is on the page, `gone` is not, the
    /// selector matches something visible, the address contains `url` (or matches it with
    /// `*`). With none of them it waits `ms`; else that is the longest it waits.
    Wait {
        #[serde(default)]
        text: Option<String>,
        #[serde(default)]
        gone: Option<String>,
        #[serde(default)]
        selector: Option<String>,
        #[serde(default)]
        url: Option<String>,
        #[serde(default)]
        ms: Option<u64>,
        #[serde(default)]
        frame: Option<String>,
    },
    /// Answers the page's open dialog (confirm, prompt).
    Dialog {
        accept: bool,
        #[serde(default)]
        text: Option<String>,
    },
    /// Puts files of the computer into a file field.
    Upload {
        selector: String,
        paths: Vec<String>,
        #[serde(default)]
        frame: Option<String>,
    },
    /// A screenshot of an element, or with the refs drawn on the controls.
    ScreenshotWith {
        #[serde(default)]
        selector: Option<String>,
        #[serde(default)]
        labels: bool,
        #[serde(default)]
        frame: Option<String>,
    },
    /// Text of the page or an element from byte `offset` on.
    TextFrom {
        #[serde(default)]
        selector: Option<String>,
        offset: usize,
        #[serde(default)]
        frame: Option<String>,
    },
    Tabs,
    NewTab {
        #[serde(default)]
        url: Option<String>,
    },
    SwitchTab {
        tab: String,
    },
    CloseTab {
        #[serde(default)]
        tab: Option<String>,
    },
    /// Console messages and uncaught errors since the page was opened.
    Console {
        #[serde(default)]
        query: Option<String>,
    },
    /// Requests since the page was opened.
    Network {
        #[serde(default)]
        query: Option<String>,
    },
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

    /// Whether nodes and computers from before `FEATURE_GUI_TOOLS` do not know it.
    pub fn is_gui_tools(&self) -> bool {
        !matches!(
            self,
            Self::Navigate { .. }
                | Self::Click { .. }
                | Self::Type { .. }
                | Self::Press { .. }
                | Self::Screenshot
                | Self::GetText { .. }
                | Self::Eval { .. }
                | Self::Back
                | Self::Fill { .. }
                | Self::PasskeyRequest { .. }
                | Self::PasskeyRespond { .. }
        )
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
