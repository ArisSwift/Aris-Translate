// Fullscreen stand-in for a game. It exists only so the overlay's stacking
// can be tested without launching anything of Aris's.

use std::os::fd::AsFd;

use memmap2::MmapMut;
use wayland_client::{
    delegate_noop,
    globals::{registry_queue_init, GlobalListContents},
    protocol::{wl_buffer, wl_compositor, wl_registry, wl_shm, wl_shm_pool, wl_surface},
    Connection, Dispatch, QueueHandle,
};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

const W: u32 = 1920;
const H: u32 = 1080;

struct App {
    shm: wl_shm::WlShm,
    surface: wl_surface::WlSurface,
    buffer: Option<wl_buffer::WlBuffer>,
    map: Option<MmapMut>,
}

impl App {
    fn paint(&mut self, qh: &QueueHandle<Self>) {
        let stride = W * 4;
        let size = (stride * H) as usize;
        let file = shm_file(size).expect("shm");
        let mut map = unsafe { MmapMut::map_mut(&file) }.expect("mmap");

        {
            let px = &mut map[..];
            for y in 0..H {
                for x in 0..W {
                    // A flat slate colour plus a soft grid, so it reads as a game.
                    let grid = (x % 120 == 0) || (y % 120 == 0);
                    let c: [u8; 4] = if grid {
                        [30u8, 30, 34, 255]
                    } else {
                        [18u8, 18, 21, 255]
                    };
                    let i = (y * stride + x * 4) as usize;
                    px[i..i + 4].copy_from_slice(&c);
                }
            }
        }

        let pool = self.shm.create_pool(file.as_fd(), size as i32, qh, ());
        let buffer = pool.create_buffer(
            0,
            W as i32,
            H as i32,
            stride as i32,
            wl_shm::Format::Argb8888,
            qh,
            (),
        );
        pool.destroy();

        self.surface.attach(Some(&buffer), 0, 0);
        self.surface.damage(0, 0, W as i32, H as i32);
        self.surface.commit();

        self.buffer = Some(buffer);
        self.map = Some(map);
    }
}

fn shm_file(size: usize) -> std::io::Result<std::fs::File> {
    let path = format!("/dev/shm/aris-fullscreen-{}", std::process::id());
    let _ = std::fs::remove_file(&path);
    let f = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&path)?;
    f.set_len(size as u64)?;
    let _ = std::fs::remove_file(&path);
    Ok(f)
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for App {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        unreachable!();
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for App {
    fn event(
        _: &mut Self,
        proxy: &xdg_wm_base::XdgWmBase,
        event: xdg_wm_base::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            proxy.pong(serial);
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, ()> for App {
    fn event(
        state: &mut Self,
        proxy: &xdg_surface::XdgSurface,
        event: xdg_surface::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            proxy.ack_configure(serial);
            println!("fullscreen configured");
            state.paint(qh);
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for App {
    fn event(
        _: &mut Self,
        _: &xdg_toplevel::XdgToplevel,
        event: xdg_toplevel::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_toplevel::Event::Close = event {
            std::process::exit(0);
        }
    }
}

delegate_noop!(App: ignore wl_compositor::WlCompositor);
delegate_noop!(App: ignore wl_surface::WlSurface);
delegate_noop!(App: ignore wl_shm::WlShm);
delegate_noop!(App: ignore wl_shm_pool::WlShmPool);
delegate_noop!(App: ignore wl_buffer::WlBuffer);

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let conn = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<App>(&conn)?;
    let qh = queue.handle();

    let compositor = globals.bind::<wl_compositor::WlCompositor, _, _>(&qh, 4..=6, ())?;
    let shm = globals.bind::<wl_shm::WlShm, _, _>(&qh, 1..=1, ())?;
    let wm_base = globals.bind::<xdg_wm_base::XdgWmBase, _, _>(&qh, 1..=6, ())?;

    let surface = compositor.create_surface(&qh, ());
    let xdg = wm_base.get_xdg_surface(&surface, &qh, ());
    let toplevel = xdg.get_toplevel(&qh, ());
    toplevel.set_title("fullscreen test".into());
    toplevel.set_fullscreen(None);

    surface.commit();

    let mut app = App {
        shm,
        surface,
        buffer: None,
        map: None,
    };

    loop {
        queue.blocking_dispatch(&mut app)?;
    }
}
