//! A Z80 interpreter with documented timing (T-states), used to run the
//! game's own sound driver (docs/sound.md). The driver's behaviour depends
//! on instruction timing (it polls the YM2612 timers), which is why it is
//! interpreted with cycle counts rather than translated like the 68000
//! code (docs/native-engine-architecture.md, "Sound").
//!
//! Covers the documented instruction set, the IXH/IXL/IYH/IYL forms and
//! interrupt modes 0-2 (mode 1 is what the driver uses). Flag bits 3 and 5
//! follow the usual documented results where cheap; nothing in the driver
//! depends on them.

pub trait Bus {
    fn read(&mut self, a: u16) -> u8;
    fn write(&mut self, a: u16, v: u8);
    fn input(&mut self, _port: u16) -> u8 {
        0xFF
    }
    fn output(&mut self, _port: u16, _v: u8) {}
}

const C: u8 = 0x01;
const N: u8 = 0x02;
const PV: u8 = 0x04;
const X: u8 = 0x08;
const H: u8 = 0x10;
const Y: u8 = 0x20;
const Z: u8 = 0x40;
const S: u8 = 0x80;

#[derive(Clone, Default)]
pub struct Z80 {
    pub a: u8,
    pub f: u8,
    pub b: u8,
    pub c: u8,
    pub d: u8,
    pub e: u8,
    pub h: u8,
    pub l: u8,
    pub alt: [u8; 8], // a f b c d e h l
    pub ix: u16,
    pub iy: u16,
    pub sp: u16,
    pub pc: u16,
    pub i: u8,
    pub r: u8,
    pub iff1: bool,
    pub iff2: bool,
    pub im: u8,
    pub halted: bool,
    /// EI delays interrupts by one instruction.
    ei_pending: bool,
}

fn parity(v: u8) -> bool {
    v.count_ones() % 2 == 0
}

fn szp(v: u8) -> u8 {
    (v & (S | Y | X)) | if v == 0 { Z } else { 0 } | if parity(v) { PV } else { 0 }
}

#[derive(Clone, Copy, PartialEq)]
enum Idx {
    Hl,
    Ix,
    Iy,
}

impl Z80 {
    pub fn reset(&mut self) {
        *self = Z80 { sp: 0xFFFF, f: 0xFF, a: 0xFF, ..Default::default() };
    }

    fn bc(&self) -> u16 {
        (self.b as u16) << 8 | self.c as u16
    }
    fn de(&self) -> u16 {
        (self.d as u16) << 8 | self.e as u16
    }
    fn hl(&self) -> u16 {
        (self.h as u16) << 8 | self.l as u16
    }
    fn set_bc(&mut self, v: u16) {
        self.b = (v >> 8) as u8;
        self.c = v as u8;
    }
    fn set_de(&mut self, v: u16) {
        self.d = (v >> 8) as u8;
        self.e = v as u8;
    }
    fn set_hl(&mut self, v: u16) {
        self.h = (v >> 8) as u8;
        self.l = v as u8;
    }
    fn af(&self) -> u16 {
        (self.a as u16) << 8 | self.f as u16
    }
    fn set_af(&mut self, v: u16) {
        self.a = (v >> 8) as u8;
        self.f = v as u8;
    }

    fn fetch(&mut self, bus: &mut impl Bus) -> u8 {
        let v = bus.read(self.pc);
        self.pc = self.pc.wrapping_add(1);
        v
    }
    fn fetch16(&mut self, bus: &mut impl Bus) -> u16 {
        let lo = self.fetch(bus) as u16;
        lo | (self.fetch(bus) as u16) << 8
    }
    fn read16(bus: &mut impl Bus, a: u16) -> u16 {
        bus.read(a) as u16 | (bus.read(a.wrapping_add(1)) as u16) << 8
    }
    fn write16(bus: &mut impl Bus, a: u16, v: u16) {
        bus.write(a, v as u8);
        bus.write(a.wrapping_add(1), (v >> 8) as u8);
    }
    fn push(&mut self, bus: &mut impl Bus, v: u16) {
        self.sp = self.sp.wrapping_sub(2);
        Self::write16(bus, self.sp, v);
    }
    fn pop(&mut self, bus: &mut impl Bus) -> u16 {
        let v = Self::read16(bus, self.sp);
        self.sp = self.sp.wrapping_add(2);
        v
    }

