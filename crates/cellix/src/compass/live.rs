//! Live numbers from runs training on another machine. A run that trains elsewhere says where
//! in `runs/<name>/remote.json`: `{"ssh": "<host>", "path": "<its folder there>"}`, through
//! the person's own SSH setup (`~/.ssh/config`, their agent), never asking for a password; or
//! `{"sagemaker": "<job>", "region": "<region>", "s3": "s3://…/"}`, through their `aws` CLI.
//! While the run isn't finished here, its `results.json` is copied from there (what's there
//! taking the place of what's here, the fields only kept here staying) and the new lines of
//! its `history.jsonl` appended, never rewriting lines already copied. How each pull went is
//! kept in `.cellix/compass-remote.json`, which Compass shows beside the run.
//!
//! Nothing here runs unless a run has a `remote.json`: the file is the person's (or their
//! agent's) word that this run's files may be brought here.
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cellix_review::compass::scoreboard::{LIVE_STATE, Live};
use serde_json::{Map, Value};

/// Beside a run's results: where it trains.
pub const LINK: &str = "remote.json";
/// A run is pulled at most this often, whatever asks.
pub const PULL_EVERY: Duration = Duration::from_secs(120);
/// The most bytes taken from a remote file in one pull.
const MOST_BYTES: usize = 4 * 1024 * 1024;
/// Splits the results from the history in what one SSH call prints.
const SPLIT: &str = "\n--cellix-history--\n";

/// Where a run trains.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    Ssh {
        host: String,
        path: String,
    },
    SageMaker {
        job: String,
        region: Option<String>,
        s3: Option<String>,
    },
}

impl Source {
    /// As the run's detail says where it's copied from.
    pub fn words(&self) -> String {
        match self {
            Source::Ssh { host, .. } => host.clone(),
            Source::SageMaker { job, .. } => format!("SageMaker job {job}"),
        }
    }

    fn read(path: &Path) -> Option<Self> {
        let value: Value = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
        let text = |key: &str| {
            value
                .get(key)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty() && !s.chars().any(char::is_control))
                .map(String::from)
        };
        if let (Some(host), Some(path)) = (text("ssh"), text("path")) {
            // A host as SSH names it, never an option.
            let fine = !host.starts_with('-')
                && host
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"-_.:@%+[]".contains(&c));
            return fine.then_some(Source::Ssh { host, path });
        }
        let job = text("sagemaker")?;
        let fine = |s: &str| !s.starts_with('-');
        Some(Source::SageMaker {
            region: text("region").filter(|r| fine(r)),
            s3: text("s3").filter(|s| s.starts_with("s3://")),
            job: Some(job).filter(|j| fine(j))?,
        })
    }
}

/// The programs a pull runs: the person's own, or stand-ins in tests.
#[derive(Clone, Debug)]
pub struct Programs {
    pub ssh: PathBuf,
    pub aws: PathBuf,
}

impl Default for Programs {
    fn default() -> Self {
        Self {
            ssh: "ssh".into(),
            aws: "aws".into(),
        }
    }
}

/// A path for the remote shell, quoted: `~/` stays the remote home.
fn remote_path(directory: &str) -> String {
    let quote = |s: &str| format!("'{}'", s.replace('\'', "'\\''"));
    match directory.strip_prefix("~/") {
        Some(rest) => format!("\"$HOME\"/{}", quote(rest)),
        None if directory == "~" => "\"$HOME\"".to_owned(),
        None => quote(directory),
    }
}

/// Runs a program and gives what it printed, or why it couldn't.
fn run(mut command: Command) -> Result<Vec<u8>, String> {
    command.stdin(Stdio::null());
    let out = command
        .output()
        .map_err(|e| format!("couldn't start it: {e}"))?;
    if out.status.success() {
        Ok(out.stdout)
    } else {
        let said = String::from_utf8_lossy(&out.stderr);
        let line = said
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("");
        Err(if line.is_empty() {
            format!("it ended with {}", out.status)
        } else {
            line.trim().chars().take(200).collect()
        })
    }
}

