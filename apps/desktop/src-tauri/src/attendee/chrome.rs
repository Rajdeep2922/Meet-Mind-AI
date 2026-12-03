use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

use serde::Serialize;
use serde_json::Value;

use crate::error::{AppError, AppResult};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChromeProfileDto {
    pub profile_dir: String,
    pub display_name: String,
    pub email: Option<String>,
    pub gaia_name: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChromeDiscoveryReport {
    pub chrome_installed: bool,
    pub chrome_path: Option<String>,
    pub extension_dir: String,
    pub profiles: Vec<ChromeProfileDto>,
}

pub fn discover_chrome_exe() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(pf) = env::var("ProgramFiles") {
        candidates.push(PathBuf::from(pf).join("Google").join("Chrome").join("Application").join("chrome.exe"));
    }
    if let Ok(pf86) = env::var("ProgramFiles(x86)") {
        candidates.push(PathBuf::from(pf86).join("Google").join("Chrome").join("Application").join("chrome.exe"));
    }
    if let Ok(la) = env::var("LOCALAPPDATA") {
        candidates.push(PathBuf::from(la).join("Google").join("Chrome").join("Application").join("chrome.exe"));
    }
    candidates.into_iter().find(|p| p.is_file())
}

pub fn default_chrome_user_data_dir() -> Option<PathBuf> {
    env::var("LOCALAPPDATA")
        .ok()
        .map(|la| PathBuf::from(la).join("Google").join("Chrome").join("User Data"))
        .filter(|p| p.is_dir())
}

pub fn resolve_extension_dir() -> PathBuf {
    if let Ok(exe) = env::current_exe() {
        for anc in exe.ancestors().skip(1).take(7) {
            let candidate = anc.join("extensions").join("meetmind-chrome");
            if candidate.join("manifest.json").is_file() {
                return candidate;
            }
        }
    }
    if let Ok(cwd) = env::current_dir() {
        for anc in cwd.ancestors().take(5) {
            let candidate = anc.join("extensions").join("meetmind-chrome");
            if candidate.join("manifest.json").is_file() {
                return candidate;
            }
        }
    }
    PathBuf::from(r"extensions\meetmind-chrome")
}

pub fn list_chrome_profiles() -> Vec<ChromeProfileDto> {
    let Some(ud) = default_chrome_user_data_dir() else {
        return Vec::new();
    };
    let local_state_path = ud.join("Local State");
    let Ok(raw) = fs::read_to_string(local_state_path) else {
        return Vec::new();
    };
    let Ok(parsed) = serde_json::from_str::<Value>(&raw) else {
        return Vec::new();
    };
    let Some(info_cache) = parsed
        .get("profile")
        .and_then(|p| p.get("info_cache"))
        .and_then(|c| c.as_object())
    else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for (dir_name, meta) in info_cache {
        let display_name = meta
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or(dir_name)
            .to_string();
        let email = meta
            .get("user_name")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let gaia_name = meta
            .get("gaia_name")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        out.push(ChromeProfileDto {
            profile_dir: dir_name.clone(),
            display_name,
            email,
            gaia_name,
        });
    }

    out.sort_by(|a, b| {
        let a_def = a.profile_dir == "Default";
        let b_def = b.profile_dir == "Default";
        b_def
            .cmp(&a_def)
            .then_with(|| a.display_name.to_lowercase().cmp(&b.display_name.to_lowercase()))
    });
    out
}

pub fn discover_chrome_environment() -> ChromeDiscoveryReport {
    let chrome = discover_chrome_exe();
    let ext = resolve_extension_dir();
    ChromeDiscoveryReport {
        chrome_installed: chrome.is_some(),
        chrome_path: chrome.map(|p| p.to_string_lossy().to_string()),
        extension_dir: ext.to_string_lossy().to_string(),
        profiles: list_chrome_profiles(),
    }
}

