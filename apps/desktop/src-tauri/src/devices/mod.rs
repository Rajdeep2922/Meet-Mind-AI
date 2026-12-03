use serde::Serialize;

use crate::error::AppResult;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioDeviceInfo {
    pub id: String,
    pub name: String,
    pub direction: String,
    pub is_default: bool,
    pub sample_rate: Option<u32>,
    pub channels: Option<u16>,
    pub bits_per_sample: Option<u16>,
    pub is_bluetooth_hfp: bool,
    pub advisory: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioDeviceInventory {
    pub output_devices: Vec<AudioDeviceInfo>,
    pub input_devices: Vec<AudioDeviceInfo>,
    pub discovery_warnings: Vec<String>,
}

/// Read-only discovery of active Windows WASAPI input and output audio endpoints.
/// Does NOT start audio recording or capture streams.
pub fn discover_audio_devices() -> AppResult<AudioDeviceInventory> {
    #[cfg(windows)]
    {
        discover_windows_audio_devices()
    }

    #[cfg(not(windows))]
    {
        Ok(AudioDeviceInventory {
            output_devices: Vec::new(),
            input_devices: Vec::new(),
            discovery_warnings: vec![
                "WASAPI device enumeration is only available on Windows.".to_string(),
            ],
        })
    }
}

#[cfg(windows)]
fn discover_windows_audio_devices() -> AppResult<AudioDeviceInventory> {
    use std::ffi::c_void;
    use std::ptr::addr_of;
    use windows::core::PWSTR;
    use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
    use windows::Win32::Foundation::{RPC_E_CHANGED_MODE, S_FALSE, S_OK};
    use windows::Win32::Media::Audio::{
        eCapture, eConsole, eRender, EDataFlow, IAudioClient, IMMDevice, IMMDeviceEnumerator,
        MMDeviceEnumerator, DEVICE_STATE_ACTIVE, WAVEFORMATEX,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
        COINIT_MULTITHREADED, STGM_READ,
    };

    struct ComGuard(bool);
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let should_uninit = if hr == S_OK || hr == S_FALSE {
        true
    } else if hr == RPC_E_CHANGED_MODE {
        false
    } else {
        return Err(crate::error::AppError::Platform(format!(
            "Failed to initialize COM for audio discovery: {:?}",
            hr
        )));
    };
    let _com_guard = ComGuard(should_uninit);

    let enumerator: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }.map_err(|e| {
            crate::error::AppError::Platform(format!("Failed to create MMDeviceEnumerator: {}", e))
        })?;

    let mut warnings = Vec::new();
    let output_devices = enumerate_flow(&enumerator, eRender, "output", &mut warnings);
    let input_devices = enumerate_flow(&enumerator, eCapture, "input", &mut warnings);

    return Ok(AudioDeviceInventory {
        output_devices,
        input_devices,
        discovery_warnings: warnings,
    });

    fn read_device_id(device: &IMMDevice) -> Option<String> {
        let id_ptr: PWSTR = unsafe { device.GetId() }.ok()?;
        let id_str = unsafe { id_ptr.to_string() }.ok();
        unsafe { CoTaskMemFree(Some(id_ptr.0 as *const c_void)) };
        id_str
    }

    fn read_friendly_name(device: &IMMDevice) -> String {
        let Ok(store) = (unsafe { device.OpenPropertyStore(STGM_READ) }) else {
            return "Unknown Audio Device".to_string();
        };
        let Ok(prop) = (unsafe { store.GetValue(&PKEY_Device_FriendlyName) }) else {
            return "Unknown Audio Device".to_string();
        };
        let text = prop.to_string();
        if text.trim().is_empty() {
            "Unknown Audio Device".to_string()
        } else {
            text
        }
    }

    fn read_mix_format(device: &IMMDevice) -> (Option<u32>, Option<u16>, Option<u16>) {
        let Ok(client) = (unsafe { device.Activate::<IAudioClient>(CLSCTX_ALL, None) }) else {
            return (None, None, None);
        };
        let Ok(fmt_ptr): Result<*mut WAVEFORMATEX, _> = (unsafe { client.GetMixFormat() }) else {
            return (None, None, None);
        };
        if fmt_ptr.is_null() {
            return (None, None, None);
        }
        let (sample_rate, channels, bits_per_sample) = unsafe {
            let sr = addr_of!((*fmt_ptr).nSamplesPerSec).read_unaligned();
            let ch = addr_of!((*fmt_ptr).nChannels).read_unaligned();
            let bps = addr_of!((*fmt_ptr).wBitsPerSample).read_unaligned();
            CoTaskMemFree(Some(fmt_ptr as *const c_void));
            (Some(sr), Some(ch), Some(bps))
        };
        (sample_rate, channels, bits_per_sample)
    }

    fn enumerate_flow(
        enumerator: &IMMDeviceEnumerator,
        flow: EDataFlow,
        direction: &str,
        warnings: &mut Vec<String>,
    ) -> Vec<AudioDeviceInfo> {
        let default_id = unsafe { enumerator.GetDefaultAudioEndpoint(flow, eConsole) }
            .ok()
            .and_then(|d| read_device_id(&d));

        let collection = match unsafe { enumerator.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE) } {
            Ok(c) => c,
            Err(e) => {
                warnings.push(format!("Could not enumerate {} devices: {}", direction, e));
                return Vec::new();
            }
        };

        let count = unsafe { collection.GetCount() }.unwrap_or(0);
        let mut devices = Vec::new();

        for idx in 0..count {
            let Ok(device) = (unsafe { collection.Item(idx) }) else {
                continue;
            };
            let Some(id) = read_device_id(&device) else {
                continue;
            };
            let name = read_friendly_name(&device);
            let (sample_rate, channels, bits_per_sample) = read_mix_format(&device);

            let lower = name.to_lowercase();
            let is_bluetooth_hfp =
                lower.contains("hands-free") || lower.contains("ag audio");
            let advisory = if is_bluetooth_hfp {
                Some(
                    "Bluetooth Hands-Free (HFP) typically runs at narrowband 8–16 kHz mono and may degrade A2DP stereo output."
                        .to_string(),
                )
            } else {
                None
            };

            devices.push(AudioDeviceInfo {
                is_default: default_id.as_deref() == Some(id.as_str()),
                id,
                name,
                direction: direction.to_string(),
                sample_rate,
                channels,
                bits_per_sample,
                is_bluetooth_hfp,
                advisory,
            });
        }

        devices.sort_by(|a, b| b.is_default.cmp(&a.is_default).then(a.name.cmp(&b.name)));
        devices
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enumerates_audio_devices_read_only() {
        let inventory = discover_audio_devices().expect("discover devices");
        // Test environment may have 0 or more devices; must succeed without panicking
        let _total = inventory.output_devices.len() + inventory.input_devices.len();
    }
}
