/* PS-X EXE layout: everything loaded at 0x80010000, stack set up by _start. */
ENTRY(_start)
MEMORY { RAM (rwx) : ORIGIN = 0x80010000, LENGTH = 0x1E0000 }
SECTIONS
{
  .text : { KEEP(*(.text.start)) *(.text .text.*) } > RAM
  .rodata : ALIGN(4) { *(.rodata .rodata.*) } > RAM
  .data : ALIGN(4) { *(.data .data.*) _gp = . + 0x7FF0; *(.sdata .sdata.*) } > RAM
  .got : ALIGN(4) { *(.got) *(.got.*) } > RAM
  .bss (NOLOAD) : ALIGN(4) {
    __bss_start = .;
    *(.sbss .sbss.*) *(.bss .bss.*) *(COMMON)
    . = ALIGN(4);
    __bss_end = .;
  } > RAM
  /DISCARD/ : { *(.MIPS.abiflags) *(.reginfo) *(.comment) *(.pdr) *(.mdebug*) *(.gnu.attributes) }
}
