# Sign one file with Authenticode, if signing is set up; otherwise do nothing.
#
#   WINASSIST_SIGN_THUMBPRINT  a certificate in the current user's store. Works
#                              for certificates on a USB token or behind a cloud
#                              signing app (e.g. Certum SimplySign).
#   WINASSIST_SIGN_COMMAND     any other tool; {file} is replaced with the path.
#                              Used instead of the thumbprint when set.
#   WINASSIST_SIGN_TIMESTAMP   timestamp server ("none" skips it, for tests).
param([Parameter(Mandatory)][string]$File)
$ErrorActionPreference = "Stop"
if ($env:WINASSIST_SIGN_COMMAND) {
  $cmd = $env:WINASSIST_SIGN_COMMAND.Replace("{file}", "`"$File`"")
  cmd /c $cmd
  if ($LASTEXITCODE -ne 0) { throw "signing command failed ($LASTEXITCODE) for $File" }
} elseif ($env:WINASSIST_SIGN_THUMBPRINT) {
  $tool = Get-Command signtool -ErrorAction SilentlyContinue | Select-Object -First 1 -ExpandProperty Source
  if (-not $tool) {
    $tool = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.*\x64\signtool.exe" |
      Sort-Object { [version]$_.Directory.Parent.Name } | Select-Object -Last 1 -ExpandProperty FullName
  }
  if (-not $tool) { throw "signtool not found; install the Windows SDK" }
  $ts = if ($env:WINASSIST_SIGN_TIMESTAMP) { $env:WINASSIST_SIGN_TIMESTAMP } else { "http://timestamp.digicert.com" }
  $opts = @("sign", "/sha1", $env:WINASSIST_SIGN_THUMBPRINT, "/fd", "SHA256", "/d", "WinAssist")
  if ($ts -ne "none") { $opts += @("/tr", $ts, "/td", "SHA256") }
  & $tool @opts $File
  if ($LASTEXITCODE -ne 0) { throw "signtool failed ($LASTEXITCODE) for $File" }
} else {
  Write-Host "signing is not set up; leaving $(Split-Path $File -Leaf) unsigned"
}
