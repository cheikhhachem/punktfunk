//! tessel-displays reconciles every output change. Ask it for a conditional
//! in-memory rule instead of racing it with a one-shot Wayland disable.

use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

fn connector(name: &str) -> io::Result<&str> {
    if name.is_empty()
        || !name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid Tessel connector",
        ));
    }
    Ok(name)
}

fn request(name: &str, stream: Option<&str>) -> io::Result<String> {
    // A named group keeps our key distinct from monitor names and user rules.
    let key = format!("!^(?P<punktfunk>{})$", connector(name)?);
    let (op, value) = match stream {
        Some(output) => (
            "CFG_SET",
            format!(
                "\n      IF:\n      - PLUGGED: [\"!^{}$\"]",
                connector(output)?
            ),
        ),
        None => ("CFG_DEL", " null".to_owned()),
    };
    Ok(format!(
        "OP: {op}\nCFG:\n  DISABLED:\n    \"{key}\":{value}\n"
    ))
}

fn reply_code(reply: &str) -> io::Result<u32> {
    reply
        .lines()
        .rev()
        .find_map(|line| line.trim().strip_prefix("RC: ")?.parse().ok())
        .ok_or_else(|| io::Error::other("invalid tessel-displays reply"))
}

/// Return false only when the session has no display daemon.
pub(super) fn change(dir: &Path, name: &str, stream: Option<&str>) -> io::Result<bool> {
    let mut path = dir.join("tessel-displays.sock");
    if !path.try_exists()? {
        let Some(vt) = std::env::var("XDG_VTNR")
            .ok()
            .and_then(|v| v.parse::<u32>().ok())
        else {
            return Ok(false);
        };
        path = dir.join(format!("tessel-displays.{vt}.sock"));
        if !path.try_exists()? {
            return Ok(false);
        }
    }
    let payload = request(name, stream)?;
    for attempt in 0..=5 {
        let mut socket = UnixStream::connect(&path)?;
        socket.set_write_timeout(Some(Duration::from_secs(1)))?;
        socket.set_read_timeout(Some(Duration::from_secs(5)))?;
        socket.write_all(payload.as_bytes())?;
        socket.shutdown(std::net::Shutdown::Write)?;
        let mut reply = String::new();
        socket.take(4 * 1024 * 1024).read_to_string(&mut reply)?;
        match reply_code(&reply)? {
            0 => return Ok(true),
            4 if attempt < 5 => std::thread::sleep(Duration::from_millis(80)),
            code => return Err(io::Error::other(format!("tessel-displays returned {code}"))),
        }
    }
    Err(io::Error::other("tessel-displays busy"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_stream_can_activate_the_rule() {
        let set = request("DP-1", Some("HEADLESS-PF-2")).unwrap();
        let clear = request("DP-1", None).unwrap();
        assert!(set.contains("PLUGGED: [\"!^HEADLESS-PF-2$\"]"));
        for payload in [set, clear] {
            assert!(payload.contains("!^(?P<punktfunk>DP-1)$"));
            assert!(!payload.contains("CFG_WRITE"));
        }
        assert!(request("DP-1\n", Some("HEADLESS-PF-2")).is_err());
        assert!(request("DP-1", Some(".*")).is_err());
    }
    #[test]
    fn status_is_required() {
        assert_eq!(reply_code("- DONE: true\n  RC: 4\n").unwrap(), 4);
        assert!(reply_code("").is_err());
    }
}
