//! Describes what the API has in places that stay open for more, such as the content of events.

use std::collections::BTreeMap;

use huxflux_access::AccessEvent;
use huxflux_agents::AgentEvent;
use huxflux_artifacts::ArtifactEvent;
use huxflux_attention::AttentionEvent;
use huxflux_connections::ConnectionEvent;
use huxflux_crashes::CrashEvent;
use huxflux_decisions::DeciderEvent;
use huxflux_exchange::ExchangeEvent;
use huxflux_importer::ImportEvent;
use huxflux_machines::MachineEvent;
use huxflux_notifications::NotificationEvent;
use huxflux_plugins::PluginEvent;
use huxflux_policy::PolicyEvent;
use huxflux_previews::PreviewEvent;
use huxflux_profiles::ProfileEvent;
use huxflux_projects::ProjectEvent;
use huxflux_protocol::{KnownEntry, KnownQuestion};
use huxflux_pulls::PullEvent;
use huxflux_remote::RemoteEvent;
use huxflux_sandboxes::SandboxEvent;
use huxflux_sites::SiteEvent;
use huxflux_store::Happened;
use huxflux_tasks::TaskEvent;
use huxflux_updates::UpdateEvent;
use huxflux_usage::UsageEvent;
use huxflux_workspaces::WorkspaceEvent;
use serde_json::Value;
use utoipa::{
    ToSchema,
    openapi::{
        Components, Discriminator, Ref, RefOr, Schema,
        schema::{OneOf, OneOfBuilder},
    },
};

const EVENTS: &str = "What an event has in `data`, by its `type`. Read each as an `Event` first. If its `type` is here, \
                      it fits this too. Ignore all others, because newer hubs have more.";
const ENTRIES: &str = "What an entry has in `content`, by its `kind`. Read each as an `Entry` first, or as the `data` of \
                       an event. If its `kind` is here, it fits this too. Show nothing for others, because newer hubs \
                       have more.";
const QUESTIONS: &str = "What a question has in `content`, by its `kind`. Newer hubs can have more. Say then that the \
                         user must update the app.";

/// Adds them to what the addresses of the API describe by themselves.
pub(crate) fn describe(components: &mut Components) {
    let mut events = Kinds::new("type", "Event");
    events.add_events::<AccessEvent>();
    events.add_events::<AgentEvent>();
    events.add_events::<ArtifactEvent>();
    events.add_events::<AttentionEvent>();
    events.add_events::<ConnectionEvent>();
    events.add_events::<CrashEvent>();
    events.add_events::<DeciderEvent>();
    events.add_events::<ExchangeEvent>();
    events.add_events::<ImportEvent>();
    events.add_events::<MachineEvent>();
    events.add_events::<NotificationEvent>();
    events.add_events::<PluginEvent>();
    events.add_events::<PolicyEvent>();
    events.add_events::<PreviewEvent>();
    events.add_events::<ProfileEvent>();
    events.add_events::<ProjectEvent>();
    events.add_events::<PullEvent>();
    events.add_events::<RemoteEvent>();
    events.add_events::<SandboxEvent>();
    events.add_events::<SiteEvent>();
    events.add_events::<TaskEvent>();
    events.add_events::<UpdateEvent>();
    events.add_events::<UsageEvent>();
    events.add_events::<WorkspaceEvent>();
    events.describe("KnownEvent", EVENTS, components);
    let mut entries = Kinds::new("kind", "Entry");
    entries.add::<KnownEntry>();
    entries.describe("KnownEntry", ENTRIES, components);
    let mut questions = Kinds::new("kind", "Question");
    questions.add::<KnownQuestion>();
    questions.describe("KnownQuestion", QUESTIONS, components);
}

/// One schema with a name for each kind, so that programs which make types from the description get one for each.
struct Kinds {
    tag: &'static str,
    suffix: &'static str,
    all: BTreeMap<String, RefOr<Schema>>,
    /// What those refer to.
    others: Vec<(String, RefOr<Schema>)>,
}

impl Kinds {
    const fn new(tag: &'static str, suffix: &'static str) -> Self {
        Self { tag, suffix, all: BTreeMap::new(), others: Vec::new() }
    }

    fn add_events<T: Happened + ToSchema>(&mut self) {
        self.add::<T>();
    }

    fn add<T: ToSchema>(&mut self) {
        T::schemas(&mut self.others);
        let RefOr::T(Schema::OneOf(OneOf { items, .. })) = T::schema() else { return };
        for item in items {
            let known = serde_json::to_value(&item).unwrap_or_default();
            if let Some(kind) = kind_of(&known, self.tag) {
                self.all.insert(kind, item);
            }
        }
    }

    fn describe(self, name: &str, description: &str, components: &mut Components) {
        let schemas = &mut components.schemas;
        for (name, schema) in self.others {
            schemas.entry(name).or_insert(schema);
        }
        let (mut all, mut mapping) = (OneOfBuilder::new().description(Some(description)), Vec::new());
        for (kind, schema) in self.all {
            let name = format!("{}{}", joined(&kind), self.suffix);
            let place = Ref::from_schema_name(&name);
            mapping.push((kind, place.ref_location.clone()));
            all = all.item(place);
            schemas.insert(name, schema);
        }
        let all = all.discriminator(Some(Discriminator::with_mapping(self.tag, mapping)));
        schemas.insert(name.into(), all.into());
    }
}

/// The only value that its tag can have.
fn kind_of(schema: &Value, tag: &str) -> Option<String> {
    // With fields of its own beside the tag, it is in two parts.
    let parts = schema
        .get("allOf")
        .and_then(|parts| parts.as_array())
        .cloned()
        .unwrap_or_else(|| vec![schema.clone()]);
    let place = format!("/properties/{tag}/enum/0");
    parts.iter().find_map(|part| part.pointer(&place)?.as_str().map(ToOwned::to_owned))
}

/// `agent.limit_changed` becomes `AgentLimitChanged`.
fn joined(kind: &str) -> String {
    let big = |word: &str| {
        let mut letters = word.chars();
        letters.next().into_iter().flat_map(char::to_uppercase).chain(letters).collect::<String>()
    };
    kind.split(['.', '_']).map(big).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_name_is_taken_twice() {
        let mut components = Components::default();
        describe(&mut components);
        let text = serde_json::to_value(&components).unwrap();
        for (name, tag) in [("KnownEvent", "type"), ("KnownEntry", "kind"), ("KnownQuestion", "kind")] {
            let mapping = text["schemas"][name]["discriminator"]["mapping"].as_object().unwrap();
            assert!(mapping.len() > 1, "{name}");
            for (kind, place) in mapping {
                let name = place.as_str().unwrap().rsplit('/').next().unwrap();
                let schema = &text["schemas"][name];
                assert_eq!(kind_of(schema, tag).as_ref(), Some(kind), "{name} is something else too");
            }
        }
    }

    #[test]
    fn names_are_joined() {
        assert_eq!(joined("agent.limit_changed"), "AgentLimitChanged");
    }
}
