// Dark custom-drawn controls for the settings window: buttons, checkboxes and drop-downs.
// They replace the classic white Win32 controls so the Rust settings window matches V3.

use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::Once;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{self as gdi, HDC, HFONT};
use windows_sys::Win32::UI::Input::KeyboardAndMouse as km;
use windows_sys::Win32::UI::WindowsAndMessaging as wm;

use crate::native;
use crate::theme;

pub const BUTTON_CLASS: &str = "ClipStrapButtonV4";
pub const COMBO_CLASS: &str = "ClipStrapComboV4";
pub const COMBO_POPUP_CLASS: &str = "ClipStrapComboListV4";

const CB_ADDSTRING: u32 = 0x0143;
const CB_GETCOUNT: u32 = 0x0146;
const CB_GETCURSEL: u32 = 0x0147;
const CB_SETCURSEL: u32 = 0x014E;
const CB_RESETCONTENT: u32 = 0x014B;

const BM_GETCHECK: u32 = 0x00F0;
const BM_SETCHECK: u32 = 0x00F1;

const CBN_SELCHANGE_CODE: usize = 1;
const BN_CLICKED_CODE: usize = 0;
const WM_MOUSELEAVE: u32 = 0x02A3;

const CM_POPUP_CLOSED: u32 = wm::WM_APP + 11;
const CM_CLOSE_POPUP: u32 = wm::WM_APP + 10;

const ITEM_HEIGHT: i32 = 28;
const POPUP_PAD: i32 = 4;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ButtonStyle {
    Normal,
    Primary,
    Checkbox,
}

struct ButtonData {
    text: String,
    style: ButtonStyle,
    font: HFONT,
    checked: bool,
    hot: bool,
    pressed: bool,
}

struct ComboData {
    items: Vec<String>,
    index: i32,
    font: HFONT,
    hot: bool,
    popup: HWND,
}

struct PopupData {
    combo: HWND,
    items: Vec<String>,
    selected: i32,
    hover: i32,
    font: HFONT,
    closing: bool,
}

fn track_leave(hwnd: HWND) {
    unsafe {
        let mut tme: km::TRACKMOUSEEVENT = zeroed();
        tme.cbSize = size_of::<km::TRACKMOUSEEVENT>() as u32;
        tme.dwFlags = km::TME_LEAVE;
        tme.hwndTrack = hwnd;
        km::TrackMouseEvent(&mut tme);
    }
}

unsafe fn notify_parent(hwnd: HWND, code: usize) {
    let parent = wm::GetParent(hwnd);
    if parent.is_null() {
        return;
    }
    let id = wm::GetDlgCtrlID(hwnd) as usize & 0xFFFF;
    wm::SendMessageW(
        parent,
        wm::WM_COMMAND,
        (code << 16) | id,
        hwnd as LPARAM,
    );
}

unsafe fn read_wide_ptr(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    while *p.add(len) != 0 {
        len += 1;
    }
    String::from_utf16_lossy(std::slice::from_raw_parts(p, len))
}

// ---------------------------------------------------------------- buttons and checkboxes

