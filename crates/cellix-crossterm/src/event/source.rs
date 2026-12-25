use std::{io, time::Duration};

#[cfg(feature = "event-stream")]
use super::sys::Waker;
use super::InternalEvent;

#[cfg(unix)]
pub(crate) mod unix;
#[cfg(windows)]
pub(crate) mod windows;

/// An interface for trying to read an `InternalEvent` within an optional `Duration`.
pub(crate) trait EventSource: Sync + Send {
    /// Tries to read an `InternalEvent` within the given duration.
    ///
    /// # Arguments
    ///
    /// * `timeout` - `None` block indefinitely until an event is available, `Some(duration)` blocks
    ///   for the given timeout
    ///
    /// Returns `Ok(None)` if there's no event available and timeout expires.
    fn try_read(&mut self, timeout: Option<Duration>) -> io::Result<Option<InternalEvent>>;

    // cellix-crossterm: what `event::partial` and `event::expire_partial` ask of a source. One
    // that's given whole events, as on Windows, never has part of one.
    fn partial(&self) -> Option<std::time::Instant> {
        None
    }
    fn expire_partial(&mut self) {}
    // cellix-crossterm: what `event::lone_esc` asks.
    fn lone_esc(&self) -> Option<std::time::Instant> {
        None
    }
    // And `event::begun`.
    fn begun(&self) -> usize {
        0
    }
    // For a test: an Esc's time is up now.
    #[cfg(test)]
    fn end_hold(&mut self) {}

    /// Returns a `Waker` allowing to wake/force the `try_read` method to return `Ok(None)`.
    #[cfg(feature = "event-stream")]
    fn waker(&self) -> Waker;
}
