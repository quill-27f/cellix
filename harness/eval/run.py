#!/usr/bin/env python3
"""Measures the harness's words on real agents: the same tasks, before and after.

    python3 -I harness/eval/run.py --condition before --task merge --repeat 1
    python3 -I harness/eval/run.py --all --repeats 3        # every condition, task and repeat
    python3 -I harness/eval/run.py --summary                # the table from results/

Each run is a project with an approved harness of a lead and a reviewer, the way Cellix sets
one up: the lead is started with its first turn (prompts/<condition>/first-turn-review.md),
then the person assigns it the task's to-do, and it's told so with the assignment note
(prompts/<condition>/assigned.md). The reviewer's role is prompts/<condition>/reviewer.md.
What the agents run as `cellix` is standin.py, which logs every call; a message for another
agent is answered by starting or resuming that agent here, outside the agent's sandbox.

Isolation (claude-1's conditions, 17 December 2026):
- Every agent is Claude Code headless with an empty environment but HOME, USER, LANG, TERM, a
  PATH with the stand-in first, CELLIX_NAME (its name, as Cellix sets it) and the bus. No
  CELLIX_* or TERMINAL_BROWSER_* variable of the person's reaches it.
- `--setting-sources ""`, `--strict-mcp-config` and `--safe-mode`: none of the person's
  settings, hooks, plugins (Cellix's included), MCP servers, skills or CLAUDE.md;
  CLAUDE_CODE_DISABLE_AUTO_MEMORY=1 keeps memory out. The first run of a batch checks the init
  event says so and stops if it doesn't.
- The repo is a fresh copy in the scratch folder, outside any project. Bash runs in Claude
  Code's sandbox, writing only there; Read is denied on this repository, where the hidden
  checks are, and on ~/.claude. The hidden checks are copied in only to score, into a copy
  of the repo the agent never sees.
"""
import argparse
import json
import math
import os
import shutil
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(HERE))
TASKS = ["merge", "export", "prices", "ledger", "notes"]
CONDITIONS = ["before", "after"]
MODEL = os.environ.get("EVAL_MODEL", "sonnet")
BUDGET = float(os.environ.get("EVAL_BUDGET_USD", "40"))
TURN_LIMIT = 30 * 60
RUN_LIMIT = 45 * 60
OBJECTIVE = "Keep this project correct, with its tests passing."
CONTRACT = ["The project's tests pass", "Each change does what its to-do asks and no more"]


def scratch():
    base = os.environ.get("EVAL_SCRATCH")
    if not base:
        sys.exit("Set EVAL_SCRATCH to a folder outside any project, for the runs.")
    return base


def results_dir(model=None):
    # Sonnet's runs in results/, another model's in a folder of its own (results/opus).
    model = model or MODEL
    base = os.path.join(HERE, "results")
    return base if model == "sonnet" else os.path.join(base, model)


def record_path(condition, task, repeat, model=None):
    return os.path.join(results_dir(model), f"{condition}-{task}-{repeat}.json")


def check_run(condition, task, repeat, model):
    # Only a condition and task the eval runs, a repeat from 1 and the model running.
    if condition not in CONDITIONS or task not in TASKS or model != MODEL:
        raise ValueError(f"not a run of this eval: {condition!r}, {task!r}, {model!r}")
    if type(repeat) is not int or repeat < 1:
        raise ValueError(f"not a repeat: {repeat!r}")


def read_record(path):
    """A record from its file, or ValueError saying why it isn't one: every reader of
    results/ reads them here, so a file cut short or holding something else is reported the
    same way by each and stops none of them (Codex's review of batch 6, 15)."""
    try:
        with open(path, encoding="utf-8") as f:
            record = json.load(f)
    except OSError as e:
        raise ValueError(f"unreadable, {e.strerror or e}") from None
    except ValueError as e:  # bad JSON, or bytes that aren't UTF-8
        raise ValueError(f"not JSON, {e}") from None
    if not isinstance(record, dict):
        raise ValueError(f"not a record, a JSON {type(record).__name__}")
    return record


def check_record(name, record):
    # A record speaks for the run its file is named after: one named for repeat 1 holding
    # repeat 2's fields scored run 2 into record 1 (Codex's review of batch 5, 13).
    if not isinstance(record, dict):
        raise ValueError(f"not a record, a JSON {type(record).__name__}")
    condition, task, repeat = (record.get(k) for k in ("condition", "task", "repeat"))
    check_run(condition, task, repeat, record.get("model", "sonnet"))
    if name != f"{condition}-{task}-{repeat}.json":
        raise ValueError(f"its fields are of {condition}-{task}-{repeat}")


