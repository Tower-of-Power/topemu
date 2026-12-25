// SPDX-License-Identifier: MPL-2.0
//! The bus side: selection, phases, handshake and messages.

use top_scsi::{
    bus::{ScsiBus, ScsiInitiator, ScsiPhase, ScsiTarget},
    command::cdb_len,
};

use crate::{
    Audio, BUFFER_BYTES, CdDrive, EXECUTE, IDLE, PAGE_BYTES, PAGES, PLAY, Profile, READ, State,
};

const COMMAND_COMPLETE: u8 = 0x00;
const EXTENDED: u8 = 0x01;
const ABORT: u8 = 0x06;
const REJECT: u8 = 0x07;
const NO_OPERATION: u8 = 0x08;
const BUS_DEVICE_RESET: u8 = 0x0C;
const IDENTIFY: u8 = 0x80;

impl State {
    pub(crate) fn after_reset(profile: &Profile) -> Self {
        let mut pages = [[0; PAGE_BYTES]; PAGES];
        for (page, model) in pages.iter_mut().zip(profile.pages) {
            for (byte, default) in page.iter_mut().zip(model.default) {
                *byte = *default;
            }
        }
        Self {
            phase: ScsiPhase::BusFree as u8,
            resume: ScsiPhase::BusFree as u8,
            req: false,
            host_ack: false,
            host_atn: false,
            awaiting_ack_low: false,
            selected: false,
            rst: false,
            db: 0,
            message: [0; 3],
            message_pos: 0,
            cdb: [0; 12],
            cdb_pos: 0,
            identified: false,
            lun: 0,
            status: 0,
            sense: [0; 3],
            information: 0,
            has_information: false,
            attention: profile.reset,
            job: IDLE,
            timer: 0,
            list: 0,
            list_done: false,
            fifo_read: 0,
            fifo_len: 0,
            block: 0,
            blocks: 0,
            head: 0,
            spinning: false,
            locked: false,
            eject: false,
            format: 0,
            pages,
            audio: 0,
            audio_loaded: false,
            audio_timer: 0,
            audio_sector: 0,
            audio_end: 0,
            q_adr1: [0; 12],
            audio_start: 0,
            audio_loop: false,
            audio_mute: false,
            audio_data: false,
            audio_scan_step: 0,
            audio_scan_end: 0,
            tray_open: false,
            vendor: [0; 4],
        }
    }

    pub(crate) const fn phase(&self) -> ScsiPhase {
        match self.phase {
            0 => ScsiPhase::DataOut,
            1 => ScsiPhase::DataIn,
            2 => ScsiPhase::Command,
            3 => ScsiPhase::Status,
            6 => ScsiPhase::MessageOut,
            7 => ScsiPhase::MessageIn,
            _ => ScsiPhase::BusFree,
        }
    }

    pub(crate) const fn enter(&mut self, phase: ScsiPhase) {
        self.phase = phase as u8;
        self.req = false;
    }

    /// Goes on with `phase`, after the messages if some are under way.
    pub(crate) fn advance(&mut self, phase: ScsiPhase) {
        if matches!(self.phase(), ScsiPhase::MessageOut | ScsiPhase::MessageIn) {
            self.resume = phase as u8;
        } else {
            self.enter(phase);
        }
    }

    /// Bytes of the message that begins with the ones received; 0 before the
    /// first byte.
    fn message_length(&self) -> u16 {
        match (self.message_pos, self.message[0]) {
            (0, _) => 0,
            (1, EXTENDED) => 2,
            // A length of zero stands for 256.
            (_, EXTENDED) => match self.message[1] {
                0 => 258,
                length => 2 + u16::from(length),
            },
            (_, 0x20..=0x2F) => 2,
            _ => 1,
        }
    }
}

impl CdDrive {
    /// Ends the connection and whatever the drive did for it.
    fn free(&mut self) {
        let state = &mut self.state;
        state.enter(ScsiPhase::BusFree);
        state.awaiting_ack_low = false;
        state.selected = false;
        state.cdb_pos = 0;
        state.identified = false;
        state.message_pos = 0;
        state.fifo_len = 0;
        state.blocks = 0;
        state.list = 0;
        state.list_done = false;
        if state.job == PLAY {
            // Aborted: the audio was the command.
            state.end_audio(Audio::Stopped);
        }
        state.job = IDLE;
        state.timer = 0;
    }

    pub(crate) fn push(&mut self, bytes: &[u8]) {
        let start =
            (usize::from(self.state.fifo_read) + self.state.fifo_len as usize) & (BUFFER_BYTES - 1);
        let first = bytes.len().min(BUFFER_BYTES - start);
        // The caller keeps the buffer's limit, so both ranges are inside.
        let _ = self.buffer.write(start, &bytes[..first]);
        let _ = self.buffer.write(0, &bytes[first..]);
        self.state.fifo_len += u32::try_from(bytes.len()).unwrap_or_default();
    }

    fn command_complete(&self) -> bool {
        let state = &self.state;
        state.cdb_pos != 0 && state.cdb_pos == cdb_len(state.cdb[0])
    }

