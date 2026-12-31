use super::*;
use cellix_wire::ledger::REMOTE_BUDGET;
use render::Size;

#[test]
fn the_remote_preview_budget_scales_two_dense_pages_evenly_beside_a_chart() {
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("dense.pdf");
    std::fs::write(&pdf, cellix_doc::pdf::scan_pages(2)).unwrap();
    let book = render::book(&pdf, Kind::Pdf).unwrap();
    let natural = Size::capped(book.sizes[0], 1500, Kind::Pdf);
    let mut room = preview::HELD_TEXT;
    let raster = |size: Size, room: &mut usize| {
        let pages = render::pages(
            &render::read(&pdf, Kind::Pdf).unwrap(),
            &[(0, size)],
            &[],
            room,
        );
        pages.into_iter().next().unwrap().2.unwrap()
    };
    let full = raster(natural, &mut room);
    assert!(full.pixels.len() * 2 > REMOTE_BUDGET / 4);
    let chart = 320 * 144 * 4;
    for limit in [REMOTE_BUDGET / 4 - chart, REMOTE_BUDGET / 8] {
        let scale = render::fit(&[natural; 2], limit);
        let sizes = [natural.scaled(scale); 2];
        let a = raster(sizes[0], &mut room);
        let b = raster(sizes[1], &mut room);
        assert!(a.width > 0 && a.height > 0);
        assert_eq!((a.width, a.height), (b.width, b.height));
        assert!(a.pixels.len() + b.pixels.len() <= limit);
        eprintln!(
            "full {}x{} at {} bytes, room {limit}, scaled each {}x{} at {} bytes",
            full.width,
            full.height,
            full.pixels.len(),
            a.width,
            a.height,
            a.pixels.len()
        );
    }
}

use super::super::state;
use cellix_components::state::Replica;
use cellix_wire::{Display, Message, ServerMsg, Tier, ledger::Held, state::Lines};
use std::time::{Duration, Instant};

fn window(test: impl FnOnce(&mut App)) {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dunce::canonicalize(dir.path()).unwrap(), (160, 40));
    let view = app.add_view(&Display {
        cols: 160,
        rows: 40,
        tier: Tier::Direct,
        cell: Some((20, 36)),
        link: cellix_wire::Link::Remote,
        ..Default::default()
    });
    app.with_view(view, |app| {
        app.view.draws_previews = true;
        test(app);
    });
}

fn pdf(app: &mut App, name: &str, count: usize) -> ObjectId {
    let labels: Vec<_> = (0..count)
        .map(|i| format!("Paper {name} sheet {i}"))
        .collect();
    let body: Vec<_> = (0..44).map(|line| {
        let metres = 19 * line;
        format!("Reading {line} at {metres} m. The sky changed over the ocean from morning until evening.")
    }).collect();
    let pages: Vec<_> = labels
        .iter()
        .map(|label| {
            let mut lines = vec![(36., 52., 19., label.as_str())];
            for (i, text) in body.iter().enumerate() {
                lines.push((38., 82. + 15. * i as f32, 11., text.as_str()));
            }
            lines
        })
        .collect();
    std::fs::write(
        app.workspace.root().join(name),
        cellix_doc::pdf::text_pages(&pages),
    )
    .unwrap();
    app.state_open(name).unwrap()
}

struct Remote {
    link: state::Link,
    shared: state::Shared,
    replica: Replica,
    held: Held,
    sent: Vec<(u64, u32, usize)>,
    encode: cellix_wire::Encoder,
    decode: cellix_wire::Decoder,
    bytes: usize,
    mbps: u32,
    defer_ack: bool,
    words_ack: Option<(Instant, u64)>,
    greys: usize,
    transfer: Duration,
}

impl Remote {
    fn new(app: &App) -> Self {
        Self::on(app, cellix_wire::Link::Remote)
    }