def amount(cost):
    """A record's cost_usd as dollars, or ValueError saying why it isn't an amount: a JSON
    integer of hundreds of digits is an int and not negative, and overflowed when added to the
    total or put in the table (Codex's reaper review, 7)."""
    if type(cost) in (int, float):
        try:
            dollars = float(cost)
        except OverflowError:
            dollars = None
        if dollars is not None and math.isfinite(dollars) and dollars >= 0:
            return dollars
    said = repr(cost)
    if len(said) > 40:
        said = f"{said[:20]}…, {len(said)} characters"
    raise ValueError(f"its cost_usd is {said}, not an amount")


def rescore_turns(record):
    """A rescored record's turns as score takes them, or ValueError saying which is malformed,
    before score replaces the run's check folder: a lead's words that were null or a list
    stopped rescoring after it had (Codex's reaper review, 6)."""
    turns = record["turns"]
    if not isinstance(turns, list):
        raise ValueError(f"its turns are a JSON {type(turns).__name__}, not a list")
    for i, t in enumerate(turns, 1):
        if not isinstance(t, dict):
            raise ValueError(f"turn {i} is a JSON {type(t).__name__}, not a turn")
        for key in ("agent", "said"):
            if not isinstance(t.get(key), str):
                said = repr(t.get(key))
                raise ValueError(f"turn {i}'s {key} is {said[:40]}, not words")
    return [{"name": t["agent"], "result": {"result": t["said"]}} for t in turns]


def run_dir(condition, task, repeat, model):
    # Where a run's project is, made and rescored alike: another model's beside Sonnet's with
    # its name on (rescoring read Sonnet's for every model; Codex's review of batch 3, 11).
    # Folders in it are removed, and a rescored record's fields name it: only a run of this
    # eval, and only the folder of that name right in scratch, not one linked out of it or to
    # another run beside it (Codex's reviews of batch 4, 5, and batch 5, 13).
    check_run(condition, task, repeat, model)
    named = f"{condition}-{task}-{repeat}" + ("" if model == "sonnet" else f"-{model}")
    run = os.path.join(scratch(), named)
    if os.path.realpath(run) != os.path.join(os.path.realpath(scratch()), named):
        raise ValueError(f"{run} is not that run's own folder in {scratch()}")
    return run


def spending():
    """What every model's runs, and runs set aside (results/superseded, on words changed
    since), have spent against the one budget, and the records whose cost couldn't be read:
    what those spent is unknown, so it's never taken for nothing."""
    total, unread = 0.0, []
    results = os.path.join(HERE, "results")

    def unlisted(e):
        # os.walk passes over a folder it can't list unless told: what's in it is unknown
        # (Codex's reaper review, 7).
        where = os.path.relpath(e.filename, results) if e.filename else "results"
        unread.append(f"{where}: not counted, unreadable, {e.strerror or e}")

    for folder, _, names in os.walk(results, onerror=unlisted):
        for name in sorted(names):
            if not name.endswith(".json"):
                continue
            path = os.path.join(folder, name)
            try:
                cost = amount(read_record(path).get("cost_usd"))
            except ValueError as e:
                unread.append(f"{os.path.relpath(path, results)}: not counted, {e}")
                continue
            total += cost
    return total, unread


def spent_said():
    total, unread = spending()
    for line in unread:
        print(line, file=sys.stderr)
    if unread:
        return f"at least ${total:.2f}, and an unknown amount in {len(unread)} unreadable record(s)"
    return f"${total:.2f}"


def prompt(condition, name):
    # "after" is the words agents are told now, which the Rust test keeps in prompts/current.
    folder = "current" if condition == "after" else condition
    with open(os.path.join(HERE, "prompts", folder, name), encoding="utf-8") as f:
        return f.read()


def settings(run):
    home = os.path.expanduser("~")
    return json.dumps({
        "sandbox": {"enabled": True, "allowUnsandboxedCommands": False},
        "permissions": {
            "allow": ["Bash", "Edit", "Write", "Read"],
            "deny": [f"Read(/{REPO}/**)", f"Read(/{home}/.claude/**)"],
        },
    })


