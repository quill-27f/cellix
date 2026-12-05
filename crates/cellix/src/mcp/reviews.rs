use cellix::harness_revisions::reviews;
use serde::Deserialize;
use serde_json::{Value, json};
use std::io;
use std::path::Path;

pub(super) fn tool() -> Value {
    json!({"name":"review_assignment","description":"List, claim or report on a review explicitly assigned to this participant. Keep the claim key on retry. Findings require independent acceptance.",
        "inputSchema":{"type":"object","properties":{
            "action":{"type":"string","enum":["list","claim","read","report"]},"key":{"type":"string","maxLength":64},"claim":{"type":"string","maxLength":64},
            "verdict":{"type":"string","enum":["reviewed","changes_requested","inconclusive"]},"finding":{"type":"string","maxLength":4096},"evidence_sha256":{"type":"string","maxLength":64}
        },"required":["action"],"additionalProperties":false}})
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    List {},
    Claim {
        key: String,
        claim: String,
    },
    Read {
        key: String,
        claim: String,
    },
    Report {
        key: String,
        claim: String,
        verdict: reviews::Verdict,
        finding: String,
        evidence_sha256: String,
    },
}
pub(super) fn call(actor: &str, arguments: &Value) -> io::Result<Value> {
    let request: Request = serde_json::from_value(arguments.clone())
        .map_err(|_| io::Error::other("Invalid review request."))?;
    let root = Path::new(".");
    match request {
        Request::List {} => Ok(json!({"assigned":reviews::assigned(root,actor)?})),
        Request::Claim { key, claim } => Ok(serde_json::to_value(reviews::claim(
            root, &key, actor, &claim,
        )?)?),
        Request::Read { key, claim } => reviews::read_artifact(root, &key, actor, &claim),
        Request::Report {
            key,
            claim,
            verdict,
            finding,
            evidence_sha256,
        } => {
            reviews::submit(
                root,
                &key,
                actor,
                &claim,
                reviews::Finding {
                    verdict,
                    finding,
                    evidence_sha256,
                },
            )?;
            Ok(json!({"review":key,"status":"reported","acceptance":"unverified"}))
        }
    }
}
