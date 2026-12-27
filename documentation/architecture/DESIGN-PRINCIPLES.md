# NOVA OS Design Principles

## 1. Independence and scope

NOVA OS is an independent operating-system project. It is not a Linux
distribution, a Unix derivative, or a Windows modification.

The project must distinguish architectural aspirations from implemented
features. Documentation, installers, and user interfaces must not claim a
driver, API, architecture, or compatibility layer works until it has been
implemented and tested.

## 2. Language policy

Rust is the primary implementation language by current practice. Every
component's language is justified on its own merits. No language is mandated
by quota. Rust is the current kernel and system language because it fits the
existing code and the `no_std` target. `no_std` is used for kernel components
that cannot depend on a hosted operating-system environment.

Configuration and data formats such as TOML, JSON, and CFG are not
programming languages and are not listed as such.

Assembly is limited to code that genuinely requires direct control of CPU
state, boot protocols, exception entry, context switching, or architecture
specific instructions.

C and C++ may be used for justified low-level interoperability or components
whose requirements make them preferable; they remain under evaluation and are
not adopted. C# is not adopted (see the language plan and language index) and
is not a kernel dependency.

## 3. Architecture boundaries

Portable code must not assume x86 registers, x86 page tables, or x86 interrupt
semantics. Architecture-specific operations must be behind explicit interfaces.

The first implementation target is x86-64. Other architecture directories are
reserved for future ports and must not be presented as supported until they
pass architecture-specific boot and hardware tests.

## 4. Reliability and security

- Validate external input.
- Minimize unsafe Rust and document why it is required.
- Keep privileged operations behind narrow interfaces.
- Separate user and kernel address spaces when implemented.
- Apply least-privilege access controls.
- Make failure states observable.
- Prefer recoverable failure over silent corruption.
- Test storage and memory code aggressively.

## 5. Performance

- Measure before optimizing.
- Avoid unnecessary background services.
- Prefer event-driven updates over repeated polling.
- Share system metrics between desktop components.
- Make visual effects configurable.
- Avoid default always-on full-disk indexing.
- Bound caches and expose their storage use.
- Keep low-resource operation possible.

## 6. Storage transparency

Use decimal units for marketed capacity and binary units when reporting
power-of-two quantities. Always label units. Distinguish physical bytes,
partitioned bytes, filesystem-available bytes, and user-available bytes.

Do not create arbitrary fixed reservations. Any reserved space must have a
specific purpose, be documented, and be visible to the user.

## 7. User experience

Native desktop components should be coherent, accessible, configurable, and
efficient. Customization must not require users to understand kernel internals.

## 8. Engineering discipline

- Keep a written design for major subsystem interfaces.
- Add tests with each meaningful implementation.
- Keep architecture-specific code isolated.
- Use QEMU for early boot testing.
- Review third-party dependencies and licenses.
- Do not equate a generated folder tree with working functionality.

[Back to top](#nova-os-design-principles)
