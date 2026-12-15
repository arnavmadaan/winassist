# UI smoke test on a real Windows machine (GitHub Actions windows-latest).
# Drives winassist.exe against a scripted, OpenAI-compatible stand-in model and saves screenshots.
param([string]$Exe = "target\release\winassist.exe", [string]$Out = "screenshots")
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
$wsh = New-Object -ComObject WScript.Shell
function Say($text, $wait) {
  $null = $wsh.AppActivate("WinAssist"); Start-Sleep -Milliseconds 400
  [System.Windows.Forms.SendKeys]::SendWait($text); Start-Sleep -Milliseconds 200
  [System.Windows.Forms.SendKeys]::SendWait("{ENTER}"); Start-Sleep -Seconds $wait
}

# Sample data
$docs = [Environment]::GetFolderPath("MyDocuments")
$dl = Join-Path $env:USERPROFILE "Downloads"
New-Item -ItemType Directory -Force $docs, $dl | Out-Null
Set-Content (Join-Path $docs "budget-2026.txt") "Q1 budget: rent 12000, food 6000"
Set-Content (Join-Path $docs "goa-trip.txt") "trip budget notes"
Set-Content (Join-Path $dl "old-installer.exe") "not really an installer"

# Config pointing at the scripted model
$cfgDir = Join-Path $env:APPDATA "WinAssist"
New-Item -ItemType Directory -Force $cfgDir | Out-Null
'{"provider":{"kind":"custom","base_url":"http://127.0.0.1:18090/v1","model":"scripted-test-model","reasoning":"off"}}' | Set-Content (Join-Path $cfgDir "config.json")

$mock = Start-Process python -ArgumentList "tools\ui-smoke\mock_model.py" -PassThru -WindowStyle Hidden
Start-Sleep -Seconds 2
$app = Start-Process $Exe -PassThru
Start-Sleep -Seconds 8
Shot "01-start"
if ($app.HasExited) { Write-Host "app exited with $($app.ExitCode)"; Get-Content (Join-Path $cfgDir "winassist.log") -ErrorAction SilentlyContinue; exit 1 }

Say "What's using the most memory right now?" 5
Say "Which files in Documents mention budget?" 4
Shot "02-processes-and-search"
Say "Remind me in a minute to stretch" 4
Say "Delete the old installer in Downloads" 4
Shot "03-approval"
$null = $wsh.AppActivate("WinAssist"); [System.Windows.Forms.SendKeys]::SendWait("{ESC}"); Start-Sleep -Seconds 3
Shot "04-denied"
Start-Sleep -Seconds 60
Shot "05-alarm"
# Week 2: settings through chat. theme_set needs no approval; turning Wi-Fi off is dangerous.
Say "Switch to dark mode" 5
Shot "06-dark-mode"
Say "Turn wifi off" 4
Shot "07-wifi-off-approval"
$null = $wsh.AppActivate("WinAssist"); [System.Windows.Forms.SendKeys]::SendWait("{ESC}"); Start-Sleep -Seconds 3
Write-Host "installer still there: $(Test-Path (Join-Path $dl 'old-installer.exe'))"
Get-Content (Join-Path $cfgDir "winassist.log") -ErrorAction SilentlyContinue | Select-Object -Last 30
Stop-Process -Id $app.Id -ErrorAction SilentlyContinue
Stop-Process -Id $mock.Id -ErrorAction SilentlyContinue
