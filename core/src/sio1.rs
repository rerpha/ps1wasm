//! SIO1, the serial (link cable) port at 0x1F801050, with nothing plugged
//! in: no CTS, so a written byte never leaves the 1-byte transmit buffer,
//! and nothing is ever received (psx-spx "Serial Interfaces"). Registers
//! keep only their real bits.

#[derive(Debug, Default)]
pub struct Sio1 {
    mode: u16,
    ctrl: u16,
    baud: u16,
    /// A byte waits to be sent (it can't go without CTS).
    tx_full: bool,
}

impl Sio1 {
    pub fn read(&self, off: u32) -> u32 {
        match off & 0xE {
            0x0 => 0xFF, // RX FIFO empty
            // TXRDY until a byte is waiting; TX idle (nothing shifting out)
            0x4 => (!self.tx_full as u32) | (1 << 2),
            0x8 => self.mode as u32,
            0xA => self.ctrl as u32,
            0xE => self.baud as u32,
            _ => 0,
        }
    }

    pub fn write(&mut self, off: u32, v: u32) {
        match off & 0xE {
            0x0 => self.tx_full = true,
            0x8 => self.mode = v as u16 & 0xFF, // bits 8-15 don't exist on SIO1
            0xA => {
                if v & 0x40 != 0 {
                    *self = Sio1::default(); // reset
                } else {
                    // bits 4 and 6 are write-only actions
                    self.ctrl = v as u16 & 0x3FAF;
                }
            }
            0xE => self.baud = v as u16,
            _ => {}
        }
    }

    pub fn snap(&mut self, s: &mut crate::state::Snap) {
        s.tag("SIO1");
        s.u16(&mut self.mode);
        s.u16(&mut self.ctrl);
        s.u16(&mut self.baud);
        s.bool(&mut self.tx_full);
    }
}
