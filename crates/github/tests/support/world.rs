use std::{
    ops::{Deref, DerefMut},
    sync::Arc,
};

pub(crate) use huxflux_hostkit::{MINUTE, Worker};

use super::{github, server::Server};

/// A hub that asks the server of the test.
pub(crate) struct World {
    pub(crate) server: Server,
    world: huxflux_hostkit::World,
}

impl World {
    pub(crate) async fn new() -> Self {
        let clock = super::clock();
        let server = Server::start(clock.clone()).await;
        let host = Arc::new(github(&server, clock.clone()));
        let world = huxflux_hostkit::World::new(host, "git@github.com:", clock).await;
        Self { server, world }
    }
}

impl Deref for World {
    type Target = huxflux_hostkit::World;

    fn deref(&self) -> &Self::Target {
        &self.world
    }
}

impl DerefMut for World {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.world
    }
}
