use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::Once;

use image::imageops::FilterType;
use image::RgbaImage;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{self as gdi, HBRUSH, HDC, HFONT, HGDIOBJ};
use windows_sys::Win32::UI::Input::KeyboardAndMouse as km;
use windows_sys::Win32::UI::WindowsAndMessaging as wm;

use crate::capture;
use crate::config::{self, AppConfig};
use crate::controls::{self, ButtonStyle};
use crate::ffmpeg;
use crate::native::{self, RectI};
use crate::theme;
use crate::watermark::{self, WatermarkBox};

const W: i32 = 1000;
const H: i32 = 700;

const LEFT_X: i32 = 28;
const LEFT_LBL_W: i32 = 176;
const LEFT_VAL_X: i32 = 218;
const LEFT_VAL_W: i32 = 260;
const RIGHT_X: i32 = 522;
const RIGHT_LBL_W: i32 = 160;
const RIGHT_VAL_X: i32 = 696;
const RIGHT_VAL_W: i32 = 276;

const ID_CLIP_EDIT: i32 = 101;
const ID_MINUS: i32 = 102;
const ID_PLUS: i32 = 103;
const ID_FPS: i32 = 110;
const ID_QUALITY: i32 = 111;
const ID_ENCODER: i32 = 112;
const ID_MODE: i32 = 113;
const ID_DISPLAY: i32 = 114;
const ID_AUDIO: i32 = 115;
const ID_REFRESH: i32 = 116;
const ID_HOTKEY_CLIP: i32 = 120;
const ID_HOTKEY_CLEAN: i32 = 121;
const ID_HOTKEY_RECORD: i32 = 122;
const ID_CHANGE: i32 = 132;
const ID_PLACE: i32 = 133;
const ID_RESET: i32 = 134;
const ID_FOLDER: i32 = 140;
const ID_BROWSE: i32 = 141;
const ID_OPT0: i32 = 150;
const ID_TEST: i32 = 160;
const ID_CLOSE: i32 = 161;

const IDOK: i32 = 1;
const IDCANCEL: i32 = 2;

const FPS_VALUES: [i32; 3] = [15, 30, 60];
const FPS_LABELS: [&str; 3] = ["15 fps", "30 fps", "60 fps"];
const QUALITY_VALUES: [&str; 4] = ["low", "balanced", "high", "ultra"];
const QUALITY_LABELS: [&str; 4] = [
    "Small files (30)",
    "Balanced (25)",
    "High (20)",
    "Ultra (16)",
];
const ENCODER_VALUES: [&str; 5] = ["auto", "h264_nvenc", "h264_amf", "h264_qsv", "libx264"];
const ENCODER_LABELS: [&str; 5] = [
    "Auto (recommended)",
    "NVIDIA NVENC",
    "AMD AMF",
    "Intel Quick Sync",
    "CPU (x264)",
];
const OPTION_LABELS: [&str; 5] = [
    "Watermark on saved clips",
    "Also keep a no-cursor buffer",
    "Keep the buffer running on launch",
    "Start with Windows",
    "Play a sound when a clip is saved",
];

const SETTINGS_CLASS: &str = "ClipStrapSettingsV4";
const HOTKEY_CLASS: &str = "ClipStrapHotkeyV4";

struct Fonts {
    body: HFONT,
    small: HFONT,
    bold_small: HFONT,
    title: HFONT,
    sub: HFONT,
    mono: HFONT,
    mono_small: HFONT,
    button: HFONT,
}

struct Brushes {
    bg: HBRUSH,
    field: HBRUSH,
}

struct HotkeyState {
    spec: String,
    hwnd: HWND,
    font: HFONT,
}

struct SettingsState {
    cfg_orig: AppConfig,
    ffmpeg: String,
    hwnd: HWND,
    result: Option<AppConfig>,
    clip_seconds: i32,
    clip_edit: HWND,
    cb_fps: HWND,
    cb_quality: HWND,
    cb_encoder: HWND,
    cb_mode: HWND,
    cb_display: HWND,
    cb_audio: HWND,
    folder_edit: HWND,
    options: [HWND; 5],
    hotkey_clip: HotkeyState,
    hotkey_clean: HotkeyState,
    hotkey_record: HotkeyState,
    wm_x: i32,
    wm_y: i32,
    wm_w: i32,
    wm_h: i32,
    watermark_file: String,
    preview: Option<RgbaImage>,
    audio_devices: Vec<String>,
    tested_profile: Option<String>,
    test_text: String,
    test_color: u32,
    fonts: Fonts,
    brushes: Brushes,
}

impl Drop for SettingsState {
    fn drop(&mut self) {
        unsafe {
            for f in [
                self.fonts.body,
                self.fonts.small,
                self.fonts.bold_small,
                self.fonts.title,
                self.fonts.sub,
                self.fonts.mono,
                self.fonts.mono_small,
                self.fonts.button,
            ] {
                gdi::DeleteObject(f);
            }
            gdi::DeleteObject(self.brushes.bg);
            gdi::DeleteObject(self.brushes.field);
        }
    }
}

unsafe fn make_child(
    parent: HWND,
    class: &str,
    text: Option<&str>,
    style: i32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    id: i32,
    lp_param: *const c_void,
) -> HWND {
    let cls = native::wide(class);
    let txt = text.map(native::wide);
    wm::CreateWindowExW(
        0,
        cls.as_ptr(),
        txt.as_ref().map(|t| t.as_ptr()).unwrap_or(null()),
        style as u32 | wm::WS_CHILD | wm::WS_VISIBLE,
        x,
        y,
        w,
        h,
        parent,
        id as usize as *mut c_void,
        native::module_handle(),
        lp_param,
    )
}

unsafe fn combo_get(cb: HWND) -> usize {
    let r = wm::SendMessageW(cb, wm::CB_GETCURSEL, 0, 0);
    if r < 0 {
        0
    } else {
        r as usize
    }
}

unsafe fn combo_clear(cb: HWND) {
    wm::SendMessageW(cb, wm::CB_RESETCONTENT, 0, 0);
}

