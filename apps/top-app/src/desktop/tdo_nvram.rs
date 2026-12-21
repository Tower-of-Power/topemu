// SPDX-License-Identifier: MPL-2.0
//! Desktop management of the confirmed per-profile `LinkedMem` volume (ADR-0026 D6).

use std::{
    io::{self, Write as _},
    path::PathBuf,
    sync::mpsc,
};

use top_host_api::{TdoNvramBlock, TdoNvramFile, TdoNvramStatus};
use top_runtime::{input::InputProvider, tdo::ProfileNvram};
use top_ui::settings::DataFolder;

use super::Desktop;

#[derive(Default)]
pub(super) struct Manager {
    disk: Option<ProfileNvram>,
    path: PathBuf,
    open: bool,
    confirm: Option<usize>,
    error: Option<String>,
    pending_export: Option<usize>,
    exported: Option<mpsc::Receiver<io::Result<()>>>,
}

use top_ui::tdo_nvram::Action;

impl Manager {
    fn reload(&mut self) {
        self.confirm = None;
        match ProfileNvram::open(self.path.clone()) {
            Ok(disk) => {
                self.disk = Some(disk);
                self.error = None;
            }
            Err(error) => {
                self.disk = None;
                self.error = Some(error.to_string());
            }
        }
    }

    fn export(&mut self, window: &top_platform_sdl::Window, offset: usize) -> io::Result<()> {
        let bytes = self.image()?;
        let file = file_at(bytes, offset)?;
        let end = file
            .data_offset
            .checked_add(file.byte_len)
            .ok_or(io::ErrorKind::InvalidData)?;
        let data = bytes
            .get(file.data_offset..end)
            .ok_or(io::ErrorKind::InvalidData)?
            .to_vec();
        let (send, receive) = mpsc::channel();
        top_platform_sdl::choose_export(
            window,
            &format!("3do-save-{offset:04x}.bin"),
            "bin",
            move |result| {
                let written = result.and_then(|path| {
                    if let Some(path) = path {
                        export_new(&path, &data)?;
                    }
                    Ok(())
                });
                let _ = send.send(written);
            },
        )?;
        self.exported = Some(receive);
        Ok(())
    }

    fn image(&self) -> io::Result<&[u8]> {
        self.disk
            .as_ref()
            .and_then(ProfileNvram::image)
            .ok_or_else(|| io::ErrorKind::NotFound.into())
    }

    fn delete(&mut self, offset: usize) -> io::Result<()> {
        let staged = delete_file(self.image()?, offset)?;
        let disk = self.disk.as_mut().ok_or(io::ErrorKind::NotFound)?;
        disk.replace(staged)
    }
}

/// # Errors
/// Refuses existing files and returns any failure to create or write the export.
pub(super) fn export_new(path: &std::path::Path, data: &[u8]) -> io::Result<()> {
    let mut file = std::fs::File::create_new(path)?;
    if let Err(error) = file.write_all(data).and_then(|()| file.sync_all()) {
        drop(file);
        let _ = std::fs::remove_file(path);
        return Err(error);
    }
    Ok(())
}

fn file_at(bytes: &[u8], offset: usize) -> io::Result<TdoNvramFile> {
    let volume = top_session::parse_tdo_nvram(bytes);
    if volume.status != TdoNvramStatus::Valid {
        return Err(io::ErrorKind::InvalidData.into());
    }
    volume
        .files
        .into_iter()
        .find(|file| file.block.offset == offset)
        .ok_or_else(|| io::ErrorKind::NotFound.into())
}

fn free_before(free: &[TdoNvramBlock], block: TdoNvramBlock) -> Option<TdoNvramBlock> {
    free.iter()
        .copied()
        .find(|prev| prev.offset == block.previous && prev.offset + prev.bytes == block.offset)
}

fn free_after(free: &[TdoNvramBlock], block: TdoNvramBlock) -> Option<TdoNvramBlock> {
    free.iter()
        .copied()
        .find(|next| next.offset == block.next && block.offset + block.bytes == next.offset)
}