/// Writes a file whole, so a read never sees half of it.
fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension("json.cellix-pull");
    fs::write(&tmp, bytes)?;
    fs::rename(&tmp, path)
}

/// The results as they'll stand here: what's there over what's here.
fn merged(here: &Path, there: Map<String, Value>) -> Map<String, Value> {
    let mut fields: Map<String, Value> = fs::read(here)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    for (key, value) in there {
        fields.insert(key, value);
    }
    fields
}

/// Appends the complete lines of `remote` past what's here, where what's here is where the
/// remote file started. Gives how many lines it added.
fn append_history(here: &Path, remote_from: usize, remote: &[u8]) -> Result<usize, String> {
    let had = fs::metadata(here).map_or(0, |m| m.len() as usize);
    if remote_from != had {
        return Err(
            "the remote history doesn't continue the copy here, so it was left as it is".into(),
        );
    }
    let Some(end) = remote.iter().rposition(|b| *b == b'\n') else {
        return Ok(0);
    };
    let lines = &remote[..=end];
    if lines.is_empty() {
        return Ok(0);
    }
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(here)
        .map_err(|e| e.to_string())?;
    file.write_all(lines).map_err(|e| e.to_string())?;
    Ok(lines.iter().filter(|b| **b == b'\n').count())
}

fn object(bytes: &[u8]) -> Option<Map<String, Value>> {
    match serde_json::from_slice(bytes).ok()? {
        Value::Object(fields) => Some(fields),
        _ => None,
    }
}

/// One run's pull over SSH: one connection, printing the results and then the history past
/// what's here.
fn pull_ssh(folder: &Path, host: &str, path: &str, programs: &Programs) -> Result<(), String> {
    let results = folder.join("results.json");
    let history = folder.join(cellix_review::compass::HISTORY);
    let had = fs::metadata(&history).map_or(0, |m| m.len());
    let script = format!(
        "cd {} || exit 3; cat results.json; printf '{}'; \
         if [ -f history.jsonl ]; then wc -c < history.jsonl; tail -c +{} history.jsonl | head -c {MOST_BYTES}; fi",
        remote_path(path),
        SPLIT.replace('\n', "\\n"),
        had + 1
    );
    let mut command = Command::new(&programs.ssh);
    command
        .args(["-T", "-o", "BatchMode=yes", "-o", "ConnectTimeout=8", "--"])
        .arg(host)
        .arg(script);
    let out = run(command)?;
    let text = out.as_slice();
    let split = SPLIT.as_bytes();
    let at = text
        .windows(split.len())
        .position(|w| w == split)
        .ok_or("its results.json couldn't be read there")?;
    let fields = object(&text[..at]).ok_or("its results.json there isn't a JSON object")?;
    let rest = &text[at + split.len()..];
    if let Some(newline) = rest.iter().position(|b| *b == b'\n') {
        let size: usize = String::from_utf8_lossy(&rest[..newline])
            .trim()
            .parse()
            .map_err(|_| "its history.jsonl's size couldn't be read")?;
        if size < had as usize {
            return Err(
                "the remote history is shorter than the copy here, so it was left as it is".into(),
            );
        }
        append_history(&history, had as usize, &rest[newline + 1..])?;
    }
    replace(
        &results,
        &serde_json::to_vec_pretty(&merged(&results, fields)).unwrap_or_default(),
    )
    .map_err(|e| e.to_string())
}

