// The panel on screen: a Wayland layer-shell surface in the "overlay" layer,
// which is what lets it sit above a normal window and above a fullscreen one.
//
// A surface is created fresh for each showing, at exactly the height its own
// text needs. That avoids the whole resize dance, and it is why KWin never gets
// an empty commit it can render as nothing.

use std::os::fd::AsFd;

use cosmic_text::{FontSystem, SwashCache};
use memmap2::MmapMut;
use wayland_client::{
    backend::ReadEventsGuard, delegate_noop,
    globals::{registry_queue_init, GlobalListContents},
    protocol::{wl_buffer, wl_compositor, wl_region, wl_registry, wl_shm, wl_shm_pool, wl_surface},
    Connection, Dispatch, EventQueue, QueueHandle,
};
use wayland_protocols_wlr::layer_shell::v1::client::{
    zwlr_layer_shell_v1::{self, Layer},
    zwlr_layer_surface_v1::{self, Anchor, KeyboardInteractivity},
};

use crate::paint::{self, Panel};
use crate::theme::Theme;

pub struct Content {
    pub translated: String,
    pub source: String,
    pub chip: String,
    pub theme: Theme,
}

struct Live {
    surface: wl_surface::WlSurface,
    layer_surface: zwlr_layer_surface_v1::ZwlrLayerSurfaceV1,
    buffer: Option<wl_buffer::WlBuffer>,
    /// Keeps the pixels alive for as long as the compositor may read them.
    map: Option<MmapMut>,
    size: (u32, u32),
    drawn: bool,
}

pub struct Shared {
    compositor: wl_compositor::WlCompositor,
    shm: wl_shm::WlShm,
    layer_shell: zwlr_layer_shell_v1::ZwlrLayerShellV1,
    fonts: FontSystem,
    cache: SwashCache,
    content: Content,
    live: Option<Live>,
}

impl Shared {
    /// Height the current content needs, measured before any surface exists.
    fn needed_height(&mut self) -> u32 {
        let content = Content {
            translated: self.content.translated.clone(),
            source: self.content.source.clone(),
            chip: self.content.chip.clone(),
            theme: self.content.theme,
        };
        let panel = Panel {
            translated: &content.translated,
            source: &content.source,
            chip: &content.chip,
            theme: content.theme,
        };
        panel.height(&mut self.fonts)
    }

    fn draw(&mut self, qh: &QueueHandle<Self>) {
        let Some(mut live) = self.live.take() else {
            return;
        };
        let (w, h) = live.size;

        let content = Content {
            translated: self.content.translated.clone(),
            source: self.content.source.clone(),
            chip: self.content.chip.clone(),
            theme: self.content.theme,
        };
        let panel = Panel {
            translated: &content.translated,
            source: &content.source,
            chip: &content.chip,
            theme: content.theme,
        };
        let rgba = panel.render(&mut self.fonts, &mut self.cache, w, h);
        let shm_px = paint::to_shm(&rgba);

        let stride = (w * 4) as usize;
        let bytes = stride * h as usize;
        let Some((file, mut map)) = shm_file(bytes) else {
            self.live = Some(live);
            return;
        };
        map[..].copy_from_slice(&shm_px);

        let pool = self.shm.create_pool(file.as_fd(), bytes as i32, qh, ());
        let buffer = pool.create_buffer(
            0,
            w as i32,
            h as i32,
            stride as i32,
            wl_shm::Format::Argb8888,
            qh,
            (),
        );
        pool.destroy();

        live.surface.attach(Some(&buffer), 0, 0);
        live.surface.damage(0, 0, w as i32, h as i32);
        live.surface.commit();

        if let Some(old) = live.buffer.replace(buffer) {
            old.destroy();
        }
        live.map = Some(map);
        live.drawn = true;
        self.live = Some(live);
    }
}

fn shm_file(size: usize) -> Option<(std::fs::File, MmapMut)> {
    let path = format!("/dev/shm/aris-panel-{}", std::process::id());
    let _ = std::fs::remove_file(&path);
    let f = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&path)
        .ok()?;
    f.set_len(size as u64).ok()?;
    let _ = std::fs::remove_file(&path);
    let map = unsafe { MmapMut::map_mut(&f) }.ok()?;
    Some((f, map))
}

pub struct Overlay {
    conn: Connection,
    queue: EventQueue<Shared>,
    shared: Shared,
}

