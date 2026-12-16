# PAT/UC mapping and APIC register access (K4.3)

**Status:** Complete and QEMU-verified on 2026-12-12. This is the K4.3
milestone record. [APIC-TIMER-IRQ](APIC-TIMER-IRQ.md) adds the timer and one
controlled route in K4.4.
**Current state (2026-12-16):** `map_window` validates each APIC page against
the Limine memory map with optional coverage (`page_kind_optional`). An APIC
window in an uncovered MMIO hole is allowed; a page explicitly marked as RAM or
firmware-owned, and a malformed memory map, are rejected. This keeps the QEMU
APIC windows valid without permitting overlap with usable memory.

K4.3 adds uncacheable page mappings, maps the local APIC and I/O APIC
windows, and reads controller identification registers.

## Scope

- Decode and update `IA32_PAT`.
- Define PAT entry 4 as uncacheable (UC).
- Add an explicit cache mode to the page-table mapping API.
- Map the local APIC as one 4 KiB UC page.
- Map up to 32 I/O APIC pages in MADT order.
- Keep guard pages unmapped.
- Read local APIC ID, version, spurious-vector and task-priority registers.
- Read I/O APIC ID and version registers.
- Keep interrupts disabled.

## PAT entries

`IA32_PAT` is MSR `0x277`. It has eight entries. Each entry is eight bits: bits
2:0 hold the memory type and bits 7:3 are reserved.

The architectural reset value is `0x0007040600070406`:

| Entry | Reset type |
| --- | --- |
| 0 | Write-back (WB) |
| 1 | Write-through (WT) |
| 2 | Uncacheable minus (UC-) |
| 3 | Uncacheable (UC) |
| 4 | Write-back (WB) |
| 5 | Write-through (WT) |
| 6 | Uncacheable minus (UC-) |
| 7 | Uncacheable (UC) |

Firmware may change the table. In QEMU the value before K4.3 was
`0x0000010500070406`, so entry 4 was write-protected (WP). K4.3 replaces only
entry 4 with UC and keeps every other entry unchanged.

The update runs before NOVA maps a page that uses PAT. A `wbinvd` follows the
write. The kernel reads the entry back and stops boot if it is not UC.

## Page selection

A 4 KiB leaf selects a PAT entry with three bits:

```text
PAT index = PAT bit * 4 + PCD * 2 + PWT
```

NOVA uses PAT entry 4 with the PAT bit set and PWT and PCD clear. On a 4 KiB
leaf the PAT bit is entry bit 7. The existing `PageFlags::PAT` request is
encoded into that bit by `PageTableEntry::new_leaf`.

`PageCacheMode::Uncacheable` adds the PAT request. `PageCacheMode::WriteBack`
adds no extra flag and is used by the existing `map` method, so earlier
mappings do not change.

Source key:

```text
PWT PCD PAT -> index -> type
 0   0   1  ->   4   -> UC
```

## Virtual window

| Range | Contents | Policy |
| --- | --- | --- |
| `0xffffa00000000000` | Local APIC page | Read/write, NX, UC |
| `0xffffa00000001000` to `+32 pages` | I/O APIC pages in MADT order | Read/write, NX, UC |
| `0xffff9ffffffff000` | Low guard page | Unmapped |
| `0xffffa00000021000` | High guard page | Unmapped |

The window holds one local APIC and up to 32 I/O APICs. The count matches the
MADT parser limit. A topology with more entries is rejected.

The kernel maps the windows into the NOVA-owned tree before the CR3 switch. It
then checks each translation for the expected physical address, the PAT bit,
clear PWT and PCD bits, writable permission and a 4 KiB leaf. It also checks
that both guard pages do not translate. The tree is not active, so no TLB
invalidation is needed.

## Register reads

### Local APIC

| Register | Offset | Read value in QEMU |
| --- | --- | --- |
| ID | `0x020` | ID 0 |
| Version | `0x030` | `0x14`, 5 LVT entries, no EOI suppression |
| Spurious vector | `0x0f0` | `0xff`, software enabled |
| Task priority | `0x080` | Class 0, subclass 0 |

The ID must match an enabled processor entry in the MADT. A mismatch stops
boot.

### I/O APIC

The I/O APIC uses an indirect register window. Reading a register writes the
index to `IOREGSEL` at offset `0x00`, waits with a compiler fence, and reads
`IOWIN` at offset `0x10`.

Only the selector write happens. No redirection entry, mask or delivery mode is
changed.

QEMU reports one I/O APIC:

| Field | Value |
| --- | --- |
| Physical address | `0xfec00000` |
| ID | 0 |
| Version | `0x20` |
| Redirection entries | 24 |
| GSI base | 0 |

The register ID must match the MADT I/O APIC ID.

## Evidence

```text
[PAT] IA32_PAT before: 0x10500070406
[PAT] IA32_PAT after:  0x10000070406
[PAT] Entry 4 changed from write-protected (WP)
[PAT] Uncacheable device mapping support ready.
[APIC] Register access started.
[APIC] CPUID APIC support: yes.
[APIC] CPUID x2APIC support: no.
[APIC] IA32_APIC_BASE: 0xfee00900, BSP=yes, enabled=yes
[APIC] Local APIC physical window: 0xfee00000, 4096 bytes.
[APIC] Local APIC virtual window: 0xffffa00000000000
[APIC] Local APIC ID: 0
[APIC] Local APIC version: 0x14, max LVT entries: 5, EOI suppression: no.
[APIC] Spurious vector: 0xff, software enabled: yes.
[APIC] Task priority class: 0, subclass: 0
[APIC] I/O APIC 0 physical: 0xfec00000, virtual: 0xffffa00000001000, ID: 0, version: 0x20, redirection entries: 24, GSI base: 0
[APIC] I/O APIC registers read: 1
[APIC] Register access complete.
[APIC] Interrupts remain disabled.
```

The boot harness requires the PAT marker, local APIC window and ID markers,
version and spurious-vector markers, I/O APIC read count and completion marker.

## Limits

- K4.3 left interrupts disabled and wrote no local APIC timer register.
- K4.3 wrote no I/O APIC redirection entry and routed no IRQ. K4.4 adds one
  controlled timer and PIT route.
- x2APIC mode is rejected because it does not use the MMIO window.
- APIC register access needs 4 KiB pages; a large-page APIC mapping is not
  attempted.
- Physical hardware was not tested.

## Code

- `crates/cpu/src/pat.rs`: PAT decoding, entry updates and 7 host tests.
- `crates/memory/src/paging/flags.rs`: `PageCacheMode`.
- `crates/memory/src/paging/table.rs`: `map_with_cache_mode` and a UC mapping
  test.
- `crates/apic/src/lib.rs`: virtual window constants and identification
  decoders.
- `kernel/src/arch/x86_64/pat.rs`: PAT MSR update and read-back check.
- `kernel/src/arch/x86_64/paging/apic_mmio.rs`: window mapping and checks.
- `kernel/src/arch/x86_64/apic.rs`: controller register reads.
- `kernel/src/main.rs`: PAT setup, topology lifetime and post-switch reads.
- `kernel/src/arch/x86_64/paging/switch.rs`: window mapping before CR3 load.

K4.2 record: [APIC-GROUNDWORK](APIC-GROUNDWORK.md).

[Back to top](#patuc-mapping-and-apic-register-access-k43)
