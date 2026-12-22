# Week 2 settings smoke test on a real Windows machine (GitHub Actions windows-latest).
# Runs each settings tool directly (no model) through the `tool` example, then checks the
# effect independently (registry, SystemParametersInfo) and takes desktop screenshots.
# Hardware tools (Wi-Fi, Bluetooth, brightness, often audio) have no hardware on a CI VM:
# for those the test only requires a clean, explained "unsupported" error, never a crash.
param([string]$Tool = "target\release\examples\tool.exe", [string]$Out = "screenshots\settings")
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
New-Item -ItemType Directory -Force $Out | Out-Null
$results = @()
$failures = 0

$shell = New-Object -ComObject Shell.Application
function Shot($name) {
  $shell.MinimizeAll(); Start-Sleep -Seconds 2
  $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
  $bmp = New-Object System.Drawing.Bitmap $b.Width, $b.Height
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size)
  $bmp.Save((Join-Path $Out "$name.png"), [System.Drawing.Imaging.ImageFormat]::Png)
  $g.Dispose(); $bmp.Dispose()
}

function Run($name, $json) {
  $raw = & $Tool $name $json 2>&1 | Out-String
  try { $r = $raw | ConvertFrom-Json } catch { $r = [pscustomobject]@{ ok = $false; error = "not JSON: $raw" } }
  Write-Host "$name $json -> $($raw.Trim())"
  return $r
}

# expect: "ok" (must succeed), "unsupported" (must fail with a clear message), "either", "reject" (assess must refuse)
function Check($label, $name, $json, $expect, [scriptblock]$verify) {
  $r = Run $name $json
  $pass = $true; $note = ""
  switch ($expect) {
    "ok" { $pass = [bool]$r.ok; if (-not $pass) { $note = $r.error } }
    "reject" { $pass = (-not $r.ok) -and ($r.stage -eq "assess"); $note = $r.error }
    "unsupported" { $pass = (-not $r.ok) -and ($r.error -match "not (supported|available)|no .*(adapter|radio|device|screen)|unavailable"); $note = $r.error }
    "either" { $pass = $r.ok -or ($r.error -match "not (supported|available)|no |unavailable|refused|Denied|not allowed"); $note = if ($r.ok) { "ok" } else { $r.error } }
  }
  if ($pass -and $r.ok -and $verify) {
    try { $v = & $verify $r; if ($v -ne $true) { $pass = $false; $note = "verification failed: $v" } }
    catch { $pass = $false; $note = "verification error: $_" }
  }
  if (-not $pass) { $script:failures++ }
  $script:results += [pscustomobject]@{ check = $label; tool = $name; expect = $expect; pass = $pass; note = "$note" }
}

$P = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"
$D = "HKCU:\Software\Microsoft\Windows\DWM"
$A = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced"
function Reg($path, $name) { (Get-ItemProperty -Path $path -Name $name -ErrorAction SilentlyContinue).$name }

# A test wallpaper in Pictures (inside the default allowed folder).
$pics = [Environment]::GetFolderPath("MyPictures"); New-Item -ItemType Directory -Force $pics | Out-Null
$img = Join-Path $pics "winassist-test-wallpaper.png"
$bmp = New-Object System.Drawing.Bitmap 1280, 720
$g = [System.Drawing.Graphics]::FromImage($bmp)
$brush = New-Object System.Drawing.Drawing2D.LinearGradientBrush((New-Object System.Drawing.Point 0,0), (New-Object System.Drawing.Point 1280,720), [System.Drawing.Color]::FromArgb(255,20,40,90), [System.Drawing.Color]::FromArgb(255,200,90,40))
$g.FillRectangle($brush, 0, 0, 1280, 720)
$g.DrawString("WinAssist wallpaper_set", (New-Object System.Drawing.Font "Segoe UI", 48), [System.Drawing.Brushes]::White, 60, 300)
$bmp.Save($img, [System.Drawing.Imaging.ImageFormat]::Png); $g.Dispose(); $bmp.Dispose()

Shot "00-before"

