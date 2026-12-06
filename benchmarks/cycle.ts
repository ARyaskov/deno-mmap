import { close, flush, open, openWriteWithSize, read, write } from "../mod.ts"
import assert from "node:assert/strict"

const size = Number(Deno.args[0] ?? 1024 ** 3)
if (!Number.isSafeInteger(size) || size <= 0) {
  throw new RangeError("Expected a positive byte count")
}
const directory = await Deno.makeTempDir()
const path = `${directory}/bench.bin`
try {
  const source = new Uint8Array(size).fill(0xa5)
  const writable = await openWriteWithSize(path, size)
  try {
    const start = performance.now()
    assert.equal(await write(writable, source), size)
    const written = performance.now()
    await flush(writable)
    console.log(
      `write: ${written - start} ms, flush: ${performance.now() - written} ms`,
    )
  } finally {
    await close(writable)
  }

  const result = new Uint8Array(size)
  const readable = await open(path)
  try {
    const start = performance.now()
    assert.equal(await read(readable, result), size)
    console.log(`read: ${performance.now() - start} ms`)
    assert.deepEqual(result, source)
  } finally {
    await close(readable)
  }
} finally {
  await Deno.remove(directory, { recursive: true })
}
