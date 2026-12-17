use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, BOOL, COLORREF, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, POINT,
    RECT, WPARAM,
};
use windows_sys::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
};
use windows_sys::Win32::Graphics::Gdi::{
    self as gdi, BITMAPINFO, BITMAPINFOHEADER, HDC, HFONT, HMONITOR, HRGN,
};
use windows_sys::Win32::System::Registry::HKEY;
use windows_sys::Win32::UI::Shell as shell;
use windows_sys::Win32::UI::WindowsAndMessaging as wm;

pub type WndProc = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RectI {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl RectI {
    pub fn width(&self) -> i32 {
        self.right - self.left
    }
    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }
    pub fn from_xywh(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        }
    }
    pub fn to_rect(&self) -> RECT {
        RECT {
            left: self.left,
            top: self.top,
            right: self.right,
            bottom: self.bottom,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Screen {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
    pub primary: bool,
}

unsafe extern "system" fn monitor_enum(
    hmon: HMONITOR,
    _hdc: HDC,
    _rect: *mut RECT,
    data: LPARAM,
) -> BOOL {
    let list = &mut *(data as *mut Vec<Screen>);
    let mut mi: gdi::MONITORINFOEXW = zeroed();
    mi.monitorInfo.cbSize = size_of::<gdi::MONITORINFOEXW>() as u32;
    if gdi::GetMonitorInfoW(hmon, &mut mi.monitorInfo as *mut _ as *mut gdi::MONITORINFO) != 0 {
        let r = mi.monitorInfo.rcMonitor;
        list.push(Screen {
            left: r.left,
            top: r.top,
            width: r.right - r.left,
            height: r.bottom - r.top,
            primary: (mi.monitorInfo.dwFlags & 1) != 0,
        });
    }
    1
}

/// Same list as C# Screen.AllScreens: primary first, then the rest.
pub fn screens() -> Vec<Screen> {
    let mut list: Vec<Screen> = Vec::new();
    unsafe {
        gdi::EnumDisplayMonitors(null_mut(), null(), Some(monitor_enum), &mut list as *mut _ as LPARAM);
    }
    list.sort_by(|a, b| b.primary.cmp(&a.primary));
    if list.is_empty() {
        list.push(Screen {
            left: 0,
            top: 0,
            width: 1280,
            height: 720,
            primary: true,
        });
    }
    list
}

pub fn screen_from_point(x: i32, y: i32) -> usize {
    let list = screens();
    for (i, s) in list.iter().enumerate() {
        if x >= s.left && x < s.left + s.width && y >= s.top && y < s.top + s.height {
            return i;
        }
    }
    list.iter().position(|s| s.primary).unwrap_or(0)
}

pub fn enum_top_windows<F: FnMut(HWND)>(mut f: F) {
    unsafe extern "system" fn cb<F: FnMut(HWND)>(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let f = &mut *(lparam as *mut F);
        f(hwnd);
        1
    }
    unsafe {
        wm::EnumWindows(Some(cb::<F>), &mut f as *mut F as LPARAM);
    }
}

pub fn window_pid(hwnd: HWND) -> u32 {
    let mut pid = 0u32;
    unsafe {
        wm::GetWindowThreadProcessId(hwnd, &mut pid);
    }
    pid
}

pub fn window_class(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    let len = unsafe { wm::GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    if len <= 0 {
        return String::new();
    }
    from_wide(&buf[..len as usize])
}

pub fn window_title(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    let len = unsafe { wm::GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    if len <= 0 {
        return String::new();
    }
    from_wide(&buf[..len as usize])
}

pub fn is_window_visible(hwnd: HWND) -> bool {
    unsafe { wm::IsWindowVisible(hwnd) != 0 }
}

pub fn is_iconic(hwnd: HWND) -> bool {
    unsafe { wm::IsIconic(hwnd) != 0 }
}

/// Hidden UWP frames stay "visible" to IsWindowVisible; DWM tells the truth.
pub fn is_cloaked(hwnd: HWND) -> bool {
    unsafe {
        let mut cloaked: u32 = 0;
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED as u32,
            &mut cloaked as *mut u32 as *mut c_void,
            size_of::<u32>() as u32,
        ) == 0
            && cloaked != 0
    }
}

/// Visible window bounds without the invisible DWM resize border, so the capture matches what
/// is on screen. Falls back to GetWindowRect when DWM does not answer.
pub fn get_visible_bounds(hwnd: HWND) -> Option<RectI> {
    unsafe {
        let mut r: RECT = zeroed();
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS as u32,
            &mut r as *mut RECT as *mut c_void,
            size_of::<RECT>() as u32,
        ) == 0
            && r.right > r.left
            && r.bottom > r.top
        {
            return Some(RectI {
                left: r.left,
                top: r.top,
                right: r.right,
                bottom: r.bottom,
            });
        }
        if wm::GetWindowRect(hwnd, &mut r) != 0 && r.right > r.left && r.bottom > r.top {
            return Some(RectI {
                left: r.left,
                top: r.top,
                right: r.right,
                bottom: r.bottom,
            });
        }
    }
    None
}

fn process_name(pid: u32) -> String {
    if pid == 0 {
        return String::new();
    }
    unsafe {
        let handle = windows_sys::Win32::System::Threading::OpenProcess(0x1000, 0, pid);
        if handle.is_null() {
            return String::new();
        }
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = windows_sys::Win32::System::Threading::QueryFullProcessImageNameW(
            handle,
            0,
            buf.as_mut_ptr(),
            &mut len,
        );
        CloseHandle(handle);
        if ok == 0 {
            return String::new();
        }
        let full = from_wide(&buf[..len as usize]);
        let base = full.rsplit(['\\', '/']).next().unwrap_or(&full);
        base.trim_end_matches(".exe").to_ascii_lowercase()
    }
}

const PLAYER_PROCESSES: &[&str] = &[
    "robloxplayerbeta",
    "robloxplayer",
    "roblox",
    "windows10universal",
];
const HOST_PROCESSES: &[&str] = &["applicationframehost"];

/// Largest visible window of the Roblox player. Picking the biggest window instead of
/// MainWindowHandle keeps a stray helper window or console from stealing the capture.
pub fn find_roblox_window() -> HWND {
    let mut best: HWND = null_mut();
    let mut best_area: i64 = 0;
    let mut names: HashMap<u32, String> = HashMap::new();

    enum_top_windows(|hwnd| {
        if !is_window_visible(hwnd) || is_iconic(hwnd) || is_cloaked(hwnd) {
            return;
        }
        let Some(rect) = get_visible_bounds(hwnd) else {
            return;
        };
        let w = rect.width() as i64;
        let h = rect.height() as i64;
        if w < 320 || h < 200 {
            return;
        }
        let pid = window_pid(hwnd);
        if pid == 0 {
            return;
        }
        let name = names
            .entry(pid)
            .or_insert_with(|| process_name(pid))
            .clone();

        let mut matched = PLAYER_PROCESSES.contains(&name.as_str());
        if !matched {
            let cls = window_class(hwnd);
            let title = window_title(hwnd);
            let roblox_title = title.to_ascii_lowercase().contains("roblox");
            let host = HOST_PROCESSES.contains(&name.as_str());
            if host && roblox_title {
                matched = true;
            }
            if roblox_title
                && (cls.to_ascii_lowercase().contains("roblox") || name.contains("roblox"))
            {
                matched = true;
            }
            if cls.eq_ignore_ascii_case("WINDOWSCLIENT") && roblox_title {
                matched = true;
            }
        }

        if matched {
            let area = w * h;
            if area > best_area {
                best_area = area;
                best = hwnd;
            }
        }
    });
    best
}

pub fn hwnd_valid(hwnd: HWND) -> bool {
    !hwnd.is_null() && unsafe { wm::IsWindow(hwnd) != 0 }
}

pub fn get_local_time() -> windows_sys::Win32::Foundation::SYSTEMTIME {
    unsafe {
        let mut st = zeroed();
        windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut st);
        st
    }
}

/// File-name stamp: yyyy-MM-dd HH.mm.ss
pub fn timestamp(sep: char) -> String {
    let t = get_local_time();
    format!(
        "{:04}-{:02}-{:02}{}{:02}.{:02}.{:02}",
        t.wYear, t.wMonth, t.wDay, sep, t.wHour, t.wMinute, t.wSecond
    )
}

/// Log stamp: yyyy-MM-dd HH:mm:ss
pub fn log_timestamp() -> String {
    let t = get_local_time();
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    )
}

