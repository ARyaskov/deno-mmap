# deno-mmap

Memory-mapped file I/O for Deno backed by a Rust dynamic library. Published packages verify the SHA-256 of the platform binary from the corresponding GitHub release.

## Usage

```ts
import { close, flush, openWriteWithSize, write } from "jsr:@riaskov/mmap"

const file = await openWriteWithSize("example.bin", 4096)
try {
  await write(file, new TextEncoder().encode("hello"), 32n)
  await flush(file, 32n, 5)
} finally {
  await close(file)
}
```

A first run using the release downloader needs these permissions:

```sh
deno run --allow-env=MMAP_LIB_PATH,MMAP_CACHE_DIR,HOME,USERPROFILE,LOCALAPPDATA,XDG_CACHE_HOME --allow-ffi --allow-read --allow-write --allow-net=github.com,release-assets.githubusercontent.com example.ts
```

After the binary is cached, you can omit network access. Scope read and write permissions to the cache directory where practical. The native library performs file I/O under the OS identity of the Deno process. Deno's read and write permissions govern JavaScript file operations such as cache access. Validate application-supplied paths before passing them to the library.

## Public API

| Function | Behavior |
| --- | --- |
| `open(path)` | Opens a read-only view of an existing nonempty regular file. |
| `openWrite(path)` | Opens a read-write view, preserving existing bytes and length. Creates the file if needed and extends an empty file to 1 MiB. |
| `openWriteWithSize(path, size)` | Opens or creates a read-write view and grows the file to at least the requested length. A zero minimum uses the existing size or 1 MiB for an empty file. |
| `read(handle, destination, offset?)` | Copies bytes into the supplied buffer and returns the byte count. |
| `write(handle, source, offset?)` | Copies bytes into a writable view and returns the byte count. |
| `flush(handle, offset?, length?)` | Requests synchronous write-back for a writable view. Defaults to the bytes from the given offset to the end of the view. |
| `close(handle)` | Unmaps the view. Repeated calls succeed. |

Handles expose immutable `len` and `path` properties. Keep the original handle for use with the API and always close it in a `finally` block. Offsets use `bigint`, start at zero, and default to `0n`. Sizes and flush lengths accept nonnegative safe integers or `bigint` within the mapping limit. Operations reject ranges outside the view. A zero-length range at the end of an open view is valid.

The library serializes its own file resize decisions. Coordinate access with other writers and keep the file from being truncated while views exist. On Unix, touching pages removed by external truncation can terminate the process. A failed mapping can leave a newly created or grown file on disk. On Windows, growing a file can fail while another view of it exists. `flush` syncs mapped pages through the operating system. Windows device-level durability can additionally require `FlushFileBuffers`. Native calls are synchronous internally and can block the Deno thread during large copies or flushes.

## Build and test

The release targets are Windows x86-64, Linux x86-64, and macOS arm64. Building the native library requires Rust 1.100 or newer and uses Edition 2024. CI builds and tests with Rust 1.100.0 to verify the minimum. The package requires the matching ABI v3 library. Rebuild older local libraries before using them with a local override.

On Windows with PowerShell 7:

```powershell
pwsh -File scripts/build-release.ps1
$env:MMAP_LIB_PATH = (Resolve-Path dist/deno_mmap_ffi-windows-x86_64.dll).Path
deno task test
```

On Linux or macOS, build with `cargo build --locked --manifest-path ffi/Cargo.toml --release`. Set `MMAP_LIB_PATH` to the absolute path of the resulting `libdeno_mmap_ffi.so` or `libdeno_mmap_ffi.dylib` in `ffi/target/release`, then run `deno task test`.

With `MMAP_LIB_PATH` set, run `deno task bench:cycle` for a separate 1 GiB write, flush, and read workload. Pass a byte count to use a smaller file.

The loader trusts an explicit `MMAP_LIB_PATH`. Set it only to a library you trust. Published builds otherwise use a per-user cache. You can override its location with `MMAP_CACHE_DIR`. Use a directory writable only by trusted principals.

The release workflow builds and runs public API tests for every platform in `src/platforms.json`. `deno task gen:checksums artifacts checksums.json` requires exactly the release binaries listed in that file. Tag builds publish the binaries to GitHub and test a cold download followed by offline cache reuse before publishing to JSR.

The RustSec job checks the committed `ffi/Cargo.lock` on every branch push, pull request, and release tag. It checks all locked Rust dependencies against the current advisory database. A failed audit blocks release publication.
