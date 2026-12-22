# Week 3 phone-access smoke test on GitHub Actions windows-latest.
# Starts the real WinAssist (debug build, for the pairing-link hook) with phone
# access over a real Cloudflare quick tunnel, then drives the phone web app in a
# phone-sized Chromium over the internet: pair, chat, approve, reconnect, live
# screen with remote control. Falls back to LAN mode if the tunnel can't start.
param([string]$Exe = "target\debug\winassist.exe", [string]$Out = "screenshots\phone")
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
New-Item -ItemType Directory -Force $Out | Out-Null
function Shot($name) {
  $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
  $bmp = New-Object System.Drawing.Bitmap $b.Width, $b.Height
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size)
  $bmp.Save((Join-Path $Out "$name.png"), [System.Drawing.Imaging.ImageFormat]::Png)
  $g.Dispose(); $bmp.Dispose()
}

$dl = Join-Path $env:USERPROFILE "Downloads"
New-Item -ItemType Directory -Force $dl | Out-Null
Set-Content (Join-Path $dl "old-installer.exe") "not really an installer"
$cfgDir = Join-Path $env:APPDATA "WinAssist"
New-Item -ItemType Directory -Force $cfgDir | Out-Null
Copy-Item target\release\*.dll (Split-Path $Exe) -ErrorAction SilentlyContinue  # Mesa GL

$mock = Start-Process python -ArgumentList "tools\ui-smoke\mock_model.py" -PassThru -WindowStyle Hidden
$mode = "tunnel"
foreach ($transport in @("cloudflare", "lan")) {
  "{""provider"":{""kind"":""custom"",""base_url"":""http://127.0.0.1:18090/v1"",""model"":""scripted-test-model"",""reasoning"":""off""},""voice"":{""service"":""custom"",""base_url"":""http://127.0.0.1:18091/v1""},""remote"":{""enabled"":true,""transport"":""$transport"",""port"":18766,""allow_control"":true}}" | Set-Content (Join-Path $cfgDir "config.json")
  $link = Join-Path $env:TEMP "pair-link.txt"; Remove-Item $link -ErrorAction SilentlyContinue
  $env:WINASSIST_DEV_PAIR_LINK_FILE = $link
  Remove-Item (Join-Path $cfgDir "winassist.log") -ErrorAction SilentlyContinue
  $app = Start-Process $Exe -PassThru
  # The app itself waits up to 120 s for a new address, on top of the download.
  for ($i = 0; $i -lt 200 -and -not (Test-Path $link); $i++) { Start-Sleep -Seconds 1 }
  $dead = [bool](Select-String -Path (Join-Path $cfgDir "winassist.log") -Pattern "did not answer in time" -Quiet -ErrorAction SilentlyContinue)
  if ((Test-Path $link) -and -not $dead) { $mode = $transport; break }
  Write-Host "no pairing link with transport=$transport"
  Get-Content (Join-Path $cfgDir "winassist.log") -ErrorAction SilentlyContinue | Select-Object -Last 20
  Stop-Process -Id $app.Id -ErrorAction SilentlyContinue; Start-Sleep -Seconds 2
}
if (-not (Test-Path $link)) { Write-Host "phone access never came online"; exit 1 }
$url = Get-Content $link -Raw
if ($mode -ne "cloudflare") { Write-Host "::warning::Phone access was tested in Wi-Fi mode only: no tunnel address went live within 2 minutes." }
Write-Host "mode: $mode, link host: $(([uri]$url).Host)"
Start-Sleep -Seconds 5  # let the tunnel's DNS settle

Push-Location tools\remote-smoke
npm install --no-audit --no-fund playwright@1 | Out-Null
npx playwright install chromium | Out-Null
Pop-Location
$env:NODE_PATH = (Resolve-Path tools\remote-smoke\node_modules).Path
node tools\remote-smoke\phone.cjs $url $Out
$code = $LASTEXITCODE
Shot "desktop-after-phone"
Write-Host "installer still there: $(Test-Path (Join-Path $dl 'old-installer.exe')) (expected False: the phone approved the delete)"

# Operate Notepad from the phone: a task, a denied Alt+F4, shortcuts, typing,
# and Sky's fix-and-replace. Notepad windows left by earlier smoke steps on this
# VM would be picked instead of the one the task opens, so close them.
function NewLink {
  Remove-Item $link; for ($i = 0; $i -lt 30 -and -not (Test-Path $link); $i++) { Start-Sleep -Seconds 1 }
  return (Get-Content $link -Raw)
}
if ($env:GITHUB_ACTIONS) { Stop-Process -Name notepad -Force -ErrorAction SilentlyContinue }
$env:WINDOWS = "1"
node tools\remote-smoke\control.cjs (NewLink) (Join-Path $Out "control")
$code3 = $LASTEXITCODE
Shot "desktop-after-phone-control"
Add-Type @"
using System; using System.Text; using System.Runtime.InteropServices;
public static class NP {
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern IntPtr FindWindowEx(IntPtr p, IntPtr a, string cls, string title);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern IntPtr SendMessage(IntPtr h, int msg, IntPtr w, StringBuilder l);
  public static string Text(IntPtr top) {
    IntPtr e = FindWindowEx(top, IntPtr.Zero, "Edit", null);
    if (e == IntPtr.Zero) e = FindWindowEx(top, IntPtr.Zero, "RichEditD2DPT", null);
    var sb = new StringBuilder(4096); SendMessage(e, 0x000D, (IntPtr)4096, sb); return sb.ToString();
  }
}
"@
$np = Get-Process notepad -ErrorAction SilentlyContinue | Select-Object -First 1
$npText = if ($np) { [NP]::Text($np.MainWindowHandle).Trim() } else { "(Notepad is not running)" }
Write-Host "Notepad now contains: $npText"
$npOk = ($npText -eq "Hey, can you send me the report by tomorrow? Thanks.")
if ($env:GITHUB_ACTIONS) { Stop-Process -Name notepad -Force -ErrorAction SilentlyContinue }

