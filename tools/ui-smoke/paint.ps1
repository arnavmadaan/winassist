# Using an app from WinAssist with the mouse, on a real Windows machine.
#  1. Starts from the settings file of an older version (0.2.0-beta.3), while
#     another program owns Ctrl+Alt+Space, as Claude's desktop app does.
#  2. Main chat: "draw a rectangle in paint" (approve once), then look for it.
#  3. Ctrl+Alt+W over Paint, typed "draw a wave in paint", then look for it.
#  4. With Ctrl+Alt+W taken by another program, the main window says so.
# Which steps to take is scripted (mock_model.py); the app does them for real.
param([string]$Exe = "target\release\winassist.exe", [string]$Out = "screenshots")
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Windows.Forms, System.Drawing, UIAutomationClient, UIAutomationTypes
Add-Type -ReferencedAssemblies System.Drawing, System.Drawing.Common, System.Drawing.Primitives @"
using System; using System.Drawing; using System.Runtime.InteropServices;
public static class PaintTest {
  [DllImport("kernel32.dll")] static extern void Sleep(uint ms);
  [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] static extern void mouse_event(uint f, int x, int y, uint d, UIntPtr e);
  [DllImport("user32.dll")] static extern void keybd_event(byte vk, byte scan, uint f, UIntPtr e);
  public static void Click(int x, int y) {
    SetCursorPos(x, y); Sleep(150);
    mouse_event(2, 0, 0, 0, UIntPtr.Zero); Sleep(80);
    mouse_event(4, 0, 0, 0, UIntPtr.Zero); Sleep(400);
  }
  public static void CtrlAlt(byte vk) {
    foreach (byte k in new byte[] { 0x11, 0x12, vk }) { keybd_event(k, 0, 0, UIntPtr.Zero); Sleep(60); }
    foreach (byte k in new byte[] { vk, 0x12, 0x11 }) { keybd_event(k, 0, 2, UIntPtr.Zero); Sleep(60); }
  }
  // Middle of the first white block at least 30 pixels high in a column, or 0.
  public static int White(Bitmap a, int x, int y0, int y1) {
    int run = 0;
    for (int y = y0; y < Math.Min(a.Height, y1); y++) {
      Color c = a.GetPixel(x, y);
      if (c.R > 235 && c.G > 235 && c.B > 230) { if (++run == 30) return y - 10; } else run = 0;
    }
    return 0;
  }
  // Pixels that differ between two pictures inside a box: what was drawn.
  public static int Changed(Bitmap a, Bitmap b, int x0, int y0, int x1, int y1) {
    int n = 0;
    for (int y = Math.Max(0, y0); y < Math.Min(a.Height, y1); y++)
      for (int x = Math.Max(0, x0); x < Math.Min(a.Width, x1); x++) {
        Color p = a.GetPixel(x, y), q = b.GetPixel(x, y);
        if (Math.Abs(p.R - q.R) + Math.Abs(p.G - q.G) + Math.Abs(p.B - q.B) > 90) n++;
      }
    return n;
  }
}
"@
New-Item -ItemType Directory -Force $Out | Out-Null
function Picture {
  $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
  $bmp = New-Object System.Drawing.Bitmap $b.Width, $b.Height
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size)
  $g.Dispose(); return $bmp
}
function Shot($name) { $p = Picture; $p.Save((Join-Path $Out "$name.png"), [System.Drawing.Imaging.ImageFormat]::Png); return $p }
$failed = 0
$log = Join-Path $Out "paint-results.txt"; Set-Content $log ""
function Check($name, $ok, $detail) {
  $line = "{0} {1} {2}" -f ($(if ($ok) { "PASS" } else { "FAIL" }), $name, $detail)
  Write-Host $line; Add-Content $log $line
  if (-not $ok) { $script:failed++ }
}
$AE = [System.Windows.Automation.AutomationElement]
$TS = [System.Windows.Automation.TreeScope]
function Cond($prop, $value) { New-Object System.Windows.Automation.PropertyCondition($prop, $value) }
function Windows { $AE::RootElement.FindAll($TS::Children, (Cond $AE::ProcessIdProperty $app.Id)) }
function Named($name, $secs) {
  for ($i = 0; $i -lt 2 * $secs; $i++) {
    foreach ($w in Windows) { $e = $w.FindFirst($TS::Descendants, (Cond $AE::NameProperty $name)); if ($e) { return $e } }
    Start-Sleep -Milliseconds 500
  }
  return $null
}
function Press($e) { $r = $e.Current.BoundingRectangle; [PaintTest]::Click([int]($r.X + $r.Width / 2), [int]($r.Y + $r.Height / 2)) }
# The pop-up: the WinAssist window without a title bar, 560 points wide.
function Popup {
  foreach ($w in Windows) { $r = $w.Current.BoundingRectangle; if ([Math]::Abs($r.Width - 560) -lt 4) { return $r } }
  return $null
}
# What the main window says, for the log.
function Says {
  foreach ($w in Windows) {
    foreach ($e in $w.FindAll($TS::Descendants, [System.Windows.Automation.Condition]::TrueCondition)) {
      if ($e.Current.Name) { Write-Host "  | $($e.Current.Name)" }
    }
  }
}
# Room for all of Paint's shapes; the screen of a CI machine is 1024 x 768.
powershell -NoProfile -Command "Set-DisplayResolution -Width 1920 -Height 1080 -Force" | Out-Null
Start-Sleep -Seconds 2
$wsh = New-Object -ComObject WScript.Shell
# A program that owns a Ctrl+Alt shortcut, and does nothing with it.
function Take($vk) {
  $code = "Add-Type -Name K -Namespace T -MemberDefinition '[DllImport(""user32.dll"")] public static extern bool RegisterHotKey(System.IntPtr h, int id, uint m, uint vk);'; if ([T.K]::RegisterHotKey([IntPtr]::Zero, 1, 3, $vk)) { Set-Content '$env:TEMP\taken-$vk' ok }; Start-Sleep 600"
  $enc = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($code))
  $p = Start-Process powershell -ArgumentList "-NoProfile", "-EncodedCommand", $enc -PassThru -WindowStyle Hidden
  for ($i = 0; $i -lt 40 -and -not (Test-Path "$env:TEMP\taken-$vk"); $i++) { Start-Sleep -Milliseconds 250 }
  Check "another-program-owns-$vk" (Test-Path "$env:TEMP\taken-$vk") ""
  return $p
}
$cfgDir = Join-Path $env:APPDATA "WinAssist"; New-Item -ItemType Directory -Force $cfgDir | Out-Null
'{"provider":{"kind":"custom","base_url":"http://127.0.0.1:18090/v1","model":"scripted-test-model","reasoning":"off"},"overlay":{"hotkey":"Ctrl+Alt+Space","screen_tools_in_chat":false,"pixel_actions":"ask_each"}}' | Set-Content (Join-Path $cfgDir "config.json")
Get-Process winassist, mspaint -ErrorAction SilentlyContinue | Stop-Process -Force
$started = @()
$app = $null
try {
  $started += Take 32
  $env:MOCK_PICTURES = (Resolve-Path $Out).Path
  $started += Start-Process python -ArgumentList "tools\ui-smoke\mock_model.py" -PassThru -WindowStyle Hidden -RedirectStandardError "$Out\model.txt"
  Start-Sleep -Seconds 2
  $app = Start-Process $Exe -PassThru; Start-Sleep -Seconds 6

  # 2. From the main chat.
  $null = $wsh.AppActivate("WinAssist"); Start-Sleep -Milliseconds 400
  [System.Windows.Forms.SendKeys]::SendWait("draw a rectangle in paint{ENTER}")
  $allow = Named "Allow" 40
  $before = Shot "paint-1-asks"
  Check "chat-asks-once" ($null -ne $allow) "approval shown"
  $paint = Get-Process mspaint -ErrorAction SilentlyContinue | Select-Object -First 1
  Check "paint-opened" ($null -ne $paint) ""
  # What Paint looks like before anything is drawn.
  if ($allow) {
    $null = $wsh.AppActivate($paint.Id); Start-Sleep -Milliseconds 700
    $before = Picture
    $null = $wsh.AppActivate("WinAssist"); Start-Sleep -Milliseconds 700
    Press (Named "Allow" 5)
  }
  Start-Sleep -Seconds 4
  $null = Shot "paint-2-done"
  Says
  $null = $wsh.AppActivate("WinAssist"); Start-Sleep -Milliseconds 700
  $null = Shot "paint-2-chat"
  $null = $wsh.AppActivate($paint.Id); Start-Sleep -Milliseconds 700
  $after = Shot "paint-2-rectangle"
  $r = $AE::FromHandle($paint.MainWindowHandle).Current.BoundingRectangle
  Write-Host "Paint is at $r"
  $x0 = [int]($r.X + 0.05 * $r.Width); $x1 = [int]($r.X + 0.95 * $r.Width)
  $y0 = [int]($r.Y + 0.25 * $r.Height); $y1 = [int]($r.Y + 0.92 * $r.Height)
  $n = [PaintTest]::Changed($before, $after, $x0, $y0, $x1, $y1)
  Check "rectangle-drawn" ($n -gt 300) "$n pixels changed on the canvas"
  Check "asked-no-more" ($null -eq (Named "Allow" 1)) ""

  # 3. From the pop-up, by typing. The main window goes out of the way.
  $null = $wsh.AppActivate($paint.Id); Start-Sleep -Milliseconds 500
  [PaintTest]::CtrlAlt(0x57); Start-Sleep -Seconds 2
  $p = Popup
  Check "shortcut-opens-popup" ($null -ne $p) "$p"
  $null = Shot "paint-3-popup"
  [System.Windows.Forms.SendKeys]::SendWait("draw a wave in paint{ENTER}")
  # The pop-up has no accessibility tree, so its Allow button is found by its
  # colour: the white block in the right half, under the question.
  $asks = 0
  for ($i = 0; $i -lt 40; $i++) {
    Start-Sleep -Milliseconds 700
    $p = Popup
    if (-not $p) { continue }
    $now = Picture
    $y = [PaintTest]::White($now, [int]($p.X + 0.86 * $p.Width), [int]$p.Y, [int]($p.Y + $p.Height))
    if ($y -gt 0) {
      $asks++; $null = Shot "paint-4-asks-$asks"
      if ($asks -eq 1) { Check "popup-out-of-the-way" ($p.X + $p.Width -gt $now.Width - 40) "$p" }
      [PaintTest]::Click([int]($p.X + 0.75 * $p.Width), $y)
    }
    $now.Dispose()
  }
  Check "popup-asks" ($asks -ge 1) "$asks times"
  $wave = Shot "paint-5-wave"
  $n = [PaintTest]::Changed($after, $wave, $x0, [int]($r.Y + 0.5 * $r.Height), [int]($r.X + 0.62 * $r.Width), [int]($r.Y + 0.75 * $r.Height))
  Check "wave-drawn" ($n -gt 150) "$n pixels changed on the canvas"
  $p = Popup
  Check "popup-stays-with-the-answer" ($null -ne $p) "$p"
  Get-Content (Join-Path $cfgDir "winassist.log") -Tail 60; Get-Content "$Out\model.txt"
  Stop-Process -Id $app.Id; Start-Sleep -Seconds 1

  # 4. The new shortcut is taken as well.
  $started += Take 87
  $app = Start-Process $Exe -PassThru; Start-Sleep -Seconds 6
  Check "says-shortcut-is-taken" ($null -ne (Named "Choose another shortcut" 8)) ""
  $null = Shot "paint-6-shortcut-taken"
} finally {
  if ($app) { Stop-Process -Id $app.Id -ErrorAction SilentlyContinue }
  foreach ($s in $started) { Stop-Process -Id $s.Id -ErrorAction SilentlyContinue }
  Get-Process mspaint -ErrorAction SilentlyContinue | Stop-Process -Force
}
if ($failed -gt 0) { Write-Host "$failed check(s) failed"; exit 1 }
