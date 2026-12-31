//! The user's credentials that agents here use.

use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, Mutex},
};

use huxflux_kernel::{CredentialId, Result};
use huxflux_protocol::{CredentialHeader, Limits, UsedCredential};
use huxflux_sandbox::{Credential, Switch};

use crate::{runner_commands::lock, runner_files::server, runner_setup::Setup};

/// For each credential that programs here got.
#[derive(Clone, Debug, Default)]
pub struct Switches(Arc<Mutex<HashMap<CredentialId, Switch>>>);

impl Switches {
    fn of(&self, id: CredentialId) -> Switch {
        lock(&self.0).entry(id).or_default().clone()
    }

    /// It stays off, because an ID is never used again.
    pub(crate) fn turn_off(&self, id: CredentialId) {
        self.of(id).turn_off();
    }
}

/// The user's credentials that an agent uses. They are never saved here.
pub(crate) async fn credentials(setup: &Setup, used: &[UsedCredential]) -> Result<Vec<Credential>> {
    let mut credentials = Vec::new();
    for UsedCredential { id, hosts, variables, .. } in used {
        // Before asking, so that one that is deleted meanwhile isn't missed.
        let switch = setup.switches.of(*id);
        let CredentialHeader { name, value } = server(setup)?.credential(*id).await?;
        credentials.push(Credential::new(hosts.clone(), variables.clone(), &name, &value)?.until(switch));
    }
    Ok(credentials)
}

/// The secrets that an agent's programs read, by the name of their variable. They are never saved here.
pub(crate) async fn readable(setup: &Setup, limits: &Limits) -> Result<BTreeMap<String, String>> {
    let mut variables = BTreeMap::new();
    for secret in &limits.readable {
        let CredentialHeader { name, value } = server(setup)?.credential(secret.id).await?;
        variables.insert(name, value);
    }
    Ok(variables)
}
