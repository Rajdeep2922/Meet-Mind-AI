use serde::Serialize;

use crate::error::AppResult;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuInfo {
    pub name: String,
    pub vendor: String,
    pub dedicated_vram_mb: u64,
    pub shared_memory_mb: u64,
    pub is_software: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DriveInfo {
    pub drive: String,
    pub total_gb: f64,
    pub free_gb: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuLiveUsage {
    pub vram_used_mb: u64,
    pub vram_total_mb: u64,
    pub gpu_util_percent: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HardwareProfile {
    pub os_name: String,
    pub os_version: String,
    pub cpu_name: String,
    pub logical_cores: usize,
    pub total_ram_mb: u64,
    pub available_ram_mb: u64,
    pub memory_load_percent: u32,
    pub gpus: Vec<GpuInfo>,
    pub drives: Vec<DriveInfo>,
    pub live_gpu_usage: Option<GpuLiveUsage>,
    pub advisories: Vec<String>,
    pub readiness_level: String,
}

pub fn collect_hardware_profile() -> AppResult<HardwareProfile> {
    #[cfg(windows)]
    {
        collect_windows_hardware()
    }

    #[cfg(not(windows))]
    {
        Ok(HardwareProfile {
            os_name: std::env::consts::OS.to_string(),
            os_version: "Unsupported non-Windows host".to_string(),
            cpu_name: "Unknown CPU".to_string(),
            logical_cores: std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(1),
            total_ram_mb: 0,
            available_ram_mb: 0,
            memory_load_percent: 0,
            gpus: Vec::new(),
            drives: Vec::new(),
            live_gpu_usage: None,
            advisories: vec!["MeetMind AI requires Windows for WASAPI loopback capture.".to_string()],
            readiness_level: "limited".to_string(),
        })
    }
}

#[cfg(windows)]
fn collect_windows_hardware() -> AppResult<HardwareProfile> {
    use std::mem::size_of;
    use windows::core::{w, PCWSTR};
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE,
    };
    use windows::Win32::Storage::FileSystem::{
        GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives,
    };
    use windows::Win32::System::Registry::{
        RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ,
    };
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

    let logical_cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);

    let cpu_name = read_hklm_string(
        w!(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0"),
        w!("ProcessorNameString"),
    )
    .unwrap_or_else(|| "Unknown x86_64 Processor".to_string());

    let product_name = read_hklm_string(
        w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion"),
        w!("ProductName"),
    )
    .unwrap_or_else(|| "Windows".to_string());
    let display_version = read_hklm_string(
        w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion"),
        w!("DisplayVersion"),
    )
    .unwrap_or_default();
    let build_number = read_hklm_string(
        w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion"),
        w!("CurrentBuildNumber"),
    )
    .unwrap_or_default();

    let os_version = match (display_version.is_empty(), build_number.is_empty()) {
        (false, false) => format!("{} (Build {})", display_version, build_number),
        (true, false) => format!("Build {}", build_number),
        _ => "Unknown".to_string(),
    };

    let mut mem = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    let (total_ram_mb, available_ram_mb, memory_load_percent) = unsafe {
        if GlobalMemoryStatusEx(&mut mem).is_ok() {
            (
                mem.ullTotalPhys / (1024 * 1024),
                mem.ullAvailPhys / (1024 * 1024),
                mem.dwMemoryLoad,
            )
        } else {
            (0, 0, 0)
        }
    };

    let mut gpus = Vec::new();
    if let Ok(factory) = unsafe { CreateDXGIFactory1::<IDXGIFactory1>() } {
        let mut idx = 0;
        while let Ok(adapter) = unsafe { factory.EnumAdapters1(idx) } {
            if let Ok(desc) = unsafe { adapter.GetDesc1() } {
                let raw_name = utf16_slice_to_string(&desc.Description);
                let is_software = (desc.Flags & (DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32)) != 0;
                if !is_software {
                    gpus.push(GpuInfo {
                        name: raw_name,
                        vendor: vendor_name(desc.VendorId),
                        dedicated_vram_mb: (desc.DedicatedVideoMemory as u64) / (1024 * 1024),
                        shared_memory_mb: (desc.SharedSystemMemory as u64) / (1024 * 1024),
                        is_software,
                    });
                }
            }
            idx += 1;
        }
    }

    let mut drives = Vec::new();
    let bitmask = unsafe { GetLogicalDrives() };
    const DRIVE_FIXED: u32 = 3;
    for i in 0..26u32 {
        if (bitmask & (1 << i)) != 0 {
            let letter = (b'A' + (i as u8)) as char;
            let root = format!("{}:\\", letter);
            let wide: Vec<u16> = root.encode_utf16().chain(std::iter::once(0)).collect();
            let dtype = unsafe { GetDriveTypeW(PCWSTR(wide.as_ptr())) };
            if dtype == DRIVE_FIXED {
                let mut total_bytes: u64 = 0;
                let mut free_bytes: u64 = 0;
                let ok = unsafe {
                    GetDiskFreeSpaceExW(
                        PCWSTR(wide.as_ptr()),
                        None,
                        Some(&mut total_bytes),
                        Some(&mut free_bytes),
                    )
                    .is_ok()
                };
                if ok && total_bytes > 0 {
                    let gb = 1024.0 * 1024.0 * 1024.0;
                    drives.push(DriveInfo {
                        drive: format!("{}:", letter),
                        total_gb: ((total_bytes as f64 / gb) * 10.0).round() / 10.0,
                        free_gb: ((free_bytes as f64 / gb) * 10.0).round() / 10.0,
                    });
                }
            }
        }
    }

    let mut advisories = Vec::new();
    if total_ram_mb <= 8500 {
        advisories.push(
            "Constrained system RAM (~8 GB): post-meeting AI stages must run sequentially with quantized models."
                .to_string(),
        );
    }
    if available_ram_mb < 1500 {
        advisories.push(format!(
            "Low free physical RAM ({} MB available). Close heavy browser tabs before local AI inference.",
            available_ram_mb
        ));
    }
    if let Some(best_gpu) = gpus.iter().max_by_key(|g| g.dedicated_vram_mb) {
        if best_gpu.dedicated_vram_mb > 0 && best_gpu.dedicated_vram_mb <= 4200 {
            advisories.push(format!(
                "{} has {} MB VRAM shared with Windows display; reserve VRAM headroom and cap LLM context size.",
                best_gpu.name, best_gpu.dedicated_vram_mb
            ));
        }
    }

    let readiness_level = if available_ram_mb >= 1500 {
        "ready".to_string()
    } else {
        "constrained".to_string()
    };

    fn read_hklm_string(subkey: PCWSTR, value_name: PCWSTR) -> Option<String> {
        let mut buf = vec![0u16; 256];
        let mut bytes_len = (buf.len() * 2) as u32;
        let status = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                subkey,
                value_name,
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr() as *mut std::ffi::c_void),
                Some(&mut bytes_len),
            )
        };
        if status.is_ok() {
            Some(utf16_slice_to_string(&buf))
        } else {
            None
        }
    }

    let live_gpu_usage = query_live_gpu_usage();

    Ok(HardwareProfile {
        os_name: product_name,
        os_version,
        cpu_name: cpu_name.trim().to_string(),
        logical_cores,
        total_ram_mb,
        available_ram_mb,
        memory_load_percent,
        gpus,
        drives,
        live_gpu_usage,
        advisories,
        readiness_level,
    })
}