// ---------------------------------------------------------------- drawing helpers

pub fn create_font(px: i32, bold: bool, face: &str) -> HFONT {
    let name = wide(face);
    unsafe {
        gdi::CreateFontW(
            -px,
            0,
            0,
            0,
            if bold { 700 } else { 400 },
            0,
            0,
            0,
            1,
            0,
            0,
            5,
            0,
            name.as_ptr(),
        )
    }
}

pub fn fill_rect(hdc: HDC, x: i32, y: i32, w: i32, h: i32, color: COLORREF) {
    unsafe {
        let brush = gdi::CreateSolidBrush(color);
        let r = RECT {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        gdi::FillRect(hdc, &r, brush);
        gdi::DeleteObject(brush);
    }
}

pub fn fill_round_rect(hdc: HDC, x: i32, y: i32, w: i32, h: i32, radius: i32, color: COLORREF) {
    unsafe {
        let brush = gdi::CreateSolidBrush(color);
        let old_brush = gdi::SelectObject(hdc, brush);
        let old_pen = gdi::SelectObject(hdc, gdi::GetStockObject(gdi::NULL_PEN));
        gdi::RoundRect(hdc, x, y, x + w, y + h, radius * 2, radius * 2);
        gdi::SelectObject(hdc, old_brush);
        gdi::SelectObject(hdc, old_pen);
        gdi::DeleteObject(brush);
    }
}

pub fn stroke_round_rect(hdc: HDC, x: i32, y: i32, w: i32, h: i32, radius: i32, color: COLORREF, width: i32) {
    unsafe {
        let pen = gdi::CreatePen(gdi::PS_SOLID, width.max(1), color);
        let old_pen = gdi::SelectObject(hdc, pen);
        let old_brush = gdi::SelectObject(hdc, gdi::GetStockObject(gdi::NULL_BRUSH));
        gdi::RoundRect(hdc, x, y, x + w, y + h, radius * 2, radius * 2);
        gdi::SelectObject(hdc, old_pen);
        gdi::SelectObject(hdc, old_brush);
        gdi::DeleteObject(pen);
    }
}

pub fn dashed_rect(hdc: HDC, x: i32, y: i32, w: i32, h: i32, color: COLORREF) {
    unsafe {
        let pen = gdi::CreatePen(gdi::PS_DASH, 1, color);
        let old_pen = gdi::SelectObject(hdc, pen);
        let old_brush = gdi::SelectObject(hdc, gdi::GetStockObject(gdi::NULL_BRUSH));
        gdi::RoundRect(hdc, x, y, x + w, y + h, 8, 8);
        gdi::SelectObject(hdc, old_pen);
        gdi::SelectObject(hdc, old_brush);
        gdi::DeleteObject(pen);
    }
}

pub fn draw_text(hdc: HDC, text: &str, rect: RECT, color: COLORREF, font: HFONT, flags: u32) {
    if text.is_empty() {
        // DrawTextW treats cchText == 0 as "compute the length" and reads the pointer;
        // drawing nothing is the intended result for an empty label.
        return;
    }
    unsafe {
        let mut wide_text: Vec<u16> = text.encode_utf16().collect();
        let mut r = rect;
        let old_font = gdi::SelectObject(hdc, font);
        gdi::SetBkMode(hdc, gdi::TRANSPARENT as i32);
        gdi::SetTextColor(hdc, color);
        gdi::DrawTextW(
            hdc,
            wide_text.as_mut_ptr(),
            wide_text.len() as i32,
            &mut r,
            flags | gdi::DT_NOPREFIX,
        );
        gdi::SelectObject(hdc, old_font);
    }
}

pub const DT_LEFT: u32 = gdi::DT_LEFT;
pub const DT_CENTER: u32 = gdi::DT_CENTER;
pub const DT_RIGHT: u32 = gdi::DT_RIGHT;
pub const DT_VCENTER: u32 = gdi::DT_VCENTER;
pub const DT_SINGLELINE: u32 = gdi::DT_SINGLELINE;
pub const DT_END_ELLIPSIS: u32 = gdi::DT_END_ELLIPSIS;
pub const DT_WORDBREAK: u32 = gdi::DT_WORDBREAK;
pub const DT_TOP: u32 = gdi::DT_TOP;

pub fn make_round_region(w: i32, h: i32, radius: i32) -> HRGN {
    unsafe { gdi::CreateRoundRectRgn(0, 0, w + 1, h + 1, radius * 2, radius * 2) }
}

/// Blits a top-down 0xFFRRGGBB (BGRA in memory) pixel buffer to an HDC.
pub fn blit_pixels(hdc: HDC, x: i32, y: i32, w: i32, h: i32, pixels: &[u32]) {
    if w <= 0 || h <= 0 || pixels.len() < (w * h) as usize {
        return;
    }
    unsafe {
        let mut bi: BITMAPINFO = zeroed();
        bi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = w;
        bi.bmiHeader.biHeight = -h;
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        bi.bmiHeader.biCompression = gdi::BI_RGB;
        gdi::SetDIBitsToDevice(
            hdc,
            x,
            y,
            w as u32,
            h as u32,
            0,
            0,
            0,
            h as u32,
            pixels.as_ptr() as *const c_void,
            &bi,
            gdi::DIB_RGB_COLORS,
        );
    }
}

// ---------------------------------------------------------------- dialogs, shell, sound

pub fn message_box(owner: HWND, text: &str, caption: &str, flags: u32) -> i32 {
    let t = wide(text);
    let c = wide(caption);
    unsafe { wm::MessageBoxW(owner, t.as_ptr(), c.as_ptr(), flags) }
}

pub fn open_folder(path: &str) {
    let op = wide("open");
    let file = wide(path);
    unsafe {
        shell::ShellExecuteW(
            null_mut(),
            op.as_ptr(),
            file.as_ptr(),
            null(),
            null(),
            1,
        );
    }
}

pub fn play_sound(path: &str) {
    let p = wide(path);
    unsafe {
        windows_sys::Win32::Media::Audio::PlaySoundW(
            p.as_ptr(),
            null_mut(),
            windows_sys::Win32::Media::Audio::SND_FILENAME
                | windows_sys::Win32::Media::Audio::SND_ASYNC
                | windows_sys::Win32::Media::Audio::SND_NODEFAULT,
        );
    }
}

pub fn beep() {
    unsafe {
        windows_sys::Win32::System::Diagnostics::Debug::MessageBeep(wm::MB_ICONASTERISK);
    }
}

// ---------------------------------------------------------------- tray icons (drawn in code)

fn in_round_rect(px: f32, py: f32, l: f32, t: f32, r: f32, b: f32, rad: f32) -> bool {
    if px < l || px > r || py < t || py > b {
        return false;
    }
    let cx = if px < l + rad {
        l + rad
    } else if px > r - rad {
        r - rad
    } else {
        px
    };
    let cy = if py < t + rad {
        t + rad
    } else if py > b - rad {
        b - rad
    } else {
        py
    };
    let dx = px - cx;
    let dy = py - cy;
    dx * dx + dy * dy <= rad * rad
}

fn in_triangle(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32, cx: f32, cy: f32) -> bool {
    let d1 = (px - bx) * (ay - by) - (ax - bx) * (py - by);
    let d2 = (px - cx) * (by - cy) - (bx - cx) * (py - cy);
    let d3 = (px - ax) * (cy - ay) - (cx - ax) * (py - ay);
    let has_neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let has_pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
    !(has_neg && has_pos)
}

fn lerp(a: u8, b: u8, t: f32) -> u8 {
    (a as f32 + (b as f32 - a as f32) * t).round().clamp(0.0, 255.0) as u8
}

/// Red on black tray icon: play triangle when idle, red tile with a white stop square when recording.
pub fn make_tray_icon(recording: bool) -> wm::HICON {
    unsafe {
        let memdc = gdi::CreateCompatibleDC(null_mut());
        if memdc.is_null() {
            return wm::LoadIconW(null_mut(), wm::IDI_APPLICATION);
        }
        let mut bi: BITMAPINFO = zeroed();
        bi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = 32;
        bi.bmiHeader.biHeight = -32;
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        bi.bmiHeader.biCompression = gdi::BI_RGB;
        let mut bits: *mut c_void = null_mut();
        let hbmp = gdi::CreateDIBSection(
            memdc,
            &bi,
            gdi::DIB_RGB_COLORS,
            &mut bits,
            null_mut(),
            0,
        );
        if hbmp.is_null() || bits.is_null() {
            gdi::DeleteDC(memdc);
            return wm::LoadIconW(null_mut(), wm::IDI_APPLICATION);
        }
        let px = std::slice::from_raw_parts_mut(bits as *mut u32, 32 * 32);
        px.fill(0);
        for y in 0..32 {
            for x in 0..32 {
                let fx = x as f32 + 0.5;
                let fy = y as f32 + 0.5;
                if !in_round_rect(fx, fy, 1.0, 1.0, 31.0, 31.0, 8.0) {
                    continue;
                }
                let inner = in_round_rect(fx, fy, 2.6, 2.6, 29.4, 29.4, 6.8);
                let t = ((fx + fy - 2.0) / 60.0).clamp(0.0, 1.0);
                let (r, g, b) = if recording {
                    (lerp(255, 120, t), lerp(45, 8, t), lerp(45, 12, t))
                } else {
                    (lerp(26, 8, t), lerp(26, 8, t), lerp(30, 10, t))
                };
                if !inner {
                    let (er, eg, eb) = if recording { (255, 45, 45) } else { (180, 50, 50) };
                    px[(y * 32 + x) as usize] = 0xFF00_0000 | ((er as u32) << 16) | ((eg as u32) << 8) | eb as u32;
                } else {
                    px[(y * 32 + x) as usize] = 0xFF00_0000 | ((r as u32) << 16) | ((g as u32) << 8) | b as u32;
                }
            }
        }
        // pointer / stop symbol
        for y in 0..32 {
            for x in 0..32 {
                let fx = x as f32 + 0.5;
                let fy = y as f32 + 0.5;
                let draw = if recording {
                    (11..=21).contains(&x) && (11..=21).contains(&y)
                } else {
                    in_triangle(fx, fy, 12.5, 9.0, 24.0, 16.0, 12.5, 23.0)
                };
                if draw {
                    px[(y * 32 + x) as usize] = if recording {
                        0xFFFFFFFF
                    } else {
                        0xFF00_0000 | (255 << 16) | (45 << 8) | 45
                    };
                }
            }
        }

        let mask_bytes = [0u8; 128];
        let hbm_mask = gdi::CreateBitmap(32, 32, 1, 1, mask_bytes.as_ptr() as *const c_void);
        let ii = wm::ICONINFO {
            fIcon: 1,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: hbm_mask,
            hbmColor: hbmp,
        };
        let icon = wm::CreateIconIndirect(&ii);
        gdi::DeleteObject(hbmp);
        gdi::DeleteObject(hbm_mask);
        gdi::DeleteDC(memdc);
        if icon.is_null() {
            wm::LoadIconW(null_mut(), wm::IDI_APPLICATION)
        } else {
            icon
        }
    }
}

// ---------------------------------------------------------------- registry (startup, tray promote)

pub fn set_start_with_windows(enabled: bool, exe: &str) -> Result<(), String> {
    unsafe {
        let sub = wide("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
        let mut key: HKEY = null_mut();
        let rc = windows_sys::Win32::System::Registry::RegOpenKeyExW(
            windows_sys::Win32::System::Registry::HKEY_CURRENT_USER,
            sub.as_ptr(),
            0,
            0x20006, // KEY_READ | KEY_SET_VALUE
            &mut key,
        );
        if rc != 0 || key.is_null() {
            return Err(format!("RegOpenKeyExW failed ({})", rc));
        }
        let name = wide("ClipStrap");
        let result = if enabled {
            let value = wide(&format!("\"{}\"", exe));
            windows_sys::Win32::System::Registry::RegSetValueExW(
                key,
                name.as_ptr(),
                0,
                1, // REG_SZ
                value.as_ptr() as *const u8,
                (value.len() * 2) as u32,
            )
        } else {
            windows_sys::Win32::System::Registry::RegDeleteValueW(key, name.as_ptr())
        };
        windows_sys::Win32::System::Registry::RegCloseKey(key);
        if result == 0 || (!enabled && result == 2) {
            Ok(())
        } else {
            Err(format!("registry write failed ({})", result))
        }
    }
}

/// Windows 11 hides new tray icons in the overflow flyout; ask the shell to keep ours visible.
pub fn promote_tray_icon(exe: &str) -> Result<(), String> {
    use windows_sys::Win32::System::Registry as reg;
    unsafe {
        let sub = wide("Control Panel\\NotifyIconSettings");
        let mut settings: HKEY = null_mut();
        let rc = reg::RegOpenKeyExW(reg::HKEY_CURRENT_USER, sub.as_ptr(), 0, 0x20019, &mut settings);
        if rc != 0 || settings.is_null() {
            return Err(format!("open NotifyIconSettings failed ({})", rc));
        }
        let exe_lower = exe.to_ascii_lowercase();
        let mut index = 0u32;
        loop {
            let mut name = [0u16; 256];
            let mut name_len = name.len() as u32;
            let rc = reg::RegEnumKeyExW(
                settings,
                index,
                name.as_mut_ptr(),
                &mut name_len,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
            );
            if rc == 259 {
                break;
            }
            if rc != 0 {
                break;
            }
            index += 1;
            let sub_name = &name[..name_len as usize];
            let mut icon: HKEY = null_mut();
            if reg::RegOpenKeyExW(settings, sub_name.as_ptr(), 0, 0x20019, &mut icon) != 0 || icon.is_null() {
                continue;
            }
            let value_name = wide("ExecutablePath");
            let mut vtype = 0u32;
            let mut buf = [0u16; 1024];
            let mut cb = (buf.len() * 2) as u32;
            let rc = reg::RegQueryValueExW(
                icon,
                value_name.as_ptr(),
                null_mut(),
                &mut vtype,
                buf.as_mut_ptr() as *mut u8,
                &mut cb,
            );
            reg::RegCloseKey(icon);
            if rc != 0 || vtype != 1 {
                continue;
            }
            let path = from_wide(&buf);
            if path.to_ascii_lowercase() != exe_lower {
                continue;
            }

            let mut write: HKEY = null_mut();
            if reg::RegOpenKeyExW(settings, sub_name.as_ptr(), 0, 0x20006, &mut write) != 0 || write.is_null() {
                continue;
            }
            let promoted_name = wide("IsPromoted");
            let mut promoted = 0u32;
            let mut pcb = 4u32;
            let mut ptype = 0u32;
            let q = reg::RegQueryValueExW(
                write,
                promoted_name.as_ptr(),
                null_mut(),
                &mut ptype,
                &mut promoted as *mut u32 as *mut u8,
                &mut pcb,
            );
            if q != 0 || promoted != 1 {
                let one = 1u32;
                reg::RegSetValueExW(
                    write,
                    promoted_name.as_ptr(),
                    0,
                    4, // REG_DWORD
                    &one as *const u32 as *const u8,
                    4,
                );
            }
            reg::RegCloseKey(write);
        }
        reg::RegCloseKey(settings);
    }
    Ok(())
}

// ---------------------------------------------------------------- job objects (ffmpeg dies with the app)

#[repr(C)]
#[derive(Clone, Copy)]
struct IoCounters {
    read_operation_count: u64,
    write_operation_count: u64,
    other_operation_count: u64,
    read_transfer_count: u64,
    write_transfer_count: u64,
    other_transfer_count: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct JobBasicLimitInformation {
    per_process_user_time_limit: i64,
    per_job_user_time_limit: i64,
    limit_flags: u32,
    minimum_working_set_size: usize,
    maximum_working_set_size: usize,
    active_process_limit: u32,
    affinity: usize,
    priority_class: u32,
    scheduling_class: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct JobExtendedLimitInformation {
    basic_limit_information: JobBasicLimitInformation,
    io_info: IoCounters,
    process_memory_limit: usize,
    job_memory_limit: usize,
    peak_process_memory_used: usize,
    peak_job_memory_used: usize,
}

#[link(name = "uxtheme")]
extern "system" {
    fn SetWindowTheme(hwnd: HWND, psz_sub_app_name: *const u16, psz_sub_id_list: *const u16) -> i32;
}

/// Turn off visual styles on one control so its custom dark colors from WM_CTLCOLOR* are used.
pub fn disable_theme(hwnd: HWND) {
    let empty = wide("");
    unsafe {
        SetWindowTheme(hwnd, empty.as_ptr(), empty.as_ptr());
    }
}

extern "system" {
    fn CreateJobObjectW(attributes: *const c_void, name: *const u16) -> HANDLE;
    fn SetInformationJobObject(job: HANDLE, info_class: i32, info: *const c_void, length: u32) -> BOOL;
    fn AssignProcessToJobObject(job: HANDLE, process: HANDLE) -> BOOL;
    fn SetProcessDpiAwarenessContext(value: isize) -> BOOL;
}

pub struct Job {
    handle: HANDLE,
}
unsafe impl Send for Job {}
unsafe impl Sync for Job {}

impl Job {
    pub fn new() -> Self {
        unsafe {
            let handle = CreateJobObjectW(null(), null());
            if !handle.is_null() {
                let mut info: JobExtendedLimitInformation = zeroed();
                info.basic_limit_information.limit_flags = 0x2000; // KILL_ON_JOB_CLOSE
                SetInformationJobObject(
                    handle,
                    9, // JobObjectExtendedLimitInformation
                    &info as *const _ as *const c_void,
                    size_of::<JobExtendedLimitInformation>() as u32,
                );
            }
            Self { handle }
        }
    }

    pub fn add(&self, process: HANDLE) {
        if !self.handle.is_null() && !process.is_null() {
            unsafe {
                AssignProcessToJobObject(self.handle, process);
            }
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe {
                CloseHandle(self.handle);
            }
        }
    }
}

pub fn enable_dpi_awareness() {
    unsafe {
        SetProcessDpiAwarenessContext(-4); // PER_MONITOR_AWARE_V2
    }
}

/// Returns Some(guard) when this is the only copy of the app, or None when another copy runs.
pub fn single_instance() -> Option<HANDLE> {
    let name = wide("ClipStrap.SingleInstance");
    unsafe {
        let handle = windows_sys::Win32::System::Threading::CreateMutexW(null(), 1, name.as_ptr());
        if handle.is_null() {
            return None;
        }
        if GetLastError() == 183 {
            // ERROR_ALREADY_EXISTS
            CloseHandle(handle);
            None
        } else {
            Some(handle)
        }
    }
}

pub fn destroy_icon(icon: wm::HICON) {
    if !icon.is_null() {
        unsafe {
            wm::DestroyIcon(icon);
        }
    }
}

pub fn set_ui_font(control: HWND, font: HFONT) {
    unsafe {
        wm::SendMessageW(control, wm::WM_SETFONT, font as WPARAM, 1);
    }
}

pub fn get_window_text(hwnd: HWND) -> String {
    unsafe {
        let len = wm::GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; len as usize + 1];
        let n = wm::GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        from_wide(&buf[..n.max(0) as usize])
    }
}

pub fn set_window_text(hwnd: HWND, text: &str) {
    let w = wide(text);
    unsafe {
        wm::SetWindowTextW(hwnd, w.as_ptr());
    }
}

pub fn client_rect(hwnd: HWND) -> RectI {
    unsafe {
        let mut r: RECT = zeroed();
        wm::GetClientRect(hwnd, &mut r);
        RectI {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        }
    }
}

pub fn cursor_pos() -> (i32, i32) {
    unsafe {
        let mut p = POINT { x: 0, y: 0 };
        wm::GetCursorPos(&mut p);
        (p.x, p.y)
    }
}

pub fn key_down(vk: i32) -> bool {
    unsafe { (windows_sys::Win32::UI::Input::KeyboardAndMouse::GetKeyState(vk) as i16) < 0 }
}

pub fn exe_path() -> String {
    std::env::current_exe()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default()
}

pub fn module_handle() -> HINSTANCE {
    unsafe { windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(null()) }
}
