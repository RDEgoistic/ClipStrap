use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::HANDLE;

use crate::clipper;
use crate::config::*;
use crate::ffmpeg::{self, EncoderProfile};
use crate::native::{self, Job};

pub const RING_SEGMENT_SECONDS: i32 = 2;
pub const RECORD_SEGMENT_SECONDS: i32 = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CaptureRegion {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub output_index: i32,
    pub from_window: bool,
    pub hwnd: u64,
}

impl std::fmt::Display for CaptureRegion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "output {} {}x{}+{}+{}{}",
            self.output_index,
            self.width,
            self.height,
            self.x,
            self.y,
            if self.from_window { " (window)" } else { "" }
        )
    }
}

pub struct Resolved {
    pub region: CaptureRegion,
    pub note: String,
    pub roblox_found: bool,
}

fn full_region(index: usize, screens: &[native::Screen]) -> CaptureRegion {
    let full = &screens[index];
    CaptureRegion {
        x: 0,
        y: 0,
        width: full.width & !1,
        height: full.height & !1,
        output_index: index as i32,
        from_window: false,
        hwnd: 0,
    }
}

pub fn resolve(cfg: &AppConfig) -> Resolved {
    let screens = native::screens();
    let mut index = cfg.display_index.clamp(0, screens.len() as i32 - 1) as usize;

    if cfg.capture_mode == "window" {
        let hwnd = native::find_roblox_window();
        if hwnd.is_null() {
            return Resolved {
                region: full_region(index, &screens),
                note: "Roblox Not Found".into(),
                roblox_found: false,
            };
        }
        if let Some(rect) = native::get_visible_bounds(hwnd) {
            let cx = (rect.left + rect.right) / 2;
            let cy = (rect.top + rect.bottom) / 2;
            let idx = native::screen_from_point(cx, cy);
            index = idx;
            let screen = &screens[idx];
            let mut x = rect.left - screen.left;
            let mut y = rect.top - screen.top;
            let mut w = rect.width();
            let mut h = rect.height();
            x = x.clamp(0, (screen.width - 64).max(0));
            y = y.clamp(0, (screen.height - 64).max(0));
            w = w.min(screen.width - x);
            h = h.min(screen.height - y);

            if w >= 160 && h >= 120 {
                return Resolved {
                    region: CaptureRegion {
                        x: x & !1,
                        y: y & !1,
                        width: w & !1,
                        height: h & !1,
                        output_index: index as i32,
                        from_window: true,
                        hwnd: hwnd as usize as u64,
                    },
                    note: String::new(),
                    roblox_found: true,
                };
            }
            return Resolved {
                region: full_region(index, &screens),
                note: "Roblox window too small".into(),
                roblox_found: false,
            };
        }
    }

    Resolved {
        region: full_region(index, &screens),
        note: String::new(),
        roblox_found: false,
    }
}

pub type Logger = Arc<dyn Fn(String) + Send + Sync>;

struct Inner {
    proc: Option<Child>,
    region: CaptureRegion,
    use_dda: bool,
    use_gfx: bool,
    recording_process: bool,
    target_missing: bool,
    profile: EncoderProfile,
    stderr: Arc<Mutex<String>>,
    last_error: String,
}

pub struct CaptureEngine {
    cfg: Arc<Mutex<AppConfig>>,
    ffmpeg: String,
    draw_cursor: bool,
    log: Logger,
    ring_dir: String,
    record_dir: String,
    inner: Mutex<Inner>,
    job: Job,
}

impl CaptureEngine {
    pub fn new(
        cfg: Arc<Mutex<AppConfig>>,
        ffmpeg: String,
        draw_cursor: bool,
        ring_folder: &str,
        record_folder: &str,
        log: Logger,
    ) -> Self {
        let base = ensure_data();
        let ring_dir = base.join(ring_folder);
        let record_dir = base.join(record_folder);
        let _ = fs::create_dir_all(&ring_dir);
        let _ = fs::create_dir_all(&record_dir);
        Self {
            cfg,
            ffmpeg,
            draw_cursor,
            log,
            ring_dir: ring_dir.to_string_lossy().into_owned(),
            record_dir: record_dir.to_string_lossy().into_owned(),
            inner: Mutex::new(Inner {
                proc: None,
                region: CaptureRegion {
                    x: 0,
                    y: 0,
                    width: 1280,
                    height: 720,
                    output_index: 0,
                    from_window: false,
                    hwnd: 0,
                },
                use_dda: true,
                use_gfx: false,
                recording_process: false,
                target_missing: false,
                profile: EncoderProfile {
                    encoder: "h264_qsv".into(),
                    download: true,
                },
                stderr: Arc::new(Mutex::new(String::new())),
                last_error: String::new(),
            }),
            job: Job::new(),
        }
    }

