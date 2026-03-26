// ============================================================================
// COLOR CONFIGURATION
//
// Edit these constants to match your terminal/bar theme.
// All changes take effect at compile time — no runtime config needed.
// ============================================================================

// --- Background colors (RGB) ------------------------------------------------
// Used behind each powerline segment's text.

/// Model segment (e.g. "Opus")
pub const BG_MODEL: (u8, u8, u8) = (13, 32, 48);
/// Path segment
pub const BG_PATH: (u8, u8, u8) = (9, 37, 42);
/// Context usage % segment
pub const BG_USAGE: (u8, u8, u8) = (32, 39, 28);
/// Input tokens segment
pub const BG_INPUT: (u8, u8, u8) = (24, 26, 42);
/// Output tokens segment
pub const BG_OUTPUT: (u8, u8, u8) = (13, 40, 38);
/// Time remaining segment
pub const BG_TIME: (u8, u8, u8) = (32, 34, 31);

// --- Foreground (text) color ------------------------------------------------

/// Text color used in all segments.
pub const FG_TEXT: (u8, u8, u8) = (208, 208, 208);

// --- ANSI constants ---------------------------------------------------------

pub const RESET: &str = "\x1b[0m";
pub const BOLD: &str = "\x1b[1m";
pub const SEP: &str = "\u{e0b0}"; // Powerline separator
