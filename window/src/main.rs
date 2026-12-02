// The main window: put text in, read the translation beside it.
//
// Raven draws it, and the engine is the same sidecar the overlay uses, running
// on its own thread so a translation never freezes the window while it works.

use std::ffi::c_void;
use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Instant;

/// What the strip says when nothing is being said.
const HINT: &str = "translate what is selected";

/// How long the box stays still before it translates itself.
const SETTLE_MS: u64 = 1500;

/// Which of the two looks is on, so the button can offer the other one.
static LIGHT_MODE: AtomicBool = AtomicBool::new(true);

/// When the last keystroke landed, and whether there is one to answer.
static TYPED_AT: AtomicU64 = AtomicU64::new(0);
static TYPED: AtomicBool = AtomicBool::new(false);

use aris_translate::engine::Engine;
use aris_translate::lang;
use aris_translate::project_root;
use aris_translate::theme;
use raven::*;

const XML: &str = r##"
<Window Title="Translator" Width="780" Height="340" MinWidth="640" MinHeight="340" CustomHeader="true" Transparent="true" ClearColor="#00000000">
	<Border Class="shell" Slot.Fill="1">
	<VBox Spacing="0">
		<HeaderBar Buttons="Close" Background="false" WindowDrag="true" Slot.Padding="14,8,10,8">
			<Border Background="#1C6CE8" CornerRadius="7" Slot.VAlign="Center">
				<SizeBox Width="26" Height="26">
					<Label Text="文" TextSize="14" Color="#FFFFFF" TextAlign="Center" Slot.HAlign="Center" Slot.VAlign="Center"/>
				</SizeBox>
			</Border>
			<Label Text="Translator" TextSize="15"/>
			<Spacer Slot.Fill="1"/>
			<Button Name="look" Text="Dark" Style="Flat" OnClicked="look"/>
		</HeaderBar>
		<Border Slot.Padding="10,4,10,0" Slot.Fill="1">
			<TabView Name="tabs" Slot.Fill="1" ActiveTab="0">
				<Border Slot.Title="Translate" Slot.Padding="4,6,4,10">
					<VBox Spacing="0" Slot.Fill="1">
						<Grid Columns="1,auto,1" Rows="1" Spacing="10" Slot.Fill="1">
							<VBox Spacing="7" Slot.Column="0">
								<HBox Spacing="6" Slot.VAlign="Center">
									<ComboBox Name="from" Selected="0" Items="Chinese|English" OnChanged="relabel"/>
									<Spacer Slot.Fill="1"/>
									<Label Name="detected" Class="hint" Text=""/>
								</HBox>
								<Border Class="edit" BorderWidth="1" CornerRadius="8" Slot.Fill="1">
									<TextEditor Name="source" Placeholder="Type or paste what to translate" Wrap="true" TextSize="14"/>
								</Border>
								<HBox Spacing="7" Slot.VAlign="Center">
									<Label Name="count" Class="hint" Text="0 characters"/>
									<Spacer Slot.Fill="1"/>
									<Button Name="replace" Text="Replace" Style="Flat" OnClicked="replace"/>
									<Button Name="translate" Text="Translate" Style="Primary" OnClicked="translate"/>
								</HBox>
							</VBox>

							<VBox Slot.Column="1" Slot.VAlign="Top" Slot.HAlign="Center" Slot.Padding="0,6,0,0">
								<Button Name="swap" Text="⇄" Style="Flat" OnClicked="swap"/>
							</VBox>

							<VBox Spacing="7" Slot.Column="2">
								<HBox Spacing="6" Slot.VAlign="Center">
									<ComboBox Name="to" Selected="1" Items="Chinese|English" OnChanged="relabel"/>
									<Spacer Slot.Fill="1"/>
									<Button Name="copy" Text="Copy" Style="Flat" OnClicked="copy"/>
								</HBox>
								<Border Class="card" BorderWidth="1" CornerRadius="8" Slot.Fill="1">
									<TextEditor Name="target" Placeholder="The translation appears here" Wrap="true" TextSize="14" ReadOnly="true"/>
								</Border>
								<HBox Spacing="7" Slot.VAlign="Center">
									<Label Class="hint" Text="offline model"/>
									<Spacer Slot.Fill="1"/>
									<Label Name="time" Class="hint" Text=""/>
								</HBox>
							</VBox>
						</Grid>
					</VBox>
				</Border>

				<Border Slot.Title="History" Slot.Padding="4,6,4,10">
					<ListView Name="history"/>
				</Border>
			</TabView>
		</Border>
		<Separator/>
		<HBox Spacing="5" Slot.Padding="10,6,14,7" Slot.VAlign="Center">
			<Label Class="kbd" Text="Shift" Slot.Padding="6,1,6,2"/>
			<Label Class="kbd" Text="Alt" Slot.Padding="6,1,6,2"/>
			<Label Class="kbd" Text="T" Slot.Padding="6,1,6,2"/>
			<Label Name="hint" Class="hint" Text="translate what is selected" Slot.Padding="6,0,0,0"/>
			<Spacer Slot.Fill="1"/>
			<Label Name="dir" Class="dir" Text="Chinese to English"/>
		</HBox>
	</VBox>
	</Border>
	<Shortcut Keys="Ctrl+Return" Action="translate"/>
	<Shortcut Keys="Ctrl+R" Action="replace"/>
	<Shortcut Keys="Ctrl+Shift+C" Action="copy"/>
