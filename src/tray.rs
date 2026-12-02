//! A small icon in the system tray while the app is running.
//!
//! Without it the app is invisible once launched: no way to see it is alive,
//! no way to call it, no way to stop it. The icon pokes the same socket the
//! hotkey does, so there is one way in and not two.

use ksni::blocking::{Handle, TrayMethods};
use ksni::menu::StandardItem;
use ksni::{Error, MenuItem, Tray};

pub struct Translator;

impl Tray for Translator {
    fn id(&self) -> String {
        "aris-translate".into()
    }

    fn title(&self) -> String {
        "Translator".into()
    }

    /// A themed icon name. The system supplies the picture, so nothing of ours
    /// has to be drawn or shipped.
    fn icon_name(&self) -> String {
        "accessories-dictionary".into()
    }

    /// A click on the icon translates what is selected.
    fn activate(&mut self, _x: i32, _y: i32) {
        let _ = crate::trigger::poke();
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        vec![
            MenuItem::Standard(StandardItem {
                label: "Translate now".into(),
                activate: Box::new(|_| {
                    let _ = crate::trigger::poke();
                }),
                ..Default::default()
            }),
            MenuItem::Standard(StandardItem {
                label: "Open window".into(),
                activate: Box::new(|_| {
                    if let Err(why) = crate::launch::window() {
                        eprintln!("{why}");
                    }
                }),
                ..Default::default()
            }),
            MenuItem::Separator,
            MenuItem::Standard(StandardItem {
                label: "Quit".into(),
                activate: Box::new(|_| std::process::exit(0)),
                ..Default::default()
            }),
        ]
    }
}

/// Puts the icon in the tray. The handle is returned so the caller keeps it
/// alive; dropping it takes the icon away again.
pub fn start() -> Result<Handle<Translator>, Error> {
    Translator.spawn()
}