    /// Raises REQ if the present phase has a byte to move.
    pub(crate) fn offer(&mut self) {
        let state = &mut self.state;
        if state.req || state.awaiting_ack_low || state.selected || state.rst || state.host_ack {
            return;
        }
        if state.phase() == ScsiPhase::DataIn && state.fifo_len == 0 {
            if state.job == READ {
                return;
            }
            state.enter(ScsiPhase::Status);
        }
        state.db = match state.phase() {
            ScsiPhase::BusFree => return,
            ScsiPhase::Command | ScsiPhase::DataOut if state.job != IDLE => return,
            ScsiPhase::DataIn => self.buffer.bytes()[usize::from(state.fifo_read)],
            ScsiPhase::Status => state.status,
            ScsiPhase::MessageIn => state.message[0],
            _ => 0,
        };
        state.req = true;
    }

    /// The host acknowledged a byte.
    fn accept(&mut self, byte: u8) {
        let state = &mut self.state;
        match state.phase() {
            ScsiPhase::Command => {
                if let Some(slot) = state.cdb.get_mut(usize::from(state.cdb_pos)) {
                    *slot = byte;
                    state.cdb_pos += 1;
                }
            }
            ScsiPhase::DataOut => self.push(&[byte]),
            ScsiPhase::DataIn => {
                state.fifo_read = state.fifo_read.wrapping_add(1);
                state.fifo_len -= 1;
            }
            ScsiPhase::MessageOut => {
                if let Some(slot) = state.message.get_mut(usize::from(state.message_pos)) {
                    *slot = byte;
                }
                state.message_pos += 1;
            }
            ScsiPhase::Status | ScsiPhase::MessageIn | ScsiPhase::BusFree => {}
        }
    }

    /// The host released ACK: the byte is done.
    fn release(&mut self) {
        let command_complete = self.command_complete();
        let state = &mut self.state;
        match state.phase() {
            ScsiPhase::Command if command_complete => self.schedule(),
            ScsiPhase::DataOut if state.fifo_len == u32::from(state.list) => {
                state.list_done = true;
                self.schedule();
            }
            ScsiPhase::Status => {
                state.message[0] = COMMAND_COMPLETE;
                state.resume = ScsiPhase::BusFree as u8;
                state.enter(ScsiPhase::MessageIn);
            }
            ScsiPhase::MessageIn if state.resume == ScsiPhase::BusFree as u8 => self.free(),
            ScsiPhase::MessageIn => {
                state.phase = state.resume;
                state.req = false;
            }
            ScsiPhase::MessageOut if state.message_pos == state.message_length() => {
                self.message();
            }
            _ => {}
        }
    }

    fn schedule(&mut self) {
        self.state.job = EXECUTE;
        self.state.timer = self.profile.timing.command;
    }

    /// A message from the host is complete.
    fn message(&mut self) {
        let state = &mut self.state;
        state.message_pos = 0;
        match state.message[0] {
            byte if byte & IDENTIFY != 0 => {
                state.identified = true;
                state.lun = if self.profile.check_lun { byte & 7 } else { 0 };
            }
            ABORT => return self.free(),
            BUS_DEVICE_RESET => {
                self.free();
                return self.reset();
            }
            REJECT | NO_OPERATION => {}
            _ => {
                state.message[0] = REJECT;
                return state.enter(ScsiPhase::MessageIn);
            }
        }
        if !state.host_atn {
            if state.resume == ScsiPhase::BusFree as u8 {
                return self.free();
            }
            state.phase = state.resume;
            state.req = false;
        }
    }

    fn apply(&mut self, host: ScsiInitiator) {
        self.state.host_ack = host.ack;
        self.state.host_atn = host.atn;
        if host.rst {
            if !self.state.rst {
                self.reset();
                self.state.rst = true;
            }
            return;
        }
        let state = &mut self.state;
        state.rst = false;
        if state.phase() == ScsiPhase::BusFree {
            let selected = if self.select == 0 {
                host.sel && !host.ack
            } else {
                host.sel && host.data.is_some_and(|data| data & self.select != 0)
            };
            if selected {
                self.free();
                self.state.selected = true;
                self.state.enter(ScsiPhase::Command);
            }
            return;
        }
        if state.selected {
            if host.sel {
                return;
            }
            state.selected = false;
        }
        if host.ack {
            if state.req {
                state.req = false;
                state.awaiting_ack_low = true;
                self.accept(host.data.unwrap_or_default());
            }
            return;
        }
        if state.awaiting_ack_low {
            state.awaiting_ack_low = false;
            self.release();
        }
        let state = &mut self.state;
        if host.atn
            && !state.req
            && !matches!(state.phase(), ScsiPhase::BusFree | ScsiPhase::MessageOut)
        {
            // A rejected message is behind the host; the phase before it is
            // still the one to go on with.
            if state.phase() != ScsiPhase::MessageIn {
                state.resume = state.phase;
            }
            state.message_pos = 0;
            state.enter(ScsiPhase::MessageOut);
        }
        self.offer();
    }
}

impl ScsiBus for CdDrive {
    fn target(&self) -> ScsiTarget {
        let phase = self.state.phase();
        let input = matches!(
            phase,
            ScsiPhase::DataIn | ScsiPhase::Status | ScsiPhase::MessageIn
        );
        ScsiTarget {
            phase,
            req: self.state.req,
            data: input.then_some(self.state.db),
        }
    }

    fn drive(&mut self, initiator: ScsiInitiator) {
        self.apply(initiator);
    }
}
