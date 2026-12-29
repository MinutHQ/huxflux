use std::{path::Path, sync::Arc};

use huxflux_kernel::{Error, Result};

use crate::VersionControl;

/// The systems on this machine. The first that recognises a folder wins.
#[derive(Clone)]
pub struct Systems(Vec<Arc<dyn VersionControl>>);

impl Systems {
    pub fn new(systems: Vec<Arc<dyn VersionControl>>) -> Self {
        Self(systems)
    }

    pub async fn detect(&self, folder: &Path) -> Result<Arc<dyn VersionControl>> {
        for system in &self.0 {
            if system.detect(folder).await? {
                return Ok(Arc::clone(system));
            }
        }
        Err(Error::not_found("repository_missing", format!("There is no folder at {}.", folder.display())))
    }

    pub fn named(&self, name: &str) -> Result<Arc<dyn VersionControl>> {
        let found = self.0.iter().find(|system| system.describe().name == name);
        found.cloned().ok_or_else(|| {
            Error::not_found("unknown_version_control", format!("This machine doesn't support {name}."))
        })
    }
}
