use crate::support::{as_agent, hub};
use huxflux_agents::{AllowedHarness, Choice, Choices, choices, choices_in, set_choices};
use huxflux_kernel::{AgentId, ProjectId};
use huxflux_policy::Caller;

#[tokio::test]
async fn a_project_can_differ_from_what_applies_everywhere() {
    let hub = hub();
    let project = ProjectId::generate();
    let set = async |caller, project, choices: Choices| {
        let done = hub.write(move |tx| set_choices(tx, caller, project, choices)).await;
        done.map_err(|error| error.code())
    };
    let default = Choice { account: None, harness: "claude".into(), model: None, effort: None };
    let general = Choices { default: Some(default.clone()), note: Some("Cheap ones".into()), allowed: None };
    let allowed = vec![AllowedHarness { accounts: None, harness: "claude".into(), models: None }];
    let own = Choices { allowed: Some(allowed), note: Some("Good ones".into()), default: None };
    let agent = as_agent(AgentId::generate());
    assert_eq!(set(agent, None, general.clone()).await, Err("user_only"));
    set(Caller::User, None, general.clone()).await.unwrap();
    set(Caller::User, Some(project), own.clone()).await.unwrap();

    let applies = hub.read(move |connection| choices_in(connection, Some(project))).await;
    assert_eq!(applies, Choices { default: Some(default), ..own.clone() });
    assert_eq!(hub.read(move |connection| choices(connection, Some(project))).await, own);
    let other = ProjectId::generate();
    assert_eq!(hub.read(move |connection| choices_in(connection, Some(other))).await, general);
    let nothing = Choices { allowed: Some(Vec::new()), ..Choices::default() };
    assert_eq!(set(Caller::User, None, nothing).await, Err("invalid_choices"));
    assert_eq!(hub.events_about("choices").await, ["choices.changed"]);
}
