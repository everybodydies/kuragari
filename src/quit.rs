//! The closing steps: the last report to the server, saves that still wait.
//! They run once, however the app ends.
//!
//! Usually that is when the event loop returns. On macOS it doesn't for ⌘Q,
//! the Dock's Quit and logging out: they end the process from inside the loop,
//! and only a notification comes before that.

use std::cell::RefCell;

type Steps = Box<dyn FnOnce()>;

thread_local! {
    static STEPS: RefCell<Option<Steps>> = const { RefCell::new(None) };
}

/// Keeps the closing steps for [`close`]. Call it on the UI thread, before the
/// event loop starts.
pub fn prepare(steps: impl FnOnce() + 'static) {
    STEPS.set(Some(Box::new(steps)));
    #[cfg(target_os = "macos")]
    mac::watch();
}

/// Runs the closing steps, unless they already ran.
pub fn close() {
    // Taken out first, so a step that ends up here again finds nothing.
    if let Some(steps) = STEPS.take() {
        steps();
    }
}

/// Makes a window hidden just now go from the screen. macOS would wait until
/// the event is dealt with, and the closing steps run inside of one.
pub fn show_hidden() {
    #[cfg(target_os = "macos")]
    mac::flush();
}

#[cfg(target_os = "macos")]
mod mac {
    use std::ptr::NonNull;

    use block2::RcBlock;
    use objc2_app_kit::NSApplicationWillTerminateNotification;
    use objc2_foundation::{NSNotification, NSNotificationCenter};

    pub fn flush() {
        // SAFETY: takes nothing and returns nothing, and AppKit brings the class.
        unsafe {
            let _: () = objc2::msg_send![objc2::class!(CATransaction), flush];
        }
    }

    pub fn watch() {
        let closing = RcBlock::new(|_: NonNull<NSNotification>| super::close());
        // SAFETY: without a queue the block runs where the notification is
        // posted, which for this one is the main thread, so it needn't be
        // sendable. The centre keeps the block for as long as the app runs.
        unsafe {
            NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
                Some(NSApplicationWillTerminateNotification),
                None,
                None,
                &closing,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use super::*;

    #[test]
    fn the_steps_run_once() {
        let ran = Rc::new(Cell::new(0));
        let count = ran.clone();
        STEPS.set(Some(Box::new(move || {
            count.set(count.get() + 1);
            close();
        })));
        close();
        close();
        assert_eq!(ran.get(), 1);
    }
}
