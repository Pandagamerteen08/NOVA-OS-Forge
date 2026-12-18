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
pub const PROGRAM_E_BASE: u64 = 0x0000_0060_0100_0000;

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

/// Program R base, the spawned child test image.
pub const PROGRAM_R_BASE: u64 = 0x0000_0060_03c0_0000;

/// Program S base, the parent test image that embeds program R.
pub const PROGRAM_S_BASE: u64 = 0x0000_0060_03d0_0000;

/// Program T base, the parent image that exits with a Ready child.
pub const PROGRAM_T_BASE: u64 = 0x0000_0060_03e0_0000;

/// Program U base, the parent image that exits after an unwaited child exits.
pub const PROGRAM_U_BASE: u64 = 0x0000_0060_03f0_0000;

/// Program X base, the invalid live timer-frame stack pointer test image.
///
/// The image sets a non-canonical RSP and spins. The timer interrupt must
/// validate the live ring-3 frame before it is saved or restored. A corrupt
/// saved-slot frame on resume also needs kernel-side corruption and is not
/// reachable from ring 3 alone.
pub const PROGRAM_X_BASE: u64 = 0x0000_0060_03d8_0000;

/// Program Z base, the invalid saved-slot resume frame test image.
///
/// The image calls SYS_YIELD once. After the kernel saves its frame, the
/// kernel-side test hook corrupts the saved RIP before resume, so the resume
/// validation path must reject it as a contained fault.
pub const PROGRAM_Z_BASE: u64 = 0x0000_0060_03d9_0000;

/// Base of the blocking keyboard reader test image.
pub const PROGRAM_KB_READER_BASE: u64 = 0x0000_0060_03c1_0000;

/// Base of the yielding survivor test image.
pub const PROGRAM_KB_SURVIVOR_BASE: u64 = 0x0000_0060_03c2_0000;

/// Base of the parent that spawns a sleeping child and waits.
pub const PROGRAM_WAIT_PARENT_BASE: u64 = 0x0000_0060_03c3_0000;

/// Base of the parent that exits while a spawned child sleeps.
pub const PROGRAM_CLEANUP_PARENT_BASE: u64 = 0x0000_0060_03c4_0000;

/// Base of the child that sleeps during the cleanup test.
pub const PROGRAM_CLEANUP_SLEEPER_BASE: u64 = 0x0000_0060_03c5_0000;

/// Base of the parent that exits while a spawned child blocks on input.
pub const PROGRAM_CLEANUP_BLOCKED_PARENT_BASE: u64 = 0x0000_0060_03c6_0000;

/// Base of the child that blocks on keyboard input during cleanup.
pub const PROGRAM_CLEANUP_BLOCKED_CHILD_BASE: u64 = 0x0000_0060_03c7_0000;

/// Offset of the embedded child ELF inside the parent segment.
const SPAWN_PAYLOAD_OFFSET: u64 = 0x800;

/// Length passed to `SYS_SPAWN` by the parent program.
const SPAWN_PAYLOAD_BYTES: u64 = 0x2000;

