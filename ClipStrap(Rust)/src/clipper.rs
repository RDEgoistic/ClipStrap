use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use crate::config::*;
use crate::ffmpeg::{self, EncoderProfile};
use crate::native;
use crate::watermark;

#[derive(Clone, Debug)]
pub struct SegFile {
    pub path: PathBuf,
    pub name: String,
    pub modified: SystemTime,
    pub len: u64,
}

impl SegFile {
    pub fn full_name(&self) -> String {
        self.path.to_string_lossy().into_owned()
    }
}

/// Turns the on-disk segment ring into a finished clip. The concat itself is stream-copied,
/// so saving only re-encodes for a damaged segment or for the watermark pass.
pub fn save_clip(
    ffmpeg: &str,
    cfg: &AppConfig,
    ring_dir: &str,
    seconds: Option<i32>,
    prefix: &str,
) -> (Option<String>, String) {
    let want = (seconds.unwrap_or(cfg.clip_seconds)).max(2);
    let segments = segment_files(ring_dir);
    if segments.is_empty() {
        return (None, "shadow buffer is still filling up".into());
    }

    let need = ((want as f64) / 2.0).ceil() as usize;
    let need = need.max(1);
    let skip = segments.len().saturating_sub(need);
    let chosen: Vec<SegFile> = segments[skip..].to_vec();

    let out_path = build_output_path(cfg, prefix);
    let work = if cfg.watermark { temp_path(&out_path) } else { out_path.clone() };
    let (mut ok, mut log) = concat(ffmpeg, &chosen, &work, true);

    if !ok && chosen.len() > 1 {
        // the newest segment can be mid-write; drop it and try once more
        let shorter = &chosen[..chosen.len() - 1];
        let res = concat(ffmpeg, shorter, &work, true);
        ok = res.0;
        log = res.1;
    }
    if !ok {
        let res = concat(ffmpeg, &chosen, &work, false);
        ok = res.0;
        log = res.1;
    }
    if !ok {
        return (None, first_line(&log));
    }

    if cfg.watermark && !stamp(ffmpeg, cfg, &work, &out_path) {
        // stamping failed: keep the clean copy rather than losing the clip
        move_overwrite(&work, &out_path);
        let path = if Path::new(&out_path).is_file() { Some(out_path) } else { None };
        return (path, "watermark pass failed, saved without it".into());
    }
    if cfg.watermark {
        let _ = fs::remove_file(&work);
    }
    (Some(out_path), String::new())
}

pub fn finalize_recording(ffmpeg: &str, cfg: &AppConfig, record_dir: &str) -> (Option<String>, String) {
    let segments = segment_files(record_dir);
    if segments.is_empty() {
        return (None, "nothing was recorded".into());
    }

    let out_path = build_output_path(cfg, "Recording");
    let work = if cfg.watermark { temp_path(&out_path) } else { out_path.clone() };
    let (mut ok, mut log) = concat(ffmpeg, &segments, &work, true);
    if !ok && segments.len() > 1 {
        let res = concat(ffmpeg, &segments[..segments.len() - 1], &work, true);
        ok = res.0;
        log = res.1;
    }
    if !ok {
        return (None, first_line(&log));
    }

    for segment in &segments {
        let _ = fs::remove_file(&segment.path);
    }

    if cfg.watermark && !stamp(ffmpeg, cfg, &work, &out_path) {
        move_overwrite(&work, &out_path);
        if Path::new(&out_path).is_file() {
            return (Some(out_path), String::new());
        }
        return (None, "watermark pass failed".into());
    }
    if cfg.watermark {
        let _ = fs::remove_file(&work);
    }
    (Some(out_path), String::new())
}

fn move_overwrite(from: &str, to: &str) {
    if fs::rename(from, to).is_ok() {
        return;
    }
    let _ = fs::copy(from, to);
    let _ = fs::remove_file(from);
}

