//! Each answer is a request that the API describes, once the user has said what it asks for.

use boon::{Compiler, Schemas};
use huxflux_attention::{Answer, Need, Takes};
use huxflux_kernel::{AgentId, CredentialId, MachineId, RepositoryId};
use serde_json::{Value, json};

const DESCRIPTION: &str = include_str!("../../../hub/openapi.json");

pub(crate) fn check(needs: &[Need]) {
    if needs.iter().all(|need| need.answers.is_empty()) {
        return;
    }
    let api: Value = serde_json::from_str(DESCRIPTION).unwrap();
    let (mut compiler, mut schemas) = (Compiler::new(), Schemas::new());
    compiler.add_resource("api.json", api.clone()).unwrap();
    for answer in needs.iter().flat_map(|need| &need.answers) {
        let (path, method) = (path(&api, answer), json!(answer.method).as_str().unwrap().to_lowercase());
        let request = api.pointer(&format!("/paths/{}/{method}", path.replace('/', "~1")));
        if request.unwrap_or_else(|| panic!("{answer:?}")).get("requestBody").is_none() {
            continue;
        }
        let path = path.replace('/', "~1").replace('{', "%7B").replace('}', "%7D");
        let place = format!("paths/{path}/{method}/requestBody/content/application~1json/schema");
        let schema = compiler.compile(&format!("api.json#/{place}"), &mut schemas).unwrap();
        let body = filled(answer);
        schemas.validate(&body, schema).unwrap_or_else(|error| panic!("{}: {body}: {error:#}", answer.label));
    }
}

fn path(api: &Value, answer: &Answer) -> String {
    let address: Vec<_> = answer.address.split('?').next().unwrap().split('/').collect();
    let fits = |path: &&String| {
        let parts: Vec<_> = path.split('/').collect();
        let same = |(known, part): (&&str, &&str)| known.starts_with('{') || known == part;
        parts.len() == address.len() && parts.iter().zip(&address).all(same)
    };
    let found = api["paths"].as_object().unwrap().keys().find(fits);
    found.unwrap_or_else(|| panic!("{} isn't in the API", answer.address)).clone()
}

fn filled(answer: &Answer) -> Value {
    let mut body = answer.body.clone().unwrap();
    for input in &answer.inputs {
        let (place, name) = input.at.rsplit_once('/').unwrap();
        let said = match &input.takes {
            Takes::Text {} | Takes::Harness {} => json!("x"),
            Takes::Number { at_least } => json!(at_least),
            Takes::Choice { options } => options.first().unwrap().value.clone(),
            Takes::Form { .. } => json!({}),
            Takes::Agent {} => json!(AgentId::generate()),
            Takes::Machine {} => json!(MachineId::generate()),
            Takes::Repository {} => json!(RepositoryId::generate()),
            Takes::Credential {} => json!(CredentialId::generate()),
            Takes::NewCredential { suggested } => json!(suggested),
        };
        body.pointer_mut(place).unwrap().as_object_mut().unwrap().insert(name.into(), said);
    }
    body
}
