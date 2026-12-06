import {
  close,
  flush,
  type MmapHandle,
  open,
  openWrite,
  openWriteWithSize,
  read,
  write,
} from "../mod.ts"
import assert from "node:assert/strict"

async function withFile(
  run: (path: string, handles: MmapHandle[]) => Promise<void>,
) {
  const directory = await Deno.makeTempDir()
  const handles: MmapHandle[] = []
  try {
    await run(`${directory}/data-\u{1F4C1}.bin`, handles)
  } finally {
    try {
      for (const handle of handles.reverse()) await close(handle)
    } finally {
      await Deno.remove(directory, { recursive: true })
    }
  }
}

Deno.test({
  name: "public API creates, writes, flushes and reopens a Unicode path",
  // The loader retains the DLL for the lifetime of the process.
  sanitizeResources: false,
  async fn() {
    await withFile(async (path, handles) => {
      const writable = await openWriteWithSize(path, 128 * 1024)
      handles.push(writable)
      const data = new Uint8Array(new SharedArrayBuffer(4))
      data.set([1, 2, 3, 4])
      const offset = 65535n
      assert.equal(await write(writable, data, offset), data.length)
      await flush(writable, offset, data.length)
      await close(writable)

      const readable = await open(path)
      handles.push(readable)
      const result = new Uint8Array(new SharedArrayBuffer(data.length + 2))
        .fill(255)
      assert.equal(
        await read(readable, result.subarray(1, -1), offset),
        data.length,
      )
      assert.deepEqual([...result], [255, ...data, 255])
      assert.equal(readable.len, 128 * 1024)
      assert.equal(readable.path, path)
    })
  },
})

Deno.test("sized opens preserve existing bytes and length or grow to the requested minimum", async () => {
  await withFile(async (path, handles) => {
    await Deno.writeFile(path, Uint8Array.of(3, 1, 4, 9))
    for (const minimum of [2n, 8n, 0n]) {
      const h = await openWriteWithSize(path, minimum)
      handles.push(h)
      const length = minimum === 2n ? 4 : 8
      assert.equal(h.len, length)
      await close(h)
      const contents = await Deno.readFile(path)
      assert.equal(contents.length, length)
      assert.deepEqual(contents.slice(0, 4), Uint8Array.of(3, 1, 4, 9))
    }
  })
})

Deno.test("public API validates handle state and byte ranges", async () => {
  await withFile(async (path, handles) => {
    await Deno.writeFile(path, Uint8Array.of(7, 8, 9))
    const writable = await openWrite(path)
    handles.push(writable)
    assert.equal(writable.len, 3)
    assert.equal(Object.isFrozen(writable), true)
    assert.equal("ptr" in writable, false)
    const byte = new Uint8Array(1)
    await assert.rejects(read({ ...writable }, byte), /closed or invalid/)
    await assert.rejects(read(writable, byte, -1n), RangeError)
    await assert.rejects(write(writable, byte, 3n), RangeError)
    await assert.rejects(
      flush(writable, 1n, Number.MAX_SAFE_INTEGER + 1),
      RangeError,
    )
    await assert.rejects(flush(writable, 2n, 2n), RangeError)
    assert.equal(await read(writable, new Uint8Array(0), 3n), 0)
    assert.equal(await write(writable, new Uint8Array(0), 3n), 0)
    await flush(writable, 3n, 0)
    await close(writable)
    await close(writable)
    await assert.rejects(read(writable, byte), /closed or invalid/)

    const readable = await open(path)
    handles.push(readable)
    await assert.rejects(write(readable, byte), /read-only/)
    assert.equal(await read(readable, byte, 2n), 1)
    assert.equal(byte[0], 9)
  })
})

Deno.test("opening validates paths and sizes and reports file errors", async () => {
  await withFile(async (path, handles) => {
    await assert.rejects(open(path), /open failed .*OS error/)
    await assert.rejects(openWriteWithSize(path, -1n), RangeError)
    await assert.rejects(
      openWriteWithSize(path, Number.MAX_SAFE_INTEGER + 1),
      RangeError,
    )
    await assert.rejects(openWrite(path + "\0suffix"), /NUL/)
    await assert.rejects(Deno.stat(path), Deno.errors.NotFound)
    const created = await openWrite(path)
    handles.push(created)
    assert.equal(created.len, 1024 * 1024)
    await close(created)
    await Deno.writeFile(path, new Uint8Array(0))
    await assert.rejects(open(path), /unsupported mapping length/)
    const grown = await openWriteWithSize(path, 0)
    handles.push(grown)
    assert.equal(grown.len, 1024 * 1024)
  })
})
