//! Build-generated grayscale coverage masks. Printable ASCII, one 12x16 cell.
//! Source/license and reproducibility settings: vendor/jetbrains-mono/README.md.
const REGULAR: &[u8; 95 * 192] = include_bytes!(concat!(env!("OUT_DIR"), "/terminal-regular.bin"));
const BOLD: &[u8; 95 * 192] = include_bytes!(concat!(env!("OUT_DIR"), "/terminal-bold.bin"));
pub fn glyph(byte: u8, bold: bool) -> &'static [u8] {
    let byte = if (32..=126).contains(&byte) {
        byte
    } else {
        b'?'
    };
    let start = (byte - 32) as usize * 192;
    &(if bold { BOLD } else { REGULAR })[start..start + 192]
}
