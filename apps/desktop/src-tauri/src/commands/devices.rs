use crate::devices::{discover_audio_devices, AudioDeviceInventory};
use crate::error::AppResult;

#[tauri::command]
pub fn list_audio_devices() -> AppResult<AudioDeviceInventory> {
    discover_audio_devices()
}
