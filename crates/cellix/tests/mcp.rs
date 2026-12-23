use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use serde_json::{Value, json};

fn exchange(root: &Path, share: bool, messages: &[Value]) -> Output {
    exchange_with(
        root,
        if share { &["--share-preview"] } else { &[] },
        messages,
    )
}

fn exchange_with(root: &Path, flags: &[&str], messages: &[Value]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cellix"));
    cmd.args(["mcp", "serve", "--workspace"])
        .arg(root)
        .args(flags);
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    for message in messages {
        writeln!(input, "{message}").unwrap();
    }
    drop(input);
    child.wait_with_output().unwrap()
}

#[test]
fn stdio_client_can_only_read_explicitly_shared_workspace_resources() {
    let dir = tempfile::tempdir().unwrap();
    let proposal = cellix::harness::preview("Improve retrieval", &["science"], &[], None).unwrap();
    std::fs::create_dir_all(dir.path().join(".cellix")).unwrap();
    std::fs::write(
        dir.path().join(cellix::harness::FILE_NAME),
        serde_json::to_vec(&proposal).unwrap(),
    )
    .unwrap();
    let request =
        |id, method, params| json!({"jsonrpc":"2.0","id":id,"method":method,"params":params});
    let messages = [
        request(0, "resources/list", json!({})),
        request(
            1,
            "initialize",
            json!({"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"1"}}),
        ),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        request(2, "resources/list", json!({})),
        request(
            3,
            "resources/read",
            json!({"uri":"cellix://workspace/harness-preview"}),
        ),
        request(4, "resources/read", json!({"uri":"file:///etc/hosts"})),
        request(5, "tools/call", json!({"name":"agent.start"})),
        request(
            6,
            "resources/read",
            json!({"uri":"cellix://workspace/identity"}),
        ),
    ];
    for share in [false, true] {
        let output = exchange(dir.path(), share, &messages);
        assert!(output.status.success(), "{:?}", output.stderr);
        let replies: Vec<Value> = String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(replies.len(), 7);
        assert!(replies[0]["error"].is_object());
        assert_eq!(
            replies[1]["result"]["capabilities"],
            json!({"resources":{}})
        );
        assert_eq!(
            replies[2]["result"]["resources"].as_array().unwrap().len(),
            if share { 2 } else { 1 }
        );
        if share {
            let config: Value = serde_json::from_str(
                replies[3]["result"]["contents"][0]["text"]
                    .as_str()
                    .unwrap(),
            )
            .unwrap();
            assert_eq!(config["contract"]["objective"], "Improve retrieval");
        } else {
            assert!(replies[3]["error"].is_object());
        }
        assert!(replies[4]["error"].is_object());
        assert_eq!(replies[5]["error"]["code"], -32601);
        let identity: Value = serde_json::from_str(
            replies[6]["result"]["contents"][0]["text"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(
            dunce::canonicalize(identity["workspace"].as_str().unwrap()).unwrap(),
            dunce::canonicalize(dir.path()).unwrap()
        );
    }
}

#[cfg(unix)]
#[test]
fn a_linked_harness_preview_is_refused_before_mcp_initializes() {
    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::NamedTempFile::new().unwrap();
    let candidate = cellix::harness::preview("Private objective", &[], &[], None).unwrap();
    std::fs::write(outside.path(), serde_json::to_vec(&candidate).unwrap()).unwrap();
    let proposal = dir.path().join(cellix::harness::FILE_NAME);
    std::fs::create_dir_all(proposal.parent().unwrap()).unwrap();
    std::fs::hard_link(outside.path(), &proposal).unwrap();
    assert!(!exchange(dir.path(), true, &[]).status.success());
    std::fs::remove_file(&proposal).unwrap();
    std::os::unix::fs::symlink(outside.path(), &proposal).unwrap();
    assert!(!exchange(dir.path(), true, &[]).status.success());
    assert!(exchange(dir.path(), false, &[]).status.success());
}

#[test]
fn mcp_config_names_the_workspace_and_emits_separate_arguments() {
    let dir = tempfile::Builder::new()
        .prefix("project with spaces ")
        .tempdir()
        .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_cellix"))
        .args(["mcp", "config", "project-a", "--workspace"])
        .arg(dir.path())
        .output()
        .unwrap();
    assert!(output.status.success());
    let config: Value = serde_json::from_slice(&output.stdout).unwrap();
    let server = &config["mcpServers"]["project-a"];
    let mut args = vec![
        json!("mcp"),
        json!("serve"),
        json!("--workspace"),
        json!(dunce::canonicalize(dir.path()).unwrap()),
    ];
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let meta = std::fs::metadata(dir.path()).unwrap();
        args.extend([
            json!("--workspace-id"),
            json!(format!("{:x}.{:x}", meta.dev(), meta.ino())),
        ]);
    }
    assert_eq!(server["args"], json!(args));
    assert!(Path::new(server["command"].as_str().unwrap()).is_absolute());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn an_attached_mcp_reader_picks_up_valid_edits_and_rejects_an_invalid_revision() {
    use std::io::{BufRead, BufReader};
    let project = tempfile::tempdir().unwrap();
    let path = project.path().join(cellix::harness::FILE_NAME);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let save = |objective| {
        let proposal = cellix::harness::preview(objective, &[], &[], None).unwrap();
        std::fs::write(&path, serde_json::to_vec(&proposal).unwrap()).unwrap();
    };
    save("First objective");
    let mut child = Command::new(env!("CARGO_BIN_EXE_cellix"))
        .args(["mcp", "serve", "--workspace"])
        .arg(project.path())
        .arg("--share-preview")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    let mut receive = || {
        let mut line = String::new();
        output.read_line(&mut line).unwrap();
        serde_json::from_str::<Value>(&line).unwrap()
    };
    writeln!(input,"{}",json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"reader","version":"1"}}})).unwrap();
    assert!(receive()["result"].is_object());
    writeln!(
        input,
        "{}",
        json!({"jsonrpc":"2.0","method":"notifications/initialized"})
    )
    .unwrap();
    let mut read = |id| {
        writeln!(input,"{}",json!({"jsonrpc":"2.0","id":id,"method":"resources/read","params":{"uri":"cellix://workspace/harness-preview"}})).unwrap();
        receive()
    };
    let objective = |reply: Value| {
        let config: Value =
            serde_json::from_str(reply["result"]["contents"][0]["text"].as_str().unwrap()).unwrap();
        config["contract"]["objective"].as_str().unwrap().to_owned()
    };
    assert_eq!(objective(read(2)), "First objective");
    save("Revised objective");
    assert_eq!(objective(read(3)), "Revised objective");
    std::fs::write(&path, "invalid").unwrap();
    assert!(read(4)["error"].is_object());
    let other = tempfile::tempdir().unwrap();
    let private = other.path().join(cellix::harness::FILE_NAME);
    std::fs::create_dir_all(private.parent().unwrap()).unwrap();
    let unrelated = cellix::harness::preview("Unshared objective", &[], &[], None).unwrap();
    std::fs::write(&private, serde_json::to_vec(&unrelated).unwrap()).unwrap();
    std::fs::remove_file(&path).unwrap();
    std::fs::hard_link(&private, &path).unwrap();
    assert!(read(5)["error"].is_object());
    drop(input);
    assert!(child.wait().unwrap().success());
}

