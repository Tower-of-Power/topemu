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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        RenderProfile,
        compiler::{Compiled, pwm_center},
        driver::{DriverStream, Tick},
    };
    use top_sound_rig::{EventLog, TimedWrite, expansion::PwmPort};

    #[test]
    fn pwm_player_and_data_beyond_sdram_report_x32_capacity() {
        // 70,000 stereo periods need 280,012 payload bytes alone, over the
        // adapter's 256 KiB SDRAM once the player is counted.
        let pairs = 70_000usize;
        let mut events = vec![TimedWrite {
            tick: 0,
            seq: 0,
            write: MdWrite::Pwm {
                port: PwmPort::Cycle,
                value: 401,
            },
        }];
        for i in 0..pairs {
            let tick = i as u64 * 1000;
            events.push(TimedWrite {
                tick,
                seq: 1 + 2 * i as u64,
                write: MdWrite::Pwm {
                    port: PwmPort::Left,
                    value: 100,
                },
            });
            events.push(TimedWrite {
                tick,
                seq: 2 + 2 * i as u64,
                write: MdWrite::Pwm {
                    port: PwmPort::Right,
                    value: 200,
                },
            });
        }
        let compiled = Compiled {
            events: EventLog::new(events).unwrap(),
            driver: DriverStream {
                profile: RenderProfile::Ntsc,
                dac: false,
                ticks: vec![Tick::Plain(Vec::new())],
                loop_tick: None,
            },
            rows: Vec::new(),
        };
        let required = PLAYER.len().next_multiple_of(4) + 12 + 4 * pairs;
        assert!(required > SDRAM);
        assert!(matches!(
            files(&compiled),
            Err(Error::X32Capacity { required: r, available: SDRAM }) if r == required
        ));
    }

    #[test]
    fn pwm_payload_header_layout_and_mono_pair() {
        // Guard the payload header layout the capacity test relies on:
        // cycle, idle width, end offset, loop offset, then stereo pairs.
        let mut events = vec![TimedWrite {
            tick: 0,
            seq: 0,
            write: MdWrite::Pwm {
                port: PwmPort::Cycle,
                value: 401,
            },
        }];
        events.push(TimedWrite {
            tick: 0,
            seq: 1,
            write: MdWrite::Pwm {
                port: PwmPort::Mono,
                value: 42,
            },
        });
        let compiled = Compiled {
            events: EventLog::new(events).unwrap(),
            driver: DriverStream {
                profile: RenderProfile::Ntsc,
                dac: false,
                ticks: vec![Tick::Plain(Vec::new())],
                loop_tick: None,
            },
            rows: Vec::new(),
        };
        let payload = data(&compiled);
        assert_eq!(&payload[..2], &401u16.to_be_bytes());
        assert_eq!(
            &payload[2..4],
            &pwm_center(400).to_be_bytes(),
            "idle width is the PWM centre for the cycle"
        );
        assert_eq!(&payload[4..8], &16u32.to_be_bytes(), "exclusive end offset");
        assert_eq!(
            &payload[8..12],
            &u32::MAX.to_be_bytes(),
            "one-shot loop offset"
        );
        assert_eq!(
            &payload[12..],
            &[0, 42, 0, 42],
            "mono pair reaches both channels"
        );
    }
}
