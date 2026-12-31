use super::*;
use crate::server::Core;
use crate::server::state_harness::*;

const BOOK: &str = r##"{
 "cells": [
  {"cell_type": "markdown", "metadata": {}, "source": ["# Training run\n", "\n", "Some words.\n"]},
  {"cell_type": "code", "execution_count": 3, "metadata": {},
   "outputs": [
    {"output_type": "stream", "name": "stdout", "text": ["epoch one loss\n"]},
    {"output_type": "error", "ename": "E", "evalue": "v", "traceback": ["Boom happened"]},
    {"output_type": "display_data", "metadata": {}, "data": {"image/png": "AAAA"}}
   ],
   "source": ["import torch\n", "train()"]},
  {"cell_type": "code", "execution_count": 4, "metadata": {}, "outputs": [
    {"output_type": "stream", "name": "stdout", "text": ["epoch two loss\n"]}
   ],
   "source": ["again()"]}
 ],
 "metadata": {"kernelspec": {"language": "python", "name": "python3"}},
 "nbformat": 4, "nbformat_minor": 5
}"##;

fn code(printed: &str, count: u64) -> serde_json::Value {
    serde_json::json!({"cell_type": "code", "execution_count": count, "metadata": {},
        "outputs": [{"output_type": "stream", "name": "stdout", "text": printed}],
        "source": "run()"})
}

fn book(cells: &[serde_json::Value]) -> Notebook {
    let json = serde_json::json!({"cells": cells, "metadata": {}, "nbformat": 4,
        "nbformat_minor": 4});
    Notebook::read(&json.to_string()).unwrap()
}

fn page(grid: &cellix_render::Grid, area: cellix_render::Rect) -> Vec<String> {
    let row = |y| {
        let cells = (area.x..area.right()).map(|x| grid.cell(x, y).symbol.as_str().to_string());
        cells.collect::<String>().trim_end().to_string()
    };
    (area.y..area.bottom()).map(row).collect()
}

/// The cells, what they printed and their counts, with the hidden lines hidden.
#[test]
fn a_state_window_shows_a_notebook_and_what_it_printed_as_frames_do() {
    for size in [(100, 40), (56, 40)] {
        let (_dir, mut core) = core_with(&[("run.ipynb", BOOK)]);
        let mut a = StateClient::attach(&mut core, size);
        settle_until(&mut core, &mut [&mut a], |c| {
            c[0].grid.text().contains("epoch two loss")
        });
        let area = a.state.window.layout().panes[0];
        let ours = page(&a.grid, area);
        let all = ours.join("\n");
        for words in ["epoch one loss", "Boom happened", "[Image]", "python  [3]"] {
            assert!(all.contains(words), "{words} at {size:?}:\n{all}");
        }
        assert!(
            !all.contains("<!--") && !all.contains("# Training"),
            "{all}"
        );
        let mut frame = FrameClient::attach(&mut core, size);
        frame.settle(&mut core);
        assert_eq!(ours, page(frame.mirror.grid(), area), "at {size:?}");
    }
}

/// Only what changed goes across, and a window told nothing is told all.
#[test]
fn a_notebooks_cells_go_whole_once_and_then_as_they_change() {
    let mut told = None;
    let kernel = Kernel::default();
    let at = |book, stamp| Book {
        book,
        stamp,
        kernel: kernel.clone(),
    };
    let first = book(&[code("one", 1), code("two", 2)]);
    let sent = changed(7, &at(&first, 1), &mut told).unwrap();
    assert!(sent.whole && sent.cells.len() == 2);
    assert_eq!(changed(7, &at(&first, 2), &mut told), None);
    let mut cleared = code("", 0);
    cleared["outputs"] = serde_json::json!([]);
    cleared["execution_count"] = serde_json::Value::Null;
    let next = book(&[code("one", 1), cleared]);
    let sent = changed(7, &at(&next, 3), &mut told).unwrap();
    assert_eq!(
        (sent.whole, sent.cells),
        (false, vec![(1, Cell::default())])
    );
}

