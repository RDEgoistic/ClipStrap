use std::path::Path;

use crate::config::*;

/// Where the watermark sits, in frame pixels of the capture: X/Y measured from the top left,
/// W/H the stamped size. Stored absolute so the clip looks the same no matter how the game moves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WatermarkBox {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl std::fmt::Display for WatermarkBox {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}x{}+{}+{}", self.w, self.h, self.x, self.y)
    }
}

/// Default width as a share of the frame, and the margin from the corner.
pub const WIDTH_FRACTION: f64 = 0.34;
pub const MARGIN: i32 = 24;
pub const DEFAULT_NAME: &str = "asta.png";
pub const PICK_FILTER: &str = "png";
pub const PICK_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "bmp", "webp"];

pub fn file_name(cfg: Option<&AppConfig>) -> String {
    match cfg {
        Some(c) if !c.watermark_file.trim().is_empty() => c.watermark_file.clone(),
        _ => DEFAULT_NAME.into(),
    }
}

pub fn is_default(cfg: Option<&AppConfig>) -> bool {
    file_name(cfg).eq_ignore_ascii_case(DEFAULT_NAME)
}

pub fn path_of(file_name: &str) -> String {
    data_dir().join(file_name).to_string_lossy().into_owned()
}

/// The image to stamp, unpacking the embedded default on first use.
pub fn ensure_file(cfg: Option<&AppConfig>) -> String {
    let name = file_name(cfg);
    if name.eq_ignore_ascii_case(DEFAULT_NAME) {
        return extract_asset(DEFAULT_NAME).unwrap_or_else(|| path_of(DEFAULT_NAME));
    }
    let path = path_of(&name);
    if Path::new(&path).is_file() {
        return path;
    }
    // the picked file vanished: the app still has to save something rather than skip the stamp
    extract_asset(DEFAULT_NAME).unwrap_or(path)
}

/// Copy a picked image next to the config. Answers the stored file name, or None.
pub fn adopt(source: &str) -> Option<String> {
    ensure_data();
    let extension = Path::new(source)
        .extension()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let ext = if extension == "jpeg" { "jpg".to_string() } else { extension };
    let name = format!("user-watermark.{}", ext);
    let target = data_dir().join(&name);
    let src_path = Path::new(source);
    let src_abs = std::fs::canonicalize(src_path).unwrap_or_else(|_| src_path.to_path_buf());
    let dst_abs = std::fs::canonicalize(&target).unwrap_or_else(|_| target.clone());
    if src_abs.to_string_lossy().to_ascii_lowercase() != dst_abs.to_string_lossy().to_ascii_lowercase() {
        std::fs::copy(src_path, &target).ok()?;
    }
    Some(name)
}

/// The box a frame of this size gets when the user has not dragged one yet: bottom left.
pub fn default_box(frame_width: i32, frame_height: i32) -> WatermarkBox {
    let w = ((frame_width as f64 * WIDTH_FRACTION).round() as i32).max(16) & !1;
    let h = (w & !1).max(16);
    place_box(w, h, frame_width, frame_height)
}

/// Pixel bounds on the stored rect that keep the image inside the frame.
pub fn clamp_box(b: WatermarkBox, frame_width: i32, frame_height: i32) -> WatermarkBox {
    let w = b.w.clamp(16, frame_width.max(16));
    let h = b.h.clamp(16, frame_height.max(16));
    let x = b.x.clamp(0, (frame_width - w).max(0));
    let y = b.y.clamp(0, (frame_height - h).max(0));
    WatermarkBox {
        x: x & !1,
        y: y & !1,
        w: w & !1,
        h: h & !1,
    }
}

/// Bottom left with the margin, for a given stamped size.
pub fn place_box(w: i32, h: i32, frame_width: i32, frame_height: i32) -> WatermarkBox {
    clamp_box(
        WatermarkBox {
            x: MARGIN,
            y: frame_height - h - MARGIN,
            w,
            h,
        },
        frame_width,
        frame_height,
    )
}

/// The stored box, or the bottom-left default when the user has not changed it.
pub fn resolve_box(cfg: &AppConfig, frame_width: i32, frame_height: i32) -> WatermarkBox {
    if cfg.watermark_w > 0 && cfg.watermark_h > 0 {
        return clamp_box(
            WatermarkBox {
                x: cfg.watermark_x,
                y: cfg.watermark_y,
                w: cfg.watermark_w,
                h: cfg.watermark_h,
            },
            frame_width,
            frame_height,
        );
    }
    default_box(frame_width, frame_height)
}

/// The two-input filter graph that stamps the box.
pub fn filter_complex(image_path: &str, b: WatermarkBox) -> Vec<String> {
    let w = b.w & !1;
    let h = b.h & !1;
    let x = b.x.max(0) & !1;
    let y = b.y.max(0) & !1;
    let graph = format!(
        "[1:v]scale={}:{}:force_original_aspect_ratio=decrease,pad={}:{}:0:0:color=black@0.0,setsar=1[wm];[0:v][wm]overlay=x={}:y={}:format=yuv420:shortest=1[out]",
        w, h, w, h, x, y
    );
    vec![
        "-loop".into(),
        "1".into(),
        "-i".into(),
        image_path.to_string(),
        "-filter_complex".into(),
        graph,
        "-map".into(),
        "[out]".into(),
        "-map".into(),
        "0:a?".into(),
    ]
}
