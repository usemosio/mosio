# Install the native `mosio` on Windows (no Node needed): download the platform archive from GitHub Releases, check its SHA-256
# against the release's SHA256SUMS, unpack it, put `mosio` on the user PATH and run `mosio setup`.
# The archive is the same content as the @usemosio/cli-win32-x64 npm package (bin\mosio.exe, the toolchain lock, the kit, the
# built Studio); mosio finds them next to its executable, so they stay together.
#   irm https://mosio.me/install.ps1 | iex
# (mosio.me/install.ps1 serves this file from the main branch of usemosio/mosio, as plain text)
# $env:MOSIO_VERSION = "v0.1.0"   a release tag (default: the version npm calls latest, else the latest GitHub release)
# $env:MOSIO_INSTALL_DIR          parent of the kit (default: %LOCALAPPDATA%\mosio); the archive is unpacked into its kit\ subdirectory
#                                 (only that subdirectory is ever replaced) and kit\bin goes on PATH
# $env:MOSIO_SKIP_SETUP = "1"     only install, skip `mosio setup`
# $env:MOSIO_REQUIRE_SIGNATURE = "1"  stop unless the release's signature is checked (needs gh or cosign)
# Signature: a release made by the release workflow carries mosio.sigstore.json, a keyless Sigstore build-provenance attestation
# of its archives. With `gh` (signed in) or `cosign` installed the archive is checked against it and a mismatch stops the
# install; without either only the SHA-256 is checked, and a note says so.
$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"
# Windows PowerShell 5.1 may default to TLS 1.0/1.1, which GitHub refuses
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

# Run a native command for its exit code only. Windows PowerShell 5.1 turns the stderr of a redirected native command into
# errors, which $ErrorActionPreference = "Stop" makes fatal: `gh auth status` (not signed in) and cosign ("Verified OK")
# both write to stderr.
function Invoke-Quiet([string]$exe, [string[]]$argv) {
  $eap = $ErrorActionPreference
  $ErrorActionPreference = "Continue"
  try { & $exe @argv *> $null } finally { $ErrorActionPreference = $eap }
  $LASTEXITCODE
}

$repo = "usemosio/mosio"
$asset = "mosio-win32-x64.zip"
$root = if ($env:MOSIO_INSTALL_DIR) { $env:MOSIO_INSTALL_DIR } else { Join-Path $env:LOCALAPPDATA "mosio" }
$root = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($root)   # relative to Get-Location, not the process dir
$kit = Join-Path $root "kit"
$version = $env:MOSIO_VERSION
if (-not $version) {
  # the version npm calls latest (GitHub's "latest release" ignores prereleases); when that release has no assets here,
  # the download below falls back to GitHub's latest release
  try { $version = (Invoke-RestMethod "https://registry.npmjs.org/@usemosio%2fcli/latest").version } catch { $version = $null }
  $fromNpm = [bool]$version
} else { $fromNpm = $false }
if ($version -and -not $version.StartsWith("v")) { $version = "v$version" }
$base = if ($version) { "https://github.com/$repo/releases/download/$version" } else { "https://github.com/$repo/releases/latest/download" }

