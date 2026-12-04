//! Reconnecting as soon as the network comes back.
//!
//! whatsapp-rust retries a lost connection with a Fibonacci backoff that
//! grows to 15 minutes, so after a long outage the next attempt can be far
//! away when the network returns. The desktop knows when it does: GIO's
//! network monitor (the network portal inside Flatpak) reports it, and the
//! window then asks every linked account to reconnect at once.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use gtk::gio;
use gtk::gio::prelude::*;
use gtk4 as gtk;
use relm4::ComponentSender;

use super::{Input, NativeApplication};

/// Changes arrive in bursts while an interface comes up; act once it settles.
const SETTLE: Duration = Duration::from_secs(2);

pub(super) fn watch(sender: ComponentSender<NativeApplication>) {
    let monitor = gio::NetworkMonitor::default();
    // Inside Flatpak the network portal often answers "offline" until its
    // first report arrives, so an offline start is unknown rather than a
    // real outage: coming online from it only retries dropped accounts.
    let online = Rc::new(Cell::new(is_online(&monitor).then_some(true)));
    let restored = Rc::new(Cell::new(false));
    let pending: Rc<RefCell<Option<gtk::glib::SourceId>>> = Rc::new(RefCell::new(None));
    monitor.connect_network_changed(move |monitor, _| {
        let now = is_online(monitor);
        let was = online.replace(Some(now));
        if !now {
            return;
        }
        if was == Some(false) {
            restored.set(true);
        }
        if let Some(source) = pending.borrow_mut().take() {
            source.remove();
        }
        let sender = sender.clone();
        let restored = Rc::clone(&restored);
        let slot = Rc::clone(&pending);
        let source = gtk::glib::timeout_add_local_once(SETTLE, move || {
            slot.borrow_mut().take();
            sender.input(Input::NetworkChanged {
                restored: restored.replace(false),
            });
        });
        *pending.borrow_mut() = Some(source);
    });
}

/// A default route counts as online. `Limited` is not offline: where
/// NetworkManager's connectivity check cannot reach its server (blocked
/// regions, some VPNs), it reports `Limited` for a working connection.
fn is_online(monitor: &gio::NetworkMonitor) -> bool {
    monitor.is_network_available() && monitor.connectivity() != gio::NetworkConnectivity::Local
}

/// Whether a network change should reconnect an account in `link` state.
/// A restored network revives every linked account, since its socket may be
/// dead without knowing it; any other change only retries a known drop.
pub(super) fn reconnects_on_change(link: &crate::backend::LinkStatus, restored: bool) -> bool {
    use crate::backend::LinkStatus;
    if restored {
        super::accounts::reconnects_after_resume(link)
    } else {
        matches!(link, LinkStatus::Disconnected { .. })
    }
}

#[cfg(test)]
mod tests {
    use super::reconnects_on_change;
    use crate::backend::LinkStatus;

    #[test]
    fn a_restored_network_reconnects_linked_accounts_only() {
        let dropped = LinkStatus::Disconnected {
            reason: "synthetic".into(),
        };
        for link in [
            LinkStatus::Connected,
            LinkStatus::Connecting,
            dropped.clone(),
        ] {
            assert!(reconnects_on_change(&link, true));
        }
        assert!(!reconnects_on_change(&LinkStatus::LoggedOut, true));
        assert!(reconnects_on_change(&dropped, false));
        assert!(!reconnects_on_change(&LinkStatus::Connected, false));
        assert!(!reconnects_on_change(&LinkStatus::Connecting, false));
    }
}
