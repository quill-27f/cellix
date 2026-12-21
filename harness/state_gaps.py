"""The App suite's run on the state route as a list (#115 step 5).

    python3 -I harness/state_gaps.py <test.log> <gaps.md>
    python3 -I harness/state_gaps.py shard <list.txt> <dir> <size>
    python3 -I harness/state_gaps.py desktop <test.log> <gaps.md>

Reads `harness/x test-state`'s log and writes each test that failed with where and why it
failed, under the surface it tests and the agent who owns that surface on the state route.
The surface is found from the test's module and name, so it's a first sorting, to be
corrected by whoever takes the test.
"""

import re
import sys
from collections import defaultdict

# A test's module says its surface where it's about one; the big modules are sorted by the
# words of the test's name. The first rule that matches gives the surface, and the surface its
# owner (TEAM-039.md and the agents' briefs).
OWNERS = {
    "Agents and conversation": "claude-surfaces",
    "Compass": "claude-gate",
    "Documents and previews": "claude-surfaces",
    "Review and history": "claude-surfaces",
    "Tabs, splits and the side pane": "claude-surfaces",
    "Tree": "claude-surfaces",
    "Dialogs, menus and setup": "claude-surfaces",
    "Workspaces bar and notifications": "claude-surfaces",
    "Look and spacing": "claude-surfaces",
    "Browser": "claude-surfaces",
    "Comments": "claude-panels",
    "Tasks and to-dos": "claude-panels",
    "Settings": "claude-panels",
    "Palette and commands": "claude-panels",
    "Editor": "claude-state",
    "Terminal programs": "claude-state",
}
MODULES = [
    ("Compass", r"::compass_tests::|compass"),
    ("Review and history", r"::(remote_tests|gitops|changes_tests)::"),
    ("Comments", r"::(cards_tests|card_copy_tests|docflow_tests|reply_tests|notes_tests)::"),
    ("Tasks and to-dos", r"::(todos_tests|team|agent_task|fan_out_tests|worktree|tasks|roles_ui|give_tests)::"),
    ("Workspaces bar and notifications", r"^workspaces::|::(needs_count_tests|waits_tests|glance_tests|report_tests)::"),
    ("Tabs, splits and the side pane", r"::(pane_tab_tests|side_pane_tests|strip_tests|layouts|views_tests|view_tests|shell_tab_tests)::"),
    ("Look and spacing", r"::(spacing_tests|box_tests|cell_merge_tests|page_look_tests|theme_tests|motion_tests|icon_names_tests)::"),
    ("Settings", r"::(settings_scope_tests|foot_settings_tests|vscode_tests|zoom_tests|interface_size_tests)::"),
    ("Dialogs, menus and setup", r"::(setup_tests|welcome_tests|start)::"),
    ("Agents and conversation", r"::(ask_tests|acp_tests|agent_tab_tests|agent_name_tests|agent_branch_tests|agents_list_tests|reviewer|clash_tests|context_tests)::"),
    ("Documents and previews", r"::(link_tests|page_numbers_tests|narrow_page_tests|table_typing_tests)::"),
    ("Tree", r"::(tree_select_tests|file_clipboard_tests)::"),
    ("Terminal programs", r"::select_tests::terminal::|^terminal::"),
    ("Editor", r"::(select_tests|find_wheel_tests|focus_tests|blink_tests|workflow)::"),
]
NAMES = [
    ("Browser", r"browser"),
    ("Compass", r"compass|catch_up|research"),
    ("Comments", r"comment|thread|note|reply|replies|annotat"),
    ("Review and history", r"review|history|timeline|diff|blame|commit|stash|branch|hunk|accept|reject|proposed|stage|merge|conflict|tracking|plan|change"),
    ("Tasks and to-dos", r"task|todo|team|worktree|handoff"),
    ("Palette and commands", r"palette|command|quick_open"),
    ("Settings", r"setting|keymap|shortcut|zoom|theme|font|appearance|vim"),
    ("Agents and conversation", r"agent|acp|claude|codex|gemini|kiro|conversation|needs|session|permission|ask"),
    ("Terminal programs", r"terminal|shell|program|pty|scrollback"),
    ("Documents and previews", r"doc|page|markdown|pdf|preview|latex|tex|paper|table|image|picture|mermaid|diagram|link|outline|cell|notebook|csv|formula|citation|bibliograph|heading|list|column|svg|math|equation|figure|slide"),
    ("Tree", r"tree|explorer|folder|rename|delet|drop|file_s_icon|files_icon"),
    ("Tabs, splits and the side pane", r"tab|split|pane|layout|dock|side|stack|strip"),
    ("Workspaces bar and notifications", r"workspace|bell|notification|inbox|status_bar|bar_"),
    ("Dialogs, menus and setup", r"dialog|confirm|tooltip|tip|menu|welcome|setup|start|quit|offer|install|card|server"),
    ("Look and spacing", r"button|wash|pointed|icon|sheet|track|air|edge|colour|color|pointer|hover|press"),
    ("Editor", r"edit|caret|cursor|select|typ|undo|redo|find|search|replace|scroll|wheel|wrap|fold|indent|line|word|paste|copy|cut|save|format|complet|lsp|language|highlight|syntax|minimap|bracket|breadcrumb|problem|f8|reload|enter|symbol|go_to|definition"),
]
# Tests no rule places, placed by reading them.
PLACED = {
    "a_section_belongs_to_the_root_that_really_takes_it_in": "Documents and previews",
    "clicking_a_checkbox_toggles_the_source": "Documents and previews",
    "the_pan_hint_goes_by_itself": "Documents and previews",
    "saving_with_open_suggestions_says_they_stay_as_marks": "Documents and previews",
    "clicking_a_file_collapses_its_results": "Tree",
    "the_drawer_opens_over_the_code_and_closes_on_a_pick": "Tree",
    "go_back_returns_from_a_jump_and_go_forward_repeats_it": "Editor",
    "no_references_says_so": "Editor",
    "signature_help_shows_the_call_and_follows_the_parameter": "Editor",
    "opening_a_large_file_shows_progress_and_keeps_input_and_the_unread_tail": "Editor",
    "opening_what_a_maximized_part_hides_restores_first": "Tabs, splits and the side pane",
    "keep_running_has_eight_pixels_under_its_tails": "Dialogs, menus and setup",
    "letting_go_of_the_mouse_keeps_a_message_up": "Workspaces bar and notifications",
    "messages_outlive_background_ticks": "Workspaces bar and notifications",
    "what_waits_here_comes_and_goes_with_what_happens": "Workspaces bar and notifications",
    "the_bars_marks_stand_in_the_middle_of_their_chips_on_a_tall_row": "Workspaces bar and notifications",
}
MODULE_RULES = [(name, re.compile(pattern)) for name, pattern in MODULES]
NAME_RULES = [(name, re.compile(pattern)) for name, pattern in NAMES]


