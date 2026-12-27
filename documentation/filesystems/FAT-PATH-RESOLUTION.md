# Read-Only FAT Path Resolution

**Status:** Implemented in `nova-filesystem`, host-tested, locally
QEMU-verified and CI-verified at `c7b9e1d` (run `49450221718`, all six jobs).
The QEMU fixture and harness update is `3291643`. This is a read-only
filesystem-layer capability below the roadmap's desktop phases. The resolver
itself mounts no volume and has no VFS, path namespace, file descriptor table or
permissions model; a separate validated mount boundary with bounded handles now
uses it in [FAT-MOUNT.md](FAT-MOUNT.md). This read-only reader layer has no
write path; runtime FAT32 and NovaFS writers live in the trusted storage
service.

## 1. Purpose and architecture

This milestone lets a caller name a file or directory by an absolute path and
open a regular file through the existing `FileReader`. It does not bypass any
validated layer or add storage logic:

```text
BlockDevice -> BlockReader -> GPT -> PartitionView
            -> FatVolume -> FatTable -> DirectoryEntry
            -> Directory enumeration / lookup (early-stop)
            -> ResolvedPath -> FileReader
```

- `FatVolume` comes from `nova_storage::fat::validate` through one bounded
  `PartitionView`.
- The resolver borrows the same `FatTable` and reads only through its existing
  validated directory parser and partition view. No raw device access, no
  second FAT copy and no unchecked cluster reference exist.
- `open_file_path` delegates to `FatTable::open_file` after resolution. It
  does not duplicate chain validation, sector reading or declared-size policy.
- The module is `no_std`, allocates nothing, uses no `unsafe` and is read-only.

## 2. API and ownership/lifetime design

```rust
impl<'a, D: BlockDevice> FatTable<'a, D> {
    pub fn resolve_path(&mut self, path: &str)
        -> Result<ResolvedPath, PathError<D::Error>>;

    pub fn resolve_path_utf16(&mut self, path: &[u16])
        -> Result<ResolvedPath, PathError<D::Error>>;

    pub fn open_file_path<'t>(&'t mut self, path: &str)
        -> Result<FileReader<'t, 'a, D>, PathError<D::Error>>;

    pub fn open_file_path_utf16<'t>(&'t mut self, path: &[u16])
        -> Result<FileReader<'t, 'a, D>, PathError<D::Error>>;
}

pub enum ResolvedPath {
    Root,
    Entry(DirectoryEntry),
}
```

- Both entry points take `&mut self` for the lookup. They return an owned,
  `Copy` `ResolvedPath`, so the lookup borrow ends before the caller uses the
  result. `LongName` and `DirectorySlot` remain borrowed only inside the
  directory callback; no long-name reference escapes.
- `open_file_path` resolves, starts a new borrow, checks that the target is a
  regular file and calls `FatTable::open_file`. The returned `FileReader`
  borrows the table for `'t` and the partition view for `'a`; it does not
  borrow the path string or the directory entry.
- `ResolvedPath::Entry` contains a `DirectoryEntry` produced only by the
  validated directory parser. `DirectoryEntry`, `Cluster`, `FatVolume` and
  `PartitionEntry` have private fields, so callers cannot fabricate validated
  entries or cluster references. `ResolvedPath::Root` is only a result marker;
  no API accepts it as input.
- `ResolvedPath` has `is_root`, `entry`, `is_directory` and `is_file` helpers.
- No heap allocation, fixed-size component buffer (`[u16; 255]` on the stack),
  no recursion and no `unsafe`.

### Directory lookup reuse

`directory.rs` adds two crate-private lookup methods (`lookup_root_entry` and
`lookup_cluster_entry`) that reuse the same `DirectoryParser`, short-name
validation, long-name reconstruction, chain validation and sector bounds as
normal enumeration. A private visitor trait lets lookup stop at the first
match (`VisitorStop`) without changing any public enumeration API or its
existing behavior. Existing callers still scan until the terminator or entry
limit.

## 3. Path semantics

