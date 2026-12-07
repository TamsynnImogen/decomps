//! The Mega Drive VDP as the game's code sees it: memories, registers,
//! the control/data ports and DMA. Timing is not modelled (DMA completes
//! at once; the frame-level checks compare state at WaitVBlank, when every
//! transfer the game started has finished). Port behaviour follows the
//! documented hardware as Genesis Plus GX implements it (the reference
//! core), e.g. register 21/22 advance after a DMA.
//!
//! Drawing the picture from this state: render.rs.

pub struct Vdp {
    /// 64 KiB VRAM, 68000 byte order.
    pub vram: Box<[u8; 0x10000]>,
    /// 64 colours as written (----BBB-GGG-RRR-).
    pub cram: [u16; 64],
    /// Vertical scroll RAM (40 used entries, 11 bits).
    pub vsram: [u16; 64],
    pub reg: [u8; 32],
    pending: bool,
    code: u8,
    addr: u16,
    fill_pending: bool,
    pub in_vblank: bool,
}

/// A 68000-to-VDP transfer the bus must run (M::run_dma).
pub struct DmaRequest;

impl Default for Vdp {
    fn default() -> Self {
        Vdp {
            vram: Box::new([0; 0x10000]),
            cram: [0; 64],
            vsram: [0; 64],
            reg: [0; 32],
            pending: false,
            code: 0,
            addr: 0,
            fill_pending: false,
            in_vblank: false,
        }
    }
}

impl Vdp {
    pub fn write_ctrl(&mut self, w: u16) -> Option<DmaRequest> {
        if self.pending {
            self.pending = false;
            self.addr = (self.addr & 0x3FFF) | ((w & 3) << 14);
            self.code = (self.code & 3) | ((w >> 2) & 0x3C) as u8;
            if self.code & 0x20 != 0 && self.reg[1] & 0x10 != 0 {
                match self.reg[23] >> 6 {
                    0 | 1 => return Some(DmaRequest),
                    2 => self.fill_pending = true,
                    _ => self.dma_copy(),
                }
            }
            return None;
        }
        if w & 0xC000 == 0x8000 {
            let r = ((w >> 8) & 0x1F) as usize;
            if r < 24 {
                self.reg[r] = w as u8;
            }
            return None;
        }
        self.pending = true;
        self.addr = (self.addr & 0xC000) | (w & 0x3FFF);
        self.code = (self.code & 0x3C) | (w >> 14) as u8;
        None
    }

    fn store(&mut self, data: u16) {
        match self.code & 0x0F {
            0x01 => {
                let i = (self.addr & 0xFFFE) as usize;
                let d = if self.addr & 1 != 0 { data.swap_bytes() } else { data };
                self.vram[i] = (d >> 8) as u8;
                self.vram[i + 1] = d as u8;
            }
            0x03 => self.cram[((self.addr >> 1) & 0x3F) as usize] = data & 0x0EEE,
            0x05 => {
                let i = ((self.addr & 0x7E) >> 1) as usize;
                self.vsram[i] = data & 0x7FF;
            }
            _ => {}
        }
        self.addr = self.addr.wrapping_add(self.reg[15] as u16);
    }

    pub fn write_data(&mut self, data: u16) -> Option<DmaRequest> {
        self.pending = false;
        self.store(data);
        if self.fill_pending {
            self.fill_pending = false;
            let len = self.dma_len();
            if self.code & 0x0F == 0x01 {
                for _ in 0..len {
                    self.vram[(self.addr ^ 1) as usize] = (data >> 8) as u8;
                    self.addr = self.addr.wrapping_add(self.reg[15] as u16);
                }
            } else {
                for _ in 0..len {
                    self.store(data);
                }
            }
            self.dma_end();
        }
        None
    }

    pub fn read_data(&mut self) -> u16 {
        self.pending = false;
        let v = match self.code & 0x0F {
            0x00 => {
                let i = (self.addr & 0xFFFE) as usize;
                u16::from_be_bytes([self.vram[i], self.vram[i + 1]])
            }
            0x04 => self.vsram[((self.addr & 0x7E) >> 1) as usize],
            0x08 => self.cram[((self.addr >> 1) & 0x3F) as usize],
            _ => 0,
        };
        self.addr = self.addr.wrapping_add(self.reg[15] as u16);
        v
    }

    pub fn read_status(&mut self) -> u16 {
        self.pending = false;
        // FIFO empty, no DMA in progress, NTSC
        0x3600 | if self.in_vblank { 0x0088 } else { 0 }
    }

    pub fn hv(&self) -> u16 {
        0
    }

    fn dma_len(&self) -> u32 {
        let l = (self.reg[20] as u32) << 8 | self.reg[19] as u32;
        if l == 0 { 0x10000 } else { l }
    }

    /// Source registers advance by the length; length becomes 0.
    fn dma_end(&mut self) {
        let end = (self.reg[21] as u16 | (self.reg[22] as u16) << 8)
            .wrapping_add(self.reg[19] as u16 | (self.reg[20] as u16) << 8);
        self.reg[21] = end as u8;
        self.reg[22] = (end >> 8) as u8;
        self.reg[19] = 0;
        self.reg[20] = 0;
    }

    /// (68000 source address, length in words) of the requested DMA.
    pub fn dma_source(&self) -> (u32, u32) {
        let src = (self.reg[23] as u32 & 0x7F) << 17 | (self.reg[22] as u32) << 9 | (self.reg[21] as u32) << 1;
        (src, self.dma_len())
    }
    pub fn dma_write(&mut self, w: u16) {
        self.store(w);
    }
    pub fn dma_done(&mut self, _src: u32) {
        self.dma_end();
    }

    fn dma_copy(&mut self) {
        let mut src = self.reg[21] as u16 | (self.reg[22] as u16) << 8;
        for _ in 0..self.dma_len() {
            self.vram[self.addr as usize] = self.vram[src as usize];
            src = src.wrapping_add(1);
            self.addr = self.addr.wrapping_add(self.reg[15] as u16);
        }
        self.dma_end();
    }
}
