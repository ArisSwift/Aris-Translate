// Putting the translation on the clipboard, and keeping it there.
//
// On Wayland the clipboard belongs to whoever set it: the moment that program
// stops answering, the text is gone. So one connection stays open for the life
// of the app, holding the last translation and handing it to anything that
// asks to paste.

use std::io::Write;
use std::os::fd::{AsRawFd, OwnedFd};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

use wayland_client::{
    delegate_noop, event_created_child,
    globals::{registry_queue_init, GlobalListContents},
    protocol::{wl_registry, wl_seat},
    Connection, Dispatch, Proxy, QueueHandle,
};
use wayland_protocols::ext::data_control::v1::client::{
    ext_data_control_device_v1, ext_data_control_manager_v1, ext_data_control_offer_v1,
    ext_data_control_source_v1,
};

/// The types we are willing to hand out, best first.
const TYPES: [&str; 3] = ["text/plain;charset=utf-8", "text/plain", "UTF8_STRING"];

/// Which of the two selections the text goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Where {
    Clipboard,
    Primary,
}

#[derive(Default)]
struct Board {
    text: String,
    source: Option<ext_data_control_source_v1::ExtDataControlSourceV1>,
}

impl Board {
    /// Puts `text` on the clipboard. The source that was there before is left
    /// to the compositor, which cancels and drops it.
    fn put(
        &mut self,
        manager: &ext_data_control_manager_v1::ExtDataControlManagerV1,
        device: &ext_data_control_device_v1::ExtDataControlDeviceV1,
        qh: &QueueHandle<Self>,
        text: String,
        to: Where,
    ) {
        if text.is_empty() {
            return;
        }
        self.text = text;

        let source = manager.create_data_source(qh, ());
        for kind in TYPES {
            source.offer(kind.to_string());
        }
        match to {
            Where::Clipboard => device.set_selection(Some(&source)),
            Where::Primary => device.set_primary_selection(Some(&source)),
        }
        self.source = Some(source);
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Board {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ext_data_control_device_v1::ExtDataControlDeviceV1, ()> for Board {
    fn event(
        _: &mut Self,
        _: &ext_data_control_device_v1::ExtDataControlDeviceV1,
        _: ext_data_control_device_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        // Nothing here needs the clipboard's own offers; we only set it.
    }

    event_created_child!(Board, ext_data_control_device_v1::ExtDataControlDeviceV1, [
        ext_data_control_device_v1::EVT_DATA_OFFER_OPCODE => (ext_data_control_offer_v1::ExtDataControlOfferV1, ()),
    ]);
}

impl Dispatch<ext_data_control_source_v1::ExtDataControlSourceV1, ()> for Board {
    fn event(
        state: &mut Self,
        proxy: &ext_data_control_source_v1::ExtDataControlSourceV1,
        event: ext_data_control_source_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            ext_data_control_source_v1::Event::Send { mime_type, fd } => {
                if TYPES.contains(&mime_type.as_str()) {
                    write_text(fd, &state.text);
                }
            }
            ext_data_control_source_v1::Event::Cancelled => {
                proxy.destroy();
                if state.source.as_ref().is_some_and(|s| s.id() == proxy.id()) {
                    state.source = None;
                }
            }
            _ => {}
        }
    }
}

fn write_text(fd: OwnedFd, text: &str) {
    let mut file = std::fs::File::from(fd);
    let _ = file.write_all(text.as_bytes());
    let _ = file.flush();
}

delegate_noop!(Board: ignore ext_data_control_manager_v1::ExtDataControlManagerV1);
delegate_noop!(Board: ignore ext_data_control_offer_v1::ExtDataControlOfferV1);
delegate_noop!(Board: ignore wl_seat::WlSeat);

/// The handle the rest of the app holds.
pub struct Clipboard {
    tx: Sender<String>,
    to: Where,
}

impl Clipboard {
    /// Starts the holder. `None` when there is no Wayland to talk to, which is
    /// worth knowing but not worth stopping for.
    pub fn start() -> Option<Clipboard> {
        Clipboard::start_at(Where::Clipboard)
    }

    /// A holder for the other selection, which is what a test needs to stand
    /// in for a highlighted piece of text.
    pub fn start_at(to: Where) -> Option<Clipboard> {
        let (tx, rx) = channel();
        let (ready_tx, ready_rx) = channel();

        std::thread::Builder::new()
            .name("clipboard".into())
            .spawn(move || serve(rx, ready_tx, to))
            .ok()?;

        match ready_rx.recv_timeout(Duration::from_secs(3)) {
            Ok(true) => Some(Clipboard { tx, to }),
            _ => None,
        }
    }

    /// Puts the translation where a paste will find it.
    pub fn put(&self, text: &str) {
        let _ = self.tx.send(text.to_string());
    }

    /// Which selection this holder feeds.
    pub fn feeds(&self) -> Where {
        self.to
    }
}

fn serve(rx: Receiver<String>, ready: Sender<bool>, to: Where) {
    let Ok(conn) = Connection::connect_to_env() else {
        let _ = ready.send(false);
        return;
    };
    let Ok((globals, mut queue)) = registry_queue_init::<Board>(&conn) else {
        let _ = ready.send(false);
        return;
    };
    let qh = queue.handle();

    let Ok(manager) =
        globals.bind::<ext_data_control_manager_v1::ExtDataControlManagerV1, _, _>(&qh, 1..=1, ())
    else {
        let _ = ready.send(false);
        return;
    };
    let Ok(seat) = globals.bind::<wl_seat::WlSeat, _, _>(&qh, 1..=9, ()) else {
        let _ = ready.send(false);
        return;
    };

    let device = manager.get_data_device(&seat, &qh, ());
    let mut board = Board::default();
    let _ = ready.send(true);

    loop {
        // Waiting here rather than on the socket alone: both a new translation
        // and a paste request have to wake this thread.
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(text) => board.put(&manager, &device, &qh, text, to),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }

        let _ = queue.dispatch_pending(&mut board);
        let _ = conn.flush();

        // Read whatever is waiting, but never block: the loop has to come back
        // round to the channel in case a new translation arrives.
        if let Some(guard) = conn.prepare_read() {
            let backend = conn.backend();
            let fd = backend.poll_fd();
            let mut pfd = libc::pollfd {
                fd: fd.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            let ready = unsafe { libc::poll(&mut pfd, 1, 0) } > 0;
            if ready {
                let _ = guard.read();
            } else {
                // Dropping the guard gives up the read without blocking.
                drop(guard);
            }
        }
        let _ = queue.dispatch_pending(&mut board);
    }
}