def surface(test):
    module, _, short = test.rpartition("::")
    if short in PLACED:
        return PLACED[short], OWNERS[PLACED[short]]
    for name, rule in MODULE_RULES:
        if rule.search(module + "::"):
            return name, OWNERS[name]
    for name, rule in NAME_RULES:
        if rule.search(short):
            return name, OWNERS[name]
    return "Not sorted", "claude-2"


def source_line(at):
    """The line of the test a panic names, as the assertion that failed."""
    m = re.match(r"(.*?):(\d+)(?::\d+)?$", at)
    if not m:
        return ""
    try:
        lines = open(m.group(1), encoding="utf-8").read().splitlines()
        return lines[int(m.group(2)) - 1].strip()
    except (OSError, IndexError):
        return ""


def failures(log):
    """Each failed test's name, where it panicked and the first line of why."""
    # Each part's run ends with its own list; a part's first "failures:" heads the details.
    names = []
    in_list = False
    for line in log.splitlines():
        if line.strip() == "failures:":
            in_list = True
            continue
        if in_list:
            if line.startswith("    "):
                if not line.strip().startswith("----"):
                    names.append(line.strip())
            elif line.startswith("test result:"):
                in_list = False
    causes = {}
    for block in re.split(r"^---- ", log, flags=re.M)[1:]:
        head, _, body = block.partition("\n")
        name = head.removesuffix(" stdout ----").removesuffix(" stderr ----").strip()
        at, why = "", ""
        lines = body.splitlines()
        for i, line in enumerate(lines):
            m = re.match(r"thread '.*?'(?: \(\d+\))? panicked at (.*):$", line)
            if m:
                at = m.group(1)
                first = lines[i + 1] if i + 1 < len(lines) else ""
                # A message that starts with a screen says nothing on its first line: the
                # assertion's own line does.
                why = first.strip() if first.strip() and not first.startswith(" ") else ""
                why = why or source_line(at)
                break
        causes[name] = (at, why)
    names = list(dict.fromkeys(n for n in names if n in causes))
    return [(name, *causes[name]) for name in names]


