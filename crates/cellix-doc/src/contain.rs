//! Library code that can panic on what a person's file holds, kept from taking Cellix with
//! it. A diagram being typed is often not a diagram yet, and a PDF made by another program
//! can carry a font table its reader trips on; either is a thing Cellix can't show, not a
//! crash, and the library's message printed over the screen is as bad as one.

use std::cell::Cell;
use std::panic::{self, AssertUnwindSafe};
use std::sync::Once;

thread_local! {
    /// How deep this thread is in contained work, where a panic is caught and kept quiet.
    static DEPTH: Cell<u32> = const { Cell::new(0) };
}

/// Runs `work`, giving None if it panics, without the panic's message reaching the screen.
/// A panic anywhere else still says what it says.
pub fn contained<T>(work: impl FnOnce() -> T) -> Option<T> {
    static QUIET: Once = Once::new();
    QUIET.call_once(|| {
        let shown = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            if DEPTH.with(Cell::get) == 0 {
                shown(info);
            }
        }));
    });
    DEPTH.with(|depth| depth.set(depth.get() + 1));
    let result = panic::catch_unwind(AssertUnwindSafe(work));
    DEPTH.with(|depth| depth.set(depth.get().saturating_sub(1)));
    result.ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_inside_is_none_and_work_that_finishes_is_its_answer() {
        assert_eq!(contained(|| 7), Some(7));
        let none: Option<u8> = contained(|| panic!("a font table that ends early"));
        assert_eq!(none, None);
        // Nested work is still contained, and the outer work goes on after it.
        assert_eq!(
            contained(|| contained(|| panic!("inner")).is_none()),
            Some(true)
        );
        assert_eq!(DEPTH.with(Cell::get), 0);
    }
}