    fn cond(&self, y: u8) -> bool {
        match y {
            0 => self.f & Z == 0,
            1 => self.f & Z != 0,
            2 => self.f & C == 0,
            3 => self.f & C != 0,
            4 => self.f & PV == 0,
            5 => self.f & PV != 0,
            6 => self.f & S == 0,
            _ => self.f & S != 0,
        }
    }

    // 16-bit register by p (0 bc, 1 de, 2 hl/ix/iy, 3 sp)
    fn rp(&self, p: u8, x: Idx) -> u16 {
        match p {
            0 => self.bc(),
            1 => self.de(),
            2 => self.idx(x),
            _ => self.sp,
        }
    }
    fn set_rp(&mut self, p: u8, x: Idx, v: u16) {
        match p {
            0 => self.set_bc(v),
            1 => self.set_de(v),
            2 => self.set_idx(x, v),
            _ => self.sp = v,
        }
    }
    fn idx(&self, x: Idx) -> u16 {
        match x {
            Idx::Hl => self.hl(),
            Idx::Ix => self.ix,
            Idx::Iy => self.iy,
        }
    }
    fn set_idx(&mut self, x: Idx, v: u16) {
        match x {
            Idx::Hl => self.set_hl(v),
            Idx::Ix => self.ix = v,
            Idx::Iy => self.iy = v,
        }
    }

    /// 8-bit register r (0 b, 1 c, 2 d, 3 e, 4 h, 5 l, 7 a); with an index
    /// prefix 4/5 are the index halves. 6 ((hl)) is handled by the caller.
    fn reg(&self, r: u8, x: Idx) -> u8 {
        match r {
            0 => self.b,
            1 => self.c,
            2 => self.d,
            3 => self.e,
            4 => (self.idx(x) >> 8) as u8,
            5 => self.idx(x) as u8,
            _ => self.a,
        }
    }
    fn set_reg(&mut self, r: u8, x: Idx, v: u8) {
        match r {
            0 => self.b = v,
            1 => self.c = v,
            2 => self.d = v,
            3 => self.e = v,
            4 => {
                let o = self.idx(x);
                self.set_idx(x, (o & 0x00FF) | (v as u16) << 8)
            }
            5 => {
                let o = self.idx(x);
                self.set_idx(x, (o & 0xFF00) | v as u16)
            }
            _ => self.a = v,
        }
    }