/// Memory size of program E. It exceeds the documented MAX_USER_FRAMES
/// capacity (7,168 4 KiB frames = 28 MiB) even after the stack is added.
pub const PROGRAM_E_MEMORY_BYTES: u64 = 32 * 1024 * 1024;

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
static mut IMAGE_R: Image = Image::EMPTY;
static mut IMAGE_S: Image = Image::EMPTY;
static mut IMAGE_T: Image = Image::EMPTY;
static mut IMAGE_U: Image = Image::EMPTY;
static mut IMAGE_X: Image = Image::EMPTY;
static mut IMAGE_Y: Image = Image::EMPTY;
static mut IMAGE_Z: Image = Image::EMPTY;
static mut IMAGE_KB_READER: Image = Image::EMPTY;
static mut IMAGE_KB_SURVIVOR: Image = Image::EMPTY;
static mut IMAGE_WAIT_PARENT: Image = Image::EMPTY;
static mut IMAGE_CLEANUP_PARENT: Image = Image::EMPTY;
static mut IMAGE_CLEANUP_SLEEPER: Image = Image::EMPTY;
static mut IMAGE_CLEANUP_BLOCKED_PARENT: Image = Image::EMPTY;
static mut IMAGE_CLEANUP_BLOCKED_CHILD: Image = Image::EMPTY;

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

        /* Set RFLAGS.NT, then make a syscall. The kernel must clear NT before
         * returning with iretq or ring 0 would fault. */
        push 0x4000
        popfq

        mov eax, 4
        int 0x80
        test eax, eax
        jz 9f

        mov rbx, rax

        /* Give this task a PID-derived XMM0 value, x87 control word and MXCSR.
         * Both concurrent tasks run the same code, so a missing FXSAVE/FXRSTOR
         * lets the peer overwrite these values and fails the loop check. */
        mov rbp, rbx
        mov rcx, 0x1111111111111111
        imul rbp, rcx
        movq xmm0, rbp

        mov r13d, 0x037f
        test bl, 1
        jz 30f
        mov r13d, 0x077f
    30:
        mov word ptr [rsp - 8], r13w
        fldcw word ptr [rsp - 8]

        mov r14d, 0x1f80
        test bl, 1
        jz 31f
        mov r14d, 0x3f80
    31:
        mov dword ptr [rsp - 8], r14d
        ldmxcsr dword ptr [rsp - 8]

        mov r12d, 500000

    1:
        mov eax, 1
        mov edi, 20
        mov esi, 22
        int 0x80
        cmp eax, 42
        jne 9f

        /* Verify SSE, MXCSR and x87 control state survived every switch. */
        movq rax, xmm0
        cmp rax, rbp
        jne 9f
        stmxcsr dword ptr [rsp - 8]
        mov eax, dword ptr [rsp - 8]
        cmp eax, r14d
        jne 9f
        fnstcw word ptr [rsp - 8]
        movzx eax, word ptr [rsp - 8]
        cmp eax, r13d
        jne 9f

        dec r12d
        jnz 1b

        movq rax, xmm0
        cmp rax, rbp
        jne 9f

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

core::arch::global_asm!(
    r#"
    .section .text

    .global nova_image_r_start
    .global nova_image_r_end
    .global nova_image_r_expected_parent
    nova_image_r_start:
        /* Skip the 8-byte placeholder at offset 8 from the image start. The
         * parent copies this ELF to writable stack memory and patches the
         * placeholder at file offset 0x1008 with its own PID. */
        .byte 0xeb, 0x0e
        .byte 0, 0, 0, 0, 0, 0
    5:
    nova_image_r_expected_parent:
        .quad 0

        lea rbx, [rip + 5b]
        mov rbx, qword ptr [rbx]

        /* SYS_GETPPID must return exactly the parent PID passed in the ELF. */
        mov eax, 9
        int 0x80
        cmp rax, rbx
        jne 1f
        test rax, rax
        jz 1f

        /* A child cannot wait for its parent (ERROR_PERMISSION = -5). */
        mov eax, 8
        mov rdi, rbx
        int 0x80
        cmp rax, -5
        jne 1f

        /* Print the exact-PPID marker only after the comparison passed. */
        mov eax, 5
        lea rdi, [rip + 2f]
        mov esi, 18
        int 0x80
        cmp eax, 18
        jne 1f

        mov eax, 5
        lea rdi, [rip + 3f]
        mov esi, 19
        int 0x80
        cmp eax, 19
        jne 1f

        mov eax, 3
        mov edi, 42
        int 0x80

    1:
        mov eax, 3
        mov edi, 0xff
        int 0x80
        ud2

    2:
        .ascii "[USER] ppid exact\n"
    3:
        .ascii "[USER] spawn child\n"
    nova_image_r_end:
"#
);

