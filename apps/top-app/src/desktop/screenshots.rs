// SPDX-License-Identifier: MPL-2.0
use std::{io, thread};
use top_runtime::input;
use top_ui::settings::DataFolder;

use super::{Desktop, say};

impl<I: input::InputProvider + Clone + 'static> Desktop<I> {
    pub(super) fn save_screenshot(&mut self) -> io::Result<()> {
        let directory = self
            .folders
            .path(DataFolder::Screenshots, &self.config.settings);
        let png = self.presenter.capture_png()?;
        let title = self
            .game
            .as_ref()
            .map_or("Tower of Power", |game| game.title.as_str());
        let path = crate::folders::save_screenshot(
            &directory,
            title,
            &top_platform_sdl::screenshot_timestamp()?,
            &png,
        )?;
        self.notify(format!("Screenshot saved to {}", path.display()), 8.);
        self.screenshot_file = Some(path);
        Ok(())
    }

    pub(super) fn reveal_screenshot(&mut self) -> io::Result<()> {
        if let Some(path) = self.screenshot_file.clone() {
            thread::Builder::new()
                .name("show screenshot".into())
                .spawn(move || {
                    if let Err(error) = crate::folders::reveal_screenshot(&path) {
                        say(&error.to_string());
                    }
                })?;
        }
        Ok(())
    }
}
