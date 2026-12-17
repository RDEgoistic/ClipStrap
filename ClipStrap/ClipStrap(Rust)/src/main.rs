#![windows_subsystem = "windows"]

mod capture;
mod clipper;
mod config;
mod controls;
mod editor;
mod ffmpeg;
mod native;
mod settings;
mod theme;
mod watermark;

use std::fs;
use std::io::Write;
use std::mem::zeroed;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::Input::KeyboardAndMouse as km;
use windows_sys::Win32::UI::Shell as shell;
use windows_sys::Win32::UI::WindowsAndMessaging as wm;

use capture::{CaptureEngine, Logger};
use config::AppConfig;

const IDM_CLIP: i32 = 0x7A01;
const IDM_CLEAN: i32 = 0x7A02;
const IDM_RECORD: i32 = 0x7A03;
const IDM_BUFFER: i32 = 0x7A04;
const IDM_STATUS: i32 = 0x7A05;
const IDM_OPEN: i32 = 0x7A06;
const IDM_SETTINGS: i32 = 0x7A07;
const IDM_EXIT: i32 = 0x7A08;

const WM_TRAY: u32 = wm::WM_APP + 1;
const WM_WORK_DONE: u32 = wm::WM_APP + 2;
const WM_SAVE_DONE: u32 = wm::WM_APP + 3;
const WM_RECORD_START_DONE: u32 = wm::WM_APP + 4;
const WM_RECORD_STOP_DONE: u32 = wm::WM_APP + 5;

const WM_APP_TRAY: i32 = 0x7A01;
const TIMER_WATCH: usize = 1;

const NIF_MESSAGE: u32 = 0x1;
const NIF_ICON: u32 = 0x2;
const NIF_TIP: u32 = 0x4;
const NIF_INFO: u32 = 0x10;
const NIIF_NONE: u32 = 0x0;
const NIIF_WARNING: u32 = 0x2;
const NIM_ADD: u32 = 0x0;
const NIM_MODIFY: u32 = 0x1;
const NIM_DELETE: u32 = 0x2;

const TRAY_CLASS: &str = "ClipStrapTrayV4";

struct Ui {
    buffer_desired: bool,
    busy: bool,
    starting: bool,
    restarts: u32,
    restart_window: Instant,
    failed_starts: u32,
    exiting: bool,
}

struct TrayState {
    menu: wm::HMENU,
    idle_icon: wm::HICON,
    rec_icon: wm::HICON,
    current_icon: wm::HICON,
    tip: String,
    added: bool,
}
unsafe impl Send for TrayState {}

struct AppState {
    cfg: Arc<Mutex<AppConfig>>,
    ffmpeg: String,
    log_file: PathBuf,
    cursor: CaptureEngine,
    clean: CaptureEngine,
    hwnd: AtomicIsize,
    ui: Mutex<Ui>,
    tray: Mutex<TrayState>,
}

static GLOBAL_APP: OnceLock<Arc<AppState>> = OnceLock::new();

fn log_line(path: &Path, message: &str) {
    let _ = config::ensure_data();
    if let Ok(meta) = fs::metadata(path) {
        if meta.len() > 1_000_000 {
            let _ = fs::write(path, "");
        }
    }
    if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{} {}", native::log_timestamp(), message);
    }
}

fn make_logger(path: PathBuf, prefix: &'static str) -> Logger {
    Arc::new(move |message: String| {
        log_line(&path, &format!("{}{}", prefix, message));
    })
}

fn app_hwnd(app: &AppState) -> HWND {
    app.hwnd.load(Ordering::SeqCst) as HWND
}

fn post_ptr<T>(hwnd: HWND, msg: u32, value: Box<T>) {
    if native::hwnd_valid(hwnd) {
        unsafe {
            wm::PostMessageW(hwnd, msg, 0, Box::into_raw(value) as LPARAM);
        }
    }
}

fn copy_wide(dst: &mut [u16], text: &str) {
    if dst.is_empty() {
        return;
    }
    let w: Vec<u16> = text.encode_utf16().collect();
    let n = w.len().min(dst.len() - 1);
    dst[..n].copy_from_slice(&w[..n]);
    dst[n] = 0;
}

fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() > max {
        text.chars().take(max).collect()
    } else {
        text.to_string()
    }
}

fn tray_data(hwnd: HWND) -> shell::NOTIFYICONDATAW {
    unsafe {
        let mut nid: shell::NOTIFYICONDATAW = zeroed();
        nid.cbSize = std::mem::size_of::<shell::NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = 1;
        nid
    }
}

