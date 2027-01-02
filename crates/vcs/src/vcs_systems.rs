use std::{path::Path, sync::Arc};

use huxflux_kernel::{Error, Result};

use crate::{Capability, Home, VersionControl};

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

    /// Of the first system that knows it.
    pub async fn home(&self, folder: &Path) -> Result<Option<Home>> {
        for system in &self.0 {
            if let Some(home) = system.home(folder).await? {
                return Ok(Some(home));
            }
        }
        Ok(None)
    }

    /// With the first system that can. None of them can tell from the address alone.
    pub async fn download(&self, url: &str, folder: &Path) -> Result<()> {
        self.for_downloads()?.download(url, folder).await
    }

    pub fn for_downloads(&self) -> Result<&dyn VersionControl> {
        let system = self.0.iter().find(|system| system.can(Capability::Download));
        system
            .map(AsRef::as_ref)
            .ok_or_else(|| Error::conflict("not_supported", "This machine can't download repositories."))
    }

    pub fn named(&self, name: &str) -> Result<Arc<dyn VersionControl>> {
        let found = self.0.iter().find(|system| system.describe().name == name);
        found.cloned().ok_or_else(|| {
            Error::not_found("unknown_version_control", format!("This machine doesn't support {name}."))
        })
    }
}