#[cfg(unix)]
#[test]
fn an_external_work_request_is_scoped_idempotent_and_visible_in_native_todos() {
    use cellix_review::todos;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let call = |name: &str, args: Value| json!({"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":name,"arguments":args}});
    let ask = |participant: &str, messages: &[Value]| {
        let mut rpc = vec![
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"client-supplied-name","version":"1"}}}),
            json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        ];
        rpc.extend_from_slice(messages);
        let output = exchange_with(root, &["--allow-work-requests", participant], &rpc);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str::<Value>(l).unwrap())
            .collect::<Vec<_>>()
    };
    let request = call(
        "request_work",
        json!({"key":"contrast","outcome":"Improve chart contrast","acceptance":["Check the selected chart in light and dark themes."]}),
    );
    let status = call("work_status", json!({"key":"contrast"}));
    let results = ask(
        "designer",
        &[request.clone(), request.clone(), status.clone()],
    );
    assert!(results[0]["result"]["capabilities"]["tools"].is_object());
    assert_eq!(results[1]["result"], results[2]["result"]);
    let parse = |v: &Value| {
        serde_json::from_str::<Value>(v["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
    };
    assert_eq!(parse(&results[3])["status"], "awaiting_approval");
    let items = todos::list(root);
    assert_eq!(items.len(), 1);
    assert!(items[0].description.contains("light and dark"));
    assert_eq!(items[0].source, "mcp:designer");
    let forbidden = ask("scientist", std::slice::from_ref(&status));
    assert_eq!(forbidden[1]["result"]["isError"], true);
    let collision = ask(
        "designer",
        &[call(
            "request_work",
            json!({"key":"contrast","outcome":"Something else","acceptance":["Check it"]}),
        )],
    );
    assert_eq!(collision[1]["result"]["isError"], true);
    todos::set(root, &items[0].id, todos::State::Done).unwrap();
    assert_eq!(
        parse(&ask("designer", std::slice::from_ref(&status))[1])["status"],
        "awaiting_validation"
    );
    todos::describe(root, &items[0].id, "Revised acceptance").unwrap();
    assert_eq!(
        parse(&ask("designer", std::slice::from_ref(&status))[1])["status"],
        "scope_changed"
    );
    todos::remove(root, &items[0].id).unwrap();
    assert_eq!(parse(&ask("designer", &[request])[1])["status"], "removed");
    assert!(todos::list(root).is_empty());
    todos::add_as(
        root,
        &items[0].id,
        todos::New {
            text: "Private replacement",
            source: "native",
            ..Default::default()
        },
    )
    .unwrap();
    let receipt = parse(&ask("designer", &[status])[1]);
    assert_eq!(receipt["status"], "removed");
    assert!(!receipt.to_string().contains("replacement"));
}

#[cfg(unix)]
#[test]
fn mcp_work_requests_reject_redirected_metadata_and_shared_file_links() {
    use cellix_review::todos::external::Participant;
    use std::{fs, os::unix::fs::symlink};
    let project = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    let metadata = project.path().join(".cellix");
    let private = elsewhere.path().join("unrelated");
    fs::write(&private, "").unwrap();
    let participant = Participant::new(project.path(), "reviewer").unwrap();
    let ask = || {
        participant.task(
            "review",
            Some(("Check the controls", &["Verify focus order".into()])),
        )
    };
    symlink(elsewhere.path(), &metadata).unwrap();
    assert!(ask().is_err());
    fs::remove_file(&metadata).unwrap();
    fs::create_dir(&metadata).unwrap();
    fs::hard_link(&private, metadata.join("todos.jsonl")).unwrap();
    assert!(ask().is_err());
    assert_eq!(fs::read_to_string(&private).unwrap(), "");
    fs::remove_file(metadata.join("todos.jsonl")).unwrap();
    fs::remove_file(metadata.join(".gitignore")).unwrap();
    fs::hard_link(&private, metadata.join(".gitignore")).unwrap();
    assert!(ask().is_err());
    assert_eq!(fs::read_to_string(&private).unwrap(), "");
    fs::remove_file(metadata.join(".gitignore")).unwrap();
    assert_eq!(ask().unwrap().status, "awaiting_approval");
    assert!(!elsewhere.path().join(".gitignore").exists());
}

#[cfg(unix)]
#[test]
fn external_work_can_be_recovered_at_the_journal_and_pending_limits() {
    use cellix_review::todos::external::Participant;
    let project = tempfile::tempdir().unwrap();
    let criteria = vec!["Review evidence".into()];
    let client = Participant::new(project.path(), "reviewer").unwrap();
    for key in ["one", "two", "three", "four", "five"] {
        client
            .task(key, Some(("Review output", &criteria)))
            .unwrap();
    }
    assert!(
        client
            .task("six", Some(("Review output", &criteria)))
            .is_err()
    );
    let file = project.path().join(".cellix/todos.jsonl");
    // Leading JSON whitespace leaves every event valid, and one byte free.
    let mut bytes = std::fs::read(&file).unwrap();
    let padding = 8 * 1024 * 1024 - bytes.len() - 1;
    let mut padded = vec![b' '; padding];
    padded.append(&mut bytes);
    std::fs::write(&file, &padded).unwrap();
    let second = Participant::new(project.path(), "second").unwrap();
    assert!(
        second
            .task("new", Some(("Review output", &criteria)))
            .is_err()
    );
    let reopened = Participant::new(project.path(), "reviewer").unwrap();
    assert_eq!(
        reopened
            .task("one", Some(("Review output", &criteria)))
            .unwrap()
            .status,
        "awaiting_approval"
    );
    assert_eq!(std::fs::read(file).unwrap(), padded);
}

#[test]
fn configuring_an_external_client_preserves_other_entries_and_refuses_changed_grants() {
    let owner = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    let config = owner.path().join("client.json");
    let run = |action: &str, extra: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_cellix"))
            .args(["mcp", action, "research", "--client-config"])
            .arg(&config)
            .arg("--workspace")
            .arg(project.path())
            .args(extra)
            .output()
            .unwrap()
    };
    let original = r#"{"clientPreferences":{"opaque":1.234567890123456789012345},"mcpServers":{"personal":{"command":"unrelated","args":["keep"]}}}"#;
    std::fs::write(&config, original).unwrap();
    assert!(run("install", &[]).status.success());
    let saved = std::fs::read_to_string(&config).unwrap();
    assert!(saved.contains("1.234567890123456789012345"));
    let value: Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(
        value["mcpServers"]["personal"],
        json!({"command":"unrelated","args":["keep"]})
    );
    assert!(run("install", &[]).status.success());
    assert!(run("check", &[]).status.success());
    assert!(!run("install", &["--share-preview"]).status.success());
    assert!(!run("disconnect", &["--share-preview"]).status.success());
    assert_eq!(std::fs::read_to_string(&config).unwrap(), saved);
    assert!(run("disconnect", &[]).status.success());
    assert!(run("disconnect", &[]).status.success());
    assert!(!run("check", &[]).status.success());
    let remaining: Value = serde_json::from_slice(&std::fs::read(&config).unwrap()).unwrap();
    assert_eq!(remaining, serde_json::from_str::<Value>(original).unwrap());
    let mut ambiguous = value.clone();
    let mut text = ambiguous["mcpServers"]["research"].to_string();
    text.insert_str(1, r#""command":"unrelated","#);
    ambiguous["mcpServers"]["research"] = Value::Null;
    let duplicate = ambiguous
        .to_string()
        .replace(r#""research":null"#, &format!(r#""research":{text}"#));
    std::fs::write(&config, &duplicate).unwrap();
    for action in ["check", "install", "disconnect"] {
        assert!(!run(action, &[]).status.success());
        assert_eq!(std::fs::read_to_string(&config).unwrap(), duplicate);
    }
    for input in [
        "{",
        "[]",
        r#"{"mcpServers":{},"mcpServers":{}}"#,
        r#"{"mcpServers":{"research":{"command":"another-client"}}}"#,
    ] {
        std::fs::write(&config, input).unwrap();
        assert!(!run("install", &[]).status.success());
        assert_eq!(std::fs::read_to_string(&config).unwrap(), input);
    }
}

#[test]
#[cfg(unix)]
fn an_installed_grant_refuses_a_replacement_workspace_at_the_same_path() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("client.json");
    let project = dir.path().join("project");
    std::fs::create_dir(&project).unwrap();
    let command = |verb| {
        Command::new(env!("CARGO_BIN_EXE_cellix"))
            .args(["mcp", verb, "local", "--client-config"])
            .arg(&config)
            .arg("--workspace")
            .arg(&project)
            .output()
            .unwrap()
    };
    assert!(command("install").status.success());
    assert!(command("check").status.success());
    let saved: Value = serde_json::from_slice(&std::fs::read(&config).unwrap()).unwrap();
    let server = &saved["mcpServers"]["local"];
    std::fs::rename(&project, dir.path().join("original")).unwrap();
    std::fs::create_dir(&project).unwrap();
    let launch = Command::new(server["command"].as_str().unwrap())
        .args(
            server["args"]
                .as_array()
                .unwrap()
                .iter()
                .map(|arg| arg.as_str().unwrap()),
        )
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(!launch.status.success());
    assert!(launch.stdout.is_empty());
    assert!(!command("check").status.success());
    assert!(command("disconnect").status.success());
    assert!(command("install").status.success());
    assert!(command("check").status.success());
}

#[cfg(unix)]
#[test]
fn shared_project_documents_resolve_only_granted_paths_and_page_one_version() {
    use std::os::unix::fs::symlink;
    let project = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let root = project.path();
    std::fs::create_dir(root.join("docs")).unwrap();
    let file = root.join("docs/plan.md");
    let original = "p".repeat(8191) + "🦀 end of plan";
    std::fs::write(&file, &original).unwrap();
    let uri = "cellix://workspace/documents/plan";
    let args = ["--share-document", "plan=docs/plan.md"];
    let get = |flags: &[&str], name: &str| {
        let messages = [
            json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"reader","version":"1"}}}),
            json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
            json!({"jsonrpc":"2.0","id":1,"method":"resources/list","params":{}}),
            json!({"jsonrpc":"2.0","id":2,"method":"resources/read","params":{"uri":name}}),
        ];
        let result = exchange_with(root, flags, &messages);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let out: Vec<Value> = std::str::from_utf8(&result.stdout)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        (out[1]["result"]["resources"].clone(), out[2].clone())
    };
    let (list, denied) = get(&[], uri);
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert!(denied["error"].is_object());
    let (list, response) = get(&args, uri);
    assert!(list.as_array().unwrap().iter().any(|r| r["uri"] == uri));
    let decode = |r: &Value| {
        serde_json::from_str::<Value>(r["result"]["contents"][0]["text"].as_str().unwrap()).unwrap()
    };
    let first = decode(&response);
    let next = first["next"].as_str().unwrap();
    let last = decode(&get(&args, next).1);
    assert_eq!(
        first["text"].as_str().unwrap().to_owned() + last["text"].as_str().unwrap(),
        original
    );
    assert!(last["next"].is_null());
    std::fs::write(&file, "A new decision supersedes this plan").unwrap();
    assert!(get(&args, next).1["error"].is_object());
    assert!(get(&args, "cellix://workspace/documents/../docs/plan.md").1["error"].is_object());
    let private = other.path().join("private.md");
    std::fs::write(&private, "PRIVATE_SENTINEL").unwrap();
    std::fs::remove_file(&file).unwrap();
    symlink(&private, &file).unwrap();
    assert!(get(&args, uri).1["error"].is_object());
    std::fs::remove_file(&file).unwrap();
    std::fs::hard_link(&private, &file).unwrap();
    assert!(get(&args, uri).1["error"].is_object());
    assert!(
        !exchange_with(root, &["--share-document", "plan=../private.md"], &[])
            .status
            .success()
    );
}

// Every test build stands in a home of its own (#166).
#[cfg(test)]
#[path = "../../test_env.rs"]
mod test_env;
