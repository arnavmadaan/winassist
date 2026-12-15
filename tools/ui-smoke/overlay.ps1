# Sky overlay smoke test on a real Windows machine (GitHub Actions windows-latest).
# Runs after run.ps1 (which writes the config pointing at the scripted model).
#  1. screen_probe reads Notepad through UI Automation (outline + screenshot).
#  2. Ctrl+Alt+Space over Notepad with text selected opens the overlay.
#  3. "Fix grammar" (pressed through UI Automation, via egui's AccessKit tree)
#     returns the scripted fix; "Replace" writes it back into Notepad.
#  4. Notepad's text is read back and compared.
# Results go to $Out\overlay-results.txt as PASS/FAIL lines; the job fails on any FAIL.
param(
  [string]$Exe = "target\release\winassist.exe",
  [string]$Probe = "target\release\examples\screen_probe.exe",
  [string]$Out = "screenshots"
)
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Windows.Forms, System.Drawing, UIAutomationClient, UIAutomationTypes
New-Item -ItemType Directory -Force $Out | Out-Null
$results = Join-Path $Out "overlay-results.txt"
Set-Content $results ""
$failed = 0
function Check($name, $ok, $detail) {
  $line = "{0} {1} {2}" -f ($(if ($ok) { "PASS" } else { "FAIL" }), $name, $detail)
  Write-Host $line; Add-Content $results $line
  if (-not $ok) { $script:failed++ }
}
function Shot($name) {
  $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
  $bmp = New-Object System.Drawing.Bitmap $b.Width, $b.Height
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size)
  $bmp.Save((Join-Path $Out "$name.png"), [System.Drawing.Imaging.ImageFormat]::Png)
  $g.Dispose(); $bmp.Dispose()
}
$AE = [System.Windows.Automation.AutomationElement]
$Root = $AE::RootElement
function FindByName($name, $timeoutSec = 6) {
  $cond = New-Object System.Windows.Automation.PropertyCondition($AE::NameProperty, $name)
  $deadline = (Get-Date).AddSeconds($timeoutSec)
  do {
    $e = $Root.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $cond)
    if ($e) { return $e }
    Start-Sleep -Milliseconds 300
  } while ((Get-Date) -lt $deadline)
  return $null
}
function Press($name) {
  $e = FindByName $name
  if (-not $e) { return $false }
  $p = $null
  if ($e.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$p)) { $p.Invoke(); return $true }
  return $false
}
$wsh = New-Object -ComObject WScript.Shell
$cfgDir = Join-Path $env:APPDATA "WinAssist"

# Notepad with a sloppy sentence, all selected.
$doc = Join-Path $env:TEMP "sky-note.txt"
Set-Content $doc "hey can u send me the report by tmrw, thx" -NoNewline
$np = Start-Process notepad $doc -PassThru
Start-Sleep -Seconds 3
function FocusNotepad {
  $null = $wsh.AppActivate("sky-note"); Start-Sleep -Milliseconds 500
}
function NotepadText {
  $w = $AE::FromHandle((Get-Process -Id $np.Id).MainWindowHandle)
  if (-not $w) { return $null }
  foreach ($t in @([System.Windows.Automation.ControlType]::Document, [System.Windows.Automation.ControlType]::Edit)) {
    $c = New-Object System.Windows.Automation.PropertyCondition($AE::ControlTypeProperty, $t)
    $e = $w.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $c)
    if ($e) {
      $p = $null
      if ($e.TryGetCurrentPattern([System.Windows.Automation.TextPattern]::Pattern, [ref]$p)) { return $p.DocumentRange.GetText(-1) }
      if ($e.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$p)) { return $p.Current.Value }
    }
  }
  return $null
}
FocusNotepad
[System.Windows.Forms.SendKeys]::SendWait("^a"); Start-Sleep -Milliseconds 300
# What managed UI Automation sees (diagnostic only).
try {
  $w = $AE::FromHandle((Get-Process -Id $np.Id).MainWindowHandle)
  $c = New-Object System.Windows.Automation.PropertyCondition($AE::HasKeyboardFocusProperty, $true)
  $f = $w.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $c)
  $p = $null
  if ($f -and $f.TryGetCurrentPattern([System.Windows.Automation.TextPattern]::Pattern, [ref]$p)) {
    Write-Host ("PS UIA selection: '" + (($p.GetSelection() | ForEach-Object { $_.GetText(-1) }) -join "|") + "' class=" + $f.Current.ClassName)
  } else { Write-Host "PS UIA: focused element has no TextPattern (class=$($f.Current.ClassName))" }
} catch { Write-Host "PS UIA diagnostic failed: $_" }

# 1. What the screen layer sees.
if (Test-Path $Probe) {
  $probeOut = Join-Path $Out "probe"
  New-Item -ItemType Directory -Force $probeOut | Out-Null
  $log = & $Probe 0 $probeOut 2>&1 | Out-String
  Set-Content (Join-Path $Out "probe.txt") $log
  Write-Host $log
  Check "probe-sees-notepad" ($log -match "(?i)notepad") "foreground window is Notepad"
  Check "probe-selection" ($log -match 'selection: \w+ .*tmrw') (($log -split "`n" | Select-String "^selection:") -join " ")
  if (Test-Path (Join-Path $probeOut "screenshot.jpg")) { Copy-Item (Join-Path $probeOut "screenshot.jpg") (Join-Path $Out "10-probe-screenshot.jpg") }
} else { Check "probe-built" $false "missing $Probe" }

# 2. Summon the overlay over Notepad.
$mock = Start-Process python -ArgumentList "tools\ui-smoke\mock_model.py" -PassThru -WindowStyle Hidden
Start-Sleep -Seconds 2
$app = Start-Process $Exe -PassThru
Start-Sleep -Seconds 6
FocusNotepad
[System.Windows.Forms.SendKeys]::SendWait("^a"); Start-Sleep -Milliseconds 300
[System.Windows.Forms.SendKeys]::SendWait("^% "); Start-Sleep -Seconds 2
Shot "11-overlay"
Check "overlay-opens" ($null -ne (FindByName "Fix grammar")) "quick actions visible after Ctrl+Alt+Space"

# 3. Quick action, then Replace.
Check "fix-grammar-pressed" (Press "Fix grammar") ""
Start-Sleep -Seconds 3
Shot "12-fix-grammar"
Check "replace-pressed" (Press "Replace") ""
Start-Sleep -Seconds 3
Shot "13-replaced"

# 4. Read Notepad back.
$text = NotepadText
Check "notepad-replaced" ($text -match "Hey, can you send me the report by tomorrow\? Thanks\.") "notepad now says: $text"

# Undo restores the original.
if (FindByName "Undo" 2) {
  $null = Press "Undo"; Start-Sleep -Seconds 2
  $text2 = NotepadText
  Check "undo-restores" ($text2 -match "tmrw") "after Undo: $text2"
  Shot "14-undo"
}

# Esc closes the overlay.
$null = $wsh.AppActivate("WinAssist")
[System.Windows.Forms.SendKeys]::SendWait("{ESC}"); Start-Sleep -Seconds 1
Shot "15-closed"

Get-Content (Join-Path $cfgDir "winassist.log") -ErrorAction SilentlyContinue | Select-String "sky\.|screen backend|hotkey|ERROR|WARN" | Select-Object -Last 40
Stop-Process -Id $app.Id -ErrorAction SilentlyContinue
Stop-Process -Id $mock.Id -ErrorAction SilentlyContinue
Stop-Process -Id $np.Id -ErrorAction SilentlyContinue
if ($failed -gt 0) { Write-Host "$failed overlay check(s) failed"; exit 1 }
