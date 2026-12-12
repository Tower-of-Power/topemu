// SPDX-License-Identifier: MPL-2.0
use top_state::pod_struct;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Bus {
    pub(super) byte: u8,
    address: u8,
    data: u8,
    mode_address: Option<u8>,
    histories: [u8; 2],
    strobes: [bool; 2],
    armed: bool,
    pending: bool,
}

pod_struct!(Bus {
    1 => byte: u8, 2 => address: u8, 3 => data: u8, 4 => mode_address: Option<u8>,
    5 => histories: [u8; 2], 6 => strobes: [bool; 2], 7 => armed: bool, 8 => pending: bool,
});

impl Bus {
    pub(super) fn write(&mut self, data_port: bool, value: u8) {
        self.byte = value;
        self.strobes[usize::from(data_port)] = true;
    }

    pub(super) fn mode_write(&self) -> Option<(u8, u8)> {
        self.mode_address
            .filter(|_| self.histories[1] == 1)
            .map(|address| (address, self.byte))
    }

    pub(super) fn channel_write(&mut self, step: u8) -> Option<(u8, u8)> {
        let address_edge = self.histories[0] == 1;
        let data_edge = self.histories[1] == 1;
        if address_edge {
            self.armed = self.byte < 0x40;
            self.pending = false;
            self.mode_address = (self.byte < 0x10).then_some(self.byte);
            if self.armed {
                self.address = self.byte;
            }
        }
        let commit = self.pending && step == self.address & 15;
        if data_edge && self.armed {
            self.data = self.byte;
            self.pending = true;
        }
        commit.then_some((self.address >> 4, self.data))
    }

    pub(super) fn finish_step(&mut self) {
        for (history, strobe) in self.histories.iter_mut().zip(&mut self.strobes) {
            *history = (*history << 1 | u8::from(*strobe)) & 3;
            *strobe = false;
        }
    }

    pub(super) fn valid(&self) -> bool {
        self.address < 0x40
            && self.histories.iter().all(|&h| h <= 3)
            && self.mode_address.is_none_or(|a| a < 0x10)
    }
}
