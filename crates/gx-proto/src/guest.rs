use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// A single operation executed by gx-guest inside a VM.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum GuestRequest {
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
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum BrowserAction {
    Navigate {
        url: String,
    },
    Click {
        selector: String,
    },
    Type {
        selector: String,
        text: String,
    },
    Press {
        key: String,
    },
    Screenshot,
    GetText {
        #[serde(default)]
        selector: Option<String>,
    },
    Eval {
        script: String,
    },
    Back,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Image {
    pub media_type: String,
    /// base64 encoded bytes
    pub data: String,
}

/// Uniform result of a guest operation. `text` is what the model sees.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GuestOutput {
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<Image>,
    #[serde(default)]
    pub is_error: bool,
    /// Optional structured payload for the web panel (e.g. directory listings).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<serde_json::Value>,
}

impl GuestOutput {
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