unsafe fn combo_add(cb: HWND, items: &[String]) {
    for item in items {
        let w = native::wide(item);
        wm::SendMessageW(cb, wm::CB_ADDSTRING, 0, w.as_ptr() as LPARAM);
    }
}

unsafe fn combo_select(cb: HWND, index: usize) {
    wm::SendMessageW(cb, wm::CB_SETCURSEL, index as WPARAM, 0);
}

unsafe fn checkbox_set(cb: HWND, checked: bool) {
    wm::SendMessageW(cb, wm::BM_SETCHECK, if checked { 1usize } else { 0usize }, 0);
}

unsafe fn checkbox_get(cb: HWND) -> bool {
    wm::SendMessageW(cb, wm::BM_GETCHECK, 0, 0) == 1
}

impl SettingsState {
    fn new(cfg: &AppConfig, ffmpeg: &str) -> Self {
        let brushes = Brushes {
            bg: unsafe { gdi::CreateSolidBrush(theme::BG) },
            field: unsafe { gdi::CreateSolidBrush(theme::FIELD) },
        };
        Self {
            cfg_orig: cfg.clone(),
            ffmpeg: ffmpeg.to_string(),
            hwnd: null_mut(),
            result: None,
            clip_seconds: cfg.clip_seconds.clamp(5, 600),
            clip_edit: null_mut(),
            cb_fps: null_mut(),
            cb_quality: null_mut(),
            cb_encoder: null_mut(),
            cb_mode: null_mut(),
            cb_display: null_mut(),
            cb_audio: null_mut(),
            folder_edit: null_mut(),
            options: [null_mut(); 5],
            hotkey_clip: HotkeyState { spec: String::new(), hwnd: null_mut(), font: null_mut() },
            hotkey_clean: HotkeyState { spec: String::new(), hwnd: null_mut(), font: null_mut() },
            hotkey_record: HotkeyState { spec: String::new(), hwnd: null_mut(), font: null_mut() },
            wm_x: cfg.watermark_x,
            wm_y: cfg.watermark_y,
            wm_w: cfg.watermark_w,
            wm_h: cfg.watermark_h,
            watermark_file: watermark::file_name(Some(cfg)),
            preview: None,
            audio_devices: Vec::new(),
            tested_profile: None,
            test_text: String::new(),
            test_color: theme::MUTED,
            fonts: Fonts {
                body: native::create_font(13, false, "Segoe UI"),
                small: native::create_font(12, false, "Segoe UI"),
                bold_small: native::create_font(11, true, "Segoe UI"),
                title: native::create_font(27, true, "Segoe UI"),
                sub: native::create_font(11, true, "Segoe UI"),
                mono: native::create_font(14, false, "Consolas"),
                mono_small: native::create_font(11, false, "Consolas"),
                button: native::create_font(12, true, "Segoe UI"),
            },
            brushes,
        }
    }

    fn load_preview(&mut self) {
        let mut c = AppConfig::default();
        c.watermark_file = self.watermark_file.clone();
        let path = watermark::ensure_file(Some(&c));
        self.preview = image::open(&path).ok().map(|d| d.to_rgba8());
    }

    unsafe fn load_audio_devices(&mut self) {
        let prev_sel = combo_get(self.cb_audio) as i32 - 1;
        let previous = if prev_sel >= 0 {
            self.audio_devices
                .get(prev_sel as usize)
                .cloned()
                .unwrap_or_default()
        } else {
            String::new()
        };
        let devices = ffmpeg::list_audio_devices(&self.ffmpeg);
        self.audio_devices = devices.clone();
        combo_clear(self.cb_audio);
        let mut items = vec!["(no audio)".to_string()];
        items.extend(devices.iter().cloned());
        combo_add(self.cb_audio, &items);

        let mut wanted = self.cfg_orig.audio_device.clone();
        if wanted.trim().is_empty() && !previous.is_empty() && previous != "(no audio)" {
            wanted = previous;
        }
        let index = if wanted.trim().is_empty() {
            0
        } else {
            devices
                .iter()
                .position(|d| d == &wanted)
                .map(|i| i + 1)
                .unwrap_or(0)
        };
        combo_select(self.cb_audio, index);
    }

    fn read_clip_seconds(&self) -> i32 {
        let raw = native::get_window_text(self.clip_edit);
        raw.trim()
            .parse::<i32>()
            .unwrap_or(self.clip_seconds)
            .clamp(5, 600)
    }

    unsafe fn apply_to(&self, hwnd: HWND) -> AppConfig {
        let mut c = self.cfg_orig.clone();
        c.clip_seconds = self.read_clip_seconds();
        c.fps = FPS_VALUES[combo_get(self.cb_fps).min(2)];
        c.quality = QUALITY_VALUES[combo_get(self.cb_quality).min(3)].to_string();
        let enc_idx = combo_get(self.cb_encoder).min(4);
        c.encoder = ENCODER_VALUES[enc_idx].to_string();
        c.capture_mode = if combo_get(self.cb_mode) == 1 { "window".into() } else { "full".into() };
        c.display_index = combo_get(self.cb_display) as i32;
        let audio_sel = combo_get(self.cb_audio);
        c.audio_device = if audio_sel == 0 {
            String::new()
        } else {
            self.audio_devices.get(audio_sel - 1).cloned().unwrap_or_default()
        };
        c.clip_folder = native::get_window_text(self.folder_edit);
        c.hotkey_clip = self.hotkey_clip.spec.clone();
        c.hotkey_clip_no_cursor = self.hotkey_clean.spec.clone();
        c.hotkey_record = self.hotkey_record.spec.clone();
        c.watermark = checkbox_get(self.options[0]);
        c.watermark_file = self.watermark_file.clone();
        c.watermark_x = self.wm_x;
        c.watermark_y = self.wm_y;
        c.watermark_w = self.wm_w;
        c.watermark_h = self.wm_h;
        c.keep_clean_buffer = checkbox_get(self.options[1]);
        c.start_buffer = checkbox_get(self.options[2]);
        c.start_with_windows = checkbox_get(self.options[3]);
        c.play_sound = checkbox_get(self.options[4]);

        if let Some(p) = &self.tested_profile {
            c.encoder_profile = p.clone();
        } else if c.encoder != "auto" && c.encoder != self.cfg_orig.encoder {
            c.encoder_profile.clear();
        }
        let _ = hwnd;
        c
    }
}