core::arch::global_asm!(
    r#"
    .section .text

    .global nova_image_s_start
    .global nova_image_s_end
    nova_image_s_start:
        /* Save the parent PID and verify the root parent is zero. */
        mov eax, 4
        int 0x80
        mov r12, rax
        test rax, rax
        jz 1f

        mov eax, 9
        int 0x80
        test rax, rax
        jnz 1f

        /* Yield once; no peer is ready yet, so the task resumes itself. */
        mov eax, 6
        int 0x80
        test rax, rax
        jnz 1f

        /* Invalid wait targets must fail with ERROR_ARGUMENT (-3). */
        mov eax, 8
        xor edi, edi
        int 0x80
        cmp rax, -3
        jne 1f

        mov eax, 8
        mov rdi, r12
        int 0x80
        cmp rax, -3
        jne 1f

        mov eax, 8
        mov edi, 0x7fffffff
        int 0x80
        cmp rax, -3
        jne 1f

        /* Copy the embedded child ELF to the writable stack and patch the
         * expected-parent placeholder at file offset 0x1008. */
        mov r13, 0x6003d00800
        mov r14, 0x6003ffc000
        cld
        mov rdi, r14
        mov rsi, r13
        mov ecx, 0x2000
        rep movsb
        mov qword ptr [r14 + 0x1008], r12

        /* Spawn, wait and reap seven sequential children. Seven iterations
         * exceed the six remaining task slots and the two remaining process
         * slots, so any slot leak fails the next spawn or wait. */
        mov r15d, 7
    .Lspawn_loop:
        mov eax, 7
        mov rdi, r14
        mov esi, 0x2000
        int 0x80
        mov rbx, rax
        mov rdx, rax
        shr rdx, 63
        jnz 1f
        cmp rbx, r12
        jbe 1f

        mov eax, 8
        mov rdi, rbx
        int 0x80
        cmp rax, 42
        jne 1f

        /* The reaped child PID must no longer be waitable (ERROR_ARGUMENT). */
        mov eax, 8
        mov rdi, rbx
        int 0x80
        cmp rax, -3
        jne 1f

        dec r15d
        jnz .Lspawn_loop

        mov eax, 3
        mov edi, 77
        int 0x80

    1:
        mov eax, 3
        mov edi, 0xff
        int 0x80
        ud2
    nova_image_s_end:
"#
);

core::arch::global_asm!(
    r#"
    .section .text

    .global nova_image_y_start
    .global nova_image_y_end
    .global nova_image_y_expected_parent
    nova_image_y_start:
        /* Quiet child for the immediate-exit parent test. It validates the
         * exact parent PID but never prints the shared spawn markers, so a
         * timer preemption that runs it before the parent exits cannot change
         * the harness marker counts. */
        .byte 0xeb, 0x0e
        .byte 0, 0, 0, 0, 0, 0
    5:
    nova_image_y_expected_parent:
        .quad 0

        lea rbx, [rip + 5b]
        mov rbx, qword ptr [rbx]

        mov eax, 9
        int 0x80
        cmp rax, rbx
        jne 1f
        test rax, rax
        jz 1f

        mov eax, 3
        mov edi, 42
        int 0x80

    1:
        mov eax, 3
        mov edi, 0xff
        int 0x80
        ud2
    nova_image_y_end:
"#
);

core::arch::global_asm!(
    r#"
    .section .text

    .global nova_image_t_start
    .global nova_image_t_end
    nova_image_t_start:
        /* Spawn a quiet child and exit immediately without waiting or yielding,
         * so the parent-exit path must reap it whether it stayed Ready or was
         * timer-preempted and ran to completion first. */
        mov eax, 4
        int 0x80
        mov r12, rax
        test rax, rax
        jz 1f

        mov r13, 0x6003e00800
        mov r14, 0x6003ffc000
        cld
        mov rdi, r14
        mov rsi, r13
        mov ecx, 0x2000
        rep movsb
        mov qword ptr [r14 + 0x1008], r12

        mov eax, 7
        mov rdi, r14
        mov esi, 0x2000
        int 0x80
        mov rdx, rax
        shr rdx, 63
        jnz 1f
        mov rbx, rax
        cmp rbx, r12
        jbe 1f

        mov eax, 3
        mov edi, 88
        int 0x80

    1:
        mov eax, 3
        mov edi, 0xff
        int 0x80
        ud2
    nova_image_t_end:
"#
);

