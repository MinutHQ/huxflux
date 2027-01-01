//! What the log says about this feature, and so what apps and the description of the API get.

use huxflux_store::Happened;
use serde::Serialize;
use utoipa::ToSchema;

use crate::notifications_model::Device;

/// What happened with notifications.
#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(tag = "type", content = "data")]
pub enum NotificationEvent {
    /// A device gets notifications.
    #[serde(rename = "notification_device.added")]
    DeviceAdded(Device),
    /// A device was added again, or has a problem.
    #[serde(rename = "notification_device.changed")]
    DeviceChanged(Device),
    /// A device gets no more notifications.
    #[serde(rename = "notification_device.removed")]
    DeviceRemoved {},
    /// The user sent a notification to try it.
    #[serde(rename = "notification_device.tested")]
    DeviceTested {},
    /// The user's choices or quiet hours changed. Load them again.
    #[serde(rename = "notifications.changed")]
    Changed {},
}

impl Happened for NotificationEvent {}
