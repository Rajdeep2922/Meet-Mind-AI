use crate::error::AppResult;
use crate::hardware::{collect_hardware_profile, HardwareProfile};

#[tauri::command]
pub fn get_hardware_profile() -> AppResult<HardwareProfile> {
    collect_hardware_profile()
}
