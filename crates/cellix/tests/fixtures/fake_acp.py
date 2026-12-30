#!/usr/bin/env python3
"""A stand-in agent that speaks the Agent Client Protocol (version 1) over stdio, for tests.

It answers initialize and session/new, and plays a turn for each session/prompt by what the
prompt says:

- always: a reply in two chunks, a plan, and a tool call that reads notes.txt through the
  client (fs/read_text_file);
- "edit": asks permission to edit notes.txt; allowed, it writes it through the client
  (fs/write_text_file) with a line added, denied, it says so;
- "run": runs `echo` through the client's terminal (terminal/create, wait_for_exit, output,
  release) and shows it;
- "slow": works until session/cancel comes, then ends the turn as cancelled;
- "die": prints why to stderr and exits 3.

The file is notes.txt, or the one named as the first argument or in FAKE_ACP_FILE. A read or write
the client refuses is said, with its reason. Every turn that isn't cancelled ends with "Done." and stopReason end_turn. No network.
"""

import json
import os
import re
import queue
import sys
import threading
import time

incoming = queue.Queue()
answers = {}
answered = threading.Condition()
cancelled = threading.Event()
next_id = [100]
lock = threading.Lock()


def send(message):
    message["jsonrpc"] = "2.0"
    with lock:
        sys.stdout.write(json.dumps(message) + "\n")
        sys.stdout.flush()


def ask(method, params):
    """A request to the client, waiting for its answer."""
    with lock:
        next_id[0] += 1
        mine = next_id[0]
    send({"id": mine, "method": method, "params": params})
    with answered:
        while mine not in answers:
            answered.wait(30)
        return answers.pop(mine)


def update(session, what):
    send({"method": "session/update", "params": {"sessionId": session, "update": what}})


def say(session, text):
    update(session, {"sessionUpdate": "agent_message_chunk",
                     "content": {"type": "text", "text": text}})


def refused(session, what, answer):
    """Says why the client refused a file, where it did."""
    if "error" in answer:
        say(session, "\n\n" + what + " refused: " + answer["error"].get("message", ""))


def reader():
    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        message = json.loads(line)
        if "method" not in message and "id" in message:
            with answered:
                answers[message["id"]] = message
                answered.notify_all()
        elif message.get("method") == "session/cancel":
            cancelled.set()
        else:
            incoming.put(message)
    os._exit(0)


