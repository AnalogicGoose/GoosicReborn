//! Graphics adapter selection and discovery for multi-GPU systems.
//!
//! Selection is applied once before GPUI initializes its windowing/renderer backend so the first
//! window opens on the requested GPU without rebuilding swapchains mid-session.

use gpui::{App, Global};
use gpui_renderer_wgpu::{GpuPreference, HardwareGpu};

use crate::power::PowerSource;
use crate::preferences::GpuChoice;

/// Discovered physical GPUs and the preference Goosic started with.
#[derive(Debug, Default, Clone)]
pub struct Graphics {
    pub adapters: Vec<HardwareGpu>,
    pub started_with: GpuChoice,
}

impl Global for Graphics {}

/// Applies the user's GPU preference before GPUI opens its first window.
pub fn configure_at_startup(choice: &GpuChoice, source: PowerSource) {
    // Apple Silicon has no user-selectable discrete vs integrated GPU. Leave WGPU's
    // platform default untouched (including its explicit GPUI_DEVICE_ID override).
    if gpu_choice_supported() {
        gpui_renderer_wgpu::set_gpu_preference(preference_for(choice, source));
    }
}

/// Only expose GPU overrides and enumerate hardware on platforms where it is useful.
pub fn gpu_choice_supported() -> bool {
    !cfg!(all(target_os = "macos", target_arch = "aarch64"))
}

/// Installs the [`Graphics`] global and scans hardware adapters off the main thread.
pub fn install(started_with: GpuChoice, cx: &mut App) {
    cx.set_global(Graphics {
        adapters: Vec::new(),
        started_with,
    });
    if !gpu_choice_supported() {
        return;
    }
    let scan = cx
        .background_executor()
        .spawn(async { gpui_renderer_wgpu::hardware_gpus() });
    cx.spawn(async move |cx| {
        let adapters = scan.await;
        let _ = cx.update(|cx| {
            let started_with = cx
                .try_global::<Graphics>()
                .map(|graphics| graphics.started_with.clone())
                .unwrap_or_default();
            cx.set_global(Graphics {
                adapters,
                started_with,
            });
        });
    })
    .detach();
}

pub fn available(cx: &App) -> &[HardwareGpu] {
    cx.try_global::<Graphics>()
        .map_or(&[], |graphics| graphics.adapters.as_slice())
}

pub fn needs_restart(current: &GpuChoice, cx: &App) -> bool {
    let Some(graphics) = cx.try_global::<Graphics>() else {
        return false;
    };
    graphics.adapters.len() > 1 && current != &graphics.started_with
}

/// Compact pill labels for hardware GPUs, falling back to cleaned full names on collision.
pub fn labels(adapters: &[HardwareGpu]) -> Vec<String> {
    let short: Vec<String> = adapters
        .iter()
        .map(|adapter| short_label(&adapter.name))
        .collect();
    short
        .iter()
        .enumerate()
        .map(|(index, label)| {
            let collides = short
                .iter()
                .enumerate()
                .any(|(other, candidate)| other != index && candidate == label);
            if collides {
                clean_name(&adapters[index].name)
            } else {
                label.clone()
            }
        })
        .collect()
}

/// Shortens common vendor/marketing strings so segmented pills stay readable.
pub fn short_label(raw: &str) -> String {
    let mut name = clean_name(raw);
    if let Some(stripped) = name.strip_prefix("NVIDIA GeForce ") {
        name = stripped.to_owned();
    }
    for suffix in [" Laptop GPU", " Mobile", " Graphics"] {
        if let Some(stripped) = name.strip_suffix(suffix) {
            let trimmed = stripped.trim();
            if trimmed.len() >= 3 {
                name = trimmed.to_owned();
            }
        }
    }
    name
}

fn preference_for(choice: &GpuChoice, source: PowerSource) -> GpuPreference {
    match choice {
        GpuChoice::Auto => GpuPreference::Auto {
            prefer_discrete: source == PowerSource::Ac,
        },
        GpuChoice::Device {
            vendor_id,
            device_id,
        } => GpuPreference::Device {
            vendor_id: *vendor_id,
            device_id: *device_id,
        },
    }
}

fn clean_name(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut depth = 0usize;
    let stripped = raw
        .replace("(R)", "")
        .replace("(TM)", "")
        .replace("(C)", "")
        .replace("(r)", "")
        .replace("(tm)", "")
        .replace("(c)", "");
    for ch in stripped.chars() {
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(ch),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_renderer_wgpu::{recovery_backends, wgpu, WgpuBackend};

    #[test]
    fn a_lost_device_on_windows_is_rebuilt_without_opengl() {
        let native = |backend| Some(WgpuBackend::Native(backend));
        for lost in [
            None,
            native(wgpu::Backend::Dx12),
            native(wgpu::Backend::Vulkan),
        ] {
            let backends = recovery_backends(lost, true);
            assert!(!backends.contains(wgpu::Backends::GL), "{lost:?}");
            assert!(backends.contains(wgpu::Backends::DX12), "{lost:?}");
            assert!(backends.contains(wgpu::Backends::VULKAN), "{lost:?}");
            assert!(recovery_backends(lost, false).contains(wgpu::Backends::GL));
        }
        assert!(
            recovery_backends(native(wgpu::Backend::Gl), true).contains(wgpu::Backends::GL),
            "a window that drew with OpenGL has nothing else"
        );
    }

    #[test]
    fn short_labels_trim_noise_and_keep_identity() {
        assert_eq!(
            short_label("NVIDIA GeForce RTX 4070 Laptop GPU"),
            "RTX 4070"
        );
        assert_eq!(
            short_label("Intel(R) Iris(R) Xe Graphics (ADL GT2)"),
            "Intel Iris Xe"
        );
        assert_eq!(
            short_label("AMD Radeon(TM) RX 7700S"),
            "AMD Radeon RX 7700S"
        );
        assert_eq!(short_label("AMD Radeon(TM) Graphics"), "AMD Radeon");
    }

    #[test]
    fn labels_fall_back_to_cleaned_names_on_collision() {
        let gpus = vec![
            HardwareGpu {
                vendor_id: 0x10de,
                device_id: 0x2860,
                name: "NVIDIA GeForce RTX 4070 Laptop GPU".into(),
                discrete: true,
            },
            HardwareGpu {
                vendor_id: 0x10de,
                device_id: 0x2861,
                name: "NVIDIA GeForce RTX 4070 Mobile".into(),
                discrete: true,
            },
        ];
        assert_eq!(
            labels(&gpus),
            vec![
                "NVIDIA GeForce RTX 4070 Laptop GPU",
                "NVIDIA GeForce RTX 4070 Mobile",
            ]
        );
    }

    #[test]
    fn preference_maps_auto_and_pinned_devices() {
        assert_eq!(
            preference_for(&GpuChoice::Auto, PowerSource::Ac),
            GpuPreference::Auto {
                prefer_discrete: true
            }
        );
        assert_eq!(
            preference_for(&GpuChoice::Auto, PowerSource::Battery),
            GpuPreference::Auto {
                prefer_discrete: false
            }
        );
        assert_eq!(
            preference_for(
                &GpuChoice::Device {
                    vendor_id: 0x10de,
                    device_id: 0x2860,
                },
                PowerSource::Battery,
            ),
            GpuPreference::Device {
                vendor_id: 0x10de,
                device_id: 0x2860,
            }
        );
    }
}