    fn on(app: &App, display: cellix_wire::Link) -> Self {
        let mut link = state::Link::for_minor(1, 1, cellix_wire::MINOR, display);
        let mut shared = state::Shared::default();
        let mut replica = Replica::new(&link.start());
        replica.snapshot(link.first(app, &mut shared, 40)).unwrap();
        link.applied(replica.seq);
        let mut encode = cellix_wire::Encoder::default();
        encode.enable_grid_history();
        Self {
            link,
            shared,
            replica,
            held: Held::default(),
            sent: vec![],
            encode,
            decode: Default::default(),
            bytes: 0,
            mbps: 0,
            defer_ack: false,
            words_ack: None,
            greys: 0,
            transfer: Duration::ZERO,
        }
    }

    fn watch(&mut self, id: ObjectId, start: u32, end: u32, resolution: u16) {
        self.link.watch(
            self.replica
                .watch_preview(id, vec![Lines::new(start, end)], resolution),
        );
    }

    fn deliver(&mut self, messages: Vec<ServerMsg>) {
        for msg in messages {
            // The real remote stream, including its shared delta history,
            // bitmap header and separately deflated pixels.
            let packed = msg.packed().unwrap_or(msg);
            let mut wire = vec![];
            self.encode.write(&mut wire, &packed, true).unwrap();
            if let Some(bytes) = packed.trailing() {
                cellix_wire::write_bytes(&mut wire, bytes).unwrap();
            }
            self.bytes += wire.len();
            if self.mbps > 0 {
                let before = Instant::now();
                std::thread::sleep(Duration::from_secs_f64(
                    wire.len() as f64 * 8e-6 / f64::from(self.mbps),
                ));
                self.transfer += before.elapsed();
            }
            let mut reader = &wire[..];
            let cellix_wire::Incoming::Msg(data) = self.decode.read(&mut reader).unwrap() else {
                panic!("header")
            };
            let mut msg: ServerMsg = cellix_wire::decode(&data).unwrap();
            if msg.wants_bytes() {
                let cellix_wire::Incoming::Bytes(bytes) = self.decode.read(&mut reader).unwrap()
                else {
                    panic!("pixels")
                };
                msg.attach(bytes);
            }
            match msg {
                ServerMsg::ForgetBitmaps(ids) => self.held.forget(&ids),
                ServerMsg::Bitmap(head) => {
                    assert!(self.held.get(head.id).is_none());
                    if self.defer_ack && std::env::var_os("CELLIX_PREVIEW_TIMING").is_some() {
                        eprintln!(
                            "bitmap {} {:?} {} bytes",
                            head.width,
                            head.encoding,
                            wire.len()
                        );
                    }
                    self.greys += usize::from(head.encoding == cellix_wire::BitmapEncoding::Grey);
                    self.sent.push((head.id, head.width, wire.len()));
                    self.held.take(head).unwrap();
                    assert!(self.held.bytes() <= REMOTE_BUDGET / 4);
                }
                ServerMsg::Delta(delta) => {
                    self.replica.delta(delta).unwrap().unwrap();
                    if !self.defer_ack {
                        self.link.applied(self.replica.seq);
                    }
                }
                ServerMsg::Snapshot(snapshot) => {
                    self.replica.snapshot(snapshot).unwrap();
                    self.link.applied(self.replica.seq);
                }
                _ => {}
            }
        }
    }