</Window>
"##;

/// What the window asks the engine for.
struct Job {
    pair: &'static str,
    text: String,
}

/// What the engine gives back.
struct Done {
    pair: &'static str,
    source: String,
    text: Result<String, String>,
    ms: u128,
}

/// The widgets the window keeps hold of, by name.
struct Screen {
    window: Rid,
    source: Rid,
    target: Rid,
    status: Rid,
    dir: Rid,
    from: Rid,
    to: Rid,
    history: Rid,
    count: Rid,
    detected: Rid,
    time: Rid,
    look: Rid,
    jobs: Sender<Job>,
    answers: Receiver<Done>,
    /// The last translation, so Replace and Copy know what they are acting on.
    last: Option<(String, String)>,
    /// The text the engine is working on, so typing the same text again is free.
    asked: String,
    /// True from the moment a translation is handed over until it comes back.
    busy: bool,
}

fn main() {
    let selftest = std::env::args().any(|a| a == "--selftest");
    let shot = arg_value("--shot");

    // Claimed before Raven starts, so a second launch leaves at once instead of
    // opening a window of its own.
    let door = if selftest || shot.is_some() { None } else { Door::claim() };

    // Held until Rinit_ex has read it: a temporary would be freed first.
    let app_name = cstr("aris-translate");
    unsafe {
        let mut desc: RInitDesc = std::mem::zeroed();
        desc.backend = if selftest { R_BACKEND_NULL } else { R_BACKEND_VULKAN };
        desc.headless = selftest as i32;
        desc.app_name = app_name.as_ptr();
        // No worker threads of our own: the engine has its own thread already.
        desc.worker_threads = -1;
        if Rinit_ex(&desc) == 0 {
            eprintln!("cannot start Raven");
            std::process::exit(1);
        }
    }



    let light_now = theme::system_is_light();
    LIGHT_MODE.store(light_now, Ordering::Relaxed);
    load_theme(light_now);

    let window = window_from_xml(XML);
    if !selftest {
        unsafe { Rwindow_show(window) };
    }

    let (jobs, job_rx) = channel();
    let (answer_tx, answers) = channel();
    spawn_worker(job_rx, answer_tx);

    let screen = Screen {
        window,
        source: widget_find(window, "source"),
        target: widget_find(window, "target"),
        status: widget_find(window, "hint"),
        dir: widget_find(window, "dir"),
        from: widget_find(window, "from"),
        to: widget_find(window, "to"),
        history: widget_find(window, "history"),
        count: widget_find(window, "count"),
        detected: widget_find(window, "detected"),
        time: widget_find(window, "time"),
        look: widget_find(window, "look"),
        jobs,
        answers,
        last: None,
        asked: String::new(),
        busy: false,
    };

    say_look(screen.look, light_now);
    watch_typing(screen.source, screen.count, screen.detected);
    // The XML's Selected attribute does not take on a combo box, so the two
    // ends are set once the widgets exist.
    set_combo(screen.from, "Chinese");
    set_combo(screen.to, "English");

    let state = std::rc::Rc::new(std::cell::RefCell::new(screen));
    bind_actions(&state);
    state.borrow().relabel();

    if selftest {
        let code = run_selftest(&state);
        unsafe { Rshutdown() };
        std::process::exit(code);
    }

    // A line of text to translate at startup, so the whole path can be seen
    // without a hand on the keyboard.
    if let Ok(text) = std::env::var("ARIS_DEMO") {
        let mut screen = state.borrow_mut();
        set_editor(screen.source, &text);
        screen.start();
    }

    // A picture of the window, taken without anyone having to be in front of it.
    if let Some(path) = shot {
        let code = run_shot(&state, &path);
        unsafe { Rshutdown() };
        std::process::exit(code);
    }

    while unsafe { Rwait_frame(0.05) } != 0 {
        tick(&state);
        if let Some(door) = &door {
            door.answer(state.borrow().window);
        }
    }

    unsafe { Rshutdown() };
}

