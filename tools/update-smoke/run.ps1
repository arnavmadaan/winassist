# Auto-update and code-signing test on windows-latest, with a throwaway update
# key and a self-signed certificate: install 0.1.0, offer it an update signed
# with the wrong key (must be ignored), then 0.1.1 signed with the right one,
# click "Restart to update", and check that 0.1.1 is installed and running.
param([string]$Out = "screenshots\update", [int]$Port = 18099)
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Windows.Forms, System.Drawing, UIAutomationClient, UIAutomationTypes
New-Item -ItemType Directory -Force $Out | Out-Null
function Shot($name) {
  $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
  $bmp = New-Object System.Drawing.Bitmap $b.Width, $b.Height
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size)
  $bmp.Save((Join-Path $Out "$name.png"), [System.Drawing.Imaging.ImageFormat]::Png)
  $g.Dispose(); $bmp.Dispose()
}
$results = [ordered]@{}
function Check($name, $ok) { $results[$name] = [bool]$ok; Write-Host ("{0}: {1}" -f $name, [bool]$ok) }
function Until($seconds, $test) {
  for ($i = 0; $i -lt $seconds * 2; $i++) { if (& $test) { return $true }; Start-Sleep -Milliseconds 500 }
  return $false
}
function Run($what, $block) { & $block; if ($LASTEXITCODE -ne 0) { throw "$what failed ($LASTEXITCODE)" } }

# --- build two versions that trust a throwaway key ---
Run "update-tool" { cargo build -p assistant-update --bin update-tool }
$tool = "target\debug\update-tool.exe"
function NewKey { $k = @{}; & $tool keygen | ForEach-Object { $n, $v = $_ -split "=", 2; $k[$n] = $v }; $k }
$good = NewKey; $wrong = NewKey
$base = "http://127.0.0.1:$Port"
$env:WINASSIST_UPDATE_FEED = "$base/latest.json"
$env:WINASSIST_UPDATE_PUBKEY = $good.public

$cert = New-SelfSignedCertificate -Type CodeSigningCert -Subject "CN=WinAssist update test" -CertStoreLocation Cert:\CurrentUser\My
$cer = Join-Path $env:TEMP "winassist-test.cer"
Export-Certificate -Cert $cert -FilePath $cer | Out-Null
Import-Certificate -FilePath $cer -CertStoreLocation Cert:\LocalMachine\Root | Out-Null
$env:WINASSIST_SIGN_THUMBPRINT = $cert.Thumbprint
$env:WINASSIST_SIGN_TIMESTAMP = "none"

$notes = Join-Path $env:TEMP "notes.txt"; "Test release" | Set-Content $notes
function Package($version, $dir, $key) {
  $env:WINASSIST_UPDATE_KEY = $key
  & tools\release\package.ps1 -Version $version -Out $dir -BaseUrl $base -Exe target\debug\winassist.exe -UpdateTool $tool -Notes $notes
}
$work = Join-Path $env:TEMP "winassist-update"; New-Item -ItemType Directory -Force $work | Out-Null
$old = "$work\old"; $bad = "$work\bad"; $new = "$work\new"; $www = "$work\www"
New-Item -ItemType Directory -Force $www | Out-Null
$env:WINASSIST_BUILD_VERSION = "0.1.0"
Run "build 0.1.0" { cargo build -p assistant-app }
Package "0.1.0" $old $good.private
$env:WINASSIST_BUILD_VERSION = "0.1.1"
Run "build 0.1.1" { cargo build -p assistant-app }
Package "0.1.1" $new $good.private
Package "0.1.1" $bad $wrong.private

# --- install 0.1.0 ---
Get-Process winassist -ErrorAction SilentlyContinue | Stop-Process -Force
$p = Start-Process "$old\WinAssist-Setup-0.1.0.exe" -ArgumentList "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/TASKS=startatlogin" -PassThru -Wait
Check "0.1.0 installed" ($p.ExitCode -eq 0)
$dir = Join-Path $env:LOCALAPPDATA "Programs\WinAssist"; $exe = "$dir\winassist.exe"
foreach ($f in "$old\WinAssist-Setup-0.1.0.exe", $exe, "$dir\unins000.exe") {
  $s = Get-AuthenticodeSignature $f
  Check "signed: $(Split-Path $f -Leaf)" ($s.Status -eq "Valid" -and $s.SignerCertificate.Thumbprint -eq $cert.Thumbprint)
}
Check "exe has a version and product name" ((Get-Item $exe).VersionInfo.ProductVersion -eq "0.1.0" -and (Get-Item $exe).VersionInfo.ProductName -eq "WinAssist")
Copy-Item target\release\*.dll $dir -ErrorAction SilentlyContinue  # Mesa GL (test only)
# The user has since switched off start at login; the update must respect that.
Remove-ItemProperty "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run" -Name WinAssist

