use cellix::harness_revisions::external::{self, Role};
use std::io;
use std::path::Path;

pub(super) fn command(args: &[&str]) -> io::Result<String> {
    let root = super::workspace_root(None)?;
    let value = match args {
        ["authorize", id, name, provider, role, options @ ..] => {
            let role = match *role {
                "lead" => Role::Lead,
                "worker" => Role::Worker,
                "both" => Role::Both,
                _ => return Err(io::Error::other("choose lead, worker or both")),
            };
            let mut capabilities = Vec::new();
            let mut checkout = None;
            for pair in options.chunks(2) {
                match pair {
                    ["--capability", value] => capabilities.push((*value).into()),
                    ["--worktree", path] if checkout.is_none() => checkout = Some(Path::new(path)),
                    _ => {
                        return Err(io::Error::other(
                            "give each capability or the selected checkout",
                        ));
                    }
                }
            }
            let scope = external::prepare(
                &root,
                id,
                name,
                provider,
                role,
                capabilities,
                checkout.unwrap_or(&root),
            )?;
            super::native::confirm(
                "Allow this configured client to participate in explicitly bound tasks? Pull shares the pinned contract, task context and scoped review findings. The client keeps its native permissions.",
                &serde_json::json!({"workspace":root,"scope":scope}),
            )?;
            let path = external::issue(&root, scope)?;
            serde_json::json!({"grant":id,"participant":name,"credential_file":path})
        }
        ["revoke", id] => {
            external::revoke(&root, id)?;
            serde_json::json!({"grant":id,"revoked":true})
        }
        ["list"] => external::list(&root)?,
        _ => return Err(io::Error::other(super::HARNESS_HELP)),
    };
    Ok(serde_json::to_string_pretty(&value)?)
}
