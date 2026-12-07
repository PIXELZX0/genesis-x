//! Wire protocol shared by gx-server, gx-node and gx-guest.
//!
//! * server <-> node: JSON messages over a WebSocket that the node opens to the server
//!   ([`node::NodeToServer`], [`node::ServerToNode`]).
//! * node -> guest: HTTP `POST /rpc` with a [`guest::GuestRequest`], answered by a
//!   [`guest::GuestOutput`]; plus WebSocket streams at `/pty` and `/vnc`.

pub mod guest;
pub mod node;

/// Header carrying the per-VM guest token on every node -> guest call.
pub const GUEST_TOKEN_HEADER: &str = "x-gx-guest-token";
/// Default port gx-guest listens on inside a VM.
pub const GUEST_PORT: u16 = 7070;

#[cfg(test)]
mod tests {
    use super::guest::*;

    #[test]
    fn nested_tagged_requests_roundtrip() {
        let j = r#"{"op":"desktop","action":"click","x":10,"y":20}"#;
        let r: GuestRequest = serde_json::from_str(j).unwrap();
        assert!(matches!(r, GuestRequest::Desktop { action: DesktopAction::Click { x: 10, y: 20, .. } }));
        let back = serde_json::to_value(&r).unwrap();
        assert_eq!(back["op"], "desktop");
        assert_eq!(back["action"], "click");
        let b: GuestRequest =
            serde_json::from_str(r#"{"op":"browser","action":"navigate","url":"https://x"}"#).unwrap();
        assert!(matches!(b, GuestRequest::Browser { action: BrowserAction::Navigate { .. } }));
    }
}