def turn(message, cwd):
    params = message["params"]
    session = params["sessionId"]
    text = " ".join(block.get("text", "") for block in params["prompt"])
    cancelled.clear()
    if "die" in text:
        sys.stderr.write("fake agent fell over\n")
        sys.stderr.flush()
        os._exit(3)
    say(session, "Looking ")
    say(session, "at it.")
    update(session, {"sessionUpdate": "plan", "entries": [
        {"content": "Read the notes", "priority": "high", "status": "in_progress"},
        {"content": "Answer", "priority": "medium", "status": "pending"}]})
    named = sys.argv[1] if len(sys.argv) > 1 else os.environ.get("FAKE_ACP_FILE", "notes.txt")
    # "file:other.txt": that file, for this turn.
    other = re.search(r"file:(\S+)", text)
    if other:
        named = other.group(1)
    notes = os.path.join(cwd, named)
    update(session, {"sessionUpdate": "tool_call", "toolCallId": "read-1",
                     "title": "Read " + named, "kind": "read", "status": "in_progress",
                     "locations": [{"path": notes}]})
    # "lines 1-2": those lines only, each range asked for in turn, and what came put together.
    content = ""
    for first, last in re.findall(r"lines (\d+)-(\d+)", text) or [(None, None)]:
        asked = {"sessionId": session, "path": notes}
        if first:
            asked.update(line=int(first), limit=int(last) - int(first) + 1)
        read = ask("fs/read_text_file", asked)
        content += read.get("result", {}).get("content", "")
    refused(session, "read", read)
    first = content.splitlines()[0] if content else "(empty)"
    update(session, {"sessionUpdate": "tool_call_update", "toolCallId": "read-1",
                     "status": "completed",
                     "content": [{"type": "content",
                                  "content": {"type": "text", "text": "first line: " + first}}]})
    update(session, {"sessionUpdate": "plan", "entries": [
        {"content": "Read the notes", "priority": "high", "status": "completed"},
        {"content": "Answer", "priority": "medium", "status": "in_progress"}]})
    if "edit" in text:
        # A plan the test leaves in the folder: fields that make the call another kind of
        # request, and updates to send while it waits on the person, once the test writes
        # fake_acp_go; then it says "Updates sent." (#172).
        # Or given whole in FAKE_ACP_PLAN, as the tour gives it: a file in the project shows in
        # the pictures' Explorer.
        planned = os.path.join(cwd, "fake_acp_plan.json")
        plan = {}
        if os.environ.get("FAKE_ACP_PLAN"):
            plan = json.loads(os.environ["FAKE_ACP_PLAN"])
        elif os.path.exists(planned):
            with open(planned) as f:
                plan = json.load(f)
        call = {"toolCallId": "edit-1", "title": "Edit " + named, "kind": "edit",
                "status": "pending", "locations": [{"path": notes}]}
        call.update(plan.get("call", {}))
        time.sleep(plan.get("after", 0))  # seconds before it asks
        update(session, dict(call, sessionUpdate="tool_call"))
        asked = {
            "sessionId": session, "toolCall": call,
            "options": [
                {"optionId": "allow", "name": "Allow", "kind": "allow_once"},
                {"optionId": "always", "name": "Always allow", "kind": "allow_always"},
                {"optionId": "reject", "name": "Reject", "kind": "reject_once"}]}
        later = plan.get("later", [])
        if later:
            with lock:
                next_id[0] += 1
                mine = next_id[0]
            send({"id": mine, "method": "session/request_permission", "params": asked})
            go = os.path.join(cwd, "fake_acp_go")
            while not os.path.exists(go):
                time.sleep(0.02)
            for change in later:
                update(session, dict(change, sessionUpdate="tool_call_update",
                                     toolCallId="edit-1"))
            say(session, " Updates sent.")
            with answered:
                while mine not in answers:
                    answered.wait(30)
                answer = answers.pop(mine)
        else:
            answer = ask("session/request_permission", asked)
        outcome = answer.get("result", {}).get("outcome", {})
        if outcome.get("outcome") == "cancelled":
            send({"id": message["id"], "result": {"stopReason": "cancelled"}})
            return
        if outcome.get("optionId") in ("allow", "always"):
            new = content + "edited by the fake agent\n"
            # "swap": one word for another, so what was read stays the kind of file it was.
            if "swap" in text:
                new = content.replace("milk", "eggs")
            # "write:": what follows, whatever was read.
            if "write:" in text:
                new = text.split("write:", 1)[1]
            wrote = ask("fs/write_text_file",
                        {"sessionId": session, "path": notes, "content": new})
            refused(session, "write", wrote)
            # "twice": a second write on the first, with no read between.
            if "twice" in text:
                new = new + "and again\n"
                ask("fs/write_text_file", {"sessionId": session, "path": notes, "content": new})
            update(session, {"sessionUpdate": "tool_call_update", "toolCallId": "edit-1",
                             "status": "completed",
                             "content": [{"type": "diff", "path": notes,
                                          "oldText": content, "newText": new}]})
        else:
            update(session, {"sessionUpdate": "tool_call_update", "toolCallId": "edit-1",
                             "status": "failed"})
            say(session, " Not allowed, so I left it.")
    if "run" in text:
        made = ask("terminal/create", {"sessionId": session, "command": "echo",
                                       "args": ["hello from a command"], "cwd": cwd})
        terminal = made["result"]["terminalId"]
        update(session, {"sessionUpdate": "tool_call", "toolCallId": "run-1",
                         "title": "Run echo", "kind": "execute", "status": "in_progress",
                         "content": [{"type": "terminal", "terminalId": terminal}]})
        ask("terminal/wait_for_exit", {"sessionId": session, "terminalId": terminal})
        out = ask("terminal/output", {"sessionId": session, "terminalId": terminal})
        update(session, {"sessionUpdate": "tool_call_update", "toolCallId": "run-1",
                         "status": "completed"})
        say(session, " It printed: " + out["result"]["output"].strip())
        ask("terminal/release", {"sessionId": session, "terminalId": terminal})
    if "slow" in text:
        update(session, {"sessionUpdate": "tool_call", "toolCallId": "slow-1",
                         "title": "Think for a long while", "kind": "think",
                         "status": "in_progress"})
        if cancelled.wait(60):
            update(session, {"sessionUpdate": "tool_call_update", "toolCallId": "slow-1",
                             "status": "failed"})
            send({"id": message["id"], "result": {"stopReason": "cancelled"}})
            return
    say(session, " Done.")
    send({"id": message["id"], "result": {"stopReason": "end_turn"}})


def main():
    threading.Thread(target=reader, daemon=True).start()
    cwd = os.getcwd()
    # Optional local handshake for testing the account picker. No credentials or network.
    needs_auth = "--sign-in" in sys.argv[2:] or os.environ.get("FAKE_ACP_SIGN_IN") == "1"
    methods = [{"id": "test-provider", "name": "Use test account"}] if needs_auth else []
    while True:
        message = incoming.get()
        method = message.get("method")
        if method == "initialize":
            send({"id": message["id"], "result": {
                "protocolVersion": 1,
                "agentCapabilities": {"loadSession": False},
                "agentInfo": {"name": "fake-acp", "title": "Fake ACP", "version": "1.0"},
                "authMethods": methods}})
        elif method == "authenticate":
            if message["params"]["methodId"] == "test-provider":
                needs_auth = False
                send({"id": message["id"], "result": {}})
            else:
                send({"id": message["id"], "error": {"code": -32602, "message": "No such method"}})
        elif method == "session/new":
            if needs_auth:
                send({"id": message["id"], "error": {"code": -32000, "message": "Sign in first"}})
                continue
            cwd = message["params"]["cwd"]
            send({"id": message["id"], "result": {"sessionId": "fake-1"}})
        elif method == "session/prompt":
            threading.Thread(target=turn, args=(message, cwd), daemon=True).start()
        elif "id" in message:
            send({"id": message["id"],
                  "error": {"code": -32601, "message": method + " isn't known"}})


if __name__ == "__main__":
    main()