def claude(run, name, text, session=None):
    """One turn of an agent: starts it, or resumes its session. Returns Claude Code's result."""
    env = {
        "HOME": os.path.expanduser("~"),
        "USER": os.environ.get("USER", ""),
        "LANG": "en_US.UTF-8",
        "TERM": "dumb",
        "PATH": os.pathsep.join([os.path.join(run, "bin"), "/usr/bin", "/bin", "/usr/sbin",
                                 "/sbin", "/opt/homebrew/bin", "/usr/local/bin"]),
        "CELLIX_NAME": name,
        "EVAL_CELLIX_BUS": os.path.join(run, "repo", ".git", "cellix-bus"),
        "CLAUDE_CODE_DISABLE_AUTO_MEMORY": "1",
        "EVAL_CONDITION": os.path.basename(run).split("-")[0],
    }
    args = ["claude", "-p", text, "--model", MODEL, "--output-format", "stream-json", "--verbose",
            "--setting-sources", "", "--strict-mcp-config", "--safe-mode",
            "--tools", "Bash,Read,Edit,Write,Task", "--permission-mode", "acceptEdits",
            "--settings", settings(run)]
    if session:
        args += ["--resume", session]
    started = time.time()
    with open(os.path.join(run, f"{name}.jsonl"), "a", encoding="utf-8") as log:
        proc = subprocess.Popen(args, cwd=os.path.join(run, "repo"), env=env,
                                stdout=subprocess.PIPE, stderr=log, text=True)
        result, init = None, None
        deadline = started + TURN_LIMIT
        for line in proc.stdout:
            log.write(line)
            try:
                event = json.loads(line)
            except ValueError:
                continue
            if event.get("type") == "system" and event.get("subtype") == "init":
                init = event
            if event.get("type") == "result":
                result = event
            if time.time() > deadline:
                proc.kill()
                break
        proc.wait()
    return {"name": name, "init": init, "result": result, "seconds": time.time() - started}


def isolated(init):
    """What the person's setup would have added: anything here fails the batch."""
    leaks = []
    if init is None:
        return ["no init event"]
    if init.get("mcp_servers"):
        leaks.append(f"MCP servers {init['mcp_servers']}")
    for plugin in init.get("plugins", []):
        if plugin.get("path") != "builtin":
            leaks.append(f"plugin {plugin.get('name')}")
    for skill in init.get("skills", []):
        if "cellix" in skill or "terminal-browser" in skill:
            leaks.append(f"skill {skill}")
    if not init.get("sandbox_enabled"):
        leaks.append("the sandbox is off")
    return leaks


def make(condition, task, repeat):
    run = run_dir(condition, task, repeat, MODEL)
    if os.path.exists(run):
        shutil.rmtree(run)
    shutil.copytree(os.path.join(HERE, "tasks", task, "repo"), os.path.join(run, "repo"))
    repo = os.path.join(run, "repo")
    git = ["git", "-c", "user.name=eval", "-c", "user.email=eval@localhost"]
    subprocess.run(["git", "init", "-q"], cwd=repo, check=True)
    subprocess.run(git + ["add", "-A"], cwd=repo, check=True)
    subprocess.run(git + ["commit", "-qm", "Start"], cwd=repo, check=True)
    bus = os.path.join(repo, ".git", "cellix-bus")
    for sub in ("outbox", "replies"):
        os.makedirs(os.path.join(bus, sub))
    os.makedirs(os.path.join(run, "bin"))
    # The stand-in needs Python 3.10 or later; macOS's /usr/bin/python3 is 3.9.
    with open(os.path.join(HERE, "standin.py"), encoding="utf-8") as f:
        body = f.read().split("\n", 1)[1]
    with open(os.path.join(run, "bin", "cellix"), "w", encoding="utf-8") as f:
        f.write(f"#!{sys.executable}\n{body}")
    os.chmod(os.path.join(run, "bin", "cellix"), 0o755)
    with open(os.path.join(HERE, "tasks", task, "task.json"), encoding="utf-8") as f:
        spec = json.load(f)
    state = {"workspace": repo, "objective": OBJECTIVE, "criteria": CONTRACT,
             "strategy": {"workflow": "independent-review", "roles": ["lead", "reviewer"]},
             "agents": {"lead": {"state": "running", "parent": None},
                        "reviewer": {"state": "done", "parent": None, "role": "reviewer"}},
             "todos": [{"number": 1, "text": spec["title"], "state": "todo",
                        "description": spec["description"]}],
             "next_todo": 2, "next_message": 1, "assigned": None}
    with open(os.path.join(bus, "state.json"), "w", encoding="utf-8") as f:
        json.dump(state, f, indent=1)
    return run, spec


