[CmdletBinding()]
param(
  [string]$CrateDir = "ffi",
  [string]$CrateName = "deno_mmap_ffi",
  [string[]]$Targets = @("x86_64-pc-windows-msvc"),
  [ValidateSet("release", "debug")]
  [string]$Configuration = "release",
  [string]$OutDir = "dist",
  [string]$Features = "",
  [string]$WindowsFeature = "windows",
  [switch]$SkipRustup
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"
$PSNativeCommandUseErrorActionPreference = $true

$platformsPath = Join-Path $PSScriptRoot "../src/platforms.json"
$platforms = (Get-Content -Raw -LiteralPath $platformsPath | ConvertFrom-Json).include
$manifest = (Resolve-Path -LiteralPath (Join-Path $CrateDir "Cargo.toml")).Path
$targetDir = Join-Path (Split-Path -Parent $manifest) "target"
New-Item -ItemType Directory -Path $OutDir -Force | Out-Null

foreach ($target in $Targets) {
  $platform = $platforms | Where-Object target -EQ $target
  if (-not $platform) { throw "Unsupported release target: $target" }
  if (-not $SkipRustup) { rustup target add $target }

  $cargoArgs = @(
    "build", "--locked", "--manifest-path", $manifest,
    "--target-dir", $targetDir, "--target", $target
  )
  if ($Configuration -eq "release") { $cargoArgs += "--release" }
  $featureList = @($Features)
  if ($platform.os -eq "windows") { $featureList += $WindowsFeature }
  $featureList = $featureList | Where-Object { $_.Trim() }
  if ($featureList) { $cargoArgs += @("--features", ($featureList -join ",")) }
  & cargo @cargoArgs

  $binary = switch ($platform.os) {
    "windows" { "$CrateName.dll" }
    "linux" { "lib$CrateName.so" }
    "darwin" { "lib$CrateName.dylib" }
  }
  $source = Join-Path $targetDir $target $Configuration $binary
  $destination = Join-Path $OutDir $platform.asset
  Copy-Item -LiteralPath $source -Destination $destination -Force
  Get-Item -LiteralPath $destination | Select-Object -ExpandProperty FullName
}
