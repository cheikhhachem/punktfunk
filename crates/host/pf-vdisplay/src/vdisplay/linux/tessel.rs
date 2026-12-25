//! Tessel manages existing heads through wlr-output-management. Creation, focus and
//! removal are compositor actions. A local action runner maps only reserved slots to them.

#[path = "tessel_layout.rs"]
mod layout;

use crate::monitors::PhysicalMonitor;
use crate::output_mgmt::{self, Set};
use crate::topology_journal::{self as journal, Head, Undo};
use anyhow::{bail, ensure, Context, Result};
use std::process::Command;
use std::time::{Duration, Instant};

pub(super) fn active() -> bool {
    pf_host_config::session::current_desktop().is_some_and(|s| desktop(&s))
}

fn desktop(s: &str) -> bool {
    s.split(':').any(|part| part.eq_ignore_ascii_case("tessel"))
}

fn slot(name: &str) -> Option<u8> {
    let [n @ b'1'..=b'4'] = name.strip_prefix("HEADLESS-PF-")?.as_bytes() else {
        return None;
    };
    Some(n - b'0')
}

pub(super) fn instance() -> String {
    use std::os::unix::fs::MetadataExt;
    let Some(name) = pf_host_config::session::wayland_display() else {
        return String::new();
    };
    let path = std::path::Path::new(&crate::session::runtime_dir()).join(name);
    std::fs::metadata(path)
        .map(|m| format!("tessel:{}:{}", m.dev(), m.ino()))
        .unwrap_or_default()
}

pub(super) fn monitors() -> Result<Vec<PhysicalMonitor>> {
    let mut heads: Vec<_> = output_mgmt::heads()?
        .into_iter()
        .map(|h| {
            let (width, height, refresh_mhz) = h.mode.unwrap_or_default();
            PhysicalMonitor {
                description: crate::monitors::describe(&h.make, &h.model, &h.name),
                managed: slot(&h.name).is_some(),
                connector: h.name,
                width,
                height,
                refresh_mhz,
                x: h.x,
                y: h.y,
                scale: h.scale,
                enabled: h.enabled,
                primary: false,
                extent: None,
            }
        })
        .collect();
    heads.sort_by_key(|h| (h.x, h.y, h.connector.clone()));
    Ok(heads)
}

fn action(name: &str, verb: &str) -> Result<()> {
    let index = slot(name).context("not a Punktfunk Tessel output")?;
    let runner = std::env::var_os("PUNKTFUNK_TESSEL_ACTION").context(
        "Tessel virtual outputs require PUNKTFUNK_TESSEL_ACTION, or choose a physical monitor",
    )?;
    ensure!(
        std::path::Path::new(&runner).is_absolute(),
        "Tessel action path must be absolute"
    );
    let status = crate::proc::status_within(
        Command::new(runner).arg(index.to_string()).arg(verb),
        Duration::from_secs(4),
    )?;
    ensure!(status.success(), "Tessel {verb} {name}: {status}");
    Ok(())
}

fn wait(name: &str, present: bool) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if output_mgmt::heads()?.iter().any(|h| h.name == name) == present {
            return Ok(());
        }
        if Instant::now() >= deadline {
            bail!("Tessel did not change {name} (expected present={present})")
        }
        std::thread::sleep(Duration::from_millis(40));
    }
}

fn unused(heads: &[PhysicalMonitor]) -> Result<String> {
    (1..=4)
        .map(|i| format!("HEADLESS-PF-{i}"))
        .find(|n| !heads.iter().any(|h| h.connector == *n))
        .context("all four Tessel outputs are in use")
}

pub(super) fn create() -> Result<(String, u64)> {
    let name = unused(&monitors()?)?;
    let instance = instance();
    ensure!(!instance.is_empty(), "missing Tessel socket");
    let seq = journal::push(
        "wlroots",
        Undo::RemoveOutput {
            name: name.clone(),
            instance,
        },
    );
    if let Err(e) = action(&name, "add").and_then(|_| wait(&name, true)) {
        if remove(&name).is_ok() {
            journal::done(seq);
        }
        return Err(e);
    }
    Ok((name, seq))
}

pub(super) fn remove(name: &str) -> Result<()> {
    ensure!(
        slot(name).is_some(),
        "refusing to remove an unrelated output"
    );
    if output_mgmt::heads()?.iter().any(|h| h.name == name) {
        action(name, "remove")?;
        wait(name, false)?;
    }
    Ok(())
}

