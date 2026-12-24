# Turn a built winassist.exe into release files: sign it (if set up), build the
# installer, sign that, then write the signed update manifest (if there is a key).
# Used by the release workflow and by the update test, so both take the same path.
param(
  [Parameter(Mandatory)][string]$Version,
  [Parameter(Mandatory)][string]$Out,
  # Folder address the installer will be downloaded from.
  [Parameter(Mandatory)][string]$BaseUrl,
  [string]$Exe = "target\release\winassist.exe",
  [string]$Notes = "",
  [string]$UpdateTool = "target\release\update-tool.exe"
)
$ErrorActionPreference = "Stop"
$root = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path
New-Item -ItemType Directory -Force $Out | Out-Null
$Out = (Resolve-Path $Out).Path; $Exe = (Resolve-Path $Exe).Path
$signing = [bool]($env:WINASSIST_SIGN_THUMBPRINT -or $env:WINASSIST_SIGN_COMMAND)

$built = (Get-Item $Exe).VersionInfo.ProductVersion
if ($built -ne $Version) { throw "winassist.exe is version $built, not $Version" }
# A DLL from the Visual C++ Redistributable is missing on many PCs (see .cargo/config.toml).
$text = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($Exe))
if ($text -match "(?i)(vcruntime|msvcp)140\w*\.dll") { throw "winassist.exe needs $($Matches[0]), which many PCs don't have" }
& "$PSScriptRoot\sign.ps1" $Exe

$iscc = Get-Command iscc -ErrorAction SilentlyContinue | Select-Object -First 1 -ExpandProperty Source
if (-not $iscc) { $iscc = "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe" }
if (-not (Test-Path $iscc)) { choco install innosetup -y --no-progress | Out-Null }
$opts = @("/Q", "/DAppVersion=$Version", "/DExe=$Exe", "/O$Out")
if ($signing) {
  # In Inno's sign commands $q is a quote and $f the (quoted) file.
  $opts += @("/DSign", "/Srelease=powershell.exe -NoProfile -ExecutionPolicy Bypass -File `$q$PSScriptRoot\sign.ps1`$q `$f")
}
& $iscc @opts (Join-Path $root "installer\winassist.iss")
if ($LASTEXITCODE -ne 0) { throw "Inno Setup failed ($LASTEXITCODE)" }

$name = "WinAssist-Setup-$Version.exe"
$setup = Join-Path $Out $name
if ($env:WINASSIST_UPDATE_KEY) {
  $toolArgs = @("manifest", $setup, $Version, "$BaseUrl/$name", $Out)
  if ($Notes) { $toolArgs += $Notes }
  & $UpdateTool @toolArgs
  if ($LASTEXITCODE -ne 0) { throw "could not write the update manifest" }
} else {
  Write-Host "no update key: installed copies will not be offered this version"
}
"$((Get-FileHash $setup -Algorithm SHA256).Hash.ToLower())  $name" | Set-Content (Join-Path $Out "SHA256SUMS.txt") -Encoding ascii
Get-ChildItem $Out | ForEach-Object { Write-Host "  $($_.Name)  $($_.Length)" }
