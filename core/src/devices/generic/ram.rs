use std::vec::Vec;

use std::convert::TryInto;

use crate::devices::{Device, Probe};
use crate::error::MemResult;
use crate::memory::Memory;

/// Basic RAM device.
pub struct Ram {
    mem: Vec<u8>,
}

impl std::fmt::Debug for Ram {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ram").field("mem", &"[..]").finish()
    }
}

impl Ram {
    /// Allocate some RAM. `size` is the size in bytes.
    pub fn new(size: usize) -> Ram {
        Ram {
            mem: vec![b'-'; size], // non-zero value to make it easier to spot bugs
        }
    }

    /// RAM that reads as zero. The pages come from the OS on first use, so a
    /// large block costs only what the guest touches (the Q2 has 128 MB in all).
    pub fn zeroed(size: usize) -> Ram {
        Ram { mem: vec![0; size] }
    }

    pub fn as_ptr(&self) -> *const u8 {
        self.mem.as_ptr()
    }

    pub fn get(&self, offset: usize, len: usize) -> Option<&[u8]> { self.mem.get(offset..offset.checked_add(len)?) }
    pub fn get_mut(&mut self, offset: usize, len: usize) -> Option<&mut [u8]> { self.mem.get_mut(offset..offset.checked_add(len)?) }

    pub fn bulk_write(&mut self, offset: u32, data: &[u8]) {
        let offset = offset as usize;
        self.mem[offset..offset + data.len()].copy_from_slice(data);
    }

    pub fn bulk_read(&self, offset: u32, data: &mut [u8]) {
        let offset = offset as usize;
        data.copy_from_slice(&self.mem[offset..offset + data.len()]);
    }

    #[inline(always)]
    pub fn read_u32_fast(&self, offset: usize) -> Option<u32> {
        if offset + 4 <= self.mem.len() {
            Some(u32::from_le_bytes(self.mem[offset..offset + 4].try_into().unwrap()))
        } else {
            None
        }
    }
}

impl Device for Ram {
    fn kind(&self) -> &'static str {
        "Ram"
    }

    fn probe(&self, offset: u32) -> Probe {
        if (offset as usize) < self.mem.len() {
            Probe::Register("<data>")
        } else {
            Probe::Unmapped
        }
    }
}

impl Memory for Ram {
    #[inline]
    fn r8(&mut self, offset: u32) -> MemResult<u8> {
        let offset = offset as usize;
        let val = self.mem[offset];
        Ok(val)
    }

    #[inline]
    fn r16(&mut self, offset: u32) -> MemResult<u16> {
        let offset = offset as usize;
        let val = u16::from_le_bytes(self.mem[offset..offset + 2].try_into().unwrap());
        Ok(val)
    }

    #[inline]
    fn r32(&mut self, offset: u32) -> MemResult<u32> {
        let offset = offset as usize;
        let val = u32::from_le_bytes(self.mem[offset..offset + 4].try_into().unwrap());
        Ok(val)
    }

    #[inline]
    fn w8(&mut self, offset: u32, val: u8) -> MemResult<()> {
        let offset = offset as usize;
        self.mem[offset] = val;
        Ok(())
    }

    #[inline]
    fn w16(&mut self, offset: u32, val: u16) -> MemResult<()> {
        let offset = offset as usize;
        self.mem[offset..offset + 2].copy_from_slice(&val.to_le_bytes());
        Ok(())
    }

    #[inline]
    fn w32(&mut self, offset: u32, val: u32) -> MemResult<()> {
        let offset = offset as usize;
        self.mem[offset..offset + 4].copy_from_slice(&val.to_le_bytes());
        Ok(())
    }
}
