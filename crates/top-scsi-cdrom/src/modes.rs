// SPDX-License-Identifier: MPL-2.0
//! MODE SENSE and MODE SELECT.

use alloc::vec::Vec;

use top_scsi::{
    mode::{self, Descriptor},
    sense::Sense,
};

use crate::{CdDrive, Cdb, Format, Window, command::COMMAND_FIELD};

const LIST_LENGTH: Sense = [5, 0x1A, 0];
const LIST_FIELD: Sense = [5, 0x26, 0];
const NO_SAVED_VALUES: Sense = [5, 0x39, 0];
const ALL_PAGES: u8 = 0x3F;

impl CdDrive {
    pub(crate) fn format(&self) -> &'static Format {
        &self.profile.formats[usize::from(self.state.format)]
    }

    pub(crate) fn blocks_per_sector(&self) -> u32 {
        let format = self.format();
        match format.window {
            Window::User => 2048 / u32::from(format.length),
            Window::Raw(_) => 1,
        }
    }

    pub(crate) fn mode_sense(&self, cdb: &Cdb) -> Result<Vec<u8>, Sense> {
        let wanted = cdb[2] & 0x3F;
        let values = cdb[2] >> 6;
        if values == 3 {
            return Err(NO_SAVED_VALUES);
        }
        let format = self.format();
        // Zero blocks stand for the rest of the disc.
        let mut bytes = mode::reply((cdb[1] & 8 == 0).then(|| Descriptor {
            density: format.density,
            blocks: 0,
            length: format.length.into(),
        }));
        bytes[1..3].copy_from_slice(&self.profile.mode_header);
        // Page 0 asks for the header and the descriptor alone.
        let mut found = wanted == 0 || wanted == ALL_PAGES;
        for (page, current) in self.profile.pages.iter().zip(&self.state.pages) {
            if wanted == ALL_PAGES || wanted == page.code {
                found = true;
                let parameters = match values {
                    0 => &current[..page.default.len()],
                    1 => page.changeable,
                    _ => page.default,
                };
                mode::push_page(&mut bytes, page.code, parameters);
            }
        }
        if !found {
            return Err(COMMAND_FIELD);
        }
        mode::finish(&mut bytes, cdb[4].into());
        Ok(bytes)
    }

    pub(crate) fn mode_select(&mut self, list: &[u8]) -> Result<(), Sense> {
        let (descriptor, mut rest) = mode::split(list).ok_or(LIST_LENGTH)?;
        let mut selected = self.state.format;
        if let Some(descriptor) = descriptor {
            let index = self.profile.formats.iter().position(|format| {
                format.density == descriptor.density
                    && u32::from(format.length) == descriptor.length
            });
            let index = index.and_then(|index| u8::try_from(index).ok());
            selected = index.ok_or(LIST_FIELD)?;
        }
        let mut pages = self.state.pages;
        while !rest.is_empty() {
            let (code, parameters, next) = mode::page(rest).ok_or(LIST_LENGTH)?;
            let index = self.profile.pages.iter().position(|page| {
                page.code == code & 0x3F && page.default.len() == parameters.len()
            });
            let index = index.ok_or(LIST_FIELD)?;
            // Quirk 9.
            for ((byte, new), mask) in pages[index]
                .iter_mut()
                .zip(parameters)
                .zip(self.profile.pages[index].changeable)
            {
                *byte = *byte & !mask | new & mask;
            }
            rest = next;
        }
        self.state.format = selected;
        self.state.pages = pages;
        Ok(())
    }
}
