//! What a file's language server knows, asked from a state window: what a symbol is, where
//! it's used, what fixes it and a new name for it.
use super::Core;
use super::state_harness::*;
use cellix_input::Command;
use cellix_wire::state::LANGUAGE_SINCE;
use cellix_wire::{Input, Mods, MouseKind};

/// A stand-in server that knows a word by its letters, wherever it's written in the files it
/// has open and in `other.rs` beside them, and counts columns in UTF-16 units as most do.
const KNOWING_SERVER: &str = r##"
import json, os, re, sys
texts, here = {}, os.path.dirname(os.path.abspath(__file__))
def read():
    n = 0
    while True:
        h = sys.stdin.buffer.readline()
        if not h: sys.exit()
        h = h.strip()
        if not h: break
        if h.lower().startswith(b"content-length:"): n = int(h.split(b":")[1])
    return json.loads(sys.stdin.buffer.read(n))
def send(m):
    b = json.dumps(m).encode()
    sys.stdout.buffer.write(b"Content-Length: %d\r\n\r\n" % len(b) + b)
    sys.stdout.buffer.flush()
def units(s): return len(s.encode("utf-16-le")) // 2
def word(uri, at):
    for m in re.finditer(r"\w+", texts[uri].split("\n")[at["line"]]):
        if units(m.string[:m.start()]) <= at["character"] <= units(m.string[:m.end()]):
            return m.group()
def places(uri, w):
    files = dict(texts)
    other = uri.rsplit("/", 1)[0] + "/other.rs"
    if other not in files: files[other] = open(os.path.join(here, "other.rs")).read()
    for u, text in sorted(files.items()):
        for n, line in enumerate(text.split("\n")):
            for m in re.finditer(r"\b%s\b" % w, line) if w else []:
                yield u, {"start": {"line": n, "character": units(line[:m.start()])},
                          "end": {"line": n, "character": units(line[:m.end()])}}
while True:
    m = read()
    method, i, p = m.get("method"), m.get("id"), m.get("params") or {}
    uri = p.get("textDocument", {}).get("uri")
    at = p.get("position")
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": i, "result": {"capabilities": {}}})
    elif method == "textDocument/didOpen":
        texts[uri] = p["textDocument"]["text"]
        send({"jsonrpc": "2.0", "method": "textDocument/publishDiagnostics", "params": {
            "uri": uri, "diagnostics": [{"message": "unused", "severity": 2, "range": {
                "start": {"line": 1, "character": 8}, "end": {"line": 1, "character": 13}}}]}})
    elif method == "textDocument/didChange":
        texts[uri] = p["contentChanges"][0]["text"]
    elif method == "textDocument/hover":
        w = word(uri, at)
        send({"jsonrpc": "2.0", "id": i, "result": w and {"contents": "about " + w + "\n\nIts own words."}})
    elif method == "textDocument/references":
        send({"jsonrpc": "2.0", "id": i, "result": [
            {"uri": u, "range": r} for u, r in places(uri, word(uri, at))]})
    elif method == "textDocument/rename":
        if p["newName"] == "fn":
            send({"jsonrpc": "2.0", "id": i, "error": {"code": 1, "message": "fn is a keyword"}})
            continue
        changes = {}
        for u, r in places(uri, word(uri, at)):
            changes.setdefault(u, []).append({"range": r, "newText": p["newName"]})
        send({"jsonrpc": "2.0", "id": i, "result": {"changes": changes}})
    elif method == "textDocument/codeAction":
        found = p["context"]["diagnostics"]
        top = {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 0}}
        send({"jsonrpc": "2.0", "id": i, "result": [
            {"title": "Allow " + d["message"], "edit": {"changes": {uri: [
                {"range": top, "newText": "#![allow(unused)]\n"}]}}} for d in found]
            + [{"title": "Run something", "command": "x"}]})
    elif method == "textDocument/inlayHint":
        first, last = p["range"]["start"]["line"], p["range"]["end"]["line"]
        hints = []
        for n, line in enumerate(texts[uri].split("\n")):
            hit = re.search(r"let (\w+) = .*add\((\w+), (\w+)\)", line)
            if hit and first <= n <= last:
                hints.append({"position": {"line": n, "character": units(line[:hit.end(1)])}, "label": ": i32", "kind": 1})
                for name, g in (("a", 2), ("b", 3)):
                    hints.append({"position": {"line": n, "character": units(line[:hit.start(g)])},
                        "label": name + ":", "kind": 2, "paddingRight": True})
        send({"jsonrpc": "2.0", "id": i, "result": hints})
    elif method == "textDocument/signatureHelp":
        line = texts[uri].split("\n")[at["line"]][:at["character"]]
        call = re.search(r"(\w+)\(([^()]*)$", line)
        send({"jsonrpc": "2.0", "id": i, "result": call and {"signatures": [{
            "label": "fn %s(index: usize, value: T)" % call.group(1),
            "documentation": "Inserts an element.",
            "parameters": [{"label": "index: usize", "documentation": "Where it goes."},
                           {"label": "value: T", "documentation": "The element."}]}],
            "activeSignature": 0, "activeParameter": call.group(2).count(",")}})
    elif i is not None:
        send({"jsonrpc": "2.0", "id": i, "result": None})
