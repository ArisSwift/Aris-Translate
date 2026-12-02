// prototype: register a global shortcut with KDE and print when it fires.
// This is the same door Claude uses on this machine.

use std::io::Write;
use std::sync::Mutex;

use zbus::interface;

const SERVICE: &str = "org.kde.kglobalaccel";
const PATH: &str = "/kglobalaccel";
const IFACE: &str = "org.kde.KGlobalAccel";

const COMPONENT: &str = "aris_translate";
const ACTION: &str = "translate";

struct Component {
    fired: Mutex<os_pipe::PipeWriter>,
}

#[interface(name = "org.kde.kglobalaccel.Component")]
impl Component {
    fn invoke_shortcut(&self, action_id: Vec<String>) {
        println!("fired: {action_id:?}");
        if let Ok(mut w) = self.fired.lock() {
            let _ = w.write_all(b"x");
        }
    }
}

/// "Meta+Shift+T" -> the Qt key encoding kglobalaccel speaks.
fn encode(seq: &str) -> i32 {
    let mut v: i32 = 0;
    for part in seq.split('+') {
        match part {
            "Shift" => v |= 0x0200_0000,
            "Ctrl" | "Control" => v |= 0x0400_0000,
            "Alt" => v |= 0x0800_0000,
            "Meta" | "Super" => v |= 0x1000_0000,
            key if key.len() == 1 => v |= key.chars().next().unwrap().to_ascii_uppercase() as i32,
            other => panic!("unknown key {other}"),
        }
    }
    v
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let combo = std::env::args().nth(1).unwrap_or_else(|| "Meta+Shift+T".to_string());
    let key = encode(&combo);
    println!("{combo} -> 0x{key:08x}");

    let (rx, tx) = os_pipe::pipe()?;

    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    rt.block_on(async move {
        let conn = zbus::Connection::session().await?;
        println!("bus name {:?}", conn.unique_name().map(|n| n.to_string()));

        conn.object_server()
            .at("/component/aris_translate", Component { fired: Mutex::new(tx) })
            .await?;

        let action_id = vec![COMPONENT, ACTION, "Aris Translate", "Translate the selection"];
        let r = conn
            .call_method(Some(SERVICE), PATH, Some(IFACE), "doRegister", &(action_id.clone()))
            .await;
        println!("doRegister: {:?}", r.map(|m| m.body().deserialize::<()>()).err());

        let ids = vec![COMPONENT, ACTION];
        let r = conn
            .call_method(
                Some(SERVICE),
                PATH,
                Some(IFACE),
                "setShortcutKeys",
                &(ids.clone(), vec![vec![key]], 0u32),
            )
            .await;
        println!("setShortcutKeys: {:?}", r.err());

        let reply = conn
            .call_method(Some(SERVICE), PATH, Some(IFACE), "shortcutKeys", &(ids.clone(),))
            .await?;
        let keys: Vec<Vec<i32>> = reply.body().deserialize()?;
        println!("read back: {keys:?}");

        println!("ready, press it");
        std::future::pending::<()>().await;
        Ok::<(), zbus::Error>(())
    })?;

    drop(rx);
    Ok(())
}
