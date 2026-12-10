# NOVA OS Application Compatibility Plan

## Native applications

The primary application environment should be native NOVA applications using
documented system APIs and a stable SDK.

## Potential foreign application environments

Research may include:

- Windows PE executable loading.
- Windows user-mode API compatibility.
- Windows DLL loading and runtime dependencies.
- ELF executable loading.
- WebAssembly runtimes.
- Java runtime support.
- Python runtime support.

## Important distinction

Recognizing a file extension or executable header does not mean an application
can run. Compatibility requires executable loading, process and memory
management, system calls, APIs, libraries, runtimes, graphics/input integration,
and security controls.

## Windows compatibility

Windows applications may depend on undocumented behavior, proprietary APIs,
specific DLL versions, kernel services, or hardware assumptions. Compatibility
must be tested application by application.

Windows kernel drivers are not assumed to be compatible with NOVA OS. Driver
compatibility is a separate and significantly more difficult engineering
problem.

## Priorities

1. Establish a stable native NOVA application model.
2. Establish process isolation and system APIs.
3. Build SDK and developer documentation.
4. Evaluate WebAssembly or another bounded runtime.
5. Research selected foreign application compatibility only when the native
   platform is stable enough to support it.
