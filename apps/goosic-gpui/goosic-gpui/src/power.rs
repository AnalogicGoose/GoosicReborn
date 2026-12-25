//! Power policy: the battery source on Windows/Linux, and the native system Low Power Mode on Mac.
//!
//! Auto graphics uses a launch-time power source on Windows/Linux and Intel Macs only.
//! Unknown power state defaults to normal visual quality.

#[cfg(not(target_os = "macos"))]
use std::time::Duration;

use gpui::{App, Global};

/// How often the shell polls power state in the background.
#[cfg(not(target_os = "macos"))]
const POLL_INTERVAL: Duration = Duration::from_secs(5);

/// The platform power signal used for automatic performance.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum PowerSource {
    #[default]
    Ac,
    Battery,
    #[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
    SystemLowPower,
    #[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
    SystemNormal,
}

impl PowerSource {
    pub fn auto_performance(self) -> bool {
        matches!(self, Self::Battery | Self::SystemLowPower)
    }
}

#[cfg(any(target_os = "macos", test))]
fn source_for_system_mode(mode: gpui::PowerMode) -> PowerSource {
    if mode == gpui::PowerMode::LowPower {
        PowerSource::SystemLowPower
    } else {
        PowerSource::SystemNormal
    }
}

/// The current power source kept as a GPUI global so views update only when it changes.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Power {
    pub source: PowerSource,
}

impl Global for Power {}

impl Power {
    pub fn get(cx: &App) -> Self {
        cx.try_global().copied().unwrap_or_default()
    }

    pub fn auto_performance(cx: &App) -> bool {
        Self::get(cx).source.auto_performance()
    }

    fn take(self, cx: &mut App) {
        if self != Self::get(cx) {
            cx.set_global(self);
        }
    }
}

/// Installs the initial power source and begins watching for changes in the background.
#[cfg(not(target_os = "macos"))]
pub fn start(cx: &mut App, initial: PowerSource) {
    cx.set_global(Power { source: initial });
    cx.spawn(async move |cx| loop {
        cx.background_executor().timer(POLL_INTERVAL).await;
        let source = cx.background_executor().spawn(async { read() }).await;
        cx.update(|cx| Power { source }.take(cx));
    })
    .detach();
}

/// macOS already observes NSProcessInfoPowerStateDidChangeNotification inside GPUI.
/// No second observer, subprocess or timer. The power signal is independent of transport.
#[cfg(target_os = "macos")]
pub fn start(cx: &mut App, _initial: PowerSource) {
    cx.refresh_power_mode();
    cx.set_global(Power {
        source: source_for_system_mode(cx.power_mode()),
    });
    cx.on_power_mode_change(apply_native_mode).detach();
    cx.on_system_wake(again).detach();
}

#[cfg(target_os = "macos")]
pub fn again(cx: &mut App) {
    cx.refresh_power_mode();
    apply_native_mode(cx);
}

#[cfg(target_os = "macos")]
fn apply_native_mode(cx: &mut App) {
    apply_visual_source(source_for_system_mode(cx.power_mode()), cx);
}

// The mini player can outlive the main Shell on Mac. Apply the theme at app scope,
// so power events do not depend on a main-window observer being alive.
#[cfg(any(target_os = "macos", test))]
fn apply_visual_source(source: PowerSource, cx: &mut App) {
    let next = Power { source };
    if next != Power::get(cx) {
        next.take(cx);
        if cx.try_global::<goosic_gpui_kit::Theme>().is_some() {
            crate::appearance::changed(cx);
        }
    }
}

/// Injects a synthetic platform power signal through the production theme path.
#[cfg(test)]
pub(crate) fn simulate_auto_power(active: bool, cx: &mut App) {
    #[cfg(target_os = "macos")]
    apply_visual_source(
        if active {
            PowerSource::SystemLowPower
        } else {
            PowerSource::SystemNormal
        },
        cx,
    );
    #[cfg(not(target_os = "macos"))]
    Power {
        source: if active {
            PowerSource::Battery
        } else {
            PowerSource::Ac
        },
    }
    .take(cx);
}

/// Reads the power source again in the background (for example when a window becomes active).
#[cfg(not(target_os = "macos"))]
pub fn again(cx: &mut App) {
    let read_task = cx.background_executor().spawn(async { read() });
    cx.spawn(async move |cx| {
        let source = read_task.await;
        cx.update(|cx| Power { source }.take(cx));
    })
    .detach();
}

