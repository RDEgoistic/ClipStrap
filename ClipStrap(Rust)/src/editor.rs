use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::Once;

use image::imageops::FilterType;
use image::RgbaImage;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{self as gdi, BITMAPINFO, BITMAPINFOHEADER, HBITMAP, HDC, HFONT, HGDIOBJ, HMONITOR};
use windows_sys::Win32::UI::Input::KeyboardAndMouse as km;
use windows_sys::Win32::UI::WindowsAndMessaging as wm;

use crate::capture::CaptureRegion;
use crate::config::AppConfig;
use crate::native::{self, RectI, Screen};
use crate::theme;
use crate::watermark::{self, WatermarkBox};

const CLASS_NAME: &str = "ClipStrapWatermarkEditor";
const MIN_SIDE: i32 = 24;
const HANDLE_SIZE: i32 = 14;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Handle {
    None,
    Move,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

struct EditorState {
    frame: CaptureRegion,
    screen: Screen,
    rect: WatermarkBox,
    active: Handle,
    start_cursor: (i32, i32),
    start_box: WatermarkBox,
    image: Option<RgbaImage>,
    image_name: String,
    snapshot: Vec<u32>,
    width: i32,
    height: i32,
    memdc: HDC,
    hbmp: HBITMAP,
    old_bmp: HGDIOBJ,
    bits: *mut u32,
    accepted: bool,
    result: Option<WatermarkBox>,
    font_body: HFONT,
    font_bold: HFONT,
}

impl Drop for EditorState {
    fn drop(&mut self) {
        unsafe {
            gdi::SelectObject(self.memdc, self.old_bmp);
            gdi::DeleteObject(self.hbmp);
            gdi::DeleteDC(self.memdc);
            gdi::DeleteObject(self.font_body);
            gdi::DeleteObject(self.font_bold);
        }
    }
}

impl EditorState {
    fn new(cfg: &AppConfig, frame: CaptureRegion, screen: Screen) -> Self {
        let width = screen.width.max(1);
        let height = screen.height.max(1);
        let image_path = watermark::ensure_file(Some(cfg));
        let image = image::open(&image_path).ok().map(|d| d.to_rgba8());
        let image_name = std::path::Path::new(&image_path)
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();

        unsafe {
            let memdc = gdi::CreateCompatibleDC(null_mut());
            let mut bi: BITMAPINFO = zeroed();
            bi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            bi.bmiHeader.biWidth = width;
            bi.bmiHeader.biHeight = -height;
            bi.bmiHeader.biPlanes = 1;
            bi.bmiHeader.biBitCount = 32;
            bi.bmiHeader.biCompression = gdi::BI_RGB;
            let mut bits: *mut c_void = null_mut();
            let hbmp = gdi::CreateDIBSection(memdc, &bi, gdi::DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            let old_bmp = gdi::SelectObject(memdc, hbmp);
            let screen_dc = gdi::GetDC(null_mut());
            let copied = gdi::BitBlt(
                memdc,
                0,
                0,
                width,
                height,
                screen_dc,
                screen.left,
                screen.top,
                gdi::SRCCOPY,
            );
            gdi::ReleaseDC(null_mut(), screen_dc);

            let mut snapshot = vec![0xFF22_2226u32; (width * height) as usize];
            if copied != 0 && !bits.is_null() {
                let px = std::slice::from_raw_parts(bits as *const u32, (width * height) as usize);
                snapshot.copy_from_slice(px);
            }

            Self {
                frame,
                screen,
                rect: watermark::resolve_box(cfg, frame.width, frame.height),
                active: Handle::None,
                start_cursor: (0, 0),
                start_box: WatermarkBox::default(),
                image,
                image_name,
                snapshot,
                width,
                height,
                memdc,
                hbmp,
                old_bmp,
                bits: bits as *mut u32,
                accepted: false,
                result: None,
                font_body: native::create_font(13, false, "Segoe UI"),
                font_bold: native::create_font(13, true, "Segoe UI"),
            }
        }
    }

    fn box_client_rect(&self) -> RectI {
        RectI::from_xywh(
            self.frame.x + self.rect.x,
            self.frame.y + self.rect.y,
            self.rect.w,
            self.rect.h,
        )
    }

    fn handle_at(&self, x: i32, y: i32) -> Handle {
        let b = self.box_client_rect();
        let s = HANDLE_SIZE;
        let corners = [
            (Handle::TopLeft, RectI::from_xywh(b.left - s / 2, b.top - s / 2, s, s)),
            (Handle::TopRight, RectI::from_xywh(b.right - s / 2, b.top - s / 2, s, s)),
            (Handle::BottomLeft, RectI::from_xywh(b.left - s / 2, b.bottom - s / 2, s, s)),
            (Handle::BottomRight, RectI::from_xywh(b.right - s / 2, b.bottom - s / 2, s, s)),
        ];
        for (h, r) in corners {
            if x >= r.left && x < r.right && y >= r.top && y < r.bottom {
                return h;
            }
        }
        if x >= b.left && x < b.right && y >= b.top && y < b.bottom {
            return Handle::Move;
        }
        Handle::None
    }

    fn composite(&mut self) {
        if self.bits.is_null() {
            return;
        }
        let n = (self.width * self.height) as usize;
        let bits = unsafe { std::slice::from_raw_parts_mut(self.bits, n) };
        // faint wash so the overlay reads as a placement screen, not as a new desktop
        for i in 0..n {
            let p = self.snapshot[i];
            let b = (p & 0xFF) * 230 / 255;
            let g = ((p >> 8) & 0xFF) * 230 / 255;
            let r = ((p >> 16) & 0xFF) * 230 / 255;
            bits[i] = 0xFF00_0000 | (r << 16) | (g << 8) | b;
        }
        let Some(image) = self.image.as_ref() else {
            return;
        };
        let bw = self.rect.w.max(1) as u32;
        let bh = self.rect.h.max(1) as u32;
        let scaled = image::imageops::resize(image, bw, bh, FilterType::Triangle);
        let ox = self.frame.x + self.rect.x;
        let oy = self.frame.y + self.rect.y;
        for (ix, iy, sp) in scaled.enumerate_pixels() {
            let dx = ox + ix as i32;
            let dy = oy + iy as i32;
            if dx < 0 || dy < 0 || dx >= self.width || dy >= self.height {
                continue;
            }
            let a = sp[3] as u32;
            if a == 0 {
                continue;
            }
            let idx = (dy * self.width + dx) as usize;
            let d = bits[idx];
            let db = d & 0xFF;
            let dg = (d >> 8) & 0xFF;
            let dr = (d >> 16) & 0xFF;
            let inv = 255 - a;
            let nr = (sp[0] as u32 * a + dr * inv) / 255;
            let ng = (sp[1] as u32 * a + dg * inv) / 255;
            let nb = (sp[2] as u32 * a + db * inv) / 255;
            bits[idx] = 0xFF00_0000 | (nr << 16) | (ng << 8) | nb;
        }
    }

    fn paint(&mut self, hwnd: HWND) {
        unsafe {
            let mut ps: gdi::PAINTSTRUCT = zeroed();
            let hdc = gdi::BeginPaint(hwnd, &mut ps);
            self.composite();
            gdi::BitBlt(hdc, 0, 0, self.width, self.height, self.memdc, 0, 0, gdi::SRCCOPY);

            let b = self.box_client_rect();
            native::dashed_rect(hdc, b.left, b.top, b.width(), b.height(), theme::ACCENT);
            let s = HANDLE_SIZE;
            for (cx, cy) in [
                (b.left, b.top),
                (b.right, b.top),
                (b.left, b.bottom),
                (b.right, b.bottom),
            ] {
                native::fill_rect(hdc, cx - s / 2, cy - s / 2, s, s, theme::ACCENT);
            }

            let text = format!(
                "Drag the image to move it  ·  drag a corner to resize  ·  Enter saves  ·  Esc cancels\n{}   in a {}x{} clip  ·  {}",
                self.rect, self.frame.width, self.frame.height, self.image_name
            );
            let pad = RectI::from_xywh(16, 16, 780, 58);
            native::fill_round_rect(hdc, pad.left, pad.top, pad.width(), pad.height(), 6, theme::rgb(9, 9, 11));
            native::stroke_round_rect(hdc, pad.left, pad.top, pad.width() - 1, pad.height() - 1, 6, theme::ACCENT, 2);
            let tr = RECT {
                left: pad.left + 14,
                top: pad.top + 8,
                right: pad.right - 14,
                bottom: pad.bottom - 8,
            };
            native::draw_text(
                hdc,
                &text,
                tr,
                theme::TEXT,
                self.font_bold,
                native::DT_LEFT | native::DT_TOP | native::DT_WORDBREAK,
            );
            gdi::EndPaint(hwnd, &ps);
        }
    }

    fn set_box(&mut self, hwnd: HWND, nb: WatermarkBox) {
        self.rect = watermark::clamp_box(nb, self.frame.width, self.frame.height);
        unsafe {
            gdi::InvalidateRect(hwnd, null(), 0);
            gdi::UpdateWindow(hwnd);
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == wm::WM_NCCREATE {
        let cs = &*(lparam as *const wm::CREATESTRUCTW);
        wm::SetWindowLongPtrW(hwnd, wm::GWLP_USERDATA, cs.lpCreateParams as isize);
        return wm::DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let ptr = wm::GetWindowLongPtrW(hwnd, wm::GWLP_USERDATA) as *mut EditorState;
    if ptr.is_null() {
        return wm::DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let state = &mut *ptr;

    match msg {
        wm::WM_ERASEBKGND => 1,
        wm::WM_PAINT => {
            state.paint(hwnd);
            0
        }
        wm::WM_LBUTTONDOWN => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            let hit = state.handle_at(x, y);
            state.active = hit;
            if hit != Handle::None {
                state.start_cursor = native::cursor_pos();
                state.start_box = state.rect;
                km::SetCapture(hwnd);
                km::SetFocus(hwnd);
            }
            0
        }
        wm::WM_MOUSEMOVE => {
            if state.active != Handle::None {
                let now = native::cursor_pos();
                let dx = now.0 - state.start_cursor.0;
                let dy = now.1 - state.start_cursor.1;
                let sb = state.start_box;
                let mut left = state.frame.x + sb.x;
                let mut top = state.frame.y + sb.y;
                let mut right = left + sb.w;
                let mut bottom = top + sb.h;
                match state.active {
                    Handle::Move => {
                        left += dx;
                        right += dx;
                        top += dy;
                        bottom += dy;
                    }
                    Handle::TopLeft => {
                        left += dx;
                        top += dy;
                    }
                    Handle::TopRight => {
                        right += dx;
                        top += dy;
                    }
                    Handle::BottomLeft => {
                        left += dx;
                        bottom += dy;
                    }
                    Handle::BottomRight => {
                        right += dx;
                        bottom += dy;
                    }
                    Handle::None => {}
                }
                // keep the dragged edge on the far side of the opposite one
                if right - left < MIN_SIDE {
                    if matches!(state.active, Handle::TopLeft | Handle::BottomLeft) {
                        left = right - MIN_SIDE;
                    } else {
                        right = left + MIN_SIDE;
                    }
                }
                if bottom - top < MIN_SIDE {
                    if matches!(state.active, Handle::TopLeft | Handle::TopRight) {
                        top = bottom - MIN_SIDE;
                    } else {
                        bottom = top + MIN_SIDE;
                    }
                }
                let nb = WatermarkBox {
                    x: left - state.frame.x,
                    y: top - state.frame.y,
                    w: right - left,
                    h: bottom - top,
                };
                state.set_box(hwnd, nb);
            }
            0
        }
        wm::WM_LBUTTONUP => {
            state.active = Handle::None;
            km::ReleaseCapture();
            0
        }
        wm::WM_SETCURSOR => {
            if (lparam & 0xFFFF) as u32 == wm::HTCLIENT {
                let mut pt = windows_sys::Win32::Foundation::POINT { x: 0, y: 0 };
                wm::GetCursorPos(&mut pt);
                gdi::ScreenToClient(hwnd, &mut pt);
                let hit = if state.active != Handle::None {
                    state.active
                } else {
                    state.handle_at(pt.x, pt.y)
                };
                let cursor = match hit {
                    Handle::Move => wm::LoadCursorW(null_mut(), wm::IDC_SIZEALL),
                    Handle::TopLeft | Handle::BottomRight => wm::LoadCursorW(null_mut(), wm::IDC_SIZENWSE),
                    Handle::TopRight | Handle::BottomLeft => wm::LoadCursorW(null_mut(), wm::IDC_SIZENESW),
                    Handle::None => wm::LoadCursorW(null_mut(), wm::IDC_ARROW),
                };
                wm::SetCursor(cursor);
                return 1;
            }
            wm::DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        wm::WM_KEYDOWN => {
            const VK_RETURN: u32 = 0x0D;
            const VK_ESCAPE: u32 = 0x1B;
            const VK_LEFT: u32 = 0x25;
            const VK_UP: u32 = 0x26;
            const VK_RIGHT: u32 = 0x27;
            const VK_DOWN: u32 = 0x28;
            const VK_SHIFT: i32 = 0x10;
            const VK_OEM_PLUS: u32 = 0xBB;
            const VK_OEM_MINUS: u32 = 0xBD;
            const VK_ADD: u32 = 0x6B;
            const VK_SUBTRACT: u32 = 0x6D;
            let vk = wparam as u32;
            if vk == VK_ESCAPE {
                state.accepted = false;
                wm::DestroyWindow(hwnd);
                return 0;
            } else if vk == VK_RETURN {
                state.accepted = true;
                state.result = Some(state.rect);
                wm::DestroyWindow(hwnd);
                return 0;
            } else if matches!(vk, VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN) {
                let step = if native::key_down(VK_SHIFT) { 10 } else { 1 };
                let x = state.rect.x
                    + if vk == VK_LEFT {
                        -step
                    } else if vk == VK_RIGHT {
                        step
                    } else {
                        0
                    };
                let y = state.rect.y
                    + if vk == VK_UP {
                        -step
                    } else if vk == VK_DOWN {
                        step
                    } else {
                        0
                    };
                state.set_box(
                    hwnd,
                    WatermarkBox {
                        x,
                        y,
                        w: state.rect.w,
                        h: state.rect.h,
                    },
                );
                return 0;
            } else if matches!(vk, VK_OEM_PLUS | VK_ADD | VK_OEM_MINUS | VK_SUBTRACT) {
                let factor = if matches!(vk, VK_OEM_PLUS | VK_ADD) { 10 } else { -10 };
                let w = (state.rect.w + factor).max(MIN_SIDE);
                let cx = state.rect.x + state.rect.w / 2;
                let cy = state.rect.y + state.rect.h / 2;
                state.set_box(
                    hwnd,
                    WatermarkBox {
                        x: cx - w / 2,
                        y: cy - w / 2,
                        w,
                        h: w,
                    },
                );
                return 0;
            }
            0
        }
        wm::WM_CLOSE => {
            state.accepted = false;
            wm::DestroyWindow(hwnd);
            0
        }
        _ => wm::DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn register_class() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| unsafe {
        let name = native::wide(CLASS_NAME);
        let wc = wm::WNDCLASSW {
            style: wm::CS_HREDRAW | wm::CS_VREDRAW,
            lpfnWndProc: Some(wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: native::module_handle(),
            hIcon: null_mut(),
            hCursor: wm::LoadCursorW(null_mut(), wm::IDC_ARROW),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: name.as_ptr(),
        };
        wm::RegisterClassW(&wc);
    });
}

/// Shows the watermark over the live screen at the exact size it is stamped. Dragging the
/// middle moves it, dragging a corner resizes it, and the result is a rect in frame pixels of
/// the capture. Committing the rect, or None when the user backed out.
pub fn show(owner: HWND, cfg: &AppConfig, frame: CaptureRegion) -> Option<WatermarkBox> {
    register_class();
    let screens = native::screens();
    let si = frame.output_index.clamp(0, screens.len() as i32 - 1) as usize;
    let screen = *screens.get(si).unwrap_or(&screens[0]);

    let state = EditorState::new(cfg, frame, screen);
    let state_ptr = Box::into_raw(Box::new(state));
    let class = native::wide(CLASS_NAME);
    let title = native::wide("ClipStrap watermark");
    let screen_bounds = RectI::from_xywh(screen.left, screen.top, screen.width, screen.height);
    let hwnd = unsafe {
        wm::CreateWindowExW(
            wm::WS_EX_TOPMOST | wm::WS_EX_TOOLWINDOW,
            class.as_ptr(),
            title.as_ptr(),
            wm::WS_POPUP | wm::WS_VISIBLE,
            screen_bounds.left,
            screen_bounds.top,
            screen_bounds.width(),
            screen_bounds.height(),
            owner,
            null_mut(),
            native::module_handle(),
            state_ptr as *const c_void,
        )
    };
    if hwnd.is_null() {
        unsafe {
            drop(Box::from_raw(state_ptr));
        }
        return None;
    }
    unsafe {
        wm::SetWindowPos(
            hwnd,
            wm::HWND_TOPMOST,
            screen_bounds.left,
            screen_bounds.top,
            screen_bounds.width(),
            screen_bounds.height(),
            wm::SWP_SHOWWINDOW,
        );
        wm::SetForegroundWindow(hwnd);
        km::SetFocus(hwnd);

        let mut msg: wm::MSG = zeroed();
        while wm::IsWindow(hwnd) != 0 {
            let r = wm::GetMessageW(&mut msg, null_mut(), 0, 0);
            if r <= 0 {
                break;
            }
            wm::TranslateMessage(&msg);
            wm::DispatchMessageW(&msg);
        }
        let state = Box::from_raw(state_ptr);
        if state.accepted {
            state.result
        } else {
            None
        }
    }
}

// keep the unused type imports used on all cfg paths
#[allow(dead_code)]
fn _types(_: HMONITOR, _: HDC) {}
