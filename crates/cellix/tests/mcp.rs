use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use serde_json::{Value, json};

fn exchange(root: &Path, share: bool, messages: &[Value]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cellix"));
    cmd.args(["mcp", "serve", "--workspace"]).arg(root);
    if share {
        cmd.arg("--share-preview");
    }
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
    std::os::unix::fs::symlink(outside.path(), dir.path().join(cellix::harness::FILE_NAME))
        .unwrap();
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
    assert_eq!(
        server["args"],
        json!([
            "mcp",
            "serve",
            "--workspace",
            dunce::canonicalize(dir.path()).unwrap()
        ])
    );
    assert!(Path::new(server["command"].as_str().unwrap()).is_absolute());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn an_attached_mcp_reader_picks_up_valid_edits_and_rejects_an_invalid_revision() {
    use std::io::{BufRead, BufReader};
    let project = tempfile::tempdir().unwrap();
    let path = project.path().join(cellix::harness::FILE_NAME);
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
    std::fs::write(path, "invalid").unwrap();
    assert!(read(4)["error"].is_object());
    drop(input);
    assert!(child.wait().unwrap().success());
}
