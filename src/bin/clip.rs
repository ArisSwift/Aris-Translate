// Reads what is selected right now, with no prompt and no focus grab.
// KWin exposes ext-data-control, so the primary selection is readable at rest.

use std::io::Read;
use std::os::fd::AsFd;

use wayland_client::{
    delegate_noop, event_created_child,
    globals::{registry_queue_init, GlobalListContents},
    protocol::{wl_registry, wl_seat},
    Connection, Dispatch, QueueHandle,
};
use wayland_protocols::ext::data_control::v1::client::{
    ext_data_control_device_v1, ext_data_control_manager_v1, ext_data_control_offer_v1,
};

#[derive(Default)]
struct S {
    offers: Vec<(ext_data_control_offer_v1::ExtDataControlOfferV1, Vec<String>)>,
    primary: Option<ext_data_control_offer_v1::ExtDataControlOfferV1>,
    clip: Option<ext_data_control_offer_v1::ExtDataControlOfferV1>,
    done: bool,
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
            ext_data_control_device_v1::Event::PrimarySelection { id } => {
                state.primary = id;
                state.done = true;
            }
            ext_data_control_device_v1::Event::Selection { id } => {
                state.clip = id;
            }
            ext_data_control_device_v1::Event::Finished => {
                state.done = true;
            }
            _ => {}
        }
    }

    event_created_child!(S, ext_data_control_device_v1::ExtDataControlDeviceV1, [
        ext_data_control_device_v1::EVT_DATA_OFFER_OPCODE => (ext_data_control_offer_v1::ExtDataControlOfferV1, ()),
    ]);
}

impl Dispatch<ext_data_control_offer_v1::ExtDataControlOfferV1, ()> for S {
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

delegate_noop!(S: ignore ext_data_control_manager_v1::ExtDataControlManagerV1);
delegate_noop!(S: ignore wl_seat::WlSeat);

fn read_offer(
    conn: &Connection,
    offer: &ext_data_control_offer_v1::ExtDataControlOfferV1,
    mimes: &[String],
) -> Option<String> {
    let mime = mimes.iter().find(|m| m.as_str() == "text/plain;charset=utf-8")
        .or_else(|| mimes.iter().find(|m| m.as_str() == "UTF8_STRING"))
        .or_else(|| mimes.iter().find(|m| m.as_str() == "text/plain"))?;

    let (mut rx, tx) = os_pipe::pipe().ok()?;
    offer.receive(mime.clone(), tx.as_fd());
    conn.flush().ok()?;
    drop(tx);
    let mut out = String::new();
    rx.read_to_string(&mut out).ok()?;
    Some(out)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let conn = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<S>(&conn)?;
    let qh = queue.handle();

    let manager = globals.bind::<ext_data_control_manager_v1::ExtDataControlManagerV1, _, _>(&qh, 1..=1, ())?;
    let seat = globals.bind::<wl_seat::WlSeat, _, _>(&qh, 1..=9, ())?;

    let _device = manager.get_data_device(&seat, &qh, ());

    let mut s = S::default();
    for _ in 0..3 {
        queue.roundtrip(&mut s)?;
        if s.done && !s.offers.is_empty() {
            break;
        }
    }

    for (label, offer) in [("primary", &s.primary), ("clipboard", &s.clip)] {
        let Some(offer) = offer else {
            println!("{label}: none");
            continue;
        };
        let mimes = s
            .offers
            .iter()
            .find(|(o, _)| o == offer)
            .map(|(_, m)| m.clone())
            .unwrap_or_default();
        let text = read_offer(&conn, offer, &mimes);
        println!("{label}: mimes={mimes:?}");
        println!("{label}: {:?}", text.map(|t| t.chars().take(120).collect::<String>()));
    }

    Ok(())
}
