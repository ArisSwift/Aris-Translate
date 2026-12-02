// aris-translate: reads what he highlighted, translates it, puts it on screen.
//
// Run with no arguments to start it, `trigger` to ask a running copy to look
// again, and `--pair en_zh` to turn it around.

use std::os::fd::AsRawFd;
use std::time::{Duration, Instant};

use aris_translate::clipboard::Clipboard;
use aris_translate::engine::Engine;
use aris_translate::lang::direction;
use aris_translate::project_root;
use aris_translate::overlay::{Content, Overlay};
use aris_translate::selection;
use aris_translate::theme;
use aris_translate::trigger::{self, Server};

/// How long the panel stays before it gets out of the way.
const HOLD: Duration = Duration::from_secs(12);
/// Long selections get shortened, or the panel would cover the screen.
const SOURCE_LIMIT: usize = 320;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();

    if args.iter().any(|a| a == "trigger") {
        // A shortcut with nothing behind it does nothing at all, which reads as
        // a broken key. Start the daemon and wait for it instead.
        aris_translate::launch::ensure_daemon()?;
        trigger::poke()?;
        return Ok(());
    }

    if args.iter().any(|a| a == "window") {
        return match aris_translate::launch::window() {
            Ok(()) => Ok(()),
            Err(why) => Err(why.into()),
        };
    }

    // No --pair means both ways, decided by whatever the text actually is.
    let forced = flag(&args, "--pair");

    run(forced)
}

fn flag(args: &[String], name: &str) -> Option<String> {
    let i = args.iter().position(|a| a == name)?;
    args.get(i + 1).cloned()
}

fn run(forced: Option<String>) -> Result<(), Box<dyn std::error::Error>> {
    let server = match Server::bind() {
        Ok(server) => server,
        Err(why) if why.kind() == std::io::ErrorKind::AddrInUse => {
            eprintln!("already running, in the tray");
            return Ok(());
        }
        Err(why) => return Err(why.into()),
    };
    let mut overlay = Overlay::new()?;
    let theme = system_theme();

    let python = std::env::var("ARIS_PYTHON")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| project_root().join(".venv/bin/python"));
    let service = std::env::var("ARIS_SERVICE")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| project_root().join("tools/translate_service.py"));
    let mut engine = Engine::spawn(
        &python.to_string_lossy(),
        &service.to_string_lossy(),
    )?;

    // The clipboard holder has to be up before the first translation, or the
    // text it puts there would go nowhere.
    let board = Clipboard::start();

    match aris_translate::tray::start() {
        Ok(_icon) => eprintln!("tray icon up"),
        // Not fatal: the socket still works, so the hotkey still works.
        Err(why) => eprintln!("no tray icon: {why}"),
    }

    eprintln!(
        "ready: {} -> {}",
        trigger::socket_path().display(),
        forced.as_deref().unwrap_or("both ways")
    );
    let mut hide_at: Option<Instant> = None;

    loop {
        overlay.dispatch()?;

        let timeout = match hide_at {
            Some(t) => {
                let now = Instant::now();
                if now >= t {
                    overlay.hide();
                    hide_at = None;
                    continue;
                }
                (t - now).as_millis().min(i32::MAX as u128) as i32
            }
            None => -1,
        };

        // The read guard has to exist before polling, or the compositor's
        // events can be missed between the check and the sleep.
        let guard = overlay.guard();
        let wl_fd = guard
            .as_ref()
            .map(|g| g.connection_fd().as_raw_fd())
            .unwrap_or(-1);
        let sock_fd = server.fd().as_raw_fd();

        let mut fds = [
            libc::pollfd { fd: wl_fd, events: libc::POLLIN, revents: 0 },
            libc::pollfd { fd: sock_fd, events: libc::POLLIN, revents: 0 },
        ];
        let ready = unsafe { libc::poll(fds.as_mut_ptr(), 2, timeout) };
        let wayland_ready = wl_fd >= 0 && fds[0].revents != 0;
        let sock_ready = fds[1].revents != 0;
        drop(guard);

        if wayland_ready {
            overlay.read()?;
        }
        if ready > 0 && sock_ready && server.accept() {
            translate_now(
                &mut overlay,
                &mut engine,
                forced.as_deref(),
                theme,
                board.as_ref(),
            );
            hide_at = Some(Instant::now() + HOLD);
        }
    }
}

fn translate_now(
    overlay: &mut Overlay,
    engine: &mut Engine,
    forced: Option<&str>,
    theme: theme::Theme,
    board: Option<&Clipboard>,
) {
    let Some(raw) = selection::selected_text() else {
        eprintln!("nothing selected");
        return;
    };
    let text = raw.trim();
    if text.is_empty() {
        return;
    }

    let (pair, chip) = direction(text, forced);
    let started = Instant::now();
    let Some(translated) = engine.translate(pair, text) else {
        eprintln!("engine gave no answer");
        return;
    };
    eprintln!(
        "{pair}: {} chars in {} ms",
        text.chars().count(),
        started.elapsed().as_millis()
    );
    if translated.trim().is_empty() {
        return;
    }

    // The panel is for reading; the clipboard is for pasting, so the hotkey
    // leaves the translation ready under Ctrl+V as well.
    if let Some(board) = board {
        board.put(&translated);
    }

    overlay.show(Content {
        translated,
        source: shorten(text, SOURCE_LIMIT),
        chip: chip.to_string(),
        theme,
    });
}

/// Which way round to translate, from the text itself.
///
/// Anything mostly Chinese goes to English; anything else goes to Chinese.
/// `--pair` overrides it when a direction is forced.
fn shorten(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_string();
    }
    let mut out: String = text.chars().take(limit).collect();
    out.push('…');
    out
}

/// Light or dark, following the desktop.
///
/// Read through the settings portal, which is the only supported way to ask.
/// `ARIS_THEME=light|dark` overrides it.
fn system_theme() -> theme::Theme {
    if theme::system_is_light() {
        theme::light()
    } else {
        theme::dark()
    }
}