fn notify(app: &AppState, title: &str, text: &str, icon_flag: u32) {
    let hwnd = app_hwnd(app);
    if hwnd.is_null() {
        return;
    }
    unsafe {
        let mut nid = tray_data(hwnd);
        nid.uFlags = NIF_INFO;
        copy_wide(&mut nid.szInfoTitle, title);
        copy_wide(&mut nid.szInfo, text);
        nid.dwInfoFlags = icon_flag;
        shell::Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
}

fn play_save_sound() {
    if let Some(path) = config::extract_asset("notify.wav") {
        native::play_sound(&path);
    } else {
        native::beep();
    }
}

fn build_error_message(engine: &CaptureEngine, error: &str) -> String {
    let tail = engine.tail_text();
    let mut text = if error.is_empty() {
        "unknown error".to_string()
    } else {
        error.to_string()
    };
    if !tail.is_empty() {
        text.push_str(" — ");
        text.push_str(&tail);
    }
    truncate_chars(&text, 240)
}

fn update_menu(app: &AppState) {
    let cfg = app.cfg.lock().unwrap().clone();
    let recording = app.cursor.is_recording();
    let running = app.cursor.running();
    let clean_running = cfg.keep_clean_buffer && app.clean.running();
    let missing = cfg.capture_mode == "window" && app.cursor.target_missing();
    let buffer_desired = app.ui.lock().unwrap().buffer_desired;

    let status = if recording {
        "recording".to_string()
    } else if missing {
        "Roblox Not Found".to_string()
    } else if running {
        format!(
            "buffering {}s @ {}fps{}",
            cfg.clip_seconds,
            cfg.fps,
            if clean_running { " (2 buffers)" } else { "" }
        )
    } else if buffer_desired {
        "buffer stopped".to_string()
    } else {
        "buffer off".to_string()
    };

    let tooltip = truncate_chars(&format!("ClipStrap — {}", status), 60);
    let mut tray = app.tray.lock().unwrap();
    if tray.menu.is_null() {
        return;
    }
    unsafe {
        let menu = tray.menu;
        let set_pos = |pos: u32, text: &str, id: usize| {
            let w = native::wide(text);
            wm::ModifyMenuW(menu, pos, wm::MF_BYPOSITION | wm::MF_STRING, id, w.as_ptr());
        };
        set_pos(0, &format!("Save clip, with cursor  ({})", cfg.hotkey_clip), IDM_CLIP as usize);
        set_pos(1, &format!("Save clip, no cursor  ({})", cfg.hotkey_clip_no_cursor), IDM_CLEAN as usize);
        wm::EnableMenuItem(
            menu,
            1,
            wm::MF_BYPOSITION | if cfg.keep_clean_buffer { wm::MF_ENABLED } else { wm::MF_GRAYED },
        );
        set_pos(
            2,
            &if recording {
                format!("Stop recording  ({})", cfg.hotkey_record)
            } else {
                format!("Start recording  ({})", cfg.hotkey_record)
            },
            IDM_RECORD as usize,
        );
        wm::CheckMenuItem(
            menu,
            4,
            wm::MF_BYPOSITION | if buffer_desired { wm::MF_CHECKED } else { wm::MF_UNCHECKED },
        );
        set_pos(5, &format!("Status: {}", status), IDM_STATUS as usize);
        wm::EnableMenuItem(menu, 5, wm::MF_BYPOSITION | wm::MF_GRAYED);

        let icon = if recording { tray.rec_icon } else { tray.idle_icon };
        let icon_changed = icon != tray.current_icon;
        let tip_changed = tray.tip != tooltip;
        if icon_changed || tip_changed {
            let mut nid = tray_data(app_hwnd(app));
            nid.uFlags = 0;
            if icon_changed {
                nid.uFlags |= NIF_ICON;
                nid.hIcon = icon;
                tray.current_icon = icon;
            }
            if tip_changed {
                nid.uFlags |= NIF_TIP;
                copy_wide(&mut nid.szTip, &tooltip);
                tray.tip = tooltip;
            }
            shell::Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }
}

fn register_hotkeys(app: &AppState, hwnd: HWND) {
    if hwnd.is_null() {
        return;
    }
    let cfg = app.cfg.lock().unwrap().clone();
    unsafe {
        km::UnregisterHotKey(hwnd, IDM_CLIP);
        km::UnregisterHotKey(hwnd, IDM_CLEAN);
        km::UnregisterHotKey(hwnd, IDM_RECORD);

        for (id, spec, what) in [
            (IDM_CLIP, cfg.hotkey_clip.as_str(), "saving a clip with the cursor"),
            (IDM_CLEAN, cfg.hotkey_clip_no_cursor.as_str(), "saving a clip without the cursor"),
            (IDM_RECORD, cfg.hotkey_record.as_str(), "recording"),
        ] {
            let mut ok = false;
            if let Some((mods, vk)) = config::parse_hotkey(spec) {
                if km::RegisterHotKey(hwnd, id, mods, vk) != 0 {
                    ok = true;
                }
            }
            if !ok {
                log_line(&app.log_file, &format!("hotkey failed: {} ({})", spec, what));
            }
        }
    }
}

fn apply_start_with_windows(app: &AppState) {
    let enabled = app.cfg.lock().unwrap().start_with_windows;
    let exe = native::exe_path();
    if let Err(e) = native::set_start_with_windows(enabled, &exe) {
        log_line(&app.log_file, &format!("startup registry: {}", e));
    }
}

// ---------------------------------------------------------------- workers

struct BufferOutcome {
    cursor_ok: bool,
    clean_ok: bool,
    cursor_error: String,
    clean_error: String,
    cursor_missing: bool,
    clean_missing: bool,
}

struct SaveOutcome {
    path: Option<String>,
    message: String,
    label: String,
    play_sound: bool,
}

struct RecordStartOutcome {
    ok: bool,
    error: String,
    not_found: bool,
    play_sound: bool,
}

struct RecordStopOutcome {
    path: Option<String>,
    error: String,
    play_sound: bool,
}

fn start_buffer_work(app: Arc<AppState>) {
    {
        let mut ui = app.ui.lock().unwrap();
        if ui.starting {
            return;
        }
        ui.starting = true;
    }

    let keep_clean = app.cfg.lock().unwrap().keep_clean_buffer;
    let failed_starts = app.ui.lock().unwrap().failed_starts;

    // a cached encoder can stop working (driver update, new machine): re-probe instead of looping
    if failed_starts >= 2 {
        app.cursor.reset_profile();
        app.clean.reset_profile();
    }

    // probe once, the second pipeline picks the resolved profile up from the config
    app.cursor.ensure_profile();
    let cursor_res = app.cursor.start_buffer();
    let clean_res = if keep_clean {
        app.clean.start_buffer()
    } else {
        app.clean.stop();
        Ok(())
    };

    let outcome = BufferOutcome {
        cursor_ok: cursor_res.is_ok(),
        clean_ok: clean_res.is_ok(),
        cursor_error: cursor_res.err().unwrap_or_default(),
        clean_error: clean_res.err().unwrap_or_default(),
        cursor_missing: app.cursor.target_missing(),
        clean_missing: app.clean.target_missing(),
    };
    app.ui.lock().unwrap().starting = false;
    post_ptr(app_hwnd(&app), WM_WORK_DONE, Box::new(outcome));
}

fn on_work_done(app: &AppState, outcome: BufferOutcome) {
    update_menu(app);
    if outcome.cursor_ok && outcome.clean_ok {
        app.ui.lock().unwrap().failed_starts = 0;
        return;
    }

    let cfg = app.cfg.lock().unwrap().clone();
    // Window mode with no game open is a normal waiting state, not a failure.
    if cfg.capture_mode == "window"
        && outcome.cursor_missing
        && (!cfg.keep_clean_buffer || outcome.clean_missing)
    {
        app.ui.lock().unwrap().failed_starts = 0;
        notify(
            app,
            "Roblox Not Found",
            "Open Roblox to start the shadow buffer. Capture area is set to Roblox window only.",
            NIIF_WARNING,
        );
        return;
    }

    let failed = {
        let mut ui = app.ui.lock().unwrap();
        ui.failed_starts += 1;
        ui.failed_starts
    };
    if failed > 2 {
        return;
    }

    if !outcome.cursor_ok {
        let text = build_error_message(&app.cursor, &outcome.cursor_error);
        notify(app, "Shadow buffer failed", &text, NIIF_WARNING);
    } else if !outcome.clean_ok {
        let text = build_error_message(&app.clean, &outcome.clean_error);
        notify(app, "No-cursor buffer failed", &text, NIIF_WARNING);
    }
}

fn on_watch(app: Arc<AppState>) {
    if !app.ui.lock().unwrap().buffer_desired {
        return;
    }
    // check_environment also runs while waiting for Roblox, so window mode starts by itself
    app.cursor.check_environment();
    app.clean.check_environment();

    let cfg = app.cfg.lock().unwrap().clone();
    let cursor_up = app.cursor.running();
    let clean_up = !cfg.keep_clean_buffer || app.clean.running();
    if cursor_up && clean_up {
        update_menu(&app);
        return;
    }
    if cfg.capture_mode == "window"
        && app.cursor.target_missing()
        && (!cfg.keep_clean_buffer || app.clean.target_missing())
    {
        update_menu(&app);
        return;
    }

    let (busy, starting) = {
        let ui = app.ui.lock().unwrap();
        (ui.busy, ui.starting)
    };
    if busy || starting {
        return;
    }

    let should_restart = {
        let mut ui = app.ui.lock().unwrap();
        let now = Instant::now();
        if now.duration_since(ui.restart_window).as_secs_f64() > 60.0 {
            ui.restart_window = now;
            ui.restarts = 0;
        }
        if ui.restarts > 6 {
            false
        } else {
            ui.restarts += 1;
            true
        }
    };
    if should_restart {
        thread::spawn(move || start_buffer_work(app));
    }
}

fn toggle_buffer(app: Arc<AppState>) {
    let desired = {
        let mut ui = app.ui.lock().unwrap();
        ui.buffer_desired = !ui.buffer_desired;
        ui.buffer_desired
    };
    let clip_seconds = {
        let mut cfg = app.cfg.lock().unwrap();
        cfg.start_buffer = desired;
        cfg.save();
        cfg.clip_seconds
    };
    if desired {
        app.ui.lock().unwrap().failed_starts = 0;
        let a = app.clone();
        thread::spawn(move || start_buffer_work(a));
        notify(
            &app,
            "Shadow buffer on",
            &format!("Keeping the last {}s ready.", clip_seconds),
            NIIF_NONE,
        );
    } else {
        app.cursor.stop();
        app.clean.stop();
        notify(&app, "Shadow buffer off", "Nothing new is being kept.", NIIF_NONE);
    }
    update_menu(&app);
}

fn save_clip_now(app: Arc<AppState>, clean: bool, prefix: &str, label: &str) {
    let engine = if clean { &app.clean } else { &app.cursor };
    {
        let mut ui = app.ui.lock().unwrap();
        if ui.busy {
            log_line(&app.log_file, &format!("save skipped, still busy: {}", label));
            return;
        }
        if !engine.running() {
            if engine.target_missing() {
                notify(
                    &app,
                    "Roblox Not Found",
                    "Open Roblox to use Roblox window only mode.",
                    NIIF_WARNING,
                );
                return;
            }
            let keep_clean = app.cfg.lock().unwrap().keep_clean_buffer;
            let why = if clean && !keep_clean {
                "The no-cursor buffer is off — enable it in Settings."
            } else {
                "Shadow buffer is off — turn it on first."
            };
            drop(ui);
            notify(&app, "ClipStrap", why, NIIF_WARNING);
            return;
        }
        ui.busy = true;
    }

    let prefix = prefix.to_string();
    let label = label.to_string();
    let hwnd_addr = app_hwnd(&app) as isize;
    let worker_app = app.clone();
    thread::spawn(move || {
        let hwnd = hwnd_addr as HWND;
        let engine = if clean { &worker_app.clean } else { &worker_app.cursor };
        // Close the segment that is being written right now and copy the ring out, so the
        // clip ends at the moment the key was pressed instead of at the last 2s boundary.
        let snapshot = match engine.snapshot_ring() {
            Ok(s) => s,
            Err(e) => {
                if !e.is_empty() {
                    log_line(&worker_app.log_file, &format!("ring snapshot skipped: {}", e));
                }
                None
            }
        };
        let cfg_snapshot = worker_app.cfg.lock().unwrap().clone();
        let ring = snapshot
            .clone()
            .unwrap_or_else(|| engine.ring_dir().to_string());
        let (path, message) = clipper::save_clip(&worker_app.ffmpeg, &cfg_snapshot, &ring, None, &prefix);
        if let Some(s) = &snapshot {
            let _ = fs::remove_dir_all(s);
        }
        let outcome = SaveOutcome {
            path,
            message,
            label,
            play_sound: cfg_snapshot.play_sound,
        };
        post_ptr(hwnd, WM_SAVE_DONE, Box::new(outcome));
    });
}

fn on_save_done(app: &AppState, outcome: SaveOutcome) {
    app.ui.lock().unwrap().busy = false;
    if let Some(path) = outcome.path {
        if outcome.play_sound {
            play_save_sound();
        }
        let name = Path::new(&path)
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.clone());
        notify(
            app,
            &format!("Clip saved ({})", outcome.label),
            &name,
            NIIF_NONE,
        );
        log_line(&app.log_file, &format!("clip saved ({}): {}", outcome.label, path));
    } else {
        notify(app, "No clip saved", &outcome.message, NIIF_WARNING);
        log_line(
            &app.log_file,
            &format!("clip failed ({}): {}", outcome.label, outcome.message),
        );
    }
    update_menu(app);
}

fn start_recording_flow(app: Arc<AppState>) {
    app.ui.lock().unwrap().busy = true;
    let hwnd_addr = app_hwnd(&app) as isize;
    let worker_app = app.clone();
    thread::spawn(move || {
        let hwnd = hwnd_addr as HWND;
        let res = worker_app.cursor.start_recording();
        let ok = res.is_ok();
        let error = res.err().unwrap_or_default();
        let not_found = worker_app.cursor.target_missing();
        let play_sound = worker_app.cfg.lock().unwrap().play_sound;
        post_ptr(
            hwnd,
            WM_RECORD_START_DONE,
            Box::new(RecordStartOutcome {
                ok,
                error,
                not_found,
                play_sound,
            }),
        );
    });
}

fn on_record_start_done(app: &AppState, outcome: RecordStartOutcome) {
    app.ui.lock().unwrap().busy = false;
    update_menu(app);
    if !outcome.ok && outcome.not_found {
        notify(
            app,
            "Roblox Not Found",
            "Open Roblox to record with Roblox window only mode.",
            NIIF_WARNING,
        );
        return;
    }
    if outcome.ok {
        notify(
            app,
            "Recording",
            "Everything is written to one file until you stop.",
            NIIF_NONE,
        );
        if outcome.play_sound {
            play_save_sound();
        }
    } else {
        let text = build_error_message(&app.cursor, &outcome.error);
        notify(app, "Recording failed", &text, NIIF_WARNING);
    }
}

fn stop_recording_flow(app: Arc<AppState>) {
    app.ui.lock().unwrap().busy = true;
    let hwnd_addr = app_hwnd(&app) as isize;
    let worker_app = app.clone();
    thread::spawn(move || {
        let hwnd = hwnd_addr as HWND;
        let path = worker_app.cursor.stop_recording();
        let error = worker_app.cursor.last_error();
        let play_sound = worker_app.cfg.lock().unwrap().play_sound;
        post_ptr(
            hwnd,
            WM_RECORD_STOP_DONE,
            Box::new(RecordStopOutcome {
                path,
                error,
                play_sound,
            }),
        );
    });
}

fn on_record_stop_done(app: Arc<AppState>, outcome: RecordStopOutcome) {
    app.ui.lock().unwrap().busy = false;
    if let Some(path) = outcome.path {
        let name = Path::new(&path)
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.clone());
        notify(&app, "Recording saved", &name, NIIF_NONE);
        if outcome.play_sound {
            play_save_sound();
        }
    } else {
        notify(&app, "Recording lost", &outcome.error, NIIF_WARNING);
    }
    update_menu(&app);
    if app.ui.lock().unwrap().buffer_desired {
        let worker_app = app.clone();
        thread::spawn(move || start_buffer_work(worker_app));
    }
}

