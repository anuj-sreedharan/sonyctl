//! Bridge between the tokio worker runtime (D-Bus, snapshots) and the GTK
//! main loop. The current pattern is:
//!
//! - Snapshots live in a `tokio::sync::watch::Receiver`. Cloning it is cheap.
//! - We poll that receiver from the GTK side via `glib::timeout_add_local`
//!   on a short interval. `watch::Receiver::has_changed` is non-blocking;
//!   when it returns true we read once and update the UI.
//! - For one-shot commands (Connect, Disconnect, set-profile) we use the
//!   `Control` helper in `main.rs`, which spawns the async call onto the
//!   tokio runtime and ignores the result (errors are logged, the next
//!   snapshot reflects the new state).
//!
//! A more elegant alternative is `glib::MainContext::spawn_local` on async
//! futures, but it requires zbus to share a glib executor. We avoid that
//! dependency until we need it.

use std::time::Duration;

use tokio::sync::watch;

/// Hook a `watch::Receiver` into the GTK main loop. The closure fires once
/// synchronously on entry, then on each receiver change at most once per
/// `interval`.
pub fn pump<T, F>(mut rx: watch::Receiver<T>, interval: Duration, mut on_change: F)
where
    T: 'static,
    F: 'static + FnMut(&T),
{
    on_change(&rx.borrow_and_update());

    glib::timeout_add_local(interval, move || {
        if rx.has_changed().unwrap_or(false) {
            on_change(&rx.borrow_and_update());
        }
        glib::ControlFlow::Continue
    });
}