    // ------------------------------------------------------ ALU
    fn add8(&mut self, v: u8, carry: bool) {
        let c = (carry && self.f & C != 0) as u16;
        let r = self.a as u16 + v as u16 + c;
        let rr = r as u8;
        let mut f = rr & (S | Y | X);
        if rr == 0 {
            f |= Z;
        }
        if (self.a & 0xF) + (v & 0xF) + c as u8 > 0xF {
            f |= H;
        }
        if (self.a ^ v) & 0x80 == 0 && (self.a ^ rr) & 0x80 != 0 {
            f |= PV;
        }
        if r > 0xFF {
            f |= C;
        }
        self.a = rr;
        self.f = f;
    }
    fn sub8(&mut self, v: u8, carry: bool, store: bool) {
        let c = (carry && self.f & C != 0) as i16;
        let r = self.a as i16 - v as i16 - c;
        let rr = r as u8;
        let mut f = N | if store { rr & (Y | X) } else { v & (Y | X) } | (rr & S);
        if rr == 0 {
            f |= Z;
        }
        if ((self.a & 0xF) as i16) - ((v & 0xF) as i16) - c < 0 {
            f |= H;
        }
        if (self.a ^ v) & 0x80 != 0 && (self.a ^ rr) & 0x80 != 0 {
            f |= PV;
        }
        if r < 0 {
            f |= C;
        }
        if store {
            self.a = rr;
        }
        self.f = f;
    }
    fn alu(&mut self, op: u8, v: u8) {
        match op {
            0 => self.add8(v, false),
            1 => self.add8(v, true),
            2 => self.sub8(v, false, true),
            3 => self.sub8(v, true, true),
            4 => {
                self.a &= v;
                self.f = szp(self.a) | H;
            }
            5 => {
                self.a ^= v;
                self.f = szp(self.a);
            }
            6 => {
                self.a |= v;
                self.f = szp(self.a);
            }
            _ => self.sub8(v, false, false),
        }
    }
    fn inc8(&mut self, v: u8) -> u8 {
        let r = v.wrapping_add(1);
        let mut f = (self.f & C) | (r & (S | Y | X));
        if r == 0 {
            f |= Z;
        }
        if v & 0xF == 0xF {
            f |= H;
        }
        if v == 0x7F {
            f |= PV;
        }
        self.f = f;
        r
    }
    fn dec8(&mut self, v: u8) -> u8 {
        let r = v.wrapping_sub(1);
        let mut f = (self.f & C) | N | (r & (S | Y | X));
        if r == 0 {
            f |= Z;
        }
        if v & 0xF == 0 {
            f |= H;
        }
        if v == 0x80 {
            f |= PV;
        }
        self.f = f;
        r
    }
    fn add16(&mut self, a: u16, b: u16) -> u16 {
        let r = a as u32 + b as u32;
        let mut f = self.f & (S | Z | PV);
        if (a & 0xFFF) + (b & 0xFFF) > 0xFFF {
            f |= H;
        }
        if r > 0xFFFF {
            f |= C;
        }
        f |= ((r >> 8) as u8) & (Y | X);
        self.f = f;
        r as u16
    }
    fn adc16(&mut self, b: u16) {
        let a = self.hl();
        let c = (self.f & C != 0) as u32;
        let r = a as u32 + b as u32 + c;
        let rr = r as u16;
        let mut f = ((rr >> 8) as u8) & (S | Y | X);
        if rr == 0 {
            f |= Z;
        }
        if (a & 0xFFF) as u32 + (b & 0xFFF) as u32 + c > 0xFFF {
            f |= H;
        }
        if (a ^ b) & 0x8000 == 0 && (a ^ rr) & 0x8000 != 0 {
            f |= PV;
        }
        if r > 0xFFFF {
            f |= C;
        }
        self.f = f;
        self.set_hl(rr);
    }
    fn sbc16(&mut self, b: u16) {
        let a = self.hl();
        let c = (self.f & C != 0) as i32;
        let r = a as i32 - b as i32 - c;
        let rr = r as u16;
        let mut f = N | (((rr >> 8) as u8) & (S | Y | X));
        if rr == 0 {
            f |= Z;
        }
        if ((a & 0xFFF) as i32) - ((b & 0xFFF) as i32) - c < 0 {
            f |= H;
        }
        if (a ^ b) & 0x8000 != 0 && (a ^ rr) & 0x8000 != 0 {
            f |= PV;
        }
        if r < 0 {
            f |= C;
        }
        self.f = f;
        self.set_hl(rr);
    }
    /// CB-prefix rotates/shifts: returns the result, sets flags.
    fn rot(&mut self, y: u8, v: u8) -> u8 {
        let c = self.f & C != 0;
        let (r, co) = match y {
            0 => (v.rotate_left(1), v & 0x80 != 0),
            1 => (v.rotate_right(1), v & 1 != 0),
            2 => ((v << 1) | c as u8, v & 0x80 != 0),
            3 => ((v >> 1) | ((c as u8) << 7), v & 1 != 0),
            4 => (v << 1, v & 0x80 != 0),
            5 => ((v >> 1) | (v & 0x80), v & 1 != 0),
            6 => ((v << 1) | 1, v & 0x80 != 0),
            _ => (v >> 1, v & 1 != 0),
        };
        self.f = szp(r) | co as u8;
        r
    }

    /// Accepts a maskable interrupt if enabled; returns T-states used.
    pub fn interrupt(&mut self, bus: &mut impl Bus, data: u8) -> u32 {
        if !self.iff1 || self.ei_pending {
            return 0;
        }
        self.halted = false;
        self.iff1 = false;
        self.iff2 = false;
        self.r = (self.r & 0x80) | (self.r.wrapping_add(1) & 0x7F);
        match self.im {
            2 => {
                let pc = self.pc;
                self.push(bus, pc);
                let v = ((self.i as u16) << 8) | data as u16;
                self.pc = Self::read16(bus, v);
                19
            }
            1 => {
                let pc = self.pc;
                self.push(bus, pc);
                self.pc = 0x38;
                13
            }
            _ => {
                let pc = self.pc;
                self.push(bus, pc);
                self.pc = (data & 0x38) as u16;
                13
            }
        }
    }