/// Queries live NVIDIA VRAM usage & utilization cleanly without blocking display/GPU drivers.
pub fn query_live_gpu_usage() -> Option<GpuLiveUsage> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let out = std::process::Command::new("nvidia-smi")
            .args([
                "--query-gpu=memory.used,memory.total,utilization.gpu",
                "--format=csv,noheader,nounits",
            ])
            .creation_flags(0x0800_0000)
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let line = String::from_utf8_lossy(&out.stdout)
            .lines()
            .next()?
            .trim()
            .to_string();
        let parts: Vec<&str> = line.split(',').map(str::trim).collect();
        if parts.len() >= 3 {
            let used = parts[0].parse::<u64>().ok()?;
            let total = parts[1].parse::<u64>().ok()?;
            let util = parts[2].parse::<u64>().unwrap_or(0);
            return Some(GpuLiveUsage {
                vram_used_mb: used,
                vram_total_mb: total,
                gpu_util_percent: util,
            });
        }
        None
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Queries live WorkingSet RAM (in MB) for a specific child sidecar PID on Windows.
pub fn query_process_working_set_mb(pid: u32) -> Option<u64> {
    if pid == 0 {
        return None;
    }
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::ProcessStatus::{
            GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
        };
        use windows::Win32::System::Threading::{
            OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
        };
        unsafe {
            let handle = OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ,
                false,
                pid,
            )
            .ok()?;
            let mut counters = PROCESS_MEMORY_COUNTERS::default();
            let cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
            let ok = GetProcessMemoryInfo(handle, &mut counters, cb).is_ok();
            let _ = CloseHandle(handle);
            if ok {
                Some((counters.WorkingSetSize as u64) / (1024 * 1024))
            } else {
                None
            }
        }
    }
    #[cfg(not(windows))]
    {
        None
    }
}

#[cfg(windows)]
fn utf16_slice_to_string(slice: &[u16]) -> String {
    let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
    String::from_utf16_lossy(&slice[..end]).trim().to_string()
}

#[cfg(windows)]
fn vendor_name(vendor_id: u32) -> String {
    match vendor_id {
        0x10DE => "NVIDIA".to_string(),
        0x1002 | 0x1022 => "AMD".to_string(),
        0x8086 => "Intel".to_string(),
        other => format!("0x{:04X}", other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collects_hardware_profile_without_error() {
        let profile = collect_hardware_profile().expect("hardware profile");
        assert!(profile.logical_cores >= 1);
        assert!(!profile.cpu_name.is_empty());
        #[cfg(windows)]
        {
            assert!(profile.total_ram_mb > 0);
            assert!(!profile.drives.is_empty());
        }
    }
}