core::arch::global_asm!(
    r#"
    .section .text

    .global nova_image_u_start
    .global nova_image_u_end
    nova_image_u_start:
        /* Spawn a child, let it run to completion without waiting, then exit
         * so parent-exit cleanup reaps the finished but unwaited child. */
        mov eax, 4
        int 0x80
        mov r12, rax
        test rax, rax
        jz 1f

        mov r13, 0x6003f00800
        mov r14, 0x6003ffc000
        cld
        mov rdi, r14
        mov rsi, r13
        mov ecx, 0x2000
        rep movsb
        mov qword ptr [r14 + 0x1008], r12

        mov eax, 7
        mov rdi, r14
        mov esi, 0x2000
        int 0x80
        mov rdx, rax
        shr rdx, 63
        jnz 1f
        mov rbx, rax
        cmp rbx, r12
        jbe 1f

        mov eax, 6
        int 0x80
        test rax, rax
        jnz 1f

        mov eax, 3
        mov edi, 89
        int 0x80

    1:
        mov eax, 3
        mov edi, 0xff
        int 0x80
        ud2
    nova_image_u_end:
"#
);

core::arch::global_asm!(
    r#"
    .section .text

    .global nova_image_x_start
    .global nova_image_x_end
    nova_image_x_start:
        /* Load a non-canonical stack pointer without touching the stack and
         * spin until a timer interrupt validates the live ring-3 frame.
         * The kernel must terminate only this task and return to boot. This
         * covers timer-frame validation, not saved-slot resume validation. */
        mov rsp, 0x0000800000000000
    .Linvalid_frame_loop:
        pause
        jmp .Linvalid_frame_loop
    nova_image_x_end:
"#
);

core::arch::global_asm!(
    r#"
    .section .text

    .global nova_image_z_start
    .global nova_image_z_end
    nova_image_z_start:
        /* Yield so the kernel saves a valid ring-3 frame in the task slot.
         * The kernel-side test hook corrupts that saved frame before resume.
         * The task must never resume through the invalid frame; the kernel
         * must contain a fault, return to boot and reclaim the task. */
        mov eax, 6
        int 0x80
        test rax, rax
        jnz 1f
        mov eax, 3
        mov edi, 0
        int 0x80
    1:
        ud2
    nova_image_z_end:
"#
);

core::arch::global_asm!(
    r#"
    .section .text

    .global nova_image_kb_reader_start
    .global nova_image_kb_reader_end
    nova_image_kb_reader_start:
        /* Read one 8-byte keyboard record into a stack buffer. Exit 10 for
         * SYS_KEY_READ success, 11 for ERROR_FAULT, 12 for ERROR_PERMISSION. */
        sub rsp, 16
        mov eax, 12
        mov rdi, rsp
        mov esi, 8
        int 0x80
        add rsp, 16
        cmp rax, 8
        je 2f
        cmp rax, -2
        je 3f
        cmp rax, -5
        je 4f
        mov eax, 3
        mov edi, 19
        int 0x80
        ud2
    2:
        mov edi, 10
        jmp 9f
    3:
        mov edi, 11
        jmp 9f
    4:
        mov edi, 12
    9:
        mov eax, 3
        int 0x80
        ud2
    nova_image_kb_reader_end:
"#
);

core::arch::global_asm!(
    r#"
    .section .text

    .global nova_image_kb_survivor_start
    .global nova_image_kb_survivor_end
    nova_image_kb_survivor_start:
        mov r12d, 64
    1:
        mov eax, 6
        int 0x80
        test rax, rax
        jnz 2f
        dec r12d
        jnz 1b
        mov eax, 3
        xor edi, edi
        int 0x80
        ud2
    2:
        mov eax, 3
        mov edi, 1
        int 0x80
        ud2
    nova_image_kb_survivor_end:
"#
);