fn register_classes() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| unsafe {
        controls::register_classes();
        let hk_name = native::wide(HOTKEY_CLASS);
        let hk = wm::WNDCLASSW {
            style: wm::CS_HREDRAW | wm::CS_VREDRAW,
            lpfnWndProc: Some(hotkey_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: native::module_handle(),
            hIcon: null_mut(),
            hCursor: wm::LoadCursorW(null_mut(), wm::IDC_HAND),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: hk_name.as_ptr(),
        };
        wm::RegisterClassW(&hk);

        let name = native::wide(SETTINGS_CLASS);
        let wc = wm::WNDCLASSW {
            style: wm::CS_HREDRAW | wm::CS_VREDRAW,
            lpfnWndProc: Some(settings_proc),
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
    });
}

unsafe fn setup_controls(state: &mut SettingsState) {
    let hwnd = state.hwnd;
    let body = state.fonts.body;

    // clip length stepper: minus, edit, plus
    state.clip_seconds = state.cfg_orig.clip_seconds.clamp(5, 600);
    state.clip_edit = make_child(
        hwnd,
        "EDIT",
        Some(&state.clip_seconds.to_string()),
        (wm::WS_TABSTOP as i32) | wm::ES_NUMBER | wm::ES_CENTER | wm::ES_AUTOHSCROLL,
        254,
        142,
        80,
        20,
        ID_CLIP_EDIT,
        null(),
    );
    native::disable_theme(state.clip_edit);
    controls::strip_border(state.clip_edit);
    native::set_ui_font(state.clip_edit, state.fonts.mono);
    let _minus = controls::make_button(hwnd, "−", ButtonStyle::Normal, body, 218, 136, 30, 30, ID_MINUS);
    let _plus = controls::make_button(hwnd, "+", ButtonStyle::Normal, body, 342, 136, 30, 30, ID_PLUS);

    let combo = |id: i32, y: i32, x: i32, w: i32| -> HWND {
        controls::make_combo(hwnd, state.fonts.body, x, y, w, 30, id)
    };
    state.cb_fps = combo(ID_FPS, 174, LEFT_VAL_X, LEFT_VAL_W);
    state.cb_quality = combo(ID_QUALITY, 212, LEFT_VAL_X, LEFT_VAL_W);
    state.cb_encoder = combo(ID_ENCODER, 250, LEFT_VAL_X, LEFT_VAL_W);
    state.cb_mode = combo(ID_MODE, 288, LEFT_VAL_X, LEFT_VAL_W);
    state.cb_display = combo(ID_DISPLAY, 326, LEFT_VAL_X, LEFT_VAL_W);
    state.cb_audio = combo(ID_AUDIO, 420, LEFT_VAL_X, 158);
    let _refresh = controls::make_button(hwnd, "REFRESH", ButtonStyle::Normal, state.fonts.bold_small, 386, 420, 92, 30, ID_REFRESH);

    // hotkey capture boxes
    state.hotkey_clip.font = state.fonts.mono;
    state.hotkey_clean.font = state.fonts.mono;
    state.hotkey_record.font = state.fonts.mono;
    let hk_items = [
        (ID_HOTKEY_CLIP, 136, state.cfg_orig.hotkey_clip.clone()),
        (ID_HOTKEY_CLEAN, 174, state.cfg_orig.hotkey_clip_no_cursor.clone()),
        (ID_HOTKEY_RECORD, 212, state.cfg_orig.hotkey_record.clone()),
    ];
    for (i, (id, y, spec)) in hk_items.into_iter().enumerate() {
        let target = match i {
            0 => &mut state.hotkey_clip,
            1 => &mut state.hotkey_clean,
            _ => &mut state.hotkey_record,
        };
        target.spec = spec;
        let cls = native::wide(HOTKEY_CLASS);
        let hk = wm::CreateWindowExW(
            0,
            cls.as_ptr(),
            null(),
            wm::WS_CHILD | wm::WS_VISIBLE | wm::WS_TABSTOP,
            RIGHT_VAL_X,
            y,
            RIGHT_VAL_W,
            30,
            hwnd,
            id as usize as *mut c_void,
            native::module_handle(),
            target as *mut HotkeyState as *const c_void,
        );
        target.hwnd = hk;
    }

    // watermark buttons
    let _change = controls::make_button(hwnd, "CHANGE", ButtonStyle::Normal, state.fonts.bold_small, 890, 300, 82, 30, ID_CHANGE);
    let _place = controls::make_button(hwnd, "PLACE", ButtonStyle::Normal, state.fonts.bold_small, 696, 338, 84, 30, ID_PLACE);
    let _reset = controls::make_button(hwnd, "RESET", ButtonStyle::Normal, state.fonts.bold_small, 906, 338, 66, 30, ID_RESET);

    // clips folder
    state.folder_edit = make_child(
        hwnd,
        "EDIT",
        Some(&state.cfg_orig.clip_folder),
        (wm::WS_TABSTOP as i32) | wm::ES_READONLY | wm::ES_AUTOHSCROLL,
        704,
        433,
        172,
        20,
        ID_FOLDER,
        null(),
    );
    native::disable_theme(state.folder_edit);
    controls::strip_border(state.folder_edit);
    native::set_ui_font(state.folder_edit, state.fonts.mono_small);
    let _browse = controls::make_button(hwnd, "BROWSE", ButtonStyle::Normal, state.fonts.bold_small, 890, 428, 82, 30, ID_BROWSE);

    // options
    for (i, label) in OPTION_LABELS.iter().enumerate() {
        state.options[i] = controls::make_button(
            hwnd,
            label,
            ButtonStyle::Checkbox,
            body,
            RIGHT_VAL_X,
            470 + i as i32 * 28,
            RIGHT_VAL_W,
            24,
            ID_OPT0 + i as i32,
        );
    }

    // footer
    let _test = controls::make_button(hwnd, "TEST ENCODER", ButtonStyle::Normal, state.fonts.bold_small, 28, 650, 140, 34, ID_TEST);
    let _cancel = controls::make_button(hwnd, "CANCEL", ButtonStyle::Normal, state.fonts.button, 712, 650, 118, 36, IDCANCEL);
    let _save = controls::make_button(hwnd, "SAVE", ButtonStyle::Primary, state.fonts.button, 842, 650, 130, 36, IDOK);

    // ----- initial values
    let mut fps_labels: Vec<String> = FPS_LABELS.iter().map(|s| s.to_string()).collect();
    combo_add(state.cb_fps, &fps_labels);
    let mut best = i32::MAX;
    let mut fps_index = 0usize;
    for (i, v) in FPS_VALUES.iter().enumerate() {
        let d = (v - state.cfg_orig.fps).abs();
        if d < best {
            best = d;
            fps_index = i;
        }
    }
    combo_select(state.cb_fps, fps_index);
    fps_labels.clear();

    let quality_labels: Vec<String> = QUALITY_LABELS.iter().map(|s| s.to_string()).collect();
    combo_add(state.cb_quality, &quality_labels);
    let qi = QUALITY_VALUES
        .iter()
        .position(|q| *q == state.cfg_orig.quality)
        .unwrap_or(1);
    combo_select(state.cb_quality, qi);

    let encoder_labels: Vec<String> = ENCODER_LABELS.iter().map(|s| s.to_string()).collect();
    combo_add(state.cb_encoder, &encoder_labels);
    let ei = ENCODER_VALUES
        .iter()
        .position(|e| *e == state.cfg_orig.encoder)
        .unwrap_or(0);
    combo_select(state.cb_encoder, ei);

    combo_add(
        state.cb_mode,
        &["Full display".to_string(), "Roblox window only".to_string()],
    );
    combo_select(state.cb_mode, if state.cfg_orig.capture_mode == "window" { 1 } else { 0 });

    let screens = native::screens();
    let display_items: Vec<String> = screens
        .iter()
        .enumerate()
        .map(|(i, s)| format!("Display {}  {}x{}", i + 1, s.width, s.height))
        .collect();
    combo_add(state.cb_display, &display_items);
    combo_select(
        state.cb_display,
        state.cfg_orig.display_index.clamp(0, screens.len() as i32 - 1) as usize,
    );

    combo_select(state.cb_audio, 0);
    state.load_audio_devices();

    checkbox_set(state.options[0], state.cfg_orig.watermark);
    checkbox_set(state.options[1], state.cfg_orig.keep_clean_buffer);
    checkbox_set(state.options[2], state.cfg_orig.start_buffer);
    checkbox_set(state.options[3], state.cfg_orig.start_with_windows);
    checkbox_set(state.options[4], state.cfg_orig.play_sound);

    state.load_preview();
}