/// Reads the current power source synchronously.
#[cfg(not(any(windows, target_os = "macos")))]
pub fn read() -> PowerSource {
    let Ok(entries) = std::fs::read_dir("/sys/class/power_supply") else {
        return PowerSource::Ac;
    };
    let supplies: Vec<LinuxSupply> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let path = entry.path();
            let kind = std::fs::read_to_string(path.join("type")).ok()?;
            let online = std::fs::read_to_string(path.join("online"))
                .ok()
                .and_then(|text| match text.trim() {
                    "1" => Some(true),
                    "0" => Some(false),
                    _ => None,
                });
            let status = std::fs::read_to_string(path.join("status"))
                .ok()
                .map(|text| text.trim().to_owned());
            let scope = std::fs::read_to_string(path.join("scope")).ok();
            Some(LinuxSupply {
                device_scoped: scope.as_deref().is_some_and(|s| s.trim() == "Device"),
                kind: kind.trim().to_owned(),
                online,
                status,
            })
        })
        .collect();
    classify_linux_supplies(&supplies)
}

#[cfg(windows)]
pub fn read() -> PowerSource {
    #[repr(C)]
    struct SystemPowerStatus {
        ac_line_status: u8,
        battery_flag: u8,
        battery_life_percent: u8,
        system_status_flag: u8,
        battery_life_time: u32,
        battery_full_life_time: u32,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetSystemPowerStatus(out: *mut SystemPowerStatus) -> i32;
    }

    let mut status = SystemPowerStatus {
        ac_line_status: 255,
        battery_flag: 255,
        battery_life_percent: 255,
        system_status_flag: 0,
        battery_life_time: u32::MAX,
        battery_full_life_time: u32::MAX,
    };
    // SAFETY: `status` is valid, properly aligned, and exclusively owned for the call.
    let ok = unsafe { GetSystemPowerStatus(&mut status) != 0 };
    if ok && status.ac_line_status == 0 {
        PowerSource::Battery
    } else {
        PowerSource::Ac
    }
}

// Apple Silicon uses the platform's default renderer and needs no launch-time battery lookup.
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub fn read() -> PowerSource {
    PowerSource::SystemNormal
}

// Intel dual-GPU launch selection keeps its existing startup semantics. This runs only once,
// not on power change or activation; the live Mac theme follows the native OS mode.
#[cfg(all(target_os = "macos", not(target_arch = "aarch64")))]
pub fn read() -> PowerSource {
    let output = std::process::Command::new("/usr/bin/pmset")
        .args(["-g", "batt"])
        .output()
        .ok();
    match output.filter(|out| out.status.success()) {
        Some(out) => parse_pmset(&String::from_utf8_lossy(&out.stdout)),
        None => PowerSource::Ac,
    }
}

#[cfg_attr(any(windows, target_os = "macos"), allow(dead_code))]
struct LinuxSupply {
    device_scoped: bool,
    kind: String,
    online: Option<bool>,
    status: Option<String>,
}

#[cfg_attr(any(windows, target_os = "macos"), allow(dead_code))]
fn classify_linux_supplies(supplies: &[LinuxSupply]) -> PowerSource {
    // Peripheral batteries and ports describe their own device, not the host.
    let system = || supplies.iter().filter(|s| !s.device_scoped);
    let batteries = || system().filter(|s| s.kind == "Battery");
    if batteries().next().is_none() {
        return PowerSource::Ac;
    }
    let inputs = || {
        system().filter(|s| {
            matches!(
                s.kind.as_str(),
                "Mains"
                    | "USB"
                    | "USB_C"
                    | "USB_PD"
                    | "USB_PD_DRP"
                    | "USB_DCP"
                    | "USB_CDP"
                    | "USB_ACA"
                    | "Wireless"
            )
        })
    };
    if inputs().any(|s| s.online == Some(true))
        || batteries().any(|s| s.status.as_deref() == Some("Charging"))
    {
        return PowerSource::Ac;
    }
    // A missing or unreadable online attribute is unknown, not evidence of disconnection.
    if batteries().any(|s| s.status.as_deref() == Some("Discharging"))
        || (inputs().next().is_some() && inputs().all(|s| s.online == Some(false)))
    {
        PowerSource::Battery
    } else {
        PowerSource::Ac
    }
}

