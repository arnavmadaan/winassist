# Week 4 installer + single-instance smoke test on windows-latest.
# Builds nothing: expects target\installer\WinAssist-Setup-*.exe.
param([string]$Out = "screenshots\installer")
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

Add-Type @"
using System; using System.Collections.Generic; using System.Runtime.InteropServices; using System.Text;
public static class WinEnum {
  delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc f, IntPtr l);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  public static List<string[]> Visible(uint pid) {
    var r = new List<string[]>();
    EnumWindows((h, l) => {
      uint p; GetWindowThreadProcessId(h, out p);
      if (p == pid && IsWindowVisible(h)) {
        var t = new StringBuilder(256); GetWindowText(h, t, 256);
        var c = new StringBuilder(256); GetClassName(h, c, 256);
        r.Add(new[] { h.ToInt64().ToString("x"), t.ToString(), c.ToString() });
      }
      return true;
    }, IntPtr.Zero);
    return r;
  }
}
"@
function VisibleWindows($procId) {
  [WinEnum]::Visible([uint32]$procId) | ForEach-Object { [pscustomobject]@{ Handle = [Convert]::ToInt64($_[0], 16); Title = $_[1]; Class = $_[2] } }
}
$results = [ordered]@{}
function Check($name, $ok) { $results[$name] = [bool]$ok; Write-Host ("{0}: {1}" -f $name, [bool]$ok) }

Get-Process winassist -ErrorAction SilentlyContinue | Stop-Process -Force
Remove-ItemProperty "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run" -Name WinAssist -ErrorAction SilentlyContinue
$setup = Get-ChildItem target\installer\WinAssist-Setup-*.exe | Select-Object -First 1
Check "installer was built" ($null -ne $setup)
Write-Host "installer: $($setup.Name), $([math]::Round($setup.Length / 1MB, 1)) MB"

# Silent per-user install with "start at login".
$p = Start-Process $setup.FullName -ArgumentList "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/TASKS=startatlogin" -PassThru -Wait
Check "installer exit code 0" ($p.ExitCode -eq 0)
$dir = Join-Path $env:LOCALAPPDATA "Programs\WinAssist"
$exe = Join-Path $dir "winassist.exe"
Check "installed without admin under LocalAppData" (Test-Path $exe)
Check "uninstaller present" (Test-Path (Join-Path $dir "unins000.exe"))
$lnk = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\WinAssist.lnk"
Check "Start menu shortcut" (Test-Path $lnk)
$run = (Get-ItemProperty "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run" -ErrorAction SilentlyContinue).WinAssist
Check "start at login registered (--background)" ($run -like "*\WinAssist\winassist.exe*--background*")
$uninst = Get-ChildItem "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall" | Where-Object { (Get-ItemProperty $_.PSPath).DisplayName -eq "WinAssist" }
Check "listed in Installed apps" ($null -ne $uninst)

# CI VMs have no GPU: put Mesa next to the installed exe (test only).
Copy-Item target\release\*.dll $dir -ErrorAction SilentlyContinue

# Start as login would (hidden in the tray), then launch again: the second
# launch must exit and bring the first one's window up.
$first = Start-Process $exe -ArgumentList "--background" -PassThru
Start-Sleep -Seconds 8
$first.Refresh()
$wins = VisibleWindows $first.Id
$wins | ForEach-Object { Write-Host "  visible window: 0x$($_.Handle.ToString('x')) '$($_.Title)' class=$($_.Class)" }
Shot "00-background-start"
# winit keeps an invisible-in-practice helper window ("Winit Thread Event
# Target", no title, no size) flagged WS_VISIBLE; only real windows count.
$real = @($wins | Where-Object { $_.Class -ne "Winit Thread Event Target" })
Check "background start: running, no visible window" ((-not $first.HasExited) -and $real.Count -eq 0)
$second = Start-Process $exe -PassThru
$exited = $second.WaitForExit(15000)
Check "second launch exits (single instance)" $exited
Start-Sleep -Seconds 3
$first.Refresh()
Check "first instance shows its window when launched again" (@(VisibleWindows $first.Id | Where-Object { $_.Title -eq "WinAssist" }).Count -ge 1)
Check "only one WinAssist running" (@(Get-Process winassist -ErrorAction SilentlyContinue).Count -eq 1)
Shot "01-after-second-launch"

# Uninstall: app stopped, files, shortcut and Run value removed.
$u = Start-Process (Join-Path $dir "unins000.exe") -ArgumentList "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART" -PassThru -Wait
Start-Sleep -Seconds 3
Check "uninstaller exit code 0" ($u.ExitCode -eq 0)
Check "app stopped by uninstall" (@(Get-Process winassist -ErrorAction SilentlyContinue).Count -eq 0)
Check "exe removed" (-not (Test-Path $exe))
Check "Start menu shortcut removed" (-not (Test-Path $lnk))
$run2 = (Get-ItemProperty "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run" -ErrorAction SilentlyContinue).WinAssist
Check "start at login removed" ($null -eq $run2)

$results.GetEnumerator() | ForEach-Object { "| $($_.Key) | $($_.Value) |" } | Set-Content (Join-Path $Out "results.md")
if ($env:GITHUB_STEP_SUMMARY) {
  "`n### Installer and single instance`n`n| check | pass |`n|---|---|" | Add-Content $env:GITHUB_STEP_SUMMARY
  Get-Content (Join-Path $Out "results.md") | Add-Content $env:GITHUB_STEP_SUMMARY
}
$failed = @($results.GetEnumerator() | Where-Object { -not $_.Value }).Count
if ($failed -gt 0) { Write-Host "$failed installer checks failed"; exit 1 }
