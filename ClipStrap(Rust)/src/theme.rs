// Red on black. Every control draws itself from these tokens (COLORREF = 0x00BBGGRR).
pub const BG: u32 = 0x000B0909; // (9, 9, 11)
pub const SURFACE: u32 = 0x00151212; // (18, 18, 21)
pub const FIELD: u32 = 0x001C1818; // (24, 24, 28)
pub const FIELD_HOT: u32 = 0x00262020; // (32, 32, 38)
pub const BORDER: u32 = 0x00332C2C; // (44, 44, 51)
pub const LINE: u32 = 0x00241E1E; // (30, 30, 36)
pub const TEXT: u32 = 0x00F5F0F0; // (240, 240, 245)
pub const MUTED: u32 = 0x00928888; // (136, 136, 146)
pub const ACCENT: u32 = 0x002D2DFF; // (255, 45, 45)
pub const ACCENT_DEEP: u32 = 0x00141096; // (150, 16, 20)
pub const ACCENT_GLOW: u32 = 0x002D2DFF;
pub const GOOD: u32 = 0x008CE678; // (120, 230, 140)
pub const BUTTON_HOT: u32 = 0x005A2DFF; // hover border-ish
pub const CARD_BORDER: u32 = 0x00423A3A; // (58, 58, 66)
pub const WHITE: u32 = 0x00FFFFFF;
pub const BLACK: u32 = 0x00000000;

pub fn rgb(r: u8, g: u8, b: u8) -> u32 {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}
