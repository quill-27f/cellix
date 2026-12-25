//! Runs notebook cells in a real Jupyter kernel. Jupyter's client library does the talking, so
//! a small Python program sits between it and Cellix and passes lines of JSON each way. Python
//! is already here if the notebook can run at all, and the protocol stays out of Rust.

use std::collections::BTreeSet;
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

/// Starts a kernel, runs cells from its input, and reports what comes back.
const RUNNER: &str = r#"
import json, os, queue, signal, sys, threading, time

def say(**fields):
    print(json.dumps(fields), flush=True)

# An interrupt before there's a cell to stop is nothing's: raised here, it would end the start
# half way.
ready, manager = threading.Event(), None
signal.signal(signal.SIGINT, lambda *_: manager.interrupt_kernel() if ready.is_set() else None)

try:
    from jupyter_client.manager import KernelManager
except ImportError:
    say(gone=True)
    say(missing=True)
    sys.exit(0)

# Read apart from the cell that runs: the end of the input is the word to stop, at once.
jobs, ending = queue.Queue(), threading.Event()
# One end, whichever thread comes to it, and no start once that's decided: `gate` is held to
# decide either.
last_word, gate = threading.Lock(), threading.Lock()
starting, stopped = False, False

def may_start():
    global starting
    with gate:
        starting = not stopped and not ending.is_set()
        return starting

def never_started():
    global starting
    with gate:
        starting = False

def process():
    """The kernel's own process, as this Jupyter has it."""
    keeper = getattr(manager, "provisioner", None)
    return getattr(keeper, "process", None) or getattr(manager, "kernel", None)

def end(**last):
    """Ends the kernel by its handle, sees that it's gone, says so, then `last`, and leaves.
    Where it can't be seen to go that isn't said, which Cellix tells the person."""
    global stopped
    last_word.acquire()
    with gate:
        stopped = True
    until, asked, gone = time.monotonic() + 1, False, False
    while time.monotonic() < until:
        kernel = process()
        # A start under way when the stop came may still bring one.
        gone = kernel.poll() is not None if kernel else not starting
        if gone:
            break
        if kernel and not asked:
            asked = True
            try:
                # What its cells started goes too, where it's still in the kernel's group.
                if hasattr(os, "killpg") and os.getpgid(kernel.pid) == kernel.pid:
                    os.killpg(kernel.pid, signal.SIGKILL)
                else:
                    kernel.kill()
            except OSError:
                pass
        time.sleep(0.01)
    if gone:
        say(gone=True)
    if last:
        say(**last)
    os._exit(0)

def read():
    for line in sys.stdin:
        jobs.put(json.loads(line))
    ending.set()
    jobs.put(None)
    # The cell's last words are passed on meanwhile; where an interrupt or a shutdown is
    # stuck, this thread isn't.
    time.sleep(1)
    end()

threading.Thread(target=read, daemon=True).start()

try:
    manager = KernelManager(kernel_name=sys.argv[1])
    if not may_start():
        end()
    try:
        manager.start_kernel()
    except BaseException:
        if process() is None:
            never_started()
        raise
    if process() is not None:
        say(kernel=process().pid)
    client = manager.client()
    client.start_channels()
    client.wait_for_ready(timeout=60)
except BaseException as error:
    # The kernel first: it's said to have failed once nothing of it is left to run beside the
    # next one.
    end(failed=str(error) or type(error).__name__)

def run(job):
    """Whether the kernel goes on after it."""
    sent = client.execute(job["code"], allow_stdin=False)
    count = None
    last = None
    while True:
        # Told to stop, it asks the cell to, as Ctrl+C would, and passes on its last words.
        if ending.is_set():
            if last is None:
                last = time.monotonic() + 0.6
                manager.interrupt_kernel()
            if time.monotonic() > last:
                return False
        try:
            message = client.get_iopub_msg(timeout=0.1)
        except InterruptedError:
            continue
        except queue.Empty:
            if manager.is_alive():
                continue
            return False
        if message["parent_header"].get("msg_id") != sent:
            continue
        kind, content = message["msg_type"], message["content"]
        if kind == "execute_input":
            count = content.get("execution_count")
        elif kind == "stream":
            say(id=job["id"], output={"output_type": "stream", "name": content["name"], "text": content["text"]})
        elif kind in ("display_data", "execute_result"):
            output = {"output_type": kind, "data": content["data"], "metadata": content.get("metadata", {})}
            if kind == "execute_result":
                output["execution_count"] = content["execution_count"]
            say(id=job["id"], output=output)
        elif kind == "error":
            say(id=job["id"], output={"output_type": "error", "ename": content["ename"], "evalue": content["evalue"], "traceback": content["traceback"]})
        elif kind == "clear_output":
            say(id=job["id"], clear=True)
        elif kind == "status" and content.get("execution_state") == "idle":
            say(id=job["id"], done=True, count=count)
            return True