core::arch::global_asm!(
    r#"
    .section .text

    .global nova_image_wait_parent_start
    .global nova_image_wait_parent_end
    nova_image_wait_parent_start:
        mov eax, 4
        int 0x80
        mov r12, rax
        test rax, rax
        jz 1f

        /* Copy the embedded sleeping child ELF to the stack and spawn it. */
        mov r13, 0x6003c30800
        mov r14, 0x6003ffc000
        cld
        mov rdi, r14
        mov rsi, r13
        mov ecx, 0x2000
        rep movsb

        mov eax, 7
        mov rdi, r14
        mov esi, 0x2000
        int 0x80
        mov rdx, rax
        shr rdx, 63
        jnz 1f
        cmp rax, r12
        jbe 1f
        mov rbx, rax

        mov eax, 8
        mov rdi, rbx
        int 0x80
        test rax, rax
        jnz 1f

        mov eax, 3
        xor edi, edi
        int 0x80
    1:
        mov eax, 3
        mov edi, 0xff
        int 0x80
        ud2
    nova_image_wait_parent_end:
"#
);

core::arch::global_asm!(
    r#"
    .section .text

    .global nova_image_cleanup_sleeper_start
    .global nova_image_cleanup_sleeper_end
    nova_image_cleanup_sleeper_start:
        /* Yield once; the kernel test hook parks this task in Sleeping while
         * the parent exits. Cleanup must cancel the wait and remove the slot
         * before a timer expiry or slot reuse could resume this frame. */
        mov eax, 6
        int 0x80
        ud2
    nova_image_cleanup_sleeper_end:
"#
);

core::arch::global_asm!(
    r#"
    .section .text

    .global nova_image_cleanup_parent_start
    .global nova_image_cleanup_parent_end
    nova_image_cleanup_parent_start:
        mov eax, 4
        int 0x80
        mov r12, rax
        test rax, rax
        jz 1f

        mov r13, 0x6003c40800
        mov r14, 0x6003ffc000
        cld
        mov rdi, r14
        mov rsi, r13
        mov ecx, 0x2000
        rep movsb

        mov eax, 7
        mov rdi, r14
        mov esi, 0x2000
        int 0x80
        test rax, rax
        js 1f
        cmp rax, r12
        jbe 1f

        /* Let the survivor and spawned child run. The child parks in Sleeping
         * before this task resumes and exits, so cleanup sees a waiting
         * descendant and must cancel its wait before releasing the slot. */
        mov eax, 6
        int 0x80
        test rax, rax
        jnz 1f

        mov eax, 3
        mov edi, 90
        int 0x80

    1:
        mov eax, 3
        mov edi, 0xff
        int 0x80
        ud2
    nova_image_cleanup_parent_end:
"#
);

core::arch::global_asm!(
    r#"
    .section .text

    .global nova_image_cleanup_blocked_child_start
    .global nova_image_cleanup_blocked_child_end
    nova_image_cleanup_blocked_child_start:
        /* Block in SYS_KEY_READ with an empty owned queue. The parent exits
         * while this task is Blocked; cleanup must cancel the wait and remove
         * the slot before any stale wake could resume this frame. */
        sub rsp, 16
        mov eax, 12
        mov rdi, rsp
        mov esi, 8
        int 0x80
        ud2
    nova_image_cleanup_blocked_child_end:
"#
);