    /// Executes one instruction; returns its T-states.
    pub fn step(&mut self, bus: &mut impl Bus) -> u32 {
        self.ei_pending = false;
        if self.halted {
            return 4;
        }
        self.r = (self.r & 0x80) | (self.r.wrapping_add(1) & 0x7F);
        let mut op = self.fetch(bus);
        let mut x = Idx::Hl;
        let mut extra = 0;
        while op == 0xDD || op == 0xFD {
            x = if op == 0xDD { Idx::Ix } else { Idx::Iy };
            extra += 4;
            op = self.fetch(bus);
        }
        if op == 0xCB {
            return extra + self.cb(bus, x);
        }
        if op == 0xED {
            return self.ed(bus);
        }
        extra + self.main(bus, op, x)
    }

    /// Address of (hl) / (ix+d) / (iy+d); fetches d for an index.
    fn mem_addr(&mut self, bus: &mut impl Bus, x: Idx) -> (u16, u32) {
        match x {
            Idx::Hl => (self.hl(), 0),
            _ => {
                let d = self.fetch(bus) as i8;
                (self.idx(x).wrapping_add(d as u16), 8)
            }
        }
    }

    fn main(&mut self, bus: &mut impl Bus, op: u8, x: Idx) -> u32 {
        let (xx, y, z) = (op >> 6, (op >> 3) & 7, op & 7);
        let (p, q) = (y >> 1, y & 1);
        match xx {
            0 => match z {
                0 => match y {
                    0 => 4,
                    1 => {
                        let t = self.af();
                        let alt = ((self.alt[0] as u16) << 8) | self.alt[1] as u16;
                        self.set_af(alt);
                        self.alt[0] = (t >> 8) as u8;
                        self.alt[1] = t as u8;
                        4
                    }
                    2 => {
                        let d = self.fetch(bus) as i8;
                        self.b = self.b.wrapping_sub(1);
                        if self.b != 0 {
                            self.pc = self.pc.wrapping_add(d as u16);
                            13
                        } else {
                            8
                        }
                    }
                    3 => {
                        let d = self.fetch(bus) as i8;
                        self.pc = self.pc.wrapping_add(d as u16);
                        12
                    }
                    _ => {
                        let d = self.fetch(bus) as i8;
                        if self.cond(y - 4) {
                            self.pc = self.pc.wrapping_add(d as u16);
                            12
                        } else {
                            7
                        }
                    }
                },
                1 => {
                    if q == 0 {
                        let v = self.fetch16(bus);
                        self.set_rp(p, x, v);
                        10
                    } else {
                        let r = self.add16(self.idx(x), self.rp(p, x));
                        self.set_idx(x, r);
                        11
                    }
                }
                2 => match (p, q) {
                    (0, 0) => {
                        bus.write(self.bc(), self.a);
                        7
                    }
                    (1, 0) => {
                        bus.write(self.de(), self.a);
                        7
                    }
                    (2, 0) => {
                        let a = self.fetch16(bus);
                        Self::write16(bus, a, self.idx(x));
                        16
                    }
                    (3, 0) => {
                        let a = self.fetch16(bus);
                        bus.write(a, self.a);
                        13
                    }
                    (0, _) => {
                        self.a = bus.read(self.bc());
                        7
                    }
                    (1, _) => {
                        self.a = bus.read(self.de());
                        7
                    }
                    (2, _) => {
                        let a = self.fetch16(bus);
                        let v = Self::read16(bus, a);
                        self.set_idx(x, v);
                        16
                    }
                    _ => {
                        let a = self.fetch16(bus);
                        self.a = bus.read(a);
                        13
                    }
                },
                3 => {
                    let v = self.rp(p, x);
                    self.set_rp(p, x, if q == 0 { v.wrapping_add(1) } else { v.wrapping_sub(1) });
                    6
                }
                4 | 5 => {
                    if y == 6 {
                        let (a, t) = self.mem_addr(bus, x);
                        let v = bus.read(a);
                        let r = if z == 4 { self.inc8(v) } else { self.dec8(v) };
                        bus.write(a, r);
                        11 + t + if t > 0 { 4 } else { 0 }
                    } else {
                        let v = self.reg(y, x);
                        let r = if z == 4 { self.inc8(v) } else { self.dec8(v) };
                        self.set_reg(y, x, r);
                        4
                    }
                }
                6 => {
                    if y == 6 {
                        let (a, t) = self.mem_addr(bus, x);
                        let v = self.fetch(bus);
                        bus.write(a, v);
                        10 + if t > 0 { 5 } else { 0 }
                    } else {
                        let v = self.fetch(bus);
                        self.set_reg(y, x, v);
                        7
                    }
                }
                _ => {
                    match y {
                        0 => {
                            let c = self.a >> 7;
                            self.a = self.a.rotate_left(1);
                            self.f = (self.f & (S | Z | PV)) | (self.a & (Y | X)) | c;
                        }
                        1 => {
                            let c = self.a & 1;
                            self.a = self.a.rotate_right(1);
                            self.f = (self.f & (S | Z | PV)) | (self.a & (Y | X)) | c;
                        }
                        2 => {
                            let c = self.a >> 7;
                            self.a = (self.a << 1) | (self.f & C);
                            self.f = (self.f & (S | Z | PV)) | (self.a & (Y | X)) | c;
                        }
                        3 => {
                            let c = self.a & 1;
                            self.a = (self.a >> 1) | ((self.f & C) << 7);
                            self.f = (self.f & (S | Z | PV)) | (self.a & (Y | X)) | c;
                        }
                        4 => {
                            // daa
                            let mut corr = 0u8;
                            let mut c = self.f & C != 0;
                            let a = self.a;
                            if self.f & H != 0 || a & 0xF > 9 {
                                corr |= 0x06;
                            }
                            if c || a > 0x99 {
                                corr |= 0x60;
                                c = true;
                            }
                            let n = self.f & N != 0;
                            let r = if n { a.wrapping_sub(corr) } else { a.wrapping_add(corr) };
                            let h = if n { self.f & H != 0 && a & 0xF < 6 } else { a & 0xF > 9 };
                            self.a = r;
                            self.f = szp(r) | (self.f & N) | if h { H } else { 0 } | c as u8;
                        }
                        5 => {
                            self.a = !self.a;
                            self.f = (self.f & (S | Z | PV | C)) | H | N | (self.a & (Y | X));
                        }
                        6 => {
                            self.f = (self.f & (S | Z | PV)) | C | (self.a & (Y | X));
                        }
                        _ => {
                            let c = self.f & C;
                            self.f = (self.f & (S | Z | PV)) | (self.a & (Y | X)) | if c != 0 { H } else { C };
                        }
                    }
                    4
                }
            },
            1 => {
                if op == 0x76 {
                    self.halted = true;
                    return 4;
                }
                if z == 6 {
                    let (a, t) = self.mem_addr(bus, x);
                    let v = bus.read(a);
                    self.set_reg(y, Idx::Hl, v);
                    7 + t
                } else if y == 6 {
                    let (a, t) = self.mem_addr(bus, x);
                    let v = self.reg(z, Idx::Hl);
                    bus.write(a, v);
                    7 + t
                } else {
                    let v = self.reg(z, x);
                    self.set_reg(y, x, v);
                    4
                }
            }
            2 => {
                if z == 6 {
                    let (a, t) = self.mem_addr(bus, x);
                    let v = bus.read(a);
                    self.alu(y, v);
                    7 + t
                } else {
                    let v = self.reg(z, x);
                    self.alu(y, v);
                    4
                }
            }
            _ => match z {
                0 => {
                    if self.cond(y) {
                        self.pc = self.pop(bus);
                        11
                    } else {
                        5
                    }
                }
                1 => {
                    if q == 0 {
                        let v = self.pop(bus);
                        match p {
                            0 => self.set_bc(v),
                            1 => self.set_de(v),
                            2 => self.set_idx(x, v),
                            _ => self.set_af(v),
                        }
                        10
                    } else {
                        match p {
                            0 => {
                                self.pc = self.pop(bus);
                                10
                            }
                            1 => {
                                let cur = [self.b, self.c, self.d, self.e, self.h, self.l];
                                [self.b, self.c, self.d, self.e, self.h, self.l] =
                                    [self.alt[2], self.alt[3], self.alt[4], self.alt[5], self.alt[6], self.alt[7]];
                                self.alt[2..8].copy_from_slice(&cur);
                                4
                            }
                            2 => {
                                self.pc = self.idx(x);
                                4
                            }
                            _ => {
                                self.sp = self.idx(x);
                                6
                            }
                        }
                    }
                }
                2 => {
                    let a = self.fetch16(bus);
                    if self.cond(y) {
                        self.pc = a;
                    }
                    10
                }
                3 => match y {
                    0 => {
                        self.pc = self.fetch16(bus);
                        10
                    }
                    2 => {
                        let n = self.fetch(bus);
                        let port = ((self.a as u16) << 8) | n as u16;
                        bus.output(port, self.a);
                        11
                    }
                    3 => {
                        let n = self.fetch(bus);
                        let port = ((self.a as u16) << 8) | n as u16;
                        self.a = bus.input(port);
                        11
                    }
                    4 => {
                        let v = Self::read16(bus, self.sp);
                        Self::write16(bus, self.sp, self.idx(x));
                        self.set_idx(x, v);
                        19
                    }
                    5 => {
                        let t = self.de();
                        self.set_de(self.hl());
                        self.set_hl(t);
                        4
                    }
                    6 => {
                        self.iff1 = false;
                        self.iff2 = false;
                        4
                    }
                    7 => {
                        self.iff1 = true;
                        self.iff2 = true;
                        self.ei_pending = true;
                        4
                    }
                    _ => unreachable!("prefix handled earlier"),
                },
                4 => {
                    let a = self.fetch16(bus);
                    if self.cond(y) {
                        let pc = self.pc;
                        self.push(bus, pc);
                        self.pc = a;
                        17
                    } else {
                        10
                    }
                }
                5 => {
                    if q == 0 {
                        let v = match p {
                            0 => self.bc(),
                            1 => self.de(),
                            2 => self.idx(x),
                            _ => self.af(),
                        };
                        self.push(bus, v);
                        11
                    } else {
                        // p == 0: call nn (1-3 are prefixes)
                        let a = self.fetch16(bus);
                        let pc = self.pc;
                        self.push(bus, pc);
                        self.pc = a;
                        17
                    }
                }
                6 => {
                    let v = self.fetch(bus);
                    self.alu(y, v);
                    7
                }
                _ => {
                    let pc = self.pc;
                    self.push(bus, pc);
                    self.pc = (y as u16) * 8;
                    11
                }
            },
        }
    }

