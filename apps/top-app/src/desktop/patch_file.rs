// SPDX-License-Identifier: MPL-2.0
//! Applies an IPS, BPS, UPS or xdelta file from the player's disk to a game, in
//! memory. The patched image starts the way an entry of the ROM hacks browser
//! does, so its own hash names its saves, states and settings, and neither the
//! game's file nor the patch is written.
use super::{
    Desktop,
    hack_browser::{Base, Patched, Target},
};
use crate::launch;
use std::{
    fs::File,
    io::{self, Read as _},
    path::Path,
    sync::mpsc::{Receiver, TryRecvError},
    thread,
};
use top_content::patch;
use top_i18n::t;
use top_runtime::{config::Config, input::InputProvider};
use top_ui::game_list::GameId;

/// The patched game to start, or nothing after a cancel.
pub(super) type Choice = Receiver<io::Result<Option<Applied>>>;

pub(super) struct Applied {
    pub patched: Patched,
    pub key: String,
    /// IPS has no checksum, so a wrong base goes unnoticed.
    pub unchecked: bool,
}

impl<I: InputProvider + Clone + 'static> Desktop<I> {
    pub(super) fn choose_patch_file(
        &mut self,
        id: Option<GameId>,
        window: &top_platform_sdl::Window,
    ) -> io::Result<()> {
        let Some((target, _)) = self.patch_target(id) else {
            return Ok(());
        };
        let config = self.config.settings.clone();
        let (send, receive) = std::sync::mpsc::channel();
        top_platform_sdl::choose_patch(window, move |choice| {
            let path = match choice {
                Ok(Some(path)) => path,
                other => {
                    let _ = send.send(other.map(|_| None));
                    return;
                }
            };
            // A thread that does not start drops the sender, which is reported.
            let _ = thread::Builder::new()
                .name("patch file".into())
                .spawn(move || {
                    let _ = send.send(apply(&target, &config, &path).map(Some));
                });
        })?;
        self.patch_file = Some(receive);
        Ok(())
    }

    pub(super) fn poll_patch_file(&mut self) -> bool {
        let Some(receive) = &self.patch_file else {
            return false;
        };
        let result = match receive.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => Err(io::ErrorKind::Interrupted.into()),
        };
        self.patch_file = None;
        match result {
            Ok(Some(applied)) => {
                if let Err(error) = self.play_patched(applied.patched) {
                    self.report(error);
                } else if applied.unchecked
                    && self
                        .game
                        .as_ref()
                        .is_some_and(|game| game.key == applied.key)
                {
                    self.notify(t!("shell-notice-patch-unchecked"), 7.);
                }
            }
            Ok(None) => (),
            Err(error) => self.report(t!("shell-notice-patch-failed", error = error.to_string())),
        }
        true
    }
}

fn apply(target: &Target, config: &Config, path: &Path) -> io::Result<Applied> {
    if !launch::is_single_rom(&target.source) {
        return Err(io::Error::other(t!("shell-notice-patch-not-one-rom")));
    }
    let patch = read_patch(path)?;
    let format = patch::detect(&patch)
        .ok_or(patch::PatchError::UnknownFormat)
        .map_err(io::Error::other)?;
    let Base {
        source,
        bytes: base,
        card,
        ..
    } = Base::read(target, config)?;
    let patch::Applied { bytes, checked } =
        patch::apply_reporting(format, &base, &patch).map_err(io::Error::other)?;
    if bytes == *base {
        return Err(io::Error::other(t!("shell-notice-patch-no-change")));
    }
    Ok(Applied {
        key: crate::game_key(&bytes),
        patched: Patched {
            source,
            title: path
                .file_stem()
                .unwrap_or(path.as_os_str())
                .to_string_lossy()
                .into_owned(),
            bytes,
            card,
        },
        unchecked: !checked,
    })
}

/// Read a patch no larger than the largest image one may produce.
fn read_patch(path: &Path) -> io::Result<Vec<u8>> {
    let limit = patch::MAX_OUTPUT_BYTES;
    let mut bytes = Vec::new();
    File::open(path)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    Ok(bytes)
}

#[cfg(test)]
impl<I: InputProvider + Clone + 'static> Desktop<I> {
    /// What the file chooser's answer does, without the chooser.
    pub(super) fn apply_patch_file(&mut self, id: Option<GameId>, path: &Path) {
        let (target, _) = self.patch_target(id).expect("a game to patch");
        let (send, receive) = std::sync::mpsc::channel();
        send.send(apply(&target, &self.config.settings, path).map(Some))
            .unwrap();
        self.patch_file = Some(receive);
        assert!(self.poll_patch_file());
    }
}