fn toggle_recording(app: Arc<AppState>) {
    if app.ui.lock().unwrap().busy {
        return;
    }
    if app.cursor.is_recording() {
        stop_recording_flow(app);
    } else {
        start_recording_flow(app);
    }
}

fn open_clips_folder(app: &AppState) {
    let folder = app.cfg.lock().unwrap().ensure_clip_folder();
    native::open_folder(&folder);
}

fn open_settings(app: Arc<AppState>) {
    let cfg_snapshot = app.cfg.lock().unwrap().clone();
    let hwnd = app_hwnd(&app);
    let Some(new_cfg) = settings::show(hwnd, &cfg_snapshot, &app.ffmpeg) else {
        return;
    };
    {
        let mut cfg = app.cfg.lock().unwrap();
        *cfg = new_cfg;
        cfg.normalize();
        cfg.save();
    }
    apply_start_with_windows(&app);
    register_hotkeys(&app, hwnd);

    let desired = {
        let mut ui = app.ui.lock().unwrap();
        ui.failed_starts = 0;
        ui.restarts = 0;
        ui.restart_window = Instant::now();
        ui.buffer_desired = app.cfg.lock().unwrap().start_buffer;
        ui.buffer_desired
    };
    if desired {
        let worker_app = app.clone();
        thread::spawn(move || start_buffer_work(worker_app));
    } else {
        app.cursor.stop();
        app.clean.stop();
    }
    update_menu(&app);
}