"##;

const MAIN: &str = "fn main() {\n    let count = (\"😀\", count);\n    other(count);\n}\n";

fn knowing() -> (tempfile::TempDir, Core) {
    let dir = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(dir.path()).unwrap();
    std::fs::write(root.join("server.py"), KNOWING_SERVER).unwrap();
    std::fs::create_dir(root.join(".cellix")).unwrap();
    let settings = serde_json::json!({"language_servers": {
        "Rust": ["python3", "-I", root.join("server.py")],
        "Python": ["cellix-no-such-server"]
    }});
    std::fs::write(root.join(".cellix/settings.json"), settings.to_string()).unwrap();
    std::fs::write(root.join("main.rs"), MAIN).unwrap();
    std::fs::write(root.join("other.rs"), "fn other(count: u8) {}\n").unwrap();
    std::fs::write(root.join("plain.txt"), "only words\n").unwrap();
    let mut app = crate::app::App::new(root.clone(), (120, 30));
    app.open(&root.join("main.rs")).unwrap();
    (dir, Core::new(app, None))
}

fn attached(core: &mut Core) -> StateClient {
    let mut client = StateClient::attach(core, (120, 30));
    settle_until(core, &mut [&mut client], |c| {
        let tab = c[0].state.replica.shell.tabs.first();
        tab.and_then(|t| t.facts.as_ref()).is_some_and(|f| f.served)
    });
    client
}

fn run(client: &mut StateClient, command: Command) {
    let state = &mut client.state;
    let out = (state.window).command(&mut state.replica, command, &cellix_render::CellMeasure);
    client.out(out.expect("a way to run it"));
    client.draw();
}

fn mouse(client: &mut StateClient, kind: MouseKind, (x, y): (u16, u16)) {
    client.input(Input::Mouse {
        kind,
        x: f32::from(x) + 0.5,
        y: f32::from(y) + 0.5,
        mods: Mods::default(),
        steps: 1,
    });
}

/// The cell of column `column` of line `line` of the file in front, which starts at its top.
fn cell(client: &StateClient, line: u16, column: u16) -> (u16, u16) {
    let window = &client.state.window;
    let area = window.layout().panes[0];
    (window.panes[0].code_column() + column, area.y + line)
}

fn caret_to(client: &mut StateClient, line: u16, column: u16) {
    let at = cell(client, line, column);
    mouse(client, MouseKind::Left, at);
    mouse(client, MouseKind::Up, at);
}

fn shows(client: &StateClient, words: &str) -> bool {
    client.grid.text().contains(words)
}

