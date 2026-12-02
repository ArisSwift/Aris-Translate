// Draws the panel to an image file, with no window anywhere.
//
//   cargo run --bin preview                      -> panel-dark.tga, panel-light.tga
//   cargo run --bin preview -- "text" "source"    -> with your own words
//
// Looking at the real thing without putting anything on his screen.

use aris_translate::paint::{self, Panel};
use aris_translate::theme;
use cosmic_text::{FontSystem, SwashCache};

const SAMPLE_EN: &str = "There's no one left in this village.";
const SAMPLE_SRC: &str = "这个村子里已经没有人了。";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let translated = args.first().map(String::as_str).unwrap_or(SAMPLE_EN);
    let source = args.get(1).map(String::as_str).unwrap_or(SAMPLE_SRC);

    let mut fonts = FontSystem::new();
    let mut cache = SwashCache::new();

    for (name, th) in [("dark", theme::dark()), ("light", theme::light())] {
        let panel = Panel {
            translated,
            source,
            chip: "EN",
            theme: th,
        };
        let h = panel.height(&mut fonts);
        let px = panel.render(&mut fonts, &mut cache, paint::WIDTH, h);
        let path = format!("panel-{name}.tga");
        match write_tga(&path, paint::WIDTH, h, &px) {
            Ok(()) => println!("{path}  {}x{h}", paint::WIDTH),
            Err(e) => eprintln!("{path}: {e}"),
        }
    }
}

fn write_tga(path: &str, w: u32, h: u32, rgba: &[u8]) -> std::io::Result<()> {
    let mut out = Vec::with_capacity(18 + rgba.len());
    // id length, no colour map, true colour; colour map spec; x/y origin
    out.extend_from_slice(&[0, 0, 2, 0, 0, 0, 0, 0]);
    out.extend_from_slice(&[0, 0, 0, 0]);
    out.extend_from_slice(&(w as u16).to_le_bytes());
    out.extend_from_slice(&(h as u16).to_le_bytes());
    out.push(32);
    out.push(0x28); // eight bits of alpha, top-left origin
    for p in rgba.chunks_exact(4) {
        out.extend_from_slice(&[p[2], p[1], p[0], p[3]]);
    }
    std::fs::write(path, out)
}
