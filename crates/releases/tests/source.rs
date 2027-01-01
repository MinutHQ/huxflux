use huxflux_releases::{Channel, Key, Source};
use huxflux_testkit::{Releases, archive};
use serde_json::json;

const NOTHING: &[(&str, &[u8])] = &[("huxflux", b""), ("hux", b"")];

fn source(releases: &Releases) -> Source {
    Source::new(releases.place.clone(), vec![Key::new(&releases.key()).unwrap()]).unwrap()
}

async fn refused(source: &Source) -> &'static str {
    source.newest(Channel::Stable).await.unwrap_err().code()
}

#[tokio::test]
async fn a_signed_version_is_found_in_its_own_channel() {
    let releases = Releases::start().await;
    let source = source(&releases);
    assert!(source.newest(Channel::Stable).await.unwrap().is_none());
    releases.publish("stable", "1.2.0", NOTHING);
    releases.publish("beta", "1.3.0-beta.1", NOTHING);
    let (stable, signed) = source.newest(Channel::Stable).await.unwrap().unwrap();
    assert_eq!(source.read(&signed).unwrap(), stable, "a machine gets it from its hub");
    assert_eq!(stable.version.to_string(), "1.2.0");
    assert_eq!(stable.notes.first().unwrap().title, "Faster");
    let (beta, _) = source.newest(Channel::Beta).await.unwrap().unwrap();
    assert!(beta.version > stable.version, "{}", beta.version);
}

#[tokio::test]
async fn what_the_makers_did_not_sign_is_refused() {
    let (releases, others) = (Releases::start().await, Releases::start().await);
    let source = source(&releases);
    let release = releases.describe("stable", "1.2.0", &archive(NOTHING)).to_string();
    releases.put("server-stable/release.json", release.as_bytes());
    assert_eq!(refused(&source).await, "not_signed", "no signature at all");
    releases.put("server-stable/release.json.sig", others.sign(release.as_bytes()).as_bytes());
    assert_eq!(refused(&source).await, "not_signed", "signed by someone else");
    releases.put("server-stable/release.json.sig", releases.sign(release.as_bytes()).as_bytes());
    assert!(source.newest(Channel::Stable).await.unwrap().is_some());
    let changed = release.replace("1.2.0", "1.2.1");
    releases.put("server-stable/release.json", changed.as_bytes());
    assert_eq!(refused(&source).await, "not_signed", "changed after it was signed");
}

/// Otherwise whoever controls the server could give everybody the versions that are tried out less.
#[tokio::test]
async fn a_version_signed_for_another_channel_is_refused() {
    let releases = Releases::start().await;
    let beta = releases.describe("beta", "2.0.0-beta.1", &archive(NOTHING));
    releases.announce("stable", &beta);
    assert_eq!(refused(&source(&releases)).await, "wrong_channel");
}

/// A later version of Huxflux says more in there, and an older one still has to update.
#[tokio::test]
async fn what_an_older_program_does_not_know_is_ignored() {
    let releases = Releases::start().await;
    let mut release = releases.describe("stable", "1.2.0", &archive(NOTHING));
    *release.pointer_mut("/notes").unwrap() = json!([{ "title": "A", "text": "B", "picture": "c.png" }]);
    release.as_object_mut().unwrap().insert("later".into(), json!({ "a": 1 }));
    releases.announce("stable", &release);
    assert!(source(&releases).newest(Channel::Stable).await.unwrap().is_some());
}

#[tokio::test]
async fn a_new_key_can_take_over() {
    let (releases, next) = (Releases::start().await, Releases::start().await);
    releases.publish("stable", "1.2.0", NOTHING);
    let keys = [&next, &releases].map(|one| Key::new(&one.key()).unwrap());
    let source = Source::new(releases.place.clone(), keys.to_vec()).unwrap();
    assert!(source.newest(Channel::Stable).await.unwrap().is_some());
}

#[tokio::test]
async fn it_only_comes_over_a_safe_connection() {
    let key = Key::new(&Releases::start().await.key()).unwrap();
    let source = |place: &str| Source::new(place.parse().unwrap(), vec![key.clone()]);
    assert_eq!(source("http://example.com/").err().unwrap().code(), "invalid_source");
    assert!(source("https://example.com/updates").is_ok());
    assert_eq!(Key::new("no key").err().unwrap().code(), "invalid_key");
}

#[tokio::test]
async fn a_server_that_is_away_is_told_apart_from_no_update() {
    let releases = Releases::start().await;
    let key = Key::new(&releases.key()).unwrap();
    let nobody = Source::new("http://127.0.0.1:1/".parse().unwrap(), vec![key]).unwrap();
    assert_eq!(refused(&nobody).await, "updates_unreachable");
}
