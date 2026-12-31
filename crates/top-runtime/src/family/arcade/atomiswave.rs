// SPDX-License-Identifier: MPL-2.0
//! Atomiswave cabinet saves, ADR-0070. Each set has its own cabinet: a battery
//! SRAM file and, beside it, a file with the changes of the boot flash. That
//! file names the firmware by its digest and holds none of its bytes (U-5902).

use super::{Console, Start, boot_error};
use crate::{
    attachment::image_medium,
    save_media::{Attached, FileSize, SaveFolder, SaveStore},
};
use std::{io, num::NonZeroU64};
use top_core::arcade::drivers::atomiswave::{BOOT_FLASH_CHANGES_OPTION, Saves, boot_flash_image};
use top_host_api::{
    SaveDecl,
    saves::{ClockPart, FirstImage, SaveForm, SaveOwner, SaveSize},
};
use top_session::{
    ArcadeSession,
    arcade::{BOOT_FLASH, NVRAM},
    save_set::DetachReason,
};

const ROLE: &str = "aw-boot-flash";
// The 512 KiB of IC48, with one mark bit for each byte.
const MAX_BODY: u32 = 512 * 1024 / 8 * 9;
pub(super) const BOOT_FLASH_CHANGES: SaveDecl = SaveDecl {
    key: ROLE,
    label: "Atomiswave boot flash changes",
    owner: SaveOwner::Content { role: ROLE },
    size: SaveSize::UpTo(MAX_BODY),
    form: SaveForm::Family,
    clock: ClockPart::None,
    extension: "sav",
    first: FirstImage::Generated,
};

pub(super) fn boot(start: &Start, folder: Option<SaveFolder>) -> io::Result<Console> {
    let leave_unfit = folder.as_ref().is_some_and(|f| f.leave_unfit);
    let mut store = folder.map(SaveStore::open).transpose()?;
    let (mut sram, mut flash) = (Attached::default(), Attached::default());
    if let (Some(store), Some((_, firmware))) = (&mut store, boot_flash_image(&start.regions)) {
        let len = start.game.driver.nvram[0].length as u64;
        sram = store.attach(NVRAM, &start.files(NVRAM)?, FileSize::Exactly(len))?;
        flash = store.attach_family_overlay(
            BOOT_FLASH,
            &start.files(BOOT_FLASH)?,
            "arcade",
            &image_medium(ROLE, firmware),
            MAX_BODY,
        )?;
    }
    let mount = |boot_flash| {
        ArcadeSession::boot_atomiswave(
            start.game,
            &start.regions,
            start.dips.first().copied().unwrap_or_default(),
            Saves {
                sram: sram.memory.as_deref(),
                boot_flash,
            },
            NonZeroU64::MIN,
        )
    };
    let mounted = match mount(flash.memory.as_deref()) {
        Err(top_core::StateError::IncompatibleOption(BOOT_FLASH_CHANGES_OPTION)) if leave_unfit => {
            flash.detached = Some(DetachReason::Unfit);
            mount(None)
        }
        mounted => mounted,
    };
    let mut session = mounted.map_err(|e| boot_error(&e))?;
    for (id, attached) in [(NVRAM, sram), (BOOT_FLASH, flash)] {
        if let Some(why) = attached.detached {
            session.saves().detach(id, why);
        }
    }
    Ok(Console {
        session,
        files: store,
    })
}
