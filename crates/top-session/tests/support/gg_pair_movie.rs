// SPDX-License-Identifier: MPL-2.0
//! Fixture-only recording. The mounted pair supplies the expected identity.
use top_host_api::{HostEvent, HostEventKind, ResetKind, Time};
use top_session::{GgPairSession, GgPairSessionIdentity, GgSeat};
use top_state::{Get, Pod, Put};

#[derive(Default)]
struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, data: &[u8]) {
        self.0.extend_from_slice(data);
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Provenance {
    Boot,
    Checkpoint { cut: u64, hash: u64 },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Control {
    Pad { seat: GgSeat, buttons: u16 },
    Reset,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Input {
    pub tick: u64,
    pub control: Control,
}

impl From<Input> for HostEvent {
    fn from(input: Input) -> Self {
        Self {
            at: Some(Time::md(input.tick)),
            kind: match input.control {
                Control::Pad { seat, buttons } => HostEventKind::Pad {
                    port: seat as u32,
                    buttons,
                },
                Control::Reset => HostEventKind::Reset(ResetKind::Soft),
            },
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Header {
    pub identity: GgPairSessionIdentity,
    pub durable: [u64; 2],
    pub provenance: Provenance,
}

impl Header {
    pub fn from_session(session: &GgPairSession, provenance: Provenance) -> Self {
        Self {
            identity: session.session_identity(),
            durable: GgSeat::ALL.map(|seat| top_state::xxh64(0, session.persisted_save(seat))),
            provenance,
        }
    }

    fn write(self, out: &mut Bytes) {
        out.put(b"GGFIX\x01");
        let GgPairSessionIdentity {
            manifest,
            fingerprint,
            behaviour_epoch,
            schema,
        } = self.identity;
        manifest.cable_revision.put(out);
        manifest.link_options.cable_model.put(out);
        (manifest.link_options.rx_error_clear as u8).put(out);
        for seat in manifest.seats {
            out.put(&seat.wiring.identity_bytes());
            seat.payload.bytes.put(out);
            out.put(&seat.payload.sha256);
            seat.firmware.put(out);
            seat.enhanced_psg.put(out);
        }
        out.put(&fingerprint);
        behaviour_epoch.put(out);
        schema.put(out);
        self.durable.put(out);
        match self.provenance {
            Provenance::Boot => 0u8.put(out),
            Provenance::Checkpoint { cut, hash } => {
                1u8.put(out);
                cut.put(out);
                hash.put(out);
            }
        }
    }
}

pub fn encode(header: Header, inputs: &[Input]) -> Vec<u8> {
    let mut out = Bytes::default();
    header.write(&mut out);
    u32::try_from(inputs.len()).unwrap().put(&mut out);
    for Input { tick, control } in inputs {
        tick.put(&mut out);
        match *control {
            Control::Pad { seat, buttons } => {
                out.put(&[seat as u8, 0]);
                buttons.put(&mut out);
            }
            Control::Reset => out.put(&[0xff, 1, 0, 0]),
        }
    }
    out.0
}

pub fn decode(expected: Header, bytes: &[u8]) -> Option<Vec<Input>> {
    let mut header = Bytes::default();
    expected.write(&mut header);
    let mut rest = bytes.strip_prefix(header.0.as_slice())?;
    let count = u32::from_be_bytes(Get::get::<4>(&mut rest).ok()?) as usize;
    if rest.len() != count.checked_mul(12)? {
        return None;
    }
    let mut previous = match expected.provenance {
        Provenance::Boot => 0,
        Provenance::Checkpoint { cut, .. } => cut,
    };
    (0..count)
        .map(|_| {
            let tick = u64::from_be_bytes(Get::get::<8>(&mut rest).ok()?);
            if tick < previous || tick == u64::MAX {
                return None;
            }
            previous = tick;
            let [seat, control] = Get::get(&mut rest).ok()?;
            let buttons = u16::from_be_bytes(Get::get::<2>(&mut rest).ok()?);
            let control = match (seat, control, buttons) {
                (0 | 1, 0, buttons) => Control::Pad {
                    seat: GgSeat::ALL[usize::from(seat)],
                    buttons,
                },
                (0xff, 1, 0) => Control::Reset,
                _ => return None,
            };
            Some(Input { tick, control })
        })
        .collect()
}
