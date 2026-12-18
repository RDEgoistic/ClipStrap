use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::config::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EncoderProfile {
    pub encoder: String,
    pub download: bool,
}

impl EncoderProfile {
    pub fn parse(text: &str) -> Self {
        if text.trim().is_empty() {
            return Self {
                encoder: "h264_qsv".into(),
                download: true,
            };
        }
        let parts: Vec<&str> = text
            .split('+')
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect();
        let encoder = parts.first().copied().unwrap_or("h264_qsv").to_string();
        let download = parts
            .get(1)
            .map(|s| s.eq_ignore_ascii_case("hwdl"))
            .unwrap_or(false);
        Self { encoder, download }
    }
}

impl std::fmt::Display for EncoderProfile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}{}", self.encoder, if self.download { "+hwdl" } else { "" })
    }
}

pub const PROBE_QUALITY: i32 = 25;

static ENCODER_CACHE: OnceLock<Mutex<HashMap<String, HashSet<String>>>> = OnceLock::new();

pub fn resolve(configured: &str) -> String {
    for candidate in [configured, "ffmpeg"] {
        if candidate.trim().is_empty() {
            continue;
        }
        if candidate.contains('\\') || candidate.contains('/') {
            if std::path::Path::new(candidate).is_file() {
                return std::path::absolute(candidate)
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_else(|_| candidate.to_string());
            }
            continue;
        }
        if let Some(found) = find_on_path(candidate) {
            return found.to_string_lossy().into_owned();
        }
    }
    for probe in common_locations() {
        if probe.is_file() {
            return probe.to_string_lossy().into_owned();
        }
    }
    configured.to_string()
}

fn common_locations() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            out.push(dir.join("ffmpeg.exe"));
        }
    }
    let local = env_dir("LOCALAPPDATA");
    out.push(local.join("Microsoft").join("WinGet").join("Links").join("ffmpeg.exe"));
    out.push(PathBuf::from("C:\\ffmpeg\\bin\\ffmpeg.exe"));
    out.push(PathBuf::from("C:\\Program Files\\ffmpeg\\bin\\ffmpeg.exe"));
    out.push(PathBuf::from("C:\\ProgramData\\chocolatey\\bin\\ffmpeg.exe"));
    out
}

fn find_on_path(exe: &str) -> Option<PathBuf> {
    let exe_name = if exe.to_ascii_lowercase().ends_with(".exe") {
        exe.to_string()
    } else {
        format!("{}.exe", exe)
    };
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let full = dir.join(&exe_name);
        if full.is_file() {
            return Some(full);
        }
    }
    None
}