    pub fn ring_dir(&self) -> &str {
        &self.ring_dir
    }

    pub fn active_region(&self) -> CaptureRegion {
        self.inner.lock().unwrap().region
    }

    pub fn target_missing(&self) -> bool {
        self.inner.lock().unwrap().target_missing
    }

    pub fn profile(&self) -> EncoderProfile {
        self.inner.lock().unwrap().profile.clone()
    }

    pub fn last_error(&self) -> String {
        self.inner.lock().unwrap().last_error.clone()
    }

    fn running_core(inner: &mut Inner) -> bool {
        let exited = match inner.proc.as_mut() {
            Some(p) => match p.try_wait() {
                Ok(None) => false,
                _ => true,
            },
            None => return false,
        };
        if exited {
            inner.proc = None;
            false
        } else {
            true
        }
    }

    pub fn running(&self) -> bool {
        let mut inner = self.inner.lock().unwrap();
        Self::running_core(&mut inner)
    }

    pub fn is_recording(&self) -> bool {
        let mut inner = self.inner.lock().unwrap();
        if !inner.recording_process {
            return false;
        }
        Self::running_core(&mut inner)
    }

    pub fn ensure_profile(&self) -> EncoderProfile {
        let existing = self.cfg.lock().unwrap().encoder_profile.clone();
        if !existing.trim().is_empty() {
            let profile = EncoderProfile::parse(&existing);
            self.inner.lock().unwrap().profile = profile.clone();
            return profile;
        }
        let (encoder, quality) = {
            let c = self.cfg.lock().unwrap();
            (c.encoder.clone(), c.quality.clone())
        };
        let (profile, probe_log) = ffmpeg::probe(&self.ffmpeg, &encoder, &quality);
        (self.log)(format!("encoder probe: {}", probe_log.replace('\r', "")));
        self.inner.lock().unwrap().profile = profile.clone();
        {
            let mut cfg = self.cfg.lock().unwrap();
            cfg.encoder_profile = profile.to_string();
            cfg.save();
        }
        profile
    }

    pub fn reset_profile(&self) {
        let mut cfg = self.cfg.lock().unwrap();
        cfg.encoder_profile.clear();
        cfg.save();
    }

    pub fn tail_text(&self) -> String {
        let text = self.inner.lock().unwrap().stderr.lock().unwrap().clone();
        let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        let tail: Vec<&str> = lines.iter().rev().take(4).rev().copied().collect();
        tail.join(" | ").trim().to_string()
    }