$cfgDir = Join-Path $env:APPDATA "WinAssist"; New-Item -ItemType Directory -Force $cfgDir | Out-Null
'{"provider":{"kind":"custom","base_url":"http://127.0.0.1:18090/v1","model":"kept-after-update","reasoning":"off"}}' | Set-Content (Join-Path $cfgDir "config.json")
$log = Join-Path $cfgDir "winassist.log"; Remove-Item $log -ErrorAction SilentlyContinue
$downloads = Join-Path $cfgDir "updates"
$web = Start-Process python -ArgumentList "-m", "http.server", $Port, "--bind", "127.0.0.1", "--directory", $www -PassThru -WindowStyle Hidden

try {
  # --- an update signed by someone else is ignored ---
  Copy-Item "$bad\*" $www -Force
  $app = Start-Process $exe -PassThru
  $null = Until 40 { (Test-Path $log) -and (Select-String -Path $log -Pattern "not signed by WinAssist" -Quiet) }
  Check "wrong key: refused" (Select-String -Path $log -Pattern "not signed by WinAssist" -Quiet)
  Check "wrong key: nothing downloaded" (-not (Test-Path "$downloads\*"))
  Stop-Process -Id $app.Id -Force; Start-Sleep -Seconds 2

  # --- the real update ---
  Copy-Item "$new\*" $www -Force
  $app = Start-Process $exe -PassThru
  Check "update downloaded in the background" (Until 60 { Test-Path "$downloads\WinAssist-Setup-0.1.1.exe" })
  $AE = [System.Windows.Automation.AutomationElement]
  $byPid = New-Object System.Windows.Automation.PropertyCondition($AE::ProcessIdProperty, $app.Id)
  $byName = New-Object System.Windows.Automation.PropertyCondition($AE::NameProperty, "Restart to update")
  $script:button = $null
  $null = Until 30 {
    foreach ($w in $AE::RootElement.FindAll([System.Windows.Automation.TreeScope]::Children, $byPid)) {
      $b = $w.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $byName)
      if ($b) { $script:button = $b }
    }
    $null -ne $script:button
  }
  Check "app offers the update" ($null -ne $button)
  Start-Sleep -Seconds 1; Shot "01-update-ready"
  Check "still 0.1.0 until clicked" ((Get-Item $exe).VersionInfo.ProductVersion -eq "0.1.0")
  if ($button) { $button.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke() }
  Check "old version quit" (Until 60 { $app.HasExited })
  Check "0.1.1 installed" (Until 90 { (Test-Path $exe) -and (Get-Item $exe).VersionInfo.ProductVersion -eq "0.1.1" })
  Check "started again after updating" (Until 60 { @(Get-Process winassist -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe }).Count -eq 1 })
  Start-Sleep -Seconds 14  # long enough for its own update check
  Shot "02-after-update"
  Check "settings kept" ((Get-Content (Join-Path $cfgDir "config.json") -Raw) -like "*kept-after-update*")
  $run = (Get-ItemProperty "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run").WinAssist
  Check "start at login still off" ($null -eq $run)
  Check "used installer cleaned up" (-not (Test-Path "$downloads\WinAssist-Setup-0.1.1.exe"))
  Check "new version reports up to date" (Select-String -Path $log -Pattern "updates: UpToDate" -Quiet)
} finally {
  Get-Content $log -ErrorAction SilentlyContinue | Select-Object -Last 40
  Stop-Process -Id $web.Id -ErrorAction SilentlyContinue
}

$u = Start-Process "$dir\unins000.exe" -ArgumentList "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART" -PassThru -Wait
Check "uninstalls after an update" ($u.ExitCode -eq 0 -and (Until 15 { -not (Test-Path $exe) }))

$results.GetEnumerator() | ForEach-Object { "| $($_.Key) | $($_.Value) |" } | Set-Content (Join-Path $Out "results.md")
if ($env:GITHUB_STEP_SUMMARY) {
  "`n### Updates and signing`n`n| check | pass |`n|---|---|" | Add-Content $env:GITHUB_STEP_SUMMARY
  Get-Content (Join-Path $Out "results.md") | Add-Content $env:GITHUB_STEP_SUMMARY
}
$failed = @($results.GetEnumerator() | Where-Object { -not $_.Value }).Count
if ($failed -gt 0) { Write-Host "$failed update checks failed"; exit 1 }