#[test]
fn references_are_listed_beside_the_file_and_open_where_they_are() {
    let (_dir, mut core) = knowing();
    let mut a = attached(&mut core);
    caret_to(&mut a, 1, 9);
    run(&mut a, Command::GoToReferences);
    settle_until(&mut core, &mut [&mut a], |c| {
        shows(c[0], "fn other(count: u8)")
    });
    let text = a.grid.text();
    assert!(
        text.contains("main.rs") && text.contains("other.rs"),
        "{text}"
    );
    assert!(
        text.contains("4 results in 2 files"),
        "two on the line with a character outside the basic plane: {text}"
    );
    // The keys are still the file's.
    a.typed("x");
    settle(&mut core, &mut [&mut a]);
    assert!(buffer_text(&core, "main.rs").contains("let cxount"));
    press_word(&mut a, "fn other(count");
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].label_of_active().as_deref() == Some("other.rs")
    });
    settle(&mut core, &mut [&mut a]);
    assert_eq!(a.state.window.panes[0].view().caret, (0, 9));
    // Somewhere with none says so, and lists nothing.
    a.press_tab("main.rs");
    settle(&mut core, &mut [&mut a]);
    caret_to(&mut a, 3, 1);
    run(&mut a, Command::GoToReferences);
    settle_until(&mut core, &mut [&mut a], |c| {
        shows(c[0], "No references found")
    });
}

#[test]
fn a_symbol_is_renamed_in_open_and_closed_files_by_the_servers_own_columns() {
    let (dir, mut core) = knowing();
    let (mut a, mut b) = (attached(&mut core), attached(&mut core));
    caret_to(&mut a, 1, 9);
    run(&mut a, Command::RenameSymbol);
    assert!(shows(&a, "Rename to"));
    a.typed("fn");
    a.key(cellix_wire::Key::Enter, false);
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        shows(c[0], "fn is a keyword")
    });
    assert_eq!(buffer_text(&core, "main.rs"), MAIN);
    run(&mut a, Command::RenameSymbol);
    a.typed("total");
    a.key(cellix_wire::Key::Enter, false);
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        shows(c[0], "Renamed 4 occurrences")
    });
    let renamed = MAIN.replace("count", "total");
    assert_eq!(buffer_text(&core, "main.rs"), renamed);
    settle(&mut core, &mut [&mut a, &mut b]);
    for client in [&a, &b] {
        assert!(shows(client, "other(total);"), "{}", client.grid.text());
    }
    assert!(!shows(&b, "Renamed"), "only who asked is told");
    let other = std::fs::read_to_string(dir.path().join("other.rs")).unwrap();
    assert_eq!(other, "fn other(total: u8) {}\n");
}

#[test]
fn a_rename_is_dropped_when_the_file_changes_before_it_comes() {
    let (_dir, mut core) = knowing();
    let mut a = attached(&mut core);
    caret_to(&mut a, 1, 9);
    run(&mut a, Command::RenameSymbol);
    a.typed("total");
    a.key(cellix_wire::Key::Enter, false);
    a.typed("x");
    settle_until(&mut core, &mut [&mut a], |c| {
        shows(c[0], "so the rename was dropped")
    });
    assert_eq!(
        buffer_text(&core, "main.rs"),
        MAIN.replace("let count", "let cxount")
    );
}

#[test]
fn quick_fixes_open_at_the_caret_and_the_one_picked_is_done() {
    let (_dir, mut core) = knowing();
    let mut a = attached(&mut core);
    caret_to(&mut a, 0, 4);
    run(&mut a, Command::QuickFix);
    settle_until(&mut core, &mut [&mut a], |c| {
        shows(c[0], "No quick fixes here")
    });
    caret_to(&mut a, 1, 9);
    run(&mut a, Command::QuickFix);
    settle_until(&mut core, &mut [&mut a], |c| shows(c[0], "Allow unused"));
    assert!(!shows(&a, "Run something"), "it has no edit to show");
    a.key(cellix_wire::Key::Enter, false);
    settle_until(&mut core, &mut [&mut a], |c| {
        shows(c[0], "Applied: Allow unused")
    });
    let fixed = format!("#![allow(unused)]\n{MAIN}");
    assert_eq!(buffer_text(&core, "main.rs"), fixed);
}