fn exit_app(app: &AppState, hwnd: HWND) {
    app.ui.lock().unwrap().exiting = true;
    unsafe {
        wm::KillTimer(hwnd, TIMER_WATCH);
    }
    app.cursor.dispose();
    app.clean.dispose();
    unsafe {
        km::UnregisterHotKey(hwnd, IDM_CLIP);
        km::UnregisterHotKey(hwnd, IDM_CLEAN);
        km::UnregisterHotKey(hwnd, IDM_RECORD);
    }
    {
        let mut tray = app.tray.lock().unwrap();
        if tray.added && !hwnd.is_null() {
            let nid = tray_data(hwnd);
            unsafe {
                shell::Shell_NotifyIconW(NIM_DELETE, &nid);
            }
            tray.added = false;
        }
        if !tray.menu.is_null() {
            unsafe {
                wm::DestroyMenu(tray.menu);
            }
            tray.menu = null_mut();
        }
        native::destroy_icon(tray.idle_icon);
        native::destroy_icon(tray.rec_icon);
        tray.idle_icon = null_mut();
        tray.rec_icon = null_mut();
        tray.current_icon = null_mut();
    }
    unsafe {
        wm::DestroyWindow(hwnd);
    }
}

fn handle_tray_command(app: Arc<AppState>, hwnd: HWND, cmd: i32) {
    match cmd {
        IDM_CLIP => save_clip_now(app, false, "Clip", "with cursor"),
        IDM_CLEAN => save_clip_now(app, true, "Clip (no cursor)", "without cursor"),
        IDM_RECORD => toggle_recording(app),
        IDM_BUFFER => toggle_buffer(app),
        IDM_OPEN => open_clips_folder(&app),
        IDM_SETTINGS => open_settings(app),
        IDM_EXIT => exit_app(&app, hwnd),
        _ => {}
    }
}

