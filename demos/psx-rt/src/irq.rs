//! CPU interrupts without the BIOS: an exception vector at 0x80000080 that
//! saves the registers, calls a Rust handler and returns, and
//! timer 2 as a periodic interrupt (psx-spx "Interrupts", "Timers", "COP0").
//!
//! The handler must not use the GTE. A GTE command that an interrupt lands
//! on is executed by the CPU and then again on return; the commands these
//! demos use (RTPS/RTPT, NCLIP, AVSZ, NCDS) give the same result both times.

use crate::hw::{r32, w32};

core::arch::global_asm!(
    r#"
    .section .text.irq, "ax"
    .set noreorder
    .set noat
    .global __irq_vector
__irq_vector:                   # copied to 0x80000080
    lui   $k0, %hi(__irq_entry)
    addiu $k0, $k0, %lo(__irq_entry)
    jr    $k0
    nop
__irq_entry:
    # every register but zero, k0/k1 and sp: the compiler may use any of
    # them (even gp) as it likes
    addiu $sp, $sp, -120
    sw    $at, 0($sp)
    sw    $v0, 4($sp)
    sw    $v1, 8($sp)
    sw    $a0, 12($sp)
    sw    $a1, 16($sp)
    sw    $a2, 20($sp)
    sw    $a3, 24($sp)
    sw    $t0, 28($sp)
    sw    $t1, 32($sp)
    sw    $t2, 36($sp)
    sw    $t3, 40($sp)
    sw    $t4, 44($sp)
    sw    $t5, 48($sp)
    sw    $t6, 52($sp)
    sw    $t7, 56($sp)
    sw    $t8, 60($sp)
    sw    $t9, 64($sp)
    sw    $s0, 68($sp)
    sw    $s1, 72($sp)
    sw    $s2, 76($sp)
    sw    $s3, 80($sp)
    sw    $s4, 84($sp)
    sw    $s5, 88($sp)
    sw    $s6, 92($sp)
    sw    $s7, 96($sp)
    sw    $gp, 100($sp)
    sw    $fp, 104($sp)
    sw    $ra, 108($sp)
    mfhi  $k0
    sw    $k0, 112($sp)
    mflo  $k0
    sw    $k0, 116($sp)
    jal   __irq_dispatch
    nop
    lw    $k0, 112($sp)
    nop
    mthi  $k0
    lw    $k0, 116($sp)
    nop
    mtlo  $k0
    lw    $at, 0($sp)
    lw    $v0, 4($sp)
    lw    $v1, 8($sp)
    lw    $a0, 12($sp)
    lw    $a1, 16($sp)
    lw    $a2, 20($sp)
    lw    $a3, 24($sp)
    lw    $t0, 28($sp)
    lw    $t1, 32($sp)
    lw    $t2, 36($sp)
    lw    $t3, 40($sp)
    lw    $t4, 44($sp)
    lw    $t5, 48($sp)
    lw    $t6, 52($sp)
    lw    $t7, 56($sp)
    lw    $t8, 60($sp)
    lw    $t9, 64($sp)
    lw    $s0, 68($sp)
    lw    $s1, 72($sp)
    lw    $s2, 76($sp)
    lw    $s3, 80($sp)
    lw    $s4, 84($sp)
    lw    $s5, 88($sp)
    lw    $s6, 92($sp)
    lw    $s7, 96($sp)
    lw    $gp, 100($sp)
    lw    $fp, 104($sp)
    lw    $ra, 108($sp)
    addiu $sp, $sp, 120
    mfc0  $k0, $14              # EPC: back to the interrupted instruction
    nop
    jr    $k0
    .word 0x42000010           # rfe (in the delay slot)

    # Invalidate the 4 KiB instruction cache: isolate it (SR.IsC) and store
    # to every line. Must run uncached (called through KSEG1).
    .global __flush_icache
__flush_icache:
    mfc0  $t0, $12
    nop
    lui   $t1, 0x0001           # IsC
    or    $t1, $t0, $t1
    mtc0  $t1, $12
    nop
    nop
    li    $t2, 0
    li    $t3, 4096
1:
    sw    $zero, 0($t2)
    addiu $t2, $t2, 16
    bne   $t2, $t3, 1b
    nop
    mtc0  $t0, $12
    nop
    nop
    jr    $ra
    nop
    .set at
    .set reorder
"#
);

unsafe extern "C" {
    static __irq_vector: [u32; 4];
    fn __flush_icache();
}

const I_STAT: usize = 0x070;
const I_MASK: usize = 0x074;

static mut HANDLER: Option<fn()> = None;

#[unsafe(no_mangle)]
extern "C" fn __irq_dispatch() {
    let pending = r32(I_STAT) & r32(I_MASK);
    // acknowledge what we take (other bits, e.g. VBlank, stay for polling)
    w32(I_STAT, !pending);
    if let Some(h) = unsafe { HANDLER } {
        h();
    }
}

fn set_sr(f: impl Fn(u32) -> u32) {
    unsafe {
        let mut sr: u32;
        core::arch::asm!("mfc0 $8, $12", "nop", out("$8") sr);
        sr = f(sr);
        core::arch::asm!("mtc0 $8, $12", "nop", "nop", in("$8") sr);
    }
}

/// Install `handler` for the interrupts enabled with `enable` (call with
/// interrupts off, as after `hw::init`).
pub fn install(handler: fn()) {
    unsafe {
        HANDLER = Some(handler);
        let vec = core::ptr::addr_of!(__irq_vector) as *const u32;
        for k in 0..4 {
            core::ptr::write_volatile((0x8000_0080 + 4 * k) as *mut u32, core::ptr::read_volatile(vec.add(k)));
        }
        // the old handler may be in the instruction cache
        let flush: extern "C" fn() = core::mem::transmute((__flush_icache as *const () as usize & 0x1FFF_FFFF) | 0xA000_0000);
        flush();
    }
}

/// Timer 2 interrupts `hz` times a second (system clock / 8).
pub fn timer2(hz: u32) {
    let target = (33_868_800 / 8 / hz).min(0xFFFF);
    w32(0x120, 0);
    w32(0x128, target);
    // clock /8, reset at target, IRQ at target, repeatedly (pulse mode)
    w32(0x124, (2 << 8) | (1 << 3) | (1 << 4) | (1 << 6));
    w32(I_STAT, !(1 << 6));
    w32(I_MASK, r32(I_MASK) | (1 << 6));
}

/// Interrupts on (or off) at the CPU.
pub fn enable(on: bool) {
    // IEc (bit 0) and the hardware interrupt line IM2 (bit 10); BEV (bit 22)
    // off so exceptions go to our vector in RAM, not the BIOS ROM's (it's
    // still set when nothing booted us)
    set_sr(|sr| if on { (sr | 0x401) & !(1 << 22) } else { sr & !1 });
}
