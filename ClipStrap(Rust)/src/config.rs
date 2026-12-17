use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

pub const MOD_ALT: u32 = 0x0001;
pub const MOD_CONTROL: u32 = 0x0002;
pub const MOD_SHIFT: u32 = 0x0004;
pub const MOD_WIN: u32 = 0x0008;
pub const MOD_NOREPEAT: u32 = 0x4000;

pub fn env_dir(name: &str) -> PathBuf {
    std::env::var_os(name).map(PathBuf::from).unwrap_or_default()
}

pub fn data_dir() -> PathBuf {
    env_dir("APPDATA").join("ClipStrap")
}

pub fn default_clip_folder() -> PathBuf {
    env_dir("USERPROFILE").join("Videos").join("ClipStrap")
}

pub fn config_file() -> PathBuf {
    data_dir().join("config.json")
}

pub fn ensure_data() -> PathBuf {
    let dir = data_dir();
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn ensure_dir(path: &Path) {
    let _ = fs::create_dir_all(path);
}

/// Files packed into the exe and unpacked next to the config, so the app stays one file
/// and the user can still replace either of them on disk.
pub fn asset_bytes(file_name: &str) -> Option<&'static [u8]> {
    match file_name.to_ascii_lowercase().as_str() {
        "asta.png" => Some(include_bytes!("../assets/asta.png")),
        "notify.wav" => Some(include_bytes!("../assets/notify.wav")),
        "app.ico" => Some(include_bytes!("../assets/app.ico")),
        _ => None,
    }
}

pub fn extract_asset(file_name: &str) -> Option<String> {
    let dir = ensure_data();
    let target = dir.join(file_name);
    if target.exists() {
        return Some(target.to_string_lossy().into_owned());
    }
    let bytes = asset_bytes(file_name)?;
    if fs::write(&target, bytes).is_ok() {
        Some(target.to_string_lossy().into_owned())
    } else if target.exists() {
        Some(target.to_string_lossy().into_owned())
    } else {
        None
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct AppConfig {
    // clip length kept in the shadow buffer, in seconds
    pub clip_seconds: i32,
    pub fps: i32,
    // low | balanced | high | ultra
    pub quality: String,
    // auto | h264_nvenc | h264_amf | h264_qsv | libx264
    pub encoder: String,
    // resolved at first run, e.g. "h264_qsv+hwdl"
    pub encoder_profile: String,
    // keep a second buffer without the pointer, so the no-cursor hotkey is instant too
    pub keep_clean_buffer: bool,
    // full | window
    pub capture_mode: String,
    pub display_index: i32,
    // dshow device name, empty means no audio at all
    pub audio_device: String,
    pub clip_folder: String,
    pub hotkey_clip: String,
    pub hotkey_clip_no_cursor: String,
    pub hotkey_record: String,
    // stamp the image into every saved clip
    pub watermark: bool,
    // the packaged default is asta.png; a picked image is stored under its own name in Data
    pub watermark_file: String,
    // stamped box in frame pixels; 0 width means "not set", which falls back to bottom left
    pub watermark_x: i32,
    pub watermark_y: i32,
    pub watermark_w: i32,
    pub watermark_h: i32,
    pub play_sound: bool,
    pub start_with_windows: bool,
    pub start_buffer: bool,
    pub ffmpeg_path: String,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            clip_seconds: 30,
            fps: 60,
            quality: "balanced".into(),
            encoder: "auto".into(),
            encoder_profile: String::new(),
            keep_clean_buffer: true,
            capture_mode: "full".into(),
            display_index: 0,
            audio_device: String::new(),
            clip_folder: String::new(),
            hotkey_clip: "F8".into(),
            hotkey_clip_no_cursor: "F7".into(),
            hotkey_record: "F9".into(),
            watermark: true,
            watermark_file: "asta.png".into(),
            watermark_x: 0,
            watermark_y: 0,
            watermark_w: 0,
            watermark_h: 0,
            play_sound: true,
            start_with_windows: false,
            start_buffer: true,
            ffmpeg_path: "ffmpeg".into(),
        }
    }
}

impl AppConfig {
    pub fn load() -> Self {
        ensure_data();
        let file = config_file();
        if let Ok(text) = fs::read_to_string(&file) {
            if let Ok(mut cfg) = serde_json::from_str::<AppConfig>(&text) {
                cfg.normalize();
                return cfg;
            }
        }
        let mut fresh = AppConfig::default();
        fresh.normalize();
        fresh.save();
        fresh
    }

