//! Wire protocol shared by gx-server, gx-node and gx-vm.
//!
//! * server <-> node: JSON messages over a WebSocket that the node opens to the server
//!   ([`node::NodeToServer`], [`node::ServerToNode`]).
//! * node -> VM daemon (gx-vm): HTTP `POST /rpc` with a [`vm::VmRequest`], answered by a
//!   [`vm::VmOutput`]; plus WebSocket streams at `/pty` and `/vnc`.

pub mod node;
pub mod update;
pub mod vm;

/// Header carrying the per-VM token on every node -> VM daemon call.
pub const VM_TOKEN_HEADER: &str = "x-gx-vm-token";
/// Default port gx-vm listens on inside a VM.
pub const VM_PORT: u16 = 7070;

#[cfg(test)]
mod tests {
    use super::vm::*;

    #[test]
    fn nested_tagged_requests_roundtrip() {
        let j = r#"{"op":"desktop","action":"click","x":10,"y":20}"#;
        let r: VmRequest = serde_json::from_str(j).unwrap();
        assert!(matches!(r, VmRequest::Desktop { action: DesktopAction::Click { x: 10, y: 20, .. } }));
        let back = serde_json::to_value(&r).unwrap();
        assert_eq!(back["op"], "desktop");
        assert_eq!(back["action"], "click");
        let b: VmRequest = serde_json::from_str(r#"{"op":"browser","action":"navigate","url":"https://x"}"#).unwrap();
        assert!(matches!(b, VmRequest::Browser { action: BrowserAction::Navigate { .. } }));
    }
}
