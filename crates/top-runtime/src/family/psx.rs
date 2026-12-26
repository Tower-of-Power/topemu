// SPDX-License-Identifier: MPL-2.0
//! The `PlayStation` outside a session: two controller connectors, the buttons
//! on the console and the memory cards (ADR-0053, ADR-0070).

use top_core::psx::card_files::{self, EditError, FileKey};
use top_host_api::{
    DevicePath, SaveDecl,
    saves::{ClockPart, FirstImage, SaveForm, SaveOwner, SaveSize},
};
use top_session::psx::{CONSOLE_CONTROLS, DIGITAL_PAD, MEMORY_CARD, PAD_CONTROLS, card_id};

use super::{
    DeviceDecl, FamilyRuntime, PortDecl, UnitFile, UnitFileError, UnitFileId, UnitFiles, UnitSlot,
};

pub static RUNTIME: &dyn FamilyRuntime = &PlayStation;

struct PlayStation;

const PADS: &[DeviceDecl] = &[DeviceDecl {
    id: DIGITAL_PAD,
    label: "Digital pad",
    controls: Some(&PAD_CONTROLS),
    keys: None,
}];

const PORTS: &[PortDecl] = &[
    PortDecl {
        path: DevicePath::port(0),
        label: "Controller port 1",
        devices: PADS,
    },
    PortDecl {
        path: DevicePath::port(1),
        label: "Controller port 2",
        devices: PADS,
    },
    PortDecl {
        path: DevicePath::CONSOLE,
        label: "Console",
        devices: &[DeviceDecl {
            id: 0,
            label: "Console",
            controls: Some(&CONSOLE_CONTROLS),
            keys: None,
        }],
    },
];

/// Row of the memory card.
pub(crate) const CARD: usize = 0;

/// A new card has nothing on it, and the console offers to format it.
pub(crate) const SAVES: &[SaveDecl] = &[SaveDecl {
    key: "card",
    label: "Memory card",
    owner: SaveOwner::Unit,
    size: SaveSize::Fixed(0x2_0000),
    form: SaveForm::Raw,
    clock: ClockPart::None,
    extension: "mcr",
    first: FirstImage::Fill(0),
}];

pub(crate) const SLOTS: &[UnitSlot; 2] = &[
    UnitSlot {
        at: card_id(0),
        device: MEMORY_CARD,
        label: "Memory card slot 1",
    },
    UnitSlot {
        at: card_id(1),
        device: MEMORY_CARD,
        label: "Memory card slot 2",
    },
];

/// The title of a file, or its name in the directory if it has none. The titles
/// use the wide forms of the Latin letters, which take the room of two.
fn title(file: &card_files::CardFile<'_>) -> String {
    let (title, _) = encoding_rs::SHIFT_JIS.decode_without_bom_handling(file.title);
    let narrow = title.chars().map(|letter| match letter {
        '\u{3000}' => ' ',
        '\u{ff01}'..='\u{ff5e}' => char::from_u32(u32::from(letter) - 0xfee0).unwrap_or(letter),
        letter if letter.is_control() => ' ',
        letter => letter,
    });
    let title = narrow.collect::<String>();
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    if title.is_empty() {
        file.key.name.escape_ascii().to_string()
    } else {
        title
    }
}

/// Its first block, then its name with zeros behind it.
fn file_id(key: FileKey<'_>) -> UnitFileId {
    let mut id = [0; 32];
    id[0] = key.block;
    id[1..=key.name.len()].copy_from_slice(key.name);
    id
}

fn file_key(id: &UnitFileId) -> FileKey<'_> {
    let name = id[1..].split(|&byte| byte == 0).next();
    FileKey {
        block: id[0],
        name: name.unwrap_or_default(),
    }
}

fn refused(error: EditError) -> UnitFileError {
    match error {
        EditError::Missing => UnitFileError::Missing,
        EditError::Damaged => UnitFileError::Damaged,
        EditError::Exists => UnitFileError::Exists,
        EditError::Unformatted => UnitFileError::Unformatted,
        EditError::Full { needed, free } => UnitFileError::Full {
            needed: needed.into(),
            free: free.into(),
        },
    }
}

