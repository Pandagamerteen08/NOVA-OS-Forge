//! Deterministic in-memory ELF64 images for the boot tests.
//!
//! Ordinary boot has no filesystem-backed executable loader: these images are
//! generated at boot from small machine-code blocks and a valid ELF64 header.
//! The block-test build also validates a read-only FAT mount, but it does not
//! load executable files from disk. This module is test support.

use core::ptr;

/// Capacity of one generated image.
const IMAGE_CAPACITY: usize = 16 * 1024;

/// File offset of the first byte of the loadable segment.
const SEGMENT_OFFSET: usize = 0x1000;

/// Program A base.
pub const PROGRAM_A_BASE: u64 = 0x0000_0060_0000_0000;

/// Program B base.
pub const PROGRAM_B_BASE: u64 = 0x0000_0060_0100_0000;

/// Program C base.
pub const PROGRAM_C_BASE: u64 = 0x0000_0060_0200_0000;

/// Program D base.
pub const PROGRAM_D_BASE: u64 = 0x0000_0060_0300_0000;

/// Program E base, used only for the partial-load cleanup test.
pub const PROGRAM_E_BASE: u64 = 0x0000_0060_0300_1000;

/// Program F base, used by the repeated lifecycle test.
pub const PROGRAM_F_BASE: u64 = 0x0000_0060_0390_0000;

/// Program G base, used by the invalid-instruction test.
pub const PROGRAM_G_BASE: u64 = 0x0000_0060_0390_1000;

/// Program H base, used by the non-executable-stack test.
pub const PROGRAM_H_BASE: u64 = 0x0000_0060_0390_2000;

/// Program W base, used by the cross-process-write test against A.
pub const PROGRAM_W_BASE: u64 = 0x0000_0060_0390_3000;

/// Program V base, used by the cross-process-write test against B.
pub const PROGRAM_V_BASE: u64 = 0x0000_0060_0390_4000;

/// Program P base, used by the concurrent user preemption test.
pub const PROGRAM_P_BASE: u64 = 0x0000_0060_03a0_0000;

/// Program Q base, used by the concurrent user preemption test.
pub const PROGRAM_Q_BASE: u64 = 0x0000_0060_03b0_0000;

/// Memory size of program E. It is larger than the frame capacity.
pub const PROGRAM_E_MEMORY_BYTES: u64 = 8 * 1024 * 1024;

/// One generated image.
struct Image {
    bytes: [u8; IMAGE_CAPACITY],
    length: usize,
}

impl Image {
    const EMPTY: Self = Self {
        bytes: [0; IMAGE_CAPACITY],
        length: 0,
    };
}

static mut IMAGE_A: Image = Image::EMPTY;
static mut IMAGE_B: Image = Image::EMPTY;
static mut IMAGE_C: Image = Image::EMPTY;
static mut IMAGE_D: Image = Image::EMPTY;
static mut IMAGE_E: Image = Image::EMPTY;
static mut IMAGE_F: Image = Image::EMPTY;
static mut IMAGE_G: Image = Image::EMPTY;
static mut IMAGE_H: Image = Image::EMPTY;
static mut IMAGE_W: Image = Image::EMPTY;
static mut IMAGE_V: Image = Image::EMPTY;
static mut IMAGE_P: Image = Image::EMPTY;
static mut IMAGE_Q: Image = Image::EMPTY;

core::arch::global_asm!(
    r#"
    .section .text

    .global nova_image_a_start
    .global nova_image_a_end
    nova_image_a_start:
        mov eax, 4
        int 0x80
        cmp eax, 1
        jne 1f

        mov eax, 5
        mov rdi, 0xffffffff80000000
        mov esi, 4
        int 0x80
        cmp rax, -2
        jne 1f

        /* Noncanonical pointer. */
        mov eax, 5
        mov rdi, 0x0001000000000000
        mov esi, 1
        int 0x80
        cmp rax, -2
        jne 1f

        /* A buffer that starts in the code page and crosses into an
         * unmapped page. Validating only the first byte is not enough. */
        mov eax, 5
        mov rdi, 0x6000000ffa
        mov esi, 16
        int 0x80
        cmp rax, -2
        jne 1f

        /* Zero length is an invalid argument. */
        mov eax, 5
        mov rdi, 0x600000000a
        xor esi, esi
        int 0x80
        cmp rax, -3
        jne 1f

        mov eax, 99
        int 0x80
        cmp rax, -1
        jne 1f

        mov eax, 5
        lea rdi, [rip + 2f]
        mov esi, 11
        int 0x80
        cmp eax, 11
        jne 1f

        mov eax, 3
        mov edi, 7
        int 0x80

    1:
        mov eax, 3
        mov edi, 0xff
        int 0x80
        ud2

    2:
        .ascii "NOVA-ELF-A\n"
    nova_image_a_end:
"#
);

