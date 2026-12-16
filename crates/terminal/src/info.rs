//! Read-only system-information snapshots consumed by Terminal commands.
//!
//! The Terminal core is `no_std`, allocation-free and has no OS access. The
//! user-space binary fills these fixed-size, `Copy` values from bounded
//! read-only syscalls before a command is submitted. A snapshot that was not
//! collected, or whose syscall failed, stays unavailable so commands can
//! distinguish unavailable data from a real zero.

/// Maximum number of process records in one snapshot.
///
/// This matches the kernel process table capacity and the bounded syscall
/// snapshot record.
pub const MAX_PROCESS_ENTRIES: usize = 4;

/// Returns a NUL-terminated or NUL-padded fixed field as text.
///
/// Kernel identity fields are ASCII and zero padded. Invalid UTF-8 yields an
/// empty string instead of panicking or allocating.
pub fn field_text(bytes: &[u8]) -> &str {
    let end = bytes
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(bytes.len());
    core::str::from_utf8(&bytes[..end]).unwrap_or("")
}

/// System identity and platform information reported by the kernel.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SystemData {
    /// True when the kernel returned a valid system record.
    pub available: bool,
    /// Syscall ABI version reported by the kernel.
    pub abi_version: u32,
    /// Fixed, zero-padded kernel name.
    pub kernel_name: [u8; 32],
    /// Fixed, zero-padded OS release string.
    pub os_release: [u8; 16],
    /// Fixed, zero-padded kernel package version string.
    pub kernel_version: [u8; 16],
    /// Fixed, zero-padded architecture name.
    pub architecture: [u8; 16],
    /// Fixed, zero-padded development stage.
    pub stage: [u8; 32],
    /// Fixed, zero-padded bootloader name.
    pub bootloader: [u8; 16],
    /// Fixed, zero-padded firmware name.
    pub firmware: [u8; 16],
}

impl SystemData {
    /// Placeholder for unavailable system information.
    pub const UNAVAILABLE: Self = Self {
        available: false,
        abi_version: 0,
        kernel_name: [0; 32],
        os_release: [0; 16],
        kernel_version: [0; 16],
        architecture: [0; 16],
        stage: [0; 32],
        bootloader: [0; 16],
        firmware: [0; 16],
    };
}

/// Aggregate physical-memory and kernel-heap statistics.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MemoryData {
    /// True when the kernel returned a valid memory record.
    pub available: bool,
    /// True when frame-allocation statistics are present.
    pub frames_available: bool,
    /// True when kernel-heap statistics are present.
    pub heap_available: bool,
    /// Total managed physical frames.
    pub total_frames: u64,
    /// Currently allocated physical frames.
    pub allocated_frames: u64,
    /// Currently available physical frames.
    pub available_frames: u64,
    /// Number of usable physical-memory regions.
    pub region_count: u64,
    /// Bytes per physical frame.
    pub page_size_bytes: u64,
    /// Total managed physical bytes.
    pub total_bytes: u64,
    /// Allocated physical bytes.
    pub allocated_bytes: u64,
    /// Available physical bytes.
    pub available_bytes: u64,
    /// Kernel-heap window size in bytes.
    pub heap_total_bytes: u64,
    /// Kernel-heap bytes in use.
    pub heap_used_bytes: u64,
    /// Kernel-heap free bytes.
    pub heap_free_bytes: u64,
}

impl MemoryData {
    /// Placeholder for unavailable memory information.
    pub const UNAVAILABLE: Self = Self {
        available: false,
        frames_available: false,
        heap_available: false,
        total_frames: 0,
        allocated_frames: 0,
        available_frames: 0,
        region_count: 0,
        page_size_bytes: 0,
        total_bytes: 0,
        allocated_bytes: 0,
        available_bytes: 0,
        heap_total_bytes: 0,
        heap_used_bytes: 0,
        heap_free_bytes: 0,
    };
}

/// One process record from the bounded process snapshot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProcessData {
    /// Stable kernel state code (0 empty through 5 faulted).
    pub state: u32,
    /// Scheduler task identifier, or zero when none is attached.
    pub task_id: u32,
    /// Process identifier.
    pub pid: u64,
    /// Parent process identifier, or zero for a root process.
    pub parent_pid: u64,
    /// Exit code for an exited or faulted process.
    pub exit_code: u64,
    /// Fault vector for a faulted process.
    pub fault_vector: u64,
}

impl ProcessData {
    /// Empty process entry used for unused snapshot slots.
    pub const EMPTY: Self = Self {
        state: 0,
        task_id: 0,
        pid: 0,
        parent_pid: 0,
        exit_code: 0,
        fault_vector: 0,
    };
}

/// Bounded process-list snapshot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProcessListData {
    /// True when the kernel returned a valid process snapshot.
    pub available: bool,
    /// Number of live records in `entries`.
    pub count: usize,
    /// Fixed process entries; slots at or after `count` are empty.
    pub entries: [ProcessData; MAX_PROCESS_ENTRIES],
}

impl ProcessListData {
    /// Placeholder for unavailable process information.
    pub const UNAVAILABLE: Self = Self {
        available: false,
        count: 0,
        entries: [ProcessData::EMPTY; MAX_PROCESS_ENTRIES],
    };
}

/// Elapsed system uptime reported by a monotonic kernel time source.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UptimeData {
    /// True when the kernel calibrated and read a reliable time source.
    pub available: bool,
    /// Whole elapsed seconds.
    pub seconds: u64,
    /// Subsecond milliseconds in the range 0 through 999.
    pub subsecond_millis: u32,
    /// Measured timestamp-counter frequency in hertz.
    pub tsc_hz: u64,
}

impl UptimeData {
    /// Placeholder for unavailable uptime information.
    pub const UNAVAILABLE: Self = Self {
        available: false,
        seconds: 0,
        subsecond_millis: 0,
        tsc_hz: 0,
    };
}

/// Complete read-only snapshot passed to Terminal command handlers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TerminalInfo {
    /// System identity and platform data.
    pub system: SystemData,
    /// Memory and heap data.
    pub memory: MemoryData,
    /// Process snapshot.
    pub processes: ProcessListData,
    /// Elapsed uptime data.
    pub uptime: UptimeData,
}

impl TerminalInfo {
    /// Placeholder where every section is unavailable.
    pub const UNAVAILABLE: Self = Self {
        system: SystemData::UNAVAILABLE,
        memory: MemoryData::UNAVAILABLE,
        processes: ProcessListData::UNAVAILABLE,
        uptime: UptimeData::UNAVAILABLE,
    };
}

/// Static unavailable snapshot for host-only command contexts.
pub static UNAVAILABLE_INFO: TerminalInfo = TerminalInfo::UNAVAILABLE;
