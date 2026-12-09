
OUTPUT_FORMAT(elf64-x86-64)
OUTPUT_ARCH(i386:x86-64)
ENTRY(_start)

PHDRS
{
    requests PT_LOAD FLAGS(6);
    text     PT_LOAD FLAGS(5);
    rodata   PT_LOAD FLAGS(4);
    data     PT_LOAD FLAGS(6);
    stack    PT_GNU_STACK FLAGS(6);
}

SECTIONS
{
    /* Higher-half kernel base address. */
    . = 0xffffffff80000000;

    /* Limine requests must be writable by the bootloader. */
    .limine_requests_start : ALIGN(8)
    {
        KEEP(*(.limine_requests_start))
    } :requests

    .limine_requests : ALIGN(8)
    {
        KEEP(*(.limine_requests))
    } :requests

    .limine_requests_end : ALIGN(8)
    {
        KEEP(*(.limine_requests_end))
    } :requests

    /* Executable code begins on a separate page. */
    . = ALIGN(0x1000);

    .text :
    {
        *(.text .text.*)
    } :text

    /* Read-only data. */
    . = ALIGN(0x1000);

    .rodata :
    {
        *(.rodata .rodata.*)
        *(.srodata .srodata.*)
    } :rodata

    /* Writable initialized data. */
    . = ALIGN(0x1000);

    .data :
    {
        *(.data .data.*)
        *(.sdata .sdata.*)
        *(.got .got.*)
    } :data

    /* Writable uninitialized data. */
    . = ALIGN(0x1000);

    .bss (NOLOAD) :
    {
        *(COMMON)
        *(.bss .bss.*)
        *(.sbss .sbss.*)
    } :data

    /DISCARD/ :
    {
        *(.eh_frame*)
        *(.comment)
    }
}
