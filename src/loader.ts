import pkg from "../deno.json" with { type: "json" }
import checksums from "../checksums.json" with { type: "json" }
import { assetName } from "./platform.ts"

const VERSION = pkg.version
const RELEASE_URL =
  `https://github.com/ARyaskov/deno-mmap/releases/download/v${VERSION}`

function cacheDir(): string {
  if (Deno.build.os === "windows") {
    const base = Deno.env.get("LOCALAPPDATA") ?? Deno.env.get("USERPROFILE")
    if (!base) throw new Error("Set LOCALAPPDATA or MMAP_CACHE_DIR")
    return `${base}/mmap/cache/${VERSION}`
  }
  const home = Deno.env.get("HOME")
  const xdg = Deno.build.os === "linux"
    ? Deno.env.get("XDG_CACHE_HOME")
    : undefined
  if (!home && !xdg) throw new Error("Set HOME or MMAP_CACHE_DIR")
  const base = Deno.build.os === "darwin"
    ? `${home}/Library/Caches`
    : xdg ?? `${home}/.cache`
  return `${base}/mmap/${VERSION}`
}

async function matchesChecksum(
  bytes: Uint8Array<ArrayBuffer>,
  expected: string,
): Promise<boolean> {
  const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", bytes))
  return Array.from(digest, (value) => value.toString(16).padStart(2, "0"))
    .join("") === expected
}

async function verifiedFile(path: string, expected: string): Promise<boolean> {
  try {
    const info = await Deno.lstat(path)
    if (!info.isFile) {
      throw new Error(`Expected a regular cache file at ${path}`)
    }
    return await matchesChecksum(await Deno.readFile(path), expected)
  } catch (error) {
    if (error instanceof Deno.errors.NotFound) return false
    throw error
  }
}

async function resolveLibrary(): Promise<string> {
  const override = Deno.env.get("MMAP_LIB_PATH")
  if (override) return override

  const asset = assetName()
  const expected = (checksums as Record<string, string>)[asset]
  if (!expected || !/^[0-9a-f]{64}$/.test(expected)) {
    throw new Error(
      `No valid release checksum for ${asset}. For local builds set MMAP_LIB_PATH.`,
    )
  }
  const root = Deno.env.get("MMAP_CACHE_DIR") ?? cacheDir()
  await Deno.mkdir(root, { recursive: true, mode: 0o700 })
  const candidate = `${root}/${asset}`
  if (await verifiedFile(candidate, expected)) return candidate

  const response = await fetch(`${RELEASE_URL}/${asset}`)
  if (!response.ok) {
    throw new Error(`Failed to download ${asset}: HTTP ${response.status}`)
  }
  const bytes = new Uint8Array(await response.arrayBuffer())
  if (!await matchesChecksum(bytes, expected)) {
    throw new Error(`Checksum mismatch for ${asset}`)
  }

  const temporary = await Deno.makeTempFile({ dir: root, prefix: ".mmap-" })
  let renamed = false
  try {
    await Deno.writeFile(temporary, bytes)
    try {
      await Deno.rename(temporary, candidate)
      renamed = true
    } catch (error) {
      // Another process may already have installed and loaded the DLL.
      if (!await verifiedFile(candidate, expected)) throw error
    }
  } finally {
    if (!renamed) await Deno.remove(temporary)
  }
  return candidate
}

const symbols = {
  mmap_v3_open: {
    parameters: ["buffer", "u8", "u64", "buffer", "buffer"],
    result: "i32",
  },
  mmap_v3_copy: {
    parameters: ["pointer", "usize", "buffer", "usize", "u8"],
    result: "void",
  },
  mmap_v3_flush: { parameters: ["pointer", "usize", "usize"], result: "i32" },
  mmap_v3_close: { parameters: ["pointer", "usize"], result: "i32" },
} as const satisfies Deno.ForeignLibraryInterface

export async function loadLibrary() {
  const path = await resolveLibrary()
  try {
    return Deno.dlopen(path, symbols)
  } catch (cause) {
    throw new Error(`Cannot load mmap ABI v3 from ${path}`, { cause })
  }
}