#[test]
fn a_quick_fix_of_a_file_since_changed_does_nothing_and_says_so() {
    let (_dir, mut core) = knowing();
    let (mut a, mut b) = (attached(&mut core), attached(&mut core));
    caret_to(&mut a, 1, 9);
    run(&mut a, Command::QuickFix);
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        shows(c[0], "Allow unused")
    });
    caret_to(&mut b, 2, 0);
    b.typed("y");
    settle(&mut core, &mut [&mut a, &mut b]);
    a.key(cellix_wire::Key::Enter, false);
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        shows(c[0], "nothing was done")
    });
    assert!(!buffer_text(&core, "main.rs").contains("allow"));
}

#[test]
fn a_resting_pointer_says_what_the_symbol_is_until_it_moves_or_a_key_is_pressed() {
    let (_dir, mut core) = knowing();
    let mut a = attached(&mut core);
    let at = cell(&a, 2, 5);
    mouse(&mut a, MouseKind::Move, at);
    settle(&mut core, &mut [&mut a]);
    assert!(a.state.wake().is_some(), "the window wakes itself for it");
    settle_until(&mut core, &mut [&mut a], |c| shows(c[0], "about other"));
    assert!(shows(&a, "Its own words."));
    assert_eq!(a.state.wake(), None, "asked once");
    // Another cell, and it's gone; a space is no symbol.
    let space = cell(&a, 2, 1);
    mouse(&mut a, MouseKind::Move, space);
    assert!(!shows(&a, "about other"));
    assert_eq!(a.state.wake(), None);
    // By command it's the caret's, and a key puts it away.
    caret_to(&mut a, 1, 9);
    run(&mut a, Command::ShowHover);
    settle_until(&mut core, &mut [&mut a], |c| shows(c[0], "about count"));
    a.key(cellix_wire::Key::Down, false);
    assert!(!shows(&a, "about count"));
}

#[test]
fn a_right_click_on_code_offers_what_its_server_can_do() {
    let (_dir, mut core) = knowing();
    let mut a = attached(&mut core);
    let at = cell(&a, 1, 9);
    mouse(&mut a, MouseKind::Right, at);
    let rows = [
        "Go to Definition",
        "Go to References",
        "Rename Symbol",
        "Quick Fix…",
        "Format Document",
        "Cut",
        "Copy",
        "Paste",
        "Toggle Comment",
        "Add Comment",
        "Send Selection to Agent",
        "Command Palette…",
    ];
    let text = a.grid.text();
    let places: Vec<_> = rows.iter().map(|r| text.find(r)).collect();
    assert!(places.iter().all(Option::is_some), "{text}");
    assert!(places.is_sorted(), "{places:?}");
    press_word(&mut a, "Toggle Comment");
    settle(&mut core, &mut [&mut a]);
    assert!(buffer_text(&core, "main.rs").contains("    // let count"));

    // From the keyboard it opens at the caret, and a row does what its key does.
    run(&mut a, Command::ShowContextMenu);
    assert!(shows(&a, "Rename Symbol"));
    press_word(&mut a, "Rename Symbol");
    assert!(shows(&a, "Rename to"));
    a.key(cellix_wire::Key::Esc, false);

    // What's selected is cut, and comes back from the window's own copy.
    caret_to(&mut a, 2, 4);
    for _ in 0..5 {
        a.input(Input::Key {
            key: cellix_wire::Key::Right,
            mods: Mods {
                shift: true,
                ..Mods::default()
            },
            repeat: false,
        });
    }
    let inside = cell(&a, 2, 6);
    mouse(&mut a, MouseKind::Right, inside);
    press_word(&mut a, "Cut");
    settle(&mut core, &mut [&mut a]);
    assert!(buffer_text(&core, "main.rs").contains("    (count);"));
    assert_eq!(a.copied.last().map(String::as_str), Some("other"));

    // With no server to ask, its rows are there and do nothing.
    press_word(&mut a, "plain.txt");
    settle(&mut core, &mut [&mut a]);
    let at = cell(&a, 0, 1);
    mouse(&mut a, MouseKind::Right, at);
    press_word(&mut a, "Go to References");
    assert!(
        shows(&a, "Go to References"),
        "still open: {}",
        a.grid.text()
    );
}

