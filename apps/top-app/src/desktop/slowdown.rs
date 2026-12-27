// SPDX-License-Identifier: MPL-2.0
//! The interactive event pump owns the subscription. Headless launches,
//! scripts, MCP and bench seats never subscribe. Each Running owns its
//! dismissal and reply channel, so neither can follow a game across boots.

use std::{io, sync::mpsc};

use top_host_api::{ExecutionProfile, ExecutionReport};
use top_runtime::{
    ProfileOffer, ProfileReply, ProfileWatch, execution::profiles, input::InputProvider,
};
use top_ui::settings::{ExecutionEdit, ProfileAction, ProfileBanner};

use super::{Desktop, Pending, settings_ui::running_system};

#[derive(Default)]
pub(super) struct Suggestions {
    watch: Option<ProfileWatch>,
    dismissed: bool,
    pending: Option<(ProfileAction, mpsc::Receiver<ProfileReply>)>,
}

fn successor(choices: &[ExecutionProfile], current: ExecutionProfile) -> Option<ExecutionProfile> {
    choices
        .windows(2)
        .find(|pair| pair[0] == current)
        .map(|pair| pair[1])
}

impl<I: InputProvider + Clone + 'static> Desktop<I> {
    fn profile_watch(&self, focused: bool, visible: bool) -> Option<ProfileWatch> {
        let game = self.game.as_ref()?;
        let system = running_system(game);
        if system.info().execution_profiles.len() < 2 {
            return None;
        }
        let choices = profiles(
            system,
            self.config
                .settings
                .profile_ceiling(system, Some(&game.key)),
        );
        self.watch_with_choices(focused, visible, &choices)
    }

    pub(super) fn watch_with_choices(
        &self,
        focused: bool,
        visible: bool,
        choices: &[ExecutionProfile],
    ) -> Option<ProfileWatch> {
        let game = self.game.as_ref()?;
        let system = running_system(game);
        let config = &self.config.settings;
        let holds = game.playback.effective();
        if !focused
            || !visible
            || game.slowdown.dismissed
            || config.profile_muted(system)
            || game.hosted.is_some()
            || game.patched.is_some()
            || self.show_debugger
            || self.debugger.memory_windows_open()
            || self.shell.game_only()
            || self.ui_owns_input()
            || self.starting.is_some()
            || self.loading.is_some()
            || game.paused()
            || holds.fast_forward
            || holds.rewind
            || game
                .pending
                .values()
                .any(|p| matches!(p, Pending::Debug(_)))
            || self.profile_locked()
            || !game.core.runtime.status().profile_play()
        {
            return None;
        }
        let current = game.core.execution.as_ref()?;
        let next = successor(choices, current.selected)?;
        let audio_device = game
            .audio_owner
            .as_ref()
            .filter(|stream| !stream.is_suspended() && !stream.is_paused())
            .and(self.audio.output())
            .map(top_platform_sdl::SdlAudioOutput::device_id);
        Some(ProfileWatch {
            session: game.id.0,
            current: current.clone(),
            next,
            audio_device,
        })
    }

    pub(super) fn sync_suggestions(&mut self, focused: bool, visible: bool) -> io::Result<()> {
        let watch = self.profile_watch(focused, visible);
        let Some(game) = self.game.as_mut() else {
            return Ok(());
        };
        let state = &mut game.slowdown;
        if let Some((action, reply)) = &state.pending {
            let action = *action;
            let response = reply.try_recv();
            if !matches!(response, Err(mpsc::TryRecvError::Empty)) {
                state.pending = None;
                match response {
                    Ok(Ok(Some(target)))
                        if action == ProfileAction::SwitchLive
                            || (watch.is_some() && watch == state.watch) =>
                    {
                        self.apply_suggestion(action, target)?;
                        return self.sync_suggestions(focused, visible);
                    }
                    Ok(Err(_)) => {
                        return Err(io::Error::other(
                            self.bridge.locale().t("execution-switch-failed"),
                        ));
                    }
                    _ => {}
                }
            }
        }
        if state.watch != watch {
            game.core.runtime.watch_profile(watch.clone())?;
            state.watch = watch;
        }
        Ok(())
    }

    pub(super) fn suggestion(&self) -> Option<(ProfileOffer, ProfileBanner)> {
        let game = self.game.as_ref()?;
        let watch = game.slowdown.watch.as_ref()?;
        let offer = game.core.runtime.status().profile_offer?;
        if offer.session != game.id.0 || watch.next != offer.next || game.slowdown.pending.is_some()
        {
            return None;
        }
        let banner = ProfileBanner {
            id: (offer.session, offer.serial()),
            next: offer.next,
            live: offer.live,
            saving: offer.saving,
            differences: offer.differences,
        };
        Some((offer, banner))
    }

    pub(super) fn answer_suggestion(
        &mut self,
        offer: ProfileOffer,
        action: ProfileAction,
        focused: bool,
    ) -> io::Result<()> {
        // Layout runs only for a drawable window in the interactive pump.
        let Some(watch) = self.profile_watch(focused, true) else {
            return Ok(());
        };
        let Some(game) = self.game.as_mut() else {
            return Ok(());
        };
        if game.slowdown.watch.as_ref() != Some(&watch)
            || game.slowdown.pending.is_some()
            || offer.session != game.id.0
            || game.core.runtime.status().profile_offer != Some(offer)
            || matches!(action, ProfileAction::Restart | ProfileAction::NextLaunch) && offer.live
        {
            return Ok(());
        }
        let reply = game
            .core
            .runtime
            .answer_profile(offer, action == ProfileAction::SwitchLive)?;
        game.slowdown.pending = Some((action, reply));
        Ok(())
    }

    pub(super) fn apply_suggestion(
        &mut self,
        action: ProfileAction,
        target: ExecutionReport,
    ) -> io::Result<()> {
        let Some(game) = &mut self.game else {
            return Ok(());
        };
        let system = running_system(game);
        match action {
            ProfileAction::NotNow => {
                game.slowdown.dismissed = true;
                return Ok(());
            }
            ProfileAction::Mute => return self.edit_profile(ExecutionEdit::Mute(system, true)),
            ProfileAction::SwitchLive => game.core.execution = Some(target.clone()),
            ProfileAction::Restart | ProfileAction::NextLaunch => {}
        }
        let restart = action == ProfileAction::Restart;
        let edit = ExecutionEdit::Choose {
            system,
            game: Some(game.key.clone()),
            choice: Some(target.selected),
            restart,
        };
        self.apply_profile(edit, restart.then_some(target))?;
        if action == ProfileAction::NextLaunch
            && let Some(game) = &mut self.game
        {
            game.slowdown.dismissed = true;
        }
        Ok(())
    }
}
