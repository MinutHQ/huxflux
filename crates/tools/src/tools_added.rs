//! The standard for tools that are not part of the hub's own code. They are saved, so that agents keep the same list
//! while whoever answers them is away.

use huxflux_kernel::{Error, ProjectId, Result};
use huxflux_policy::Subject;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::ToSchema;

use crate::tools_model::{Definition, Role};

/// The user sees these when asked, so there is no use for more.
const MAX_ARGUMENTS: usize = 64 * 1024;
const MAX_SHOWN: usize = 500;

/// Every conversation that has it pays for this text, so keep it short.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AddedTool {
    pub name: String,
    pub description: String,
    /// A JSON Schema of an object.
    #[serde(default = "nothing")]
    pub input: Value,
}

fn nothing() -> Value {
    json!({ "type": "object" })
}

/// Which agents get added tools. Without limits, all of them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields, default)]
#[schema(as = ToolAudience)]
pub struct Audience {
    pub leaders_only: bool,
    /// Only agents in this project.
    pub project: Option<ProjectId>,
}

/// A call that was allowed.
#[derive(Clone, Debug, PartialEq)]
pub struct AddedCall {
    pub source: String,
    pub name: String,
    pub arguments: Value,
    pub agent: Subject,
}

/// Answers the calls of added tools.
#[async_trait::async_trait]
pub trait Outside: Send + Sync + 'static {
    /// Must end by itself. The text of an error goes to the agent, so it has to say whether anything was done.
    async fn answer(&self, call: AddedCall) -> Result<String>;
}

impl AddedTool {
    pub fn check(&self) -> Result<()> {
        self.definition().check()
    }

    /// As agents get it.
    pub fn described(&self) -> Value {
        self.definition().described()
    }

    fn definition(&self) -> Definition {
        let Self { name, description, input } = self.clone();
        Definition { name, description, input, roles: Role::ALL.into() }
    }
}

/// What an approval covers: this tool with exactly these arguments. Also returns what the user reads.
pub(crate) fn target(name: &str, arguments: &Value) -> Result<(String, String)> {
    let arguments = arguments.to_string();
    if arguments.len() > MAX_ARGUMENTS {
        let text = format!("The arguments of {name} are too long. It takes at most {MAX_ARGUMENTS} bytes.");
        return Err(Error::invalid("arguments_too_long", text));
    }
    let shown: String = arguments.chars().take(MAX_SHOWN).collect();
    let more = arguments.chars().count().saturating_sub(MAX_SHOWN);
    let rest = if more > 0 { format!("… and {more} more characters") } else { String::new() };
    Ok((format!("{name} {arguments}"), format!("Use {name} with {shown}{rest}")))
}

pub(crate) fn nobody_answers() -> Error {
    Error::conflict("tool_unavailable", "Not done: nothing answers this tool now.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_user_sees_that_something_is_left_out() {
        let (target, shown) = target("notes_add", &json!({ "text": "ö".repeat(600) })).unwrap();
        assert_eq!(target.matches('ö').count(), 600, "an approval covers all of it");
        assert!(shown.starts_with("Use notes_add with {\"text\":\"ö") && shown.ends_with("more characters"));
        assert!(super::target("notes_add", &json!({ "text": "x".repeat(MAX_ARGUMENTS) })).is_err());
    }
}
