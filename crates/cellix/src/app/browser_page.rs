//! A Desktop browser is local to its window. Its comments and evidence
//! follow the same workspace paths as comments on a file and agent evidence.
use super::{App, Comment, is_web_address};
use std::path::Path;

fn line(s: &str, limit: usize) -> String {
    s.chars()
        .take(limit)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .trim()
        .to_owned()
}

fn source(url: &str) -> Option<String> {
    // Query strings and fragments can include credentials. Neither belongs
    // in the workspace log or in a prompt sent to an agent.
    let url = url.split(['?', '#']).next()?;
    let (_, tail) = url.split_once("://")?;
    let host = tail.split('/').next()?;
    (is_web_address(Path::new(url)) && !host.is_empty() && !host.contains('@'))
        .then(|| line(url, 2048))
}

impl App {
    pub(crate) fn element_comment(&mut self, url: &str, selector: &str, text: &str) {
        if !self.view.native_browser {
            return;
        }
        let Some(file) = source(url) else {
            self.say("Open a web page to send a comment");
            return;
        };
        let quote = line(selector, 512);
        let text = line(text, 8192);
        if quote.is_empty() || text.is_empty() {
            self.say("Select an element and add a comment");
            return;
        }
        let comment = Comment {
            file,
            quote,
            text,
            line: 1,
            removed: false,
            thread: None,
        };
        if let Some(session) = self.dock.agent_mut() {
            let name = session.name.clone();
            let prompt = format!(
                "Review the web element {} on {}. {}",
                comment.quote, comment.file, comment.text
            );
            let sent = if let Some(tab) = session.acp.as_mut() {
                if !tab.acp.session.send(&prompt) {
                    tab.queued.push(prompt);
                }
                Ok(())
            } else {
                session.send_line(&prompt)
            };
            match sent {
                Ok(()) => self.say(format!("Comment sent to {name}")),
                // Not lost: it waits as one does with no agent here.
                Err(crate::dock::Unpasted::Unread) => {
                    if let Ok(mut pending) = self.comments.lock() {
                        pending.push(comment);
                    }
                    self.say(format!(
                        "{name} hasn't read what was sent to it: comment queued for the next prompt"
                    ));
                }
                Err(why) => self.say(why.said(&name)),
            }
        } else if let Ok(mut pending) = self.comments.lock() {
            pending.push(comment);
            self.say("Comment queued for the next prompt");
        }
    }

