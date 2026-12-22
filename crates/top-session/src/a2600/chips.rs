// SPDX-License-Identifier: MPL-2.0
//! The Atari 2600 chip snapshot the debugger shows (M-A26 DBG-2).
//!
//! The chip crates copy their own state in the encoding their registers use.
//! This module maps those copies to the host-facing types and adds what a
//! reader needs from the console's standard: the audio shift rate.

use top_core::{
    System,
    a2600::{
        A2600, BallView, COLOUR_TICKS, ChannelView, MissileView, ObjectView, PlayerView,
        QueuedWrite, RiotView, SoundView, TiaView,
    },
};
use top_host_api::{
    A2600Ball, A2600Channel, A2600Collisions, A2600Debug, A2600Missile, A2600Object, A2600Player,
    A2600Riot, A2600Sound, A2600Tia, A2600Write,
};

/// Colour clocks between two output shifts of an audio channel: the
/// 228-clock period holds two.
const SHIFT_CLOCKS: u64 = 114;

/// Both chips at the current cut.
pub(super) fn capture(system: &System<A2600>) -> A2600Debug {
    let ticks = system.a2600_config().ticks_per_second();
    A2600Debug {
        tia: tia(&system.a2600_tia_view()),
        sound: sound(&system.a2600_sound_view(), ticks, COLOUR_TICKS),
        riot: riot(&system.a2600_riot_view()),
    }
}

const fn object(view: ObjectView) -> A2600Object {
    A2600Object {
        counter: view.counter,
        drawing: view.drawing,
        moving: view.moving,
        motion: view.motion,
        to_decode: view.to_decode,
    }
}

const fn player(view: PlayerView) -> A2600Player {
    A2600Player {
        object: object(view.object),
        pattern: view.pattern,
        scale: view.scale,
        bit: view.bit,
        graphics: view.graphics,
        delayed_graphics: view.delayed_graphics,
        delayed: view.delayed,
        reflect: view.reflect,
    }
}

const fn missile(view: MissileView) -> A2600Missile {
    A2600Missile {
        object: object(view.object),
        width: view.width,
        enabled: view.enabled,
        locked: view.locked,
    }
}

const fn ball(view: BallView) -> A2600Ball {
    A2600Ball {
        object: object(view.object),
        width: view.width,
        enabled: view.enabled,
        delayed_enabled: view.delayed_enabled,
        delayed: view.delayed,
    }
}

const fn write(view: QueuedWrite) -> A2600Write {
    A2600Write {
        register: view.register,
        data: view.data,
        clocks: view.clocks,
    }
}

fn tia(view: &TiaView) -> A2600Tia {
    A2600Tia {
        players: view.players.map(player),
        missiles: view.missiles.map(missile),
        ball: ball(view.ball),
        nusiz: view.nusiz,
        colours: view.colours,
        control: view.control,
        playfield: view.playfield,
        collisions: A2600Collisions {
            registers: view.collisions,
        },
        hmove_step: view.hmove_step,
        hmove_on_line: view.hmove_on_line,
        queued: view.queued.map(|queued| queued.map(write)),
    }
}

const fn channel(view: ChannelView) -> A2600Channel {
    A2600Channel {
        control: view.control,
        frequency: view.frequency,
        volume: view.volume,
        divider: view.divider,
        shift4: view.shift4,
        shift5: view.shift5,
        armed: view.armed,
        output: view.output,
    }
}

pub(crate) fn sound(view: &SoundView, ticks_per_second: u64, colour_ticks: u64) -> A2600Sound {
    A2600Sound {
        channels: view.channels.map(channel),
        phase: view.phase,
        stems: view.stems,
        shift_millihertz: ticks_per_second * 1000 / (colour_ticks * SHIFT_CLOCKS),
    }
}

fn riot(view: &RiotView) -> A2600Riot {
    let registers = view.registers;
    A2600Riot {
        timer: registers.timer,
        interval: registers.interval,
        remaining: registers.remaining,
        timer_flag: registers.timer_flag,
        edge_flag: registers.edge_flag,
        rising_edge: registers.rising_edge,
        swcha_latch: registers.latch[0],
        swacnt: registers.direction[0],
        swcha: view.swcha,
        swchb_latch: registers.latch[1],
        swbcnt: registers.direction[1],
        swchb: view.swchb,
        controller_pins: view.controller_pins,
        switch_pins: view.switch_pins,
    }
}