unsafe fn paint_button(hwnd: HWND, data: &ButtonData) {
    let mut ps: gdi::PAINTSTRUCT = zeroed();
    let hdc = gdi::BeginPaint(hwnd, &mut ps);
    let r = native::client_rect(hwnd);
    let w = r.right.max(1);
    let h = r.bottom.max(1);
    let focused = km::GetFocus() == hwnd;

    match data.style {
        ButtonStyle::Checkbox => {
            native::fill_rect(hdc, 0, 0, w, h, theme::BG);
            let sz = 16;
            let bx = 2;
            let by = (h - sz) / 2;
            if data.checked {
                native::fill_round_rect(hdc, bx, by, sz, sz, 4, theme::ACCENT);
                let pen = gdi::CreatePen(gdi::PS_SOLID, 2, theme::WHITE);
                let old = gdi::SelectObject(hdc, pen);
                let _ = gdi::MoveToEx(hdc, bx + 4, by + 8, null_mut());
                let _ = gdi::LineTo(hdc, bx + 7, by + 11);
                let _ = gdi::LineTo(hdc, bx + 12, by + 5);
                gdi::SelectObject(hdc, old);
                gdi::DeleteObject(pen);
            } else {
                native::fill_round_rect(
                    hdc,
                    bx,
                    by,
                    sz,
                    sz,
                    4,
                    if data.hot { theme::FIELD_HOT } else { theme::FIELD },
                );
                native::stroke_round_rect(hdc, bx, by, sz - 1, sz - 1, 4, theme::BORDER, 1);
            }
            native::draw_text(
                hdc,
                &data.text,
                RECT {
                    left: 26,
                    top: 0,
                    right: w - 2,
                    bottom: h,
                },
                theme::TEXT,
                data.font,
                native::DT_LEFT | native::DT_VCENTER | native::DT_SINGLELINE | native::DT_END_ELLIPSIS,
            );
        }
        ButtonStyle::Normal | ButtonStyle::Primary => {
            native::fill_rect(hdc, 0, 0, w, h, theme::BG);
            let primary = data.style == ButtonStyle::Primary;
            let (fill, border, text_color) = if primary {
                if data.pressed {
                    (theme::ACCENT_DEEP, theme::ACCENT_DEEP, theme::WHITE)
                } else if data.hot || focused {
                    (theme::rgb(255, 68, 68), theme::rgb(255, 68, 68), theme::WHITE)
                } else {
                    (theme::ACCENT, theme::ACCENT, theme::WHITE)
                }
            } else if data.pressed {
                (theme::SURFACE, theme::ACCENT_DEEP, theme::TEXT)
            } else if data.hot {
                (theme::FIELD_HOT, theme::rgb(190, 62, 62), theme::TEXT)
            } else {
                (theme::FIELD, theme::BORDER, theme::TEXT)
            };
            native::fill_round_rect(hdc, 0, 0, w, h, 6, fill);
            native::stroke_round_rect(hdc, 0, 0, w - 1, h - 1, 6, border, 1);
            native::draw_text(
                hdc,
                &data.text,
                RECT {
                    left: 4,
                    top: 0,
                    right: w - 4,
                    bottom: h,
                },
                text_color,
                data.font,
                native::DT_CENTER | native::DT_VCENTER | native::DT_SINGLELINE | native::DT_END_ELLIPSIS,
            );
        }
    }
    gdi::EndPaint(hwnd, &mut ps);
}

unsafe fn activate_button(hwnd: HWND, data: &mut ButtonData) {
    if data.style == ButtonStyle::Checkbox {
        data.checked = !data.checked;
        gdi::InvalidateRect(hwnd, null(), 0);
    }
    notify_parent(hwnd, BN_CLICKED_CODE);
}