core::arch::global_asm!(
    r#"
    .section .text

    .global nova_image_cleanup_blocked_parent_start
    .global nova_image_cleanup_blocked_parent_end
    nova_image_cleanup_blocked_parent_start:
        mov eax, 4
        int 0x80
        mov r12, rax
        test rax, rax
        jz 1f

        mov r13, 0x6003c60800
        mov r14, 0x6003ffc000
        cld
        mov rdi, r14
        mov rsi, r13
        mov ecx, 0x2000
        rep movsb

        mov eax, 7
        mov rdi, r14
        mov esi, 0x2000
        int 0x80
        test rax, rax
        js 1f
        cmp rax, r12
        jbe 1f

        /* Let the spawned child run and block in SYS_KEY_READ before this
         * task resumes and exits, so cleanup sees a Blocked descendant and
         * must cancel its wait before releasing the slot. */
        mov eax, 6
        int 0x80
        test rax, rax
        jnz 1f

        mov eax, 3
        mov edi, 91
        int 0x80

    1:
        mov eax, 3
        mov edi, 0xff
        int 0x80
        ud2
    nova_image_cleanup_blocked_parent_end:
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
    static nova_image_r_start: u8;
    static nova_image_r_end: u8;
    static nova_image_r_expected_parent: u8;
    static nova_image_s_start: u8;
    static nova_image_s_end: u8;
    static nova_image_t_start: u8;
    static nova_image_t_end: u8;
    static nova_image_u_start: u8;
    static nova_image_u_end: u8;
    static nova_image_x_start: u8;
    static nova_image_x_end: u8;
    static nova_image_z_start: u8;
    static nova_image_z_end: u8;
    static nova_image_kb_reader_start: u8;
    static nova_image_kb_reader_end: u8;
    static nova_image_kb_survivor_start: u8;
    static nova_image_kb_survivor_end: u8;
    static nova_image_wait_parent_start: u8;
    static nova_image_wait_parent_end: u8;
    static nova_image_cleanup_parent_start: u8;
    static nova_image_cleanup_parent_end: u8;
    static nova_image_cleanup_sleeper_start: u8;
    static nova_image_cleanup_sleeper_end: u8;
    static nova_image_cleanup_blocked_parent_start: u8;
    static nova_image_cleanup_blocked_parent_end: u8;
    static nova_image_cleanup_blocked_child_start: u8;
    static nova_image_cleanup_blocked_child_end: u8;
    static nova_image_y_start: u8;
    static nova_image_y_end: u8;
    static nova_image_y_expected_parent: u8;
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

/// Embeds a tail blob into one already-built read/execute image.
fn build_with_tail(
    destination: &mut Image,
    base: u64,
    code: &[u8],
    tail_offset: u64,
    tail: &[u8],
    memory_size: u64,
) -> Result<(), &'static str> {
    if tail_offset < code.len() as u64 {
        return Err("the embedded tail overlaps the parent code");
    }

    let tail_end = tail_offset
        .checked_add(tail.len() as u64)
        .ok_or("the embedded tail length overflows")?;

    if tail_end > memory_size || memory_size > IMAGE_CAPACITY as u64 {
        return Err("the embedded tail does not fit the parent image");
    }

    build(destination, base, code, memory_size)?;

    let offset = SEGMENT_OFFSET + tail_offset as usize;
    destination.bytes[offset..offset + tail.len()].copy_from_slice(tail);
    let file_size = (code.len() as u64).max(tail_end);
    put_u64(&mut destination.bytes, 96, file_size);
    destination.length = SEGMENT_OFFSET + file_size as usize;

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
    let r = code_range(
        ptr::addr_of!(nova_image_r_start),
        ptr::addr_of!(nova_image_r_end),
    );
    let s = code_range(
        ptr::addr_of!(nova_image_s_start),
        ptr::addr_of!(nova_image_s_end),
    );
    let t = code_range(
        ptr::addr_of!(nova_image_t_start),
        ptr::addr_of!(nova_image_t_end),
    );
    let u = code_range(
        ptr::addr_of!(nova_image_u_start),
        ptr::addr_of!(nova_image_u_end),
    );
    let x = code_range(
        ptr::addr_of!(nova_image_x_start),
        ptr::addr_of!(nova_image_x_end),
    );
    let y = code_range(
        ptr::addr_of!(nova_image_y_start),
        ptr::addr_of!(nova_image_y_end),
    );
    let z = code_range(
        ptr::addr_of!(nova_image_z_start),
        ptr::addr_of!(nova_image_z_end),
    );
    let kb_reader = code_range(
        ptr::addr_of!(nova_image_kb_reader_start),
        ptr::addr_of!(nova_image_kb_reader_end),
    );
    let kb_survivor = code_range(
        ptr::addr_of!(nova_image_kb_survivor_start),
        ptr::addr_of!(nova_image_kb_survivor_end),
    );
    let wait_parent = code_range(
        ptr::addr_of!(nova_image_wait_parent_start),
        ptr::addr_of!(nova_image_wait_parent_end),
    );
    let cleanup_parent = code_range(
        ptr::addr_of!(nova_image_cleanup_parent_start),
        ptr::addr_of!(nova_image_cleanup_parent_end),
    );
    let cleanup_sleeper = code_range(
        ptr::addr_of!(nova_image_cleanup_sleeper_start),
        ptr::addr_of!(nova_image_cleanup_sleeper_end),
    );
    let cleanup_blocked_parent = code_range(
        ptr::addr_of!(nova_image_cleanup_blocked_parent_start),
        ptr::addr_of!(nova_image_cleanup_blocked_parent_end),
    );
    let cleanup_blocked_child = code_range(
        ptr::addr_of!(nova_image_cleanup_blocked_child_start),
        ptr::addr_of!(nova_image_cleanup_blocked_child_end),
    );

    let expected_offset = ptr::addr_of!(nova_image_r_expected_parent) as usize
        - ptr::addr_of!(nova_image_r_start) as usize;
    let quiet_expected_offset = ptr::addr_of!(nova_image_y_expected_parent) as usize
        - ptr::addr_of!(nova_image_y_start) as usize;

    if expected_offset != 8 || quiet_expected_offset != 8 {
        return Err("the spawned-child parent placeholder moved");
    }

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
        build(
            &mut *ptr::addr_of_mut!(IMAGE_R),
            PROGRAM_R_BASE,
            r,
            r.len() as u64,
        )?;
        build(
            &mut *ptr::addr_of_mut!(IMAGE_Y),
            PROGRAM_R_BASE,
            y,
            y.len() as u64,
        )?;

        let child = &*ptr::addr_of!(IMAGE_R);
        let child_length = child.length;
        let child_bytes = &child.bytes[..child_length];
        let quiet_child = &*ptr::addr_of!(IMAGE_Y);
        let quiet_child_length = quiet_child.length;
        let quiet_child_bytes = &quiet_child.bytes[..quiet_child_length];

        build_with_tail(
            &mut *ptr::addr_of_mut!(IMAGE_S),
            PROGRAM_S_BASE,
            s,
            SPAWN_PAYLOAD_OFFSET,
            child_bytes,
            SPAWN_PAYLOAD_OFFSET + SPAWN_PAYLOAD_BYTES,
        )?;
        build_with_tail(
            &mut *ptr::addr_of_mut!(IMAGE_T),
            PROGRAM_T_BASE,
            t,
            SPAWN_PAYLOAD_OFFSET,
            quiet_child_bytes,
            SPAWN_PAYLOAD_OFFSET + SPAWN_PAYLOAD_BYTES,
        )?;
        build_with_tail(
            &mut *ptr::addr_of_mut!(IMAGE_U),
            PROGRAM_U_BASE,
            u,
            SPAWN_PAYLOAD_OFFSET,
            child_bytes,
            SPAWN_PAYLOAD_OFFSET + SPAWN_PAYLOAD_BYTES,
        )?;
        build(
            &mut *ptr::addr_of_mut!(IMAGE_X),
            PROGRAM_X_BASE,
            x,
            x.len() as u64,
        )?;
        build(
            &mut *ptr::addr_of_mut!(IMAGE_Z),
            PROGRAM_Z_BASE,
            z,
            z.len() as u64,
        )?;
        build(
            &mut *ptr::addr_of_mut!(IMAGE_KB_READER),
            PROGRAM_KB_READER_BASE,
            kb_reader,
            kb_reader.len() as u64,
        )?;
        build(
            &mut *ptr::addr_of_mut!(IMAGE_KB_SURVIVOR),
            PROGRAM_KB_SURVIVOR_BASE,
            kb_survivor,
            kb_survivor.len() as u64,
        )?;

        let sleeper = &*ptr::addr_of!(IMAGE_Z);
        let sleeper_length = sleeper.length;
        let sleeper_bytes = &sleeper.bytes[..sleeper_length];

        build_with_tail(
            &mut *ptr::addr_of_mut!(IMAGE_WAIT_PARENT),
            PROGRAM_WAIT_PARENT_BASE,
            wait_parent,
            SPAWN_PAYLOAD_OFFSET,
            sleeper_bytes,
            SPAWN_PAYLOAD_OFFSET + SPAWN_PAYLOAD_BYTES,
        )?;

        build(
            &mut *ptr::addr_of_mut!(IMAGE_CLEANUP_SLEEPER),
            PROGRAM_CLEANUP_SLEEPER_BASE,
            cleanup_sleeper,
            cleanup_sleeper.len() as u64,
        )?;

        let cleanup_sleeper_image = &*ptr::addr_of!(IMAGE_CLEANUP_SLEEPER);
        let cleanup_sleeper_length = cleanup_sleeper_image.length;
        let cleanup_sleeper_bytes = &cleanup_sleeper_image.bytes[..cleanup_sleeper_length];

        build_with_tail(
            &mut *ptr::addr_of_mut!(IMAGE_CLEANUP_PARENT),
            PROGRAM_CLEANUP_PARENT_BASE,
            cleanup_parent,
            SPAWN_PAYLOAD_OFFSET,
            cleanup_sleeper_bytes,
            SPAWN_PAYLOAD_OFFSET + SPAWN_PAYLOAD_BYTES,
        )?;

        build(
            &mut *ptr::addr_of_mut!(IMAGE_CLEANUP_BLOCKED_CHILD),
            PROGRAM_CLEANUP_BLOCKED_CHILD_BASE,
            cleanup_blocked_child,
            cleanup_blocked_child.len() as u64,
        )?;

        let cleanup_blocked_child_image = &*ptr::addr_of!(IMAGE_CLEANUP_BLOCKED_CHILD);
        let cleanup_blocked_child_length = cleanup_blocked_child_image.length;
        let cleanup_blocked_child_bytes =
            &cleanup_blocked_child_image.bytes[..cleanup_blocked_child_length];

        build_with_tail(
            &mut *ptr::addr_of_mut!(IMAGE_CLEANUP_BLOCKED_PARENT),
            PROGRAM_CLEANUP_BLOCKED_PARENT_BASE,
            cleanup_blocked_parent,
            SPAWN_PAYLOAD_OFFSET,
            cleanup_blocked_child_bytes,
            SPAWN_PAYLOAD_OFFSET + SPAWN_PAYLOAD_BYTES,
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
        12 => Some(unsafe { &(&*ptr::addr_of!(IMAGE_R)).bytes[..IMAGE_R.length] }),
        13 => Some(unsafe { &(&*ptr::addr_of!(IMAGE_S)).bytes[..IMAGE_S.length] }),
        14 => Some(unsafe { &(&*ptr::addr_of!(IMAGE_T)).bytes[..IMAGE_T.length] }),
        15 => Some(unsafe { &(&*ptr::addr_of!(IMAGE_U)).bytes[..IMAGE_U.length] }),
        16 => Some(unsafe { &(&*ptr::addr_of!(IMAGE_X)).bytes[..IMAGE_X.length] }),
        17 => Some(unsafe { &(&*ptr::addr_of!(IMAGE_Y)).bytes[..IMAGE_Y.length] }),
        18 => Some(unsafe { &(&*ptr::addr_of!(IMAGE_Z)).bytes[..IMAGE_Z.length] }),
        19 => Some(unsafe { &(&*ptr::addr_of!(IMAGE_Z)).bytes[..IMAGE_Z.length] }),
        20 => Some(unsafe { &(&*ptr::addr_of!(IMAGE_KB_READER)).bytes[..IMAGE_KB_READER.length] }),
        21 => {
            Some(unsafe { &(&*ptr::addr_of!(IMAGE_KB_SURVIVOR)).bytes[..IMAGE_KB_SURVIVOR.length] })
        }
        22 => {
            Some(unsafe { &(&*ptr::addr_of!(IMAGE_WAIT_PARENT)).bytes[..IMAGE_WAIT_PARENT.length] })
        }
        23 => Some(unsafe {
            &(&*ptr::addr_of!(IMAGE_CLEANUP_PARENT)).bytes[..IMAGE_CLEANUP_PARENT.length]
        }),
        24 => Some(unsafe {
            &(&*ptr::addr_of!(IMAGE_CLEANUP_BLOCKED_PARENT)).bytes
                [..IMAGE_CLEANUP_BLOCKED_PARENT.length]
        }),
        _ => None,
    }
}
