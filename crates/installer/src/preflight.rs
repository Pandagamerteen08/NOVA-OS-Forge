//! Installation preflight checks.

use crate::InstallError;

/// Minimum supported RAM in MiB.
pub const MIN_MEMORY_MIB: u64 = 512;
/// Recommended RAM in MiB.
pub const RECOMMENDED_MEMORY_MIB: u64 = 2048;

/// Basic CPU/firmware data used by preflight checks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CpuProfile {
    /// True for an x86-64 CPU.
    pub x86_64: bool,
    /// True for UEFI firmware.
    pub uefi: bool,
    /// True when SSE2 is available.
    pub sse2: bool,
    /// Reported logical processors.
    pub logical_cpus: u32,
}

/// Severity of one preflight check.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CheckSeverity {
    /// Failure blocks installation.
    Required,
    /// Failure warns the user but does not block.
    Optional,
}

/// Stable preflight check identifiers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CheckKind {
    Architecture,
    Firmware,
    Sse2,
    MemoryMinimum,
    MemoryRecommended,
    Storage,
    DiskSpace,
    Display,
    Keyboard,
}

impl CheckKind {
    /// Human-readable check name.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Architecture => "x86-64 CPU",
            Self::Firmware => "UEFI firmware",
            Self::Sse2 => "SSE2 support",
            Self::MemoryMinimum => "Minimum memory",
            Self::MemoryRecommended => "Recommended memory",
            Self::Storage => "Supported writable storage",
            Self::DiskSpace => "Free disk space",
            Self::Display => "Display",
            Self::Keyboard => "Keyboard input",
        }
    }

    /// Failure reason text.
    pub const fn failure_reason(self) -> &'static str {
        match self {
            Self::Architecture => "NOVA OS requires an x86-64 processor.",
            Self::Firmware => "NOVA OS requires UEFI firmware.",
            Self::Sse2 => "This processor does not report SSE2.",
            Self::MemoryMinimum => "At least 512 MiB of RAM is required.",
            Self::MemoryRecommended => "2 GiB or more RAM is recommended.",
            Self::Storage => "No validated writable storage controller was found.",
            Self::DiskSpace => "The selected disk does not have enough free space.",
            Self::Display => "A usable display framebuffer was not found.",
            Self::Keyboard => "A usable keyboard input device was not found.",
        }
    }

    /// Severity of a failure for this check.
    pub const fn severity(self) -> CheckSeverity {
        match self {
            Self::MemoryRecommended => CheckSeverity::Optional,
            _ => CheckSeverity::Required,
        }
    }
}

/// Result of one preflight check.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CheckResult {
    pub kind: CheckKind,
    pub passed: bool,
    pub severity: CheckSeverity,
    pub observed: u64,
    pub required: u64,
}

/// Inputs supplied by the device and storage services.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PreflightInput {
    pub cpu: CpuProfile,
    pub memory_mib: u64,
    pub disk_bytes: u64,
    pub required_disk_bytes: u64,
    pub supported_storage: bool,
    pub display_available: bool,
    pub keyboard_available: bool,
}

const CHECK_COUNT: usize = 9;

/// Bounded preflight report.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PreflightReport {
    checks: [CheckResult; CHECK_COUNT],
    len: usize,
}

impl PreflightReport {
    /// All performed checks.
    pub fn checks(&self) -> &[CheckResult] {
        &self.checks[..self.len]
    }

    /// Returns true when no required check failed.
    pub fn can_install(&self) -> bool {
        self.required_failures() == 0
    }

    /// Number of failed required checks.
    pub fn required_failures(&self) -> usize {
        self.checks()
            .iter()
            .filter(|c| !c.passed && c.severity == CheckSeverity::Required)
            .count()
    }

    /// Number of failed optional checks (warnings).
    pub fn warnings(&self) -> usize {
        self.checks()
            .iter()
            .filter(|c| !c.passed && c.severity == CheckSeverity::Optional)
            .count()
    }

    /// Finds one check result by kind.
    pub fn find(&self, kind: CheckKind) -> Option<&CheckResult> {
        self.checks().iter().find(|c| c.kind == kind)
    }

    /// Appends a failure explanation for each failed required check into a
    /// bounded caller buffer. Returns the number of bytes written.
    pub fn required_failures_text(&self, out: &mut [u8]) -> Result<usize, InstallError> {
        let mut written = 0usize;
        for check in self.checks() {
            if check.passed || check.severity != CheckSeverity::Required {
                continue;
            }
            let line = check.kind.failure_reason().as_bytes();
            let needed = line.len() + 1;
            if needed > out.len().saturating_sub(written) {
                return Err(InstallError::Capacity);
            }
            out[written..written + line.len()].copy_from_slice(line);
            written += line.len();
            out[written] = b'\n';
            written += 1;
        }
        Ok(written)
    }
}

