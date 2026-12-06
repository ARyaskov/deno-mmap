import platforms from "./platforms.json" with { type: "json" }

export const releasePlatforms = platforms.include

export function assetName(): string {
  const { os, arch } = Deno.build
  const platform = releasePlatforms.find((entry) =>
    entry.os === os && entry.arch === arch
  )
  if (!platform) throw new Error(`Unsupported platform: ${os}/${arch}`)
  return platform.asset
}
