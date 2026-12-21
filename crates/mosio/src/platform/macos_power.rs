//! macOS power state around a render. While `mosio render` runs, `caffeinate -i -w <pid>` keeps the Mac from idling
//! (and its app-nap style throttling of a background render); it exits with mosio and is killed when the guard drops.
//! Low Power Mode cannot be turned off from here, so it is reported instead: `execution.power` in the render result
//! and one `W_LOW_POWER_MODE` warning. Everything is best effort: a missing or failing `caffeinate` or `pmset` changes
//! nothing about the render. On other systems the guard is empty.

use serde_json::{Value, json};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

pub const LOW_POWER_CODE: &str = "W_LOW_POWER_MODE";
const LOW_POWER_MSG: &str = "macOS Low Power Mode is on; renders can be several times slower";
const LOW_POWER_FIX: &str = "turn it off in System Settings > Battery > Low Power Mode (and plug in the charger) while rendering";

/// What `pmset` said; `None` when it did not say (missing tool, unknown output).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PowerState {
    pub low_power_mode: Option<bool>,
    pub on_battery: Option<bool>,
}

/// Held for the length of a render: the `caffeinate` child (killed on drop) and the power state read at the start.
#[derive(Default)]
pub struct RenderPower {
    caffeinate: Option<Child>,
    state: Option<PowerState>,
}

impl RenderPower {
    /// Starts `caffeinate` and reads the power state on macOS; empty elsewhere. Never fails.
    pub fn start() -> Self {
        if !cfg!(target_os = "macos") {
            return Self::default();
        }
        let caffeinate = spawn_caffeinate();
        let state = PowerState {
            low_power_mode: run_quiet("/usr/bin/pmset", &["-g"]).and_then(|s| parse_low_power_mode(&s)),
            on_battery: run_quiet("/usr/bin/pmset", &["-g", "batt"]).and_then(|s| parse_on_battery(&s)),
        };
        Self { caffeinate, state: Some(state) }
    }

    /// The warning to show at render start: (code, message), only when Low Power Mode is on.
    pub fn start_warning(&self) -> Option<(&'static str, String)> {
        self.low_power().then(|| (LOW_POWER_CODE, format!("{LOW_POWER_MSG} (System Settings > Battery > Low Power Mode)")))
    }

    /// Adds `execution.power` (macOS only) and, in Low Power Mode, the `W_LOW_POWER_MODE` warning to a render result.
    pub fn annotate(&self, v: &mut Value) {
        let Some(s) = self.state else { return };
        if !v.is_object() {
            return;
        }
        if v["execution"].is_null() {
            v["execution"] = json!({});
        }
        if v["execution"].is_object() {
            v["execution"]["power"] =
                json!({ "low_power_mode": s.low_power_mode, "on_battery": s.on_battery, "caffeinate": self.caffeinate.is_some() });
        }
        if self.low_power() {
            let mut ws = v["warnings"].as_array().cloned().unwrap_or_default();
            ws.push(json!({ "code": LOW_POWER_CODE, "message": LOW_POWER_MSG, "fix": LOW_POWER_FIX }));
            v["warnings"] = json!(ws);
        }
    }

    fn low_power(&self) -> bool {
        self.state.is_some_and(|s| s.low_power_mode == Some(true))
    }
}