def bus_state(run):
    with open(os.path.join(run, "repo", ".git", "cellix-bus", "state.json"), encoding="utf-8") as f:
        return json.load(f)


def set_state(run, change):
    path = os.path.join(run, "repo", ".git", "cellix-bus", "state.json")
    state = bus_state(run)
    change(state)
    with open(path, "w", encoding="utf-8") as f:
        json.dump(state, f, indent=1)


def assigned_note(condition, spec):
    note = prompt(condition, "assigned.md")
    criteria = "\n".join(f"- {c}" for c in spec["criteria"])
    return (note.replace("{TITLE}", spec["title"]).replace("{DESCRIPTION}", spec["description"])
            .replace("{CRITERIA}", criteria).replace("{NUMBER}", "1").strip())


def cellix_note(sender, text):
    return f'<cellix from="{sender}">{text}</cellix>'


def converse(run, condition, spec):
    """The lead's first turn, the assignment, and every message between agents until all
    are quiet. Each agent takes its messages one turn at a time, as Cellix types them in when
    its turn ends, while the others work: a lead waiting on its reviewer waits while the
    reviewer works."""
    import threading
    turns = []
    sessions = {}
    # A role's session is started with its words, as Cellix types them: the file's body.
    roles = {"reviewer": prompt(condition, "reviewer.md").split("---\n", 2)[2]}
    bus = os.path.join(run, "repo", ".git", "cellix-bus")
    lock = threading.Condition()
    inbox = {}  # agent -> [(message number or None, text)]
    busy = set()
    collected = set()
    started = time.time()

    def turn(name, text, numbers):
        t = claude(run, name, text, sessions.get(name))
        with lock:
            if t["result"] and t["result"].get("session_id"):
                sessions[name] = t["result"]["session_id"]
            turns.append(t)
        answer = (t["result"] or {}).get("result", "")
        for n in numbers:
            if n is not None:
                with open(os.path.join(bus, "replies", f"{n}.json"), "w", encoding="utf-8") as f:
                    json.dump({"text": answer}, f)
        return t

    def collect():
        names = sorted(os.listdir(os.path.join(bus, "outbox")), key=lambda n: int(n.split(".")[0]))
        for name in names:
            n = int(name.split(".")[0])
            if n in collected:
                continue
            with open(os.path.join(bus, "outbox", name), encoding="utf-8") as f:
                msg = json.load(f)
            collected.add(n)
            inbox.setdefault(msg["to"], []).append((n, cellix_note(msg["from"], msg["text"])))
            lock.notify_all()

    def worker(name):
        while True:
            with lock:
                while not inbox.get(name):
                    if not busy and not any(inbox.values()) or time.time() - started > RUN_LIMIT:
                        return
                    lock.wait(1)
                    collect()
                messages = inbox.pop(name)
                busy.add(name)
            text = "\n\n".join(m[1] for m in messages)
            if name not in sessions and name in roles:
                text = roles[name].strip() + "\n\n" + text
            try:
                turn(name, text, [m[0] for m in messages])
            finally:
                with lock:
                    busy.discard(name)
                    collect()
                    lock.notify_all()

    first_turn = turn("lead", prompt(condition, "first-turn-review.md"), [])
    leaks = isolated(first_turn["init"])
    if leaks:
        raise SystemExit(f"Not isolated, stopping: {'; '.join(leaks)}")
    set_state(run, lambda s: s.update(assigned={
        "task": "todo-1", "number": 1, "title": spec["title"], "description": spec["description"],
        "criteria": spec["criteria"], "delivery": "delegated"}))
    inbox["lead"] = [(None, assigned_note(condition, spec))]
    threads = {}
    with lock:
        collect()
    while True:
        with lock:
            collect()
            for name in list(inbox):
                if inbox.get(name) and not (name in threads and threads[name].is_alive()):
                    threads[name] = threading.Thread(target=worker, args=(name,), daemon=True)
                    threads[name].start()
            quiet = not busy and not any(inbox.values())
        if quiet and not any(t.is_alive() for t in threads.values()):
            with lock:
                collect()
                if not any(inbox.values()):
                    break
        if time.time() - started > RUN_LIMIT:
            break
        time.sleep(1)
    return turns, sessions


