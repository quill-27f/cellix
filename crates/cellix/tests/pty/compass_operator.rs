use super::Screen;
use serde_json::{Value, json};
use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn compass_tracks_approved_revisions_coordination_and_historical_outcome_evidence() {
    let workspace = tempfile::tempdir().unwrap();
    let isolated = tempfile::tempdir().unwrap();
    let root = workspace.path();
    let home = isolated.path();
    let config = home.join("config");
    let cache = home.join("cache");
    let env = [
        ("HOME", home),
        ("XDG_CONFIG_HOME", config.as_path()),
        ("XDG_CACHE_HOME", cache.as_path()),
    ];
    let command = |args: &[&str]| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_cellix"));
        cmd.args(args).current_dir(root).envs(env);
        cmd
    };
    let read = |args: &[&str]| {
        let out = command(args).output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    let confirm = |args: &[&str], prompt, input: &[u8]| {
        let mut screen = Screen::start_with(root, args, &env);
        screen.wait_for(prompt);
        screen.send(input);
        screen.wait_exit();
    };
    let proposal =
        cellix::harness::preview("Verify import totals", &[], &["Match the fixture"], None)
            .unwrap();
    cellix::harness::save(root, &proposal).unwrap();
    assert!(command(&["compass", "track"]).status().unwrap().success());
    std::fs::write(
        root.join("validation.txt"),
        "fixture and import both total 42",
    )
    .unwrap();
    let mut ui = Screen::start_with(root, &["validation.txt"], &env);
    ui.wait_for("both total 42");
    ui.send(b"\x1b[112;6u");
    ui.wait_for("Type to search");
    ui.send(b"Show Compass");
    ui.wait_for("View: Show Compass");
    ui.send(b"\r");
    ui.wait_for("THIS PROJECT");
    let contents = ui.contents();
    let (row, line) = contents
        .lines()
        .enumerate()
        .find(|(_, l)| l.contains("Brief"))
        .unwrap();
    let col = line[..line.find("Brief").unwrap()].chars().count() + 1;
    ui.send(format!("\x1b[<0;{col};{}M\x1b[<0;{col};{}m", row + 1, row + 1).as_bytes());
    ui.wait_for("Proposed objective");
    confirm(&["harness", "approve"], "Type approve", b"approve\r");
    ui.wait_for("Approved objective");
    // A chmod preserves the file's mtime. A formerly trusted record must
    // disappear from the live report until its private permissions are restored.
    use std::os::unix::fs::PermissionsExt;
    let record = std::fs::read_dir(home.join(".config/cellix/harness-revisions"))
        .unwrap()
        .flatten()
        .map(|f| f.path())
        .find(|p| p.extension().is_some_and(|ext| ext == "json"))
        .unwrap();
    let permissions = std::fs::metadata(&record).unwrap().permissions();
    std::fs::set_permissions(&record, std::fs::Permissions::from_mode(0o644)).unwrap();
    ui.wait_for("Harness approval");
    assert!(!ui.contents().contains("Approved objective"));
    std::fs::set_permissions(&record, permissions).unwrap();
    ui.wait_for("Approved objective");
    ui.close();
    ui.wait_exit();
    let history = read(&["harness", "revisions"]);
    let rev = history["head"].as_str().unwrap();
    let approved = read(&["compass", "--json"]);
    assert_eq!(approved[0]["harness"]["runtime"]["revision"], rev);
    assert_eq!(
        approved[0]["where_it_stands"],
        "Harness approved. No outcome accepted yet."
    );
    assert_eq!(approved[0]["harness"]["runtime"]["draft"], "matches");
    assert!(approved[0]["harness"]["runtime"]["lead"].is_null());
    let brief = || read(&["compass", "brief", "--json"]);
    let synthesis = |version: &Value| {
        let mut child = command(&["compass", "brief", "synthesize"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(
                json!({"version":1,"revision":version,"findings":[0]})
                    .to_string()
                    .as_bytes(),
            )
            .unwrap();
        child.wait_with_output().unwrap()
    };
    let before = brief();
    assert!(synthesis(&before["revision"]).status.success());
    assert_eq!(brief()["last_synthesis"]["revision"], before["revision"]);
    confirm(
        &[
            "harness",
            "transfer",
            "0",
            rev,
            "lead-1",
            "codex",
            "Coordinate imports",
        ],
        "Type confirm",
        b"confirm\r",
    );
    confirm(
        &[
            "harness",
            "availability",
            "1",
            rev,
            "rate-1",
            "claude",
            "unavailable",
            "Operator observed a rate limit",
        ],
        "Type confirm",
        b"confirm\r",
    );
    assert!(!synthesis(&before["revision"]).status.success());
    let updated = brief();
    assert!(
        updated["last_synthesis"]["narrative"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_ne!(before["revision"], updated["revision"]);
    let id = cellix_review::todos::add(
        root,
        "Validate importer",
        "developer",
        "developer",
        None,
        "",
    )
    .unwrap();
    read(&["harness", "pin", &id, rev]);
    cellix_review::todos::set(root, &id, cellix_review::todos::State::Done).unwrap();
    let review = |key: &str, verdict: &str, resolves: Option<&str>| {
        let mut args = vec![
            "harness",
            "review",
            "assign",
            key,
            &id,
            "reviewer",
            "validation.txt",
        ];
        if let Some(prior) = resolves {
            args.extend(["--resolves", prior]);
        }
        read(&args);
        let rpc = |args| super::assigned_review_rpc(root, home, "reviewer", args);
        let claim = rpc(json!({"action":"claim","key":key,"claim":"local"}));
        let hash = &claim["structuredContent"]["evidence"]["sha256"];
        assert!(hash.is_string());
        assert_eq!(
            rpc(
                json!({"action":"report","key":key,"claim":"local","evidence_sha256":hash,
            "verdict":verdict,"finding":"Reviewed the invoice reconciliation fixture."})
            )["structuredContent"]["status"],
            "reported"
        );
        hash.clone()
    };
    let old = review("z-original", "changes_requested", None);
    std::fs::write(root.join("validation.txt"), "42 invoices, all reconciled").unwrap();
    let corrected = review("a-corrected", "reviewed", Some("z-original"));
    assert_ne!(old, corrected);
    let mut checklist = read(&["harness", "acceptance", "checklist", &id]);
    for row in checklist["criteria"].as_array_mut().unwrap() {
        row["artifact"] = json!("validation.txt");
        row["explanation"] = json!("The fixture and imported records both sum to 42.");
    }
    std::fs::write(
        root.join("checklist.json"),
        serde_json::to_vec(&checklist).unwrap(),
    )
    .unwrap();
    confirm(
        &["harness", "accept", &id, "--evidence", "checklist.json"],
        "Type accept",
        b"accept\r",
    );
    let draft = cellix::harness::preview("Unapproved replacement", &[], &[], None).unwrap();
    std::fs::create_dir_all(root.join(".cellix")).unwrap();
    std::fs::write(
        root.join(cellix::harness::FILE_NAME),
        serde_json::to_vec(&draft).unwrap(),
    )
    .unwrap();
    std::fs::write(root.join("validation.txt"), "later bytes").unwrap();
    let report = &read(&["compass", "--json"])[0]["harness"];
    assert_eq!(report["state"], "approved");
    assert_eq!(report["objective"], "Verify import totals");
    let runtime = &report["runtime"];
    assert_eq!(runtime["draft"], "changed");
    assert_eq!(runtime["lead"], "codex");
    assert_eq!(runtime["provider_availability"]["claude"], "unavailable");
    assert_eq!(runtime["recent_coordination"][1]["request"], "rate-1");
    assert_eq!(
        runtime["recent_coordination"][0]["change"],
        json!({"kind":"transfer","provider":"codex"})
    );
    assert_eq!(
        runtime["recent_coordination"][1]["change"],
        json!({"kind":"availability","provider":"claude","status":"unavailable"})
    );
    assert_eq!(runtime["recent_outcomes"][0]["revision"], rev);
    assert_eq!(runtime["recent_outcomes"][0]["task"], id);
    let receipt = &runtime["recent_outcomes"][0];
    assert_eq!(receipt["artifacts"]["validation.txt"], corrected);
    assert_eq!(receipt["reviews"]["a-corrected"]["sha256"], corrected);
    assert_eq!(receipt["reviews"]["z-original"]["sha256"], old);
    assert_eq!(
        receipt["reviews"]["a-corrected"]["finding"],
        "Reviewed the invoice reconciliation fixture."
    );
    assert_eq!(
        receipt["reviews"]["z-original"]["verdict"],
        "changes_requested"
    );
    let plain = command(&["compass"]).output().unwrap();
    assert!(plain.status.success());
    let plain = String::from_utf8(plain.stdout).unwrap();
    assert!(plain.contains("changed since approval"));
    assert!(plain.contains("Accepted outcome (historical): Validate importer"));
    assert!(plain.contains("validation.txt"));
    let current = brief();
    // The drift is a decision for the operator: the Brief recommends it, citing the
    // changed file, even though other evidence from that file is withheld.
    let drift = current["brief"]["recommendations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["title"] == "Review the changed proposal")
        .cloned()
        .unwrap_or_else(|| panic!("{current}"));
    assert_eq!(drift["evidence"], json!([cellix::harness::FILE_NAME]));
    assert!(
        drift["reason"].as_str().unwrap().contains(&rev[..12]),
        "{drift}"
    );
    let findings = current["brief"]["findings"].as_array().unwrap();
    assert!(
        findings
            .iter()
            .any(|f| f["title"] == "Historical outcome acceptance"
                && f["evidence"] == json!(["validation.txt"]))
    );
    assert!(findings.iter().any(|f| {
        f["title"] == "Leadership and providers"
            && f["detail"]
                .as_str()
                .unwrap()
                .contains("Operator observed a rate limit")
    }));
    assert!(
        !current["brief"]["summary"]
            .as_str()
            .unwrap()
            .contains("Unapproved replacement")
    );
    assert!(synthesis(&current["revision"]).status.success());
}
