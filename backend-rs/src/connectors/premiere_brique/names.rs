//! Names as they are shown: LPB decorates its project names and wallet labels with emoji
//! ("Le Cabas 🎄", "Résidence Sapin 🏗️"); picsou shows them without.

use unicode_normalization::UnicodeNormalization;

/// The name without its emoji and pictographs, nor what only shapes them (variation selectors,
/// zero-width joiners, skin-tone modifiers, keycap and tag marks), with single spaces and no space
/// at either end. Letters, digits, accents, punctuation and other symbols (€, &, °) are kept.
/// Accents are composed first (NFC), so a combining accent stays on its letter. A name made of
/// emoji only comes out empty: the caller picks what to show instead.
pub fn display_name(name: &str) -> String {
    let chars: Vec<char> = name.nfc().collect();
    chars
        .iter()
        .enumerate()
        .filter(|&(i, &c)| !is_emoji_part(c) && !shown_as_emoji(c, chars.get(i + 1)))
        .map(|(_, &c)| c)
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// A text symbol drawn as an emoji (▶️, ©️): one followed by the emoji variation selector. A
/// keycap's digit, `#` or `*` stays ("1️⃣" → "1").
fn shown_as_emoji(c: char, next: Option<&char>) -> bool {
    next == Some(&'\u{FE0F}') && !(c.is_ascii_digit() || c == '#' || c == '*')
}

/// A character that is an emoji or pictograph, or only shapes one.
fn is_emoji_part(c: char) -> bool {
    matches!(
        u32::from(c),
        0x200D                // zero-width joiner
        | 0x20E3              // combining enclosing keycap
        // Drawn as emoji by default (Emoji_Presentation=Yes, Unicode 16 emoji-data.txt), below
        // the pictograph planes: ⌚, ⏳, ◽, ☔, ⚡, ✅, ✨, ❌, ⭐… Other symbols of these blocks
        // (☆, ⌀, ❶, ☀ or ❤ written as text) stay; drawn as emoji with U+FE0F, they go too
        // (`shown_as_emoji`).
        | 0x231A..=0x231B
        | 0x23E9..=0x23EC
        | 0x23F0
        | 0x23F3
        | 0x25FD..=0x25FE
        | 0x2614..=0x2615
        | 0x2648..=0x2653
        | 0x267F
        | 0x2693
        | 0x26A1
        | 0x26AA..=0x26AB
        | 0x26BD..=0x26BE
        | 0x26C4..=0x26C5
        | 0x26CE
        | 0x26D4
        | 0x26EA
        | 0x26F2..=0x26F3
        | 0x26F5
        | 0x26FA
        | 0x26FD
        | 0x2705
        | 0x270A..=0x270B
        | 0x2728
        | 0x274C
        | 0x274E
        | 0x2753..=0x2755
        | 0x2757
        | 0x2795..=0x2797
        | 0x27B0
        | 0x27BF
        | 0x2B1B..=0x2B1C
        | 0x2B50
        | 0x2B55
        | 0xFE00..=0xFE0F     // variation selectors
        // From the pictograph planes up: the emoji and pictographs of Unicode 16 emoji-data.txt
        // (Extended_Pictographic, Emoji_Presentation, Emoji_Modifier, Regional_Indicator):
        // 🎄, 🏗, 🏻, the flags' letters, 🆎. Enclosed letters and digits (🄰, 🅐), geometric
        // shapes, alchemical symbols and arrows of these planes stay.
        | 0x1F000..=0x1F0FF
        | 0x1F10D..=0x1F10F
        | 0x1F12F
        | 0x1F16C..=0x1F171
        | 0x1F17E..=0x1F17F
        | 0x1F18E
        | 0x1F191..=0x1F19A
        | 0x1F1AD..=0x1F1FF
        | 0x1F201..=0x1F20F
        | 0x1F21A
        | 0x1F22F
        | 0x1F232..=0x1F23A
        | 0x1F23C..=0x1F23F
        | 0x1F249..=0x1F53D
        | 0x1F546..=0x1F64F
        | 0x1F680..=0x1F6FF
        | 0x1F774..=0x1F77F
        | 0x1F7D5..=0x1F7FF
        | 0x1F80C..=0x1F80F
        | 0x1F848..=0x1F84F
        | 0x1F85A..=0x1F85F
        | 0x1F888..=0x1F88F
        | 0x1F8AE..=0x1F8FF
        | 0x1F90C..=0x1F93A
        | 0x1F93C..=0x1F945
        | 0x1F947..=0x1FAFF
        | 0x1FC00..=0x1FFFD
        | 0xE0020..=0xE007F // tag characters (subdivision flags)
    )
}

/// The name as shown, or `fallback` when nothing is left of it.
pub(super) fn display_name_or(name: &str, fallback: &str) -> String {
    let shown = display_name(name);
    if shown.is_empty() {
        fallback.to_owned()
    } else {
        shown
    }
}