impl FamilyRuntime for PlayStation {
    fn ports(&self) -> &'static [PortDecl] {
        PORTS
    }

    fn saves(&self) -> &'static [SaveDecl] {
        SAVES
    }

    fn unit_slots(&self) -> &'static [UnitSlot] {
        SLOTS
    }

    fn unit_files(&self, decl: u8, image: &[u8]) -> Option<UnitFiles> {
        let card = image
            .try_into()
            .ok()
            .filter(|_| usize::from(decl) == CARD)?;
        if !card_files::is_formatted(card) {
            return Some(UnitFiles::default());
        }
        let free = card_files::free_blocks(card);
        Some(UnitFiles {
            formatted: true,
            files: card_files::files(card)
                .map(|file| UnitFile {
                    id: file_id(file.key),
                    title: title(&file),
                    blocks: file.blocks.into(),
                })
                .collect(),
            used: (card_files::FILE_BLOCKS - free).into(),
            free: free.into(),
        })
    }

    fn remove_unit_file(
        &self,
        decl: u8,
        image: &mut [u8],
        file: &UnitFileId,
    ) -> Result<(), UnitFileError> {
        match image.try_into() {
            Ok(card) if usize::from(decl) == CARD => {
                card_files::remove(card, file_key(file)).map_err(refused)
            }
            _ => Err(UnitFileError::Unsupported),
        }
    }

    fn copy_unit_file(
        &self,
        decl: u8,
        from: &[u8],
        file: &UnitFileId,
        to: &mut [u8],
    ) -> Result<(), UnitFileError> {
        match (from.try_into(), to.try_into()) {
            (Ok(from), Ok(to)) if usize::from(decl) == CARD => {
                card_files::copy(from, file_key(file), to).map_err(refused)
            }
            _ => Err(UnitFileError::Unsupported),
        }
    }
}

#[cfg(test)]
mod tests {
    use top_host_api::{CoreSession as _, HostEvent, HostEventKind};

    use super::*;
    use crate::{
        family::{check_ports, check_saves, check_unit_slots},
        launch::psx::CARD_LEN,
    };

    /// Issue #4301. The 3.0 North American firmware submits a long list
    /// while drawing the logo. A broken link leaves channel 2 busy at zero.
    /// Observe the list through completion with and without a disc.
    #[test]
    #[ignore = "set PSX_BIOS to North American firmware 3.0 and optionally PSX_DISC to a disc"]
    fn retail_logo_list_completes() {
        use crate::launch::psx::{ConsoleRegion, resolve_firmware};
        use std::{env, path::Path};
        use top_content::{ImportOptions, StreamOptions, playstation_lead_in, stream_disc};
        use top_core::psx::{DiscSet, Machine};

        const SECOND: u64 = 33_868_800;
        let path = env::var_os("PSX_BIOS").expect("PSX_BIOS");
        let firmware = resolve_firmware(
            ConsoleRegion::NorthAmerica,
            Some(Path::new(&path)),
            Path::new(""),
        )
        .unwrap();
        let discs = env::var_os("PSX_DISC").map_or_else(DiscSet::default, |path| {
            let disc = stream_disc(
                Path::new(&path),
                &ImportOptions::new(),
                &StreamOptions::default(),
            )
            .unwrap();
            let lead = playstation_lead_in(disc.toc()).unwrap();
            DiscSet::new([disc.toc().clone().with_lead_in(lead)].into()).unwrap()
        });
        let mut machine = Machine::new(firmware.profile, firmware.bytes[..].into(), discs).unwrap();
        let mut previous = None;
        let mut nodes = 0;
        let mut longest = 0;
        let mut last_progress = 0;
        for half in 1..=24 {
            while machine.board().clock() < half * SECOND / 2 {
                machine.step().unwrap();
                let board = machine.board();
                let dma = board.gpu_dma();
                let address = (dma.busy() && dma.chcr() & 0x600 == 0x400).then(|| dma.madr());
                if address != previous {
                    if address.is_some() {
                        nodes += 1;
                    } else {
                        longest = longest.max(nodes);
                        nodes = 0;
                    }
                    last_progress = board.clock();
                    previous = address;
                }
                assert!(
                    address != Some(0) || board.clock() - last_progress < SECOND / 4,
                    "DMA2 stuck at zero after {nodes} links at clock {}",
                    board.clock()
                );
            }
            let board = machine.board();
            let display = board.gpu().display();
            let light: u64 = board
                .video_memory()
                .iter()
                .map(|p| u64::from(p & 0x7fff))
                .sum();
            eprintln!(
                "clock {} PC {:08x} display {:02x} off {} VRAM sum {light} longest list {longest}",
                board.clock(),
                machine.cpu().pc(),
                display.mode,
                display.off
            );
        }
        assert!(longest >= 500, "longest completed list had {longest} links");
    }

