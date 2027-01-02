use huxflux_kernel::{MachineId, PreviewId, WorkspaceId};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Who can use a preview, besides having a link to it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum PreviewReach {
    /// Browsers on the computer of the hub.
    #[default]
    ThisComputer,
    /// Other devices in its network too, such as a phone. Without encryption, so others there could read along.
    Network,
    /// The device of the app that opens it, wherever that is, through the app's encrypted connection.
    Device,
}

/// Closed when the user closes it, when its workspace goes away, and when the hub restarts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct Preview {
    pub id: PreviewId,
    pub workspace: WorkspaceId,
    pub machine: MachineId,
    /// Of the server that was opened.
    pub name: String,
    pub port: u16,
    pub reach: PreviewReach,
    /// Where it is. It shows nothing without a link.
    #[schema(example = "http://p3f8a1c22b.localhost:49213")]
    pub origin: String,
    pub opened_at_ms: i64,
}

/// Lets one browser in.
#[derive(Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct PreviewLink {
    /// Works once. Whoever opens it can use the preview until it closes.
    pub url: String,
    pub expires_at_ms: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct OpenedPreview {
    pub preview: Preview,
    pub link: PreviewLink,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, ToSchema)]
pub struct NewPreview {
    pub workspace: WorkspaceId,
    /// The `id` of a running process, from the list of processes.
    pub process: String,
    /// One where it listens.
    pub port: u16,
    #[serde(default)]
    pub reach: PreviewReach,
    /// For `network`: the hub's address in a private network, if it has several. Such as the one the app itself uses.
    #[schema(example = "192.168.1.20")]
    pub address: Option<String>,
    /// For `device`: the port of `127.0.0.1` on that device where the app listens for its browser. `address` can be
    /// `127.0.0.1` then, for browsers that don't know names under `.localhost`.
    pub device_port: Option<u16>,
}

/// Without the key.
impl std::fmt::Debug for PreviewLink {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "PreviewLink(…, expires at {})", self.expires_at_ms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_who_asks_for_it_opens_a_preview_to_the_network() {
        let wanted = r#"{"workspace":"wsp_00000000000070008000000000000001","process":"1-1","port":3000}"#;
        let wanted: NewPreview = serde_json::from_str(wanted).unwrap();
        assert_eq!(
            (wanted.reach, wanted.address, wanted.device_port),
            (PreviewReach::ThisComputer, None, None)
        );
    }

    #[test]
    fn a_key_never_gets_into_a_log() {
        let link =
            PreviewLink { url: "http://p1.localhost:1/__huxflux/open?key=hunter2".into(), expires_at_ms: 1 };
        assert!(!format!("{link:?}").contains("hunter2"));
    }
}