/// Validates and normalizes a Google Meet URL, bare meeting code (`abc-defg-hij`),
/// scheme-less URL (`meet.google.com/abc-defg-hij`), `/lookup/...`, `/new`, or pasted invite text.
/// Returns `(canonical_url, lowercase_meet_code)`.
pub fn normalize_meet_url(raw: &str) -> AppResult<(String, String)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AppError::Validation("Google Meet URL or code is required.".to_string()));
    }

    // 1. Scan for `meet.google.com/` anywhere in pasted text (case-insensitive)
    let lower = trimmed.to_lowercase();
    if let Some(idx) = lower.find("meet.google.com/") {
        let after_host = &trimmed[idx + "meet.google.com/".len()..];
        let token = after_host
            .split(|c: char| c.is_whitespace() || matches!(c, '?' | '#' | '"' | '\'' | '<' | '>' | ')' | ','))
            .next()
            .unwrap_or("")
            .trim_end_matches('/');

        if is_valid_meet_code(token) {
            let code = token.to_lowercase();
            return Ok((format!("https://meet.google.com/{}", code), code));
        }
        if let Some(slug) = token.strip_prefix("lookup/") {
            let clean_slug = slug.trim();
            if !clean_slug.is_empty()
                && clean_slug.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
            {
                return Ok((
                    format!("https://meet.google.com/lookup/{}", clean_slug),
                    "*".to_string(),
                ));
            }
        }
        if token.eq_ignore_ascii_case("new") {
            return Ok(("https://meet.google.com/new".to_string(), "*".to_string()));
        }
        return Err(AppError::Validation(format!(
            "Invalid Google Meet path '{}' (expected meet.google.com/xxx-xxxx-xxx).",
            token
        )));
    }

    // 2. Reject explicit non-Meet URLs clearly
    if lower.contains("://") {
        return Err(AppError::Validation(
            "Only Google Meet links (meet.google.com/...) are supported.".to_string(),
        ));
    }

    // 3. Scan whitespace/punctuation tokens for a bare xxx-xxxx-xxx meeting code
    for tok in trimmed.split(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '(' | ')' | '"' | '\'')) {
        let clean = tok.trim_matches('/');
        if is_valid_meet_code(clean) {
            let code = clean.to_lowercase();
            return Ok((format!("https://meet.google.com/{}", code), code));
        }
    }

    Err(AppError::Validation(
        "Enter a valid Google Meet link (meet.google.com/xxx-xxxx-xxx) or 10-letter code (xxx-xxxx-xxx)."
            .to_string(),
    ))
}

fn is_valid_meet_code(s: &str) -> bool {
    let parts: Vec<&str> = s.split('-').collect();
    if parts.len() != 3 {
        return false;
    }
    let lengths_ok = parts[0].len() == 3 && parts[1].len() == 4 && parts[2].len() == 3;
    lengths_ok
        && parts
            .iter()
            .all(|p| p.chars().all(|c| c.is_ascii_alphabetic()))
}

/// Opens `meet_url` directly inside the user's selected existing logged-in Chrome profile
/// (no separate `--user-data-dir`, no credentials stored in MeetMind).
pub fn open_meet_in_chrome_profile(profile_dir: &str, meet_url: &str) -> AppResult<()> {
    let chrome_exe = discover_chrome_exe().ok_or_else(|| {
        AppError::NotFound("Google Chrome (chrome.exe) was not found in standard Windows directories.".to_string())
    })?;

    let mut cmd = Command::new(&chrome_exe);
    if !profile_dir.trim().is_empty() {
        cmd.arg(format!("--profile-directory={}", profile_dir.trim()));
    }
    cmd.arg(meet_url);

    cmd.spawn().map_err(|e| {
        AppError::Platform(format!(
            "Failed launching Chrome ({}): {}",
            chrome_exe.display(),
            e
        ))
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_meet_urls_and_rejects_invalid_hosts() {
        let (url, code) = normalize_meet_url("https://meet.google.com/Abc-DefG-HiJ?authuser=1")
            .expect("valid url");
        assert_eq!(code, "abc-defg-hij");
        assert_eq!(url, "https://meet.google.com/abc-defg-hij");

        let (url_no_scheme, code_no_scheme) =
            normalize_meet_url("meet.google.com/abc-defg-hij").expect("scheme-less url");
        assert_eq!(code_no_scheme, "abc-defg-hij");
        assert_eq!(url_no_scheme, "https://meet.google.com/abc-defg-hij");

        let (url_invite, code_invite) =
            normalize_meet_url("Join video call: https://meet.google.com/abc-defg-hij?hs=224")
                .expect("invite snippet");
        assert_eq!(code_invite, "abc-defg-hij");
        assert_eq!(url_invite, "https://meet.google.com/abc-defg-hij");

        let (url_new, code_new) = normalize_meet_url("https://meet.google.com/new").expect("new meet");
        assert_eq!(code_new, "*");
        assert_eq!(url_new, "https://meet.google.com/new");

        let (url2, code2) = normalize_meet_url("xyz-mnop-qrs").expect("valid bare code");
        assert_eq!(code2, "xyz-mnop-qrs");
        assert_eq!(url2, "https://meet.google.com/xyz-mnop-qrs");

        assert!(normalize_meet_url("https://zoom.us/j/123456").is_err());
        assert!(normalize_meet_url("https://meet.google.com/invalid").is_err());
    }
}
