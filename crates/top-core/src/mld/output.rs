// SPDX-License-Identifier: MPL-2.0
//! PAC tracks carried by the Mega Drive presentation output.
use top_bus::av::Field;

use super::LdVideo;

impl crate::MdOutput {
    /// Start a new PAC field. Omit this on a stop/resume to retain all tracks.
    pub fn start_ld_field(&mut self) {
        self.ld
            .get_or_insert_with(Default::default)
            .start(self.codes.capacity());
    }
    /// Join the timed tracks to this output's completed canonical VDP field.
    pub fn ld_video(&mut self, field: &Field<'_>) -> Option<LdVideo<'_>> {
        self.ld.as_mut()?.resolve(field)
    }
}
