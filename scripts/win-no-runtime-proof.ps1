# Prove that an unpacked Windows package runs on a Windows without the Visual C++ runtime: start every program and render
# a small video with mnext. For a Windows container (npm-package.yml), as Windows machines of CI have the runtime.
#
#   scripts\win-no-runtime-proof.ps1 <folder of the package>
param([Parameter(Mandatory)][string]$Package)
$ErrorActionPreference = "Continue"
# not the *_clr0400.dll there, which are .NET Framework's own copies under another name
$have = @("msvcp140", "vcruntime140", "vcruntime140_1" | Where-Object { Test-Path "$env:windir\System32\$_.dll" })
if ($have) { Write-Host "FAIL this Windows has the runtime: $($have -join ', ')"; exit 1 }
Write-Host "no msvcp140, vcruntime140 or vcruntime140_1 in $env:windir\System32"
$bin = Join-Path $Package "bin"
$env:LOCALAPPDATA = Join-Path $env:TEMP "mosio-proof"
New-Item -ItemType Directory -Force $env:LOCALAPPDATA | Out-Null
Set-Location $env:LOCALAPPDATA
$script:failed = 0
function Step([string]$name, [string[]]$arguments, [string]$program = "mosio.exe") {
  $out = & (Join-Path $bin $program) @arguments | Out-String
  $ok = $LASTEXITCODE -eq 0
  if (-not $ok) { $script:failed++ }
  Write-Host ("{0} {1}: exit 0x{2:X}" -f $(if ($ok) { "PASS" } else { "FAIL" }), $name, $LASTEXITCODE)
  Write-Host $out.Substring(0, [Math]::Min(1500, $out.Length))
  $out
}
Step "mosio --version" @("--version") | Out-Null
Step "mosio-agent --version" @("--version") "mosio-agent.exe" | Out-Null
Step "mosio setup" @("setup") | Out-Null
Step "mosio init" @("init", ".\v") | Out-Null
$json = Step "mosio render with mnext" @("render", ".\v", "--engine", "mnext", "-o", "v.mp4")
if ($json -notmatch '"engine":\s*"mnext"' -or -not (Test-Path v.mp4) -or (Get-Item v.mp4).Length -lt 1000) { Write-Host "FAIL no video drawn by mnext"; $script:failed++ }
else { Write-Host "PASS v.mp4, $((Get-Item v.mp4).Length) bytes, drawn by mnext" }
exit [int]($script:failed -gt 0)