try:
    ready.set()
    say(ready=True)
    while True:
        job = jobs.get()
        if job is None or ending.is_set() or not run(job):
            break
finally:
    end()
"#;

/// What the kernel has to say.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Ready,
    /// This Python has no Jupyter.
    Missing,
    /// It couldn't start, and why.
    Failed(String),
    Output(usize, Value),
    Clear(usize),
    Done(usize, Option<u64>),
    /// The runner has ended, and has no more to say.
    Gone,
}

/// What the runner says of the kernel's process, which no cell is told of.
#[derive(Default)]
struct Told {
    /// Its number, only ever said to the person: Cellix signals no process by a number.
    kernel: AtomicU32,
    /// The runner has seen it gone, or never had one.
    gone: AtomicBool,
}

impl Told {
    fn hear(&self, line: &str) {
        let Ok(value) = serde_json::from_str::<Value>(line) else {
            return;
        };
        if let Some(pid) = value["kernel"].as_u64().and_then(|n| u32::try_from(n).ok()) {
            self.kernel.store(pid, Ordering::SeqCst);
        }
        if value["gone"] == true {
            self.gone.store(true, Ordering::SeqCst);
        }
    }

    fn end(&self) -> End {
        match (
            self.gone.load(Ordering::SeqCst),
            self.kernel.load(Ordering::SeqCst),
        ) {
            (true, _) => End::Seen,
            (false, 0) => End::Unsure(None),
            (false, pid) => End::Unsure(Some(pid)),
        }
    }
}

/// Whether a kernel that was stopped is known to be gone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// Its runner saw it go.
    Seen,
    /// Nobody did, and its number where the runner had said it: it may still run.
    Unsure(Option<u32>),
}

/// A kernel that was stopped: what it had still to say, and how it ended.
#[derive(Debug)]
pub struct Stopped {
    pub said: Vec<Event>,
    pub end: End,
    /// The kernel's, for `told_of`.
    pub id: u64,
}

fn event_of(line: &str) -> Option<Event> {
    let value: Value = serde_json::from_str(line).ok()?;
    if value["ready"] == true {
        return Some(Event::Ready);
    }
    if value["missing"] == true {
        return Some(Event::Missing);
    }
    if let Some(reason) = value["failed"].as_str() {
        return Some(Event::Failed(reason.to_string()));
    }
    let cell = value["id"].as_u64()? as usize;
    if value["done"] == true {
        return Some(Event::Done(cell, value["count"].as_u64()));
    }
    if value["clear"] == true {
        return Some(Event::Clear(cell));
    }
    Some(Event::Output(cell, value.get("output")?.clone()))
}

/// The Python a notebook means: the project's own if it has one.
pub fn python_for(folder: &Path, root: &Path) -> PathBuf {
    let var = std::env::var_os("VIRTUAL_ENV").map(PathBuf::from);
    let places = [Some(folder), Some(root)].into_iter().flatten();
    let local = places
        .flat_map(|place| [place.join(".venv"), place.join("venv")])
        .chain(var)
        .map(|venv| venv.join(VENV_PYTHON))
        .find(|python| python.is_file());
    local.unwrap_or_else(|| {
        let var = |name: &str| std::env::var(name).ok();
        PathBuf::from(system_python(cfg!(windows), |program| {
            crate::integrations::on_path(program, var)
        }))
    })
}

/// The Python on the path. Windows' installer names it `python`, and puts the `py` launcher
/// beside it. Where Python isn't installed, `python` is Windows' own stand-in that only offers
/// the Store, so the launcher comes first.
fn system_python(windows: bool, on_path: impl Fn(&str) -> bool) -> &'static str {
    match windows {
        true if on_path("py") => "py",
        true => "python",
        false => "python3",
    }
}