    pub fn normalize(&mut self) {
        self.clip_seconds = self.clip_seconds.clamp(5, 600);
        if self.fps < 15 {
            self.fps = 15; // 15 is the floor the pipeline was built for
        }
        if self.fps > 60 {
            self.fps = 60;
        }
        if !matches!(self.quality.as_str(), "low" | "balanced" | "high" | "ultra") {
            self.quality = "balanced".into();
        }
        if !matches!(self.capture_mode.as_str(), "full" | "window") {
            self.capture_mode = "full".into();
        }
        if self.clip_folder.trim().is_empty() {
            self.clip_folder = default_clip_folder().to_string_lossy().into_owned();
        }
        if self.hotkey_clip.trim().is_empty() {
            self.hotkey_clip = "F8".into();
        }
        if self.hotkey_clip_no_cursor.trim().is_empty() {
            self.hotkey_clip_no_cursor = "F7".into();
        }
        if self.hotkey_record.trim().is_empty() {
            self.hotkey_record = "F9".into();
        }
        if self.ffmpeg_path.trim().is_empty() {
            self.ffmpeg_path = "ffmpeg".into();
        }
        if self.watermark_file.trim().is_empty() {
            self.watermark_file = "asta.png".into();
        }
        // a full path is kept as the file name next to the config, so a moved folder cannot break it
        let name = Path::new(&self.watermark_file)
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "asta.png".into());
        self.watermark_file = if name.is_empty() { "asta.png".into() } else { name };
        // a half-written box is worse than the default, so either all four numbers or none
        if self.watermark_w < 16
            || self.watermark_h < 16
            || self.watermark_x < 0
            || self.watermark_y < 0
        {
            self.watermark_x = 0;
            self.watermark_y = 0;
            self.watermark_w = 0;
            self.watermark_h = 0;
        }
        if self.display_index < 0 {
            self.display_index = 0;
        }
    }

    pub fn save(&self) {
        ensure_data();
        if let Ok(text) = serde_json::to_string_pretty(self) {
            let _ = fs::write(config_file(), text);
        }
    }

    pub fn ensure_clip_folder(&self) -> String {
        let _ = fs::create_dir_all(&self.clip_folder);
        self.clip_folder.clone()
    }
}

// C# Keys enum values we support. The key under Esc is called "`" here, not "Oem3".
const SYMBOLS: &[(u32, &str)] = &[
    (0xBA, ";"),
    (0xBB, "="),
    (0xBC, ","),
    (0xBD, "-"),
    (0xBE, "."),
    (0xBF, "/"),
    (0xC0, "`"),
    (0xDB, "["),
    (0xDC, "\\"),
    (0xDD, "]"),
    (0xDE, "'"),
    (0x20, "Space"),
    (0x09, "Tab"),
    (0x0D, "Enter"),
    (0x1B, "Esc"),
    (0x08, "Backspace"),
    (0x2D, "Insert"),
    (0x2E, "Delete"),
    (0x24, "Home"),
    (0x23, "End"),
    (0x21, "PageUp"),
    (0x22, "PageDown"),
    (0x25, "Left"),
    (0x26, "Up"),
    (0x27, "Right"),
    (0x28, "Down"),
];

pub fn key_name_format(vk: u32) -> String {
    if (0x41..=0x5A).contains(&vk) {
        return ((b'A' + (vk - 0x41) as u8) as char).to_string();
    }
    if (0x30..=0x39).contains(&vk) {
        return ((b'0' + (vk - 0x30) as u8) as char).to_string();
    }
    if (0x70..=0x87).contains(&vk) {
        return format!("F{}", vk - 0x70 + 1);
    }
    for (code, name) in SYMBOLS {
        if *code == vk {
            return (*name).to_string();
        }
    }
    match vk {
        0x0D => "Enter".into(),
        0x1B => "Escape".into(),
        0x2E => "Delete".into(),
        _ => format!("Key{}", vk),
    }
}

pub fn vk_from_name(text: &str) -> Option<u32> {
    let lower = text.to_ascii_lowercase();
    for (code, name) in SYMBOLS {
        if name.eq_ignore_ascii_case(text) {
            return Some(*code);
        }
    }
    match lower.as_str() {
        "return" => return Some(0x0D),
        "escape" => return Some(0x1B),
        "prior" => return Some(0x21),
        "next" => return Some(0x22),
        "oem3" => return Some(0xC0),
        "oemplus" | "add" => return Some(0xBB),
        "oemminus" | "subtract" => return Some(0xBD),
        "oemcomma" => return Some(0xBC),
        "oemperiod" => return Some(0xBE),
        "oemquestion" => return Some(0xBF),
        "oem1" => return Some(0xBA),
        "oem4" => return Some(0xDB),
        "oem5" => return Some(0xDC),
        "oem6" => return Some(0xDD),
        "oem7" => return Some(0xDE),
        "oemtilde" => return Some(0xC0),
        _ => {}
    }
    let chars: Vec<char> = text.chars().collect();
    if chars.len() == 1 {
        let c = chars[0].to_ascii_uppercase();
        if c.is_ascii_uppercase() {
            return Some(0x41 + (c as u32 - 'A' as u32));
        }
        if c.is_ascii_digit() {
            return Some(0x30 + (c as u32 - '0' as u32));
        }
    }
    if lower.len() >= 2 && lower.starts_with('f') {
        if let Ok(n) = lower[1..].parse::<u32>() {
            if (1..=24).contains(&n) {
                return Some(0x70 + n - 1);
            }
        }
    }
    None
}

/// Parses F8, Ctrl+Shift+F8, `, Ctrl+PrintScreen-style text. Adds MOD_NOREPEAT like the C# app.
pub fn parse_hotkey(text: &str) -> Option<(u32, u32)> {
    if text.trim().is_empty() {
        return None;
    }
    let mut modifiers = 0u32;
    let mut key = None;
    for raw in text.split('+').map(|s| s.trim()).filter(|s| !s.is_empty()) {
        match raw.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => {
                modifiers |= MOD_CONTROL;
                continue;
            }
            "alt" => {
                modifiers |= MOD_ALT;
                continue;
            }
            "shift" => {
                modifiers |= MOD_SHIFT;
                continue;
            }
            "win" | "windows" => {
                modifiers |= MOD_WIN;
                continue;
            }
            _ => {}
        }
        key = vk_from_name(raw);
        if key.is_none() {
            return None;
        }
    }
    let vk = key?;
    modifiers |= MOD_NOREPEAT;
    Some((modifiers, vk))
}