$tmp = Join-Path ([IO.Path]::GetTempPath()) ("mosio-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $tmp | Out-Null
try {
  Write-Host "mosio: downloading $asset $version"
  try { Invoke-WebRequest "$base/$asset" -OutFile (Join-Path $tmp $asset) }
  catch {
    if (-not $fromNpm) { throw }
    Write-Host "mosio: $version has no $asset here; using the latest GitHub release"
    $version = ""; $base = "https://github.com/$repo/releases/latest/download"
    Invoke-WebRequest "$base/$asset" -OutFile (Join-Path $tmp $asset)
  }
  Invoke-WebRequest "$base/SHA256SUMS" -OutFile (Join-Path $tmp "SHA256SUMS")

  $line = Get-Content (Join-Path $tmp "SHA256SUMS") | Where-Object { ($_ -split "\s+", 2)[1] -in @($asset, "*$asset") } | Select-Object -First 1
  if (-not $line) { throw "mosio: $asset is not listed in SHA256SUMS" }
  $want = ($line -split "\s+")[0].ToLower()
  $got = (Get-FileHash (Join-Path $tmp $asset) -Algorithm SHA256).Hash.ToLower()
  if ($got -ne $want) { throw "mosio: SHA-256 mismatch for ${asset}: got $got, SHA256SUMS says $want" }

  # the checksum only proves the download is whole; the attestation proves this repository's release workflow built it
  $zip = Join-Path $tmp $asset
  $bundle = Join-Path $tmp "mosio.sigstore.json"
  $signed = $null
  $hasBundle = $true
  try { Invoke-WebRequest "$base/mosio.sigstore.json" -OutFile $bundle } catch { $hasBundle = $false }
  if ($hasBundle) {
    $gh = Get-Command gh -ErrorAction SilentlyContinue
    $cosign = Get-Command cosign -ErrorAction SilentlyContinue
    if ($gh -and (Invoke-Quiet $gh.Source @("auth", "status")) -ne 0) { $gh = $null }
    if ($gh) {
      if ((Invoke-Quiet $gh.Source @("attestation", "verify", $zip, "--repo", $repo, "--signer-workflow", "$repo/.github/workflows/npm-package.yml", "--bundle", $bundle)) -ne 0) { throw "mosio: $asset does not match the release's signature (gh attestation verify failed); not installing" }
      $signed = "gh"
    } elseif ($cosign) {
      if ((Invoke-Quiet $cosign.Source @("verify-blob-attestation", "--bundle", $bundle, "--type", "slsaprovenance1",
          "--certificate-oidc-issuer", "https://token.actions.githubusercontent.com",
          "--certificate-identity-regexp", "^https://github\.com/$repo/\.github/workflows/npm-package\.yml@refs/(heads/main|tags/v.*)$", $zip)) -ne 0) { throw "mosio: $asset does not match the release's signature (cosign verify-blob-attestation failed); not installing" }
      $signed = "cosign"
    }
  }
  if ($signed) { Write-Host "mosio: signature checked ($signed)" }
  elseif ($env:MOSIO_REQUIRE_SIGNATURE -eq "1") { throw "mosio: MOSIO_REQUIRE_SIGNATURE=1 but the signature could not be checked (no mosio.sigstore.json on the release, or neither gh nor cosign is installed)" }
  else { Write-Host "mosio: SHA-256 checked (install gh or cosign to also check the release signature)" }

  # stage next to the final place (same drive, so the swap is a rename), and leave the old kit alone until the new one is complete
  New-Item -ItemType Directory -Path $root -Force | Out-Null
  $stage = Join-Path $root ("kit.new-" + [guid]::NewGuid().ToString("N"))
  $old = Join-Path $root ("kit.old-" + [guid]::NewGuid().ToString("N"))
  try {
    Expand-Archive -LiteralPath (Join-Path $tmp $asset) -DestinationPath $stage -Force
    if (-not (Test-Path -LiteralPath (Join-Path $stage "bin\mosio.exe"))) { throw "mosio: $asset has no bin\mosio.exe" }
    $hadOld = Test-Path -LiteralPath $kit
    if ($hadOld) { Move-Item -LiteralPath $kit -Destination $old }   # fails (old kit untouched) while a file in it is locked, e.g. a running mosio-agent.exe
    try {
      Move-Item -LiteralPath $stage -Destination $kit
    } catch {
      if ($hadOld -and -not (Test-Path -LiteralPath $kit)) { Move-Item -LiteralPath $old -Destination $kit }   # put the old kit back
      throw
    }
  } finally {
    if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force -ErrorAction SilentlyContinue }
  }
  if (Test-Path -LiteralPath $old) { Remove-Item -LiteralPath $old -Recurse -Force -ErrorAction SilentlyContinue }
  Write-Host "mosio: installed $kit\bin\mosio.exe"
} finally {
  Remove-Item $tmp -Recurse -Force -ErrorAction SilentlyContinue
}

$dir = Join-Path $kit "bin"
# the previous installer put a bare mosio.exe in %LOCALAPPDATA%\mosio\bin and added that directory to PATH: retire it, so a plain `mosio` is the new one
$oldBin = Join-Path $env:LOCALAPPDATA "mosio\bin"
$oldExe = Join-Path $oldBin "mosio.exe"
if (Test-Path -LiteralPath $oldExe) { Remove-Item -LiteralPath $oldExe -Force -ErrorAction SilentlyContinue }
$userPath = [Environment]::GetEnvironmentVariable("Path", "User")
$entries = @()
if ($userPath) { $entries = @($userPath -split ";" | Where-Object { $_ -ne "" }) }
$kept = @($entries | Where-Object { $_.TrimEnd("\") -ne $oldBin.TrimEnd("\") -and $_.TrimEnd("\") -ne $dir.TrimEnd("\") })
$newPath = (@($dir) + $kept) -join ";"
if ($newPath -ne $userPath) {
  [Environment]::SetEnvironmentVariable("Path", $newPath, "User")
  Write-Host "mosio: put $dir first on your PATH (new terminals pick it up)"
}
$env:Path = "$dir;" + (($env:Path -split ";" | Where-Object { $_ -ne "" -and $_.TrimEnd("\") -ne $oldBin.TrimEnd("\") -and $_.TrimEnd("\") -ne $dir.TrimEnd("\") }) -join ";")

if ($env:MOSIO_SKIP_SETUP -ne "1") { & (Join-Path $dir "mosio.exe") setup }