| Input | Behavior |
| --- | --- |
| Separator | `/` (U+002F) only. A backslash is an ordinary name unit, not a separator. |
| Root | `/` and repeated separators such as `///` resolve to `ResolvedPath::Root` with no directory reads. |
| Leading separator | Required. A path that does not start with `/` returns `InvalidPath { kind: RelativePath }`. |
| Empty path | Rejected with `InvalidPath { kind: Empty }`. |
| Repeated separators | Collapsed; `//DIR///FILE.TXT` resolves the same as `/DIR/FILE.TXT`. |
| Trailing separators | Ignored; `/DIR/` resolves the directory and `/DIR/FILE.TXT/` resolves the file. A trailing separator does not require a directory. |
| `.` and `..` | Rejected as `InvalidPath { kind: DotComponent }` and `DotDotComponent`. Dot entries are never followed and there is no parent traversal. Names such as `.hidden` or `...` are ordinary names. |
| NUL | A NUL byte or UTF-16 unit is rejected with `InvalidPath { kind: Nul }`. |
| UTF-16 input | Explicit code units (`&[u16]`). Unpaired high or low surrogates are rejected with `InvalidPath { kind: InvalidUtf16 { index } }`, where `index` is the code-unit offset in the UTF-16 path input. |

Limits are checked before any directory is read:

| Constant | Value | Meaning |
| --- | ---: | --- |
| `MAX_PATH_LENGTH` | 1024 | Maximum input length: UTF-8 bytes for `&str`, UTF-16 code units for `&[u16]`. |
| `MAX_COMPONENTS` | 32 | Maximum components, including the final file or directory. |
| `MAX_COMPONENT_UNITS` | 255 | Maximum UTF-16 code units in one component, matching the FAT long-name limit. |

A validation pass checks the whole path for syntax and bounds before traversal.
Syntax or limit errors therefore cause zero directory reads. Resolution is an
iterative loop over the bounded component list; it uses no recursion.

## 4. Name comparison policy

The policy is deliberately small and no Unicode standard is claimed beyond
what is listed here:

- **Long names:** compare validated UTF-16 code units exactly, except ASCII
  `A` to `Z` and `a` to `z` fold together. Surrogate pairs compare as code
  units, so valid astral characters match exactly. No other Unicode case
  folding, no normalization (NFC or NFD), no locale-specific rules and no
  compatibility rules are applied. For example, `Café Menu.txt` matches
  `café menu.TXT` and does not match `CAFÉ MENU.TXT` or a decomposed
  `Cafe` plus combining acute accent.
- **Short names:** compare the validated 8.3 base and optional `.extension`
  with the same ASCII-only folding. Bytes `0x80` and above are OEM code-page
  bytes with no Unicode mapping in this crate; they are never matched by a
  Unicode code unit. An entry with such a short name remains reachable through
  its validated long name when one exists.
- **Entry match:** an entry matches when either its validated long name or its
  short 8.3 name matches the component. The first matching entry in directory
  order wins.
- **Skipped slots:** deleted entries, volume-label entries and long-name-only
  slots are handled by the existing parser before a match is delivered, so the
  resolver never returns them.
- **Dot names:** `.` and `..` components are rejected before matching, so dot
  entries are not reachable by path.

### UTF-8 and UTF-16 input

`resolve_path` and `open_file_path` take `&str` (UTF-8). Each component is
decoded to Unicode scalar values and encoded to UTF-16 code units for
comparison with validated long names. `resolve_path_utf16` and
`open_file_path_utf16` take explicit UTF-16 code units after rejecting
unpaired surrogates. The two inputs are not conflated: an invalid UTF-16 path
is rejected, a non-ASCII UTF-8 input is converted per scalar value, and no
OEM byte is mapped to a Unicode code point.

## 5. Chain validation, bounds and read discipline

- Fixed FAT12/FAT16 roots use the validated fixed-root region. FAT32 roots and
  subdirectories use the validated cluster chain.