    fn cb(&mut self, bus: &mut impl Bus, x: Idx) -> u32 {
        let (addr, indexed) = if x != Idx::Hl {
            let d = self.fetch(bus) as i8;
            (self.idx(x).wrapping_add(d as u16), true)
        } else {
            (self.hl(), false)
        };
        let op = self.fetch(bus);
        let (xx, y, z) = (op >> 6, (op >> 3) & 7, op & 7);
        let mem = indexed || z == 6;
        let v = if mem { bus.read(addr) } else { self.reg(z, Idx::Hl) };
        let result = match xx {
            0 => Some(self.rot(y, v)),
            1 => {
                let bit = v & (1 << y);
                self.f = (self.f & C) | H | if bit == 0 { Z | PV } else { 0 } | (bit & S) | (v & (Y | X));
                None
            }
            2 => Some(v & !(1 << y)),
            _ => Some(v | (1 << y)),
        };
        if let Some(r) = result {
            if mem {
                bus.write(addr, r);
                if indexed && z != 6 {
                    self.set_reg(z, Idx::Hl, r);
                }
            } else {
                self.set_reg(z, Idx::Hl, r);
            }
        }
        match (indexed, mem, xx) {
            (true, _, 1) => 16,
            (true, _, _) => 19,
            (false, true, 1) => 12,
            (false, true, _) => 15,
            _ => 8,
        }
    }

