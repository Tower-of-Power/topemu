// SPDX-License-Identifier: MPL-2.0
//! Labels for the LSPC viewer.
use top_host_api::LSPC_LINE_LIMIT;
use top_probe::lspc::{FixCell, Strip, dark};

#[must_use]
pub fn describe_strip(strip: &Strip) -> String {
    let chain = match (strip.sticky, strip.chain_from) {
        (true, Some(from)) => format!("sticky from {from}"),
        (true, None) => "sticky (no head)".to_owned(),
        (false, _) => "chain head".to_owned(),
    };
    format!(
        "Sprite {index} {chain}  X {x}  Y {y}  height {height}  H-shrink {h} ({width} px)  V-shrink {v}",
        index = strip.index,
        x = strip.x,
        y = strip.y,
        height = strip.height,
        h = strip.h_shrink,
        width = strip.width,
        v = strip.v_shrink,
    )
}

#[must_use]
pub fn describe_line(line: u16, count: u16) -> String {
    if count > LSPC_LINE_LIMIT {
        format!("Line {line}: {count} sprites, past the 96 limit")
    } else {
        format!("Line {line}: {count} sprites, within the 96 limit")
    }
}

#[must_use]
pub fn describe_fix(cell: FixCell) -> String {
    format!(
        "Column {column} row {row} tile ${tile:04X} palette {palette} bank {bank}",
        column = cell.column,
        row = cell.row,
        tile = cell.tile,
        palette = cell.palette,
        bank = cell.bank,
    )
}

#[must_use]
pub fn describe_pen(bank: bool, palette: u8, pen: u8, word: u16, shadow: bool) -> String {
    let mut text = format!(
        "Bank {bank} palette {palette} pen {pen} ${word:04X}",
        bank = usize::from(bank),
    );
    if dark(word) {
        text.push_str(" dark");
    }
    if shadow {
        text.push_str(", shadow");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_probe::lspc::strips;

    #[test]
    fn labels_distinguish_missing_heads_overflow_and_dark_pens() {
        let mut vram = vec![0; 0x8800 * 2];
        vram[0x8201 * 2 + 1] = 0x40;
        vram[0x8203 * 2 + 1] = 0x40;
        let rows = strips(&vram);
        assert!(describe_strip(&rows[0]).contains("sticky (no head)"));
        assert!(describe_strip(&rows[2]).contains("sticky from 2"));
        assert_eq!(
            describe_line(0, 97),
            "Line 0: 97 sprites, past the 96 limit"
        );
        assert!(describe_pen(false, 0, 1, 0x8f00, true).contains("dark"));
    }
}