unsafe extern "system" fn button_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == wm::WM_NCCREATE {
        let cs = &*(lparam as *const wm::CREATESTRUCTW);
        wm::SetWindowLongPtrW(hwnd, wm::GWLP_USERDATA, cs.lpCreateParams as isize);
        return wm::DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    if msg == wm::WM_NCDESTROY {
        let ptr = wm::GetWindowLongPtrW(hwnd, wm::GWLP_USERDATA) as *mut ButtonData;
        if !ptr.is_null() {
            drop(Box::from_raw(ptr));
            wm::SetWindowLongPtrW(hwnd, wm::GWLP_USERDATA, 0);
        }
        return wm::DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let ptr = wm::GetWindowLongPtrW(hwnd, wm::GWLP_USERDATA) as *mut ButtonData;
    if ptr.is_null() {
        return wm::DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let data = &mut *ptr;
    match msg {
        wm::WM_ERASEBKGND => 1,
        wm::WM_PAINT => {
            paint_button(hwnd, data);
            0
        }
        wm::WM_MOUSEMOVE => {
            if !data.hot {
                data.hot = true;
                gdi::InvalidateRect(hwnd, null(), 0);
            }
            track_leave(hwnd);
            0
        }
        WM_MOUSELEAVE => {
            data.hot = false;
            data.pressed = false;
            gdi::InvalidateRect(hwnd, null(), 0);
            0
        }
        wm::WM_LBUTTONDOWN => {
            km::SetFocus(hwnd);
            data.pressed = true;
            km::SetCapture(hwnd);
            gdi::InvalidateRect(hwnd, null(), 0);
            0
        }
        wm::WM_LBUTTONUP => {
            let was = data.pressed;
            data.pressed = false;
            if km::GetCapture() == hwnd {
                km::ReleaseCapture();
            }
            gdi::InvalidateRect(hwnd, null(), 0);
            if was {
                activate_button(hwnd, data);
            }
            0
        }
        wm::WM_CAPTURECHANGED => {
            data.pressed = false;
            gdi::InvalidateRect(hwnd, null(), 0);
            0
        }
        wm::WM_KEYDOWN => {
            if wparam == 0x20 || wparam == 0x0D {
                activate_button(hwnd, data);
                return 0;
            }
            wm::DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        wm::WM_KEYUP => {
            if wparam == 0x20 || wparam == 0x0D {
                0
            } else {
                wm::DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
        wm::WM_SETFOCUS | wm::WM_KILLFOCUS => {
            gdi::InvalidateRect(hwnd, null(), 0);
            0
        }
        BM_SETCHECK => {
            data.checked = wparam != 0;
            gdi::InvalidateRect(hwnd, null(), 0);
            0
        }
        BM_GETCHECK => {
            if data.checked {
                1
            } else {
                0
            }
        }
        _ => wm::DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

// ---------------------------------------------------------------- drop-downs

unsafe fn paint_combo(hwnd: HWND, data: &ComboData) {
    let mut ps: gdi::PAINTSTRUCT = zeroed();
    let hdc = gdi::BeginPaint(hwnd, &mut ps);
    let r = native::client_rect(hwnd);
    let w = r.right.max(1);
    let h = r.bottom.max(1);
    let focused = km::GetFocus() == hwnd;
    let active = data.hot || focused || native::hwnd_valid(data.popup);

    native::fill_rect(hdc, 0, 0, w, h, theme::BG);
    native::fill_round_rect(
        hdc,
        0,
        0,
        w,
        h,
        6,
        if active { theme::FIELD_HOT } else { theme::FIELD },
    );
    native::stroke_round_rect(
        hdc,
        0,
        0,
        w - 1,
        h - 1,
        6,
        if active { theme::ACCENT_DEEP } else { theme::BORDER },
        1,
    );

    let text = data
        .items
        .get(data.index.max(0) as usize)
        .map(|s| s.as_str())
        .unwrap_or("");
    native::draw_text(
        hdc,
        text,
        RECT {
            left: 12,
            top: 0,
            right: w - 30,
            bottom: h,
        },
        theme::TEXT,
        data.font,
        native::DT_LEFT | native::DT_VCENTER | native::DT_SINGLELINE | native::DT_END_ELLIPSIS,
    );

    let cx = w - 16;
    let cy = h / 2;
    let pen = gdi::CreatePen(gdi::PS_SOLID, 2, if active { theme::ACCENT } else { theme::MUTED });
    let old = gdi::SelectObject(hdc, pen);
    let _ = gdi::MoveToEx(hdc, cx - 4, cy - 2, null_mut());
    let _ = gdi::LineTo(hdc, cx, cy + 2);
    let _ = gdi::LineTo(hdc, cx + 4, cy - 2);
    gdi::SelectObject(hdc, old);
    gdi::DeleteObject(pen);
    gdi::EndPaint(hwnd, &mut ps);
}

unsafe fn paint_popup(hwnd: HWND, data: &PopupData) {
    let mut ps: gdi::PAINTSTRUCT = zeroed();
    let hdc = gdi::BeginPaint(hwnd, &mut ps);
    let r = native::client_rect(hwnd);
    let w = r.right.max(1);
    let h = r.bottom.max(1);
    native::fill_rect(hdc, 0, 0, w, h, theme::SURFACE);
    native::stroke_round_rect(hdc, 0, 0, w - 1, h - 1, 6, theme::CARD_BORDER, 1);
    for (i, item) in data.items.iter().enumerate() {
        let iy = POPUP_PAD + i as i32 * ITEM_HEIGHT;
        if i as i32 == data.hover {
            native::fill_round_rect(hdc, 4, iy, w - 8, ITEM_HEIGHT, 4, theme::FIELD_HOT);
        }
        let color = if i as i32 == data.selected {
            theme::ACCENT
        } else {
            theme::TEXT
        };
        native::draw_text(
            hdc,
            item,
            RECT {
                left: 12,
                top: iy,
                right: w - 8,
                bottom: iy + ITEM_HEIGHT,
            },
            color,
            data.font,
            native::DT_LEFT | native::DT_VCENTER | native::DT_SINGLELINE | native::DT_END_ELLIPSIS,
        );
    }
    gdi::EndPaint(hwnd, &mut ps);
}

unsafe fn finish_popup(popup: HWND, data: &mut PopupData, choice: Option<usize>) {
    if data.closing {
        return;
    }
    data.closing = true;
    let combo = data.combo;
    if let Some(idx) = choice {
        if native::hwnd_valid(combo) {
            wm::SendMessageW(combo, CB_SETCURSEL, idx as WPARAM, 0);
            let parent = wm::GetParent(combo);
            if !parent.is_null() {
                let id = wm::GetDlgCtrlID(combo) as usize & 0xFFFF;
                wm::SendMessageW(
                    parent,
                    wm::WM_COMMAND,
                    (CBN_SELCHANGE_CODE << 16) | id,
                    combo as LPARAM,
                );
            }
        }
    }
    if km::GetCapture() == popup {
        km::ReleaseCapture();
    }
    if native::hwnd_valid(popup) {
        wm::DestroyWindow(popup);
    }
    if native::hwnd_valid(combo) {
        km::SetFocus(combo);
    }
}

unsafe extern "system" fn popup_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == wm::WM_NCCREATE {
        let cs = &*(lparam as *const wm::CREATESTRUCTW);
        wm::SetWindowLongPtrW(hwnd, wm::GWLP_USERDATA, cs.lpCreateParams as isize);
        return wm::DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    if msg == wm::WM_NCDESTROY {
        let ptr = wm::GetWindowLongPtrW(hwnd, wm::GWLP_USERDATA) as *mut PopupData;
        if !ptr.is_null() {
            if km::GetCapture() == hwnd {
                km::ReleaseCapture();
            }
            let combo = (*ptr).combo;
            if native::hwnd_valid(combo) {
                wm::SendMessageW(combo, CM_POPUP_CLOSED, 0, hwnd as LPARAM);
            }
            drop(Box::from_raw(ptr));
            wm::SetWindowLongPtrW(hwnd, wm::GWLP_USERDATA, 0);
        }
        return wm::DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let ptr = wm::GetWindowLongPtrW(hwnd, wm::GWLP_USERDATA) as *mut PopupData;
    if ptr.is_null() {
        return wm::DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let data = &mut *ptr;
    match msg {
        CM_CLOSE_POPUP => {
            data.closing = true;
            if km::GetCapture() == hwnd {
                km::ReleaseCapture();
            }
            if native::hwnd_valid(hwnd) {
                wm::DestroyWindow(hwnd);
            }
            0
        }
        wm::WM_ERASEBKGND => 1,
        wm::WM_PAINT => {
            paint_popup(hwnd, data);
            0
        }
        wm::WM_MOUSEMOVE => {
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            let idx = (y - POPUP_PAD) / ITEM_HEIGHT;
            let hover = if y >= POPUP_PAD
                && idx >= 0
                && (idx as usize) < data.items.len()
                && y < POPUP_PAD + data.items.len() as i32 * ITEM_HEIGHT
            {
                idx
            } else {
                -1
            };
            if hover != data.hover {
                data.hover = hover;
                gdi::InvalidateRect(hwnd, null(), 0);
            }
            track_leave(hwnd);
            0
        }
        WM_MOUSELEAVE => {
            if data.hover != -1 {
                data.hover = -1;
                gdi::InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        wm::WM_LBUTTONUP => {
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            let idx = (y - POPUP_PAD) / ITEM_HEIGHT;
            let choice = if y >= POPUP_PAD
                && idx >= 0
                && (idx as usize) < data.items.len()
                && y < POPUP_PAD + data.items.len() as i32 * ITEM_HEIGHT
            {
                Some(idx as usize)
            } else {
                None
            };
            finish_popup(hwnd, data, choice);
            0
        }
        wm::WM_KEYDOWN => {
            let vk = wparam as u32;
            const VK_ESCAPE: u32 = 0x1B;
            const VK_RETURN: u32 = 0x0D;
            const VK_UP: u32 = 0x26;
            const VK_DOWN: u32 = 0x28;
            match vk {
                VK_ESCAPE => {
                    finish_popup(hwnd, data, None);
                    0
                }
                VK_UP => {
                    if !data.items.is_empty() {
                        let cur = if data.hover < 0 { data.selected.max(0) } else { data.hover };
                        data.hover = (cur - 1).max(0);
                        gdi::InvalidateRect(hwnd, null(), 0);
                    }
                    0
                }
                VK_DOWN => {
                    if !data.items.is_empty() {
                        let cur = if data.hover < 0 { data.selected.max(0) - 1 } else { data.hover };
                        data.hover = (cur + 1).min(data.items.len() as i32 - 1);
                        gdi::InvalidateRect(hwnd, null(), 0);
                    }
                    0
                }
                VK_RETURN => {
                    let pick = if data.hover >= 0 {
                        Some(data.hover as usize)
                    } else if data.selected >= 0 {
                        Some(data.selected as usize)
                    } else {
                        None
                    };
                    finish_popup(hwnd, data, pick);
                    0
                }
                _ => 0,
            }
        }
        wm::WM_CAPTURECHANGED => {
            if !data.closing {
                data.closing = true;
                if native::hwnd_valid(hwnd) {
                    wm::DestroyWindow(hwnd);
                }
            }
            0
        }
        wm::WM_CLOSE => {
            data.closing = true;
            if km::GetCapture() == hwnd {
                km::ReleaseCapture();
            }
            if native::hwnd_valid(hwnd) {
                wm::DestroyWindow(hwnd);
            }
            0
        }
        _ => wm::DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn open_popup(combo: HWND, data: &mut ComboData) {
    if data.items.is_empty() || native::hwnd_valid(data.popup) {
        return;
    }
    let mut rc: RECT = zeroed();
    wm::GetWindowRect(combo, &mut rc);
    let w = (rc.right - rc.left).max(1);
    let h = data.items.len() as i32 * ITEM_HEIGHT + POPUP_PAD * 2;
    let screens = native::screens();
    let screen = screens
        .iter()
        .find(|s| {
            rc.left >= s.left
                && rc.left < s.left + s.width
                && rc.bottom - 1 >= s.top
                && rc.bottom - 1 < s.top + s.height
        })
        .copied()
        .unwrap_or(screens[0]);
    let mut y = rc.bottom + 2;
    if y + h > screen.top + screen.height {
        y = rc.top - h - 2;
    }
    let x = rc.left
        .max(screen.left)
        .min((screen.left + screen.width - w).max(screen.left));
    let state = Box::new(PopupData {
        combo,
        items: data.items.clone(),
        selected: data.index,
        hover: data.index,
        font: data.font,
        closing: false,
    });
    let cls = native::wide(COMBO_POPUP_CLASS);
    let popup = wm::CreateWindowExW(
        wm::WS_EX_TOOLWINDOW | wm::WS_EX_TOPMOST,
        cls.as_ptr(),
        null(),
        wm::WS_POPUP,
        x,
        y,
        w,
        h,
        combo,
        null_mut(),
        native::module_handle(),
        Box::into_raw(state) as *const c_void,
    );
    if popup.is_null() {
        return;
    }
    let rgn = native::make_round_region(w, h, 6);
    gdi::SetWindowRgn(popup, rgn, 1);
    wm::ShowWindow(popup, wm::SW_SHOWNOACTIVATE);
    gdi::UpdateWindow(popup);
    km::SetCapture(popup);
    let _ = km::SetFocus(popup);
    data.popup = popup;
    gdi::InvalidateRect(combo, null(), 0);
}

unsafe extern "system" fn combo_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == wm::WM_NCCREATE {
        let cs = &*(lparam as *const wm::CREATESTRUCTW);
        wm::SetWindowLongPtrW(hwnd, wm::GWLP_USERDATA, cs.lpCreateParams as isize);
        return wm::DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    if msg == wm::WM_NCDESTROY {
        let ptr = wm::GetWindowLongPtrW(hwnd, wm::GWLP_USERDATA) as *mut ComboData;
        if !ptr.is_null() {
            let popup = (*ptr).popup;
            if native::hwnd_valid(popup) {
                wm::SendMessageW(popup, CM_CLOSE_POPUP, 0, 0);
            }
            drop(Box::from_raw(ptr));
            wm::SetWindowLongPtrW(hwnd, wm::GWLP_USERDATA, 0);
        }
        return wm::DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let ptr = wm::GetWindowLongPtrW(hwnd, wm::GWLP_USERDATA) as *mut ComboData;
    if ptr.is_null() {
        return wm::DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let data = &mut *ptr;
    match msg {
        CM_POPUP_CLOSED => {
            if lparam as HWND == data.popup {
                data.popup = null_mut();
                gdi::InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        wm::WM_ERASEBKGND => 1,
        wm::WM_PAINT => {
            paint_combo(hwnd, data);
            0
        }
        wm::WM_MOUSEMOVE => {
            if !data.hot {
                data.hot = true;
                gdi::InvalidateRect(hwnd, null(), 0);
            }
            track_leave(hwnd);
            0
        }
        WM_MOUSELEAVE => {
            data.hot = false;
            gdi::InvalidateRect(hwnd, null(), 0);
            0
        }
        wm::WM_LBUTTONDOWN => {
            km::SetFocus(hwnd);
            0
        }
        wm::WM_LBUTTONUP => {
            open_popup(hwnd, data);
            0
        }
        wm::WM_KEYDOWN => {
            let vk = wparam as u32;
            match vk {
                0x20 | 0x0D | 0x28 => {
                    open_popup(hwnd, data);
                    0
                }
                0x26 => {
                    if data.index > 0 {
                        data.index -= 1;
                        let idx = data.index as usize;
                        gdi::InvalidateRect(hwnd, null(), 0);
                        let a = wm::GetParent(hwnd);
                        if !a.is_null() {
                            let id = wm::GetDlgCtrlID(hwnd) as usize & 0xFFFF;
                            wm::SendMessageW(
                                a,
                                wm::WM_COMMAND,
                                (CBN_SELCHANGE_CODE << 16) | id,
                                hwnd as LPARAM,
                            );
                        }
                        let _ = idx;
                    }
                    0
                }
                _ => 0,
            }
        }
        wm::WM_SETFOCUS | wm::WM_KILLFOCUS => {
            gdi::InvalidateRect(hwnd, null(), 0);
            0
        }
        CB_ADDSTRING => {
            let item = read_wide_ptr(lparam as *const u16);
            data.items.push(item);
            (data.items.len() - 1) as LRESULT
        }
        CB_RESETCONTENT => {
            if native::hwnd_valid(data.popup) {
                wm::SendMessageW(data.popup, CM_CLOSE_POPUP, 0, 0);
            }
            data.items.clear();
            data.index = -1;
            gdi::InvalidateRect(hwnd, null(), 0);
            0
        }
        CB_SETCURSEL => {
            let idx = wparam as i32;
            if idx >= -1 && idx < data.items.len() as i32 {
                data.index = idx;
                gdi::InvalidateRect(hwnd, null(), 0);
            }
            data.index as LRESULT
        }
        CB_GETCURSEL => data.index as LRESULT,
        CB_GETCOUNT => data.items.len() as LRESULT,
        _ => wm::DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

// ---------------------------------------------------------------- class registration and factories

/// Remove any classic border from a native edit control so it sits cleanly inside our dark field.
pub fn strip_border(hwnd: HWND) {
    unsafe {
        let style = wm::GetWindowLongPtrW(hwnd, wm::GWL_STYLE);
        let clear = (wm::WS_BORDER | wm::WS_DLGFRAME) as isize;
        if style & clear != 0 {
            wm::SetWindowLongPtrW(hwnd, wm::GWL_STYLE, style & !clear);
        }
        let ex = wm::GetWindowLongPtrW(hwnd, wm::GWL_EXSTYLE);
        let clear_ex = (wm::WS_EX_CLIENTEDGE | wm::WS_EX_STATICEDGE) as isize;
        if ex & clear_ex != 0 {
            wm::SetWindowLongPtrW(hwnd, wm::GWL_EXSTYLE, ex & !clear_ex);
        }
        wm::SetWindowPos(
            hwnd,
            null_mut(),
            0,
            0,
            0,
            0,
            wm::SWP_NOMOVE | wm::SWP_NOSIZE | wm::SWP_NOZORDER | wm::SWP_FRAMECHANGED,
        );
    }
}

pub fn register_classes() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| unsafe {
        let hand = wm::LoadCursorW(null_mut(), wm::IDC_HAND);
        let arrow = wm::LoadCursorW(null_mut(), wm::IDC_ARROW);

        let btn_name = native::wide(BUTTON_CLASS);
        let btn = wm::WNDCLASSW {
            style: wm::CS_HREDRAW | wm::CS_VREDRAW,
            lpfnWndProc: Some(button_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: native::module_handle(),
            hIcon: null_mut(),
            hCursor: hand,
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: btn_name.as_ptr(),
        };
        wm::RegisterClassW(&btn);

        let combo_name = native::wide(COMBO_CLASS);
        let combo = wm::WNDCLASSW {
            style: wm::CS_HREDRAW | wm::CS_VREDRAW,
            lpfnWndProc: Some(combo_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: native::module_handle(),
            hIcon: null_mut(),
            hCursor: hand,
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: combo_name.as_ptr(),
        };
        wm::RegisterClassW(&combo);

        let popup_name = native::wide(COMBO_POPUP_CLASS);
        let popup = wm::WNDCLASSW {
            style: wm::CS_HREDRAW | wm::CS_VREDRAW,
            lpfnWndProc: Some(popup_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: native::module_handle(),
            hIcon: null_mut(),
            hCursor: arrow,
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: popup_name.as_ptr(),
        };
        wm::RegisterClassW(&popup);
    });
}

pub fn make_button(
    parent: HWND,
    text: &str,
    style: ButtonStyle,
    font: HFONT,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    id: i32,
) -> HWND {
    register_classes();
    let data = Box::new(ButtonData {
        text: text.to_string(),
        style,
        font,
        checked: false,
        hot: false,
        pressed: false,
    });
    let cls = native::wide(BUTTON_CLASS);
    unsafe {
        wm::CreateWindowExW(
            0,
            cls.as_ptr(),
            null(),
            wm::WS_CHILD | wm::WS_VISIBLE | wm::WS_TABSTOP,
            x,
            y,
            w,
            h,
            parent,
            id as usize as *mut c_void,
            native::module_handle(),
            Box::into_raw(data) as *const c_void,
        )
    }
}

pub fn make_combo(parent: HWND, font: HFONT, x: i32, y: i32, w: i32, h: i32, id: i32) -> HWND {
    register_classes();
    let data = Box::new(ComboData {
        items: Vec::new(),
        index: -1,
        font,
        hot: false,
        popup: null_mut(),
    });
    let cls = native::wide(COMBO_CLASS);
    unsafe {
        wm::CreateWindowExW(
            0,
            cls.as_ptr(),
            null(),
            wm::WS_CHILD | wm::WS_VISIBLE | wm::WS_TABSTOP,
            x,
            y,
            w,
            h,
            parent,
            id as usize as *mut c_void,
            native::module_handle(),
            Box::into_raw(data) as *const c_void,
        )
    }
}

// keep imports meaningful on all targets
#[allow(dead_code)]
fn _unused(_: HDC) {}