impl Overlay {
    pub fn new() -> Result<Self, Box<dyn std::error::Error>> {
        let conn = Connection::connect_to_env()?;
        let (globals, mut queue) = registry_queue_init::<Shared>(&conn)?;
        let qh = queue.handle();

        let compositor = globals.bind::<wl_compositor::WlCompositor, _, _>(&qh, 4..=6, ())?;
        let shm = globals.bind::<wl_shm::WlShm, _, _>(&qh, 1..=1, ())?;
        let layer_shell = globals.bind::<zwlr_layer_shell_v1::ZwlrLayerShellV1, _, _>(&qh, 1..=4, ())?;

        let mut shared = Shared {
            compositor,
            shm,
            layer_shell,
            fonts: FontSystem::new(),
            cache: SwashCache::new(),
            content: Content {
                translated: String::new(),
                source: String::new(),
                chip: "EN".to_string(),
                theme: crate::theme::dark(),
            },
            live: None,
        };
        queue.roundtrip(&mut shared)?;

        Ok(Self { conn, queue, shared })
    }

    /// Puts the panel up, sized to fit this content.
    pub fn show(&mut self, content: Content) {
        self.shared.content = content;
        self.hide();

        let qh = self.queue.handle().clone();
        let height = self.shared.needed_height();
        let (w, h) = (paint::WIDTH, height.clamp(48, 560));

        let surface = self.shared.compositor.create_surface(&qh, ());
        let layer_surface = self.shared.layer_shell.get_layer_surface(
            &surface,
            None,
            Layer::Overlay,
            "aris-translate".to_string(),
            &qh,
            (),
        );

        layer_surface.set_size(w, h);
        layer_surface.set_anchor(Anchor::Top | Anchor::Left);
        layer_surface.set_margin(60, 0, 0, 60);
        layer_surface.set_exclusive_zone(0);
        layer_surface.set_keyboard_interactivity(KeyboardInteractivity::None);

        let region = self.shared.compositor.create_region(&qh, ());
        surface.set_input_region(Some(&region));
        region.destroy();

        // Without this first commit KWin never sends a configure, and a layer
        // surface that never gets one never becomes visible.
        surface.commit();

        self.shared.live = Some(Live {
            surface,
            layer_surface,
            buffer: None,
            map: None,
            size: (w, h),
            drawn: false,
        });

        // The compositor answers with a configure, and only then is a buffer
        // accepted; `dispatch` handles that.
        let _ = self.conn.flush();
    }

    pub fn hide(&mut self) {
        if let Some(live) = self.shared.live.take() {
            live.surface.attach(None, 0, 0);
            live.surface.commit();
            live.layer_surface.destroy();
            live.surface.destroy();
            if let Some(buffer) = live.buffer {
                buffer.destroy();
            }
        }
        let _ = self.conn.flush();
    }

    pub fn is_visible(&self) -> bool {
        self.shared.live.as_ref().is_some_and(|l| l.drawn)
    }

    pub fn dispatch(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        self.queue.dispatch_pending(&mut self.shared)?;
        self.conn.flush()?;
        Ok(())
    }

    pub fn guard(&self) -> Option<ReadEventsGuard> {
        self.conn.prepare_read()
    }

    pub fn read(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        if let Some(g) = self.conn.prepare_read() {
            let _ = g.read();
        }
        self.dispatch()
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Shared {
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

impl Dispatch<zwlr_layer_surface_v1::ZwlrLayerSurfaceV1, ()> for Shared {
    fn event(
        state: &mut Self,
        proxy: &zwlr_layer_surface_v1::ZwlrLayerSurfaceV1,
        event: zwlr_layer_surface_v1::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_layer_surface_v1::Event::Configure { serial, .. } => {
                proxy.ack_configure(serial);
                state.draw(qh);
            }
            zwlr_layer_surface_v1::Event::Closed => {
                state.live = None;
            }
            _ => {}
        }
    }
}

delegate_noop!(Shared: ignore wl_compositor::WlCompositor);
delegate_noop!(Shared: ignore wl_surface::WlSurface);
delegate_noop!(Shared: ignore wl_shm::WlShm);
delegate_noop!(Shared: ignore wl_shm_pool::WlShmPool);
delegate_noop!(Shared: ignore wl_buffer::WlBuffer);
delegate_noop!(Shared: ignore wl_region::WlRegion);
delegate_noop!(Shared: ignore zwlr_layer_shell_v1::ZwlrLayerShellV1);
