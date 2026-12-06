// These Promise APIs reject on synchronous validation and native errors.
// deno-lint-ignore-file require-await
import { loadLibrary } from "./loader.ts"

const handleBrand: unique symbol = Symbol("MmapHandle")
export type MmapHandle = Readonly<{
  [handleBrand]: true
  len: number
  path: string
}>

type Mapping = {
  lib: Awaited<ReturnType<typeof loadLibrary>>
  ptr: NonNullable<Deno.PointerValue>
  len: bigint
  writable: boolean
}
const mappings = new WeakMap<MmapHandle, Mapping>()
let library: ReturnType<typeof loadLibrary> | undefined

function getLibrary() {
  return library ??= loadLibrary().catch((error) => {
    library = undefined
    throw error
  })
}

const errors: Readonly<Record<number, string>> = {
  [-1]: "invalid argument",
  [-2]: "unsupported mapping length",
  [-3]: "expected a regular file",
  [-4]: "operating system error",
}

function checkStatus(code: number, operation: string, path: string) {
  if (code !== 0) {
    throw new Error(
      `${operation} failed for ${path}: ${errors[code] ?? `OS error ${code}`}`,
    )
  }
}

function exactInteger(value: number | bigint, name: string): bigint {
  if (typeof value === "bigint") return value
  if (!Number.isSafeInteger(value)) {
    throw new RangeError(`${name} must be a safe integer or bigint`)
  }
  return BigInt(value)
}

async function openMapping(
  path: string,
  writable: boolean,
  minimum: bigint,
): Promise<MmapHandle> {
  if (path.includes("\0")) throw new TypeError("Path contains a NUL character")
  if (minimum < 0n || minimum > BigInt(Number.MAX_SAFE_INTEGER)) {
    throw new RangeError("Mapping size is outside the supported range")
  }
  const lib = await getLibrary()
  const { symbols } = lib
  const out = new BigUint64Array(2)
  const rc = symbols.mmap_v3_open(
    new TextEncoder().encode(path + "\0"),
    Number(writable),
    minimum,
    out.subarray(0, 1),
    out.subarray(1),
  )
  checkStatus(rc, writable ? "openWrite" : "open", path)
  const [address, len] = out
  const ptr = Deno.UnsafePointer.create(address)
  if (!ptr) throw new Error("Native library returned an empty mapping pointer")
  if (len > BigInt(Number.MAX_SAFE_INTEGER)) {
    checkStatus(symbols.mmap_v3_close(ptr, len), "close", path)
    throw new RangeError(
      "Mapping length cannot be represented as a safe integer",
    )
  }
  const handle: MmapHandle = Object.freeze({
    [handleBrand]: true as const,
    len: Number(len),
    path,
  })
  mappings.set(handle, { lib, ptr, len, writable })
  return handle
}

export function open(path: string): Promise<MmapHandle> {
  return openMapping(path, false, 0n)
}

export function openWrite(path: string): Promise<MmapHandle> {
  return openMapping(path, true, 0n)
}

export async function openWriteWithSize(
  path: string,
  size: number | bigint,
): Promise<MmapHandle> {
  return openMapping(path, true, exactInteger(size, "size"))
}

function mapping(handle: MmapHandle): Mapping {
  const state = mappings.get(handle)
  if (!state) throw new TypeError("Mapping is closed or invalid")
  return state
}

function checkRange(state: Mapping, offset: bigint, length: bigint) {
  if (
    offset < 0n || offset > state.len || length < 0n ||
    length > state.len - offset
  ) {
    throw new RangeError("Range is outside the mapping")
  }
}

const typedArrayPrototype = Object.getPrototypeOf(Uint8Array.prototype)
const byteBuffer = Object.getOwnPropertyDescriptor(
  typedArrayPrototype,
  "buffer",
)!.get!
const byteOffset = Object.getOwnPropertyDescriptor(
  typedArrayPrototype,
  "byteOffset",
)!.get!
const byteLength = Object.getOwnPropertyDescriptor(
  typedArrayPrototype,
  "byteLength",
)!.get!
const arrayKind = Object.getOwnPropertyDescriptor(
  typedArrayPrototype,
  Symbol.toStringTag,
)!.get!

function byteView(input: Uint8Array): Uint8Array {
  if (arrayKind.call(input) !== "Uint8Array") {
    throw new TypeError("Expected a Uint8Array")
  }
  // Use the actual backing range even when a subclass shadows its properties.
  return new Uint8Array(
    byteBuffer.call(input),
    byteOffset.call(input),
    byteLength.call(input),
  )
}

export async function write(
  h: MmapHandle,
  src: Uint8Array,
  offset = 0n,
): Promise<number> {
  const state = mapping(h)
  if (!state.writable) throw new TypeError("Mapping is read-only")
  const start = exactInteger(offset, "offset")
  const view = byteView(src)
  const length = view.length
  checkRange(state, start, BigInt(length))
  if (length !== 0) {
    const buffer = view.buffer instanceof ArrayBuffer
      ? view as Uint8Array<ArrayBuffer>
      : new Uint8Array(view)
    state.lib.symbols.mmap_v3_copy(state.ptr, start, buffer, BigInt(length), 1)
  }
  return length
}

export async function read(
  h: MmapHandle,
  dst: Uint8Array,
  offset = 0n,
): Promise<number> {
  const state = mapping(h)
  const start = exactInteger(offset, "offset")
  const view = byteView(dst)
  const length = view.length
  checkRange(state, start, BigInt(length))
  if (length !== 0) {
    const shared = !(view.buffer instanceof ArrayBuffer)
    const buffer = shared
      ? new Uint8Array(length)
      : view as Uint8Array<ArrayBuffer>
    state.lib.symbols.mmap_v3_copy(state.ptr, start, buffer, BigInt(length), 0)
    if (shared) view.set(buffer)
  }
  return length
}

export async function flush(
  h: MmapHandle,
  offset = 0n,
  length?: number | bigint,
): Promise<void> {
  const state = mapping(h)
  if (!state.writable) throw new TypeError("Mapping is read-only")
  const start = exactInteger(offset, "offset")
  const len = length === undefined
    ? state.len - start
    : exactInteger(length, "length")
  checkRange(state, start, len)
  if (len !== 0n) {
    checkStatus(
      state.lib.symbols.mmap_v3_flush(state.ptr, start, len),
      "flush",
      h.path,
    )
  }
}

export async function close(h: MmapHandle): Promise<void> {
  const state = mappings.get(h)
  if (!state) return
  checkStatus(
    state.lib.symbols.mmap_v3_close(state.ptr, state.len),
    "close",
    h.path,
  )
  mappings.delete(h)
}