fn show_tray_menu(app: Arc<AppState>, hwnd: HWND) {
    update_menu(&app);
    let menu = app.tray.lock().unwrap().menu;
    if menu.is_null() {
        return;
    }
    let (x, y) = native::cursor_pos();
    unsafe {
        wm::SetForegroundWindow(hwnd);
        let cmd = wm::TrackPopupMenu(
            menu,
            wm::TPM_RIGHTBUTTON | wm::TPM_RETURNCMD | wm::TPM_BOTTOMALIGN,
            x,
            y,
            0,
            hwnd,
            null(),
        );
        wm::PostMessageW(hwnd, wm::WM_NULL, 0, 0);
        if cmd != 0 {
            handle_tray_command(app, hwnd, cmd);
        }
    }
}

fn handle_hotkey(app: Arc<AppState>, id: i32) {
    log_line(&app.log_file, &format!("hotkey 0x{:04X}", id));
    match id {
        IDM_CLIP => save_clip_now(app, false, "Clip", "with cursor"),
        IDM_CLEAN => save_clip_now(app, true, "Clip (no cursor)", "without cursor"),
        IDM_RECORD => toggle_recording(app),
        _ => {}
    }
}

// ---------------------------------------------------------------- window plumbing

unsafe extern "system" fn tray_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let Some(app) = GLOBAL_APP.get().cloned() else {
        return wm::DefWindowProcW(hwnd, msg, wparam, lparam);
    };
    match msg {
        WM_TRAY => {
            let ev = (lparam & 0xFFFF) as u32;
            if ev == wm::WM_RBUTTONUP || ev == wm::WM_CONTEXTMENU {
                show_tray_menu(app, hwnd);
            } else if ev == wm::WM_LBUTTONDBLCLK {
                open_clips_folder(&app);
            }
            0
        }
        wm::WM_HOTKEY => {
            handle_hotkey(app, wparam as i32);
            0
        }
        wm::WM_COMMAND => {
            let id = (wparam & 0xFFFF) as i32;
            handle_tray_command(app, hwnd, id);
            0
        }
        wm::WM_TIMER => {
            if wparam == TIMER_WATCH {
                on_watch(app);
            }
            0
        }
        WM_WORK_DONE => {
            if !lparam_is_null(lparam) {
                let outcome = *Box::from_raw(lparam as *mut BufferOutcome);
                on_work_done(&app, outcome);
            }
            0
        }
        WM_SAVE_DONE => {
            if !lparam_is_null(lparam) {
                let outcome = *Box::from_raw(lparam as *mut SaveOutcome);
                on_save_done(&app, outcome);
            }
            0
        }
        WM_RECORD_START_DONE => {
            if !lparam_is_null(lparam) {
                let outcome = *Box::from_raw(lparam as *mut RecordStartOutcome);
                on_record_start_done(&app, outcome);
            }
            0
        }
        WM_RECORD_STOP_DONE => {
            if !lparam_is_null(lparam) {
                let outcome = *Box::from_raw(lparam as *mut RecordStopOutcome);
                on_record_stop_done(app, outcome);
            }
            0
        }
        wm::WM_DESTROY => {
            wm::PostQuitMessage(0);
            0
        }
        _ => wm::DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn lparam_is_null(lparam: LPARAM) -> bool {
    lparam == 0
}

fn register_tray_class() {
    unsafe {
        let name = native::wide(TRAY_CLASS);
        let wc = wm::WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(tray_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: native::module_handle(),
            hIcon: native::make_tray_icon(false),
            hCursor: wm::LoadCursorW(null_mut(), wm::IDC_ARROW),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: name.as_ptr(),
        };
        wm::RegisterClassW(&wc);
    }
}

fn build_tray_menu() -> wm::HMENU {
    unsafe {
        let menu = wm::CreatePopupMenu();
        let items: [(&str, usize); 10] = [
            ("Save clip, with cursor  (F8)", IDM_CLIP as usize),
            ("Save clip, no cursor  (F7)", IDM_CLEAN as usize),
            ("Start recording  (F9)", IDM_RECORD as usize),
            ("", 0),
            ("Shadow buffer", IDM_BUFFER as usize),
            ("Status: starting…", IDM_STATUS as usize),
            ("", 0),
            ("Open clips folder", IDM_OPEN as usize),
            ("Settings…", IDM_SETTINGS as usize),
            ("Exit", IDM_EXIT as usize),
        ];
        for (text, id) in items {
            if text.is_empty() {
                wm::AppendMenuW(menu, wm::MF_SEPARATOR, 0, null());
            } else {
                let w = native::wide(text);
                wm::AppendMenuW(menu, wm::MF_STRING, id, w.as_ptr());
            }
        }
        menu
    }
}

fn run_tray() {
    let cfg = AppConfig::load();
    let ffmpeg = ffmpeg::resolve(&cfg.ffmpeg_path);
    if !Path::new(&ffmpeg).is_file() && !ffmpeg.eq_ignore_ascii_case("ffmpeg") {
        native::message_box(
            null_mut(),
            "ffmpeg was not found.\n\nInstall it (winget install Gyan.FFmpeg) or drop ffmpeg.exe next to ClipStrap.exe.",
            "ClipStrap",
            wm::MB_OK | wm::MB_ICONERROR,
        );
        return;
    }

    let log_file = config::data_dir().join("clipstrap.log");
    let cfg_arc = Arc::new(Mutex::new(cfg.clone()));
    let cursor = CaptureEngine::new(
        cfg_arc.clone(),
        ffmpeg.clone(),
        true,
        "ring",
        "record",
        make_logger(log_file.clone(), ""),
    );
    let clean = CaptureEngine::new(
        cfg_arc.clone(),
        ffmpeg.clone(),
        false,
        "ring-nocursor",
        "record-nocursor",
        make_logger(log_file.clone(), "[no cursor] "),
    );

    let app = Arc::new(AppState {
        cfg: cfg_arc,
        ffmpeg: ffmpeg.clone(),
        log_file: log_file.clone(),
        cursor,
        clean,
        hwnd: AtomicIsize::new(0),
        ui: Mutex::new(Ui {
            buffer_desired: cfg.start_buffer,
            busy: false,
            starting: false,
            restarts: 0,
            restart_window: Instant::now(),
            failed_starts: 0,
            exiting: false,
        }),
        tray: Mutex::new(TrayState {
            menu: null_mut(),
            idle_icon: null_mut(),
            rec_icon: null_mut(),
            current_icon: null_mut(),
            tip: String::new(),
            added: false,
        }),
    });
    let _ = GLOBAL_APP.set(app.clone());

    register_tray_class();
    let class = native::wide(TRAY_CLASS);
    let title = native::wide("ClipStrap");
    let hwnd = unsafe {
        wm::CreateWindowExW(
            0,
            class.as_ptr(),
            title.as_ptr(),
            wm::WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            native::module_handle(),
            null(),
        )
    };
    if hwnd.is_null() {
        native::message_box(null_mut(), "Could not create the ClipStrap window.", "ClipStrap", wm::MB_OK | wm::MB_ICONERROR);
        return;
    }
    app.hwnd.store(hwnd as isize, Ordering::SeqCst);

    let idle_icon = native::make_tray_icon(false);
    let rec_icon = native::make_tray_icon(true);
    let menu = build_tray_menu();
    {
        let mut tray = app.tray.lock().unwrap();
        tray.idle_icon = idle_icon;
        tray.rec_icon = rec_icon;
        tray.current_icon = idle_icon;
        tray.menu = menu;
    }

    unsafe {
        let mut nid = tray_data(hwnd);
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = WM_TRAY;
        nid.hIcon = idle_icon;
        copy_wide(&mut nid.szTip, "ClipStrap");
        let added = shell::Shell_NotifyIconW(NIM_ADD, &nid) != 0;
        if added {
            app.tray.lock().unwrap().added = true;
            app.tray.lock().unwrap().tip = "ClipStrap".to_string();
        }
    }
    log_line(&log_file, &format!("ClipStrap (Rust) started, ffmpeg={}", ffmpeg));

    let clip_folder = app.cfg.lock().unwrap().ensure_clip_folder();
    clipper::cleanup_partials(&clip_folder);
    register_hotkeys(&app, hwnd);
    apply_start_with_windows(&app);
    update_menu(&app);

    let buffer_desired = app.ui.lock().unwrap().buffer_desired;
    if buffer_desired {
        let worker_app = app.clone();
        thread::spawn(move || start_buffer_work(worker_app));
    }

    unsafe {
        wm::SetTimer(hwnd, TIMER_WATCH, 3000, None);
    }

    // Windows 11 hides new tray icons in the overflow flyout; ask the shell to keep ours visible.
    let exe = native::exe_path();
    let log_for_promote = log_file.clone();
    thread::spawn(move || {
        thread::sleep(Duration::from_secs(3));
        if let Err(e) = native::promote_tray_icon(&exe) {
            log_line(&log_for_promote, &format!("tray promote: {}", e));
        }
        thread::sleep(Duration::from_secs(27));
        if let Err(e) = native::promote_tray_icon(&exe) {
            log_line(&log_for_promote, &format!("tray promote: {}", e));
        }
    });

    unsafe {
        let mut msg: wm::MSG = zeroed();
        loop {
            let r = wm::GetMessageW(&mut msg, null_mut(), 0, 0);
            if r <= 0 {
                break;
            }
            wm::TranslateMessage(&msg);
            wm::DispatchMessageW(&msg);
        }
    }
}

// ---------------------------------------------------------------- self test

fn selftest(log_path: &str) -> i32 {
    let lines: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let push = |lines: &Arc<Mutex<Vec<String>>>, text: String| {
        lines.lock().unwrap().push(text);
    };
    let mut exit = 0;

    let cfg_loaded = AppConfig::load();
    let mut cfg = cfg_loaded.clone();
    cfg.encoder_profile.clear();
    let ffmpeg = ffmpeg::resolve(&cfg.ffmpeg_path);
    push(&lines, format!("ffmpeg={}", ffmpeg));
    push(&lines, format!("ddagrab={}", ffmpeg::has_desktop_duplication(&ffmpeg)));

    let cfg_arc = Arc::new(Mutex::new(cfg.clone()));
    let mk_logger = |prefix: &'static str, target: Arc<Mutex<Vec<String>>>| -> Logger {
        Arc::new(move |s: String| {
            target.lock().unwrap().push(format!("{}{}", prefix, s));
        })
    };
    let cursor = CaptureEngine::new(
        cfg_arc.clone(),
        ffmpeg.clone(),
        true,
        "ring",
        "record",
        mk_logger("engine: ", lines.clone()),
    );
    let clean = CaptureEngine::new(
        cfg_arc.clone(),
        ffmpeg.clone(),
        false,
        "ring-nocursor",
        "record-nocursor",
        mk_logger("engine[clean]: ", lines.clone()),
    );

    cursor.ensure_profile();
    push(&lines, format!("profile={}", cursor.profile()));

    let mut done = false;
    match cursor.start_buffer() {
        Err(e) => {
            push(&lines, format!("cursor buffer failed: {}", e));
            push(&lines, format!("stderr: {}", cursor.tail_text()));
            exit = 2;
        }
        Ok(()) => match clean.start_buffer() {
            Err(e) => {
                push(&lines, format!("clean buffer failed: {}", e));
                push(&lines, format!("stderr: {}", clean.tail_text()));
                exit = 2;
            }
            Ok(()) => {
                thread::sleep(Duration::from_secs(14));
                for (name, engine) in [("cursor", &cursor), ("clean", &clean)] {
                    let segments = clipper::segment_files(engine.ring_dir());
                    let total: u64 = segments.iter().map(|s| s.len).sum();
                    let mb = ((total as f64 / 1_048_576.0) * 100.0).round() / 100.0;
                    push(&lines, format!("{} segments={} mb={:.2}", name, segments.len(), mb));
                }
                let cfg_now = cfg_arc.lock().unwrap().clone();
                let (clip, message) = clipper::save_clip(&ffmpeg, &cfg_now, cursor.ring_dir(), Some(6), "Clip");
                let (clean_clip, clean_message) =
                    clipper::save_clip(&ffmpeg, &cfg_now, clean.ring_dir(), Some(6), "Clip (no cursor)");
                push(
                    &lines,
                    format!(
                        "clip={}",
                        clip.clone().unwrap_or_else(|| format!("FAILED: {}", message))
                    ),
                );
                push(
                    &lines,
                    format!(
                        "clip-no-cursor={}",
                        clean_clip
                            .clone()
                            .unwrap_or_else(|| format!("FAILED: {}", clean_message))
                    ),
                );
                exit = if clip.is_some() && clean_clip.is_some() { 0 } else { 3 };
                done = true;
            }
        },
    }
    let _ = done;
    cursor.dispose();
    clean.dispose();

    if let Some(parent) = Path::new(log_path).parent() {
        if !parent.as_os_str().is_empty() {
            let _ = fs::create_dir_all(parent);
        }
    }
    let _ = fs::write(log_path, lines.lock().unwrap().join("\n"));
    exit
}

fn main() {
    native::enable_dpi_awareness();
    let args: Vec<String> = std::env::args().skip(1).collect();

    if args.first().map(|a| a == "--selftest").unwrap_or(false) {
        let log_path = args
            .get(1)
            .cloned()
            .unwrap_or_else(|| config::data_dir().join("selftest.log").to_string_lossy().into_owned());
        std::process::exit(selftest(&log_path));
    }

    if args.first().map(|a| a == "--settings").unwrap_or(false) {
        let mut cfg = AppConfig::load();
        let ffmpeg = ffmpeg::resolve(&cfg.ffmpeg_path);
        if let Some(new_cfg) = settings::show(null_mut(), &cfg, &ffmpeg) {
            cfg = new_cfg;
            cfg.normalize();
            cfg.save();
        }
        return;
    }

    let Some(_single_mutex) = native::single_instance() else {
        native::message_box(
            null_mut(),
            "ClipStrap is already running — look for the icon in the tray.",
            "ClipStrap",
            wm::MB_OK | wm::MB_ICONINFORMATION,
        );
        return;
    };

    run_tray();
}
