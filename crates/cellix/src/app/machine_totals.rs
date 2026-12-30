//! The machine's totals, for the sign in the bottom bar (#381): read by the App, which draws the
//! bar in its server or in its own process. This gauge never reads a process.
//! The Machine page's Watch reads them only while a window looks.

use std::time::Instant;

use super::App;

impl App {
    /// Reads the totals where they're due, and says whether the bar is to be drawn again.
    pub(super) fn poll_machine(&mut self, now: Instant) -> bool {
        let machine = self.gauge.as_mut().and_then(|gauge| gauge.poll(now));
        machine.is_some_and(|machine| self.machine_totals(&machine))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::machine::{Gauge, Totals};

    /// However long a workspace is open, with a window or none, its App reads no process for the
    /// machine's sake.
    #[test]
    fn the_app_reads_the_machines_totals_and_never_a_process() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(dir.path().to_path_buf(), (100, 30));
        assert!(
            app.gauge.is_none(),
            "a test's bar says nothing of its machine"
        );
        app.gauge = Some(Gauge::default());
        let start = Instant::now();
        let before = crate::machine::process_readings();
        // Its own poll reads them at once, and then as they fall due.
        app.poll();
        assert!(
            app.gauge.as_mut().unwrap().poll(start).is_none(),
            "read just now"
        );
        for n in 2..100 {
            app.poll_machine(start + Duration::from_secs(31) * n);
            app.poll();
        }
        assert_eq!(crate::machine::process_readings(), before);
    }

    /// A settled App with nothing else to say: its own poll asks for the redraw when the sign
    /// alone changes, and not once it has.
    #[test]
    fn a_change_of_the_sign_alone_asks_for_a_redraw() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(dir.path().to_path_buf(), (100, 30));
        let settled = Instant::now() + Duration::from_secs(10);
        while app.poll() {
            assert!(Instant::now() < settled, "the App never settled");
            std::thread::sleep(Duration::from_millis(5));
        }
        let mut gauge = Gauge::by(|| Totals {
            memory_total: Some(100),
            memory_free: Some(5),
            ..Totals::default()
        });
        // Read once long ago, so the next read is due and says short for the second time.
        let long_ago = Instant::now().checked_sub(Duration::from_secs(31)).unwrap();
        gauge.poll(long_ago);
        app.gauge = Some(gauge);
        assert!(app.poll(), "the sign came and nothing asked for a redraw");
        assert!(!app.poll(), "nothing new since");
    }
}