core::arch::global_asm!(
    r#"
    .section .text

    .global nova_image_b_start
    .global nova_image_b_end
    nova_image_b_start:
        mov eax, 4
        int 0x80
        cmp eax, 2
        jne 1f

        mov eax, 5
        lea rdi, [rip + 2f]
        mov esi, 11
        int 0x80
        cmp eax, 11
        jne 1f

        /* Program A's base is inside B's approved window but is not mapped in
         * B's address space. This read must fault. */
        mov rax, 0x6000000000
        mov rax, [rax]

    1:
        mov eax, 3
        mov edi, 0xff
        int 0x80
        ud2

    2:
        .ascii "NOVA-ELF-B\n"
    nova_image_b_end:
"#
);

core::arch::global_asm!(
    r#"
    .section .text

    .global nova_image_c_start
    .global nova_image_c_end
    nova_image_c_start:
        /* The kernel image is supervisor-only. A user read must fault. */
        mov rax, 0xffffffff80000000
        mov rax, [rax]

        mov eax, 3
        mov edi, 0xff
        int 0x80
        ud2
    nova_image_c_end:
"#
);

core::arch::global_asm!(
    r#"
    .section .text

    .global nova_image_d_start
    .global nova_image_d_end
    nova_image_d_start:
        /* The code page is read-only. This write must fault. */
        mov rax, 0x6003000000
        mov qword ptr [rax], 0

        mov eax, 3
        mov edi, 0xff
        int 0x80
        ud2
    nova_image_d_end:
"#
);

core::arch::global_asm!(
    r#"
    .section .text

    .global nova_image_f_start
    .global nova_image_f_end
    nova_image_f_start:
        mov eax, 4
        int 0x80

        mov eax, 5
        lea rdi, [rip + 2f]
        mov esi, 11
        int 0x80
        cmp eax, 11
        jne 1f

        mov eax, 3
        mov edi, 7
        int 0x80

    1:
        mov eax, 3
        mov edi, 0xff
        int 0x80
        ud2

    2:
        .ascii "NOVA-ELF-F\n"
    nova_image_f_end:
"#
);

core::arch::global_asm!(
    r#"
    .section .text

    .global nova_image_g_start
    .global nova_image_g_end
    nova_image_g_start:
        ud2
    nova_image_g_end:
"#
);

core::arch::global_asm!(
    r#"
    .section .text

    .global nova_image_w_start
    .global nova_image_w_end
    nova_image_w_start:
        /* Program A's base is not mapped in W's address space. This write
         * must fault with the write and user bits set. */
        mov rax, 0x6000000000
        mov qword ptr [rax], 0

        mov eax, 3
        mov edi, 0xff
        int 0x80
        ud2
    nova_image_w_end:
"#
);

core::arch::global_asm!(
    r#"
    .section .text

    .global nova_image_v_start
    .global nova_image_v_end
    nova_image_v_start:
        /* Program B's base is not mapped in V's address space. This write
         * must fault with the write and user bits set. */
        mov rax, 0x6001000000
        mov qword ptr [rax], 0

        mov eax, 3
        mov edi, 0xff
        int 0x80
        ud2
    nova_image_v_end:
"#
);

core::arch::global_asm!(
    r#"
    .section .text

    .global nova_image_p_start
    .global nova_image_p_end
    nova_image_p_start:
        /* Set DF in ring 3 before a syscall that copies a user buffer. The
         * kernel syscall stub must clear DF before entering Rust. */
        std

        mov eax, 5
        lea rdi, [rip + 2f]
        mov esi, 17
        int 0x80
        cmp eax, 17
        jne 9f

        cld

        /* Loop over SYS_ADD long enough for timer preemption, check that
         * SYS_GETPID stays stable in a callee-saved register, then exit
         * with pid + 10. */
        mov eax, 4
        int 0x80
        test eax, eax
        jz 9f

        mov rbx, rax
        mov r12d, 500000

    1:
        mov eax, 1
        mov edi, 20
        mov esi, 22
        int 0x80
        cmp eax, 42
        jne 9f

        dec r12d
        jnz 1b

        mov eax, 4
        int 0x80
        cmp rax, rbx
        jne 9f

        mov eax, 3
        mov edi, ebx
        add edi, 10
        int 0x80

    9:
        cld
        mov eax, 3
        mov edi, 0xff
        int 0x80
        ud2

    2:
        .ascii "[USER] DF=1 test\n"
    nova_image_p_end:
"#
);