Check "read personalisation" "personalization_get" '{}' "ok" { param($r) if ($r.result.theme.apps) { $true } else { "no theme in result" } }
Check "dark mode" "theme_set" '{"mode":"dark"}' "ok" { param($r) if ((Reg $P AppsUseLightTheme) -eq 0 -and (Reg $P SystemUsesLightTheme) -eq 0) { $true } else { "registry still light" } }
Check "accent colour" "accent_color_set" '{"color":"#E81123","show_on_start_and_taskbar":true,"show_on_title_bars":true}' "ok" { param($r) $v = [int64](Reg $D AccentColor); if ($v -lt 0) { $v += 4294967296 }; if ($v -eq 4280488424) { $true } else { "AccentColor=$v" } }
Check "bad colour rejected" "accent_color_set" '{"color":"reddish"}' "reject" $null
Check "wallpaper" "wallpaper_set" ("{""path"":""Pictures/winassist-test-wallpaper.png"",""style"":""fill""}") "ok" { param($r) $w = (Get-ItemProperty "HKCU:\Control Panel\Desktop").WallPaper; if ($w -like "*winassist-test-wallpaper.png") { $true } else { "WallPaper=$w" } }
Check "wallpaper outside allowed folders rejected" "wallpaper_set" '{"path":"C:\\Windows\\System32\\cmd.exe"}' "reject" $null
Check "taskbar left + task view off" "taskbar_set" '{"alignment":"left","show_task_view_button":false}' "ok" { param($r) if ((Reg $A TaskbarAl) -eq 0 -and (Reg $A ShowTaskViewButton) -eq 0) { $true } else { "TaskbarAl=$(Reg $A TaskbarAl)" } }
Check "taskbar auto-hide" "taskbar_set" '{"auto_hide":true}' "ok" { param($r) if ($r.result.taskbar.auto_hide -eq $true) { $true } else { "auto_hide not reported on" } }
Shot "01-dark-accent-wallpaper-taskbar"
Check "taskbar auto-hide off" "taskbar_set" '{"auto_hide":false}' "ok" { param($r) if ($r.result.taskbar.auto_hide -eq $false) { $true } else { "auto_hide still on" } }
Check "toggle back to light" "theme_set" '{"mode":"toggle"}' "ok" { param($r) if ((Reg $P AppsUseLightTheme) -eq 1) { $true } else { "still dark" } }
Shot "02-light"
Check "volume read" "volume_get" '{}' "either" $null
Check "volume set 35" "volume_set" '{"level":35}' "either" { param($r) if ($r.result.level -eq 35) { $true } else { "level=$($r.result.level)" } }
Check "volume out of range rejected" "volume_set" '{"level":150}' "reject" $null
Check "brightness read" "brightness_get" '{}' "either" $null
Check "wifi list" "wifi_list" '{"scan":false}' "either" $null
Check "bluetooth list" "bluetooth_list" '{}' "either" $null
Check "bluetooth connect without the device" "bluetooth_connect" '{"device":"no such headphones"}' "either" { param($r) "should have failed" }
Check "bluetooth radio" "radio_set" '{"radio":"bluetooth","on":true}' "either" $null
Check "settings page" "settings_open" '{"page":"display"}' "ok" $null
Shot "03-settings-app"
Get-Process SystemSettings -ErrorAction SilentlyContinue | Stop-Process -ErrorAction SilentlyContinue

# "Task Manager" is a Start menu name, not a program name (taskmgr).
Check "open a Start menu app by name" "app_open" '{"target":"Task Manager"}' "ok" { param($r) Start-Sleep -Seconds 3; $n = @(Get-Process Taskmgr -ErrorAction SilentlyContinue).Count; if ($n -ge 1) { $true } else { "Taskmgr not running" } }
Get-Process Taskmgr -ErrorAction SilentlyContinue | Stop-Process -ErrorAction SilentlyContinue
# Must come back with an error and not hang on a Windows error dialog.
Check "unknown app is a clean error" "app_open" '{"target":"no such app 123"}' "either" { param($r) "should have failed" }
$when = (Get-Date).AddDays(1).ToString("yyyy-MM-dd HH:mm")
Check "schedule a task" "schedule_create" ("{""name"":""smoke-test"",""program"":""notepad.exe"",""trigger"":{""type"":""once"",""at"":""$when""}}") "ok" $null
Check "scheduled task is listed" "schedule_list" '{}' "ok" { param($r) if (($r | ConvertTo-Json -Depth 8) -match "smoke-test") { $true } else { "not listed" } }
Check "past one-off task rejected" "schedule_create" '{"name":"smoke-old","program":"notepad.exe","trigger":{"type":"once","at":"2020-01-01 09:00"}}' "reject" $null
Check "delete scheduled task" "schedule_delete" '{"name":"smoke-test"}' "ok" $null

$results | Format-Table -AutoSize | Out-String -Width 220 | Write-Host
$results | ConvertTo-Json | Set-Content (Join-Path $Out "results.json")
$md = "| check | tool | expect | pass | note |`n|---|---|---|---|---|`n"
foreach ($r in $results) { $md += "| $($r.check) | ``$($r.tool)`` | $($r.expect) | $(if ($r.pass) { 'yes' } else { '**NO**' }) | $($r.note -replace '\|','/') |`n" }
Set-Content (Join-Path $Out "results.md") $md
if ($env:GITHUB_STEP_SUMMARY) { "## Settings smoke`n`n$md" | Add-Content $env:GITHUB_STEP_SUMMARY }
if ($failures -gt 0) { Write-Host "$failures check(s) failed"; exit 1 }
Write-Host "all settings checks passed"
