#!/usr/bin/env python3
"""A stand-in `cellix` for the harness prompt eval (harness/eval/run.py).

It does what the harness's words ask an agent to run, the way the real commands answer, and
logs every call to the run's bus, so a run measures the words and not Cellix. It never
starts an agent itself: a message for another agent is left on the bus, and the runner,
outside the agent's sandbox, starts or resumes that agent and leaves its answer.

The bus is $EVAL_CELLIX_BUS (a folder the runner makes):
  calls.jsonl      every call: its arguments and when
  state.json       the to-dos, the assignment and its delivery state, problems reported
  outbox/N.json    a message for an agent: {"to", "from", "text"}
  replies/N.json   that agent's answer: {"text"}
A command this file doesn't know is logged and refused with exit 2, as the real one does,
so a word the prompts name that the product lacks shows up in the results.
"""
import json
import os
import sys
import time

BUS = os.environ["EVAL_CELLIX_BUS"]
ME = os.environ.get("CELLIX_NAME", "lead")


def path(*parts):
    return os.path.join(BUS, *parts)


def log(args, code):
    with open(path("calls.jsonl"), "a", encoding="utf-8") as f:
        f.write(json.dumps({"at": time.time(), "by": ME, "args": args, "exit": code}) + "\n")


def state():
    with open(path("state.json"), encoding="utf-8") as f:
        return json.load(f)


def save(s):
    tmp = path("state.json.tmp")
    with open(tmp, "w", encoding="utf-8") as f:
        json.dump(s, f, indent=1)
    os.replace(tmp, path("state.json"))


def out(value):
    print(value if isinstance(value, str) else json.dumps(value))


class Refused(Exception):
    def __init__(self, code, words):
        super().__init__(words)
        self.code = code


def flag(args, name, default=None):
    if name in args:
        i = args.index(name)
        value = args[i + 1] if i + 1 < len(args) else default
        del args[i : i + 2]
        return value
    return default


# --- cellix agent -------------------------------------------------------------------------


def agents(s):
    return [{"name": n, "kind": "claude", "state": a["state"], "detail": "", "parent": a.get("parent")}
            for n, a in s["agents"].items()]


def send(s, name, text, start=None):
    if name not in s["agents"] and start is None:
        raise Refused(3, f"cellix agent: no agent called {name}")
    n = s["next_message"]
    s["next_message"] += 1
    s["agents"].setdefault(name, {"state": "running", "parent": ME, "role": start})
    s["agents"][name]["state"] = "running"
    s["agents"][name]["waiting_on"] = n
    save(s)
    with open(path("outbox", f"{n}.json"), "w", encoding="utf-8") as f:
        json.dump({"to": name, "from": ME, "text": text, "start": start}, f)
    return n


def reply(n):
    p = path("replies", f"{n}.json")
    if os.path.exists(p):
        with open(p, encoding="utf-8") as f:
            return json.load(f)
    return None


def wait(name, timeout=180):
    end = time.time() + timeout
    while time.time() < end:
        s = state()
        a = s["agents"].get(name)
        if a is None:
            raise Refused(3, f"cellix agent: no agent called {name}")
        n = a.get("waiting_on")
        if n is None or reply(n) is not None:
            a["state"] = "done"
            save(s)
            return {"name": name, "state": "done", "reason": "done"}
        time.sleep(1)
    raise Refused(124, json.dumps({"name": name, "state": "running", "reason": "timeout"}))