    fn until(&mut self, app: &App, ready: impl Fn(&Change) -> bool) -> Vec<ServerMsg> {
        let start = Instant::now();
        loop {
            if let Some((at, seq)) = self.words_ack
                && Instant::now() >= at
            {
                self.link.applied(seq);
                self.words_ack = None;
            }
            self.link.poll_pictures();
            let (out, _) = self.link.due(app, &mut self.shared);
            if out
                .iter()
                .any(|m| matches!(m,ServerMsg::Delta(d) if d.changes.iter().any(&ready)))
            {
                return out;
            }
            self.deliver(out);
            assert!(
                start.elapsed() < Duration::from_secs(30),
                "waiting for a preview, last sequence {}",
                self.replica.seq
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn head(&mut self, app: &App, id: ObjectId) {
        self.watch(id, 0, 1, 0);
        let out = self.until(app, |c| matches!(c,Change::PreviewHead(h) if h.id == id));
        self.deliver(out);
        let book = self.replica.preview(id).unwrap();
        assert_eq!(
            book.head.of.state,
            preview::State::Ready,
            "{:?}",
            book.head.of.detail
        );
    }

    fn next_picture(&mut self, app: &App, id: ObjectId, index: u32) -> u32 {
        let out = self.until(
            app,
            |c| matches!(c,Change::PreviewBitmap(b) if b.id==id && b.index==index),
        );
        self.deliver(out);
        let key = self
            .replica
            .preview(id)
            .unwrap()
            .rows
            .row(index)
            .unwrap()
            .1
            .bitmap
            .unwrap();
        self.held.get(key).unwrap().width
    }

    fn fill(&mut self, app: &App, id: ObjectId, start: u32, end: u32, width: u16) {
        self.watch(id, start, end, width);
        let out = self.until(app, |c| matches!(c,Change::PreviewRows(f) if f.id == id));
        self.deliver(out);
        if width > 0 {
            let got = self.next_picture(app, id, end - 1);
            if got == 320 && width > 640 {
                self.next_picture(app, id, end - 1);
            }
        }
        for i in start..end {
            let page = &self.replica.preview(id).unwrap().rows.row(i).unwrap().1;
            if width > 0 {
                assert!(self.held.get(page.bitmap.unwrap()).is_some());
            }
        }
    }
}

#[test]
fn a_new_watch_crossing_the_first_or_a_sharper_picture_gets_its_name_again() {
    window(|app| {
        let id = pdf(app, "paper.pdf", 4);
        let mut r = Remote::new(app);
        r.head(app, id);
        r.fill(app, id, 2, 3, 0);
        let row = |r: &Remote| {
            r.replica
                .preview(id)
                .unwrap()
                .rows
                .row(2)
                .unwrap()
                .1
                .clone()
        };
        let words = row(&r).words;
        assert!(!words.is_empty());
        // At 1280 pixels two letter pages exceed the quarter. The
        // width must be the same capped width on both generations.
        for (width, expected) in [(640, 640), (1280, 1271)] {
            let before = row(&r).bitmap;
            r.watch(id, 2, 3, width);
            let bitmap =
                |c: &Change| matches!(c,Change::PreviewBitmap(b) if b.id==id && b.index==2);
            let late = r.until(app, bitmap);
            r.watch(id, 2, 3, width);
            r.deliver(late);
            assert_eq!(row(&r).bitmap, before);
            let n = r.sent.len();
            let again = r.until(app, bitmap);
            for message in &again {
                if let ServerMsg::Delta(d) = message {
                    assert!(
                        !d.changes
                            .iter()
                            .any(|c| matches!(c, Change::PreviewHead(_) | Change::PreviewRows(_)))
                    );
                }
            }
            r.deliver(again);
            assert_eq!(n, r.sent.len());
            assert!(Arc::ptr_eq(&words, &row(&r).words));
            let got = row(&r).bitmap.unwrap();
            assert_ne!(before, Some(got));
            assert_eq!(r.held.get(got).unwrap().width, expected);
        }
    });
}

#[test]
fn scrolling_ten_remote_pages_sends_each_picture_once_at_one_resolution() {
    window(|app| {
        let id = pdf(app, "sky.pdf", 10);
        let measure = std::env::var_os("CELLIX_PREVIEW_TIMING").is_some();
        let profiles: &[(u64, u32)] = if measure {
            &[(0, 0), (10, 5), (50, 10), (50, 50), (150, 10), (150, 50)]
        } else {
            &[(0, 0)]
        };
        for &(rtt, mbps) in profiles {
            let mut r = Remote::new(app);
            r.head(app, id);
            for i in 0u32..10 {
                // Three messages can be in flight while the first ack
                // travels back. Count the bytes and time to each one.
                r.defer_ack = true;
                let start = Instant::now();
                let sent = r.bytes;
                r.mbps = mbps;
                std::thread::sleep(Duration::from_millis(rtt));
                r.transfer = start.elapsed();
                let record = |r: &Remote, stage: &str| {
                    if measure {
                        let elapsed = start.elapsed();
                        eprintln!(
                            "page {i} {stage} {rtt}ms {mbps}Mbit/s {} bytes {}us processing {}us",
                            r.bytes - sent,
                            elapsed.as_micros(),
                            elapsed.saturating_sub(r.transfer).as_micros()
                        );
                    }
                };
                r.watch(id, i.saturating_sub(1), i + 1, 1500);
                let out = r.until(
                    app,
                    |c| matches!(c,Change::PreviewRows(f) if f.id==id && f.first==i),
                );
                r.deliver(out);
                record(&r, "words");
                // The initial sleep includes both halves of the RTT.
                // On that clock the acknowledgement can reach the
                // sender one RTT after it finished sending these bytes.
                if rtt > 0 {
                    r.words_ack =
                        Some((Instant::now() + Duration::from_millis(rtt), r.replica.seq));
                }
                let row = |r: &Remote| {
                    r.replica
                        .preview(id)
                        .unwrap()
                        .rows
                        .row(i)
                        .unwrap()
                        .1
                        .clone()
                };
                let words = row(&r).words;
                assert!(!words.is_empty() && row(&r).bitmap.is_none());
                let first = r.next_picture(app, id, i);
                if measure {
                    eprintln!(
                        "ack {i} {rtt}ms {mbps}Mbit/s first {first} words_ack_before_picture {}",
                        r.words_ack.is_none()
                    );
                }
                record(&r, "coarse");
                assert_eq!(first, 320);
                let width = r.next_picture(app, id, i);
                record(&r, "sharp");
                assert!(Arc::ptr_eq(&words, &row(&r).words));
                assert_eq!(width, 1271);
                r.mbps = 0;
                r.words_ack = None;
                r.defer_ack = false;
                r.link.applied(r.replica.seq);
                if i > 0 {
                    r.watch(id, i, i + 1, 1500);
                    assert_eq!(r.next_picture(app, id, i), width);
                }
                assert_eq!(r.sent.len(), 2 * (i as usize + 1));
                assert_eq!(r.greys, r.sent.len());
                assert_eq!(width, r.sent[1].1);
            }
        }
    });
}

#[test]
fn sixty_four_visible_pages_leave_no_room_for_neighbours_on_either_side() {
    window(|app| {
        let path = app.workspace.root().join("manual.pdf");
        std::fs::write(&path, cellix_doc::pdf::scan_pages(66)).unwrap();
        let id = app.state_open("manual.pdf").unwrap();
        let mut r = Remote::new(app);
        r.head(app, id);
        r.fill(app, id, 1, 65, 84);
        let rows = &r.replica.preview(id).unwrap().rows;
        assert_eq!(rows.held().count(), 64);
        assert!(rows.row(0).is_none() && rows.row(65).is_none());
    });
}

#[test]
fn two_remote_documents_and_a_compass_plot_stay_held_together() {
    window(|app| {
        use cellix_review::compass::Press;
        let root = app.workspace.root().to_path_buf();
        std::fs::create_dir_all(root.join("paper/figs")).unwrap();
        std::fs::write(
            root.join("paper/main.tex"),
            "\\documentclass{article}\n\\begin{document}\n\\section{Results}\n\\begin{figure}\n\
         \\includegraphics[width=\\linewidth]{figs/loss}\n\\caption{Loss falls with depth}\n\
         \\end{figure}\n\\end{document}\n",
        )
        .unwrap();
        image::RgbaImage::from_pixel(320, 144, image::Rgba([200, 40, 40, 255]))
            .save(root.join("paper/figs/loss.png"))
            .unwrap();
        app.state_compass_press(Press::Track { research: true })
            .unwrap();
        let start = Instant::now();
        while app.state_compass_figures(&root).unwrap().is_empty() {
            app.poll();
            assert!(
                start.elapsed() < Duration::from_secs(30),
                "waiting for the research project"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        let a = pdf(app, "first.pdf", 1);
        let b = pdf(app, "second.pdf", 1);
        let mut r = Remote::new(app);
        r.head(app, a);
        r.head(app, b);
        r.defer_ack = true;
        r.watch(a, 0, 1, 1500);
        r.watch(b, 0, 1, 1500);
        assert_eq!(r.next_picture(app, b, 0), 320);
        assert!(r.next_picture(app, b, 0) > 1200);
        r.defer_ack = false;
        r.link.applied(r.replica.seq);
        assert_eq!(r.sent.iter().filter(|(_, w, _)| *w == 320).count(), 2);
        let width = |r: &Remote, id| {
            let key = r
                .replica
                .preview(id)
                .unwrap()
                .rows
                .row(0)
                .unwrap()
                .1
                .bitmap
                .unwrap();
            r.held.get(key).unwrap().width
        };
        let before = width(&r, a);
        assert_eq!(before, width(&r, b));
        r.link.compass.want_pictures(app, &root).unwrap();
        let out = r.until(
            app,
            |c| matches!(c,Change::Compass(s) if !s.pictures.is_empty()),
        );
        r.deliver(out);
        let chart = r.replica.compass.as_ref().unwrap().shown.pictures[0].bitmap;
        assert_eq!(r.held.get(chart).unwrap().pixels.len(), 320 * 144 * 4);
        assert!(width(&r, a) < before);
        assert_eq!(width(&r, a), width(&r, b));
        assert!(width(&r, a) > 1200);
        assert_eq!(
            r.sent.len(),
            7,
            "each page resized just once when the chart came"
        );
        for _ in 0..3 {
            let (out, _) = r.link.due(app, &mut r.shared);
            r.deliver(out);
        }
        assert_eq!(r.sent.len(), 7);
    });
}

#[test]
fn an_explicit_preview_follows_the_frame_open_for_an_outside_file_and_a_link() {
    window(|app| {
        let outside = tempfile::tempdir().unwrap();
        let path = outside.path().join("outside.pdf");
        std::fs::write(&path, cellix_doc::pdf::scan_pages(1)).unwrap();
        let id = app.state_open(path.to_str().unwrap()).unwrap();
        let mut r = Remote::new(app);
        r.head(app, id);
        r.fill(app, id, 0, 1, 120);
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&path, app.workspace.root().join("alias.pdf")).unwrap();
            let id = app.state_open("alias.pdf").unwrap();
            let mut r = Remote::new(app);
            r.head(app, id);
            r.fill(app, id, 0, 1, 120);
        }
        let dir = app.workspace.root().join("folder.pdf");
        std::fs::create_dir(&dir).unwrap();
        assert!(app.state_open("folder.pdf").is_err());
    });
}

#[test]
fn a_rebuilt_pdf_replaces_the_whole_revision_then_reports_a_missing_file() {
    window(|app| {
        let id = pdf(app, "main.pdf", 1);
        let mut r = Remote::new(app);
        r.head(app, id);
        r.fill(app, id, 0, 1, 240);
        let revision = r.replica.preview(id).unwrap().head.revision;
        let path = app.workspace.root().join("main.pdf");
        std::fs::write(&path, cellix_doc::pdf::scan_pages(3)).unwrap();
        let changed = |c: &Change| matches!(c,Change::PreviewHead(h) if h.id==id);
        let out = r.until(app, changed);
        r.deliver(out);
        let new = r.replica.preview(id).unwrap();
        assert_eq!(new.head.rows, 3);
        assert!(new.head.revision > revision);
        assert!(new.rows.row(0).is_none());
        r.fill(app, id, 1, 2, 240);
        std::fs::remove_file(path).unwrap();
        let out = r.until(app, changed);
        r.deliver(out);
        assert_eq!(
            r.replica.preview(id).unwrap().head.of.state,
            preview::State::Missing
        );
    });
}

#[test]
fn preview_errors_and_hostile_geometry_never_require_a_resync() {
    use cellix_doc::pdf::Word;
    let failed = worker::failure(
        "decoder failed at /home/person/private/file.pdf".into(),
        false,
    );
    assert!(failed.valid(0));
    assert_eq!(failed.detail, "The file can't be read.");
    for bad in [0., 0.001, f32::INFINITY, f32::NAN, 1_000_001.] {
        let err = render::checked_book(vec![(bad, bad)]).unwrap_err();
        assert!(worker::failure(err, false).valid(0));
    }
    let words = render::checked_words(
        [0., f32::NAN, f32::INFINITY, 20., -2_000_000.]
            .into_iter()
            .map(|x| Word {
                text: "word".to_owned(),
                bounds: [x, 0., 10., 20.],
            })
            .collect(),
    );
    assert_eq!(words.len(), 1);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("manual.pdf");
    std::fs::write(&path, cellix_doc::pdf::scan_pages(16384)).unwrap();
    assert!(render::book(&path, Kind::Pdf).unwrap().valid(16384));
    std::fs::write(&path, cellix_doc::pdf::scan_pages(16385)).unwrap();
    let err = render::book(&path, Kind::Pdf).unwrap_err();
    let failed = worker::failure(err, false);
    assert_eq!(failed.state, preview::State::Failed);
    assert!(failed.detail.contains("16,384") && failed.valid(0));
    std::fs::write(&path, b"broken").unwrap();
    assert!(render::book(&path, Kind::Pdf).is_err());
    std::fs::File::create(&path)
        .unwrap()
        .set_len((512 << 20) + 1)
        .unwrap();
    assert_eq!(
        render::book(&path, Kind::Pdf).unwrap_err(),
        "This file is larger than 512 MiB."
    );
}

#[test]
fn two_windows_keep_independent_resolutions_for_the_same_pdf() {
    window(|app| {
        let id = pdf(app, "same.pdf", 1);
        let mut a = Remote::new(app);
        let mut b = Remote::new(app);
        a.head(app, id);
        b.head(app, id);
        a.fill(app, id, 0, 1, 640);
        b.fill(app, id, 0, 1, 1280);
        assert_eq!(a.sent[0].1, 640);
        assert_eq!(b.sent.last().unwrap().1, 1280);
        a.watch(id, 0, 1, 640);
        let out = a.until(app, |c| matches!(c, Change::PreviewBitmap(_)));
        a.deliver(out);
        assert_eq!(a.sent.len(), 1);
        a.link.resync();
        let (out, _) = a.link.due(app, &mut a.shared);
        a.deliver(out);
        a.fill(app, id, 0, 1, 640);
        let page = &a.replica.preview(id).unwrap().rows.row(0).unwrap().1;
        assert!(!page.words.is_empty());
    });
}

#[test]
fn dense_word_layers_share_the_limit_even_when_a_watch_retains_some_pages() {
    window(|app| {
        let first = pdf(app, "one.pdf", 32);
        let second = pdf(app, "two.pdf", 32);
        let mut r = Remote::new(app);
        r.head(app, first);
        r.head(app, second);
        r.fill(app, first, 0, 32, 0);
        r.fill(app, second, 0, 32, 0);
        for id in [first, second] {
            let rows = &r.replica.preview(id).unwrap().rows;
            assert_eq!(rows.held().count(), 32);
            assert!(
                rows.held()
                    .any(|i| !rows.row(i).unwrap().1.detail.is_empty())
            );
        }
        assert!(r.sent.is_empty());
    });
}

#[test]
fn an_undrawable_second_page_keeps_its_words_and_both_other_sheets() {
    window(|app| {
        let pages = vec![
            vec![(20., 35., 14., "First")],
            vec![(20., 35., 14., "Second")],
            vec![(20., 35., 14., "Third")],
        ];
        let mut bytes = cellix_doc::pdf::text_pages(&pages);
        // Keep all stream and xref offsets valid. A sliver this tall
        // cannot be rasterised safely even at a width of a few pixels.
        let operator = b"612 792";
        let offset = bytes
            .windows(operator.len())
            .enumerate()
            .filter(|(_, w)| *w == operator)
            .nth(1)
            .unwrap()
            .0;
        bytes[offset..offset + operator.len()].copy_from_slice(b"1 10000");
        std::fs::write(app.workspace.root().join("bad-page.pdf"), bytes).unwrap();
        let id = app.state_open("bad-page.pdf").unwrap();
        let mut r = Remote::new(app);
        r.head(app, id);
        r.watch(id, 0, 3, 200);
        let out = r.until(app, |c| matches!(c,Change::PreviewBitmap(f) if f.id==id));
        r.deliver(out);
        let book = r.replica.preview(id).unwrap();
        assert_eq!(book.head.of.state, preview::State::Ready);
        for i in [0, 2] {
            let page = &book.rows.row(i).unwrap().1;
            assert!(r.held.get(page.bitmap.unwrap()).is_some());
        }
        let second = &book.rows.row(1).unwrap().1;
        assert!(second.bitmap.is_none());
        assert_eq!(second.detail, "This page can't be drawn.");
        assert_eq!(second.words[0].text, "Second");
    });
}

#[test]
fn closing_the_last_of_three_preview_watches_keeps_the_larger_second_book_in_front() {
    window(|app| {
        let small = pdf(app, "first.pdf", 1);
        let big = pdf(app, "second.pdf", 10);
        let third = pdf(app, "third.pdf", 1);
        assert!(big > small);
        let mut link = Link::default();
        let shell = app.state_shell();
        let mut replica = Replica::default();
        for id in [small, big, third] {
            let watch = replica.watch_preview(id, vec![Lines::new(0, 1)], 0);
            assert!(link.watch(&shell, &watch));
            link.request(app, &shell, REMOTE_BUDGET / 4);
            assert_eq!(link.desired.as_ref().unwrap().targets[0].watch.id, id);
        }
        let close = replica.watch_preview(third, vec![], 0);
        assert!(link.watch(&shell, &close));
        link.request(app, &shell, REMOTE_BUDGET / 4);
        let targets = &link.desired.as_ref().unwrap().targets;
        assert_eq!(targets.len(), 2);
        assert_eq!(targets[0].watch.id, big);
        assert!(
            targets[0].path.metadata().unwrap().len() > targets[1].path.metadata().unwrap().len()
        );
    });
}

#[test]
fn preview_words_arrive_before_any_picture_and_stay_for_the_raster() {
    window(|app| {
        let id = pdf(app, "paper.pdf", 1);
        let mut r = Remote::new(app);
        r.head(app, id);
        r.watch(id, 0, 1, 300);
        let words = r.until(app, |c| matches!(c,Change::PreviewRows(f) if f.id==id));
        r.deliver(words);
        let row = |r: &Remote| {
            r.replica
                .preview(id)
                .unwrap()
                .rows
                .row(0)
                .unwrap()
                .1
                .clone()
        };
        let first = row(&r);
        assert!(!first.words.is_empty());
        assert!(first.bitmap.is_none() && r.sent.is_empty());
        let pixels = r.until(app, |c| matches!(c,Change::PreviewBitmap(b) if b.id==id));
        r.deliver(pixels);
        assert!(Arc::ptr_eq(&first.words, &row(&r).words));
        assert_eq!(r.held.get(row(&r).bitmap.unwrap()).unwrap().width, 300);
    });
}

#[test]
fn a_local_sheet_and_a_zoom_of_a_held_remote_sheet_go_straight_to_full_size() {
    window(|app| {
        let id = pdf(app, "first.pdf", 1);
        for display in [cellix_wire::Link::Local, cellix_wire::Link::Remote] {
            let mut r = Remote::on(app, display);
            r.head(app, id);
            r.defer_ack = true;
            let first = if display == cellix_wire::Link::Local {
                900
            } else {
                480
            };
            r.watch(id, 0, 1, first);
            assert_eq!(r.next_picture(app, id, 0), u32::from(first));
            r.link.applied(r.replica.seq);
            r.watch(id, 0, 1, 1200);
            assert_eq!(r.next_picture(app, id, 0), 1200);
            assert_eq!(r.sent.len(), 2);
        }
    });
}
