//! A program that uses a credential, and tries to get hold of it.

use std::path::PathBuf;

use huxflux_protocol::Network;
use huxflux_sandbox::{Credential, Rules, Tool};
use huxflux_testkit::Service;
use tokio::fs;

use crate::support::{Machine, run_with, tool};

fn rules(service: &Service) -> Rules {
    let hosts = vec![service.host().parse().unwrap()];
    let variables = vec!["MY_TOKEN".into(), "HOME".into()];
    let credential =
        Credential::new(hosts, variables, "authorization", &format!("Bearer {}", service.token)).unwrap();
    Rules { network: Network::Nothing, credentials: vec![credential], ..Rules::default() }
}

async fn trusted(service: &Service, machine: &Machine) -> Tool {
    let file: PathBuf = machine.home.join("certificates.pem");
    fs::write(&file, &service.certificate).await.unwrap();
    Tool { certificates: Some(file), ..tool() }
}

#[tokio::test]
async fn a_service_gets_the_credential_and_the_program_never_sees_it() {
    let (machine, service) = (Machine::new().await, Service::start().await);
    let tool = trusted(&service, &machine).await;
    let host = service.host();
    // Two requests on one connection, and one that names another host.
    let script = format!(
        "curl -s --noproxy '' https://{host}/one https://{host}/two
         curl -s --noproxy '' -H 'Host: other.dev' -H 'Authorization: mine' -d body https://{host}/three
         curl -s --noproxy '' -X TRACE -o /dev/null -w '%{{http_code}}\\n' https://{host}/four
         curl -s --noproxy '*' https://{host}/five || echo closed
         env; exec 2>/dev/null; cat /proc/[0-9]*/environ /proc/[0-9]*/cmdline | tr '\\0' '\\n'; ls -R ~ /tmp
         cat $SSL_CERT_FILE; grep -raso 'huxflux_user_[0-9a-f]*' ~ /tmp; echo end"
    );
    let mut shell = machine.shell(&script);
    shell.rules = rules(&service);
    let output = run_with(&tool, shell).await;
    assert!(output.starts_with("reached\nreached\nreached\n405\nclosed\n"), "{output}");
    let token = &service.token;
    assert!(output.ends_with("end\n") && !output.contains(token), "{output}");
    assert!(output.contains("\nMY_TOKEN=set-outside\n") && !output.contains("HOME=set"), "{output}");
    assert!(output.contains("BEGIN CERTIFICATE") && !output.contains("PRIVATE KEY"), "{output}");

    let heard = service.heard();
    assert_eq!(heard.len(), 3, "{heard:?}");
    for (request, path) in heard.iter().zip(["GET /one", "GET /two", "POST /three"]) {
        assert!(request.starts_with(path), "{request}");
        assert!(request.contains(&format!("authorization: Bearer {token}\r\n")), "{request}");
        assert!(request.contains(&format!("host: {host}\r\n")), "{request}");
        assert!(!request.contains("other.dev") && !request.contains("mine"), "{request}");
    }
}

#[tokio::test]
async fn nobody_gets_the_credential_who_only_says_to_be_the_service() {
    let (machine, service) = (Machine::new().await, Service::start().await);
    let script =
        format!("curl -sp --noproxy '' https://{}/ -w '%{{http_connect}}'; echo end", service.host());
    let mut shell = machine.shell(&script);
    shell.rules = rules(&service);
    // The certificates of the system, which don't include the one of the service.
    let output = run_with(&tool(), shell).await;
    assert_eq!((output.as_str(), service.heard()), ("502end\n", Vec::new()));
}

#[tokio::test]
async fn the_service_of_the_harness_never_gets_one() {
    let (machine, service) = (Machine::new().await, Service::start().await);
    let tool = trusted(&service, &machine).await;
    let mut shell = machine.shell(&format!("curl -s --noproxy '' https://{}/", service.host()));
    shell.rules = rules(&service);
    shell.rules.harness = vec![service.host().parse().unwrap()];
    assert_eq!(run_with(&tool, shell).await, "reached\n");
    let heard = service.heard();
    assert!(heard.len() == 1 && !heard[0].contains(&service.token), "{heard:?}");
}

#[tokio::test]
async fn git_uses_a_credential_too() {
    let (machine, service) = (Machine::new().await, Service::start().await);
    let tool = trusted(&service, &machine).await;
    let mut shell = machine.shell(&format!("git ls-remote https://{}/app.git; echo end", service.host()));
    shell.environment.insert("no_proxy".into(), String::new());
    shell.environment.insert("NO_PROXY".into(), String::new());
    shell.rules = rules(&service);
    let output = run_with(&tool, shell).await;
    let heard = service.heard();
    assert!(
        heard[0].starts_with("GET /app.git/info/refs") && heard[0].contains(&service.token),
        "{output} {heard:?}"
    );
}