/// Where a virtual environment keeps its Python. Windows puts it in `Scripts`.
#[cfg(unix)]
const VENV_PYTHON: &str = "bin/python";
#[cfg(not(unix))]
const VENV_PYTHON: &str = "Scripts/python.exe";

pub struct Kernel {
    /// None once it's being ended.
    runner: Option<Child>,
    input: Option<ChildStdin>,
    /// None once it's being stopped.
    events: Option<Receiver<Event>>,
    told: Arc<Told>,
    /// The runs it was given and hasn't said are done, whatever became of their cells.
    jobs: BTreeSet<usize>,
    /// An identity no other kernel has had in this process.
    pub id: u64,
    /// Its notebook, to say whose it was wherever it's let go.
    file: PathBuf,
    /// The last run it was given, 0 where it never had one and so holds no variables.
    pub last: usize,
    /// Whether it takes cells yet.
    pub ready: bool,
    /// The tab it was started from, whatever has its notebook's name by the time it ends.
    pub tab: Option<u64>,
}

impl Kernel {
    /// Starts one for the notebook `file`, in its folder.
    pub fn start(python: &Path, file: &Path, name: &str) -> io::Result<Self> {
        let mut command = Command::new(python);
        command.arg("-c").arg(RUNNER).arg(name);
        Self::spawn(command, file)
    }

    /// The same, with `argv` in the runner's place, as in tests.
    pub fn start_command(argv: &[String], file: &Path) -> io::Result<Self> {
        let (program, args) = argv.split_first().ok_or(io::ErrorKind::InvalidInput)?;
        let mut command = Command::new(program);
        command.args(args);
        Self::spawn(command, file)
    }

    fn spawn(mut command: Command, file: &Path) -> io::Result<Self> {
        let folder = file.parent().unwrap_or(Path::new(""));
        let mut child = command
            .current_dir(folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let output = child.stdout.take().ok_or(io::ErrorKind::BrokenPipe)?;
        let input = child.stdin.take();
        let (sender, events) = crate::wake::channel();
        let told = Arc::new(Told::default());
        let hears = told.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                hears.hear(&line);
                if let Some(event) = event_of(&line)
                    && sender.send(event).is_err()
                {
                    return;
                }
            }
            let _ = sender.send(Event::Gone);
        });
        Ok(Self {
            runner: Some(child),
            input,
            events: Some(events),
            told,
            jobs: BTreeSet::new(),
            id: STARTED.fetch_add(1, Ordering::Relaxed),
            file: file.to_path_buf(),
            last: 0,
            ready: false,
            tab: None,
        })
    }

    /// Queues a cell. The kernel takes them one at a time, in order.
    pub fn run(&mut self, cell: usize, code: &str) -> io::Result<()> {
        let line = json!({"id": cell, "code": code}).to_string();
        let input = self.input.as_mut().ok_or(io::ErrorKind::BrokenPipe)?;
        writeln!(input, "{line}")?;
        input.flush()?;
        self.jobs.insert(cell);
        self.last = cell;
        Ok(())
    }

    /// Stops what's running, as Ctrl+C would.
    #[cfg(unix)]
    pub fn interrupt(&self) {
        // SAFETY: signals the runner this kernel started, which turns it into an interrupt.
        unsafe {
            if let Some(runner) = &self.runner {
                libc::kill(runner.id() as i32, libc::SIGINT);
            }
        }
    }

    /// Windows has no SIGINT to send the runner, so a running cell can't be stopped short yet;
    /// it finishes, or ends with the kernel.
    #[cfg(not(unix))]
    pub fn interrupt(&self) {}
}

/// How long a runner has, from the word to stop, to see its kernel gone and say so. It takes
/// about 1 s to ask the cell, and at most 1 s more to end the kernel.
pub const ENDING: Duration = Duration::from_millis(2500);
/// How long its own end is waited for after that, once it's killed.
const KILLED: Duration = Duration::from_millis(500);

static STARTED: AtomicU64 = AtomicU64::new(1);

