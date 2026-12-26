//! Firefox native messaging: one length-prefixed request per toolbar click.
//! Forward only article content, never a browser-supplied local command or path.
use super::{Result, request};
use serde_json::{Value, json};
use std::io::{Read, Write};

const MAX_MESSAGE: usize = 48 * 1024 * 1024;

fn receive(mut input: impl Read) -> Result<Value> {
    let mut header = [0; 4];
    input.read_exact(&mut header)?;
    let size = u32::from_ne_bytes(header) as usize;
    if size == 0 || size > MAX_MESSAGE {
        return Err("Web clip must fit in 48 MiB".into());
    }
    let mut bytes = vec![0; size];
    input.read_exact(&mut bytes)?;
    let mut message: Value = serde_json::from_slice(&bytes)?;
    if message["type"] != "import-web-clip" {
        return Err("Unsupported Firefox message".into());
    }
    let mut command = json!({"op":"import_web_clip"});
    for name in ["clip", "images", "capture-id"] {
        if let Some(value) = message.get_mut(name) {
            command[name] = value.take();
        }
    }
    Ok(command)
}

pub(super) fn run() -> Result<()> {
    let response = receive(std::io::stdin().lock()).and_then(request);
    let reply = match response {
        Ok(clip) => json!({"ok":true,"clip":clip}),
        Err(error) => json!({"ok":false,"error":error.to_string()}),
    };
    let data = serde_json::to_vec(&reply)?;
    let mut out = std::io::stdout().lock();
    out.write_all(&u32::try_from(data.len())?.to_ne_bytes())?;
    out.write_all(&data)?;
    out.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(message: Value) -> Vec<u8> {
        let data = serde_json::to_vec(&message).unwrap();
        let mut frame = (data.len() as u32).to_ne_bytes().to_vec();
        frame.extend(data);
        frame
    }

    #[test]
    fn native_messages_whitelist_only_web_capture() {
        let bytes = frame(
            json!({"type":"import-web-clip", "op":"stop","path":"/example",
            "clip":{"title":"Title"},"images":[],"space":"other"}),
        );
        assert_eq!(
            receive(&bytes[..]).unwrap(),
            json!({"op":"import_web_clip","clip":{"title":"Title"},"images":[]})
        );
        assert!(receive(&bytes[..bytes.len() - 1]).is_err());
        assert!(receive(&frame(json!({"type":"import_file","path":"/example"}))[..]).is_err());
        assert!(receive(&u32::MAX.to_ne_bytes()[..]).is_err());
        assert!(receive(&[0; 4][..]).is_err());
    }
}