core::arch::global_asm!(
    r#"
    .section .text

    .global nova_image_h_start
    .global nova_image_h_end
    nova_image_h_start:
        /* Write a return byte on the writable stack, then execute it. The
         * stack is non-executable, so the instruction fetch must fault. */
        mov rax, 0x6004000000
        sub rax, 16
        mov byte ptr [rax], 0xc3
        call rax

        mov eax, 3
        mov edi, 0xff
        int 0x80
        ud2
    nova_image_h_end:
"#
);

unsafe extern "C" {
    static nova_image_a_start: u8;
    static nova_image_a_end: u8;
    static nova_image_b_start: u8;
    static nova_image_b_end: u8;
    static nova_image_c_start: u8;
    static nova_image_c_end: u8;
    static nova_image_d_start: u8;
    static nova_image_d_end: u8;
    static nova_image_f_start: u8;
    static nova_image_f_end: u8;
    static nova_image_g_start: u8;
    static nova_image_g_end: u8;
    static nova_image_h_start: u8;
    static nova_image_h_end: u8;
    static nova_image_p_start: u8;
    static nova_image_p_end: u8;
    static nova_image_w_start: u8;
    static nova_image_w_end: u8;
    static nova_image_v_start: u8;
    static nova_image_v_end: u8;
}

/// Writes one little-endian `u16`.
fn put_u16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

/// Writes one little-endian `u32`.
fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

/// Writes one little-endian `u64`.
fn put_u64(bytes: &mut [u8], offset: usize, value: u64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

/// Builds one static-linked `ET_EXEC` image with one read/execute segment.
fn build(
    destination: &mut Image,
    base: u64,
    code: &[u8],
    memory_size: u64,
) -> Result<(), &'static str> {
    if code.is_empty() || SEGMENT_OFFSET + code.len() > IMAGE_CAPACITY {
        return Err("the test program does not fit the image buffer");
    }

    if memory_size < code.len() as u64 {
        return Err("the test program memory size is too small");
    }

    destination.bytes.fill(0);

    destination.bytes[0..4].copy_from_slice(&[0x7f, b'E', b'L', b'F']);
    destination.bytes[4] = 2;
    destination.bytes[5] = 1;
    destination.bytes[6] = 1;

    put_u16(&mut destination.bytes, 16, 2);
    put_u16(&mut destination.bytes, 18, 62);
    put_u32(&mut destination.bytes, 20, 1);
    put_u64(&mut destination.bytes, 24, base);
    put_u64(&mut destination.bytes, 32, 64);
    put_u64(&mut destination.bytes, 40, 0);
    put_u32(&mut destination.bytes, 48, 0);
    put_u16(&mut destination.bytes, 52, 64);
    put_u16(&mut destination.bytes, 54, 56);
    put_u16(&mut destination.bytes, 56, 1);
    put_u16(&mut destination.bytes, 58, 0);
    put_u16(&mut destination.bytes, 60, 0);
    put_u16(&mut destination.bytes, 62, 0);

    put_u32(&mut destination.bytes, 64, 1);
    put_u32(&mut destination.bytes, 68, 5);
    put_u64(&mut destination.bytes, 72, SEGMENT_OFFSET as u64);
    put_u64(&mut destination.bytes, 80, base);
    put_u64(&mut destination.bytes, 88, base);
    put_u64(&mut destination.bytes, 96, code.len() as u64);
    put_u64(&mut destination.bytes, 104, memory_size);
    put_u64(&mut destination.bytes, 112, 0x1000);

    destination.bytes[SEGMENT_OFFSET..SEGMENT_OFFSET + code.len()].copy_from_slice(code);
    destination.length = SEGMENT_OFFSET + code.len();

    Ok(())
}

/// Returns the bytes of one machine-code blob.
fn code_range(start: *const u8, end: *const u8) -> &'static [u8] {
    let length = end as usize - start as usize;

    // Safety: both symbols come from the same linker-placed assembly block.
    unsafe { core::slice::from_raw_parts(start, length) }
}