pub(super) fn focus(name: &str) {
    if slot(name).is_some() {
        if let Err(e) = action(name, "focus") {
            tracing::warn!(%name,error=%e,"Tessel focus failed");
        }
    }
}

fn layout_change(name: &str, stream: Option<&str>) -> Result<bool> {
    let dir = crate::session::runtime_dir();
    Ok(layout::change(std::path::Path::new(&dir), name, stream)?)
}

pub(super) fn disable(name: &str, ours: Option<&str>) -> Result<()> {
    let heads = monitors()?;
    let stream = heads
        .iter()
        .find(|h| {
            h.enabled && h.managed && h.connector != name && ours.is_none_or(|n| n == h.connector)
        })
        .context("no active Tessel stream output")?;
    if !layout_change(name, Some(&stream.connector))? {
        output_mgmt::configure(name, Set::Off, None)?;
    }
    ensure!(
        !monitors()?.iter().any(|h| h.connector == name && h.enabled),
        "Tessel kept {name} enabled"
    );
    Ok(())
}

// Some virtual heads report a zero refresh and lose their mode list when disabled.
fn saved_head(h: &PhysicalMonitor) -> Head {
    let hz = (f64::from(h.refresh_mhz) / 1000.0).round() as u32;
    Head {
        name: h.connector.clone(),
        mode: Some(format!("{}x{}@{hz}", h.width, h.height)),
        at: Some((h.x, h.y)),
    }
}

pub(super) fn save(heads: &[PhysicalMonitor], plan: &[String]) -> u64 {
    let heads = heads
        .iter()
        .filter(|h| plan.contains(&h.connector))
        .map(saved_head)
        .collect();
    journal::push("wlroots", Undo::EnableHeads { heads })
}

pub(super) fn restore(heads: &[Head]) -> Result<()> {
    let mut failed = Vec::new();
    for h in heads {
        // Clear even after unplug: the condition is now dormant but the next
        // Second session may reuse this slot.
        if let Err(e) = layout_change(&h.name, None) {
            failed.push(format!("{}: {e:#}", h.name));
        }
        let current = output_mgmt::heads()?;
        if !current.iter().any(|m| m.name == h.name && !m.enabled) {
            continue;
        }
        let mode = h.mode.as_deref().and_then(crate::policy::parse_mode);
        if let Err(e) = output_mgmt::configure(&h.name, Set::Listed(mode), h.at) {
            failed.push(format!("{}: {e:#}", h.name));
        }
    }
    ensure!(failed.is_empty(), "Tessel restore: {}", failed.join(", "));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tessel_desktop_tokens() {
        assert!(desktop("Tessel:wlroots"));
        assert!(desktop("tessel"));
        assert!(!desktop("sway:wlroots"));
        assert!(!desktop("not-tessel"));
    }
    #[test]
    fn only_reserved_slots_are_managed() {
        assert_eq!(slot("HEADLESS-PF-4"), Some(4));
        for name in [
            "HEADLESS-1",
            "DP-1",
            "HEADLESS-PF-0",
            "HEADLESS-PF-5",
            "HEADLESS-PF-01",
        ] {
            assert_eq!(slot(name), None);
        }
    }
}

#[cfg(test)]
#[test]
#[ignore = "requires a private two-head tessel-wc test session"]
fn tessel_headless_restore() -> Result<()> {
    ensure!(
        std::env::var("WLR_BACKENDS").as_deref() == Ok("headless"),
        "private session required"
    );
    let before = monitors()?;
    ensure!(
        before.len() == 2
            && before
                .iter()
                .all(|h| h.connector.starts_with("HEADLESS-") && h.enabled),
        "expected two headless outputs"
    );
    let h = &before[0];
    let saved = saved_head(h);
    let second = &before[1].connector;
    output_mgmt::configure(second, Set::Custom(2712, 1220, 120000), None)?;
    output_mgmt::configure(second, Set::Scale(2.0), None)?;
    output_mgmt::configure(&h.connector, Set::Off, None)?;
    ensure!(
        monitors()?
            .iter()
            .any(|m| m.connector == h.connector && !m.enabled),
        "head stayed enabled"
    );
    restore(&[saved])?;
    let after = monitors()?;
    ensure!(
        after
            .iter()
            .any(|m| m.connector == h.connector && m.enabled && m.mode_label() == h.mode_label()),
        "head did not recover"
    );
    ensure!(
        after.iter().any(|m| m.connector == *second
            && m.width == 2712
            && m.height == 1220
            && m.scale == 2.0),
        "incorrect stream mode"
    );
    Ok(())
}