/// A flood of printed words is cut, and a cell past the most a window is sent says so.
#[test]
fn a_notebook_that_printed_too_much_says_what_is_left_out() {
    let lines = "é".repeat(MOST_LINE) + "\n" + &"x\n".repeat(99);
    let cell = &under(&book(&[code(&lines, 1)]), 1)[&0].outputs[0];
    assert!(cell.text.lines().all(|l| l.len() <= MOST_LINE));
    assert_eq!((cell.text.lines().count(), cell.more), (40, 60));
    let wide = format!("{}\n", "x".repeat(MOST_LINE)).repeat(40);
    let all = under(&book(&vec![code(&wide, 1); 9]), 1);
    assert!(all[&0].outputs[0].text.starts_with('x'));
    assert_eq!(all[&8].outputs[0].text, LEFT_OUT);
    let cost: usize = all.values().map(Cell::cost).sum();
    assert!(cost <= MOST_BYTES + 9 * 128, "{cost}");
}

/// A cell the server runs says so in the window, and then shows what it printed in the place
/// of what it had, with the cell that follows left as it was.
#[cfg(unix)]
#[test]
fn a_cell_run_on_the_server_shows_its_result_in_a_state_window() {
    const RUNNER: &str = "import json, os, sys, time\n\
        def say(**said): print(json.dumps(said), flush=True)\n\
        say(ready=True)\n\
        job = json.loads(sys.stdin.readline())\n\
        while not os.path.exists(sys.argv[1]): time.sleep(0.02)\n\
        words = {'output_type': 'stream', 'name': 'stdout', 'text': 'fresh words'}\n\
        say(id=job['id'], output=words)\n\
        say(id=job['id'], done=True, count=41)\n\
        for line in sys.stdin: pass\n\
        say(gone=True)\n";
    let (dir, mut core) = core_with(&[("run.ipynb", BOOK)]);
    let mut a = StateClient::attach(&mut core, (100, 40));
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].grid.text().contains("epoch one loss")
    });
    let (runner, go) = (dir.path().join("runner.py"), dir.path().join("go"));
    std::fs::write(&runner, RUNNER).unwrap();
    let paths = [&runner, &go].map(|p| p.to_str().unwrap().to_string());
    let mut command = ["python3", "-I"].map(String::from).to_vec();
    command.extend(paths);
    core.app_mut().run_cells_for_test(command);
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].grid.text().contains("Running…")
    });
    std::fs::write(&go, "").unwrap();
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].grid.text().contains("fresh words")
    });
    let text = a.grid.text();
    assert!(!text.contains("epoch one loss"), "{text}");
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].grid.text().contains("python  [41]")
    });
}

/// Answers each job at once with the first line of its code.
#[cfg(unix)]
const ECHO: &str = "import json, sys\n\
    def say(**said): print(json.dumps(said), flush=True)\n\
    say(ready=True)\n\
    for n, line in enumerate(sys.stdin):\n\
    \x20   job = json.loads(line)\n\
    \x20   words = 'ran ' + job['code'].splitlines()[0]\n\
    \x20   say(id=job['id'], output={'output_type': 'stream', 'name': 'stdout', 'text': words})\n\
    \x20   say(id=job['id'], done=True, count=41 + n)\n\
    say(gone=True)\n";

#[cfg(unix)]
fn with_kernel() -> (tempfile::TempDir, Core, StateClient) {
    let (dir, mut core) = core_with(&[("run.ipynb", BOOK)]);
    let runner = dir.path().join("runner.py");
    std::fs::write(&runner, ECHO).unwrap();
    let command = ["python3", "-I", runner.to_str().unwrap()].map(String::from);
    core.app_mut().run_cells_with(command.to_vec());
    let mut a = StateClient::attach(&mut core, (130, 40));
    shows(&mut core, &mut a, "epoch two loss");
    (dir, core, a)
}

fn shows(core: &mut Core, a: &mut StateClient, words: &str) {
    settle_until(core, &mut [a], |c| c[0].grid.text().contains(words));
}

#[cfg(unix)]
fn enter(a: &mut StateClient, mods: cellix_wire::Mods) {
    a.input(cellix_wire::Input::Key {
        key: cellix_wire::Key::Enter,
        mods,
        repeat: false,
    });
}

