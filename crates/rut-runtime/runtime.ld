/* Fixed rut-runtime linear-memory layout.
 *
 * Stack: 0x00000..0x80000 (512 KiB, grows down from 0x80000)
 * Data:  0x80000..0xC0000 (256 KiB, fixed start)
 * Shadow stack / trap scratch / trap slot / guest static data follow
 * above 0xC0000 (owned by the runtime ABI layout constants).
 */
MEMORY {
  STACK (rwx) : ORIGIN = 0x00000, LENGTH = 0x80000
  DATA (rwx)  : ORIGIN = 0x80000, LENGTH = 0x40000
}

SECTIONS {
  .rodata : { *(.rodata .rodata.*) } > DATA
  .data : { *(.data .data.*) } > DATA
  .bss : { *(.bss .bss.*) *(COMMON) } > DATA
  .debug_* 0 : { *(.debug_*) }
  /DISCARD/ : { *(.comment) *(.note*) }
}