    pub(crate) fn page_evidence(&mut self, url: &str, png: &[u8]) {
        if !self.view.native_browser {
            return;
        }
        let Some(page) = source(url) else {
            self.say("Open a web page to attach evidence");
            return;
        };
        if png.len() > 8 << 20 || !png.starts_with(b"\x89PNG\r\n\x1a\n") {
            self.say("The screenshot must be a PNG of at most 8 MiB");
            return;
        }
        let save = || -> std::io::Result<_> {
            // The person's page, so nobody else's to read while it's here (0.40.1).
            let dir = crate::private::scratch()?;
            let path = dir.path().join("browser.png");
            std::fs::write(&path, png)?;
            cellix_review::tasks::attach_evidence(self.workspace.root(), &path, "Desktop", &page)
        };
        match save() {
            Ok(path) => self.say(format!("Screenshot attached as {}", path.display())),
            Err(error) => self.say(format!("Could not attach the screenshot. {error}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cellix_agent::Request;
    use std::time::{Duration, Instant};

    #[test]
    fn taking_over_the_browser_stops_another_request_in_that_view() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(dir.path().to_owned(), (100, 30));
        app.view.native_browser = true;
        let open = |app: &mut App| {
            let (opened, got) = std::sync::mpsc::channel();
            app.serve(Request::Open {
                path: "https://example.test/fruit".into(),
                opened,
            });
            got.recv().unwrap()
        };
        assert!(open(&mut app).contains("browser tab"));
        assert_eq!(
            app.take_outgoing(0).page_request,
            Some((
                "https://example.test/fruit".to_owned(),
                Some("An agent".to_owned())
            ))
        );
        app.view.browser_taken = true;
        assert!(open(&mut app).contains("taken over"));
        assert!(app.take_outgoing(0).page_request.is_none());
    }

    #[test]
    fn browser_comments_and_evidence_stay_in_the_workspace_without_url_secrets() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(dir.path().to_owned(), (100, 30));
        let url = "https://example.test/fruit?secret=token#more";
        app.element_comment(url, "#buy", "Make larger");
        assert!(app.comments.lock().unwrap().is_empty());
        app.view.native_browser = true;
        app.element_comment(url, "#buy", "Make\rlarger");
        let comment = app.comments.lock().unwrap()[0].clone();
        assert_eq!(comment.file, "https://example.test/fruit");
        assert_eq!(comment.quote, "#buy");
        assert_eq!(comment.text, "Make larger");
        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(5, 6)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        app.page_evidence(url, png.get_ref());
        let file = std::fs::read_dir(dir.path().join(".cellix/evidence"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        assert_eq!(std::fs::read(file).unwrap(), png.into_inner());
    }

    #[test]
    fn a_desktop_without_the_page_checks_is_told_so_at_once() {
        use cellix_wire::browser::{
            Action, Verb,
            computer::{Capture, Emulation, Input},
        };
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(dir.path().to_owned(), (100, 30));
        app.view.native_browser = true;
        app.view.browser_actions = true;
        app.view.browser_computer = true;
        let ask = |app: &mut App, input| {
            let (reply, got) = std::sync::mpsc::channel();
            let json = serde_json::to_string(&Action {
                tab: None,
                verb: Verb::Computer { input },
            })
            .unwrap();
            app.browser_action(&json, Instant::now() + Duration::from_secs(60), reply);
            got.try_recv().ok()
        };
        let emulate = || Input::Emulate {
            emulation: Emulation::Reset,
        };
        let refused = ask(&mut app, emulate()).expect("answered without waiting");
        assert!(refused.contains("Update Desktop"), "{refused}");
        let capture = Input::Capture {
            capture: Capture::Full,
        };
        assert!(ask(&mut app, capture).unwrap().contains("Update Desktop"));
        assert!(app.take_outgoing(0).browser_action.is_none());
        // The inputs an older Desktop knows still go through.
        assert!(ask(&mut app, Input::Back).is_none());
        assert!(app.take_outgoing(0).browser_action.is_some());
        // And a current one gets the new ones.
        let mut app = App::new(dir.path().to_owned(), (100, 30));
        app.view.native_browser = true;
        app.view.browser_actions = true;
        app.view.browser_computer = true;
        app.view.browser_checks = true;
        app.view.browser_audits = true;
        assert!(ask(&mut app, emulate()).is_none());
        assert!(app.take_outgoing(0).browser_action.is_some());
    }

    #[test]
    fn a_desktop_before_the_audits_is_told_so_at_once() {
        use cellix_wire::browser::{
            Action, Verb,
            computer::{Audit, Input},
        };
        let dir = tempfile::tempdir().unwrap();
        let ask = |app: &mut App, audit| {
            let (reply, got) = std::sync::mpsc::channel();
            let json = serde_json::to_string(&Action {
                tab: None,
                verb: Verb::Computer {
                    input: Input::Audit { audit },
                },
            })
            .unwrap();
            app.browser_action(&json, Instant::now() + Duration::from_secs(60), reply);
            got.try_recv().ok()
        };
        let mut app = App::new(dir.path().to_owned(), (100, 30));
        app.view.native_browser = true;
        app.view.browser_actions = true;
        app.view.browser_computer = true;
        app.view.browser_checks = true;
        let refused = ask(&mut app, Audit::Layout).expect("answered without waiting");
        assert!(
            refused.contains("Update Desktop to audit pages"),
            "{refused}"
        );
        assert!(app.take_outgoing(0).browser_action.is_none());
        // One action is in flight at a time, so each audit gets its own window.
        for audit in [Audit::Failures, Audit::Layout, Audit::Axe] {
            let mut app = App::new(dir.path().to_owned(), (100, 30));
            app.view.native_browser = true;
            app.view.browser_actions = true;
            app.view.browser_computer = true;
            app.view.browser_checks = true;
            app.view.browser_audits = true;
            assert!(ask(&mut app, audit).is_none());
            assert!(app.take_outgoing(0).browser_action.is_some());
        }
    }
}
