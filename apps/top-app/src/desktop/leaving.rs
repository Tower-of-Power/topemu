// SPDX-License-Identifier: MPL-2.0
//! Closing a game whose core may have hung.
//!
//! A core takes the request to close between two pieces of work, so a healthy
//! one answers within a field and is then waited for until its save is on
//! disk, however slow the disk is. A core that does not even take the request
//! within [`PATIENCE`] is left behind, because the window waits meanwhile.
//! Its thread may still wake up and write its save, so nothing else may open
//! that save until the thread has ended.
use std::{
    io,
    path::{Path, PathBuf},
    time::Duration,
};

use top_activity::step;
use top_runtime::{LeftCore, Runtime, Status, input};

use super::Desktop;

/// How long the window waits for a core to take a request.
pub(super) const PATIENCE: Duration = Duration::from_secs(5);

/// Generous ceiling for tests that cannot wait with no limit at all
/// (negative checks and APIs that require a duration).
#[cfg(test)]
pub(super) const TEST_PATIENCE: Duration = Duration::from_secs(300);

/// A core that was left behind, and the save it may still write.
pub(super) struct Left {
    save: PathBuf,
    core: LeftCore,
}

#[cfg(test)]
impl Left {
    pub(super) fn finished(&self) -> bool {
        self.core.finished()
    }
}

/// Close a session that no other session shares a file with.
pub(super) fn stop(runtime: Runtime) -> io::Result<()> {
    #[cfg(test)]
    {
        runtime.shutdown()
    }
    #[cfg(not(test))]
    {
        runtime.shutdown_within(PATIENCE).result
    }
}

impl<I: input::InputProvider + Clone + 'static> Desktop<I> {
    /// Close a game's session and write its save.
    pub(super) fn stop_game(&mut self, runtime: Runtime, save: &Path) -> (Status, io::Result<()>) {
        let _step = step!(Game, "Stop the game and write its saves");
        #[cfg(test)]
        let Some(limit) = self.patience else {
            return runtime.shutdown_with_status();
        };
        #[cfg(not(test))]
        let limit = PATIENCE;
        let closing = runtime.shutdown_within(limit);
        if let Some(core) = closing.left {
            self.left.push(Left {
                save: save.to_owned(),
                core,
            });
        }
        (closing.status, closing.result)
    }

    /// Refuse a save that a core left behind may still write.
    pub(super) fn save_is_free(&mut self, save: &Path) -> io::Result<()> {
        self.left.retain(|left| !left.core.finished());
        if self.left.iter().any(|left| left.save == save) {
            return Err(io::Error::new(
                io::ErrorKind::ResourceBusy,
                "This game's last session stopped responding and may still write its save. Restart TopEmu to play it again.",
            ));
        }
        Ok(())
    }
}
