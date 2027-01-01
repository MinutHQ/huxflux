//! The ways out of a whole sandbox, for its hub. Inside, `hux` opens a port for each.

use std::{collections::BTreeMap, net::SocketAddr, path::Path, sync::Arc};

use huxflux_hux::{INSIDE, Inside};
use huxflux_kernel::Result;
use tokio::{fs, io::copy_bidirectional, net::TcpStream};

use huxflux_protocol::NO_SECRET;

use crate::{
    sandbox_credentials::Opener,
    sandbox_door::{Answers, Door, Stream},
    sandbox_process::{PROXY_PORT, TOOLS_PORT, trusted_in},
    sandbox_proxy::Proxy,
    sandbox_rules::Rules,
    sandbox_surroundings::surroundings,
};

/// Closes when it is dropped.
pub struct Exit {
    /// What the first program in the sandbox needs. It is `hux`, which then starts `command`.
    pub environment: BTreeMap<String, String>,
    _doors: [Door; 2],
}

struct Through(SocketAddr);

impl Answers for Through {
    async fn answer(self: Arc<Self>, mut stream: Box<dyn Stream>) {
        // The program inside sees a closed connection, and tries again.
        if let Ok(mut hub) = TcpStream::connect(self.0).await {
            copy_bidirectional(&mut stream, &mut hub).await.ok();
        }
    }
}

impl Exit {
    /// Where a sandbox finds its hub.
    pub fn hub_url() -> String {
        format!("http://127.0.0.1:{TOOLS_PORT}")
    }

    /// Puts the sockets into `folder`, which is at `seen_at` inside. The runner there needs all of the hub's API for
    /// machines, so it gets a connection to `hub`, where only its token counts.
    pub async fn open(
        rules: Rules,
        hub: SocketAddr,
        folder: &Path,
        seen_at: &str,
        home: &Path,
        command: &[String],
    ) -> Result<Self> {
        let named = rules.credentials.iter().flat_map(|credential| &credential.variables);
        let mut environment: BTreeMap<_, _> =
            named.map(|name| (name.clone(), NO_SECRET.to_owned())).collect();
        let (opener, trusted) = Opener::new(None).await?;
        fs::write(folder.join("certificates.pem"), trusted).await?;
        for name in trusted_in()? {
            environment.insert(name, format!("{seen_at}/certificates.pem"));
        }
        environment.extend(surroundings(home, (Path::new("/tmp"), &[]), PROXY_PORT));
        let doors = [
            Door::named(&folder.join("proxy"), Arc::new(Proxy { rules, opener: Some(opener), trial: None }))
                .await?,
            Door::named(&folder.join("hub"), Arc::new(Through(hub))).await?,
        ];
        let doors_inside =
            vec![(PROXY_PORT, format!("{seen_at}/proxy")), (TOOLS_PORT, format!("{seen_at}/hub"))];
        let inside = Inside { doors: doors_inside, command: command.into(), ..Inside::default() };
        environment.insert(INSIDE.into(), inside.as_text()?);
        Ok(Self { environment, _doors: doors })
    }
}
