#!/usr/bin/env python3
"""A deterministic shared-document provider and the agent that bridges it, in one stand-in.

The real path is Cellix telling Claude Code to read or post through an MCP doc tool. This
script stands for both: it reads the prompt Cellix wrote, does what it asks against a small
JSON document (the tool's side), and prints what Claude Code prints for its answer. It keeps
the document, its version and its comments in .shared-doc/state.json, and every prompt it was
given in .shared-doc/prompts/<n>.txt, so a test can check what Cellix asked.

A read prints the doc. A post:
  * finds the same comment already there (a run that posted before its answer was lost) and
    answers with its id, adding nothing;
  * says the document moved rather than adding, when the read version is older and the doc
    marks the quoted words moved;
  * otherwise adds the comment on the copy the prompt names and answers its id.
$HOME/shared-doc-mode may be "lose": the post is added and the script exits with nothing, as
a run whose answer was lost.
"""
import json
import os
import re
import sys

# The run's own folder: the project Cellix started it in.
home = os.getcwd()
state_path = os.path.join(home, ".shared-doc", "state.json")
mode_path = os.path.join(home, ".shared-doc", "mode")
prompts = os.path.join(home, ".shared-doc", "prompts")
os.makedirs(prompts, exist_ok=True)

prompt = sys.stdin.read()
if not prompt:
    prompt = os.environ.get("CELLIX_SIDE_QUESTION", "")
seen = len([name for name in os.listdir(prompts) if name.endswith(".txt")])
with open(os.path.join(prompts, f"{seen + 1}.txt"), "w") as f:
    f.write(prompt)

with open(state_path) as f:
    state = json.load(f)

def answer(obj):
    print(json.dumps({"type": "system", "subtype": "init", "session_id": "shared-1"}))
    print(json.dumps({
        "type": "assistant",
        "message": {"content": [{"type": "tool_use", "name": "mcp__team-docs__read", "input": {}}]},
    }))
    print(json.dumps({
        "type": "result", "subtype": "success", "is_error": False, "result": json.dumps(obj),
    }))
    sys.stdout.flush()

def save():
    with open(state_path, "w") as f:
        json.dump(state, f, indent=1)

def after(prefix, text):
    at = text.find(prefix)
    if at < 0:
        return ""
    rest = text[at + len(prefix):]
    for stop in ("\nRead at version", "\nBefore adding", "\n\n"):
        cut = rest.find(stop)
        if cut >= 0:
            rest = rest[:cut]
    return rest.strip()

def quoted(prompt):
    at = prompt.find("Quoted words: ")
    if at < 0:
        return ""
    rest = prompt[at + len("Quoted words: "):]
    for stop in ("\nThe quoted words appear", "\n\nComment:", "\nRead at version"):
        cut = rest.find(stop)
        if cut >= 0:
            rest = rest[:cut]
    return rest.strip()

def add_comment(quote, text, copy):
    state["next"] = state.get("next", 1) + 1
    ident = f"c{state['next']}"
    state["comments"].append({
        "id": ident, "author": "You", "quote": quote, "text": text,
        "at": "2026-11-28T12:00:00Z", "resolved": False, "replies": [], "copy": copy,
    })
    return ident

def find_comment(quote, text):
    post = state["comments"] if "add this one comment" in prompt else []
    for comment in post:
        if comment.get("author") == "You" and comment.get("quote") == quote and comment.get("text") == text:
            return comment["id"]
    return None

mode = ""
if os.path.exists(mode_path):
    mode = open(mode_path).read().strip()

if "add this one comment" in prompt:
    quote = quoted(prompt)
    text = after("Comment: ", prompt)
    said = re.search(r"copy (\d+) of them", prompt)
    copy = int(said.group(1)) if said else 1
    read = re.search(r"Read at version ([^:\n]+)", prompt)
    read_version = int(read.group(1)) if read and read.group(1).isdigit() else state["version"]
    existing = find_comment(quote, text)
    if existing:
        answer({"id": existing})
        sys.exit(0)
    if read_version < state["version"] and state.get("moved"):
        answer({"error": f"The document is at version {state['version']} now, and the quoted "
                          "words are no longer where they were. Nothing was added."})
        sys.exit(0)
    ident = add_comment(quote, text, copy)
    save()
    if mode == "lose":
        sys.exit(1)
    answer({"id": ident})
    sys.exit(0)

if "add this one reply" in prompt:
    text = after("Reply: ", prompt)
    on = re.search(r"whose id is (\S+)", prompt)
    ident = on.group(1) if on else ""
    for comment in state["comments"]:
        if comment["id"] == ident:
            for reply in comment.get("replies", []):
                if reply.get("author") == "You" and reply.get("text") == text:
                    answer({"id": reply["id"]})
                    sys.exit(0)
            reply_id = f"{ident}r{len(comment.get('replies', [])) + 1}"
            comment.setdefault("replies", []).append({
                "id": reply_id, "author": "You", "text": text,
                "at": "2026-11-28T12:00:00Z",
            })
            save()
            if mode == "lose":
                sys.exit(1)
            answer({"id": reply_id})
            sys.exit(0)
    answer({"error": "That comment is no longer in the document."})
    sys.exit(0)

answer({
    "title": state["title"], "link": state["link"], "version": state["version"],
    "markdown": state["markdown"],
    "comments": [
        {key: value for key, value in comment.items() if key != "copy"}
        for comment in state.get("comments", [])
    ],
})