/// A SageMaker job's state and final metrics, as `describe-training-job` gives them, in a
/// results file's words.
fn sagemaker_fields(described: &Value) -> Map<String, Value> {
    let mut fields = Map::new();
    let status = match described.get("TrainingJobStatus").and_then(Value::as_str) {
        Some("InProgress") => Some("running"),
        Some("Completed") => Some("done"),
        Some("Failed" | "Stopped") => Some("failed"),
        Some("Stopping") => Some("running"),
        _ => None,
    };
    if let Some(status) = status {
        fields.insert("status".into(), status.into());
    }
    for (from, to) in [
        ("TrainingStartTime", "started"),
        ("TrainingEndTime", "finished"),
    ] {
        match described.get(from) {
            Some(Value::String(t)) => {
                fields.insert(to.into(), t.chars().take(16).collect::<String>().into());
            }
            Some(Value::Number(n)) => {
                fields.insert(to.into(), Value::Number(n.clone()));
            }
            _ => {}
        }
    }
    let metrics: Map<String, Value> = described
        .get("FinalMetricDataList")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|m| {
            let name = m.get("MetricName")?.as_str()?;
            let value = m.get("Value")?.as_f64()?;
            Some((name.to_string(), Value::from(value)))
        })
        .collect();
    if !metrics.is_empty() {
        fields.insert("metrics".into(), Value::Object(metrics));
    }
    if let Some(reason) = described.get("FailureReason").and_then(Value::as_str) {
        fields.insert(
            "note".into(),
            reason.chars().take(300).collect::<String>().into(),
        );
    }
    fields
}

/// One run's pull from SageMaker: the job's state and final metrics, and, where its trainer
/// writes them to S3, its results and history as they go.
fn pull_sagemaker(
    folder: &Path,
    job: &str,
    region: Option<&str>,
    s3: Option<&str>,
    programs: &Programs,
) -> Result<(), String> {
    let results = folder.join("results.json");
    let history = folder.join(cellix_review::compass::HISTORY);
    let aws = |args: &[&str]| {
        let mut command = Command::new(&programs.aws);
        command.args(args);
        if let Some(region) = region {
            command.args(["--region", region]);
        }
        run(command)
    };
    let described: Value = serde_json::from_slice(&aws(&[
        "sagemaker",
        "describe-training-job",
        "--training-job-name",
        job,
        "--output",
        "json",
    ])?)
    .map_err(|_| "describe-training-job said nothing Compass could read")?;
    let mut fields = Map::new();
    if let Some(s3) = s3 {
        let base = s3.trim_end_matches('/');
        if let Ok(bytes) = aws(&["s3", "cp", &format!("{base}/results.json"), "-"])
            && let Some(there) = object(&bytes)
        {
            fields = there;
        }
        if let Ok(bytes) = aws(&["s3", "cp", &format!("{base}/history.jsonl"), "-"]) {
            let here = fs::read(&history).unwrap_or_default();
            if !bytes.starts_with(&here) {
                return Err(
                    "the history in S3 doesn't continue the copy here, so it was left as it is"
                        .into(),
                );
            }
            let rest = &bytes[here.len()..];
            append_history(&history, here.len(), &rest[..rest.len().min(MOST_BYTES)])?;
        }
    }
    // The job's own record of its state stands over what the trainer wrote.
    let job_fields = sagemaker_fields(&described);
    for (key, value) in job_fields {
        if key == "metrics" {
            let mut metrics = match fields.remove("metrics") {
                Some(Value::Object(m)) => m,
                _ => Map::new(),
            };
            if let Value::Object(final_metrics) = value {
                metrics.extend(final_metrics);
            }
            fields.insert(key, Value::Object(metrics));
        } else {
            fields.insert(key, value);
        }
    }
    replace(
        &results,
        &serde_json::to_vec_pretty(&merged(&results, fields)).unwrap_or_default(),
    )
    .map_err(|e| e.to_string())
}

/// Whether a run's results here say it's finished: then it's left alone.
fn finished(folder: &Path) -> bool {
    let Some(fields) = fs::read(folder.join("results.json"))
        .ok()
        .and_then(|b| object(&b))
    else {
        return false;
    };
    let status = fields
        .get("status")
        .or(fields.get("state"))
        .and_then(Value::as_str)
        .map(|s| s.trim().to_ascii_lowercase());
    matches!(
        status.as_deref(),
        Some(
            "done"
                | "finished"
                | "complete"
                | "completed"
                | "success"
                | "succeeded"
                | "failed"
                | "error"
                | "crashed"
                | "killed"
        )
    )
}