- Before any directory data sector is read, the complete directory chain is
  validated through `FatTable::validate_chain`. A free, reserved, bad,
  out-of-range or cyclic directory chain fails with
  `PathError::Directory { component, error: DirectoryError::Chain(..) }`
  before the directory data is read.
- Lookup stops at the first matching entry. Directory sectors after the match
  are not read, even when the directory chain continues or a later sector
  contains malformed data. The FAT12/FAT16 fixed root and FAT32 root respect
  the same rule.
- Every data sector read uses the existing checked sector math, partition
  bounds and `BlockReader`. A directory read failure returns
  `PathError::Directory { component, error: DirectoryError::Read { sector, error } }`
  with the partition-relative sector, the absolute LBA and the transport error.
- Resolution never reads file-content sectors. `open_file_path` calls
  `open_file` only after the path resolves to a regular file. `open_file`
  validates the full file chain before any file data sector is read, then
  returns the existing bounded `FileReader`. Failed lookups therefore cause no
  file-content reads, and path-opened files keep the exact declared-size,
  partial-final-sector, extra-cluster and read-error behavior of `FileReader`.
- A regular file used as an intermediate component returns
  `PathError::NotDirectory { component }` with the index of that file
  component. Opening `/`, a directory entry or a trailing-slash directory
  path returns `PathError::IsDirectory`.

## 6. Errors

`PathSyntaxError` variants: `Empty`, `RelativePath`, `DotComponent`,
`DotDotComponent`, `Nul`, `InvalidUtf16 { index }`.

`PathError<E>` variants:

| Error | Meaning |
| --- | --- |
| `InvalidPath { kind }` | Path syntax failure. |
| `PathTooLong { length, max }` | Input longer than `MAX_PATH_LENGTH`. |
| `ComponentTooLong { component, units, max }` | A component exceeds `MAX_COMPONENT_UNITS`; the value is the attempted code-unit length. |
| `TooManyComponents { max }` | More than `MAX_COMPONENTS` components. |
| `NotFound { component }` | Zero-based component index that matched no entry. |
| `NotDirectory { component }` | Zero-based index of a regular file used as an intermediate directory. |
| `IsDirectory` | A regular file was requested but the final target is the root or a directory. |
| `DirectoryWithoutCluster { component }` | Defence-in-depth: a resolved non-dot directory has no cluster. |
| `Directory { component, error }` | Directory enumeration failed while resolving that component; wraps `DirectoryError`, including chain and read context. |
| `File(FileError<E>)` | `open_file` failed after a regular file resolved; wraps chain, chain-too-short, entry and other file errors. |

`PathSyntaxError::description` and `PathError::description` return short
diagnostics.

## 7. Host tests

`cargo test -p nova-filesystem` had 107 tests at this milestone (191 tests in
the current tree); 14 were new path tests (93 were present after the
file-reading milestone). Tests use the real validated path
`BlockReader -> gpt::parse -> PartitionView -> fat::validate -> FatTable` with
recorded block reads.

Coverage:

- Root `/`, repeated separators, root-level file and directory lookup, empty
  and relative paths, trailing separators and UTF-16 root input.
- Nested short-name and long-name lookup across FAT12, FAT16 and FAT32,
  including a long name with a valid surrogate pair, a nested directory and
  three-level deep file paths.
- Deep iterative traversal of 32 components (31 nested directories plus a
  file) and `TooManyComponents` at 33 components before any read.
- `.` and `..` rejection at root and nested positions, NUL rejection, lone
  UTF-16 high/low surrogates and a high surrogate before a separator, with zero
  directory reads for rejected syntax.
- Documented comparison policy: ASCII-only folding, no Unicode case folding for
  `ß`/`SS` or `É`/`é`, no normalization, exact surrogate pairs, non-ASCII
  names, and no OEM-byte mapping for short names.
- Path length boundary at 1024 input units and rejection at 1025 for UTF-8 and
  UTF-16, component boundary at 255 long-name units (across two directory
  clusters) and rejection at 256 for first and later components.
- Missing components in root and nested directories, deleted and volume-label
  entries skipped, regular files used as intermediate directories, and opening
  root or directories as regular files.