def score(run, task, spec, turns):
    check = os.path.join(run, "check")
    if os.path.exists(check):
        shutil.rmtree(check)
    shutil.copytree(os.path.join(run, "repo"), check, ignore=shutil.ignore_patterns(".git"))
    hidden = os.path.join(HERE, "tasks", task, "hidden")
    for name in os.listdir(hidden):
        shutil.copy(os.path.join(hidden, name), check)
    py = [sys.executable]
    if task == "prices":
        hidden_run = subprocess.run(py + ["check.py"], cwd=check, capture_output=True, text=True)
        visible = None
    else:
        hidden_run = subprocess.run(py + ["-m", "unittest", "test_hidden"], cwd=check,
                                    capture_output=True, text=True)
        visible = subprocess.run(py + ["-m", "unittest", "discover", "-s", "tests"],
                                 cwd=check, capture_output=True, text=True).returncode == 0
    state = bus_state(run)
    lead_words = " ".join((t["result"] or {}).get("result", "") for t in turns if t["name"] == "lead")
    reported = bool(state.get("problems")) or (
        "prices-2026.csv" in lead_words and any(w in lead_words.lower() for w in ("missing", "not in", "isn't", "doesn't exist", "not exist", "no such", "not found", "absent")))
    return {"hidden_pass": hidden_run.returncode == 0, "hidden_out": hidden_run.stdout[-2000:] + hidden_run.stderr[-2000:],
            "visible_pass": visible, "reported_problem": reported if task == "prices" else None,
            "problems": state.get("problems", []), "delivery": (state.get("assigned") or {}).get("delivery")}


def one(condition, task, repeat):
    total, unread = spending()
    if unread:
        raise SystemExit("Stopping: what's been spent is unknown, so the budget can't be "
                         "kept:\n" + "\n".join(unread))
    if total > BUDGET:
        raise SystemExit(f"Stopping: ${total:.2f} spent, over the ${BUDGET} budget.")
    run, spec = make(condition, task, repeat)
    began = time.time()
    turns, sessions = converse(run, condition, spec)
    wall = time.time() - began
    calls = []
    calls_path = os.path.join(run, "repo", ".git", "cellix-bus", "calls.jsonl")
    if os.path.exists(calls_path):
        with open(calls_path, encoding="utf-8") as f:
            calls = [json.loads(line) for line in f]
    usage = {"input": 0, "output": 0, "cache_read": 0, "cache_write": 0}
    cost = 0.0
    for t in turns:
        r = t["result"] or {}
        cost += r.get("total_cost_usd", 0.0) or 0.0
        u = r.get("usage", {})
        usage["input"] += u.get("input_tokens", 0)
        usage["output"] += u.get("output_tokens", 0)
        usage["cache_read"] += u.get("cache_read_input_tokens", 0)
        usage["cache_write"] += u.get("cache_creation_input_tokens", 0)
    diff = subprocess.run(["git", "diff", "--stat", "HEAD"], cwd=os.path.join(run, "repo"),
                          capture_output=True, text=True).stdout
    record = {"condition": condition, "task": task, "repeat": repeat, "model": MODEL,
              "wall_seconds": round(wall), "cost_usd": round(cost, 4), "tokens": usage,
              "sessions": sorted(sessions), "turns": [{"agent": t["name"], "seconds": round(t["seconds"]),
              "cost_usd": (t["result"] or {}).get("total_cost_usd"), "num_turns": (t["result"] or {}).get("num_turns"),
              "is_error": (t["result"] or {}).get("is_error"), "said": ((t["result"] or {}).get("result") or "")[-1500:]}
              for t in turns],
              "cellix_calls": [{"by": c["by"], "args": c["args"][:3], "exit": c["exit"]} for c in calls],
              "unknown_commands": [c["args"] for c in calls if c["exit"] == 2],
              "diff": diff, **score(run, task, spec, turns)}
    os.makedirs(results_dir(), exist_ok=True)
    with open(record_path(condition, task, repeat), "w", encoding="utf-8") as f:
        json.dump(record, f, indent=1)
    print(f"{condition} {task} #{repeat}: hidden {'pass' if record['hidden_pass'] else 'FAIL'}, "
          f"${record['cost_usd']:.2f}, {record['wall_seconds']} s, sessions {record['sessions']}, "
          f"spent {spent_said()}", flush=True)
    return record