fn draw_section(hdc: HDC, text: &str, x: i32, y: i32, rule_w: i32, font: HFONT) {
    native::draw_text(
        hdc,
        text,
        RECT { left: x, top: y, right: x + 320, bottom: y + 18 },
        theme::ACCENT,
        font,
        native::DT_LEFT | native::DT_TOP | native::DT_SINGLELINE,
    );
    native::fill_rect(hdc, x, y + 22, rule_w, 1, theme::LINE);
}

fn draw_label(hdc: HDC, text: &str, x: i32, y: i32, w: i32, font: HFONT) {
    native::draw_text(
        hdc,
        text,
        RECT { left: x, top: y - 2, right: x + w, bottom: y + 28 },
        theme::MUTED,
        font,
        native::DT_LEFT | native::DT_VCENTER | native::DT_SINGLELINE | native::DT_END_ELLIPSIS,
    );
}

unsafe fn paint_content(state: &SettingsState, hdc: HDC) {
    let r = native::client_rect(state.hwnd);
    let cw = r.right.max(W);
    let ch = r.bottom.max(H);
    native::fill_rect(hdc, 0, 0, cw, ch, theme::BG);
    native::stroke_round_rect(hdc, 0, 0, W - 1, H - 1, 8, theme::CARD_BORDER, 1);

    // header
    native::draw_text(
        hdc,
        "CLIPSTRAP",
        RECT { left: 26, top: 12, right: 500, bottom: 48 },
        theme::ACCENT,
        state.fonts.title,
        native::DT_LEFT | native::DT_VCENTER | native::DT_SINGLELINE,
    );
    native::draw_text(
        hdc,
        "SHADOW  REPLAY  /  SETTINGS",
        RECT { left: 28, top: 52, right: 500, bottom: 72 },
        theme::MUTED,
        state.fonts.sub,
        native::DT_LEFT | native::DT_VCENTER | native::DT_SINGLELINE,
    );
    native::fill_rect(hdc, 26, 85, W - 52, 1, theme::LINE);
    native::fill_rect(hdc, 26, 84, 100, 2, theme::ACCENT);

    // left column
    draw_section(hdc, "CAPTURE", LEFT_X, 96, 450, state.fonts.bold_small);
    draw_label(hdc, "Clip length", LEFT_X, 136, LEFT_LBL_W, state.fonts.body);
    draw_label(hdc, "Frame rate", LEFT_X, 174, LEFT_LBL_W, state.fonts.body);
    draw_label(hdc, "Quality", LEFT_X, 212, LEFT_LBL_W, state.fonts.body);
    draw_label(hdc, "Encoder", LEFT_X, 250, LEFT_LBL_W, state.fonts.body);
    draw_label(hdc, "Capture area", LEFT_X, 288, LEFT_LBL_W, state.fonts.body);
    draw_label(hdc, "Display", LEFT_X, 326, LEFT_LBL_W, state.fonts.body);
    // stepper body behind the edit box
    native::fill_round_rect(hdc, 248, 136, 92, 30, 6, theme::FIELD);
    native::stroke_round_rect(hdc, 248, 136, 91, 29, 6, theme::BORDER, 1);
    native::draw_text(
        hdc,
        "sec",
        RECT { left: 378, top: 136, right: 414, bottom: 166 },
        theme::MUTED,
        state.fonts.small,
        native::DT_LEFT | native::DT_VCENTER | native::DT_SINGLELINE,
    );

    draw_section(hdc, "SOUND", LEFT_X, 378, 450, state.fonts.bold_small);
    draw_label(hdc, "Audio source", LEFT_X, 420, LEFT_LBL_W, state.fonts.body);

    // encoder / capture status (what pressing Save would actually start)
    let enc_idx = combo_get(state.cb_encoder).min(4);
    let chosen = ENCODER_VALUES[enc_idx];
    let profile = state
        .tested_profile
        .as_deref()
        .unwrap_or(&state.cfg_orig.encoder_profile);
    let mut status = if chosen == "auto" {
        format!(
            "encoder  auto{}",
            if profile.trim().is_empty() {
                String::new()
            } else {
                format!(" -> {}", profile)
            }
        )
    } else {
        format!(
            "encoder  {}{}",
            chosen,
            if profile.trim().is_empty() {
                String::new()
            } else {
                format!(" ({})", profile)
            }
        )
    };
    let mode_sel = combo_get(state.cb_mode);
    let capture_status = if mode_sel == 1 {
        if native::find_roblox_window().is_null() {
            "Roblox Not Found"
        } else {
            "Roblox window"
        }
    } else {
        "full display"
    };
    status.push_str(&format!("\ncapture  {}", capture_status));
    status.push_str(&format!(
        "\nbuffers  {}{}",
        if state.cfg_orig.start_buffer { "pointer" } else { "-" },
        if state.cfg_orig.keep_clean_buffer { " + no-cursor" } else { "" }
    ));
    native::draw_text(
        hdc,
        &status,
        RECT { left: LEFT_VAL_X, top: 458, right: LEFT_VAL_X + LEFT_VAL_W, bottom: 540 },
        if mode_sel == 1 && native::find_roblox_window().is_null() {
            theme::ACCENT
        } else {
            theme::MUTED
        },
        state.fonts.mono_small,
        native::DT_LEFT | native::DT_TOP | native::DT_WORDBREAK,
    );

    // right column
    draw_section(hdc, "HOTKEYS", RIGHT_X, 96, 450, state.fonts.bold_small);
    draw_label(hdc, "Save clip, pointer in", RIGHT_X, 136, RIGHT_LBL_W, state.fonts.body);
    draw_label(hdc, "Save clip, no pointer", RIGHT_X, 174, RIGHT_LBL_W, state.fonts.body);
    draw_label(hdc, "Start / stop recording", RIGHT_X, 212, RIGHT_LBL_W, state.fonts.body);

    draw_section(hdc, "WATERMARK", RIGHT_X, 262, 450, state.fonts.bold_small);
    // preview
    native::fill_round_rect(hdc, 696, 300, 38, 30, 6, theme::FIELD);
    native::stroke_round_rect(hdc, 696, 300, 37, 29, 6, theme::BORDER, 1);
    if let Some(img) = state.preview.as_ref() {
        let iw = 30i32;
        let ih = 22i32;
        let mut buf = vec![0xFF00_0000u32 | (theme::FIELD & 0x00FF_FFFF); (iw * ih) as usize];
        let scale = ((iw as f32) / (img.width() as f32)).min((ih as f32) / (img.height() as f32));
        let tw = ((img.width() as f32 * scale) as u32).max(1);
        let th = ((img.height() as f32 * scale) as u32).max(1);
        let scaled = image::imageops::resize(img, tw, th, FilterType::Triangle);
        let ox = (iw as u32 - tw) / 2;
        let oy = (ih as u32 - th) / 2;
        for (ix, iy, sp) in scaled.enumerate_pixels() {
            let dx = ox + ix;
            let dy = oy + iy;
            if dx >= iw as u32 || dy >= ih as u32 {
                continue;
            }
            let a = sp[3] as u32;
            let idx = (dy * iw as u32 + dx) as usize;
            let d = buf[idx];
            let inv = 255 - a;
            let nr = (sp[0] as u32 * a + ((d >> 16) & 0xFF) * inv) / 255;
            let ng = (sp[1] as u32 * a + ((d >> 8) & 0xFF) * inv) / 255;
            let nb = (sp[2] as u32 * a + (d & 0xFF) * inv) / 255;
            buf[idx] = 0xFF00_0000 | (nr << 16) | (ng << 8) | nb;
        }
        native::blit_pixels(hdc, 700, 304, iw, ih, &buf);
    } else {
        native::draw_text(
            hdc,
            "NONE",
            RECT { left: 700, top: 304, right: 730, bottom: 326 },
            theme::MUTED,
            state.fonts.bold_small,
            native::DT_CENTER | native::DT_VCENTER | native::DT_SINGLELINE,
        );
    }
    let display_name = if state.watermark_file.eq_ignore_ascii_case(watermark::DEFAULT_NAME) {
        watermark::DEFAULT_NAME.to_string()
    } else {
        state.watermark_file.clone()
    };
    native::draw_text(
        hdc,
        &display_name,
        RECT { left: 742, top: 300, right: 884, bottom: 330 },
        theme::TEXT,
        state.fonts.body,
        native::DT_LEFT | native::DT_VCENTER | native::DT_SINGLELINE | native::DT_END_ELLIPSIS,
    );
    let pos_text = if state.wm_w > 0 {
        format!("{}x{} @{},{}", state.wm_w, state.wm_h, state.wm_x, state.wm_y)
    } else {
        "bottom left".to_string()
    };
    native::draw_text(
        hdc,
        &pos_text,
        RECT { left: 789, top: 338, right: 900, bottom: 368 },
        theme::MUTED,
        state.fonts.mono_small,
        native::DT_LEFT | native::DT_VCENTER | native::DT_SINGLELINE | native::DT_END_ELLIPSIS,
    );

    draw_section(hdc, "CLIPS", RIGHT_X, 392, 450, state.fonts.bold_small);
    draw_label(hdc, "Folder", RIGHT_X, 428, RIGHT_LBL_W, state.fonts.body);
    native::fill_round_rect(hdc, 696, 428, 188, 30, 6, theme::FIELD);
    native::stroke_round_rect(hdc, 696, 428, 187, 29, 6, theme::BORDER, 1);

    // footer
    native::fill_rect(hdc, 28, 634, W - 56, 1, theme::LINE);
    native::draw_text(
        hdc,
        &state.test_text,
        RECT { left: 180, top: 650, right: 690, bottom: 684 },
        state.test_color,
        state.fonts.body,
        native::DT_LEFT | native::DT_VCENTER | native::DT_SINGLELINE | native::DT_END_ELLIPSIS,
    );
}

