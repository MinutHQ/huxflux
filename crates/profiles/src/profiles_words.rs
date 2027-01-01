//! Says what limits mean, so that every app tells the user the same. Pure.

use huxflux_protocol::{AccessLevel, Browser, Limits, Network, RunsIn};

/// Longer lists are shown shortened. The profile has all of it.
const SHOWN: usize = 5;

pub(crate) fn meaning(limits: &Limits) -> Vec<String> {
    let mut meaning = without_browser(limits);
    for secret in &limits.readable {
        meaning.push(format!(
            "Its programs read {} from {}, so it can read that too.",
            secret.name, secret.variable
        ));
    }
    meaning.extend(match limits.browser {
        Browser::None => None,
        Browser::Own => {
            Some("It can open web pages in a browser of its own on its machine, without any of your logins.".into())
        }
        Browser::Chrome => Some(
            "It can use a tab of its own in your Chrome. On the sites that you allow, it can do everything that you can \
             do there, in your name."
                .into(),
        ),
    });
    meaning
}

fn without_browser(limits: &Limits) -> Vec<String> {
    if limits.is_unlimited() {
        return vec![
            "It can do everything that you can on its machine: read and change all your files, use your passwords \
             and reach every network."
                .into(),
        ];
    }
    let mut meaning = match limits.runs_in {
        RunsIn::Machine => on_machine(limits),
        RunsIn::LocalSandbox => {
            vec!["It runs in a sandbox on your computer, and sees none of your files there.".to_owned()]
        }
        RunsIn::CloudSandbox => {
            vec!["It runs in a sandbox at a cloud service, away from your computer.".to_owned()]
        }
    };
    meaning.push(if limits.level == AccessLevel::Full {
        "It can do everything in that sandbox, and reach what the sandbox can: at most the whole internet, and \
         nothing on your own network unless you opened it for the sandbox."
            .into()
    } else {
        network(&limits.network)
    });
    for credential in &limits.credentials {
        let hosts: Vec<_> = credential.hosts.iter().map(ToString::to_string).collect();
        let (name, hosts) = (&credential.name, listed(&hosts));
        meaning.push(format!("It can use {name} as you at {hosts}, without seeing the password."));
    }
    meaning.push("It uses the login of its harness in that place, and could read it.".into());
    meaning
}

fn on_machine(limits: &Limits) -> Vec<String> {
    let mut meaning = vec!["It runs on its machine, but sees only what is listed here.".to_owned()];
    meaning.push(match limits.change.as_slice() {
        [] => "It can change only its workspace.".into(),
        folders => format!("It can change its workspace and {}.", listed(folders)),
    });
    if !limits.read.is_empty() {
        meaning.push(format!("It can read {}.", listed(&limits.read)));
    }
    meaning
}

fn network(network: &Network) -> String {
    let own = "the service of its own harness";
    match network {
        Network::Hosts(hosts) if !hosts.is_empty() => {
            let hosts: Vec<_> = hosts.iter().map(ToString::to_string).collect();
            format!("It can reach {own} and {}. It could send your code to these.", listed(&hosts))
        }
        Network::Nothing | Network::Hosts(_) => format!("On the internet, it can reach only {own}."),
        Network::Everything => {
            "It can reach the whole internet, so it could send your code anywhere. Your own network is closed."
                .into()
        }
    }
}

fn listed(items: &[String]) -> String {
    let more = items.len().saturating_sub(SHOWN);
    let shown = items.iter().take(SHOWN).map(String::as_str).collect::<Vec<_>>();
    match (shown.split_last(), more) {
        (Some((last, [])), 0) => (*last).to_owned(),
        (Some((last, others)), 0) => format!("{} and {last}", others.join(", ")),
        _ => format!("{} and {more} more", shown.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use huxflux_kernel::CredentialId;
    use huxflux_protocol::UsedCredential;

    use super::*;

    #[test]
    fn it_says_what_an_agent_can_do() {
        let folders = |count: usize| (0..count).map(|number| format!("~/{number}")).collect::<Vec<_>>();
        let network = Network::Hosts(vec!["a.dev".parse().unwrap()]);
        let credentials = vec![UsedCredential {
            id: CredentialId::generate(),
            version: 1,
            name: "Packages".into(),
            hosts: vec!["b.dev".parse().unwrap()],
            variables: Vec::new(),
        }];
        let limits = Limits {
            runs_in: RunsIn::Machine,
            level: AccessLevel::Limited,
            read: folders(7),
            change: folders(2),
            network,
            credentials,
            readable: Vec::new(),
            browser: Browser::Own,
        };
        let text = meaning(&limits).join(" ");
        assert!(text.contains("change its workspace and ~/0 and ~/1."), "{text}");
        assert!(text.contains("read ~/0, ~/1, ~/2, ~/3, ~/4 and 2 more."), "{text}");
        assert!(text.contains("harness and a.dev."), "{text}");
        assert!(text.contains("use Packages as you at b.dev, without"), "{text}");
        assert!(text.contains("a browser of its own"), "{text}");
        let chrome = meaning(&Limits { browser: Browser::Chrome, ..limits }).concat();
        assert!(chrome.contains("in your name") && !chrome.contains("browser of its own"), "{chrome}");
        let full = meaning(&Limits::full(RunsIn::Machine)).concat();
        assert!(full.contains("everything") && !full.contains("browser"));
        assert!(meaning(&Limits::default()).concat().contains("reach only"));
    }
}