/// The key of the row in Notifications for the kernel `id`. The numbers begin again with each
/// server, so what tells this one from those before is in it: a press held for a workspace to
/// be back never means another's kernel.
pub(crate) fn row_key(id: u64) -> String {
    static SERVER: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        format!(
            "{:x}-{:x}",
            std::process::id(),
            since.unwrap_or_default().as_nanos()
        )
    });
    format!("{}{}-{id}", cellix_wire::InboxItem::KERNEL, *SERVER)
}

/// The runners being ended, each waited for off the loop, which a whole workspace shares.
static ENDINGS: Mutex<Vec<JoinHandle<()>>> = Mutex::new(Vec::new());

/// A kernel nobody saw end, till the person is told of it.
#[derive(Clone, Debug)]
struct Unseen {
    id: u64,
    /// Its notebook, by its whole path: no other's, whichever workspace it was open in.
    file: PathBuf,
    /// The kernel's process, where its runner had said it.
    number: Option<u32>,
}

/// The kernels nobody saw end. One leaves the list only once the person was told of it in full.
static UNSEEN: Mutex<Vec<Unseen>> = Mutex::new(Vec::new());

/// Notes that nobody saw kernel `id`, of the notebook `file`, end: whoever learns of it first,
/// and once.
pub fn note(id: u64, file: &Path, end: End) {
    if let End::Unsure(number) = end {
        let mut unseen = UNSEEN.lock().unwrap_or_else(PoisonError::into_inner);
        if unseen.iter().all(|other| other.id != id) {
            let file = file.to_path_buf();
            unseen.push(Unseen { id, file, number });
        }
    }
}

/// `path` as a terminal is given it: on one line whatever its folders are called, a control
/// character written out, so it's still no other's.
fn on_one_line(path: &Path) -> String {
    let mut line = String::new();
    for c in path.display().to_string().chars() {
        match c.is_control() {
            true => line.extend(c.escape_default()),
            false => line.push(c),
        }
    }
    line
}

/// What the exit says of `unseen`: a line for each process, and for the kernels of one notebook
/// with none known a line that counts them, as nothing else tells them apart. Kernels of two
/// notebooks never share a line, in whatever order they ended.
fn lines_of(unseen: Vec<Unseen>) -> Vec<String> {
    let mut lines = Vec::new();
    let mut counted: Vec<(PathBuf, usize)> = Vec::new();
    for Unseen { file, number, .. } in unseen {
        if let Some(number) = number {
            let file = on_one_line(&file);
            lines.push(format!(
                "Couldn't confirm that the kernel of {file} ended (process {number}): it may \
                 still run"
            ));
        } else if let Some((_, count)) = counted.iter_mut().find(|(other, _)| *other == file) {
            *count += 1;
        } else {
            counted.push((file, 1));
        }
    }
    lines.extend(counted.into_iter().map(|(file, count)| {
        let file = on_one_line(&file);
        match count {
            1 => format!("Couldn't confirm that the kernel of {file} ended: it may still run"),
            _ => {
                format!("Couldn't confirm that {count} kernels of {file} ended: they may still run")
            }
        }
    }));
    lines
}

/// What the exit would say of the kernels `ids`, by the way `settle` says it.
#[cfg(test)]
pub fn said_at_exit(ids: &[u64]) -> Vec<String> {
    let unseen = UNSEEN.lock().unwrap_or_else(PoisonError::into_inner);
    let of = unseen.iter().filter(|one| ids.contains(&one.id));
    lines_of(of.cloned().collect())
}

/// Whether the end of kernel `id` is still to be told.
#[cfg(test)]
pub fn untold(id: u64) -> bool {
    let unseen = UNSEEN.lock().unwrap_or_else(PoisonError::into_inner);
    unseen.iter().any(|one| one.id == id)
}

/// The person was told that kernel `id` may still run: a window showed it.
pub fn told_of(id: u64) {
    let mut unseen = UNSEEN.lock().unwrap_or_else(PoisonError::into_inner);
    unseen.retain(|one| one.id != id);
}

fn in_the_background(work: impl FnOnce() + Send + 'static) {
    let mut endings = ENDINGS.lock().unwrap_or_else(PoisonError::into_inner);
    endings.retain(|ending| !ending.is_finished());
    endings.push(std::thread::spawn(work));
}

