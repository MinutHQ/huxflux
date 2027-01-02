use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use huxflux_sdk::PageData;
use serde_json::{Value, json};

use crate::support::{ScriptedHub, app, keys};

const PATH: &str = "/v1/artifacts/a/data";

async fn hears(page: &PageData, asked: impl AsRef<[u8]>) -> Value {
    serde_json::from_str(&page.answer(&URL_SAFE_NO_PAD.encode(asked)).await).unwrap()
}

#[tokio::test]
async fn a_page_saves_nothing_before_its_user_agrees() {
    let (hub, folder) = (ScriptedHub::start().await, tempfile::tempdir().unwrap());
    let (_sdk, this) = app(folder.path(), &keys(), &hub.url()).await;
    let page = this.page_data("a", false);
    let declined = async |page: &PageData| {
        for act in ["add", "change", "remove"] {
            let heard = hears(page, json!({ "do": act, "agreed": true }).to_string()).await;
            assert_eq!(heard["error"]["code"], "declined", "{act}");
        }
    };
    declined(&page).await;
    for act in ["start", "list", "changes"] {
        assert_eq!(hears(&page, json!({ "do": act }).to_string()).await, json!({ "result": { "do": act } }));
    }
    assert_eq!(hub.asked(PATH), 3);

    let ask = || hears(&page, r#"{"do":"ask"}"#);
    let (answer, asked) = tokio::join!(ask(), page.wants_to_save());
    asked.unwrap();
    assert_eq!(answer, json!({ "result": null }), "the user is still deciding");
    declined(&page).await;
    page.decide(false);
    page.decide(true);
    assert_eq!(ask().await, json!({ "result": false }), "a no counts until the page is opened again");
    declined(&page).await;
    assert_eq!(hub.asked(PATH), 3, "the hub hears nothing of it");

    let again = this.page_data("a", false);
    again.decide(true);
    let before = this.page_data("a", true);
    for page in [again, before] {
        let heard = hears(&page, r#"{"do":"add"}"#).await;
        assert_eq!(heard["result"]["do"], "add");
    }
}

#[tokio::test]
async fn a_strange_question_never_reaches_the_hub() {
    let (hub, folder) = (ScriptedHub::start().await, tempfile::tempdir().unwrap());
    let (_sdk, this) = app(folder.path(), &keys(), &hub.url()).await;
    let page = this.page_data("a", false);
    for asked in ["", "1", "[]", "{}", r#"{"do":"publish"}"#, r#"{"do":["add"]}"#, r#"{"do":"ADD"}"#, "{"] {
        assert_eq!(hears(&page, asked).await["error"]["code"], "invalid", "{asked}");
    }
    let heard: Value = serde_json::from_str(&page.answer("../../v1/agents").await).unwrap();
    assert_eq!(heard["error"]["code"], "invalid");
    let large = json!({ "do": "list", "collection": "x".repeat(2 << 20) }).to_string();
    assert_eq!(hears(&page, large).await["error"]["code"], "invalid");
    // The hub could read the other one.
    let twice = hears(&page, r#"{"do":"add","do":"list"}"#).await;
    assert_eq!((twice, hub.asked(PATH)), (json!({ "result": { "do": "list" } }), 1));

    hub.now().refusal = Some((500, "internal"));
    assert_eq!(hears(&page, r#"{"do":"list"}"#).await["error"]["code"], "unavailable");
}