unsafe fn paint(hwnd: HWND, state: &SettingsState) {
    let mut ps: gdi::PAINTSTRUCT = zeroed();
    let hdc = gdi::BeginPaint(hwnd, &mut ps);
    let r = native::client_rect(hwnd);
    let cw = r.right.max(1);
    let ch = r.bottom.max(1);
    let mem = gdi::CreateCompatibleDC(hdc);
    let bmp = gdi::CreateCompatibleBitmap(hdc, cw, ch);
    let old = gdi::SelectObject(mem, bmp);
    paint_content(state, mem);
    gdi::BitBlt(hdc, 0, 0, cw, ch, mem, 0, 0, gdi::SRCCOPY);
    gdi::SelectObject(mem, old);
    gdi::DeleteObject(bmp);
    gdi::DeleteDC(mem);
    gdi::EndPaint(hwnd, &ps);
}

unsafe fn try_save(hwnd: HWND, state: &mut SettingsState) {
    for spec in [
        &state.hotkey_clip.spec,
        &state.hotkey_clean.spec,
        &state.hotkey_record.spec,
    ] {
        if config::parse_hotkey(spec).is_none() {
            native::message_box(
                hwnd,
                "Every hotkey needs at least one key that is not a modifier (Ctrl, Shift, Alt, Win).",
                "ClipStrap",
                wm::MB_OK | wm::MB_ICONWARNING,
            );
            return;
        }
    }
    let specs = [&state.hotkey_clip.spec, &state.hotkey_clean.spec, &state.hotkey_record.spec];
    for i in 0..specs.len() {
        for j in (i + 1)..specs.len() {
            if specs[i].eq_ignore_ascii_case(specs[j]) {
                native::message_box(
                    hwnd,
                    &format!(
                        "The hotkey {} is used twice. Pick a different key for each action.",
                        specs[i]
                    ),
                    "ClipStrap",
                    wm::MB_OK | wm::MB_ICONWARNING,
                );
                return;
            }
        }
    }
    state.clip_seconds = state.read_clip_seconds();
    let cfg = state.apply_to(hwnd);
    state.result = Some(cfg);
    wm::DestroyWindow(hwnd);
}