    #[test]
    fn the_lists_are_what_the_session_answers() {
        let session = crate::launch::psx::tests::session();
        assert_eq!(check_ports(PORTS, &session.session), Ok(()));
        assert_eq!(check_saves("psx", SAVES), Ok(()));
        assert_eq!(check_unit_slots(SLOTS, SAVES), Ok(()));
        // The session takes the unit that the list names.
        let mut console = crate::launch::psx::tests::session();
        for (unit, slot) in (1..).zip(SLOTS) {
            let session = &mut console.session;
            let image = session.saves().shelve(vec![0; CARD_LEN].into());
            let mut send = |kind| session.push_event(HostEvent { at: None, kind });
            let path = slot.at.at;
            assert_eq!(send(HostEventKind::Attach { path, device: 0 }), Ok(()));
            let insert = HostEventKind::Insert {
                path,
                device: slot.device,
                medium: [unit; 32],
                image,
                protected: false,
                away: 0,
            };
            assert_eq!(send(insert), Ok(()), "{}", slot.label);
        }
        for slot in 0..2 {
            let id = top_session::psx::card_id(slot);
            assert_eq!(usize::from(id.decl), CARD);
            assert_eq!(id.validate(SAVES), Ok(()));
        }
        let card = SAVES.iter().map(|save| save.size);
        assert!(card.eq([SaveSize::Fixed(CARD_LEN.try_into().unwrap())]));
    }

    #[test]
    fn the_files_of_a_card_have_titles_that_can_be_read() {
        let list = |image: &[u8]| PlayStation.unit_files(0, image);
        assert_eq!(list(&[0; 3]), None);
        let mut card = vec![0; CARD_LEN];
        assert_eq!(PlayStation.unit_files(1, &card), None);
        assert_eq!(list(&card), Some(UnitFiles::default()));

        card[..2].copy_from_slice(b"MC");
        for (block, state, name) in [(1, 0x51, &b"A"[..]), (2, 0x51, b"B\x81"), (3, 0xa0, b"")] {
            let frame = &mut card[block * 128..][..128];
            frame[0] = state;
            frame[8..10].fill(0xff);
            frame[10..10 + name.len()].copy_from_slice(name);
            frame[127] = frame.iter().fold(0, |sum, byte| sum ^ byte);
        }
        // "SAVE", a wide space, "1" and two kana.
        let title = b"SC\x11\x01\x82\x72\x82\x60\x82\x75\x82\x64\x81\x40\x82\x50\x83\x41\x83\x43";
        card[0x2000..0x2000 + title.len()].copy_from_slice(title);
        let file = |block, name: &[u8], title: &str| UnitFile {
            id: file_id(FileKey { block, name }),
            title: title.into(),
            blocks: 1,
        };
        assert_eq!(
            list(&card),
            Some(UnitFiles {
                formatted: true,
                files: vec![
                    file(1, b"A", "SAVE 1\u{30a2}\u{30a4}"),
                    file(2, b"B\x81", "B\\x81")
                ],
                used: 14,
                free: 1,
            })
        );

        // A list gives the ids for a change. One that no longer fits is refused.
        let id = file_id(FileKey {
            block: 2,
            name: b"B\x81",
        });
        let mut remove = |id| PlayStation.remove_unit_file(0, &mut card, id);
        let mut other = id;
        other[0] = 1;
        assert_eq!(remove(&other), Err(UnitFileError::Missing));
        assert_eq!(remove(&id), Ok(()));
        assert_eq!(remove(&id), Err(UnitFileError::Missing));
        assert_eq!(list(&card).unwrap().files.len(), 1);
    }
}
