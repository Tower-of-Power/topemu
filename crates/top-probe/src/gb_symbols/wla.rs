// SPDX-License-Identifier: MPL-2.0
//! Address records from WLA-DX's sectioned symbol format.

use super::{GbSymbolAddress, ImportError, Labels, lines, push_label};

pub(super) fn recognizes(text: &str) -> bool {
    lines(text).any(|(_, row)| matches!(row, "[information]" | "[labels]" | "[symbols]"))
}

pub(super) fn sym(text: &str) -> Result<Labels<'_>, ImportError> {
    let mut labels = Labels::new();
    let mut read_labels = false;
    for (line, row) in lines(text) {
        if row.starts_with('[') {
            read_labels = matches!(row, "[labels]" | "[symbols]");
        } else if read_labels {
            let (value, name) = row
                .split_once(char::is_whitespace)
                .ok_or(ImportError::InvalidLine { line })?;
            let address = GbSymbolAddress::parse(value).ok_or(ImportError::InvalidLine { line })?;
            push_label(&mut labels, address, name.trim(), line)?;
        }
    }
    Ok(labels)
}
