//! Desktop's own half of #106 over a real SSH link to Linux in Docker: a file on the far machine
//! is copied down and opened here, a folder and a large file are downloaded, a link out of the
//! workspace is refused, and files go up with progress, in turn, and can be cancelled.
//!
//! Needs the Docker sshd fixture: `CELLIX_PORTS_SSH` names a directory holding `id` (a key),
//! `known` (its host keys) and `port`; the container's `/opt/cellix/cellix` is the Linux build
//! (`harness/linux/build.sh`). Nothing here touches this computer's own Downloads, caches or
//! apps: HOME is a temporary folder, and `open` is a stand-in that writes down what it was
//! asked to open.
use super::pointer_tests::Workspace;
use super::*;
use egui::{Modifiers, PointerButton};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::Instant;

fn sha(path: &Path) -> String {
    format!("{:x}", Sha256::digest(std::fs::read(path).unwrap()))
}

struct Far {
    fixture: PathBuf,
    port: String,
}

impl Far {
    fn ssh(&self, script: &str) -> Command {
        let mut command = Command::new("ssh");
        command
            .args(["-F", "/dev/null", "-i"])
            .arg(self.fixture.join("id"))
            .args(["-o", "IdentitiesOnly=yes", "-o", "BatchMode=yes"])
            .arg("-o")
            .arg(format!(
                "UserKnownHostsFile={}",
                self.fixture.join("known").display()
            ))
            .args(["-p", self.port.trim(), "dev@127.0.0.1"])
            .arg(script);
        command
    }

    fn run(&self, script: &str) -> String {
        let out = self.ssh(script).output().unwrap();
        assert!(out.status.success(), "{script}: {out:?}");
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }
}