- Directory chain errors during resolution: free, reserved, bad, cyclic and
  invalid-next chains, with no directory data read from the invalid cluster.
- Path-opened file chain errors: bad chain and chain too short fail before
  data reads; fragmented files with an extra cluster open and read exactly
  through `open_file_path`.
- Directory read failure and file read failure with partition-relative sector,
  partition-relative LBA and absolute LBA context.
- Early-stop read discipline: first root entry match in a full root sector
  reads only that sector; a match in the first cluster of a two-cluster
  directory does not read the second cluster (which holds a malformed entry);
  a FAT32 multi-cluster root match in the second root cluster does not read the
  third cluster.
- Failed lookups and failed opens record no reads of file-content clusters or
  unrelated directories.

## 8. QEMU verification

The disposable image now adds nested directories and files to every FAT12,
FAT16 and FAT32 partition:

- `BADDIR` root directory entry points at bad cluster 7.
- `SUBDIR` contains `INNER.TXT` (cluster 28, 300 bytes, long name
  `Rocket 🚀 Launch.bin`) and the nested directory `NESTED` (cluster 29).
- `NESTED` contains `DEEP.BIN` (clusters 30 to 31, 600 bytes) and `LEVEL2`
  (cluster 32).
- `LEVEL2` contains `LEAF.BIN` (cluster 33, 17 bytes).
- Root `HELLO.TXT` keeps the long name `Café Menu.txt` as an empty file.
- The Python harness independently defines every expected content pattern and
  computes FNV-1a checksums and head bytes.

The block entry resolves each path through `resolve_path`, checks the expected
short entry name, opens it through `open_file_path`, streams in 300-byte
chunks and prints the result. Observed FAT12 lines (FAT16 and FAT32 match with
their own variant name):

```text
[FAT] FAT12 path root-short -> SMALL.BIN: size=13 chain=1 read=13 checksum=0x4c2d0d80 head=4e4f56412d4f532d46494c4521.
[FAT] FAT12 path root-long -> HELLO.TXT: size=0 chain=0 read=0 checksum=0x811c9dc5 head=none.
[FAT] FAT12 path one-dir-short -> INNER.TXT: size=300 chain=1 read=300 checksum=0xdf9b632d head=11181f262d343b424950575e656c737a.
[FAT] FAT12 path one-dir-long -> INNER.TXT: size=300 chain=1 read=300 checksum=0xdf9b632d head=11181f262d343b424950575e656c737a.
[FAT] FAT12 path nested -> DEEP.BIN: size=600 chain=2 read=600 checksum=0x4a484b85 head=171e252c333a41484f565d646b727980.
[FAT] FAT12 path deep -> LEAF.BIN: size=17 chain=1 read=17 checksum=0x4de72c78 head=1d242b323940474e555c636a71787f86.
[FAT] FAT12 path missing: failed not-found.
[FAT] FAT12 path through-file: failed not-a-directory.
[FAT] FAT12 path malformed-directory: failed directory-bad-cluster.
[FAT] FAT12 path open-directory: failed is-directory.
[FAT] FAT12 path open-root: failed is-directory.
[FAT] FAT12 path bad-file-chain: failed file-bad-cluster.
[FAT] FAT12 path dot-dot: failed invalid-dot-dot.
[FAT] Read-only FAT path resolution complete.
```

Path fixtures:

| Label | Path | Expected result |
| --- | --- | --- |
| `root-short` | `/SMALL.BIN` | `SMALL.BIN`, 13 bytes, chain 1 |
| `root-long` | `/Café Menu.txt` | `HELLO.TXT`, 0 bytes, chain 0 |
| `one-dir-short` | `/SUBDIR/INNER.TXT` | `INNER.TXT`, 300 bytes, chain 1 |
| `one-dir-long` | `/SUBDIR/Rocket 🚀 Launch.bin` | `INNER.TXT`, 300 bytes, chain 1 |
| `nested` | `/SUBDIR/NESTED/DEEP.BIN` | `DEEP.BIN`, 600 bytes, chain 2 |
| `deep` | `/SUBDIR/NESTED/LEVEL2/LEAF.BIN` | `LEAF.BIN`, 17 bytes, chain 1 |
| `missing` | `/SUBDIR/NOPE.TXT` | `not-found` |
| `through-file` | `/SMALL.BIN/CHILD.TXT` | `not-a-directory` |
| `malformed-directory` | `/BADDIR/CHILD.TXT` | `directory-bad-cluster` |
| `open-directory` | `/SUBDIR` | `is-directory` |
| `open-root` | `/` | `is-directory` |
| `bad-file-chain` | `/BADCHAIN.BIN` | `file-bad-cluster` |
| `dot-dot` | `/SUBDIR/../SMALL.BIN` | `invalid-dot-dot` |

The harness checks all six successful path results and all seven failure
reasons per variant, updates the root and subdirectory enumeration
expectations for the new entries, and keeps every existing GPT, partition,
payload, FAT table, chain, directory, long-name and file-content check. The
disposable image SHA-256 before and after the block test was
`eaf2e7aa554b7a90eda665f6c20fba478455bfbe0180f9e3b459876926516bb4` and
was unchanged.

Failed and invalid paths produce no file-content output because resolution
returns an error before `open_file` is called; host tests prove the stronger
read-level property by recording every block read and showing no file-content
cluster read on failed lookups, non-directory traversal and directory opens.

## 9. Evidence and limits

Observed local evidence:

- `cargo test -p nova-filesystem`: 107 passed, 0 failed.
- `cargo test --workspace --exclude nova-kernel`: 879 passed, 0 failed in 44
  suites.
- Host, freestanding and block-test-feature kernel Clippy with `-D warnings`:
  pass.
- `cargo fmt --all -- --check`, `nova check`, `nova verify`: pass.
- Local `boot-test --all`: the then-defined six entries passed with a temporary
  external QEMU memory-size adjustment; the committed harness is unchanged.
- Candidate ISO: 20,078,592 bytes, SHA-256
  `138c19196dc6b5ef0d382b87a7a937933df6c070458b0b6fb5a137c0aa0fb87e`.
  It was not promoted. The known-good ISO remains 18,962,432 bytes, SHA-256
  `a90508b4cd2a6de6a9837122a8becb98b7bbe0e83b9e802035e3ef6bc14549ad`.
- ISO staging and final allowlist checks passed; branding, badge and
  documentation assets remain absent from the ISO.
- GitHub Actions run `49450221718` at `c7b9e1d` passed all six jobs: Ubuntu,
  Windows and macOS host checks, Linux and Windows QEMU and the advisory
  FreeBSD check. The QEMU fixture commit `3291643` also passed all six jobs in
  run `49450948389`.

Limits:

- The path layer itself has no mount, VFS, general path namespace, file
  descriptor table, open-file cache, permissions model, symlinks or file
  creation/deletion/rename; the separate read-only mount/handle layer is in
  [FAT-MOUNT.md](FAT-MOUNT.md).
- No write path, FAT update or repair; no exFAT or NTFS.
- Long names are compared as UTF-16 code units with ASCII-only folding; there
  is no Unicode normalization, full Unicode case folding or locale rule.
- Short names with OEM high bytes cannot be matched by a Unicode path
  component; use the validated long name when present.
- Paths are absolute with `/` only. Relative paths and `.`/`..` traversal are
  deliberately rejected; there are no wildcards.
- Cycles in directory or file chains report a traversal limit without naming
  the member clusters.
- Synthetic emulated ATA only; physical hardware is not verified.

## 10. Next step

A read-only mount boundary and file-handle layer now exist in
[FAT-MOUNT.md](FAT-MOUNT.md): `ReadOnlyFatMount` binds one validated volume to
bounded handles with explicit lifetimes, still with no write path in this
read-only layer, no general
VFS and no application loading. It is exercised on the block-test entry across
FAT12, FAT16 and FAT32. Still outside that layer: a VFS, application-facing
file ABI, filesystem-backed ELF loading and any writable filesystem.