def agent(args):
    s = state()
    match args:
        case ["ls", *_]:
            return agents(s)
        case ["send", name, *rest]:
            rest = list(rest)
            waits = "--wait" in rest
            rest = [a for a in rest if a not in ("--wait", "--force")]
            flag(rest, "--timeout")
            text = sys.stdin.read() if rest == ["-"] else " ".join(rest)
            send(s, name, text)
            if waits:
                wait(name)
            return {"sent": name}
        case ["run", *rest]:
            rest = list(rest)
            name = flag(rest, "--name") or f"helper-{s['next_message']}"
            flag(rest, "--cwd")
            rest = [a for a in rest if a != "--outlive-parent"]
            if rest and rest[0] in ("claude", "codex", "gemini"):
                rest = rest[1:]
            send(s, name, " ".join(rest), start="helper")
            return {"name": name, "task_sent": True}
        case ["wait", "--children", *_]:
            mine = [n for n, a in s["agents"].items() if a.get("parent") == ME and a["state"] == "running"]
            for name in mine:
                wait(name)
            return {"children": mine, "state": "done"}
        case ["wait", name, *_]:
            return wait(name)
        case ["read", name, *_]:
            a = s["agents"].get(name)
            if a is None:
                raise Refused(3, f"cellix agent: no agent called {name}")
            n = a.get("waiting_on")
            r = reply(n) if n is not None else None
            return r["text"] if r else "(nothing yet)"
        case ["stop", name]:
            s["agents"].pop(name, None)
            save(s)
            return {"stopped": name}
    raise Refused(2, "cellix agent: unknown command")


# --- cellix todo --------------------------------------------------------------------------


def todo(args):
    s = state()
    todos = s["todos"]
    args = list(args)

    def find(ref):
        ref = ref.lstrip("#")
        for t in todos:
            if str(t["number"]) == ref or t["text"] == ref:
                return t
        raise Refused(1, f"cellix todo: no to-do {ref}")

    match args:
        case ["add", *rest]:
            flag(rest, "--active")
            parent = flag(rest, "--parent")
            flag(rest, "--priority")
            flag(rest, "--owner")
            flag(rest, "--comment")
            number = s["next_todo"]
            s["next_todo"] += 1
            todos.append({"number": number, "text": " ".join(rest), "state": "todo", "parent": parent})
            save(s)
            return f"#{number}"
        case ["set", ref, *rest]:
            t = find(ref)
            if rest and not rest[0].startswith("--"):
                t["state"] = rest[0]
            save(s)
            return f"#{t['number']} {t['state']}"
        # As the real one does since #125: no words prints it, an empty argument clears it.
        case ["describe", ref]:
            return find(ref).get("description", "")
        case ["describe", ref, *words]:
            find(ref)["description"] = " ".join(words)
            save(s)
            return "ok"
        case ["show", ref, *rest]:
            t = find(ref)
            if "--json" in rest:
                children = [c for c in todos if c.get("parent") == str(t["number"])]
                return {"item": t, "children": children}
            shown = f"#{t['number']} {t['text']}\nState: {t['state']} · Owner: you · Priority: none\n"
            described = (t.get("description") or "").strip()
            return shown + (f"Description:\n{described}" if described else "No description.")
        case ["edit", ref, *words]:
            find(ref)["text"] = " ".join(words)
            save(s)
            return "ok"
        case ["active", ref, *_]:
            find(ref)
            return "ok"
        case ["rm", ref]:
            todos.remove(find(ref))
            save(s)
            return "ok"
        case ["list", *rest]:
            if "--json" in rest:
                return todos
            return "\n".join(f"#{t['number']} [{t['state']}] {t['text']}" for t in todos) or "No to-dos."
    raise Refused(2, "cellix todo: unknown command")


# --- cellix harness -----------------------------------------------------------------------

STEPS = {"delegate": ("bound", "delegated"), "pull": ("delegated", "offered"),
         "ack": ("offered", "acknowledged"), "finish": ("acknowledged", "reported")}
ORDER = ["bound", "delegated", "offered", "acknowledged", "reported"]


def assigned(s, task):
    work = s.get("assigned")
    if not work or task not in (work["task"], str(work["number"]), f"#{work['number']}"):
        raise Refused(1, "cellix harness: no native binding for this task")
    return work


