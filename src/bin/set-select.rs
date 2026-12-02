// test helper: puts text into the primary selection (and the clipboard) so the
// app can be exercised without a human selecting anything. Stays alive to serve
// the selection until killed, like wl-copy does.

use std::io::Write;

use wayland_client::{
    delegate_noop, event_created_child,
    globals::{registry_queue_init, GlobalListContents},
    protocol::{wl_registry, wl_seat},
    Connection, Dispatch, QueueHandle,
};
use wayland_protocols::ext::data_control::v1::client::{
    ext_data_control_device_v1, ext_data_control_manager_v1, ext_data_control_offer_v1,
    ext_data_control_source_v1,
};

struct S {
    text: String,
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for S {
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

impl Dispatch<ext_data_control_device_v1::ExtDataControlDeviceV1, ()> for S {
    fn event(
        _: &mut Self,
        _: &ext_data_control_device_v1::ExtDataControlDeviceV1,
        _: ext_data_control_device_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }

    event_created_child!(S, ext_data_control_device_v1::ExtDataControlDeviceV1, [
        ext_data_control_device_v1::EVT_DATA_OFFER_OPCODE => (ext_data_control_offer_v1::ExtDataControlOfferV1, ()),
    ]);
}

impl Dispatch<ext_data_control_source_v1::ExtDataControlSourceV1, ()> for S {
    fn event(
        state: &mut Self,
        _: &ext_data_control_source_v1::ExtDataControlSourceV1,
        event: ext_data_control_source_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ext_data_control_source_v1::Event::Send { fd, .. } = event {
            let mut f = std::fs::File::from(fd);
            let _ = f.write_all(state.text.as_bytes());
        }
    }
}

delegate_noop!(S: ignore ext_data_control_manager_v1::ExtDataControlManagerV1);
delegate_noop!(S: ignore wl_seat::WlSeat);
delegate_noop!(S: ignore ext_data_control_offer_v1::ExtDataControlOfferV1);

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let text = std::env::args().skip(1).collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        eprintln!("usage: set-select <text>");
        std::process::exit(2);
    }

    let conn = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<S>(&conn)?;
    let qh = queue.handle();

    let manager = globals
        .bind::<ext_data_control_manager_v1::ExtDataControlManagerV1, _, _>(&qh, 1..=1, ())?;
    let seat = globals.bind::<wl_seat::WlSeat, _, _>(&qh, 1..=9, ())?;
    let device = manager.get_data_device(&seat, &qh, ());
    // One source per selection: a source may only be used once.
    let primary = manager.create_data_source(&qh, ());
    let clip = manager.create_data_source(&qh, ());
    for source in [&primary, &clip] {
        source.offer("text/plain;charset=utf-8".to_string());
        source.offer("text/plain".to_string());
    }
    device.set_primary_selection(Some(&primary));
    device.set_selection(Some(&clip));

    let mut s = S { text };
    let _ = conn.flush();
    println!("holding selection for {} chars", s.text.chars().count());
    // Serve sends for as long as we are alive.
    loop {
        queue.blocking_dispatch(&mut s)?;
    }
}