/// Waits for the runners being ended, as Cellix leaves. They end side by side, each within
/// `ENDING` and `KILLED` of its word, so all of them do. Gives what's to be said of the kernels
/// nobody saw go that the person wasn't told of, a line each.
pub fn settle() -> Vec<String> {
    let endings = std::mem::take(&mut *ENDINGS.lock().unwrap_or_else(PoisonError::into_inner));
    for ending in endings {
        let _ = ending.join();
    }
    let unseen = std::mem::take(&mut *UNSEEN.lock().unwrap_or_else(PoisonError::into_inner));
    lines_of(unseen)
}

/// Ends a runner by its handle, and waits for that no longer than `KILLED`.
fn reap(runner: &mut Child) {
    let _ = runner.kill();
    let until = Instant::now() + KILLED;
    while matches!(runner.try_wait(), Ok(None)) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Hears a runner out, its input closed, until it has gone or `until`, and then ends it by its
/// handle. No wait here is without a bound.
fn hear_out(
    (mut child, id, file): (Child, u64, PathBuf),
    events: &Receiver<Event>,
    told: &Told,
    until: Instant,
) -> Stopped {
    let mut said = Vec::new();
    let left = || until.saturating_duration_since(Instant::now());
    // The reader says Gone after the last line there was.
    while let Ok(event) = events.recv_timeout(left()) {
        if event == Event::Gone {
            break;
        }
        said.push(event);
        if left().is_zero() {
            break;
        }
    }
    // Asked before the runner is killed: after that nobody is there to see the kernel go.
    let end = told.end();
    note(id, &file, end);
    reap(&mut child);
    Stopped { said, end, id }
}

impl Kernel {
    /// What it has said since this was last asked.
    pub fn said(&mut self) -> Vec<Event> {
        let said: Vec<Event> = (self.events.iter())
            .flat_map(|events| events.try_iter())
            .collect();
        for event in &said {
            match event {
                Event::Done(run, _) => {
                    self.jobs.remove(run);
                }
                Event::Gone | Event::Missing | Event::Failed(_) => self.jobs.clear(),
                Event::Ready | Event::Output(..) | Event::Clear(_) => {}
            }
        }
        said
    }

    /// The runs it has going or waiting, by their numbers.
    pub fn runs(&self) -> impl Iterator<Item = usize> + '_ {
        self.jobs.iter().copied()
    }

    /// How many cells it runs or has waiting, whatever the page shows by now.
    pub fn jobs(&self) -> usize {
        self.jobs.len()
    }

    /// How it ended, once it has said that it has, or couldn't start, with its identity: noted
    /// as `stop`'s is where nobody saw it.
    pub fn ended(mut self) -> (u64, End) {
        let end = self.told.end();
        note(self.id, &self.file, end);
        if let Some(mut runner) = self.runner.take() {
            self.input.take();
            in_the_background(move || reap(&mut runner));
        }
        (self.id, end)
    }

    /// Stops it by `until`, without waiting here: with its input closed the runner drops the
    /// cells that wait, asks the one that runs to stop, ends its kernel and says it's gone.
    pub fn stop(mut self, until: Instant) -> Receiver<Stopped> {
        let (sender, stopped) = crate::wake::channel();
        self.let_go(until, move |ended| {
            // Heard or not, an end nobody saw stays noted until `told_of`.
            let _ = sender.send(ended);
        });
        stopped
    }

    fn let_go(&mut self, until: Instant, then: impl FnOnce(Stopped) + Send + 'static) {
        self.input.take();
        if let (Some(runner), Some(events)) = (self.runner.take(), self.events.take()) {
            let told = self.told.clone();
            let of = (runner, self.id, std::mem::take(&mut self.file));
            in_the_background(move || then(hear_out(of, &events, &told, until)));
        }
    }

    /// Hears from `events` in place of its runner.
    #[cfg(test)]
    pub fn hear_from(&mut self, events: Receiver<Event>) {
        self.events = Some(events);
    }

    #[cfg(all(test, unix))]
    pub fn runner_id(&self) -> u32 {
        self.runner.as_ref().map_or(0, Child::id)
    }
}