/// Builds the deterministic test images.
pub fn prepare() -> Result<(), &'static str> {
    let a = code_range(
        ptr::addr_of!(nova_image_a_start),
        ptr::addr_of!(nova_image_a_end),
    );
    let b = code_range(
        ptr::addr_of!(nova_image_b_start),
        ptr::addr_of!(nova_image_b_end),
    );
    let c = code_range(
        ptr::addr_of!(nova_image_c_start),
        ptr::addr_of!(nova_image_c_end),
    );
    let d = code_range(
        ptr::addr_of!(nova_image_d_start),
        ptr::addr_of!(nova_image_d_end),
    );
    let f = code_range(
        ptr::addr_of!(nova_image_f_start),
        ptr::addr_of!(nova_image_f_end),
    );
    let g = code_range(
        ptr::addr_of!(nova_image_g_start),
        ptr::addr_of!(nova_image_g_end),
    );
    let h = code_range(
        ptr::addr_of!(nova_image_h_start),
        ptr::addr_of!(nova_image_h_end),
    );
    let p = code_range(
        ptr::addr_of!(nova_image_p_start),
        ptr::addr_of!(nova_image_p_end),
    );
    let w = code_range(
        ptr::addr_of!(nova_image_w_start),
        ptr::addr_of!(nova_image_w_end),
    );
    let v = code_range(
        ptr::addr_of!(nova_image_v_start),
        ptr::addr_of!(nova_image_v_end),
    );

    // Safety: this runs once on the single-core boot path.
    unsafe {
        build(
            &mut *ptr::addr_of_mut!(IMAGE_A),
            PROGRAM_A_BASE,
            a,
            a.len() as u64,
        )?;
        build(
            &mut *ptr::addr_of_mut!(IMAGE_B),
            PROGRAM_B_BASE,
            b,
            b.len() as u64,
        )?;
        build(
            &mut *ptr::addr_of_mut!(IMAGE_C),
            PROGRAM_C_BASE,
            c,
            c.len() as u64,
        )?;
        build(
            &mut *ptr::addr_of_mut!(IMAGE_D),
            PROGRAM_D_BASE,
            d,
            d.len() as u64,
        )?;
        build(
            &mut *ptr::addr_of_mut!(IMAGE_E),
            PROGRAM_E_BASE,
            a,
            PROGRAM_E_MEMORY_BYTES,
        )?;
        build(
            &mut *ptr::addr_of_mut!(IMAGE_F),
            PROGRAM_F_BASE,
            f,
            f.len() as u64,
        )?;
        build(
            &mut *ptr::addr_of_mut!(IMAGE_G),
            PROGRAM_G_BASE,
            g,
            g.len() as u64,
        )?;
        build(
            &mut *ptr::addr_of_mut!(IMAGE_H),
            PROGRAM_H_BASE,
            h,
            h.len() as u64,
        )?;
        build(
            &mut *ptr::addr_of_mut!(IMAGE_W),
            PROGRAM_W_BASE,
            w,
            w.len() as u64,
        )?;
        build(
            &mut *ptr::addr_of_mut!(IMAGE_V),
            PROGRAM_V_BASE,
            v,
            v.len() as u64,
        )?;
        build(
            &mut *ptr::addr_of_mut!(IMAGE_P),
            PROGRAM_P_BASE,
            p,
            p.len() as u64,
        )?;
        build(
            &mut *ptr::addr_of_mut!(IMAGE_Q),
            PROGRAM_Q_BASE,
            p,
            p.len() as u64,
        )?;
    }

    Ok(())
}

/// Returns one prepared image.
pub fn image(index: usize) -> Option<&'static [u8]> {
    match index {
        0 => Some(unsafe { &(&*ptr::addr_of!(IMAGE_A)).bytes[..IMAGE_A.length] }),
        1 => Some(unsafe { &(&*ptr::addr_of!(IMAGE_B)).bytes[..IMAGE_B.length] }),
        2 => Some(unsafe { &(&*ptr::addr_of!(IMAGE_C)).bytes[..IMAGE_C.length] }),
        3 => Some(unsafe { &(&*ptr::addr_of!(IMAGE_D)).bytes[..IMAGE_D.length] }),
        4 => Some(unsafe { &(&*ptr::addr_of!(IMAGE_E)).bytes[..IMAGE_E.length] }),
        5 => Some(unsafe { &(&*ptr::addr_of!(IMAGE_F)).bytes[..IMAGE_F.length] }),
        6 => Some(unsafe { &(&*ptr::addr_of!(IMAGE_G)).bytes[..IMAGE_G.length] }),
        7 => Some(unsafe { &(&*ptr::addr_of!(IMAGE_H)).bytes[..IMAGE_H.length] }),
        8 => Some(unsafe { &(&*ptr::addr_of!(IMAGE_W)).bytes[..IMAGE_W.length] }),
        9 => Some(unsafe { &(&*ptr::addr_of!(IMAGE_V)).bytes[..IMAGE_V.length] }),
        10 => Some(unsafe { &(&*ptr::addr_of!(IMAGE_P)).bytes[..IMAGE_P.length] }),
        11 => Some(unsafe { &(&*ptr::addr_of!(IMAGE_Q)).bytes[..IMAGE_Q.length] }),
        _ => None,
    }
}