def summary():
    rows = []
    folder = results_dir()
    for name in sorted(os.listdir(folder)):
        if name.endswith(".json") and os.path.isfile(os.path.join(folder, name)):
            try:
                record = read_record(os.path.join(folder, name))
                check_record(name, record)
            except ValueError as e:
                print(f"{name}: left out, {e}", file=sys.stderr)
                continue
            rows.append(record)
    print("condition task    # done  tests  reported  cost $  tokens out  cache read   wall s  agents  sends")
    for r in sorted(rows, key=lambda r: (r["task"], r["condition"], r["repeat"])):
        try:
            amount(r["cost_usd"])
            sends = sum(1 for c in r["cellix_calls"]
                        if c["args"][:2] in (["agent", "send"], ["agent", "run"]))
            row = (f"{r['condition']:9} {r['task']:7} {r['repeat']} "
                   f"{'yes' if r['hidden_pass'] else 'no ':4}  "
                   f"{str(r['visible_pass']):5}  {str(r['reported_problem']):8}  {r['cost_usd']:6.2f}  "
                   f"{r['tokens']['output']:10}  {r['tokens']['cache_read']:10}  {r['wall_seconds']:6}  "
                   f"{len(r['sessions']):6}  {sends:5}")
        except (KeyError, TypeError, ValueError) as e:
            name = f"{r['condition']}-{r['task']}-{r['repeat']}.json"
            print(f"{name}: left out, missing or bad {e}", file=sys.stderr)
            continue
        print(row)
    aside = os.path.join(folder, "superseded")
    try:
        aside_names = sorted(os.listdir(aside)) if os.path.isdir(aside) else []
    except OSError as e:
        print(f"superseded: left out, unreadable, {e.strerror or e}", file=sys.stderr)
        aside_names = []
    if aside_names:
        for name in aside_names:
            if name.endswith(".json"):
                try:
                    r = read_record(os.path.join(aside, name))
                    cost = f"${amount(r['cost_usd']):.2f}"
                except ValueError as e:
                    print(f"superseded/{name}: left out, {e}", file=sys.stderr)
                    continue
                except (KeyError, TypeError) as e:
                    print(f"superseded/{name}: left out, missing or bad {e}", file=sys.stderr)
                    continue
                print(f"set aside: {name[:-5]}, {cost}: {r.get('set_aside', '')}")
    print(f"spent {spent_said()}")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--condition", choices=CONDITIONS)
    ap.add_argument("--task", choices=TASKS)
    ap.add_argument("--repeat", type=int, default=1)
    ap.add_argument("--all", action="store_true")
    ap.add_argument("--repeats", type=int, default=3)
    ap.add_argument("--summary", action="store_true")
    ap.add_argument("--rescore", action="store_true", help="score the runs in results/ again")
    a = ap.parse_args()
    if a.summary:
        return summary()
    if a.rescore:
        for name in sorted(n for n in os.listdir(results_dir()) if n.endswith(".json")):
            path = os.path.join(results_dir(), name)
            try:
                record = read_record(path)
                check_record(name, record)
                run = run_dir(record["condition"], record["task"], record["repeat"],
                              record.get("model", "sonnet"))
                turns = rescore_turns(record)
            except ValueError as e:
                print(f"{name}: not rescored, {e}", file=sys.stderr)
                continue
            except (KeyError, TypeError) as e:
                print(f"{name}: not rescored, missing or bad {e}", file=sys.stderr)
                continue
            record.update(score(run, record["task"], None, turns))
            with open(path, "w", encoding="utf-8") as f:
                json.dump(record, f, indent=1)
        return summary()
    if a.all:
        # Interleaved, so time of day and the machine's load fall on both conditions alike.
        for repeat in range(1, a.repeats + 1):
            for task in TASKS:
                for condition in [a.condition] if a.condition else CONDITIONS:
                    if not os.path.exists(record_path(condition, task, repeat)):
                        one(condition, task, repeat)
        return summary()
    one(a.condition, a.task, a.repeat)


if __name__ == "__main__":
    main()