#[test]
fn an_older_server_is_asked_none_of_it() {
    let (_dir, mut core) = knowing();
    let mut a = attached(&mut core);
    a.state.replica.minor = LANGUAGE_SINCE - 1;
    let at = cell(&a, 1, 9);
    mouse(&mut a, MouseKind::Move, at);
    assert_eq!(a.state.wake(), None);
    mouse(&mut a, MouseKind::Right, at);
    assert!(shows(&a, "Add Comment") && !shows(&a, "Rename Symbol"));
    a.key(cellix_wire::Key::Esc, false);
    let state = &mut a.state;
    let ran = (state.window).command(
        &mut state.replica,
        Command::ShowHover,
        &cellix_render::CellMeasure,
    );
    assert!(ran.is_none());
}

const SUM: &str = "fn main() {\n    let total = (\"😀\", add(1, 2));\n}\n";
const HINTED: &str = "let total: i32 = (\"😀\", add(a: 1, b: 2));";

fn hinted() -> (tempfile::TempDir, Core) {
    let (dir, mut core) = knowing();
    let root = dunce::canonicalize(dir.path()).unwrap();
    std::fs::write(root.join("sum.rs"), SUM).unwrap();
    core.app_mut().open(&root.join("sum.rs")).unwrap();
    (dir, core)
}

/// As the screen's text has it, where a wide character leaves no space after it.
fn hints_show(client: &StateClient, words: &str) -> bool {
    let flat = |s: &str| s.replace(' ', "");
    flat(&client.grid.text()).contains(&flat(words))
}

#[test]
fn inlay_hints_show_in_a_state_windows_lines_and_move_with_its_edits() {
    let (_dir, mut core) = hinted();
    let (mut a, mut b) = (attached(&mut core), attached(&mut core));
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        hints_show(c[0], HINTED) && hints_show(c[1], HINTED)
    });
    assert_eq!(
        buffer_text(&core, "sum.rs"),
        SUM,
        "the file never holds them"
    );
    // The caret stands before a hint at its own place, and past it a letter on.
    caret_to(&mut a, 1, 12);
    a.key(cellix_wire::Key::Right, false);
    let before = cell(&a, 1, 13);
    assert_eq!(a.state.window.panes[0].view().caret, (1, 13));
    assert_eq!(a.state.window.panes[0].caret_cell(), Some(before));
    a.key(cellix_wire::Key::Right, false);
    assert_eq!(
        a.state.window.panes[0].caret_cell(),
        Some((before.0 + 6, before.1))
    );
    // A press on the hint lands beside it.
    caret_to(&mut a, 1, 15);
    assert_eq!(a.state.window.panes[0].view().caret, (1, 13));
    // Typing before it carries it along at once, before any server has answered.
    a.key(cellix_wire::Key::Left, false);
    a.typed("s");
    a.draw();
    let moved = HINTED.replace("total", "totasl");
    assert!(hints_show(&a, &moved), "{}", a.grid.text());
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(hints_show(&a, &moved) && hints_show(&b, &moved));
    // What's taken away takes its hint too.
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        hints_show(c[1], &moved)
    });
    // The setting turns them off.
    core.app_mut().settings.inlay_hints = Some(false);
    a.typed("x");
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        c.iter().all(|c| !shows(c, ": i32"))
    });
    assert!(shows(&a, "let totasxl = ("), "{}", a.grid.text());
}