    fn reset_directory(dir: &str) {
        let _ = fs::create_dir_all(dir);
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                if entry.file_type().map(|t| t.is_file()).unwrap_or(false) {
                    let _ = fs::remove_file(entry.path());
                }
            }
        }
    }

    fn stop_locked(inner: &mut Inner) {
        let Some(mut proc) = inner.proc.take() else {
            return;
        };
        if let Ok(Some(_)) = proc.try_wait() {
            return;
        }
        if let Some(stdin) = proc.stdin.as_mut() {
            let _ = stdin.write_all(b"q\n");
            let _ = stdin.flush();
        }
        let start = Instant::now();
        let mut exited = false;
        while start.elapsed() < Duration::from_secs(3) {
            match proc.try_wait() {
                Ok(Some(_)) => {
                    exited = true;
                    break;
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(15)),
                Err(_) => break,
            }
        }
        if !exited {
            let _ = proc.kill();
            let _ = proc.wait();
        }
    }

    fn spawn_locked(&self, inner: &mut Inner, args: &[String]) -> Result<(), String> {
        use std::os::windows::io::AsRawHandle;
        use std::os::windows::process::CommandExt;
        let mut cmd = Command::new(&self.ffmpeg);
        cmd.args(args)
            .current_dir(data_dir())
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .creation_flags(0x08000000); // CREATE_NO_WINDOW
        let mut child = cmd.spawn().map_err(|e| e.to_string())?;
        self.job.add(child.as_raw_handle() as HANDLE);
        let Some(stderr) = child.stderr.take() else {
            let _ = child.kill();
            return Err("ffmpeg stderr was not captured".into());
        };
        let tail = inner.stderr.clone();
        if let Ok(mut b) = tail.lock() {
            b.clear();
        }
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stderr);
            let mut raw = Vec::new();
            loop {
                raw.clear();
                match reader.read_until(b'\n', &mut raw) {
                    Ok(0) => break,
                    Ok(_) => {
                        let line = String::from_utf8_lossy(&raw);
                        let line = line.trim_end_matches(['\r', '\n']);
                        if line.is_empty() {
                            continue;
                        }
                        if let Ok(mut buf) = tail.lock() {
                            buf.push_str(line);
                            buf.push('\n');
                            if buf.len() > 8000 {
                                let mut cut = buf.len() - 4000;
                                while !buf.is_char_boundary(cut) {
                                    cut -= 1;
                                }
                                buf.drain(..cut);
                            }
                        }
                    }
                    Err(_) => break,
                }
            }
        });
        inner.proc = Some(child);
        Ok(())
    }

    fn video_input_args(&self, cfg: &AppConfig, inner: &Inner) -> Vec<String> {
        let region = inner.region;
        let mouse = if self.draw_cursor { "1" } else { "0" };
        // gfxcapture uses Windows Graphics Capture: it reads the window's own surface, so the
        // clip holds only Roblox even when other windows cover it or Roblox is borderless fullscreen.
        if inner.use_gfx && region.from_window && region.hwnd != 0 {
            let spec = format!(
                "gfxcapture=hwnd={}:capture_cursor={}:max_framerate={},fps={}",
                region.hwnd, mouse, cfg.fps, cfg.fps
            );
            return vec!["-f".into(), "lavfi".into(), "-i".into(), spec];
        }
        if inner.use_dda {
            let spec = format!(
                "ddagrab=output_idx={}:framerate={}:draw_mouse={}:video_size={}x{}:offset_x={}:offset_y={}",
                region.output_index,
                cfg.fps,
                mouse,
                region.width,
                region.height,
                region.x,
                region.y
            );
            vec!["-f".into(), "lavfi".into(), "-i".into(), spec]
        } else {
            vec![
                "-f".into(),
                "gdigrab".into(),
                "-framerate".into(),
                cfg.fps.to_string(),
                "-draw_mouse".into(),
                mouse.into(),
                "-offset_x".into(),
                region.x.to_string(),
                "-offset_y".into(),
                region.y.to_string(),
                "-video_size".into(),
                format!("{}x{}", region.width, region.height),
                "-i".into(),
                "desktop".into(),
            ]
        }
    }

    fn ring_wrap_segments(cfg: &AppConfig) -> i32 {
        (cfg.clip_seconds / RING_SEGMENT_SECONDS + 8).max(4)
    }

    fn build_args(&self, cfg: &AppConfig, inner: &Inner, output_dir: &str, recording: bool) -> Vec<String> {
        let mut args: Vec<String> = vec![
            "-hide_banner".into(),
            "-loglevel".into(),
            "error".into(),
            "-y".into(),
            "-filter_threads".into(),
            "1".into(),
        ];
        args.extend(self.video_input_args(cfg, inner));

        let audio = !cfg.audio_device.trim().is_empty();
        if audio {
            args.extend([
                "-f".into(),
                "dshow".into(),
                "-i".into(),
                format!("audio={}", cfg.audio_device),
            ]);
        }

        args.extend(ffmpeg::filter_args(&inner.profile, inner.use_dda));
        args.extend(ffmpeg::video_args(&inner.profile, &cfg.quality));

        args.extend(["-map".into(), "0:v".into()]);
        if audio {
            args.extend(
                ["-map", "1:a", "-c:a", "aac", "-b:a", "160k", "-ar", "48000"]
                    .iter()
                    .map(|s| s.to_string()),
            );
        }

        let keyframe_interval = (cfg.fps * 2).max(1);
        args.extend(["-g".into(), keyframe_interval.to_string()]);

        let segment_seconds = if recording {
            RECORD_SEGMENT_SECONDS
        } else {
            RING_SEGMENT_SECONDS
        };
        args.extend([
            "-f".into(),
            "segment".into(),
            "-segment_time".into(),
            segment_seconds.to_string(),
            "-reset_timestamps".into(),
            "1".into(),
            "-segment_format".into(),
            "matroska".into(),
        ]);
        if !recording {
            args.extend([
                "-segment_wrap".into(),
                Self::ring_wrap_segments(cfg).to_string(),
            ]);
        }
        args.push(
            Path::new(output_dir)
                .join("seg_%05d.mkv")
                .to_string_lossy()
                .into_owned(),
        );
        args
    }

    fn missing_error(note: &str) -> String {
        if note.starts_with("Roblox Not Found") {
            "Roblox Not Found".into()
        } else if note.is_empty() {
            "Roblox Not Found".into()
        } else {
            note.to_string()
        }
    }

    pub fn start_buffer(&self) -> Result<(), String> {
        self.ensure_profile();
        let use_dda = ffmpeg::has_desktop_duplication(&self.ffmpeg);
        let use_gfx = use_dda && ffmpeg::has_gfx_capture(&self.ffmpeg);
        let cfg = self.cfg.lock().unwrap().clone();

        let mut inner = self.inner.lock().unwrap();
        Self::stop_locked(&mut inner);
        Self::reset_directory(&self.ring_dir);
        let resolved = resolve(&cfg);
        inner.region = resolved.region;
        if !resolved.note.is_empty() {
            (self.log)(resolved.note.clone());
        }
        inner.recording_process = false;
        inner.use_dda = use_dda;
        inner.use_gfx = use_gfx;

        if cfg.capture_mode == "window" && !resolved.region.from_window {
            // Window mode must never fall back to the whole display.
            inner.target_missing = true;
            let err = Self::missing_error(&resolved.note);
            inner.last_error = err.clone();
            (self.log)(err.clone());
            return Err(err);
        }
        inner.target_missing = false;
        let args = self.build_args(&cfg, &inner, &self.ring_dir, false);
        if let Err(e) = self.spawn_locked(&mut inner, &args) {
            inner.last_error = e.clone();
            let tail = inner.stderr.lock().unwrap().clone();
            drop(inner);
            (self.log)(format!("buffer start failed: {} :: {}", e, last_tail(&tail)));
            return Err(e);
        }
        let profile = inner.profile.clone();
        let region = inner.region;
        let gfx = inner.use_gfx && region.from_window;
        drop(inner);
        (self.log)(format!(
            "buffer running: {} {} at {} fps using {}, cursor {}",
            profile,
            region,
            cfg.fps,
            if gfx { "gfxcapture" } else if use_dda { "ddagrab" } else { "gdigrab" },
            if self.draw_cursor { "on" } else { "off" }
        ));
        Ok(())
    }

    pub fn start_recording(&self) -> Result<(), String> {
        self.ensure_profile();
        let use_dda = ffmpeg::has_desktop_duplication(&self.ffmpeg);
        let use_gfx = use_dda && ffmpeg::has_gfx_capture(&self.ffmpeg);
        let cfg = self.cfg.lock().unwrap().clone();

        let mut inner = self.inner.lock().unwrap();
        Self::stop_locked(&mut inner);
        Self::reset_directory(&self.record_dir);
        inner.use_dda = use_dda;
        inner.use_gfx = use_gfx;
        let resolved = resolve(&cfg);
        inner.region = resolved.region;
        if !resolved.note.is_empty() {
            (self.log)(resolved.note.clone());
        }
        inner.recording_process = true;
        if cfg.capture_mode == "window" && !resolved.region.from_window {
            inner.recording_process = false;
            inner.target_missing = true;
            let err = Self::missing_error(&resolved.note);
            inner.last_error = err.clone();
            (self.log)(err.clone());
            return Err(err);
        }
        inner.target_missing = false;
        let args = self.build_args(&cfg, &inner, &self.record_dir, true);
        if let Err(e) = self.spawn_locked(&mut inner, &args) {
            inner.recording_process = false;
            inner.last_error = e.clone();
            let tail = inner.stderr.lock().unwrap().clone();
            drop(inner);
            (self.log)(format!("record start failed: {} :: {}", e, last_tail(&tail)));
            return Err(e);
        }
        let region = inner.region;
        drop(inner);
        (self.log)(format!("recording started: {}", region));
        Ok(())
    }

    pub fn stop_recording(&self) -> Option<String> {
        {
            let mut inner = self.inner.lock().unwrap();
            Self::stop_locked(&mut inner);
            inner.recording_process = false;
        }
        let cfg = self.cfg.lock().unwrap().clone();
        let (path, error) = clipper::finalize_recording(&self.ffmpeg, &cfg, &self.record_dir);
        if path.is_none() && !error.is_empty() {
            self.inner.lock().unwrap().last_error = error.clone();
            (self.log)(format!("recording finalize failed: {}", error));
        }
        path
    }

    pub fn stop(&self) {
        let mut inner = self.inner.lock().unwrap();
        Self::stop_locked(&mut inner);
    }

    fn restart_ring_locked(&self, inner: &mut Inner) {
        let cfg = self.cfg.lock().unwrap().clone();
        let resolved = resolve(&cfg);
        inner.region = resolved.region;
        if !resolved.note.is_empty() {
            (self.log)(resolved.note.clone());
        }
        if cfg.capture_mode == "window" && !resolved.region.from_window {
            inner.target_missing = true;
            (self.log)("Roblox Not Found".to_string());
            return;
        }
        inner.target_missing = false;
        let args = self.build_args(&cfg, inner, &self.ring_dir, false);
        if let Err(e) = self.spawn_locked(inner, &args) {
            inner.last_error = e.clone();
            (self.log)(format!("buffer restart after snapshot failed: {}", e));
        }
    }

    /// Stops the pipeline to close the segment being written at this instant, copies the ring to
    /// a private folder, then starts capture again. The saved clip then ends at the hotkey press
    /// and not at the last finished 2s segment. The ring is kept while the new process starts,
    /// so the buffer history survives and back-to-back clips still have the full length.
    pub fn snapshot_ring(&self) -> Result<Option<String>, String> {
        let mut inner = self.inner.lock().unwrap();
        // Never interrupt a normal recording; its own stop path flushes and saves it.
        if inner.recording_process {
            return Err("recording in progress".into());
        }
        let was_running = Self::running_core(&mut inner);
        Self::stop_locked(&mut inner);

        static SNAP_COUNTER: AtomicU64 = AtomicU64::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let snapshot = std::env::temp_dir().join(format!(
            "clipstrap-snap-{:x}-{}-{}",
            nanos,
            std::process::id(),
            SNAP_COUNTER.fetch_add(1, Ordering::SeqCst)
        ));

        let copy_result: std::io::Result<()> = (|| {
            fs::create_dir_all(&snapshot)?;
            for file in clipper::segment_files(&self.ring_dir) {
                fs::copy(&file.path, snapshot.join(&file.name))?;
            }
            Ok(())
        })();
        if let Err(e) = copy_result {
            let msg = format!("could not copy the buffer: {}", e);
            (self.log)(msg.clone());
            let _ = fs::remove_dir_all(&snapshot);
            if was_running {
                self.restart_ring_locked(&mut inner);
            }
            return Err(msg);
        }

        if was_running {
            self.restart_ring_locked(&mut inner);
        }
        Ok(Some(snapshot.to_string_lossy().into_owned()))
    }

    /// Restarts the pipeline when the target window moved or the display changed.
    pub fn check_environment(&self) {
        let cfg = self.cfg.lock().unwrap().clone();
        let current = resolve(&cfg);
        let (running, active, recording, missing) = {
            let mut inner = self.inner.lock().unwrap();
            let running = Self::running_core(&mut inner);
            (running, inner.region, inner.recording_process, inner.target_missing)
        };

        if !running {
            // Window mode is waiting for Roblox. Start by itself as soon as the window appears.
            if missing && current.region.from_window {
                (self.log)(format!(
                    "Roblox window found, starting capture: {}",
                    current.region
                ));
                let res = if recording {
                    self.start_recording()
                } else {
                    self.start_buffer()
                };
                if let Err(e) = res {
                    (self.log)(format!("capture start failed: {}", e));
                }
            }
            return;
        }

        // from_window matters: when the buffer started before Roblox opened it fell back to the
        // whole display, and it has to switch to the window as soon as that window appears.
        let moved = current.region.from_window != active.from_window
            || current.region.output_index != active.output_index
            || (current.region.x - active.x).abs() > 6
            || (current.region.y - active.y).abs() > 6
            || (current.region.width - active.width).abs() > 6
            || (current.region.height - active.height).abs() > 6;
        if !moved {
            return;
        }

        (self.log)(format!(
            "capture target changed, restarting pipeline: {}",
            current.region
        ));
        let res = if recording {
            self.start_recording()
        } else {
            self.start_buffer()
        };
        if let Err(e) = res {
            (self.log)(format!("pipeline restart failed: {}", e));
        }
    }

    pub fn dispose(&self) {
        {
            let mut inner = self.inner.lock().unwrap();
            Self::stop_locked(&mut inner);
        }
        Self::reset_directory(&self.ring_dir);
        Self::reset_directory(&self.record_dir);
    }
}

fn last_tail(text: &str) -> String {
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let tail: Vec<&str> = lines.iter().rev().take(4).rev().copied().collect();
    tail.join(" | ").trim().to_string()
}