unsafe fn run_encoder_test(hwnd: HWND, state: &mut SettingsState) {
    let enc = ENCODER_VALUES[combo_get(state.cb_encoder).min(4)];
    let qual = QUALITY_VALUES[combo_get(state.cb_quality).min(3)];
    state.test_text = "probing...".to_string();
    state.test_color = theme::MUTED;
    gdi::InvalidateRect(hwnd, null(), 0);
    gdi::UpdateWindow(hwnd);

    let (profile, _) = ffmpeg::probe(&state.ffmpeg, enc, qual);
    state.tested_profile = Some(profile.to_string());
    state.test_text = format!("OK  {}", profile);
    state.test_color = theme::GOOD;
    gdi::InvalidateRect(hwnd, null(), 0);
    gdi::UpdateWindow(hwnd);
}

unsafe fn pick_watermark(hwnd: HWND, state: &mut SettingsState) {
    let path = rfd::FileDialog::new()
        .set_title("Pick the corner image")
        .add_filter("Images (*.png;*.jpg;*.jpeg;*.bmp;*.webp)", &["png", "jpg", "jpeg", "bmp", "webp"])
        .add_filter("All files (*.*)", &["*"])
        .set_directory(config::data_dir())
        .pick_file();
    let Some(path) = path else {
        return;
    };
    match watermark::adopt(&path.to_string_lossy()) {
        Some(stored) => {
            state.watermark_file = stored;
            state.load_preview();
            if !checkbox_get(state.options[0]) {
                checkbox_set(state.options[0], true);
            }
            gdi::InvalidateRect(hwnd, null(), 0);
        }
        None => {
            native::message_box(
                hwnd,
                "That file could not be copied next to the config. Pick another image.",
                "ClipStrap",
                wm::MB_OK | wm::MB_ICONWARNING,
            );
        }
    }
}

unsafe fn place_on_screen(hwnd: HWND, state: &mut SettingsState) {
    let staged = state.apply_to(hwnd);
    let frame = capture::resolve(&staged).region;
    wm::ShowWindow(hwnd, wm::SW_HIDE);
    let result = crate::editor::show(null_mut(), &staged, frame);
    wm::ShowWindow(hwnd, wm::SW_SHOW);
    wm::SetForegroundWindow(hwnd);
    if let Some(b) = result {
        state.wm_x = b.x;
        state.wm_y = b.y;
        state.wm_w = b.w;
        state.wm_h = b.h;
        checkbox_set(state.options[0], true);
    }
    gdi::InvalidateRect(hwnd, null(), 0);
    gdi::UpdateWindow(hwnd);
}

unsafe fn browse_folder(hwnd: HWND, state: &mut SettingsState) {
    let current = native::get_window_text(state.folder_edit);
    let mut dialog = rfd::FileDialog::new().set_title("Where finished clips go");
    if std::path::Path::new(&current).is_dir() {
        dialog = dialog.set_directory(&current);
    }
    if let Some(folder) = dialog.pick_folder() {
        native::set_window_text(state.folder_edit, &folder.to_string_lossy());
        gdi::InvalidateRect(hwnd, null(), 0);
    }
}

