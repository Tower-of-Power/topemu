// SPDX-License-Identifier: MPL-2.0
//! Port-owned regions. A region id is scoped to the open process.

use std::collections::BTreeSet;

use serde_json::json;

use super::{NativeBridge, header_only, invalid, number, text};
use crate::{Region, RegionMemory, Result};

impl RegionMemory for NativeBridge {
    fn regions(&mut self) -> Result<Vec<Region>> {
        self.require("memory")?;
        self.rpc
            .call(&json!({"cmd":"list_regions"}), vec![], |reply| {
                let header = header_only(reply)?;
                let list = header["regions"]
                    .as_array()
                    .ok_or_else(|| invalid("regions"))?;
                let mut ids = BTreeSet::new();
                let mut names = BTreeSet::new();
                list.iter()
                    .map(|region| {
                        let id = number(region, "id")?;
                        let name = text(region, "name")?;
                        let key = name.to_ascii_lowercase();
                        if key.starts_with("mem-session-") || !ids.insert(id) || !names.insert(key)
                        {
                            return Err(invalid("duplicate or reserved region"));
                        }
                        Ok(Region {
                            id,
                            name: name.to_owned(),
                            size: number(region, "size")?,
                            writable: region["writable"]
                                .as_bool()
                                .ok_or_else(|| invalid("writable"))?,
                        })
                    })
                    .collect()
            })
    }

    fn read(&mut self, id: u64, offset: u64, len: u64) -> Result<Vec<u8>> {
        self.rpc.call(
            &json!({"cmd":"read_mem","region":id,"offset":offset,"len":len}),
            vec![],
            |reply| {
                if reply.binary.len() as u64 != len {
                    return Err(invalid("read_mem length"));
                }
                Ok(reply.binary)
            },
        )
    }

    fn write(&mut self, id: u64, offset: u64, bytes: Vec<u8>) -> Result<()> {
        self.rpc.call(
            &json!({"cmd":"write_mem","region":id,"offset":offset}),
            bytes,
            header_only,
        )?;
        Ok(())
    }
}
