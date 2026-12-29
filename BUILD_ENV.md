# BUILD_ENV — rustBrain toolchain situation & fixes

> How to build this crate on this machine, and every trap we hit getting there.
> Maintained by Juniper. Last updated: 2026-12-17.

## The situation

- The April-2026 binaries were **MSVC-built**. The MSVC toolchain is now GONE:
  vswhere registry still points at `C:\Users\skell\vsbuildtools`, but the directory
  does not exist. No gcc/mingw anywhere on the machine.
- Fallback: **`stable-x86_64-pc-windows-gnu`** (rustc 1.100.1, 20ddd0171 2026-11-25),
  installed via rustup. Self-contained MinGW bundle in the toolchain.
- GNU rebuild is functionally identical to the MSVC binaries for this crate
  (no MSVC-specific code; raw-dylib FFI works the same).
- If Sean wants MSVC back: reinstall VS Build Tools 2022, "Desktop development
  with C++" workload.

## The two gaps in the Rust GNU toolchain (both fixed 2026-12-17)

1. **No `as.exe` (GNU assembler).** The rust GNU toolchain ships gcc/ld/dlltool
   but NOT `as`. dlltool (used for raw-dylib import libs on windows-gnu) spawns
   `as` → `CreateProcess` error → build dies.
   Fix: downloaded MSYS2 packages, extracted with Windows' bsdtar:
   - `mingw-w64-x86_64-binutils-2.47-5-any.pkg.tar.zst` → `as.exe`
   - `mingw-w64-x86_64-zlib-1.4-3-any.pkg.tar.zst` → `libz-1.dll` (as needs it)
   Deployed both to:
   - `C:\Users\skell\.rustup\toolchains\stable-x86_64-pc-windows-gnu\lib\rustlib\x86_64-pc-windows-gnu\bin\self-contained\`
   - `C:\Users\skell\.toolchain-shim\`
   Repo: https://repo.msys2.org/mingw/mingw64/
2. **Tool names are prefixed.** Bundled tools are `x86_64-w64-mingw32-gcc.exe` etc.
   Shims named `gcc.exe`, `dlltool.exe`, `ld.exe` live in `C:\Users\skell\.toolchain-shim\`.

## Build command (the exact shape that works)

```bash
cd C:/Users/skell/Desktop/rustBrain/rustBrain
PATH="C:\\Users\\skell\\.toolchain-shim;C:\\Users\\skell\\.rustup\\toolchains\\stable-x86_64-pc-windows-gnu\\lib\\rustlib\\x86_64-pc-windows-gnu\\bin\\self-contained;$PATH" \
RUSTFLAGS="-C link-self-contained=y" \
rustup run stable-x86_64-pc-windows-gnu cargo test --bin caden
```

PITFALLS:
- Under git-bash, PATH entries must be Windows-style (`C:\...`) or MSYS-style
  (`/c/...`). Forward-slash `C:/...` entries get mangled for native child processes.
- `-C link-self-contained=y` makes rustc use the bundled self-contained MinGW tools.
- dlltool **returns exit code 0 even when it fails** — judge success by the
  produced .lib / by rustc's error output, never by dlltool's exit code.

## Traps documented the hard way

### Trap 1: the temp-prefix colon (red herring)

rustc's raw-dylib → dlltool invocation is:

```
dlltool.exe -d <x>.def -D kernel32.dll -l <x>.lib -m i386:x86-64 -f --64
  --no-leading-underscore --temp-prefix kernel32.dll
```

`--temp-prefix` = the dll name, **no trailing colon** (verified by wrapping
dlltool and logging argv: rustc source `archive.rs`: `let temp_prefix = lib_name`,
`lib_name = format!("{}{}", lib.name, ".dll")`).

If you reproduce the command with a colon (`kernel32.dll:`), dlltool's temp
files become **NTFS alternate data streams** (`kernel32.dll:h.o` etc.). `as`
writes them fine, but dlltool's BFD read-back then fails with:

```
test.lib: error reading kernel32.dll:t.o: No such file or directory
```

That failure is an artifact of the colon, NOT of rustc. Reproduce rustc's
invocation exactly.

### Trap 2: the dash in a renamed dlltool

dlltool locates `as` via `deduce_name(argv[0])`: it scans its own argv[0] for
`-`, `:`, `\`, `/`. If a dash appears in the file name with no separator after
it (e.g. `dlltool-real.exe`), dlltool resolves `as` to `<dir>\dlltool-as` —
and because the path contains only backslashes, **the stat-check is skipped**
and the nonexistent path is returned as-is → `CreateProcess` failure.
Keep the real dlltool named `dlltool.exe`.

### Trap 3: cmd.exe can't read ADS

`type kernel32.dll:t.o` fails ("syntax is incorrect") even though the stream
exists. Native Win32 `CreateFile`/Rust `std::fs::read` DO read streams.
Don't conclude a stream is missing from cmd behavior.

## Verification (2026-12-17)

Minimal raw-dylib probe (`rawdylib_test.rs`: `GetCurrentProcessId` via
`#[link(name = "kernel32", kind = "raw-dylib")]`):
- compiles + links clean on the GNU toolchain with the fixes above
- runs, prints a real PID
→ the dlltool/as import-lib chain works end to end.