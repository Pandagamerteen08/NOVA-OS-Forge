/* NOVA pre-desktop application linker script.
 *
 * The image lies inside the approved user window at 0x6000000000, matching
 * the kernel loader. Permission classes are page-aligned so text, rodata and
 * data map with separate permissions.
 */

OUTPUT_FORMAT(elf64-x86-64)
OUTPUT_ARCH(i386:x86-64)
ENTRY(_start)

PHDRS
{
    text   PT_LOAD FLAGS(5);
    rodata PT_LOAD FLAGS(4);
    data   PT_LOAD FLAGS(6);
    stack  PT_GNU_STACK FLAGS(6);
}

SECTIONS
{
    . = 0x6000000000;

    .text : ALIGN(0x1000)
    {
        *(.text .text.*)
        *(.ltext .ltext.*)
    } :text

    .rodata : ALIGN(0x1000)
    {
        *(.rodata .rodata.*)
        *(.lrodata .lrodata.*)
        *(.srodata .srodata.*)
    } :rodata

    .data : ALIGN(0x1000)
    {
        *(.data .data.*)
        *(.ldata .ldata.*)
        *(.sdata .sdata.*)
        *(.got .got.*)
    } :data

    .bss (NOLOAD) : ALIGN(0x1000)
    {
        *(.bss .bss.*)
        *(.lbss .lbss.*)
        *(.sbss .sbss.*)
        *(COMMON)
        . = ALIGN(0x1000);
    } :data

    /DISCARD/ :
    {
        *(.eh_frame*)
        *(.comment)
        *(.note .note.*)
        *(.gcc_except_table*)
    }
}
