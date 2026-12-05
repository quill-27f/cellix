use cellix::harness_revisions::external::{Credential, Request};
use serde_json::{Value, json};
use std::io;
use std::path::Path;

pub(super) fn tool() -> Value {
    json!({"name":"assigned_work","description":"Read this participant's inbox or assignment status and worker results. Delegate, pull once, acknowledge, or finish with an optional worker-reported summary and artifact references. Use the existing attempt from the inbox. An uncertain offer requires reconciliation.",
        "inputSchema":{"type":"object","properties":{"operation":{"enum":["inbox","status","step"]},"action":{"enum":["delegate","pull","acknowledge","finish"]},
            "report":{"type":"object","properties":{"summary":{"type":"string","maxLength":512},"artifacts":{"type":"array","maxItems":3,"items":{"type":"string","maxLength":256}}},"required":["summary"],"additionalProperties":false},
            "task":{"type":"string","maxLength":256},"attempt":{"type":"integer","minimum":1}},"required":["operation"],"additionalProperties":false}})
}

pub(super) fn call(credential: &Credential, args: &Value) -> io::Result<Value> {
    let request: Request = serde_json::from_value(args.clone())
        .map_err(|_| io::Error::other("invalid worker request"))?;
    credential.work(Path::new("."), request)
}
