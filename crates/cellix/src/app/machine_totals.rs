//! The machine's totals, for the sign in the bottom bar (#381): read by the App, which draws the
//! bar in its server or in its own process. It never reads a process: the page does, in the
//! window that shows it.

use std::time::Instant;

use super::App;
use crate::machine::Machine;

impl App {
    /// Reads the totals where they're due, and says whether the bar is to be drawn again.
    pub(super) fn poll_machine(&mut self, now: Instant) -> bool {
        let machine = self.gauge.as_mut().and_then(|gauge| gauge.poll(now));
        machine.is_some_and(|machine| self.machine_totals(&machine))
    }

    /// What the sign says from now on. The sign comes with the page (`refs/claude-icons`),
    /// whose own takes this one's place: till then nothing shows it.
    fn machine_totals(&mut self, _machine: &Machine) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::machine::Gauge;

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
}