impl Drop for RenderPower {
    fn drop(&mut self) {
        if let Some(mut c) = self.caffeinate.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

/// `caffeinate -i -w <our pid>`: no idle sleep while mosio runs; it exits by itself when mosio exits.
fn spawn_caffeinate() -> Option<Child> {
    let mut cmd = Command::new("/usr/bin/caffeinate");
    cmd.args(["-i", "-w", &std::process::id().to_string()]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    crate::lifecycle::harden(&mut cmd).spawn().ok()
}

/// A short command's stdout, or `None` if it is missing, fails or takes more than two seconds.
fn run_quiet(prog: &str, args: &[&str]) -> Option<String> {
    let mut cmd = Command::new(prog);
    cmd.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = crate::lifecycle::harden(&mut cmd).spawn().ok()?;
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        match child.try_wait() {
            Ok(Some(st)) if st.success() => break,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let mut out = String::new();
    std::io::Read::read_to_string(&mut child.stdout.take()?, &mut out).ok()?;
    Some(out)
}

/// `pmset -g`: `lowpowermode 1` (most Macs) or `powermode 1` (Macs with a High Power Mode: 0 auto, 1 low, 2 high).
pub fn parse_low_power_mode(pmset_g: &str) -> Option<bool> {
    pmset_g.lines().find_map(|line| {
        let mut it = line.split_whitespace();
        match (it.next()?, it.next()?) {
            ("lowpowermode" | "powermode", v) => Some(v == "1"),
            _ => None,
        }
    })
}

/// `pmset -g batt`: "Now drawing from 'Battery Power'" or "'AC Power'".
pub fn parse_on_battery(pmset_batt: &str) -> Option<bool> {
    let line = pmset_batt.lines().find(|l| l.contains("drawing from"))?;
    if line.contains("'Battery Power'") {
        Some(true)
    } else if line.contains("'AC Power'") {
        Some(false)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PMSET_G: &str = "System-wide power settings:\nCurrently in use:\n standby              1\n Sleep On Power Button 1\n hibernatefile        /var/vm/sleepimage\n powernap             1\n networkoversleep     0\n disksleep            10\n sleep                1 (sleep prevented by coreaudiod)\n hibernatemode        3\n ttyskeepawake        1\n displaysleep         2\n tcpkeepalive         1\n lowpowermode         1\n womp                 0\n";

    #[test]
    fn low_power_mode_lines() {
        assert_eq!(parse_low_power_mode(PMSET_G), Some(true));
        assert_eq!(parse_low_power_mode(&PMSET_G.replace("lowpowermode         1", "lowpowermode         0")), Some(false));
        assert_eq!(parse_low_power_mode("Currently in use:\n powermode            1\n sleep 1\n"), Some(true));
        assert_eq!(parse_low_power_mode("Currently in use:\n powermode            2\n"), Some(false));
        assert_eq!(parse_low_power_mode("Currently in use:\n sleep 1\n"), None);
        assert_eq!(parse_low_power_mode(""), None);
    }

    #[test]
    fn battery_lines() {
        let batt = "Now drawing from 'Battery Power'\n -InternalBattery-0 (id=12345)\t85%; discharging; 4:12 remaining present: true\n";
        assert_eq!(parse_on_battery(batt), Some(true));
        let ac = "Now drawing from 'AC Power'\n -InternalBattery-0 (id=12345)\t100%; charged; 0:00 remaining present: true\n";
        assert_eq!(parse_on_battery(ac), Some(false));
        assert_eq!(parse_on_battery("Now drawing from 'AC Power'\n"), Some(false));
        assert_eq!(parse_on_battery("garbage"), None);
    }

    #[test]
    fn annotate_adds_power_and_warning() {
        let p = RenderPower { caffeinate: None, state: Some(PowerState { low_power_mode: Some(true), on_battery: Some(true) }) };
        let mut v = json!({ "execution": { "capture": {} }, "warnings": [{ "code": "W_X" }] });
        p.annotate(&mut v);
        assert_eq!(v["execution"]["power"], json!({ "low_power_mode": true, "on_battery": true, "caffeinate": false }));
        assert_eq!(v["warnings"][1]["code"], LOW_POWER_CODE);
        assert_eq!(p.start_warning().map(|w| w.0), Some(LOW_POWER_CODE));
        // not macOS (no state): untouched
        let mut w = json!({ "execution": {} });
        RenderPower::default().annotate(&mut w);
        assert_eq!(w, json!({ "execution": {} }));
    }
}
