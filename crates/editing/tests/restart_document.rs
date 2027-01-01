use huxflux_artifacts::{Visitor, delete_version};
use huxflux_editing::News;

use crate::support::{Desk, PLAN};

#[tokio::test]
async fn what_the_user_deletes_does_not_stay_in_the_steps() {
    let secret = "password-1234";
    for is_off in [false, true] {
        let mut desk = Desk::with(&[("plan.md", format!("{PLAN}{secret}").as_bytes())]).await;
        let mut one = desk.joins("Laptop").await;
        let (all, length) = (one.shows().chars().count(), secret.len());
        one.text().delete(all - length, length).unwrap();
        one.doc.commit();
        one.sends(&desk).await.unwrap();
        desk.later(60).await;
        one.types(0, "a");
        one.sends(&desk).await.unwrap();
        one.hears_all().await;
        let (id, hash) = (desk.plan, desk.details().await.versions[0].hash.clone());
        desk.hub.write(move |tx| delete_version(tx, &Visitor::USER, id, &hash)).await.unwrap();
        if is_off {
            desk.restarts();
        }
        desk.catch_up().await;
        if !is_off {
            let heard = one.hears_all().await;
            assert!(matches!(heard.last(), Some(News::Closed { again: true, .. })), "{heard:?}");
        }
        assert!(!one.comes_back(&desk).await, "another document");
        assert_eq!(one.shows(), format!("a{PLAN}"), "nothing else is lost");
        let sql = "SELECT content FROM editing_documents";
        let kept: Vec<u8> = desk.hub.read(move |c| Ok(c.query_row(sql, [], |row| row.get(0))?)).await;
        assert!(!kept.windows(secret.len()).any(|part| part == secret.as_bytes()));
        assert_eq!(desk.text(3).await, format!("a{PLAN}"));
    }
}