def handoff(s, work):
    return {"workspace": s["workspace"], "revision": "REVISION", "task": work["task"],
            "outcome": work["title"], "description": work["description"],
            "contract": {"objective": s["objective"], "criteria": work["criteria"]},
            "lead": "lead", "worker": "lead", "checklist": work["criteria"]}


def step(s, work, action, report=None):
    before, after = STEPS[action]
    now = work["delivery"]
    if ORDER.index(now) >= ORDER.index(after):
        pass
    elif now != before:
        raise Refused(1, "cellix harness: operation does not match the current delivery state")
    else:
        work["delivery"] = after
    result = {"task": work["task"], "attempt": 1, "delivery": work["delivery"], "outcome_status": "not_evaluated"}
    if action == "pull":
        result["handoff"] = handoff(s, work)
    if action == "finish":
        work["report"] = report
        result["todo_update"] = "applied"
    return result


def harness(args):
    s = state()
    args = list(args)
    flag(args, "--workspace")
    # What only the new words name isn't in the product the old words went with.
    if os.environ.get("EVAL_CONDITION") == "before" and args[:1] in (["done"], ["report"]):
        raise Refused(2, "cellix harness: unknown command")
    match args:
        case ["revision", *_]:
            return {"revision": "REVISION", "contract": {"objective": s["objective"],
                    "criteria": s["criteria"]}, "strategy": s["strategy"]}
        case ["pin", ref, *_]:
            return {"pinned": ref.lstrip("#"), "revision": "REVISION"}
        case ["native", "inbox"]:
            work = s.get("assigned")
            tasks = []
            if work and work["delivery"] != "reported":
                nxt = {"bound": "delegate", "delegated": "pull", "offered": "ack_if_received_or_reconcile_with_operator",
                       "acknowledged": "finish_after_implementation"}[work["delivery"]]
                tasks.append({"task": work["task"], "attempt": 1, "revision": "REVISION",
                              "delivery": work["delivery"], "leader": True, "worker": True, "next": nxt})
            return {"session": ME, "provider": "claude", "workspace": s["workspace"], "paused": False, "tasks": tasks}
        case ["native", "show", task]:
            return handoff(s, assigned(s, task))
        case ["native", action, task, _attempt, *rest] if action in STEPS:
            work = assigned(s, task)
            report = None
            if action == "finish" and rest:
                summary = flag(rest, "--summary")
                report = {"summary": summary, "artifacts": rest[1::2]}
            result = step(s, work, action, report)
            save(s)
            return result
        case ["done", task, *rest]:
            work = assigned(s, task)
            summary = flag(rest, "--summary")
            if not summary:
                raise Refused(2, "cellix harness done: say what you did with --summary")
            for action in ("pull", "ack", "finish"):
                step(s, work, action, {"summary": summary, "artifacts": rest[1::2]})
            save(s)
            return f"#{work['number']} is done and waits for the person to accept it."
        case ["report", *rest]:
            task = flag(rest, "--task")
            words = " ".join(rest).strip()
            if not words:
                raise Refused(2, "cellix harness report: say what's wrong")
            s.setdefault("problems", []).append({"by": ME, "task": task, "text": words})
            save(s)
            return "Reported. The person sees it in Manage harness."
    raise Refused(2, "cellix harness: unknown command")


def main(argv):
    args = argv[1:]
    try:
        match args:
            case ["agent", *rest]:
                value = agent(rest)
            case ["todo", *rest]:
                value = todo(rest)
            case ["harness", *rest]:
                value = harness(rest)
            case ["plan", *_]:
                value = "Approved."
            case ["evidence", *_]:
                value = "Attached."
            case ["open", *_]:
                value = ""
            case _:
                raise Refused(2, f"cellix: unknown command {' '.join(args[:2])}")
    except Refused as refused:
        log(args, refused.code)
        print(str(refused), file=sys.stderr)
        return refused.code
    log(args, 0)
    if value != "":
        out(value)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