/// The window's own door. A second launch of the program finds this one and
/// asks it to come forward instead of opening another window.
struct Door {
    listener: UnixListener,
    path: PathBuf,
}

impl Door {
    fn claim() -> Option<Door> {
        let path = aris_translate::window_socket_path();
        match UnixListener::bind(&path) {
            Ok(listener) => {
                let _ = listener.set_nonblocking(true);
                Some(Door { listener, path })
            }
            Err(why) if why.kind() == std::io::ErrorKind::AddrInUse => {
                if let Ok(mut first) = UnixStream::connect(&path) {
                    let _ = first.write_all(b"show\n");
                    std::process::exit(0);
                }
                // Nobody answered: a file left behind by a crash. Take it.
                let _ = std::fs::remove_file(&path);
                UnixListener::bind(&path).ok().map(|listener| {
                    let _ = listener.set_nonblocking(true);
                    Door { listener, path }
                })
            }
            Err(_) => None,
        }
    }

    /// Answers whoever knocked. Wayland will not let a program raise its own
    /// window, so the most this can do is map it and ask the taskbar to flash.
    fn answer(&self, window: Rid) {
        while let Ok((mut door, _)) = self.listener.accept() {
            let mut line = [0u8; 16];
            let _ = door.read(&mut line);
            unsafe {
                Rwindow_show(window);
                Rwindow_request_attention(window, 1);
            }
        }
    }
}