pub fn run(exe: &str, args: &[String], timeout_ms: u64) -> (bool, String) {
    use std::os::windows::process::CommandExt;
    let mut cmd = Command::new(exe);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(0x08000000); // CREATE_NO_WINDOW

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return (false, format!("could not start {}: {}", exe, e)),
    };

    let mut out_pipe = child.stdout.take();
    let mut err_pipe = child.stderr.take();
    let out_thread = std::thread::spawn(move || {
        let mut s = String::new();
        if let Some(p) = out_pipe.as_mut() {
            let _ = p.read_to_string(&mut s);
        }
        s
    });
    let err_thread = std::thread::spawn(move || {
        let mut s = String::new();
        if let Some(p) = err_pipe.as_mut() {
            let _ = p.read_to_string(&mut s);
        }
        s
    });

    let start = Instant::now();
    let mut status = None;
    let mut timed_out = false;
    loop {
        match child.try_wait() {
            Ok(Some(st)) => {
                status = Some(st);
                break;
            }
            Ok(None) => {
                if start.elapsed().as_millis() as u64 >= timeout_ms {
                    let _ = child.kill();
                    let _ = child.wait();
                    timed_out = true;
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(_) => break,
        }
    }

    let stdout = out_thread.join().unwrap_or_default();
    let stderr = err_thread.join().unwrap_or_default();
    if timed_out {
        return (false, format!("timed out after {}ms", timeout_ms));
    }
    let text = format!("{}{}", stdout, stderr).trim().to_string();
    match status {
        Some(st) => (st.success(), text),
        None => (false, text),
    }
}

pub fn available_encoders(exe: &str) -> HashSet<String> {
    let cache = ENCODER_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(map) = cache.lock() {
        if let Some(set) = map.get(exe) {
            return set.clone();
        }
    }
    let mut set = HashSet::new();
    let args = vec![
        "-hide_banner".to_string(),
        "-encoders".to_string(),
    ];
    let (_, output) = run(exe, &args, 20000);
    for line in output.lines() {
        for token in line.split_whitespace() {
            let t = token.trim();
            let ok = t == "libx264"
                || ((t.starts_with("h264_") || t.starts_with("hevc_"))
                    && t.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'));
            if ok {
                set.insert(t.to_string());
            }
        }
    }
    if let Ok(mut map) = cache.lock() {
        map.insert(exe.to_string(), set.clone());
    }
    set
}

fn find_video_dimensions(output: &str) -> Option<(i32, i32)> {
    let start = output.find("Video:")?;
    let bytes = output.as_bytes();
    let mut i = start + 6;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() && (i == 0 || !bytes[i - 1].is_ascii_digit()) {
            let n1_start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            let n1_len = i - n1_start;
            if (2..=5).contains(&n1_len) && i < bytes.len() && bytes[i] == b'x' {
                i += 1;
                let n2_start = i;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                let n2_len = i - n2_start;
                let ends_clean = i >= bytes.len() || !bytes[i].is_ascii_digit();
                if (2..=5).contains(&n2_len) && ends_clean {
                    let w: i32 = output[n1_start..n1_start + n1_len].parse().ok()?;
                    let h: i32 = output[n2_start..n2_start + n2_len].parse().ok()?;
                    return Some((w, h));
                }
            }
            continue;
        }
        i += 1;
    }
    None
}

/// Pixels of the first video stream, or None when the file will not open.
pub fn frame_size(exe: &str, file: &str) -> Option<(i32, i32)> {
    let args: Vec<String> = [
        "-hide_banner",
        "-i",
        file,
        "-map",
        "0:v:0",
        "-frames:v",
        "1",
        "-f",
        "null",
        "-",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let (_, output) = run(exe, &args, 60000);
    find_video_dimensions(&output)
}

/// True when this ffmpeg has the gfxcapture filter (Windows Graphics Capture, per-window).
pub fn has_gfx_capture(exe: &str) -> bool {
    let cache = ENCODER_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let key = format!("{}|gfxcapture", exe);
    if let Ok(map) = cache.lock() {
        if let Some(set) = map.get(&key) {
            return set.contains("yes");
        }
    }
    let args: Vec<String> = ["-hide_banner", "-filters"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let (_, output) = run(exe, &args, 20000);
    let found = output.lines().any(|line| {
        line.split_whitespace().any(|token| token == "gfxcapture")
    });
    let mut set = HashSet::new();
    if found {
        set.insert("yes".to_string());
    }
    if let Ok(mut map) = cache.lock() {
        map.insert(key, set);
    }
    found
}

pub fn has_desktop_duplication(exe: &str) -> bool {
    let args: Vec<String> = [
        "-hide_banner",
        "-loglevel",
        "error",
        "-f",
        "lavfi",
        "-i",
        "ddagrab=framerate=30",
        "-frames:v",
        "1",
        "-f",
        "null",
        "-",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    run(exe, &args, 20000).0
}

pub fn list_audio_devices(exe: &str) -> Vec<String> {
    let args: Vec<String> = [
        "-hide_banner",
        "-list_devices",
        "true",
        "-f",
        "dshow",
        "-i",
        "dummy",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let (_, output) = run(exe, &args, 20000);
    let mut devices: Vec<String> = Vec::new();
    for line in output.lines() {
        let mut rest = line;
        while let Some(a) = rest.find('"') {
            rest = &rest[a + 1..];
            let Some(b) = rest.find('"') else {
                break;
            };
            let name = &rest[..b];
            rest = &rest[b + 1..];
            if rest.trim_start().starts_with("(audio)") && !name.is_empty() && !devices.iter().any(|d| d == name) {
                devices.push(name.to_string());
            }
        }
    }
    devices
}

/// Candidate encoder/filter combinations, most efficient first.
pub fn candidates(requested: &str) -> Vec<EncoderProfile> {
    let requested = requested.trim();
    let requested = if requested.is_empty() { "auto" } else { requested };
    if requested.eq_ignore_ascii_case("auto") {
        // Dedicated encode blocks first, then the integrated ones, CPU last.
        return vec![
            EncoderProfile { encoder: "h264_nvenc".into(), download: false },
            EncoderProfile { encoder: "h264_nvenc".into(), download: true },
            EncoderProfile { encoder: "h264_amf".into(), download: false },
            EncoderProfile { encoder: "h264_amf".into(), download: true },
            EncoderProfile { encoder: "h264_qsv".into(), download: true },
            EncoderProfile { encoder: "libx264".into(), download: true },
        ];
    }
    let mut out = Vec::new();
    if requested == "h264_nvenc" || requested == "h264_amf" {
        out.push(EncoderProfile { encoder: requested.into(), download: false });
    }
    out.push(EncoderProfile { encoder: requested.into(), download: true });
    out
}

pub fn quality_value(quality: &str, _encoder: &str) -> i32 {
    match quality {
        "ultra" => 16,
        "high" => 20,
        "low" => 30,
        _ => 25,
    }
}

pub fn filter_args(profile: &EncoderProfile, hardware_frames: bool) -> Vec<String> {
    if !hardware_frames || !profile.download {
        return Vec::new();
    }
    if profile.encoder == "libx264" {
        vec!["-vf".into(), "hwdownload,format=bgra,format=nv12".into()]
    } else {
        vec!["-vf".into(), "hwdownload,format=bgra".into()]
    }
}

pub fn video_args(profile: &EncoderProfile, quality: &str) -> Vec<String> {
    let q = quality_value(quality, &profile.encoder).to_string();
    let list: Vec<&str> = match profile.encoder.as_str() {
        // -bf 0 and a shallow async depth keep the encoder queue small and make segment
        // splices exact, which is what keeps the buffer cheap and the clips clean.
        "h264_nvenc" => vec![
            "-c:v", "h264_nvenc", "-preset", "p4", "-tune", "hq", "-rc", "vbr", "-cq", &q,
            "-b:v", "0", "-rc-lookahead", "0", "-bf", "0",
        ],
        "h264_amf" => vec![
            "-c:v", "h264_amf", "-quality", "speed", "-rc", "cqp", "-qp_i", &q, "-qp_p", &q,
            "-bf", "0",
        ],
        "h264_qsv" => vec![
            "-c:v", "h264_qsv", "-preset", "veryfast", "-global_quality", &q, "-look_ahead", "0",
            "-async_depth", "1", "-bf", "0",
        ],
        // one thread and ultrafast: the shadow buffer keeps up at 15-60 fps on a single core
        _ => vec![
            "-c:v", "libx264", "-preset", "ultrafast", "-threads", "1", "-crf", &q, "-pix_fmt",
            "nv12", "-bf", "0",
        ],
    };
    list.into_iter().map(|s| s.to_string()).collect()
}

fn first_line(text: &str) -> String {
    if text.trim().is_empty() {
        return String::new();
    }
    let line = text.lines().next().unwrap_or("").trim();
    if line.chars().count() > 160 {
        line.chars().take(160).collect()
    } else {
        line.to_string()
    }
}

/// Finds an encoder that really produces video on this machine.
pub fn probe(exe: &str, requested: &str, quality: &str) -> (EncoderProfile, String) {
    let mut log = String::new();
    let encoders = available_encoders(exe);
    let tmp = std::env::temp_dir().join(format!("clipstrap-probe-{}.mp4", std::process::id()));

    for profile in candidates(requested) {
        if !encoders.is_empty() && !encoders.contains(&profile.encoder) {
            log.push_str(&format!("{}: not built into this ffmpeg\n", profile));
            continue;
        }
        let mut args: Vec<String> = vec![
            "-hide_banner".into(),
            "-loglevel".into(),
            "error".into(),
            "-y".into(),
            "-f".into(),
            "lavfi".into(),
            "-i".into(),
            "ddagrab=framerate=30:draw_mouse=0".into(),
        ];
        args.extend(filter_args(&profile, true));
        args.extend(video_args(&profile, quality));
        args.extend(["-t", "2", "-an"].iter().map(|s| s.to_string()));
        args.push(tmp.to_string_lossy().into_owned());

        let (ok, output) = run(exe, &args, 30000);
        let size = std::fs::metadata(&tmp).map(|m| m.len()).unwrap_or(0);
        let _ = std::fs::remove_file(&tmp);

        if ok && size > 10_000 {
            log.push_str(&format!("{}: ok ({} KB in 2s)\n", profile, size / 1024));
            return (profile, log);
        }
        log.push_str(&format!("{}: failed {}\n", profile, first_line(&output)));
    }
    (
        EncoderProfile { encoder: "libx264".into(), download: true },
        log,
    )
}