/// The project's record of its pulls.
fn states(root: &Path) -> BTreeMap<String, Live> {
    fs::read(root.join(LIVE_STATE))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// Pulls each run in the project that trains elsewhere and isn't finished here, unless it was
/// pulled in the last `PULL_EVERY`. Gives how many it pulled.
pub fn pull_all(root: &Path, programs: &Programs, now: u64) -> usize {
    let Ok(folders) = fs::read_dir(root.join("runs")) else {
        return 0;
    };
    let mut folders: Vec<PathBuf> = folders.flatten().map(|e| e.path()).collect();
    folders.sort();
    let mut states = states(root);
    let mut pulled = 0;
    for folder in folders {
        let Some(source) = Source::read(&folder.join(LINK)) else {
            continue;
        };
        let name = folder
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let recent = states
            .get(&name)
            .and_then(|s| s.pulled)
            .is_some_and(|at| now.saturating_sub(at) < PULL_EVERY.as_millis() as u64);
        if recent || finished(&folder) {
            continue;
        }
        let result = match &source {
            Source::Ssh { host, path } => pull_ssh(&folder, host, path, programs),
            Source::SageMaker { job, region, s3 } => {
                pull_sagemaker(&folder, job, region.as_deref(), s3.as_deref(), programs)
            }
        };
        let entry = states.entry(name).or_default();
        entry.from = source.words();
        entry.pulled = Some(now);
        match result {
            Ok(()) => {
                entry.copied = Some(now);
                entry.error = None;
            }
            Err(error) => entry.error = Some(error),
        }
        pulled += 1;
    }
    if pulled > 0 {
        let _ = fs::create_dir_all(root.join(".cellix"));
        let _ = replace(
            &root.join(LIVE_STATE),
            &serde_json::to_vec_pretty(&states).unwrap_or_default(),
        );
    }
    pulled
}

/// The projects being pulled now, so a slow connection never starts a second pull.
#[derive(Clone, Default)]
pub struct Pulling(Arc<Mutex<HashSet<PathBuf>>>);

impl Pulling {
    /// Pulls each research project's remote runs on a thread of its own, one at a time per
    /// project.
    pub fn start(&self, roots: impl IntoIterator<Item = PathBuf>) {
        for root in roots {
            if !root.join("runs").is_dir() {
                continue;
            }
            let Ok(mut busy) = self.0.lock() else { return };
            if !busy.insert(root.clone()) {
                continue;
            }
            drop(busy);
            let set = self.0.clone();
            std::thread::spawn(move || {
                pull_all(&root, &Programs::default(), super::now_ms());
                if let Ok(mut busy) = set.lock() {
                    busy.remove(&root);
                }
            });
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn program(dir: &Path, name: &str, body: &str) -> PathBuf {
        let path = dir.join(name);
        fs::write(&path, body).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    /// A run training on another machine, reached over SSH: a stand-in `ssh` runs the
    /// command it's given on a folder that stands for the remote one, and leaves a mark that
    /// it ran. The results are copied over what's here, keeping what only this copy says;
    /// the history gets only the lines past what's here; the scoreboard reads the new number;
    /// and a second pull inside the interval doesn't connect again.
    #[test]
    fn a_remote_runs_results_and_new_history_are_copied_while_it_trains() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        let remote = dir.path().join("gpu-box/runs/hstu");
        let bin = dir.path().join("bin");
        for d in [&root.join("runs/hstu"), &remote, &bin] {
            fs::create_dir_all(d).unwrap();
        }
        let marks = dir.path().join("ssh-ran");
        let ssh = program(
            &bin,
            "ssh",
            &format!(
                "#!/bin/sh\nfor last do :; done\necho \"$*\" >> '{}'\nexec sh -c \"$last\"\n",
                marks.display()
            ),
        );
        fs::write(
            root.join("runs/hstu/remote.json"),
            format!(r#"{{"ssh": "gpu-box", "path": "{}"}}"#, remote.display()),
        )
        .unwrap();
        fs::write(
            root.join("runs/hstu/results.json"),
            r#"{"method": "HSTU", "idea": "hstu", "status": "queued"}"#,
        )
        .unwrap();
        fs::write(
            remote.join("results.json"),
            r#"{"method": "HSTU", "dataset": "Beauty", "evaluation_protocol": "leave-one-out", "status": "running", "progress": 0.4, "metrics": {"NDCG@10": 0.0391}}"#,
        )
        .unwrap();
        fs::write(
            remote.join("history.jsonl"),
            "{\"step\": 1, \"metrics\": {\"NDCG@10\": 0.02}}\n{\"step\": 2, \"metrics\": {\"NDCG@10\": 0.03}}\n{\"step\": 3",
        )
        .unwrap();
        let programs = Programs {
            ssh,
            aws: "/nonexistent".into(),
        };
        assert_eq!(pull_all(&root, &programs, 1_000_000), 1);
        assert!(
            fs::read_to_string(&marks)
                .unwrap()
                .contains("BatchMode=yes"),
            "the stand-in ran, without asking for a password"
        );
        let results: Value =
            serde_json::from_slice(&fs::read(root.join("runs/hstu/results.json")).unwrap())
                .unwrap();
        assert_eq!(results["status"], "running");
        assert_eq!(results["metrics"]["NDCG@10"], 0.0391);
        assert_eq!(results["idea"], "hstu", "what only this copy says stays");
        let history = fs::read_to_string(root.join("runs/hstu/history.jsonl")).unwrap();
        assert_eq!(history.lines().count(), 2, "only whole lines: {history}");

        // Inside the interval, nothing connects.
        assert_eq!(pull_all(&root, &programs, 1_060_000), 0);
        // The trainer goes on: the next pull appends only what's new.
        fs::write(
            remote.join("history.jsonl"),
            "{\"step\": 1, \"metrics\": {\"NDCG@10\": 0.02}}\n{\"step\": 2, \"metrics\": {\"NDCG@10\": 0.03}}\n{\"step\": 3, \"metrics\": {\"NDCG@10\": 0.035}}\n",
        )
        .unwrap();
        let body = fs::read_to_string(remote.join("results.json")).unwrap();
        fs::write(
            remote.join("results.json"),
            body.replace("0.0391", "0.0402"),
        )
        .unwrap();
        assert_eq!(pull_all(&root, &programs, 1_200_000), 1);
        let history = fs::read_to_string(root.join("runs/hstu/history.jsonl")).unwrap();
        assert_eq!(history.lines().count(), 3, "{history}");
        assert!(history.lines().last().unwrap().contains("0.035"));

        // Compass reads the copy: the run's number, live on the scoreboard, and where from.
        let tracked =
            cellix_review::compass::Tracked::new(&root, cellix_review::compass::Kind::Research);
        let project = cellix_review::compass::read(&tracked, 1_300_000);
        let research = project.research.unwrap();
        let run = research.runs.iter().find(|r| r.folder == "hstu").unwrap();
        assert_eq!(run.metrics["NDCG@10"], 0.0402);
        let live = run.live.as_ref().expect("where it's copied from");
        assert_eq!(
            (live.from.as_str(), live.copied),
            ("gpu-box", Some(1_200_000))
        );
        assert!(live.error.is_none());

        // A remote history that no longer continues the copy is left alone, and said.
        fs::write(remote.join("history.jsonl"), "{\"step\": 1}\n").unwrap();
        assert_eq!(pull_all(&root, &programs, 1_400_000), 1);
        assert_eq!(
            fs::read_to_string(root.join("runs/hstu/history.jsonl"))
                .unwrap()
                .lines()
                .count(),
            3
        );
        assert!(
            states(&root)["hstu"]
                .error
                .as_deref()
                .unwrap()
                .contains("shorter")
        );

        // A finished run is left alone.
        let body = fs::read_to_string(root.join("runs/hstu/results.json")).unwrap();
        fs::write(
            root.join("runs/hstu/results.json"),
            body.replace("running", "done"),
        )
        .unwrap();
        fs::remove_file(&marks).unwrap();
        assert_eq!(pull_all(&root, &programs, 2_000_000), 0);
        assert!(!marks.exists());
    }

    /// A SageMaker job: a stand-in `aws` answers describe-training-job and S3 as the CLI
    /// does. The job's state and final metrics stand over what the trainer wrote to S3; the
    /// history in S3 is appended.
    #[test]
    fn a_sagemaker_jobs_state_and_metrics_are_copied() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        let bin = dir.path().join("bin");
        for d in [&root.join("runs/sm"), &bin] {
            fs::create_dir_all(d).unwrap();
        }
        let marks = dir.path().join("aws-ran");
        let aws = program(
            &bin,
            "aws",
            &format!(
                r#"#!/bin/sh
echo "$*" >> '{}'
case "$1 $2" in
  "sagemaker describe-training-job")
    printf '{{"TrainingJobStatus": "Completed", "TrainingStartTime": "2026-12-01T09:30:00.123000+00:00", "TrainingEndTime": "2026-12-02T10:00:00+00:00", "FinalMetricDataList": [{{"MetricName": "NDCG@10", "Value": 0.0412}}]}}' ;;
  "s3 cp")
    case "$3" in
      *results.json) printf '{{"method": "Ours on SageMaker", "dataset": "Beauty", "metrics": {{"Recall@10": 0.07}}}}' ;;
      *history.jsonl) printf '{{"step": 1, "metrics": {{"NDCG@10": 0.02}}}}\n' ;;
    esac ;;
esac
"#,
                marks.display()
            ),
        );
        fs::write(
            root.join("runs/sm/remote.json"),
            r#"{"sagemaker": "ours-2026-12-01", "region": "eu-west-1", "s3": "s3://bucket/runs/sm/"}"#,
        )
        .unwrap();
        let programs = Programs {
            ssh: "/nonexistent".into(),
            aws,
        };
        assert_eq!(pull_all(&root, &programs, 5_000), 1);
        let said = fs::read_to_string(&marks).unwrap();
        assert!(
            said.contains("--training-job-name ours-2026-12-01"),
            "{said}"
        );
        assert!(said.contains("--region eu-west-1"), "{said}");
        let results: Value =
            serde_json::from_slice(&fs::read(root.join("runs/sm/results.json")).unwrap()).unwrap();
        assert_eq!(results["status"], "done");
        assert_eq!(results["started"], "2026-12-01T09:30");
        assert_eq!(results["metrics"]["NDCG@10"], 0.0412);
        assert_eq!(results["metrics"]["Recall@10"], 0.07);
        assert_eq!(results["method"], "Ours on SageMaker");
        assert_eq!(
            fs::read_to_string(root.join("runs/sm/history.jsonl"))
                .unwrap()
                .lines()
                .count(),
            1
        );
        // Done now, so it isn't pulled again.
        assert_eq!(pull_all(&root, &programs, 500_000), 0);
    }

    #[test]
    fn a_host_that_looks_like_an_option_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let link = dir.path().join(LINK);
        fs::write(&link, r#"{"ssh": "-oProxyCommand=x", "path": "/r"}"#).unwrap();
        assert!(Source::read(&link).is_none());
        fs::write(&link, r#"{"ssh": "gpu-1", "path": "~/runs/a"}"#).unwrap();
        assert!(Source::read(&link).is_some());
        assert_eq!(remote_path("~/runs/it's"), "\"$HOME\"/'runs/it'\\''s'");
    }
}
