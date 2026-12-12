/* NOVA kernel linker script.
 *
 * The kernel is linked for the higher half at 0xffffffff80000000. Every
 * section starts on a 4 KiB boundary, because the paging code protects each
 * section with its own permissions and requires 4 KiB leaves.
 *
 * PHDR flags:
 *   requests  6 = read + write, the bootloader fills this region
 *   text      5 = read + execute
 *   rodata    4 = read only
 *   data      6 = read + write
 *   stack     6 = non-executable stack marker for linkers that read it
 */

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
    __kernel_start = .;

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

    /* Executable code begins on a separate page. The end symbol lets later
     * code measure the text region for audit and permission checks. */
    . = ALIGN(0x1000);

    .text :
    {
        __text_start = .;
        *(.text .text.*)
        __text_end = .;
    } :text

    /* Read-only data. It must not share a page with writable data, because
     * the page protection applies to the whole page. */
    . = ALIGN(0x1000);

    .rodata :
    {
        __rodata_start = .;
        *(.rodata .rodata.*)
        *(.srodata .srodata.*)
        __rodata_end = .;
    } :rodata

    /* Writable initialized data. The GOT lives here because the kernel uses
     * position-independent references where the compiler requires them. */
    . = ALIGN(0x1000);

    .data :
    {
        __data_start = .;
        *(.data .data.*)
        *(.sdata .sdata.*)
        *(.got .got.*)
        __data_end = .;
    } :data

    /* Writable uninitialized data. NOLOAD keeps it out of the image; the
     * boot code relies on the zero fill that the loader provides. */
    . = ALIGN(0x1000);

    .bss (NOLOAD) :
    {
        __bss_start = .;
        *(COMMON)
        *(.bss .bss.*)
        *(.sbss .sbss.*)
        . = ALIGN(0x1000);
        __bss_end = .;
    } :data

    __kernel_end = .;

    /* Unwind tables, comments and notes are not part of the kernel image.
     * The kernel does not unwind, and the section metadata is not mapped. */
    /DISCARD/ :
    {
        *(.eh_frame*)
        *(.comment)
        *(.note .note.*)
    }
}