impl Drop for Door {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// One pass of the frame loop: take back what the engine finished, and send
/// the box to it if the typing has settled.
fn tick(state: &std::rc::Rc<std::cell::RefCell<Screen>>) {
    let done = state.borrow().answers.try_recv();
    if let Ok(done) = done {
        state.borrow_mut().apply(done);
    }

    let idle = now_ms().saturating_sub(TYPED_AT.load(Ordering::Relaxed));
    if TYPED.load(Ordering::Relaxed) && !state.borrow().busy && idle >= SETTLE_MS {
        TYPED.store(false, Ordering::Relaxed);
        state.borrow_mut().translate_what_is_there();
    }
}

/// Draws the window, waits for the translation to land, and writes the frame
/// to a TGA file. Runs behind whatever is on the screen, so it can be looked at
/// without taking the screen over.
fn run_shot(state: &std::rc::Rc<std::cell::RefCell<Screen>>, path: &str) -> i32 {
    let deadline = Instant::now() + std::time::Duration::from_secs(25);
    let mut settled = 0;

    while Instant::now() < deadline {
        let done = state.borrow().answers.try_recv();
        if let Ok(done) = done {
            state.borrow_mut().apply(done);
        }
        unsafe { Rdraw_frame() };

        if !state.borrow().target_text().trim().is_empty() {
            settled += 1;
            if settled >= 4 {
                break;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(40));
    }

    unsafe { Rdraw_frame() };
    let (mut width, mut height): (i32, i32) = (0, 0);
    let pixels = unsafe { Rwindow_capture(state.borrow().window, &mut width, &mut height) };
    if pixels.is_null() || width <= 0 || height <= 0 {
        eprintln!("the window gave no picture back");
        return 1;
    }

    let bytes = unsafe { std::slice::from_raw_parts(pixels, (width * height * 4) as usize) };
    let written = write_tga(path, width as u32, height as u32, bytes);
    unsafe { Rpixels_free(pixels) };

    match written {
        Ok(()) => {
            println!("{path}  {width}x{height}");
            0
        }
        Err(why) => {
            eprintln!("{path}: {why}");
            1
        }
    }
}

fn write_tga(path: &str, w: u32, h: u32, rgba: &[u8]) -> std::io::Result<()> {
    let mut out = Vec::with_capacity(18 + rgba.len());
    out.extend_from_slice(&[0, 0, 2, 0, 0, 0, 0, 0]);
    out.extend_from_slice(&[0, 0, 0, 0]);
    out.extend_from_slice(&(w as u16).to_le_bytes());
    out.extend_from_slice(&(h as u16).to_le_bytes());
    out.push(32);
    out.push(0x28);
    for p in rgba.chunks_exact(4) {
        out.extend_from_slice(&[p[2], p[1], p[0], p[3]]);
    }
    std::fs::write(path, out)
}

/// Presses the buttons for real, with no window and no screen.
///
/// Clicks go through Raven's own input path, so this is the same code a hand
/// would reach: translate, wait for the engine, then replace.
fn run_selftest(state: &std::rc::Rc<std::cell::RefCell<Screen>>) -> i32 {
    let window = state.borrow().window;

    let source_text = "这个村子里已经没有人了。";

    // Typed, not set: this goes through the editor's own change callback and
    // the 1.5 s wait, so the path a hand takes is the path being tested.
    if !click(window, "source") {
        eprintln!("FAIL: the source box has no size, so it cannot be typed in");
        return 1;
    }
    unsafe {
        let typed = cstr(source_text);
        Rwindow_inject_text(window, typed.as_ptr());
    }
    println!("box now holds: {:?}", state.borrow().source_text());
    let typed_at = Instant::now();
    let mut typed_got = String::new();
    while typed_at.elapsed() < std::time::Duration::from_secs(20) {
        tick(state);
        typed_got = state.borrow().target_text();
        if !typed_got.trim().is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
        unsafe { Rdraw_frame() };
    }
    let waited = typed_at.elapsed().as_millis();
    println!("typed, no button: -> {typed_got:?} after {waited} ms");
    if typed_got.trim().is_empty() {
        eprintln!("FAIL: typing did not translate by itself");
        return 1;
    }
    if waited < SETTLE_MS as u128 {
        eprintln!("FAIL: it translated before the wait was over");
        return 1;
    }

    // Clear what the typing left, so the button is tested on its own.
    set_editor(state.borrow().source, source_text);
    set_editor(state.borrow().target, "");
    unsafe { Rdraw_frame() };

    if !click(window, "translate") {
        eprintln!("FAIL: the Translate button has no size, so it cannot be pressed");
        return 1;
    }
    if std::env::var("ARIS_DEBUG").is_ok() {
        eprintln!("clicked translate: busy={} asked={:?}", state.borrow().busy, state.borrow().asked);
    }

    let deadline = Instant::now() + std::time::Duration::from_secs(30);
    let mut got = String::new();
    while Instant::now() < deadline {
        tick(state);
        got = state.borrow().target_text();
        if !got.trim().is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
        unsafe { Rdraw_frame() };
    }

    println!("translate: {source_text} -> {got:?}");
    if got.trim().is_empty() {
        eprintln!("FAIL: nothing came back from the engine");
        return 1;
    }
    if got.chars().any(|c| matches!(c as u32, 0x3400..=0x9FFF)) {
        eprintln!("FAIL: the answer is still Chinese");
        return 1;
    }

    if std::env::var("ARIS_DEBUG").is_ok() {
        eprintln!("after the button: busy={}", state.borrow().busy);
    }

    if !click(window, "replace") {
        eprintln!("FAIL: the Replace button has no size, so it cannot be pressed");
        return 1;
    }
    unsafe { Rdraw_frame() };

    let after_source = state.borrow().source_text();
    let after_target = state.borrow().target_text();
    println!("after replace: box = {after_source:?}, other = {after_target:?}");

    if after_source != got {
        eprintln!("FAIL: replace did not put the translation in the box");
        return 1;
    }
    if after_target.trim() != source_text {
        eprintln!("FAIL: replace lost the old text");
        return 1;
    }

    println!("PASS");
    0
}

/// A real click on a widget, through the window's own input handling.
fn click(window: Rid, name: &str) -> bool {
    let widget = widget_find(window, name);
    if widget == 0 {
        return false;
    }
    let (mut x, mut y, mut width, mut height) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    unsafe {
        Rwidget_get_rect(widget, &mut x, &mut y, &mut width, &mut height);
        if width <= 0.0 || height <= 0.0 {
            return false;
        }
        // A frame between each step: the button has to see the pointer arrive
        // before it is pressed, the same as a hand moving there first.
        Rwindow_inject_mouse_move(window, x + width / 2.0, y + height / 2.0);
        Rdraw_frame();
        if std::env::var("ARIS_DEBUG").is_ok() {
            let hovered = Rwindow_get_hovered_widget(window);
            eprintln!(
                "click {name} at {:.0},{:.0} ({:.0}x{:.0}), under the pointer: {hovered} (want {widget})",
                x + width / 2.0, y + height / 2.0, width, height
            );
        }
        Rwindow_inject_mouse_button(window, R_MOUSE_LEFT, 1);
        Rdraw_frame();
        Rwindow_inject_mouse_button(window, R_MOUSE_LEFT, 0);
        Rdraw_frame();
    }
    true
}

/// The light or dark theme of ours, from the same check the panel uses.
fn load_theme(light: bool) {
    let xml = if light {
        include_str!("../themes/light.xml")
    } else {
        include_str!("../themes/dark.xml")
    };

    let name = unsafe {
        let raw = cstr(xml);
        text(Rtheme_load_from_memory(raw.as_ptr(), xml.as_bytes().len()))
    };
    if name.is_empty() {
        eprintln!("theme did not load, keeping the one Raven starts with");
        return;
    }
    unsafe {
        let held = cstr(&name);
        Rtheme_use(held.as_ptr());
    }
}

/// The two labels that follow what he types.
struct Typing {
    count: Rid,
    detected: Rid,
}

/// Keeps the character count and the guessed language in step with the box.
fn watch_typing(editor: Rid, count: Rid, detected: Rid) {
    let ctx = Box::into_raw(Box::new(Typing { count, detected })) as *mut c_void;
    unsafe { Rtext_editor_set_changed_callback(editor, Some(on_text_changed), ctx) };
}

unsafe extern "C" fn on_text_changed(editor: Rid, user_data: *mut c_void) {
    let typing = &*(user_data as *const Typing);
    update_typing(editor, typing.count, typing.detected);

    // Not translated here: the frame loop waits for the typing to settle, so a
    // sentence on its way in is not sent to the engine on every letter.
    TYPED_AT.store(now_ms(), Ordering::Relaxed);
    TYPED.store(true, Ordering::Relaxed);
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn arg_value(flag: &str) -> Option<String> {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == flag {
            return args.next();
        }
    }
    None
}

/// The character count and the guessed language, for whatever is in the box.
///
/// The change callback covers typing. A text set from code fires nothing, so
/// the same pass runs when a translation starts or the box is replaced.
fn update_typing(editor: Rid, count: Rid, detected: Rid) {
    let body = unsafe { text(Rtext_editor_get_text(editor)) };
    let n = body.chars().filter(|c| !c.is_whitespace()).count();

    let counted = match n {
        1 => "1 character".to_string(),
        n => format!("{n} characters"),
    };
    set_label(count, &counted);

    // What it looks like, so the direction is not a mystery.
    let trimmed = body.trim();
    let guessed = if trimmed.is_empty() {
        ""
    } else if lang::direction(trimmed, None).0 == "zh_en" {
        "looks like Chinese"
    } else {
        "looks like English"
    };
    set_label(detected, guessed);
}

fn bind_actions(state: &std::rc::Rc<std::cell::RefCell<Screen>>) {
    let s = state.clone();
    action_bind("translate", move |_, _| s.borrow_mut().start());
    let s = state.clone();
    action_bind("swap", move |_, _| s.borrow_mut().swap_ends());
    let s = state.clone();
    action_bind("relabel", move |_, _| s.borrow().relabel());
    let s = state.clone();
    action_bind("replace", move |_, _| s.borrow_mut().replace());
    let s = state.clone();
    action_bind("copy", move |_, _| s.borrow().copy());
    let s = state.clone();
    action_bind("look", move |_, _| s.borrow_mut().flip_look());
}

impl Screen {
    /// Read the box, pick a direction, hand it to the engine.
    fn start(&mut self) {
        update_typing(self.source, self.count, self.detected);
        let text = self.source_text();
        let text = text.trim();
        if text.is_empty() {
            self.say("Nothing to translate yet");
            return;
        }

        let Some(pair) = self.pair() else {
            self.say("Pick two different languages");
            return;
        };

        if self.jobs.send(Job { pair, text: text.to_string() }).is_err() {
            self.say("The engine is not running");
            return;
        }
        self.asked = text.to_string();
        self.busy = true;
        self.say("Translating...");
        if std::env::var("ARIS_DEBUG").is_ok() {
            eprintln!("asked the engine for {:?}", self.asked);
        }
    }

    /// What the frame loop calls once typing has stopped for a moment.
    fn translate_what_is_there(&mut self) {
        let text = self.source_text();
        let text = text.trim();
        // One letter is not a sentence, and the same text twice is not worth a
        // second trip to the engine.
        if text.chars().count() < 2 || text == self.asked {
            return;
        }
        self.start();
    }

    /// Which way round the two boxes say.
    fn pair(&self) -> Option<&'static str> {
        lang::pair_between(&self.language(self.from), &self.language(self.to))
    }

    fn language(&self, combo: Rid) -> String {
        match unsafe { Rcombo_box_get_selected(combo) } {
            1 => "English".to_string(),
            _ => "Chinese".to_string(),
        }
    }

    fn source_text(&self) -> String {
        unsafe { text(Rtext_editor_get_text(self.source)) }
    }

    fn target_text(&self) -> String {
        unsafe { text(Rtext_editor_get_text(self.target)) }
    }

    /// What came back: the translation, or why there is none.
    fn apply(&mut self, done: Done) {
        self.busy = false;
        let (from, to) = lang::ends(done.pair);

        match done.text {
            Ok(translation) if !translation.trim().is_empty() => {
                set_editor(self.target, &translation);
                self.last = Some((done.source.clone(), translation.clone()));
                // The time on the right says it landed; the strip goes back to
                // being a hint.
                self.say(HINT);
                set_label(self.time, &format!("{} ms", done.ms));
                let row = format!(
                    "{}  ->  {}",
                    trim_chars(&done.source, 48),
                    trim_chars(&translation, 56)
                );
                unsafe {
                    let c = cstr(&row);
                    Rlist_view_add_item(self.history, c.as_ptr());
                }
            }
            Ok(_) => self.say("Nothing came back"),
            Err(why) => self.say(&why),
        }

        set_label(self.dir, &format!("{from} to {to}"));
    }

    /// Put the translation in the box, keeping what was there beside it.
    fn replace(&mut self) {
        let Some((source, translation)) = self.last.clone() else {
            self.say("Translate something first");
            return;
        };
        set_editor(self.source, &translation);
        set_editor(self.target, &source);
        update_typing(self.source, self.count, self.detected);
        TYPED.store(false, Ordering::Relaxed);
        self.asked = translation.trim().to_string();
        self.last = Some((translation, source));
        self.say("Replaced. The old text is on the right.");
    }

    fn copy(&self) {
        let out = self.target_text();
        if out.is_empty() {
            self.say("Nothing to copy yet");
            return;
        }
        unsafe {
            let c = cstr(&out);
            Rclipboard_set_text(c.as_ptr());
        }
        self.say("Copied to the clipboard");
    }

    /// Turns the pair around, and the words with it: what was written in the
    /// left box belongs in the right one once the direction flips.
    fn swap_ends(&mut self) {
        let (from, to) = (self.language(self.from), self.language(self.to));
        set_combo(self.from, &to);
        set_combo(self.to, &from);

        let (left, right) = (self.source_text(), self.target_text());
        set_editor(self.source, &right);
        set_editor(self.target, &left);
        update_typing(self.source, self.count, self.detected);
        TYPED.store(false, Ordering::Relaxed);

        let keep = !left.trim().is_empty() && !right.trim().is_empty();
        self.asked = right.trim().to_string();
        self.last = if keep { Some((right, left)) } else { None };
        self.relabel();
    }

    fn relabel(&self) {
        let label = format!(
            "{} to {}",
            self.language(self.from),
            self.language(self.to)
        );
        set_label(self.dir, &label);
    }

    /// The two looks the panel has, and the word that leads to the other one.
    fn flip_look(&self) {
        let light = !LIGHT_MODE.load(Ordering::Relaxed);
        LIGHT_MODE.store(light, Ordering::Relaxed);
        load_theme(light);
        say_look(self.look, light);
    }

    fn say(&self, line: &str) {
        set_label(self.status, line);
    }
}

fn set_label(label: Rid, line: &str) {
    unsafe {
        let c = cstr(line);
        Rlabel_set_text(label, c.as_ptr());
    }
}

/// The theme button carries the look you would get, not the one you have.
fn say_look(button: Rid, light_now: bool) {
    let word = if light_now { "Dark" } else { "Light" };
    unsafe {
        let c = cstr(word);
        Rbutton_set_text(button, c.as_ptr());
    }
}

fn set_editor(editor: Rid, line: &str) {
    unsafe {
        let c = cstr(line);
        Rtext_editor_set_text(editor, c.as_ptr());
    }
}

fn set_combo(combo: Rid, language: &str) {
    let index = if language == "English" { 1 } else { 0 };
    unsafe { Rcombo_box_set_selected(combo, index) };
}

fn trim_chars(line: &str, limit: usize) -> String {
    let flat: String = line.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= limit {
        return flat;
    }
    let mut out: String = flat.chars().take(limit).collect();
    out.push('…');
    out
}

/// Holds the engine on its own thread, so the window never waits on it.
fn spawn_worker(jobs: Receiver<Job>, answers: Sender<Done>) {
    std::thread::spawn(move || {
        let mut engine =
            match Engine::spawn(&python().to_string_lossy(), &service().to_string_lossy()) {
                Ok(engine) => engine,
                Err(why) => {
                    let reason = format!("The engine did not start: {why}");
                    while let Ok(job) = jobs.recv() {
                        let _ = answers.send(Done {
                            pair: job.pair,
                            source: job.text,
                            text: Err(reason.clone()),
                            ms: 0,
                        });
                    }
                    return;
                }
            };

        while let Ok(job) = jobs.recv() {
            let started = Instant::now();
            let out = engine.translate(job.pair, &job.text);
            let _ = answers.send(Done {
                pair: job.pair,
                source: job.text,
                text: out.ok_or_else(|| "The engine gave no answer".to_string()),
                ms: started.elapsed().as_millis(),
            });
        }
    });
}

fn python() -> PathBuf {
    std::env::var("ARIS_PYTHON")
        .map(PathBuf::from)
        .unwrap_or_else(|_| project_root().join(".venv/bin/python"))
}

fn service() -> PathBuf {
    std::env::var("ARIS_SERVICE")
        .map(PathBuf::from)
        .unwrap_or_else(|_| project_root().join("tools/translate_service.py"))
}