    fn ed(&mut self, bus: &mut impl Bus) -> u32 {
        let op = self.fetch(bus);
        let (xx, y, z) = (op >> 6, (op >> 3) & 7, op & 7);
        let (p, q) = (y >> 1, y & 1);
        if xx == 1 {
            return match z {
                0 => {
                    let v = bus.input(self.bc());
                    if y != 6 {
                        self.set_reg(y, Idx::Hl, v);
                    }
                    self.f = (self.f & C) | szp(v);
                    12
                }
                1 => {
                    let v = if y == 6 { 0 } else { self.reg(y, Idx::Hl) };
                    bus.output(self.bc(), v);
                    12
                }
                2 => {
                    let v = self.rp(p, Idx::Hl);
                    if q == 0 {
                        self.sbc16(v)
                    } else {
                        self.adc16(v)
                    }
                    15
                }
                3 => {
                    let a = self.fetch16(bus);
                    if q == 0 {
                        Self::write16(bus, a, self.rp(p, Idx::Hl));
                    } else {
                        let v = Self::read16(bus, a);
                        self.set_rp(p, Idx::Hl, v);
                    }
                    20
                }
                4 => {
                    let a = self.a;
                    self.a = 0;
                    self.sub8(a, false, true);
                    8
                }
                5 => {
                    self.pc = self.pop(bus);
                    self.iff1 = self.iff2;
                    14
                }
                6 => {
                    self.im = [0, 0, 1, 2, 0, 0, 1, 2][y as usize];
                    8
                }
                _ => match y {
                    0 => {
                        self.i = self.a;
                        9
                    }
                    1 => {
                        self.r = self.a;
                        9
                    }
                    2 | 3 => {
                        self.a = if y == 2 { self.i } else { self.r };
                        self.f = (self.f & C) | (self.a & (S | Y | X)) | if self.a == 0 { Z } else { 0 } | if self.iff2 { PV } else { 0 };
                        9
                    }
                    4 | 5 => {
                        // rrd / rld
                        let m = bus.read(self.hl());
                        let (na, nm) = if y == 4 {
                            ((self.a & 0xF0) | (m & 0x0F), (self.a << 4) | (m >> 4))
                        } else {
                            ((self.a & 0xF0) | (m >> 4), (m << 4) | (self.a & 0x0F))
                        };
                        self.a = na;
                        bus.write(self.hl(), nm);
                        self.f = (self.f & C) | szp(self.a);
                        18
                    }
                    _ => 8,
                },
            };
        }
        if xx == 2 && z <= 3 && y >= 4 {
            // block instructions
            let inc = y & 1 == 0;
            let repeat = y >= 6;
            let step = |v: u16| if inc { v.wrapping_add(1) } else { v.wrapping_sub(1) };
            let t;
            match z {
                0 => {
                    let v = bus.read(self.hl());
                    bus.write(self.de(), v);
                    self.set_hl(step(self.hl()));
                    self.set_de(step(self.de()));
                    self.set_bc(self.bc().wrapping_sub(1));
                    let n = v.wrapping_add(self.a);
                    self.f = (self.f & (S | Z | C)) | if self.bc() != 0 { PV } else { 0 } | (n & X) | ((n << 4) & Y);
                    t = if repeat && self.bc() != 0 {
                        self.pc = self.pc.wrapping_sub(2);
                        21
                    } else {
                        16
                    };
                }
                1 => {
                    let v = bus.read(self.hl());
                    let r = self.a.wrapping_sub(v);
                    let hf = (self.a & 0xF) < (v & 0xF);
                    self.set_hl(step(self.hl()));
                    self.set_bc(self.bc().wrapping_sub(1));
                    self.f = (self.f & C) | N | (r & S) | if r == 0 { Z } else { 0 } | if hf { H } else { 0 } | if self.bc() != 0 { PV } else { 0 };
                    t = if repeat && self.bc() != 0 && r != 0 {
                        self.pc = self.pc.wrapping_sub(2);
                        21
                    } else {
                        16
                    };
                }
                2 => {
                    let v = bus.input(self.bc());
                    bus.write(self.hl(), v);
                    self.set_hl(step(self.hl()));
                    self.b = self.b.wrapping_sub(1);
                    self.f = N | if self.b == 0 { Z } else { 0 };
                    t = if repeat && self.b != 0 {
                        self.pc = self.pc.wrapping_sub(2);
                        21
                    } else {
                        16
                    };
                }
                _ => {
                    let v = bus.read(self.hl());
                    self.b = self.b.wrapping_sub(1);
                    bus.output(self.bc(), v);
                    self.set_hl(step(self.hl()));
                    self.f = N | if self.b == 0 { Z } else { 0 };
                    t = if repeat && self.b != 0 {
                        self.pc = self.pc.wrapping_sub(2);
                        21
                    } else {
                        16
                    };
                }
            }
            return t;
        }
        8 // undefined ED opcodes act as two NOPs
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Mem([u8; 0x10000]);
    impl Bus for Mem {
        fn read(&mut self, a: u16) -> u8 {
            self.0[a as usize]
        }
        fn write(&mut self, a: u16, v: u8) {
            self.0[a as usize] = v
        }
    }

    fn run(prog: &[u8], steps: usize) -> (Z80, Mem, u32) {
        let mut m = Mem([0; 0x10000]);
        m.0[..prog.len()].copy_from_slice(prog);
        let mut z = Z80::default();
        z.reset();
        let mut t = 0;
        for _ in 0..steps {
            t += z.step(&mut m);
        }
        (z, m, t)
    }

    #[test]
    fn arithmetic_and_flags() {
        // ld a,$7F; add a,1 -> $80, S V H set
        let (z, _, t) = run(&[0x3E, 0x7F, 0xC6, 0x01], 2);
        assert_eq!(z.a, 0x80);
        assert_eq!(z.f & (S | Z | H | PV | N | C), S | H | PV);
        assert_eq!(t, 14);
        // ld a,0; sub 1 -> $FF, carry and N
        let (z, _, _) = run(&[0x3E, 0x00, 0xD6, 0x01], 2);
        assert_eq!(z.a, 0xFF);
        assert_eq!(z.f & (S | Z | N | C), S | N | C);
        // daa after add $15+$27 = $42
        let (z, _, _) = run(&[0x3E, 0x15, 0xC6, 0x27, 0x27], 3);
        assert_eq!(z.a, 0x42);
    }

    #[test]
    fn loops_calls_and_index_registers() {
        // ld b,3; ld a,0; loop: inc a; djnz loop; halt
        let (z, _, t) = run(&[0x06, 0x03, 0x3E, 0x00, 0x3C, 0x10, 0xFD, 0x76], 9);
        assert_eq!((z.a, z.b), (3, 0));
        assert!(z.halted);
        assert_eq!(t, 7 + 7 + 3 * 4 + 13 + 13 + 8 + 4);
        // ld sp,$8000; call $0010; halt; ... at $10: ld ix,$4000; ld (ix+5),$AA; ret
        let mut p = vec![0x31, 0x00, 0x80, 0xCD, 0x10, 0x00, 0x76];
        p.resize(0x10, 0);
        p.extend_from_slice(&[0xDD, 0x21, 0x00, 0x40, 0xDD, 0x36, 0x05, 0xAA, 0xC9]);
        let (z, m, _) = run(&p, 6);
        assert_eq!(m.0[0x4005], 0xAA);
        assert_eq!(z.pc, 7);
        assert!(z.halted);
    }

    #[test]
    fn block_copy_and_im1_interrupt() {
        // ld hl,$100; ld de,$200; ld bc,4; ldir; im 1; ei; halt
        let mut p = vec![0x21, 0x00, 0x01, 0x11, 0x00, 0x02, 0x01, 0x04, 0x00, 0xED, 0xB0, 0xED, 0x56, 0xFB, 0x76];
        p.resize(0x100, 0);
        p.extend_from_slice(&[1, 2, 3, 4]);
        let (mut z, mut m, _) = run(&p, 10);
        assert_eq!(&m.0[0x200..0x204], &[1, 2, 3, 4]);
        assert!(z.halted);
        assert_eq!(z.interrupt(&mut m, 0xFF), 13);
        assert_eq!(z.pc, 0x38);
        assert!(!z.iff1);
    }
}
