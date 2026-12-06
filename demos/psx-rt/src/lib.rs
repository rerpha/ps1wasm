//! Tiny bare-metal runtime shared by the demos: start-up code (stack, gp,
//! .bss) jumping to the program's `rust_main`, a panic screen, hardware
//! access, immediate-mode 2D drawing and an original pixel font. No BIOS
//! calls.

#![no_std]
#![feature(asm_experimental_arch)]

pub mod cd;
pub mod memcard;
pub mod draw;
pub mod font;
pub mod gte;
pub mod hw;
pub mod irq;
pub mod mdec;
pub mod ot;
pub mod spu;

core::arch::global_asm!(
    r#"
    .section .text.start, "ax"
    .global _start
    .set noreorder
_start:
    lui   $sp, 0x801F
    ori   $sp, $sp, 0xFF00
    la    $gp, _gp
    la    $t0, __bss_start
    la    $t1, __bss_end
1:
    beq   $t0, $t1, 2f
    nop
    sw    $zero, 0($t0)
    b     1b
    addiu $t0, $t0, 4
2:
    j     rust_main
    nop
    .set reorder
"#
);

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    // red screen of doom
    hw::draw_sync();
    hw::gp0(0x0200_0000 | 0x0000_00C0);
    hw::gp0(0);
    hw::gp0((480 << 16) | 320);
    hw::display_at(0);
    loop {}
}
