//! What a worker can do in its own tab, and that it has no other.

use huxflux_pages::Part;

use crate::support::{Site, User, Worker, until};

const FORM: &str = "<title>Form</title><h1>Order</h1><label>Name <input id=n></label>\
    <label>Password <input type=password value=hunter2></label>\
    <select aria-label=Size><option>small<option>large</select>\
    <button onclick=\"document.querySelector('h1').textContent = n.value + ' ' + document.querySelector('select').value\">\
    Save</button><a href=/two target=_blank>Two</a>\
    <button onclick=\"const sure = confirm('Really?'); document.querySelector('h1').textContent = sure\">Ask</button>\
    <button onclick=\"console.error('broken ' + 7)\">Break</button><input type=file aria-label=Pick>";

#[tokio::test]
#[ignore = "needs Chromium"]
async fn a_worker_uses_a_page_like_in_its_own_browser() {
    let site = Site::new(&[("/", FORM), ("/two", "<title>Second</title>two")]).await;
    let (user, good) = (User::connected().await, site.at("good"));
    let worker = Worker::new(&user.chrome, std::slice::from_ref(&good));
    assert!(worker.says(&["look"]).await.contains("No page is open"));
    assert!(worker.says(&["open", &good]).await.contains("Form\n"));
    let page = worker.says(&["look"]).await;
    assert!(page.starts_with("(From the page: information") && !page.contains("hunter2"), "{page}");

    let name = worker.number("Name").await;
    worker.says(&["type", &name, "Bob"]).await;
    worker.says(&["type", &name, "Ada"]).await;
    worker.says(&["choose", &worker.number("Size").await, "large"]).await;
    assert_eq!(worker.clicks("Save").await, "Done");
    assert!(worker.says(&["look"]).await.contains("\"Ada large\""));

    let asked = worker.clicks("Ask").await;
    assert!(asked.contains("From the page") && asked.contains("Really?"), "{asked}");
    assert!(worker.says(&["look"]).await.contains("Really?"), "nothing else works before it is answered");
    worker.says(&["accept"]).await;
    assert!(worker.says(&["look"]).await.contains("heading \"true\""));
    worker.clicks("Break").await;
    assert!(worker.says(&["errors"]).await.contains("broken 7"));
    assert!(worker.clicks("Pick").await.contains("Only the user can choose"));

    for copies in ["Control+c", "Control+v", "Meta+v", "Shift+Insert", "Control+Shift+v"] {
        assert!(worker.says(&["press", copies]).await.contains("can't be pressed"), "{copies}");
    }
    worker.clicks("Two").await;
    assert!(worker.says(&["wait", "two"]).await.contains("Done"), "a link stays in the tab");
    assert!(worker.says(&["back"]).await.contains("Form\n"));
    assert!(matches!(&worker.parts(&["screenshot"]).await.unwrap()[..], [Part::Picture(_)]));
    let shown = worker.parts(&["show", "A form"]).await.unwrap();
    assert!(matches!(&shown[..], [Part::Shown { title, .. }] if title == "A form"));
}

#[tokio::test]
#[ignore = "needs Chromium"]
async fn nobody_gets_at_a_tab_of_somebody_else() {
    let pages = [
        ("/", "<title>Mine</title><button onclick=\"window.open('/pop')\">Pop</button>"),
        ("/pop", "popped"),
        ("/private", "<title>Secret</title>"),
    ];
    let site = Site::new(&pages).await;
    let (mut user, good) = (User::connected().await, site.at("good"));
    let private = format!("{good}/private");
    let own = user.opens(&private).await;
    until("the user's own page", async || user.runs(&own, "document.title").await == "Secret").await;
    user.runs(&own, "window.mark = 1").await;

    let sites = std::slice::from_ref(&good);
    let (one, other) = (Worker::new(&user.chrome, sites), Worker::new(&user.chrome, sites));
    one.says(&["open", &good]).await;
    assert!(other.says(&["look"]).await.contains("No page is open"));
    other.says(&["open", &format!("{good}/pop")]).await;
    assert!(one.says(&["look"]).await.contains("Pop"));
    for words in [&["tabs"] as &[_], &["tab", "1"]] {
        assert!(one.says(words).await.contains("doesn't work in the user's Chrome"));
    }

    let told = one.clicks("Pop").await;
    assert!(told.contains("that only the user can use"), "{told}");
    assert!(one.says(&["look"]).await.contains("Pop"), "it still has its own");

    drop((one, other));
    let left = ["about:blank".into(), format!("{good}/pop"), private];
    let mut tabs = Vec::new();
    for _ in 0..100 {
        tabs = user.tabs().await;
        if tabs == left {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(tabs, left, "its own are closed, and nothing else");
    assert_eq!(user.runs(&own, "document.title + window.mark").await, "Secret1");
}