fn delete_file(bytes: &[u8], offset: usize) -> io::Result<Vec<u8>> {
    let volume = top_session::parse_tdo_nvram(bytes);
    if volume.status != TdoNvramStatus::Valid {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let block = volume
        .files
        .into_iter()
        .find(|file| file.block.offset == offset)
        .ok_or(io::ErrorKind::NotFound)?
        .block;
    let first = free_before(&volume.free, block).unwrap_or(block);
    let last = free_after(&volume.free, block).unwrap_or(block);
    let mut image = bytes.to_vec();
    let end = last.offset + last.bytes;
    image[first.offset..end].fill(0);
    for (field, value) in [
        0x7aa5_65bd,
        last.next,
        first.previous,
        end - first.offset,
        20,
    ]
    .into_iter()
    .enumerate()
    {
        put_word(&mut image, first.offset + 4 * field, value)?;
    }
    put_word(&mut image, first.previous + 4, first.offset)?;
    put_word(&mut image, last.next + 8, first.offset)?;
    if top_session::parse_tdo_nvram(&image).status != TdoNvramStatus::Valid {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(image)
}

fn put_word(image: &mut [u8], offset: usize, value: usize) -> io::Result<()> {
    let value = u32::try_from(value).map_err(io::Error::other)?;
    image
        .get_mut(offset..offset + 4)
        .ok_or(io::ErrorKind::InvalidData)?
        .copy_from_slice(&value.to_be_bytes());
    Ok(())
}

impl<I: InputProvider + Clone + 'static> Desktop<I> {
    pub(super) fn open_tdo_nvram(&mut self) {
        let config = &self.config.settings;
        let key = self.settings_window.game().unwrap_or_default();
        let profile = crate::launch::tdo::selected_profile(config, key);
        self.tdo_nvram.path = self
            .folders
            .path(DataFolder::Saves, config)
            .join(top_session::tdo_nvram_filename(profile));
        self.tdo_nvram.open = true;
        self.tdo_nvram.reload();
    }

    /// # Errors
    /// Reports an unavailable native picker or invalid selected save.
    pub(super) fn pick_tdo_export(&mut self, window: &top_platform_sdl::Window) -> io::Result<()> {
        self.tdo_nvram
            .pending_export
            .take()
            .map_or(Ok(()), |offset| self.tdo_nvram.export(window, offset))
    }
}

impl Manager {
    pub(super) const fn is_open(&self) -> bool {
        self.open
    }

    pub(super) fn path(&self) -> &std::path::Path {
        &self.path
    }

    pub(super) fn show(&mut self, ui: &mut top_ui::Ui, in_use: bool) {
        if let Some(result) = self
            .exported
            .as_ref()
            .and_then(|receive| receive.try_recv().ok())
        {
            self.exported = None;
            if let Err(error) = result {
                self.error = Some(error.to_string());
            }
        }
        let manager = self;
        if !manager.open {
            return;
        }
        let action = top_ui::tdo_nvram::draw(
            ui,
            top_ui::tdo_nvram::Model {
                path: &manager.path,
                image: manager
                    .disk
                    .as_ref()
                    .and_then(ProfileNvram::image)
                    .map(top_session::parse_tdo_nvram),
                error: manager.error.as_deref(),
                in_use,
            },
            &mut manager.open,
            &mut manager.confirm,
        );
        let result = match action {
            Some(Action::Reload) => {
                manager.reload();
                Ok(())
            }
            Some(Action::Export(offset)) if manager.exported.is_none() => {
                manager.pending_export = Some(offset);
                Ok(())
            }
            Some(Action::Delete(offset)) if !in_use => {
                manager.delete(offset).map(|()| manager.reload())
            }
            _ => Ok(()),
        };
        if let Err(error) = result {
            manager.error = Some(error.to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(any(unix, windows))]
    use std::fs;

    fn image() -> Vec<u8> {
        let mut image = vec![0; 32 * 1024];
        image[..7].copy_from_slice(b"\x01ZZZZZ\x02");
        for (offset, value) in [(0x4c, 1), (0x50, 0x8000), (0x5c, 1), (0x64, 0x84)] {
            put_word(&mut image, offset, value).unwrap();
        }
        for (offset, fields) in [
            (0x84, [0x855a_02b6, 0x98, 0x100, 20, 20]),
            (0x98, [0x7aa5_65bd, 0xb0, 0x84, 24, 20]),
            (0xb0, [0xbe4f_32a6, 0x100, 0x98, 80, 64]),
            (0x100, [0x7aa5_65bd, 0x84, 0xb0, 0x7f00, 20]),
        ] {
            for (index, value) in fields.into_iter().enumerate() {
                put_word(&mut image, offset + 4 * index, value).unwrap();
            }
        }
        put_word(&mut image, 0xb0 + 20, 4).unwrap();
        image[0xd0..0xd4].copy_from_slice(b"demo");
        image[0xf0..0xf4].copy_from_slice(b"save");
        image
    }

    #[test]
    fn linkedmem_export_and_delete_preserve_the_anchor_and_merge_both_neighbours() {
        let image = image();
        let file = file_at(&image, 0xb0).unwrap();
        assert_eq!(file.name, "demo");
        assert_eq!(
            &image[file.data_offset..file.data_offset + file.byte_len],
            b"save"
        );
        let removed = delete_file(&image, 0xb0).unwrap();
        let parsed = top_session::parse_tdo_nvram(&removed);
        assert!(parsed.files.is_empty());
        assert_eq!(parsed.status, TdoNvramStatus::Valid);
        assert_eq!(parsed.free_bytes, Some(0x8000 - 0x98 - 20));
        assert_eq!(parsed.free.len(), 1);
        assert_eq!(parsed.anchor.unwrap().previous, 0x98);
    }

    #[test]
    #[cfg(any(unix, windows))]
    fn stale_manager_cannot_replace_a_newer_confirmed_profile() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("profile.nvram");
        let image = image();
        fs::write(&path, &image).unwrap();
        let mut old = ProfileNvram::open(path.clone()).unwrap();
        let mut recent = ProfileNvram::open(path.clone()).unwrap();
        let deleted = delete_file(&image, 0xb0).unwrap();
        recent.replace(deleted.clone()).unwrap();
        assert!(old.replace(image).is_err());
        assert_eq!(fs::read(path).unwrap(), deleted);
    }

    #[test]
    fn a_corrupt_link_refuses_export_or_delete() {
        let mut image = image();
        put_word(&mut image, 0xb0 + 4, 0xb0).unwrap();
        assert!(file_at(&image, 0xb0).is_err());
        assert!(delete_file(&image, 0xb0).is_err());
    }
}
