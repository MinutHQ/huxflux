use huxflux_kernel::{Error, Result};
use huxflux_policy::{Attempted, Decision, Subject};
use serde_json::{Value, json};

/// What an agent is in its project. Decides which tools it sees.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Worker,
    WorkerWithTask,
    Leader,
}

impl Role {
    pub const ALL: [Self; 3] = [Self::Worker, Self::WorkerWithTask, Self::Leader];

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Worker => "worker",
            Self::WorkerWithTask => "worker_with_task",
            Self::Leader => "leader",
        }
    }
}

/// Who is calling, as the hub knows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Identity {
    pub(crate) subject: Subject,
    pub(crate) role: Role,
}

/// Every conversation of these roles pays for this text, so keep it short.
#[derive(Clone, Debug, PartialEq)]
pub struct Definition {
    pub name: String,
    pub description: String,
    /// A JSON Schema of an object.
    pub input: Value,
    pub roles: Vec<Role>,
}

impl Definition {
    pub(crate) fn check(&self) -> Result<()> {
        let is_name = |letter: char| letter.is_ascii_alphanumeric() || matches!(letter, '_' | '-');
        let has_name = (1..=64).contains(&self.name.len()) && self.name.chars().all(is_name);
        if !has_name || self.input.get("type") != Some(&json!("object")) {
            let text = format!("The tool {:?} needs a simple name and an object as input.", self.name);
            return Err(Error::invalid("invalid_tool", text));
        }
        Ok(())
    }

    /// As agents get it.
    pub fn described(&self) -> Value {
        json!({ "name": self.name, "description": self.description, "inputSchema": self.input })
    }
}

/// What the agent is told, and whether that is an error.
pub(crate) fn explain(result: Attempted<String>) -> (String, bool) {
    let decision = match result {
        Attempted::Done(text) => return (text, false),
        Attempted::NotAllowed(decision) => decision,
    };
    match decision {
        Decision::WaitingForUser(_) => {
            let text = "Not done yet: the user has to approve this and has been asked. You will get a message \
                        with the answer. Until then, do something else or end your turn.";
            (text.into(), false)
        }
        Decision::WaitingForGates(gates) => {
            let text = format!("Not done yet: this is allowed once these have passed: {}.", gates.join(", "));
            (text, false)
        }
        Decision::Declined => ("Not done: the user said no to this.".into(), true),
        Decision::Denied | Decision::Allowed => {
            ("Not done: the user's settings don't allow this.".into(), true)
        }
    }
}

#[cfg(test)]
mod tests {
    use huxflux_kernel::RequestId;

    use super::*;

    #[test]
    fn an_agent_never_takes_a_refusal_for_success() {
        assert_eq!(explain(Attempted::Done("ok".into())), ("ok".into(), false));
        for (decision, is_error) in [
            (Decision::WaitingForUser(RequestId::generate()), false),
            (Decision::WaitingForGates(vec!["tests".into(), "lint".into()]), false),
            (Decision::Declined, true),
            (Decision::Denied, true),
        ] {
            let (text, error) = explain(Attempted::NotAllowed(decision));
            assert!(text.starts_with("Not done"), "{text}");
            assert_eq!(error, is_error, "{text}");
        }
        let gates = Decision::WaitingForGates(vec!["tests".into(), "lint".into()]);
        assert!(explain(Attempted::NotAllowed(gates)).0.contains("tests, lint"));
    }

    #[test]
    fn a_definition_that_agents_could_not_use_is_refused() {
        let good = Definition {
            name: "start_project".into(),
            description: "Starts a project.".into(),
            input: json!({ "type": "object" }),
            roles: vec![Role::Worker],
        };
        assert!(good.check().is_ok());
        for name in ["", "start project", "stärt", &"x".repeat(65)] {
            assert!(Definition { name: name.into(), ..good.clone() }.check().is_err(), "{name}");
        }
        assert!(Definition { input: json!({ "type": "string" }), ..good }.check().is_err());
    }
}
