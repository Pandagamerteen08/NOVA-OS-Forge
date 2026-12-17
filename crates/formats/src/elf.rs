//! Strict ELF64 validation for `.nexe` executables and `.nlib` static payloads.

use crate::FormatError;

/// Maximum number of program headers accepted in one executable.
pub const MAX_PHDRS: usize = 64;
/// Maximum number of section headers inspected.
pub const MAX_SHDRS: usize = 128;

/// Bounded ELF information returned after validation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ElfInfo {
    /// Entry virtual address.
    pub entry: u64,
    /// Number of loadable segments.
    pub load_segments: u16,
    /// Lowest loadable virtual address.
    pub min_vaddr: u64,
    /// End of the highest loadable virtual address (exclusive).
    pub max_vaddr: u64,
}

fn read_u16(data: &[u8], offset: usize) -> Result<u16, FormatError> {
    let end = offset.checked_add(2).ok_or(FormatError::Bounds)?;
    let bytes = data.get(offset..end).ok_or(FormatError::Bounds)?;
    Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn read_u32(data: &[u8], offset: usize) -> Result<u32, FormatError> {
    let end = offset.checked_add(4).ok_or(FormatError::Bounds)?;
    let bytes = data.get(offset..end).ok_or(FormatError::Bounds)?;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn read_u64(data: &[u8], offset: usize) -> Result<u64, FormatError> {
    let end = offset.checked_add(8).ok_or(FormatError::Bounds)?;
    let bytes = data.get(offset..end).ok_or(FormatError::Bounds)?;
    Ok(u64::from_le_bytes([
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
    ]))
}

fn check_elf_ident(data: &[u8]) -> Result<(), FormatError> {
    if data.len() < 64 {
        return Err(FormatError::InvalidElf);
    }
    if &data[0..4] != b"\x7fELF" {
        return Err(FormatError::InvalidElf);
    }
    if data[4] != 2 || data[5] != 1 || data[6] != 1 {
        return Err(FormatError::InvalidElf);
    }
    Ok(())
}

/// Validates a static, non-relocating `.nexe` ELF64 x86-64 payload.
pub fn validate_nexe_elf(payload: &[u8]) -> Result<ElfInfo, FormatError> {
    check_elf_ident(payload)?;
    let elf_type = read_u16(payload, 16)?;
    let machine = read_u16(payload, 18)?;
    let version = read_u32(payload, 20)?;
    let entry = read_u64(payload, 24)?;
    let phoff = read_u64(payload, 32)?;
    let shoff = read_u64(payload, 40)?;
    let phentsize = read_u16(payload, 54)?;
    let phnum = read_u16(payload, 56)?;
    let shentsize = read_u16(payload, 58)?;
    let shnum = read_u16(payload, 60)?;

    if elf_type != 2 || machine != 62 || version != 1 {
        return Err(FormatError::InvalidElf);
    }
    if entry == 0 || phnum == 0 || usize::from(phnum) > MAX_PHDRS || phentsize != 56 {
        return Err(FormatError::InvalidElf);
    }
    let ph_table_size = u64::from(phnum)
        .checked_mul(u64::from(phentsize))
        .ok_or(FormatError::Bounds)?;
    let ph_end = phoff
        .checked_add(ph_table_size)
        .ok_or(FormatError::Bounds)?;
    if ph_end > payload.len() as u64 {
        return Err(FormatError::Bounds);
    }

    let mut load_segments = 0u16;
    let mut executable_contains_entry = false;
    let mut min_vaddr = u64::MAX;
    let mut max_vaddr = 0u64;

    for index in 0..usize::from(phnum) {
        let base = usize::try_from(
            phoff
                .checked_add(
                    u64::try_from(index)
                        .map_err(|_| FormatError::Bounds)?
                        .checked_mul(u64::from(phentsize))
                        .ok_or(FormatError::Bounds)?,
                )
                .ok_or(FormatError::Bounds)?,
        )
        .map_err(|_| FormatError::Bounds)?;
        let p_type = read_u32(payload, base)?;
        let p_flags = read_u32(payload, base + 4)?;
        let p_offset = read_u64(payload, base + 8)?;
        let p_vaddr = read_u64(payload, base + 16)?;
        let p_filesz = read_u64(payload, base + 32)?;
        let p_memsz = read_u64(payload, base + 40)?;
        let p_align = read_u64(payload, base + 48)?;

        // PT_DYNAMIC and PT_INTERP are never allowed in a static NOVA image.
        if matches!(p_type, 2 | 3) {
            return Err(FormatError::ForbiddenElf);
        }
        if p_type != 1 {
            continue;
        }
        load_segments = load_segments.checked_add(1).ok_or(FormatError::TooLarge)?;
        if p_filesz > p_memsz {
            return Err(FormatError::InvalidElf);
        }
        let segment_end = p_offset.checked_add(p_filesz).ok_or(FormatError::Bounds)?;
        if segment_end > payload.len() as u64 {
            return Err(FormatError::Bounds);
        }
        let vaddr_end = p_vaddr.checked_add(p_memsz).ok_or(FormatError::Bounds)?;
        if p_vaddr < 0x1000 || vaddr_end <= p_vaddr && p_memsz != 0 {
            return Err(FormatError::InvalidElf);
        }
        if p_align > 1 && !p_align.is_power_of_two() {
            return Err(FormatError::InvalidElf);
        }
        let writable = p_flags & 2 != 0;
        let executable = p_flags & 1 != 0;
        if writable && executable {
            return Err(FormatError::ForbiddenElf);
        }
        if p_flags & !7 != 0 {
            return Err(FormatError::InvalidElf);
        }
        if executable && entry >= p_vaddr && entry < vaddr_end {
            executable_contains_entry = true;
        }
        if p_memsz > 0 {
            if p_vaddr < min_vaddr {
                min_vaddr = p_vaddr;
            }
            if vaddr_end > max_vaddr {
                max_vaddr = vaddr_end;
            }
        }
    }
    if load_segments == 0 || !executable_contains_entry {
        return Err(FormatError::InvalidElf);
    }

    // Reject relocation and dynamic section records when section headers are
    // present. A missing section table is acceptable for stripped static ELF.
    if shnum != 0 {
        if usize::from(shnum) > MAX_SHDRS || shentsize != 64 || shoff == 0 {
            return Err(FormatError::InvalidElf);
        }
        let sh_table_size = u64::from(shnum)
            .checked_mul(u64::from(shentsize))
            .ok_or(FormatError::Bounds)?;
        let sh_end = shoff
            .checked_add(sh_table_size)
            .ok_or(FormatError::Bounds)?;
        if sh_end > payload.len() as u64 {
            return Err(FormatError::Bounds);
        }
        for index in 0..usize::from(shnum) {
            let base = usize::try_from(
                shoff
                    .checked_add(
                        u64::try_from(index)
                            .map_err(|_| FormatError::Bounds)?
                            .checked_mul(u64::from(shentsize))
                            .ok_or(FormatError::Bounds)?,
                    )
                    .ok_or(FormatError::Bounds)?,
            )
            .map_err(|_| FormatError::Bounds)?;
            let sh_type = read_u32(payload, base + 4)?;
            // SHT_RELA (4), SHT_DYNAMIC (6), SHT_REL (9), SHT_DYNSYM (11).
            if matches!(sh_type, 4 | 6 | 9 | 11) {
                return Err(FormatError::ForbiddenElf);
            }
        }
    }

    Ok(ElfInfo {
        entry,
        load_segments,
        min_vaddr,
        max_vaddr,
    })
}

/// Validates an `.nlib` static payload: either a relocatable ELF64 x86-64
/// object with no dynamic/relocation sections, or a GNU `ar` archive.
/// Dynamic loading claims are rejected before this check by the container.
pub fn validate_nlib_payload(payload: &[u8]) -> Result<(), FormatError> {
    if payload.len() < 8 {
        return Err(FormatError::InvalidElf);
    }
    if payload.starts_with(b"!<arch>\n") {
        return Ok(());
    }
    check_elf_ident(payload)?;
    let elf_type = read_u16(payload, 16)?;
    let machine = read_u16(payload, 18)?;
    let version = read_u32(payload, 20)?;
    if elf_type != 1 || machine != 62 || version != 1 {
        return Err(FormatError::ForbiddenElf);
    }
    let phnum = read_u16(payload, 56)?;
    if phnum != 0 {
        return Err(FormatError::ForbiddenElf);
    }
    let shoff = read_u64(payload, 40)?;
    let shentsize = read_u16(payload, 58)?;
    let shnum = read_u16(payload, 60)?;
    if shnum == 0 {
        return Ok(());
    }
    if usize::from(shnum) > MAX_SHDRS || shentsize != 64 || shoff == 0 {
        return Err(FormatError::InvalidElf);
    }
    let sh_table_size = u64::from(shnum)
        .checked_mul(u64::from(shentsize))
        .ok_or(FormatError::Bounds)?;
    let sh_end = shoff
        .checked_add(sh_table_size)
        .ok_or(FormatError::Bounds)?;
    if sh_end > payload.len() as u64 {
        return Err(FormatError::Bounds);
    }
    for index in 0..usize::from(shnum) {
        let base = usize::try_from(
            shoff
                .checked_add(
                    u64::try_from(index)
                        .map_err(|_| FormatError::Bounds)?
                        .checked_mul(u64::from(shentsize))
                        .ok_or(FormatError::Bounds)?,
                )
                .ok_or(FormatError::Bounds)?,
        )
        .map_err(|_| FormatError::Bounds)?;
        let sh_type = read_u32(payload, base + 4)?;
        if matches!(sh_type, 4 | 6 | 9 | 11) {
            return Err(FormatError::ForbiddenElf);
        }
    }
    Ok(())
}
