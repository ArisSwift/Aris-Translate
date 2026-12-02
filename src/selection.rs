// Reading what he has highlighted, without asking and without taking focus.
//
// KWin advertises `ext_data_control_manager_v1`, so the primary selection is
// readable at rest. This is what makes "select, press a key, panel" possible
// for anything that is text rather than pixels.

use std::io::Read;
use std::os::fd::AsFd;
use std::sync::mpsc;
use std::time::Duration;

use wayland_client::{
    delegate_noop, event_created_child,
    globals::{registry_queue_init, GlobalListContents},
    protocol::{wl_registry, wl_seat},
    Connection, Dispatch, QueueHandle,
};
use wayland_protocols::ext::data_control::v1::client::{
    ext_data_control_device_v1, ext_data_control_manager_v1, ext_data_control_offer_v1,
};

/// The types we are willing to read, best first.
const PREFERRED: [&str; 3] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"];

#[derive(Default)]
struct State {
    offers: Vec<(ext_data_control_offer_v1::ExtDataControlOfferV1, Vec<String>)>,
    primary: Option<ext_data_control_offer_v1::ExtDataControlOfferV1>,
    clipboard: Option<ext_data_control_offer_v1::ExtDataControlOfferV1>,
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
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

impl Dispatch<ext_data_control_device_v1::ExtDataControlDeviceV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &ext_data_control_device_v1::ExtDataControlDeviceV1,
        event: ext_data_control_device_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            ext_data_control_device_v1::Event::DataOffer { id } => {
                state.offers.push((id, Vec::new()));
            }
            ext_data_control_device_v1::Event::PrimarySelection { id } => state.primary = id,
            ext_data_control_device_v1::Event::Selection { id } => state.clipboard = id,
            _ => {}
        }
    }

    event_created_child!(State, ext_data_control_device_v1::ExtDataControlDeviceV1, [
        ext_data_control_device_v1::EVT_DATA_OFFER_OPCODE => (ext_data_control_offer_v1::ExtDataControlOfferV1, ()),
    ]);
}

impl Dispatch<ext_data_control_offer_v1::ExtDataControlOfferV1, ()> for State {
    fn event(
        state: &mut Self,
        proxy: &ext_data_control_offer_v1::ExtDataControlOfferV1,
        event: ext_data_control_offer_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ext_data_control_offer_v1::Event::Offer { mime_type } = event {
            for (offer, mimes) in state.offers.iter_mut() {
                if offer == proxy {
                    mimes.push(mime_type.clone());
                }
            }
        }
    }
}

delegate_noop!(State: ignore ext_data_control_manager_v1::ExtDataControlManagerV1);
delegate_noop!(State: ignore wl_seat::WlSeat);

fn read_offer(
    conn: &Connection,
    offer: &ext_data_control_offer_v1::ExtDataControlOfferV1,
    mimes: &[String],
) -> Option<String> {
    let mime = PREFERRED
        .iter()
        .find(|want| mimes.iter().any(|m| m == *want))?;

    let (mut rx, tx) = os_pipe::pipe().ok()?;
    offer.receive(mime.to_string(), tx.as_fd());
    conn.flush().ok()?;
    drop(tx);

    let mut out = String::new();
    rx.read_to_string(&mut out).ok()?;
    let trimmed = out.trim_end_matches(['\n', '\r', '\0']);
    (!trimmed.trim().is_empty()).then(|| trimmed.to_string())
}

/// Reads one of the two selections. `prefer_primary` picks what is highlighted
/// first and falls back to the clipboard; otherwise it is the clipboard alone.
fn read_selection(prefer_primary: bool) -> Option<String> {
    let conn = Connection::connect_to_env().ok()?;
    let (globals, mut queue) = registry_queue_init::<State>(&conn).ok()?;
    let qh = queue.handle();

    let manager = globals
        .bind::<ext_data_control_manager_v1::ExtDataControlManagerV1, _, _>(&qh, 1..=1, ())
        .ok()?;
    let seat = globals.bind::<wl_seat::WlSeat, _, _>(&qh, 1..=9, ()).ok()?;
    let _device = manager.get_data_device(&seat, &qh, ());

    let mut state = State::default();
    for _ in 0..4 {
        queue.roundtrip(&mut state).ok()?;
        if state.primary.is_some() || state.clipboard.is_some() {
            break;
        }
    }

    let offer = if prefer_primary {
        state.primary.clone().or(state.clipboard.clone())
    } else {
        state.clipboard.clone()
    }?;
    let mimes = state
        .offers
        .iter()
        .find(|(o, _)| *o == offer)
        .map(|(_, m)| m.clone())
        .unwrap_or_default();
    read_offer(&conn, &offer, &mimes)
}

/// Whatever is highlighted right now, falling back to the clipboard.
///
/// Runs off-thread so a misbehaving source app cannot hang the panel; a
/// selection read that takes longer than [`TIMEOUT`] is treated as nothing.
pub fn selected_text() -> Option<String> {
    read_with_timeout(true)
}

/// Only the clipboard, ignoring what is highlighted.
pub fn clipboard_text() -> Option<String> {
    read_with_timeout(false)
}

fn read_with_timeout(prefer_primary: bool) -> Option<String> {
    const TIMEOUT: Duration = Duration::from_millis(800);
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(read_selection(prefer_primary));
    });
    rx.recv_timeout(TIMEOUT).ok().flatten()
}