fn push(
    checks: &mut [CheckResult; CHECK_COUNT],
    len: &mut usize,
    kind: CheckKind,
    passed: bool,
    observed: u64,
    required: u64,
) -> Result<(), InstallError> {
    if *len >= CHECK_COUNT {
        return Err(InstallError::Capacity);
    }
    checks[*len] = CheckResult {
        kind,
        passed,
        severity: kind.severity(),
        observed,
        required,
    };
    *len += 1;
    Ok(())
}

/// Evaluates all preflight checks. The function is total for every input.
pub fn evaluate_preflight(input: &PreflightInput) -> PreflightReport {
    let mut checks = [CheckResult {
        kind: CheckKind::Architecture,
        passed: false,
        severity: CheckSeverity::Required,
        observed: 0,
        required: 0,
    }; CHECK_COUNT];
    let mut len = 0usize;

    // Every push fits because CHECK_COUNT equals the number of checks below.
    let _ = push(
        &mut checks,
        &mut len,
        CheckKind::Architecture,
        input.cpu.x86_64,
        0,
        0,
    );
    let _ = push(
        &mut checks,
        &mut len,
        CheckKind::Firmware,
        input.cpu.uefi,
        0,
        0,
    );
    let _ = push(&mut checks, &mut len, CheckKind::Sse2, input.cpu.sse2, 0, 0);
    let _ = push(
        &mut checks,
        &mut len,
        CheckKind::MemoryMinimum,
        input.memory_mib >= MIN_MEMORY_MIB,
        input.memory_mib,
        MIN_MEMORY_MIB,
    );
    let _ = push(
        &mut checks,
        &mut len,
        CheckKind::MemoryRecommended,
        input.memory_mib >= RECOMMENDED_MEMORY_MIB,
        input.memory_mib,
        RECOMMENDED_MEMORY_MIB,
    );
    let _ = push(
        &mut checks,
        &mut len,
        CheckKind::Storage,
        input.supported_storage,
        0,
        0,
    );
    let _ = push(
        &mut checks,
        &mut len,
        CheckKind::DiskSpace,
        input.disk_bytes >= input.required_disk_bytes,
        input.disk_bytes,
        input.required_disk_bytes,
    );
    let _ = push(
        &mut checks,
        &mut len,
        CheckKind::Display,
        input.display_available,
        0,
        0,
    );
    let _ = push(
        &mut checks,
        &mut len,
        CheckKind::Keyboard,
        input.keyboard_available,
        0,
        0,
    );

    PreflightReport { checks, len }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn good_input() -> PreflightInput {
        PreflightInput {
            cpu: CpuProfile {
                x86_64: true,
                uefi: true,
                sse2: true,
                logical_cpus: 4,
            },
            memory_mib: 2048,
            disk_bytes: 32 * 1024 * 1024 * 1024,
            required_disk_bytes: 8 * 1024 * 1024 * 1024,
            supported_storage: true,
            display_available: true,
            keyboard_available: true,
        }
    }

    #[test]
    fn a_good_machine_can_install() {
        let report = evaluate_preflight(&good_input());
        assert!(report.can_install());
        assert_eq!(report.required_failures(), 0);
        assert_eq!(report.warnings(), 0);
        assert_eq!(report.checks().len(), 9);
    }

    #[test]
    fn minimum_memory_blocks_and_recommended_memory_warns() {
        let mut input = good_input();
        input.memory_mib = 1024;
        let report = evaluate_preflight(&input);
        assert!(report.can_install());
        assert_eq!(report.warnings(), 1);
        assert!(!report.find(CheckKind::MemoryRecommended).unwrap().passed);
        input.memory_mib = 511;
        let report = evaluate_preflight(&input);
        assert!(!report.can_install());
        assert_eq!(report.required_failures(), 1);
    }

    #[test]
    fn required_failures_block_install() {
        let mut input = good_input();
        input.cpu.x86_64 = false;
        input.cpu.uefi = false;
        input.cpu.sse2 = false;
        input.supported_storage = false;
        input.display_available = false;
        input.keyboard_available = false;
        input.disk_bytes = 1024;
        let report = evaluate_preflight(&input);
        assert!(!report.can_install());
        assert_eq!(report.required_failures(), 7);
        let mut buffer = [0u8; 512];
        let written = report.required_failures_text(&mut buffer).unwrap();
        assert!(written > 0);
        assert!(buffer[..written].starts_with(b"NOVA OS requires an x86-64"));
    }

    #[test]
    fn failure_text_rejects_small_buffer() {
        let mut input = good_input();
        input.cpu.x86_64 = false;
        let report = evaluate_preflight(&input);
        let mut small = [0u8; 4];
        assert_eq!(
            report.required_failures_text(&mut small),
            Err(InstallError::Capacity)
        );
    }
}
