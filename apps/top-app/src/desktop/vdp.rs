// SPDX-License-Identifier: MPL-2.0
use super::{Desktop, input};
use std::{io, path::Path};
use top_platform_sdl::Window;
use top_session::PaletteEdit;
use top_ui::vdp::{Action, Export, ExportData};

pub(super) fn sync_capture(game: &mut super::Running, capture: bool) {
    if game.family == top_content::Family::MegaDrive
        && !game.is_pbc()
        && capture != game.palette_capture
    {
        match game
            .core
            .send(top_runtime::Command::CapturePalettePixels(capture))
        {
            Ok(_) => game.palette_capture = capture,
            Err(error) => super::say(&error.to_string()),
        }
    }
}

impl<I: input::InputProvider + Clone + 'static> Desktop<I> {
    pub(super) fn vdp_action(&mut self, action: Action, window: &Window) -> io::Result<()> {
        let Some(game) = &mut self.game else {
            return Ok(());
        };
        let edit = match action {
            Action::SetPalette {
                index,
                word,
                locked,
            } => PaletteEdit::Set {
                index,
                word,
                locked,
            },
            Action::ResetPaletteLocks => PaletteEdit::ResetLocks,
            Action::Save(export) => {
                let title: String = game
                    .title
                    .chars()
                    .map(|c| {
                        if c.is_control() || "/\\:*?\"<>|".contains(c) {
                            '_'
                        } else {
                            c
                        }
                    })
                    .collect();
                let name = format!("{}-{}.{}", title.trim(), export.name, export.extension());
                let sender = self.vdp_exports.0.clone();
                let extension = export.extension();
                return top_platform_sdl::choose_export(window, &name, extension, move |path| {
                    let _ = sender.send((export, path));
                });
            }
        };
        let newly_modified =
            matches!(edit, PaletteEdit::Set { .. }) && !game.core.runtime.status().debug_modified;
        let tag = game.core.send(top_runtime::Command::Palette(edit))?;
        game.pending
            .insert(tag, super::Pending::Palette(newly_modified));
        Ok(())
    }
}

pub(super) fn write_export(export: &Export, path: &Path) -> io::Result<()> {
    match &export.data {
        ExportData::Image(image) => top_runtime::atomic_replace(path, &top_ui::vdp::png(image)?),
        ExportData::Original { bytes, palette } => {
            if let Some(palette) = palette {
                let palette_path = path.with_extension("pal");
                if path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("pal"))
                {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "Choose a .bin name; .pal is reserved for its palette.",
                    ));
                }
                return write_pair(path, bytes, &palette_path, palette, |from, to| {
                    std::fs::rename(from, to)
                });
            }
            top_runtime::atomic_replace(path, bytes)
        }
    }
}

// Two names cannot share a filesystem rename. Stage both payloads before
// publication, and restore the first destination if the second rename fails.
fn write_pair(
    bin: &Path,
    bytes: &[u8],
    pal: &Path,
    palette: &[u8],
    mut rename: impl FnMut(&Path, &Path) -> io::Result<()>,
) -> io::Result<()> {
    use std::{fs, io::Write};
    let directory = bin
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    for path in [bin, pal] {
        match fs::symlink_metadata(path) {
            Ok(metadata) if !metadata.file_type().is_file() => {
                return Err(io::Error::other(
                    "Export destination must be a regular file.",
                ));
            }
            Ok(_) => (),
            Err(error) if error.kind() == io::ErrorKind::NotFound => (),
            Err(error) => return Err(error),
        }
    }
    let mut staged_bin = tempfile::NamedTempFile::new_in(directory)?;
    let mut staged_pal = tempfile::NamedTempFile::new_in(directory)?;
    staged_bin.write_all(bytes)?;
    staged_pal.write_all(palette)?;
    staged_bin.as_file().sync_all()?;
    staged_pal.as_file().sync_all()?;
    let backup = if bin.exists() {
        let backup = tempfile::NamedTempFile::new_in(directory)?;
        fs::copy(bin, backup.path())?;
        Some(backup)
    } else {
        None
    };
    rename(staged_bin.path(), bin)?;
    if let Err(error) = rename(staged_pal.path(), pal) {
        let restored = backup.as_ref().map_or_else(
            || fs::remove_file(bin),
            |backup| fs::rename(backup.path(), bin),
        );
        if let Err(restore) = restored {
            let recovery = backup
                .map(|backup| backup.keep().map(|(_, path)| path))
                .transpose()?;
            return Err(io::Error::other(format!(
                "Export failed: {error}; rollback failed: {restore}; original backup: {recovery:?}"
            )));
        }
        return Err(error);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn original_export_writes_the_chosen_pair_and_rejects_a_palette_name_collision() {
        let scratch = tempfile::tempdir().unwrap();
        let path = scratch.path().join("Game-sprite-07.bin");
        let export = Export {
            name: "sprite-07".into(),
            data: ExportData::Original {
                bytes: vec![0x12; 32],
                palette: Some(vec![0x0e; 32]),
            },
        };
        write_export(&export, &path).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), [0x12; 32]);
        assert_eq!(
            std::fs::read(path.with_extension("pal")).unwrap(),
            [0x0e; 32]
        );
        assert!(write_export(&export, &path.with_extension("pal")).is_err());
        assert!(write_export(&export, &path.with_extension("PAL")).is_err());
        assert_eq!(
            std::fs::read(path.with_extension("pal")).unwrap(),
            [0x0e; 32]
        );
    }
}

#[cfg(test)]
mod pair_tests {
    use super::*;
    #[test]
    fn original_export_rollback_preserves_both_files_and_cleans_temps() {
        for existing in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let bin = dir.path().join("sprite.bin");
            let pal = bin.with_extension("pal");
            if existing {
                std::fs::write(&bin, b"old bin").unwrap();
                std::fs::write(&pal, b"old pal").unwrap();
            }
            let mut calls = 0;
            let result = write_pair(&bin, b"new bin", &pal, b"new pal", |from, to| {
                calls += 1;
                if calls == 2 {
                    Err(io::Error::other("injected second rename failure"))
                } else {
                    std::fs::rename(from, to)
                }
            });
            assert!(result.is_err());
            if existing {
                assert_eq!(std::fs::read(&bin).unwrap(), b"old bin");
                assert_eq!(std::fs::read(&pal).unwrap(), b"old pal");
            } else {
                assert!(!bin.exists() && !pal.exists());
            }
            assert_eq!(
                std::fs::read_dir(dir.path()).unwrap().count(),
                if existing { 2 } else { 0 }
            );
        }
    }
    #[test]
    fn original_export_preflight_failure_keeps_the_other_file() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("sprite.bin");
        let pal = bin.with_extension("pal");
        std::fs::write(&bin, b"old").unwrap();
        std::fs::create_dir(&pal).unwrap();
        assert!(write_pair(&bin, b"new", &pal, b"palette", |a, b| std::fs::rename(a, b)).is_err());
        assert_eq!(std::fs::read(&bin).unwrap(), b"old");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
    }
}