#[test]
fn a_hint_past_the_left_edge_is_cut_with_its_line() {
    let (_dir, mut core) = hinted();
    let mut a = attached(&mut core);
    settle_until(&mut core, &mut [&mut a], |c| hints_show(c[0], HINTED));
    // Each cell of the line, a wide letter's second one marked.
    let whole: Vec<char> = format!("    {HINTED}")
        .chars()
        .flat_map(|c| std::iter::once(c).chain((c == '😀').then_some('\0')))
        .collect();
    let end = SUM.lines().nth(1).unwrap().chars().count();
    let id = a.state.window.panes[0].doc.unwrap();
    for left in 0..whole.len() {
        let mut view = a.state.window.panes[0].view();
        // The caret at the line's end, which every one of these keeps in view.
        (view.left, view.caret) = (left, (1, end));
        a.state.window.panes[0].set_view(id, view);
        a.draw();
        assert_eq!(a.state.window.panes[0].view().left, left);
        let (x, y) = cell(&a, 1, 0);
        for (at, c) in whole[left..].iter().enumerate() {
            let shown = &a.grid.cell(x + at as u16, y).symbol;
            let text = shown.trim();
            match c {
                '\0' | ' ' => assert!(matches!(text, "" | "│"), "{left}, {at}: {text:?}"),
                c => assert_eq!(text, c.to_string(), "{left}, {at}"),
            }
        }
        let caret = a.state.window.panes[0].caret_cell();
        assert_eq!(caret, Some((x + (whole.len() - left) as u16, y)), "{left}");
    }
}

#[test]
fn the_call_being_typed_shows_in_the_window_that_types_it() {
    let (_dir, mut core) = hinted();
    let (mut a, mut b) = (attached(&mut core), attached(&mut core));
    caret_to(&mut a, 2, 0);
    a.typed("insert");
    settle(&mut core, &mut [&mut a, &mut b]);
    a.typed("(");
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        shows(c[0], "fn insert(index: usize, value: T)")
    });
    let accent = a.state.window.theme.accent;
    let style = |client: &StateClient, words: &str| {
        let y = (0..client.grid.height())
            .find(|y| client.grid.row_text(*y).contains(words))
            .expect("the words");
        let row = client.grid.row_text(y);
        let x = row[..row.find(words).unwrap()].chars().count() as u16;
        client.grid.cell(x, y).style
    };
    let typing = style(&a, "index: usize");
    assert!(typing.underline && typing.fg == accent);
    assert!(!style(&a, "value: T").underline);
    assert!(shows(&a, "index — Where it goes.") && shows(&a, "Inserts an element."));
    assert!(!shows(&b, "Inserts an element."), "the other window's own");
    a.typed("0,");
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        shows(c[0], "value — The element.")
    });
    assert!(style(&a, "value: T").underline);
    // `)` puts it away, and so do Esc and a press elsewhere.
    a.typed("1)");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(!shows(&a, "Inserts an element."));
    for how in 0..2 {
        a.typed(" other(");
        settle_until(&mut core, &mut [&mut a, &mut b], |c| {
            shows(c[0], "fn other(index: usize")
        });
        if how == 0 {
            // The word list closes first where it shows, as on frames.
            a.key(cellix_wire::Key::Esc, false);
            a.key(cellix_wire::Key::Esc, false);
        } else {
            caret_to(&mut a, 0, 1);
        }
        settle(&mut core, &mut [&mut a, &mut b]);
        assert!(!shows(&a, "fn other(index: usize"), "{}", a.grid.text());
    }
}

#[test]
fn a_server_before_hints_is_asked_for_no_call() {
    let (_dir, mut core) = hinted();
    let mut a = attached(&mut core);
    a.state.replica.minor = LANGUAGE_SINCE - 1;
    caret_to(&mut a, 2, 0);
    a.typed("insert(");
    settle(&mut core, &mut [&mut a]);
    assert!(!shows(&a, "fn insert(index"));
}