#[cfg(any(test, all(target_os = "macos", not(target_arch = "aarch64"))))]
fn parse_pmset(output: &str) -> PowerSource {
    if output.contains("'Battery Power'") {
        PowerSource::Battery
    } else {
        PowerSource::Ac
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn supply(kind: &str, online: Option<bool>, status: Option<&str>) -> LinuxSupply {
        LinuxSupply {
            device_scoped: false,
            kind: kind.to_owned(),
            online,
            status: status.map(str::to_owned),
        }
    }

    #[test]
    fn linux_supplies_classify_desktop_ac_and_battery() {
        assert_eq!(classify_linux_supplies(&[]), PowerSource::Ac);
        assert_eq!(
            classify_linux_supplies(&[supply("Mains", Some(false), None)]),
            PowerSource::Ac
        );
        assert_eq!(
            classify_linux_supplies(&[
                supply("Mains", Some(true), None),
                supply("Battery", None, Some("Charging")),
            ]),
            PowerSource::Ac
        );
        assert_eq!(
            classify_linux_supplies(&[
                supply("Mains", Some(false), None),
                supply("Battery", None, Some("Discharging")),
            ]),
            PowerSource::Battery
        );
        assert_eq!(
            classify_linux_supplies(&[supply("Battery", None, Some("Discharging"))]),
            PowerSource::Battery
        );
        assert_eq!(
            classify_linux_supplies(&[supply("Battery", None, Some("Charging"))]),
            PowerSource::Ac
        );
    }

    #[test]
    fn usb_c_power_beats_an_offline_barrel_jack() {
        for kind in ["USB_C", "USB_PD", "USB_PD_DRP", "USB"] {
            assert_eq!(
                classify_linux_supplies(&[
                    supply("Mains", Some(false), None),
                    supply(kind, Some(true), None),
                    supply("Battery", None, Some("Charging")),
                ]),
                PowerSource::Ac,
                "{kind}"
            );
        }
    }

    #[test]
    fn unknown_mains_falls_back_to_battery_evidence_or_ac() {
        for (status, expected) in [
            (Some("Full"), PowerSource::Ac),
            (Some("Charging"), PowerSource::Ac),
            (Some("Discharging"), PowerSource::Battery),
            (None, PowerSource::Ac),
        ] {
            assert_eq!(
                classify_linux_supplies(&[
                    supply("Mains", None, None),
                    supply("Battery", None, status),
                ]),
                expected,
                "{status:?}"
            );
        }
    }

    #[test]
    fn discharge_ignores_online_peripheral_input_and_unknown_input_types() {
        let mut peripheral = supply("USB_C", Some(true), None);
        peripheral.device_scoped = true;
        assert_eq!(
            classify_linux_supplies(&[
                peripheral,
                supply("Unrecognized", Some(true), None),
                supply("Battery", None, Some("Discharging")),
            ]),
            PowerSource::Battery
        );
    }

    #[test]
    fn native_system_mode_maps_to_visual_policy_only() {
        assert_eq!(
            source_for_system_mode(gpui::PowerMode::LowPower),
            PowerSource::SystemLowPower
        );
        assert_eq!(
            source_for_system_mode(gpui::PowerMode::Unknown),
            PowerSource::SystemNormal
        );
        assert_eq!(
            source_for_system_mode(gpui::PowerMode::HighPower),
            PowerSource::SystemNormal
        );
        assert_eq!(
            source_for_system_mode(gpui::PowerMode::Balanced),
            PowerSource::SystemNormal
        );
        use crate::preferences::PerformanceMode;
        for source in [PowerSource::SystemLowPower, PowerSource::SystemNormal] {
            assert_eq!(
                PerformanceMode::Auto.is_active(source),
                source == PowerSource::SystemLowPower
            );
            assert!(PerformanceMode::On.is_active(source));
            assert!(!PerformanceMode::Off.is_active(source));
        }
    }

    #[gpui::test]
    fn native_visual_change_does_not_require_a_main_window(cx: &mut gpui::TestAppContext) {
        use crate::preferences::Preferences;
        use goosic_gpui_kit::Theme;
        cx.update(|cx| {
            Preferences::hold(cx);
            cx.set_global(Power {
                source: PowerSource::SystemNormal,
            });
            cx.set_global(crate::appearance::theme(true, None, cx));
            assert!(!cx.global::<Theme>().performance);
            apply_visual_source(PowerSource::SystemLowPower, cx);
            assert!(cx.global::<Theme>().performance);
            apply_visual_source(PowerSource::SystemNormal, cx);
            assert!(!cx.global::<Theme>().performance);
        });
    }

    #[test]
    fn pmset_output_identifies_battery_and_ac() {
        assert_eq!(
            parse_pmset("Now drawing from 'Battery Power'\n -InternalBattery-0\t80%"),
            PowerSource::Battery
        );
        assert_eq!(
            parse_pmset("Now drawing from 'AC Power'\n -InternalBattery-0\t100%"),
            PowerSource::Ac
        );
        assert_eq!(parse_pmset(""), PowerSource::Ac);
    }

    #[test]
    fn read_does_not_panic_on_this_machine() {
        let _ = read();
    }
}