# Phone Settings screen: change Windows settings and WinAssist settings from
# the phone, then check the registry and config.json on the PC.
$url2 = NewLink
$extra = Join-Path $env:USERPROFILE "PhoneAdded"; New-Item -ItemType Directory -Force $extra | Out-Null
node tools\remote-smoke\phone-settings.cjs $url2 (Join-Path $Out "settings") $extra
$code2 = $LASTEXITCODE
Start-Sleep -Seconds 2
Shot "desktop-after-phone-settings"
$p = Get-ItemProperty "HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"
$adv = Get-ItemProperty "HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced"
$wall = (Get-ItemProperty "HKCU:\Control Panel\Desktop").WallPaper
$cfg = Get-Content (Join-Path $cfgDir "config.json") -Raw | ConvertFrom-Json
$checks = [ordered]@{
  "app operated from phone (Notepad text)" = $npOk
  "dark mode set from phone" = ($p.AppsUseLightTheme -eq 0)
  "taskbar left set from phone" = ($adv.TaskbarAl -eq 0)
  "phone photo is the wallpaper" = ($wall -like "*\wallpapers\phone-*.jpg")
  "model changed from phone" = ($cfg.provider.model -eq "phone-picked-model")
  "folder added from phone" = (@($cfg.allowed_roots) -contains $extra)
  "phone access settings untouched" = ($cfg.remote.allow_control -eq $true -and $cfg.remote.enabled -eq $true)
}
$checks.GetEnumerator() | ForEach-Object { Write-Host ("{0}: {1}" -f $_.Key, $_.Value) }
$failed = @($checks.GetEnumerator() | Where-Object { -not $_.Value }).Count
if ($env:GITHUB_STEP_SUMMARY) {
  "`n### Phone Settings screen`n`n| check | pass |`n|---|---|" | Add-Content $env:GITHUB_STEP_SUMMARY
  $checks.GetEnumerator() | ForEach-Object { "| $($_.Key) | $($_.Value) |" | Add-Content $env:GITHUB_STEP_SUMMARY }
}
$checks.GetEnumerator() | ForEach-Object { "| $($_.Key) | $($_.Value) |" } | Set-Content (Join-Path $Out "settings-checks.md")

# Speak into the phone (browser microphone fed by a WAV) over the same tunnel;
# Whisper transcribes on the PC side. Browsers need https for the microphone,
# so there is nothing to test in LAN mode.
$code4 = 0
$say = Join-Path $env:TEMP "voice-say.wav"
if ($mode -eq "cloudflare" -and (Test-Path $say)) {
  $sayPhone = Join-Path $env:TEMP "voice-say-phone.wav"
  python tools\voice-smoke\pad.py $say $sayPhone 1 4
  $stt = Start-Process python -ArgumentList "-u", "tools\voice-smoke\stt_server.py", "--whisper", "base.en" -RedirectStandardOutput "$env:TEMP\stt-phone.log" -PassThru -WindowStyle Hidden
  for ($i = 0; $i -lt 90 -and -not ((Get-Content "$env:TEMP\stt-phone.log" -ErrorAction SilentlyContinue) -match "READY"); $i++) { Start-Sleep -Seconds 1 }
  $env:EXPECT_APPROVAL = "1"  # the settings test turned on "ask before every change"
  node tools\voice-smoke\phone-voice.cjs (NewLink) $sayPhone $Out
  $code4 = $LASTEXITCODE
  Get-Content "$env:TEMP\stt-phone.log"
  Stop-Process -Id $stt.Id -ErrorAction SilentlyContinue
} else { Write-Host "SKIP phone voice (mode $mode)" }

Get-Content (Join-Path $cfgDir "winassist.log") -ErrorAction SilentlyContinue | Select-Object -Last 25
if ($env:GITHUB_STEP_SUMMARY) { "## Phone access`n`nTransport: **$mode**. Playwright exit code: $code." | Add-Content $env:GITHUB_STEP_SUMMARY }
Stop-Process -Id $app.Id -ErrorAction SilentlyContinue
Stop-Process -Id $mock.Id -ErrorAction SilentlyContinue
if ($code -ne 0 -or $code2 -ne 0 -or $code3 -ne 0 -or $code4 -ne 0 -or $failed -gt 0) { Write-Host "phone flow exit $code, settings flow exit $code2, control flow exit $code3, voice flow exit $code4, failed checks $failed"; exit 1 }
if (Test-Path (Join-Path $dl 'old-installer.exe')) { Write-Host "delete approved on the phone did not happen"; exit 1 }