impl Drop for Kernel {
    fn drop(&mut self) {
        self.let_go(Instant::now() + ENDING, |_| {});
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn what_the_runner_says_is_read() {
        assert_eq!(event_of(r#"{"ready": true}"#), Some(Event::Ready));
        assert_eq!(event_of(r#"{"missing": true}"#), Some(Event::Missing));
        assert_eq!(
            event_of(r#"{"id": 2, "done": true, "count": 7}"#),
            Some(Event::Done(2, Some(7)))
        );
        assert_eq!(
            event_of(r#"{"id": 2, "clear": true}"#),
            Some(Event::Clear(2))
        );
        let output = event_of(r#"{"id": 1, "output": {"output_type": "stream"}}"#);
        assert!(matches!(output, Some(Event::Output(1, _))));
        assert_eq!(event_of("not json"), None);
    }

    #[test]
    fn a_projects_own_python_comes_first() {
        let dir = tempfile::tempdir().unwrap();
        let python = dir.path().join(".venv").join(VENV_PYTHON);
        std::fs::create_dir_all(python.parent().unwrap()).unwrap();
        std::fs::write(&python, "").unwrap();
        assert_eq!(python_for(dir.path(), dir.path()), python);
    }

    /// Without a project's own, Windows asks the `py` launcher, never the Store's stand-in.
    #[test]
    fn windows_prefers_the_py_launcher() {
        assert_eq!(system_python(true, |p| p == "py"), "py");
        assert_eq!(system_python(true, |_| false), "python");
        assert_eq!(system_python(false, |_| true), "python3");
    }

    /// Stands in for Jupyter's client library, which the real runner takes from the notebook's
    /// folder. Its kernel is a process of its own that writes a beat, for 30 s at most.
    #[cfg(unix)]
    const JUPYTER: &str = r#"
import os, queue, signal, subprocess, sys, time
BEAT = """
import os, time
last = time.time() + 30
while time.time() < last and not os.path.exists('enough'):
    with open('beat', 'a') as file: file.write('x')
    time.sleep(0.01)
"""
class KernelManager:
    provisioner = None
    def __init__(self, kernel_name):
        self.how = kernel_name
    def start_kernel(self):
        open('starting', 'w').close()
        if self.how == 'slow':
            time.sleep(1.5)
        self.kernel = subprocess.Popen([sys.executable, '-c', BEAT], start_new_session=True,
                                       stdout=subprocess.DEVNULL)
    def client(self):
        return self
    def start_channels(self):
        pass
    def wait_for_ready(self, timeout):
        if self.how == 'unready':
            raise RuntimeError('it never answered')
    def is_alive(self):
        return self.kernel.poll() is None
    def execute(self, code, allow_stdin):
        open('sent', 'a').write(code + '\n')
        return 1
    def get_iopub_msg(self, timeout):
        time.sleep(timeout)
        raise queue.Empty
    def interrupt_kernel(self):
        open('asked', 'w').close()
        if self.how == 'stuck':
            time.sleep(30)
        if self.how == 'stopped':
            os.kill(os.getpid(), signal.SIGSTOP)
"#;

    /// A kernel whose first cell runs and whose second waits, and its folder.
    #[cfg(unix)]
    fn running(how: &str) -> (tempfile::TempDir, Kernel) {
        let (dir, mut kernel) = started(how);
        kernel.run(1, "first").unwrap();
        kernel.run(2, "second").unwrap();
        wait_for("the cell never ran", || {
            dir.path().join("sent").exists() && beat(dir.path()) > 0
        });
        (dir, kernel)
    }

    #[cfg(unix)]
    fn wait_for(what: &str, done: impl Fn() -> bool) {
        let until = Instant::now() + Duration::from_secs(20);
        while !done() {
            assert!(Instant::now() < until, "{what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Puts the stand-in in `dir`. Its kernel dies by itself once a file named `enough` is there.
    #[cfg(unix)]
    pub(crate) fn stand_in(dir: &Path) {
        let package = dir.join("jupyter_client");
        std::fs::create_dir(&package).unwrap();
        std::fs::write(package.join("__init__.py"), "").unwrap();
        std::fs::write(package.join("manager.py"), JUPYTER).unwrap();
    }

    #[cfg(unix)]
    fn started(how: &str) -> (tempfile::TempDir, Kernel) {
        let dir = tempfile::tempdir().unwrap();
        stand_in(dir.path());
        let kernel =
            Kernel::start(Path::new("python3"), &dir.path().join("run.ipynb"), how).unwrap();
        (dir, kernel)
    }

    #[cfg(unix)]
    fn beat(dir: &Path) -> u64 {
        std::fs::metadata(dir.join("beat")).map_or(0, |file| file.len())
    }

    /// Stopping a kernel is said to be done only once its process is gone, though the interrupt
    /// hangs, and the cell that waits never runs (#322).
    #[cfg(unix)]
    #[test]
    fn a_stopped_kernel_is_gone_before_it_is_said_to_be() {
        for how in ["deaf", "stuck"] {
            let (dir, mut kernel) = running(how);
            kernel.said();
            assert_eq!(kernel.jobs(), 2);
            let asked = Instant::now();
            let stopped = kernel.stop(asked + ENDING);
            assert!(
                asked.elapsed() < Duration::from_millis(200),
                "it waited here"
            );
            let stopped = stopped.recv_timeout(Duration::from_secs(10)).unwrap();
            let beats = beat(dir.path());
            assert_eq!(stopped.end, End::Seen, "{how}");
            assert!(
                dir.path().join("asked").exists(),
                "{how}: it was asked first"
            );
            std::thread::sleep(Duration::from_millis(200));
            assert_eq!(beat(dir.path()), beats, "{how}: it still runs");
            let sent = std::fs::read_to_string(dir.path().join("sent")).unwrap();
            assert_eq!(sent, "first\n", "{how}");
        }
    }

    /// A runner that's stuck altogether is ended in time, and its kernel's end isn't claimed:
    /// its number is told instead (#322).
    #[cfg(unix)]
    #[test]
    fn a_kernel_nobody_saw_end_is_said_to_be_unsure() {
        let (dir, kernel) = running("stopped");
        let runner = kernel.runner_id();
        let stopped = kernel.stop(Instant::now() + ENDING);
        let stopped = stopped.recv_timeout(ENDING + KILLED * 4).unwrap();
        std::fs::write(dir.path().join("enough"), "").unwrap();
        let End::Unsure(Some(number)) = stopped.end else {
            panic!("{stopped:?}");
        };
        assert_ne!(number, runner);
        // SAFETY: signal 0 only asks whether the process is there.
        assert_eq!(
            unsafe { libc::kill(runner as i32, 0) },
            -1,
            "the runner is left"
        );
        // Its beat ends by itself, so the test leaves nothing behind.
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            let beats = beat(dir.path());
            std::thread::sleep(Duration::from_millis(100));
            if beat(dir.path()) == beats {
                break;
            }
            assert!(Instant::now() < until);
        }
    }

    /// Two kernels told at once are both gone within the one bound (#322).
    #[cfg(unix)]
    #[test]
    fn kernels_told_at_once_end_within_one_bound() {
        let (_one, first) = running("stuck");
        let (_two, second) = running("stuck");
        let asked = Instant::now();
        let ends = [first, second].map(|kernel| kernel.stop(asked + ENDING));
        for end in ends {
            let stopped = end.recv_timeout(Duration::from_secs(10)).unwrap();
            assert_eq!(stopped.end, End::Seen);
        }
        assert!(asked.elapsed() < ENDING + KILLED, "{:?}", asked.elapsed());
    }

    /// Whether the beat in `dir` goes on.
    #[cfg(unix)]
    fn beats(dir: &Path) -> bool {
        let before = beat(dir);
        std::thread::sleep(Duration::from_millis(200));
        beat(dir) != before
    }

    /// A start that fails once its kernel is there says so only with that kernel gone, so the
    /// next one never runs beside it (#322).
    #[cfg(unix)]
    #[test]
    fn a_start_that_fails_leaves_no_kernel_as_it_says_so() {
        let (dir, mut kernel) = started("unready");
        let until = Instant::now() + Duration::from_secs(20);
        let said = loop {
            let said = kernel.said();
            if !said.is_empty() {
                break said;
            }
            assert!(Instant::now() < until, "it never said that it failed");
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(said[0], Event::Failed("it never answered".to_string()));
        assert_eq!(kernel.ended().1, End::Seen);
        assert!(!beats(dir.path()), "its kernel still runs");
    }

    /// A stop that comes while a kernel is slowly starting is said to be done only with that
    /// kernel gone, and an interrupt meanwhile doesn't leave it half started (#322).
    #[cfg(unix)]
    #[test]
    fn a_stop_during_a_slow_start_leaves_no_kernel() {
        for interrupted in [false, true] {
            let (dir, kernel) = started("slow");
            wait_for("it never began to start", || {
                dir.path().join("starting").exists()
            });
            if interrupted {
                // SAFETY: signals the runner this test started, as an interrupt does.
                unsafe { libc::kill(kernel.runner_id() as i32, libc::SIGINT) };
            }
            let stopped = kernel.stop(Instant::now() + ENDING);
            let stopped = stopped.recv_timeout(Duration::from_secs(10)).unwrap();
            assert_eq!(stopped.end, End::Seen);
            assert!(
                beat(dir.path()) == 0 || !beats(dir.path()),
                "it runs after all"
            );
            std::thread::sleep(Duration::from_secs(1));
            assert!(!beats(dir.path()), "it started later");
        }
    }

    /// An end nobody saw stays noted, whatever ends after it and though the word of it was sent
    /// to someone who never read it, until the person is told (#322).
    #[cfg(unix)]
    #[test]
    fn an_end_nobody_saw_is_noted_until_its_told() {
        let (dir, first) = running("stopped");
        let id = first.id;
        // Sent, and dropped unread.
        drop(first.stop(Instant::now() + ENDING));
        wait_for("it was never noted", || untold(id));
        std::fs::write(dir.path().join("enough"), "").unwrap();
        let (_other, second) = running("deaf");
        let gone = second.id;
        let ended = second.stop(Instant::now() + ENDING);
        ended.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(untold(id) && !untold(gone));
        told_of(id);
        assert!(!untold(id));
    }

    /// Kernels let go before their runners said a process: the exit says each notebook's by its
    /// path, in whatever order they ended, and counts only those of one notebook. Two said
    /// alike were folded into one, side by side, and a count was said twice apart (#322).
    #[cfg(unix)]
    #[test]
    fn the_exit_says_every_kernel_nobody_saw_end() {
        let dir = tempfile::tempdir().unwrap();
        let file = |folder: &str| dir.path().join(folder).join("run.ipynb");
        for folder in ["a", "b"] {
            std::fs::create_dir(dir.path().join(folder)).unwrap();
        }
        let silent = ["true".to_string()];
        for order in [["a", "b", "a"], ["a", "a", "b"], ["b", "a", "a"]] {
            let ids = order.map(|folder| {
                let kernel = Kernel::start_command(&silent, &file(folder)).unwrap();
                let id = kernel.id;
                drop(kernel);
                wait_for("it was never noted", || untold(id));
                id
            });
            let mut said = said_at_exit(&ids);
            said.sort();
            let (a, b) = (file("a"), file("b"));
            let wanted = [
                format!(
                    "that 2 kernels of {} ended: they may still run",
                    a.display()
                ),
                format!("that the kernel of {} ended: it may still run", b.display()),
            ];
            assert_eq!(said, wanted.map(|line| format!("Couldn't confirm {line}")));
            ids.into_iter().for_each(told_of);
        }
        // Each process has a line of its own, one notebook's too.
        let ids = [9_322_011, 9_322_012, 9_322_013];
        for (id, number) in ids.into_iter().zip([Some(7), None, Some(8)]) {
            note(id, &file("a"), End::Unsure(number));
        }
        let said = said_at_exit(&ids);
        assert_eq!(said.len(), 3, "{said:?}");
        assert!(said[0].contains("(process 7)") && said[1].contains("(process 8)"));
        ids.into_iter().for_each(told_of);
        // Whatever its folder is called, each has one line.
        let ids = [9_322_014, 9_322_015];
        for (id, number) in ids.into_iter().zip([Some(9), None]) {
            note(id, &file("two\r\nlines\u{1b}[2J"), End::Unsure(number));
        }
        for line in said_at_exit(&ids) {
            assert!(!line.contains(char::is_control), "{line:?}");
            assert!(line.contains(r"two\r\nlines\u{1b}[2J"), "{line}");
        }
        ids.into_iter().for_each(told_of);
    }
}