unsafe extern "system" fn hotkey_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == wm::WM_NCCREATE {
        let cs = &*(lparam as *const wm::CREATESTRUCTW);
        wm::SetWindowLongPtrW(hwnd, wm::GWLP_USERDATA, cs.lpCreateParams as isize);
        return wm::DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let ptr = wm::GetWindowLongPtrW(hwnd, wm::GWLP_USERDATA) as *mut HotkeyState;
    if ptr.is_null() {
        return wm::DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let st = &mut *ptr;
    st.hwnd = hwnd;
    match msg {
        wm::WM_ERASEBKGND => 1,
        wm::WM_PAINT => {
            let mut ps: gdi::PAINTSTRUCT = zeroed();
            let hdc = gdi::BeginPaint(hwnd, &mut ps);
            let r = native::client_rect(hwnd);
            let w = r.right;
            let h = r.bottom;
            native::fill_rect(hdc, 0, 0, w, h, theme::BG);
            let active = km::GetFocus() == hwnd;
            let body = RectI::from_xywh(0, 0, w - 1, h - 1);
            native::fill_round_rect(hdc, body.left, body.top, body.width(), body.height(), 6, if active { theme::FIELD_HOT } else { theme::FIELD });
            if active {
                native::stroke_round_rect(hdc, 0, 0, w - 1, h - 1, 7, theme::ACCENT, 2);
            }
            native::stroke_round_rect(hdc, body.left, body.top, body.width(), body.height(), 6, if active { theme::ACCENT } else { theme::BORDER }, 1);
            native::draw_text(
                hdc,
                &st.spec,
                RECT { left: 4, top: 0, right: w - 4, bottom: h },
                if active { theme::ACCENT } else { theme::TEXT },
                st.font,
                native::DT_CENTER | native::DT_VCENTER | native::DT_SINGLELINE,
            );
            gdi::EndPaint(hwnd, &ps);
            0
        }
        wm::WM_LBUTTONDOWN => {
            km::SetFocus(hwnd);
            0
        }
        wm::WM_SETFOCUS | wm::WM_KILLFOCUS => {
            gdi::InvalidateRect(hwnd, null(), 0);
            0
        }
        wm::WM_CHAR => 0,
        wm::WM_GETDLGCODE => wm::DLGC_WANTALLKEYS as LRESULT,
        wm::WM_KEYDOWN => {
            let vk = wparam as u32;
            const VK_ESCAPE: u32 = 0x1B;
            if vk == 0
                || vk == VK_ESCAPE
                || vk == 0x10
                || vk == 0x11
                || vk == 0x12
                || vk == 0x5B
                || vk == 0x5C
            {
                return 0;
            }
            let mut parts: Vec<String> = Vec::new();
            if native::key_down(0x11) {
                parts.push("Ctrl".into());
            }
            if native::key_down(0x10) {
                parts.push("Shift".into());
            }
            if native::key_down(0x12) {
                parts.push("Alt".into());
            }
            parts.push(config::key_name_format(vk));
            st.spec = parts.join("+");
            gdi::InvalidateRect(hwnd, null(), 0);
            0
        }
        _ => wm::DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe extern "system" fn settings_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == wm::WM_NCCREATE {
        let cs = &*(lparam as *const wm::CREATESTRUCTW);
        wm::SetWindowLongPtrW(hwnd, wm::GWLP_USERDATA, cs.lpCreateParams as isize);
        return wm::DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let ptr = wm::GetWindowLongPtrW(hwnd, wm::GWLP_USERDATA) as *mut SettingsState;
    if ptr.is_null() {
        return wm::DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let state = &mut *ptr;
    match msg {
        wm::WM_NCCALCSIZE => {
            if wparam != 0 {
                0
            } else {
                wm::DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
        wm::WM_ERASEBKGND => 1,
        wm::WM_NCHITTEST => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            let mut pt = POINT { x, y };
            gdi::ScreenToClient(hwnd, &mut pt);
            if pt.y < 72 {
                wm::HTCAPTION as LRESULT
            } else {
                wm::HTCLIENT as LRESULT
            }
        }
        wm::WM_PAINT => {
            paint(hwnd, state);
            0
        }
        wm::WM_CTLCOLOREDIT | wm::WM_CTLCOLORLISTBOX => {
            let hdc = wparam as HDC;
            gdi::SetTextColor(hdc, theme::TEXT);
            gdi::SetBkColor(hdc, theme::FIELD);
            state.brushes.field as LRESULT
        }
        wm::WM_CTLCOLORSTATIC => {
            let hdc = wparam as HDC;
            let ctl = lparam as HWND;
            let is_field = ctl == state.folder_edit
                || ctl == state.cb_fps
                || ctl == state.cb_quality
                || ctl == state.cb_encoder
                || ctl == state.cb_mode
                || ctl == state.cb_display
                || ctl == state.cb_audio;
            if is_field {
                gdi::SetTextColor(hdc, theme::TEXT);
                gdi::SetBkColor(hdc, theme::FIELD);
                state.brushes.field as LRESULT
            } else {
                gdi::SetTextColor(hdc, theme::TEXT);
                gdi::SetBkColor(hdc, theme::BG);
                state.brushes.bg as LRESULT
            }
        }
        wm::WM_CTLCOLORBTN => {
            let hdc = wparam as HDC;
            gdi::SetTextColor(hdc, theme::TEXT);
            gdi::SetBkColor(hdc, theme::BG);
            state.brushes.bg as LRESULT
        }
        wm::WM_COMMAND => {
            let id = (wparam & 0xFFFF) as i32;
            let code = ((wparam >> 16) & 0xFFFF) as u32;
            match id {
                IDOK if code == wm::BN_CLICKED => try_save(hwnd, state),
                IDCANCEL | ID_CLOSE if code == wm::BN_CLICKED => {
                    wm::DestroyWindow(hwnd);
                }
                ID_MINUS if code == wm::BN_CLICKED => {
                    let cur = state.read_clip_seconds();
                    state.clip_seconds = (cur - 5).clamp(5, 600);
                    native::set_window_text(state.clip_edit, &state.clip_seconds.to_string());
                }
                ID_PLUS if code == wm::BN_CLICKED => {
                    let cur = state.read_clip_seconds();
                    state.clip_seconds = (cur + 5).clamp(5, 600);
                    native::set_window_text(state.clip_edit, &state.clip_seconds.to_string());
                }
                ID_REFRESH if code == wm::BN_CLICKED => {
                    state.load_audio_devices();
                    gdi::InvalidateRect(hwnd, null(), 0);
                }
                ID_CHANGE if code == wm::BN_CLICKED => pick_watermark(hwnd, state),
                ID_PLACE if code == wm::BN_CLICKED => place_on_screen(hwnd, state),
                ID_RESET if code == wm::BN_CLICKED => {
                    state.watermark_file = watermark::DEFAULT_NAME.to_string();
                    state.wm_x = 0;
                    state.wm_y = 0;
                    state.wm_w = 0;
                    state.wm_h = 0;
                    state.load_preview();
                    checkbox_set(state.options[0], true);
                    gdi::InvalidateRect(hwnd, null(), 0);
                }
                ID_BROWSE if code == wm::BN_CLICKED => browse_folder(hwnd, state),
                ID_TEST if code == wm::BN_CLICKED => run_encoder_test(hwnd, state),
                ID_MODE if code == wm::CBN_SELCHANGE => {
                    gdi::InvalidateRect(hwnd, null(), 0);
                }
                _ => {}
            }
            0
        }
        wm::WM_KEYDOWN => {
            let vk = wparam as u32;
            if vk == 0x1B {
                wm::DestroyWindow(hwnd);
                return 0;
            } else if vk == 0x0D {
                try_save(hwnd, state);
                return 0;
            }
            wm::DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        wm::WM_CLOSE => {
            wm::DestroyWindow(hwnd);
            0
        }
        _ => wm::DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Opens the settings window on its own (used by --settings).
pub fn show(owner: HWND, cfg: &AppConfig, ffmpeg: &str) -> Option<AppConfig> {
    register_classes();
    unsafe {
        let mut boxed = Box::new(SettingsState::new(cfg, ffmpeg));
        let ptr = &mut *boxed as *mut SettingsState;
        let class = native::wide(SETTINGS_CLASS);
        let title = native::wide("ClipStrap settings");
        let hwnd = wm::CreateWindowExW(
            0,
            class.as_ptr(),
            title.as_ptr(),
            wm::WS_POPUP | wm::WS_CLIPCHILDREN,
            0,
            0,
            W,
            H,
            owner,
            null_mut(),
            native::module_handle(),
            ptr as *const c_void,
        );
        if hwnd.is_null() {
            return None;
        }
        boxed.hwnd = hwnd;
        setup_controls(&mut boxed);

        let screens = native::screens();
        let primary = screens.iter().find(|s| s.primary).copied().unwrap_or(screens[0]);
        let x = primary.left + (primary.width - W) / 2;
        let y = primary.top + (primary.height - H) / 2;
        wm::SetWindowPos(hwnd, null_mut(), x, y, W, H, wm::SWP_NOZORDER | wm::SWP_FRAMECHANGED);
        let rgn = native::make_round_region(W, H, 8);
        gdi::SetWindowRgn(hwnd, rgn, 1);
        wm::ShowWindow(hwnd, wm::SW_SHOW);
        gdi::UpdateWindow(hwnd);
        if native::hwnd_valid(owner) {
            km::EnableWindow(owner, 0);
        }
        // Topmost on/off brings the window to the front even when a fullscreen app has the
        // foreground, the same trick the C# settings form uses with TopMost + Activate.
        wm::SetWindowPos(
            hwnd,
            wm::HWND_TOPMOST,
            0,
            0,
            0,
            0,
            wm::SWP_NOMOVE | wm::SWP_NOSIZE | wm::SWP_SHOWWINDOW,
        );
        wm::SetWindowPos(
            hwnd,
            wm::HWND_NOTOPMOST,
            0,
            0,
            0,
            0,
            wm::SWP_NOMOVE | wm::SWP_NOSIZE | wm::SWP_SHOWWINDOW,
        );
        wm::SetForegroundWindow(hwnd);
        km::SetFocus(hwnd);

        let mut msg: wm::MSG = zeroed();
        while wm::IsWindow(hwnd) != 0 {
            let r = wm::GetMessageW(&mut msg, null_mut(), 0, 0);
            if r <= 0 {
                break;
            }
            if msg.message == wm::WM_KEYDOWN {
                let vk = msg.wParam as u32;
                if vk == 0x1B || vk == 0x0D {
                    // let the hotkey boxes and open drop-down lists have their keys
                    let focus = km::GetFocus();
                    let mut cls = [0u16; 64];
                    let len = if focus.is_null() {
                        0
                    } else {
                        wm::GetClassNameW(focus, cls.as_mut_ptr(), cls.len() as i32).max(0) as usize
                    };
                    let name = native::from_wide(&cls[..len]);
                    if name == HOTKEY_CLASS
                        || name == "ComboBox"
                        || name == controls::COMBO_CLASS
                        || name == controls::COMBO_POPUP_CLASS
                    {
                        wm::TranslateMessage(&msg);
                        wm::DispatchMessageW(&msg);
                        continue;
                    }
                    if vk == 0x1B {
                        wm::DestroyWindow(hwnd);
                    } else {
                        try_save(hwnd, &mut boxed);
                    }
                    continue;
                }
            }
            wm::TranslateMessage(&msg);
            wm::DispatchMessageW(&msg);
        }
        if native::hwnd_valid(owner) {
            km::EnableWindow(owner, 1);
            wm::SetForegroundWindow(owner);
        }
        let result = boxed.result.take();
        drop(boxed);
        result
    }
}

// references kept so the imports stay meaningful on all targets
#[allow(dead_code)]
fn _unused(_: HGDIOBJ, _: usize) {
    let _ = size_of::<RECT>();
}
