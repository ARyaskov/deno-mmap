import { releasePlatforms } from "../src/platform.ts"

const [input = "dist", output = "checksums.json"] = Deno.args
const expected = new Set(releasePlatforms.map(({ asset }) => asset))
const found = new Map<string, string>()

async function collect(directory: string) {
  for await (const entry of Deno.readDir(directory)) {
    const path = `${directory}/${entry.name}`
    if (entry.isDirectory) {
      await collect(path)
    } else if (/\.(dll|so|dylib)$/.test(entry.name)) {
      if (!entry.isFile || !expected.has(entry.name) || found.has(entry.name)) {
        throw new Error(`Unexpected or duplicate release asset: ${path}`)
      }
      found.set(entry.name, path)
    }
  }
}

await collect(input)
const checksums: Record<string, string> = {}
for (const asset of [...expected].sort()) {
  const path = found.get(asset)
  if (!path) throw new Error(`Missing release asset: ${asset}`)
  const bytes = await Deno.readFile(path)
  const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", bytes))
  checksums[asset] = Array.from(
    digest,
    (value) => value.toString(16).padStart(2, "0"),
  ).join("")
}
await Deno.writeTextFile(output, JSON.stringify(checksums, null, 2) + "\n")