impl Workspace {
    /// The middle of the painted words `text`, `along` characters in, in points: a menu's rows
    /// stand where its rules leave them, not on the rows of the cell text.
    fn painted_in_grid(&self, text: &str, along: f32) -> egui::Pos2 {
        let view = self.term.view.as_ref().unwrap();
        let grid = view.grid().unwrap();
        let layout = view.layout().unwrap();
        let unit = cellix_render::UNIT as f32;
        let (x, y) = grid
            .paint
            .iter()
            .find_map(|p| match p {
                cellix_render::Paint::Text { x, y, text: t, .. } if t == text => {
                    Some((*x as f32 / unit, *y as f32 / unit))
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("no painted {text} in\n{}", grid.text()));
        egui::pos2(
            layout.origin.x + (x + along) * layout.cell.width as f32 / layout.scale,
            layout.origin.y + (y + 0.5) * layout.cell.row as f32 / layout.scale,
        )
    }

    fn menu(&mut self, row: &str, item: &str) {
        let at = self.at(row, row, 1);
        self.click(at, PointerButton::Secondary, Modifiers::NONE);
        let start: String = item.chars().take(14).collect();
        self.until(&format!("a menu with {item}"), |t| t.contains(&start));
        let at = self.painted_in_grid(item, 1.);
        self.click(at, PointerButton::Primary, Modifiers::NONE);
    }

    fn until_warning(&mut self, what: &str, done: impl Fn(&str) -> bool) -> String {
        let until = Instant::now() + Duration::from_secs(90);
        loop {
            self.frame(Vec::new());
            if let Some(said) = self.term.warning.clone().filter(|s| done(s)) {
                return said;
            }
            assert!(
                Instant::now() < until,
                "never {what}: {:?}\n{}",
                self.term.warning,
                self.text()
            );
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn until_file(&mut self, what: &str, path: &Path) {
        let until = Instant::now() + Duration::from_secs(90);
        while !path.exists() {
            self.frame(Vec::new());
            assert!(
                Instant::now() < until,
                "never {what}: {:?}\n{}",
                self.term.warning,
                self.text()
            );
            thread::sleep(Duration::from_millis(10));
        }
    }
}

#[test]
#[ignore = "needs the Docker sshd fixture (CELLIX_PORTS_SSH)"]
fn over_ssh_desktop_opens_downloads_and_uploads_files() {
    let far = Far {
        fixture: PathBuf::from(std::env::var("CELLIX_PORTS_SSH").expect("CELLIX_PORTS_SSH")),
        port: std::fs::read_to_string(
            PathBuf::from(std::env::var("CELLIX_PORTS_SSH").unwrap()).join("port"),
        )
        .unwrap(),
    };
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().canonicalize().unwrap();
    // This computer's Downloads and cache are the temporary folder's; `open` writes down what
    // it was asked, so no app starts and no Finder window opens.
    let stand_in = home.join("bin");
    std::fs::create_dir_all(&stand_in).unwrap();
    let asked = home.join("asked.log");
    std::fs::write(
        stand_in.join("open"),
        format!("#!/bin/sh\necho \"$@\" >> '{}'\n", asked.display()),
    )
    .unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(
            stand_in.join("open"),
            std::fs::Permissions::from_mode(0o755),
        )
        .unwrap();
    }
    std::fs::create_dir_all(home.join("Downloads")).unwrap();
    // SAFETY: this test is the only one that runs here with the fixture, and nothing else in
    // this process reads these variables while it sets them, before the workspace starts.
    unsafe {
        std::env::set_var("HOME", &home);
        std::env::set_var(
            "PATH",
            format!(
                "{}:{}",
                stand_in.display(),
                std::env::var("PATH").unwrap_or_default()
            ),
        );
    }

    far.run(
        "pkill -x cellix; rm -rf ~/work ~/outside.txt ~/beyond; mkdir -p ~/work/site/sub ~/beyond \
         && head -c 40000000 /dev/urandom > ~/work/big_é.bin \
         && printf 'the far notes\\n' > ~/work/'été notes 1.txt' \
         && echo hi > ~/work/site/index.html && : > ~/work/site/sub/empty.txt \
         && echo secret > ~/outside.txt && ln -s ~/outside.txt ~/work/leak.txt \
         && ln -s ~/beyond ~/work/linkdir && echo ok",
    );
    let big = far.run("sha256sum ~/work/big_é.bin | cut -d' ' -f1");

    let mut command = far.ssh("exec /opt/cellix/cellix attach --stdio --theme dark ~/work");
    command.env("SSH_CONNECTION", "192.0.2.10 50000 192.0.2.20 22");
    let mut term = Terminal::pending(
        Profile::Ssh {
            alias: "far".into(),
            keepalive: 15,
            directory: "~/work".into(),
            theme: "dark".into(),
        },
        None,
        false,
    );
    term.view = Some(crate::cellix_view::CellixView::new(
        Some("dark".into()),
        true,
    ));
    term.recovery.wire = true;
    let Some(Action::Launch { generation, .. }) = term.recovery.connect() else {
        panic!("no command")
    };
    term.act(Some(Action::Launch {
        generation,
        command,
    }));
    let mut w = Workspace {
        term,
        ctx: Context::default(),
        pointer: None,
        // The workspace runs on the far machine, which the fixture clears.
        _stop: None,
    };
    w.until("drew the far files", |t| t.contains("été notes 1.txt"));

    // 1. Copy down, then open here: the copy is the file, the app is asked for the copy.
    w.menu("été notes 1.txt", "Open with Default App");
    let until = Instant::now() + Duration::from_secs(60);
    while !asked.exists() {
        w.frame(Vec::new());
        assert!(
            Instant::now() < until,
            "never opened: {:?}\n{}",
            w.term.warning,
            w.text()
        );
        thread::sleep(Duration::from_millis(10));
    }
    let opened = std::fs::read_to_string(&asked).unwrap();
    let copy = PathBuf::from(opened.trim());
    assert!(copy.starts_with(&home), "{opened}");
    assert!(
        copy.ends_with("été notes 1.txt"),
        "a name with spaces and accents survives: {opened}"
    );
    assert_eq!(std::fs::read(&copy).unwrap(), b"the far notes\n");
    // What's opened is a copy: read-only, so an app says so, and the window says it's a copy.
    assert!(std::fs::metadata(&copy).unwrap().permissions().readonly());
    let said = w.until_warning("said it's a copy", |s| s.contains("read-only copy"));
    assert!(said.contains("été notes 1.txt"), "{said}");

    // 2. A large file downloads whole, to Downloads, and is revealed there.
    w.menu("big_é.bin", "Download…");
    let landed = home.join("Downloads/big_é.bin");
    w.until_file("downloaded the large file", &landed);
    w.until_warning("said it was downloaded", |s| s.starts_with("Downloaded"));
    assert_eq!(sha(&landed), big, "the download is the file");
    assert!(
        std::fs::read_to_string(&asked).unwrap().contains("-R "),
        "it is revealed"
    );

    // 3. A folder comes with its shape, its empty file included.
    w.menu("site", "Download…");
    let folder = home.join("Downloads/site");
    w.until_file("downloaded the folder", &folder.join("sub/empty.txt"));
    assert_eq!(std::fs::read(folder.join("index.html")).unwrap(), b"hi\n");
    assert_eq!(
        std::fs::metadata(folder.join("sub/empty.txt"))
            .unwrap()
            .len(),
        0
    );

    // 4. A link out of the workspace is refused, and nothing of it arrives.
    w.menu("leak.txt", "Download…");
    thread::sleep(Duration::from_secs(3));
    for _ in 0..50 {
        w.frame(Vec::new());
        thread::sleep(Duration::from_millis(20));
    }
    assert!(
        !home.join("Downloads/leak.txt").exists(),
        "the link's target was copied: {:?}",
        w.term.warning
    );
    let kept: Vec<_> = std::fs::read_dir(home.join("Downloads"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(kept.iter().all(|n| n != "leak.txt"), "{kept:?}");

    // 5. A file goes up in turn, with progress that is seen part way, and is there whole.
    let local = home.join("up");
    std::fs::create_dir_all(&local).unwrap();
    let up = local.join("ünï up 1.bin");
    let bytes: Vec<u8> = (0..30_000_000u32).map(|n| (n * 7 % 251) as u8).collect();
    std::fs::write(&up, &bytes).unwrap();
    let want = sha(&up);
    w.term.view.as_mut().unwrap().upload(vec![up.clone()]);
    let mut seen = Vec::new();
    let until = Instant::now() + Duration::from_secs(120);
    loop {
        w.frame(Vec::new());
        if let Some((name, sent, total)) = w.term.view.as_ref().unwrap().upload_progress() {
            assert_eq!((name.as_str(), total), ("ünï up 1.bin", 30_000_000));
            seen.push(sent);
        } else if w
            .term
            .warning
            .as_deref()
            .is_some_and(|s| s.contains("Uploaded"))
        {
            break;
        }
        assert!(
            Instant::now() < until,
            "never uploaded: {:?}",
            w.term.warning
        );
        thread::sleep(Duration::from_millis(5));
    }
    assert!(
        seen.iter().any(|&n| n > 0 && n < 30_000_000),
        "progress was seen part way: {seen:?}"
    );
    assert!(
        seen.windows(2).all(|p| p[0] <= p[1]),
        "it only grows: {seen:?}"
    );
    assert_eq!(
        far.run("sha256sum \"$(find ~/work -name 'ünï up 1.bin')\" | cut -d' ' -f1"),
        want,
        "the far copy is the file"
    );

    // 6. A second one is cancelled part way: nothing is left, not even a partial file.
    let second = local.join("second é.bin");
    std::fs::write(&second, &bytes).unwrap();
    w.term.view.as_mut().unwrap().upload(vec![second]);
    let until = Instant::now() + Duration::from_secs(60);
    loop {
        w.frame(Vec::new());
        if w.term
            .view
            .as_ref()
            .unwrap()
            .upload_progress()
            .is_some_and(|(_, sent, _)| sent > 0)
        {
            break;
        }
        assert!(Instant::now() < until, "never began: {:?}", w.term.warning);
        thread::sleep(Duration::from_millis(5));
    }
    w.term.view.as_mut().unwrap().cancel_upload();
    w.until_warning("said it was cancelled", |s| s.starts_with("Cancelled"));
    for _ in 0..50 {
        w.frame(Vec::new());
        thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(
        far.run("find ~/work -name '*second*' | wc -l | tr -d ' '"),
        "0",
        "a cancelled upload leaves nothing"
    );
    assert!(w.term.view.as_ref().unwrap().upload_progress().is_none());

    // 7. A folder chosen through a link that leaves the workspace takes nothing: the upload is
    // refused with why, and nothing is written where the link leads.
    w.until("drew the linked folder", |t| t.contains("linkdir"));
    let at = w.at("linkdir", "linkdir", 1);
    w.click(at, PointerButton::Primary, Modifiers::NONE);
    let linked = local.join("linked é.bin");
    std::fs::write(&linked, vec![7u8; 1000]).unwrap();
    w.term.view.as_mut().unwrap().upload(vec![linked]);
    let said = w.until_warning("refused the linked folder", |s| {
        s.contains("Couldn't upload")
    });
    assert!(said.contains("inside this workspace"), "{said}");
    for _ in 0..50 {
        w.frame(Vec::new());
        thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(
        far.run("ls -A ~/beyond | wc -l | tr -d ' '"),
        "0",
        "nothing went where the link leads"
    );
    assert_eq!(
        far.run("find ~ -name 'linked*' | wc -l | tr -d ' '"),
        "0",
        "and nothing landed anywhere else"
    );

    far.run("pkill -x cellix; true");
}
