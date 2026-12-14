// SPDX-License-Identifier: MPL-2.0
//! 32X extension to the `TopSound` homebrew package.

use top_sound_rig::{MdWrite, expansion::PwmPort};

use crate::compiler::Compiled;

use super::Error;

const PLAYER: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/pwm-player.bin"));
const HOST: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/pwm-host.bin"));
const PLAYER_SRC: &[u8] = include_bytes!("../../../../firmware/md-sound/32x/pwm-player.s");
const HOST_SRC: &[u8] = include_bytes!("../../../../firmware/md-sound/32x/pwm-host.s");
const CONTRACT: &[u8] = include_bytes!("../../../../firmware/md-sound/32x/host.md");
const HEADER: u32 = 12;
const SDRAM: usize = 0x4_0000;

pub(super) fn files(compiled: &Compiled) -> Result<super::package::Files, Error> {
    let payload = data(compiled);
    let required = PLAYER.len().next_multiple_of(4) + payload.len();
    if required > SDRAM {
        return Err(Error::X32Capacity {
            required,
            available: SDRAM,
        });
    }
    Ok(vec![
        ("pwm-player.bin", PLAYER.into()),
        ("pwm-player.s", PLAYER_SRC.into()),
        ("pwm-host.bin", HOST.into()),
        ("pwm-host.s", HOST_SRC.into()),
        ("pwm-data.bin", payload.into()),
        ("32X.md", CONTRACT.into()),
    ])
}

fn data(compiled: &Compiled) -> Vec<u8> {
    let mut cycle = 0u16;
    let mut pairs = Vec::<[u16; 2]>::new();
    let mut previous = None;
    let mut loop_at = None;
    let loop_tick = compiled
        .driver
        .loop_tick()
        .map(|field| field as u64 * compiled.driver.profile.field_ticks());
    for event in compiled.events.as_slice() {
        let MdWrite::Pwm { port, value } = event.write else {
            continue;
        };
        match port {
            PwmPort::Control => continue,
            PwmPort::Cycle => {
                cycle = value;
                continue;
            }
            _ => (),
        }
        if previous != Some(event.tick) {
            if loop_tick.is_some_and(|start| event.tick >= start) {
                loop_at.get_or_insert(offset(pairs.len()));
            }
            pairs.push([0; 2]);
            previous = Some(event.tick);
        }
        let pair = pairs.last_mut().expect("compiled PWM period");
        match port {
            PwmPort::Left => pair[0] = value,
            PwmPort::Right => pair[1] = value,
            PwmPort::Mono => *pair = [value; 2],
            PwmPort::Control | PwmPort::Cycle => unreachable!(),
        }
    }
    let mut bytes = Vec::with_capacity(usize::try_from(offset(pairs.len())).unwrap());
    bytes.extend(cycle.to_be_bytes());
    bytes.extend(crate::compiler::pwm_center(cycle - 1).to_be_bytes());
    bytes.extend(offset(pairs.len()).to_be_bytes());
    bytes.extend(loop_at.unwrap_or(u32::MAX).to_be_bytes());
    for pair in pairs {
        for word in pair {
            bytes.extend(word.to_be_bytes());
        }
    }
    bytes
}

fn offset(pairs: usize) -> u32 {
    HEADER + 4 * u32::try_from(pairs).expect("compiler event limit")
}