def shard(list_path, out_dir, size):
    """The tests `--list` named, in parts of `size`, one name a line, in their order."""
    names = [
        line[: -len(": test")]
        for line in open(list_path, encoding="utf-8").read().splitlines()
        if line.endswith(": test")
    ]
    for start in range(0, len(names), size):
        part = names[start : start + size]
        with open(f"{out_dir}/part-{start // size:03}.txt", "w", encoding="utf-8") as f:
            f.write("\n".join(part) + "\n")
    print(f"{len(names)} tests in {-(-len(names) // size)} parts")


def desktop(log_path, out_path):
    """Desktop's own tests on the state route (`harness/x desktop-state`), by module: Desktop
    hosts the state window, so claude-dstate owns the list until a test is moved."""
    log = open(log_path, encoding="utf-8", errors="replace").read()
    failed = failures(log)
    passed = len(set(re.findall(r"^test (\S+) \.\.\. ok$", log, re.M)))
    groups = defaultdict(list)
    for name, at, why in failed:
        module = name.rpartition("::")[0] or "(top)"
        groups[module].append((name, at, why))
    out = [
        "# Desktop's tests on the state route",
        "",
        f"`harness/x desktop-state`: {passed} passed, {len(failed)} failed.",
        "Desktop's own tests (desktop/src, which `harness/x test-state` doesn't run), with",
        "`CELLIX_STATE=on`: each view offers state, and each CLI a test starts serves it. Tests",
        "against a fake server stay on frames unless the fake starts the route. Owner:",
        "claude-dstate, until a test is moved. Why is the test's first panic line.",
        "",
    ]
    for module in sorted(groups, key=lambda m: (-len(groups[m]), m)):
        tests = groups[module]
        out.append(f"## {module} ({len(tests)})")
        out.append("")
        for name, at, why in sorted(tests):
            why = why if len(why) <= 160 else why[:157] + "..."
            where = f" ({at})" if at else ""
            out.append(f"- `{name}`{where}: {why}")
        out.append("")
    open(out_path, "w", encoding="utf-8").write("\n".join(out))
    print(f"{passed} passed, {len(failed)} failed on the state route: {out_path}")


def main():
    if sys.argv[1] == "shard":
        shard(sys.argv[2], sys.argv[3], int(sys.argv[4]))
        return
    if sys.argv[1] == "desktop":
        desktop(sys.argv[2], sys.argv[3])
        return
    log_path, out_path = sys.argv[1], sys.argv[2]
    log = open(log_path, encoding="utf-8", errors="replace").read()
    failed = failures(log)
    # Counted by name: a test that runs this binary again prints a result of its own.
    passed = len(set(re.findall(r"^test (\S+) \.\.\. ok$", log, re.M)))
    total_failed = len(failed)
    groups = defaultdict(lambda: defaultdict(list))
    for name, at, why in failed:
        surf, owner = surface(name)
        groups[owner][surf].append((name, at, why))
    out = [
        "# The App suite on the state route",
        "",
        f"`harness/x test-state`: {passed} passed, {total_failed} failed.",
        "Each failing test is listed under the surface its name points to and that surface's",
        "owner on the state route. The sorting is by name, a first guess: move a test that's",
        "somewhere else. Why is the test's first panic line.",
        "",
    ]
    for owner in sorted(groups, key=lambda o: (o == "claude-2", -sum(len(v) for v in groups[o].values()))):
        count = sum(len(v) for v in groups[owner].values())
        out.append(f"## {owner} ({count})")
        out.append("")
        for surf in sorted(groups[owner], key=lambda s: -len(groups[owner][s])):
            tests = groups[owner][surf]
            out.append(f"### {surf} ({len(tests)})")
            out.append("")
            for name, at, why in sorted(tests):
                why = why if len(why) <= 160 else why[:157] + "..."
                where = f" ({at})" if at else ""
                out.append(f"- `{name}`{where}: {why}")
            out.append("")
    open(out_path, "w", encoding="utf-8").write("\n".join(out))
    print(f"{passed} passed, {total_failed} failed on the state route: {out_path}")


if __name__ == "__main__":
    main()