/// Shift+Enter runs the cell and goes to the next, Ctrl+Enter stays, and the bar runs them all,
/// with the kernel's words as frames have them.
#[cfg(unix)]
#[test]
fn a_state_window_runs_a_notebooks_cells_by_key_and_from_its_bar() {
    use cellix_wire::Mods;
    let (_dir, mut core, mut a) = with_kernel();
    assert!(a.grid.row_text(1).contains("python3, not started"));
    press_word(&mut a, "import torch");
    let shift = Mods {
        shift: true,
        ..Mods::default()
    };
    enter(&mut a, shift);
    shows(&mut core, &mut a, "ran import torch");
    assert!(a.grid.text().contains("epoch two loss"), "the other stays");
    // On to the next cell, which Ctrl+Enter runs in turn.
    let ctrl = Mods {
        ctrl: true,
        ..Mods::default()
    };
    enter(&mut a, ctrl);
    shows(&mut core, &mut a, "ran again()");
    shows(&mut core, &mut a, "python3, idle");
    let mut frame = FrameClient::attach(&mut core, (130, 40));
    frame.settle(&mut core);
    let area = a.state.window.layout().tabs;
    let bar = |grid: &cellix_render::Grid| {
        page(grid, cellix_render::Rect::new(area.x, 1, area.w, 1)).remove(0)
    };
    assert_eq!(bar(&a.grid), bar(frame.mirror.grid()));
}

/// A cell someone changed before the press came isn't run, and why is said. One that only
/// moved is.
#[cfg(unix)]
#[test]
fn a_cell_changed_before_the_press_came_isnt_run() {
    use cellix_wire::notebook::{Press, digest};
    use cellix_wire::state::Action;
    let (_dir, mut core, mut a) = with_kernel();
    let id = a.state.replica.shell.tabs[0].id;
    let mut press = |core: &mut Core, press| {
        let replica = &a.state.replica;
        let out = a.state.window.act_on(replica, id, Action::Cells(press));
        a.out(out);
        settle(core, &mut [&mut a]);
    };
    let seen = digest(["something else()"]);
    press(
        &mut core,
        Press::Run {
            line: 9,
            code: seen,
        },
    );
    press(&mut core, Press::All { code: seen });
    assert!(core.app().kernels_busy().is_empty(), "nothing ran");
    // Named by a line it's no longer on.
    let code = digest(["again()"]);
    press(&mut core, Press::Run { line: 0, code });
    shows(&mut core, &mut a, "ran again()");
    assert!(a.grid.text().contains("epoch one loss"));
}

/// Add Code Cell shows at once, before the server answers, and its cell runs.
#[cfg(unix)]
#[test]
fn a_cell_added_in_a_state_window_shows_at_once_and_runs() {
    let (_dir, mut core, mut a) = with_kernel();
    press_word(&mut a, "again()");
    let area = a.state.window.layout().tabs;
    let row = cellix_render::Rect::new(area.x, 1, area.w, 1);
    let bar = cellix_components::toolbar::Bar::Notebook(0);
    let placed = cellix_components::toolbar::layout(row, bar);
    let add = (placed.iter()).find(|p| p.tool == cellix_components::toolbar::Tool::AddCode);
    let x = f32::from(add.unwrap().x) + 1.0;
    for kind in [cellix_wire::MouseKind::Left, cellix_wire::MouseKind::Up] {
        a.input(cellix_wire::Input::Mouse {
            kind,
            x,
            y: 1.5,
            steps: 1,
            mods: Default::default(),
        });
    }
    a.input(cellix_wire::Input::Text("fresh()".into()));
    assert!(a.grid.text().contains("fresh()"), "{}", a.grid.text());
    let ctrl = cellix_wire::Mods {
        ctrl: true,
        ..Default::default()
    };
    enter(&mut a, ctrl);
    shows(&mut core, &mut a, "ran fresh()");
    let text = a.grid.text();
    assert!(
        text.contains("epoch one loss") && text.contains("epoch two loss"),
        "{text}"
    );
}