/// Second pass that burns the corner image in. Only the save pays for it.
fn stamp(ffmpeg: &str, cfg: &AppConfig, source: &str, output: &str) -> bool {
    let image = watermark::ensure_file(Some(cfg));
    if !Path::new(&image).is_file() {
        return false;
    }

    // the stored box is in frame pixels, so it is only valid for the size it was picked on;
    // a clip from another resolution or capture mode gets the same box scaled to fit
    let Some((fw, fh)) = ffmpeg::frame_size(ffmpeg, source) else {
        return false;
    };
    let wm_box = watermark::resolve_box(cfg, fw, fh);

    let profile = EncoderProfile::parse(&cfg.encoder_profile);
    let mut args: Vec<String> = vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-y".into(),
        "-i".into(),
        source.into(),
    ];
    args.extend(watermark::filter_complex(&image, wm_box));
    args.extend(ffmpeg::video_args(&profile, &cfg.quality));
    args.extend(
        ["-c:a", "copy", "-movflags", "+faststart", output]
            .iter()
            .map(|s| s.to_string()),
    );

    let (ok, _) = ffmpeg::run(ffmpeg, &args, 900000);
    let produced = fs::metadata(output).map(|m| m.len() > 4096).unwrap_or(false);
    if ok && produced {
        return true;
    }
    let _ = fs::remove_file(output);
    false
}

/// Half-written clips from a crash or a hard shutdown; nobody wants those listed.
pub fn cleanup_partials(folder: &str) {
    if let Ok(entries) = fs::read_dir(folder) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.ends_with(".part.mp4") {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

fn temp_path(final_path: &str) -> String {
    let p = Path::new(final_path);
    let stem = p
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let parent = p.parent().map(|s| s.to_path_buf()).unwrap_or_default();
    parent.join(format!("{}.part.mp4", stem)).to_string_lossy().into_owned()
}

/// Ring segments wrap their file names, so write order is the only reliable order.
pub fn segment_files(dir: &str) -> Vec<SegFile> {
    let mut list = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return list;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !(name.starts_with("seg_") && name.ends_with(".mkv")) {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() || meta.len() <= 8192 {
            continue;
        }
        let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        list.push(SegFile {
            path: entry.path(),
            name,
            modified,
            len: meta.len(),
        });
    }
    list.sort_by(|a, b| {
        a.modified
            .cmp(&b.modified)
            .then_with(|| a.name.cmp(&b.name))
    });
    list
}

fn build_output_path(cfg: &AppConfig, prefix: &str) -> String {
    let folder = cfg.ensure_clip_folder();
    let stamp = native::timestamp(' ');
    let mut path = PathBuf::from(&folder).join(format!("{} {}.mp4", prefix, stamp));
    let mut suffix = 2;
    while path.exists() {
        path = PathBuf::from(&folder).join(format!("{} {} ({}).mp4", prefix, stamp, suffix));
        suffix += 1;
    }
    path.to_string_lossy().into_owned()
}

pub fn concat(ffmpeg: &str, files: &[SegFile], out_path: &str, copy: bool) -> (bool, String) {
    if files.is_empty() {
        return (false, "no segments to write".into());
    }
    let dir = ensure_data();
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let unique = COUNTER.fetch_add(1, Ordering::SeqCst);
    let nanos = std::time::SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let list_path = dir.join(format!("concat-{}-{}-{}.txt", std::process::id(), nanos, unique));

    let mut body = String::new();
    for file in files {
        let path = file.full_name().replace('\\', "/").replace('\'', "'\\''");
        body.push_str(&format!("file '{}'\n", path));
    }
    if fs::write(&list_path, body).is_err() {
        return (false, "could not write the concat list".into());
    }

    let mut args: Vec<String> = vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-y".into(),
        "-f".into(),
        "concat".into(),
        "-safe".into(),
        "0".into(),
        "-i".into(),
        list_path.to_string_lossy().into_owned(),
    ];
    if copy {
        args.extend(["-c", "copy", "-movflags", "+faststart"].iter().map(|s| s.to_string()));
    } else {
        args.extend(
            [
                "-c:v", "libx264", "-preset", "veryfast", "-crf", "20", "-pix_fmt", "yuv420p",
                "-c:a", "aac", "-b:a", "160k", "-movflags", "+faststart",
            ]
            .iter()
            .map(|s| s.to_string()),
        );
    }
    args.push(out_path.to_string());

    let (ok, output) = ffmpeg::run(ffmpeg, &args, 300000);
    let _ = fs::remove_file(&list_path);

    let produced = fs::metadata(out_path).map(|m| m.len() > 4096).unwrap_or(false);
    (ok && produced, output)
}

fn first_line(text: &str) -> String {
    if text.trim().is_empty() {
        return "ffmpeg failed without output".into();
    }
    let line = text.lines().next().unwrap_or("").trim();
    if line.chars().count() > 200 {
        line.chars().take(200).collect()
    } else {
        line.to_string()
    }
}
