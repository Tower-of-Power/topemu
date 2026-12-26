// SPDX-License-Identifier: MPL-2.0
//! Writes the patched image a running game started from to a file the player
//! chooses. The image is the player's own game, so it only goes to that file.
use super::Desktop;
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::mpsc::Receiver,
    thread,
};
use top_content::Source;
use top_i18n::t;
use top_runtime::input::InputProvider;

/// A finished export: the file written, or nothing after a cancel.
pub(super) type Exported = Receiver<io::Result<Option<PathBuf>>>;

impl<I: InputProvider + Clone + 'static> Desktop<I> {
    pub(super) fn export_patched_rom(
        &mut self,
        window: &top_platform_sdl::Window,
    ) -> io::Result<()> {
        // One file chooser at a time.
        if self.patched_export.is_some() {
            return Ok(());
        }
        let Some(game) = &self.game else {
            return Ok(());
        };
        let Some(image) = game.patched.clone() else {
            return Ok(());
        };
        let Some(source) = game.locator.file().cloned() else {
            return Ok(());
        };
        let extension = extension(&source);
        let name = format!("{}.{extension}", file_stem(&game.title));
        let (send, receive) = std::sync::mpsc::channel();
        top_platform_sdl::choose_export(window, &name, &extension, move |choice| {
            let path = match choice {
                Ok(Some(path)) => path,
                other => {
                    let _ = send.send(other);
                    return;
                }
            };
            // The write waits for the disk, so it leaves the interface thread.
            // A thread that does not start drops the sender, which is reported.
            let _ = thread::Builder::new()
                .name("export patched ROM".into())
                .spawn(move || {
                    let _ = send.send(export(&source, &image, &path).map(|()| Some(path)));
                });
        })?;
        self.patched_export = Some(receive);
        Ok(())
    }

    pub(super) fn poll_patched_export(&mut self) -> bool {
        use std::sync::mpsc::TryRecvError;

        let Some(receive) = &self.patched_export else {
            return false;
        };
        let result = match receive.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => {
                Err(io::Error::other(t!("shell-notice-patched-rom-stopped")))
            }
        };
        self.patched_export = None;
        match result {
            Ok(Some(path)) => {
                let file = path.file_name().unwrap_or_default().to_string_lossy();
                self.notify(
                    t!(
                        "shell-notice-patched-rom-exported",
                        file = file.into_owned()
                    ),
                    4.,
                );
            }
            Ok(None) => (),
            Err(error) => self.report(error),
        }
        true
    }
}

/// Write `image` to `path`. The game's own file is never the destination.
fn export(source: &Source, image: &[u8], path: &Path) -> io::Result<()> {
    if same_file(path, &source.path) {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            t!("shell-notice-patched-rom-original"),
        ));
    }
    top_runtime::atomic_replace(path, image)
}

/// Whether both paths name one file, also through a link or another spelling.
fn same_file(a: &Path, b: &Path) -> bool {
    a == b
        || matches!(
            (fs::canonicalize(a), fs::canonicalize(b)),
            (Ok(a), Ok(b)) if a == b
        )
}

/// The original's extension, since a patch keeps the image's format. The file
/// dialog takes plain extensions only, and an archive is not what is written.
fn extension(source: &Source) -> String {
    source
        .game_path()
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .filter(|extension| {
            !extension.is_empty()
                && extension.bytes().all(|byte| byte.is_ascii_alphanumeric())
                && !matches!(extension.as_str(), "zip" | "7z" | "rar")
        })
        .unwrap_or_else(|| "bin".into())
}

/// The game's title as a file name.
fn file_stem(title: &str) -> String {
    let name = title
        .chars()
        .map(|c| {
            if c.is_control() || "/\\:*?\"<>|".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect::<String>();
    let name = name.trim().trim_matches('.');
    if name.is_empty() { "game" } else { name }.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_export_writes_the_image_and_never_the_original() {
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("game.md");
        fs::write(&original, b"original").unwrap();
        let source = Source::file(&original);

        let copy = dir.path().join("patched.md");
        export(&source, b"patched", &copy).unwrap();
        assert_eq!(fs::read(&copy).unwrap(), b"patched");
        // The dialog asked before replacing another file.
        export(&source, b"again", &copy).unwrap();
        assert_eq!(fs::read(&copy).unwrap(), b"again");

        fs::create_dir(dir.path().join("sub")).unwrap();
        for path in [original.clone(), dir.path().join("sub/../game.md")] {
            let error = export(&source, b"patched", &path).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        }
        #[cfg(unix)]
        {
            let link = dir.path().join("link.md");
            std::os::unix::fs::symlink(&original, &link).unwrap();
            assert!(export(&source, b"patched", &link).is_err());
        }
        assert_eq!(fs::read(&original).unwrap(), b"original");
    }

    #[test]
    fn the_offered_name_keeps_the_format_and_is_a_plain_file_name() {
        for (path, expected) in [
            ("game.SFC", "sfc"),
            ("game.zip", "bin"),
            ("game.RAR", "bin"),
            ("game", "bin"),
            ("game.a b", "bin"),
        ] {
            assert_eq!(
                extension(&Source::file(Path::new(path))),
                expected,
                "{path}"
            );
        }
        assert_eq!(file_stem("Quest: part 1/2"), "Quest_ part 1_2");
        assert_eq!(file_stem(".."), "game");
    }
}
