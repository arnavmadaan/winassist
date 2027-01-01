# Helpers for filming WinAssist on a Windows CI machine: a tidy desktop, a
# hand that moves and types like a person, and a screen recorder.
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Windows.Forms, System.Drawing, UIAutomationClient, UIAutomationTypes
Add-Type @"
using System; using System.Text; using System.Threading; using System.Runtime.InteropServices; using System.Collections.Generic;
public static class Stage {
  public struct RECT { public int L, T, R, B; }
  public struct PT { public int X, Y; }
  delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc f, IntPtr l);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] static extern bool MoveWindow(IntPtr h, int x, int y, int w, int hh, bool p);
  [DllImport("user32.dll")] static extern bool ShowWindow(IntPtr h, int c);
  [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] static extern bool BringWindowToTop(IntPtr h);
  [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] static extern bool GetCursorPos(out PT p);
  [DllImport("user32.dll")] static extern void mouse_event(uint f, int x, int y, uint d, UIntPtr e);
  [DllImport("user32.dll")] static extern void keybd_event(byte vk, byte scan, uint f, UIntPtr e);
  [DllImport("user32.dll")] static extern short VkKeyScan(char c);
  [DllImport("user32.dll")] static extern uint MapVirtualKey(uint c, uint t);
  [DllImport("user32.dll")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr c);
  [DllImport("user32.dll")] static extern int GetDisplayConfigBufferSizes(uint f, out uint p, out uint m);
  [DllImport("user32.dll")] static extern int QueryDisplayConfig(uint f, ref uint p, byte[] ps, ref uint m, byte[] ms, IntPtr z);
  [DllImport("user32.dll")] static extern int DisplayConfigGetDeviceInfo(byte[] b);
  [DllImport("user32.dll")] static extern int DisplayConfigSetDeviceInfo(byte[] b);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern IntPtr FindWindowEx(IntPtr p, IntPtr a, string cls, string title);
  [DllImport("user32.dll")] static extern IntPtr SendMessage(IntPtr h, int msg, IntPtr w, IntPtr l);
  [DllImport("shell32.dll")] static extern int SHSetKnownFolderPath(ref Guid id, uint f, IntPtr t, [MarshalAs(UnmanagedType.LPWStr)] string p);
  [DllImport("winmm.dll")] static extern uint timeBeginPeriod(uint ms);
  static void Aware() { SetThreadDpiAwarenessContext((IntPtr)(-4)); timeBeginPeriod(1); }
  public static int Folder(string id, string p) { Guid g = new Guid(id); return SHSetKnownFolderPath(ref g, 0, IntPtr.Zero, p); }

  // Scale of the main screen in steps from the recommended one (1 = 125%, 2 = 150%).
  public static string Scale(int step) {
    uint p, m; GetDisplayConfigBufferSizes(2, out p, out m);
    byte[] ps = new byte[72 * p], ms = new byte[64 * m];
    int q = QueryDisplayConfig(2, ref p, ps, ref m, ms, IntPtr.Zero);
    byte[] g = new byte[32]; BitConverter.GetBytes(-3).CopyTo(g, 0); BitConverter.GetBytes(32).CopyTo(g, 4); Array.Copy(ps, 0, g, 8, 12);
    int r = DisplayConfigGetDeviceInfo(g);
    byte[] s = new byte[24]; BitConverter.GetBytes(-4).CopyTo(s, 0); BitConverter.GetBytes(24).CopyTo(s, 4); Array.Copy(ps, 0, s, 8, 12); BitConverter.GetBytes(step).CopyTo(s, 20);
    int e = DisplayConfigSetDeviceInfo(s);
    return "query " + q + " get " + r + " min " + BitConverter.ToInt32(g, 20) + " cur " + BitConverter.ToInt32(g, 24) + " max " + BitConverter.ToInt32(g, 28) + " set " + e;
  }
  // The first visible window of a class and/or with a title part; wide popups can be told apart by min/max width.
  public static IntPtr Find(string cls, string title, int minW, int maxW) {
    Aware(); IntPtr found = IntPtr.Zero;
    EnumWindows((h, l) => {
      if (!IsWindowVisible(h)) return true;
      var t = new StringBuilder(300); GetWindowText(h, t, 300); var c = new StringBuilder(200); GetClassName(h, c, 200);
      RECT r; GetWindowRect(h, out r); int w = r.R - r.L;
      if ((cls == "" || c.ToString() == cls) && (title == "" || t.ToString().IndexOf(title, StringComparison.OrdinalIgnoreCase) >= 0) && w >= minW && w <= maxW) { found = h; return false; }
      return true;
    }, IntPtr.Zero);
    return found;
  }
  public static string List() {
    Aware(); var o = new StringBuilder();
    EnumWindows((h, l) => { if (!IsWindowVisible(h)) return true; var t = new StringBuilder(300); GetWindowText(h, t, 300); var c = new StringBuilder(200); GetClassName(h, c, 200); RECT r; GetWindowRect(h, out r);
      o.AppendLine(c + " | " + t + " | " + r.L + "," + r.T + " " + (r.R - r.L) + "x" + (r.B - r.T)); return true; }, IntPtr.Zero);
    return o.ToString();
  }
  public static int[] Rect(IntPtr h) { Aware(); RECT r; GetWindowRect(h, out r); return new int[] { r.L, r.T, r.R - r.L, r.B - r.T }; }
  public static void Place(IntPtr h, int x, int y, int w, int hh) { Aware(); ShowWindow(h, 9); MoveWindow(h, x, y, w, hh, true); }
  public static void Hide(IntPtr h) { ShowWindow(h, 0); }
  public static void Minimize(IntPtr h) { ShowWindow(h, 6); }
  public static void Front(IntPtr h) {
    // A tap on a harmless key lets this process bring another window forward.
    keybd_event(0x87, 0, 0, UIntPtr.Zero); keybd_event(0x87, 0, 2, UIntPtr.Zero);
    BringWindowToTop(h); SetForegroundWindow(h);
  }
  public static void Jump(int x, int y) { Aware(); SetCursorPos(x, y); }
  public static void Move(int x, int y, int ms) {
    Aware(); PT p; GetCursorPos(out p); int n = Math.Max(1, ms / 8); var sw = System.Diagnostics.Stopwatch.StartNew();
    double dx = x - p.X, dy = y - p.Y, bow = Math.Min(60, Math.Sqrt(dx * dx + dy * dy) * .08), len = Math.Max(1, Math.Sqrt(dx * dx + dy * dy));
    while (sw.ElapsedMilliseconds < ms) {
      double u = Math.Min(1, sw.ElapsedMilliseconds / (double)ms), e = u < .5 ? 4 * u * u * u : 1 - Math.Pow(-2 * u + 2, 3) / 2, b = Math.Sin(e * Math.PI) * bow;
      SetCursorPos((int)(p.X + dx * e - dy / len * b), (int)(p.Y + dy * e + dx / len * b)); Thread.Sleep(7);
    }
    SetCursorPos(x, y);
  }
  public static void Down() { mouse_event(2, 0, 0, 0, UIntPtr.Zero); }
  public static void Up() { mouse_event(4, 0, 0, 0, UIntPtr.Zero); }
  public static void Click() { Down(); Thread.Sleep(110); Up(); }
  static void Key(byte vk, bool up) { keybd_event(vk, (byte)MapVirtualKey(vk, 0), up ? 2u : 0u, UIntPtr.Zero); }
  public static void Press(byte vk) { Key(vk, false); Thread.Sleep(50); Key(vk, true); }
  public static void Chord(byte[] ks) { foreach (byte k in ks) { Key(k, false); Thread.Sleep(45); } Array.Reverse(ks); foreach (byte k in ks) { Key(k, true); Thread.Sleep(30); } }
  public static void Type(string s, int ms) {
    var rnd = new Random(5);
    foreach (char c in s) {
      short v = VkKeyScan(c); byte vk = (byte)(v & 0xff); bool shift = (v & 0x100) != 0;
      if (shift) Key(0x10, false); Key(vk, false); Thread.Sleep(12); Key(vk, true); if (shift) Key(0x10, true);
      Thread.Sleep(Math.Max(5, (int)(ms * (.55 + rnd.NextDouble() * .9)) - 12));
    }
  }
  public static void SelectAll(IntPtr top) { IntPtr e = FindWindowEx(top, IntPtr.Zero, "Edit", null); if (e == IntPtr.Zero) e = FindWindowEx(top, IntPtr.Zero, "RichEditD2DPT", null); SendMessage(e, 0x00B1, IntPtr.Zero, (IntPtr)(-1)); }
}
"@
$Here = $PSScriptRoot; $Home2 = "C:\Users\Sam"; $Out = (New-Item -ItemType Directory -Force "footage").FullName
$Cfg = Join-Path $env:APPDATA "WinAssist"; $script:Procs = @(); $script:Rec = $null
$AE = [System.Windows.Automation.AutomationElement]; $TS = [System.Windows.Automation.TreeScope]
function Wait($s) { Start-Sleep -Milliseconds ([int]($s * 1000)) }
function Mark($name) { $t = ([DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds() / 1000.0); Add-Content "$Out\$Take-marks.txt" ("{0:F3} {1}" -f $t, $name); Write-Host ("{0:F3} {1}" -f $t, $name) }
function WaitWin($cls, $title, $secs = 25, $min = 200, $max = 3000) {
  for ($i = 0; $i -lt $secs * 5; $i++) { $h = [Stage]::Find($cls, $title, $min, $max); if ($h -ne [IntPtr]::Zero) { return $h }; Wait .2 }
  Write-Host ([Stage]::List()); throw "window '$cls' '$title' did not open"
}
function Set-Stage($step, $light = $true, $wall = "day.png") {
  powershell -NoProfile -Command "Set-DisplayResolution -Width 1920 -Height 1080 -Force" | Out-Null; Wait 2
  foreach ($d in "Downloads", "Documents", "Pictures", "Desktop") { New-Item -ItemType Directory -Force "$Home2\$d" | Out-Null }
  $ids = @{ Downloads = "374DE290-123F-4565-9164-39C4925E467B"; Documents = "FDD39AD0-238F-46AF-ADB4-6C85480369C7"; Pictures = "33E28130-4E1E-4676-835A-98395C3BC3BB" }
  foreach ($k in $ids.Keys) { Write-Host "$k -> $([Stage]::Folder($ids[$k], "$Home2\$k"))" }
  Copy-Item "$Here\assets\*.png" "$Home2\Pictures"
  $adv = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced"
  foreach ($kv in @{ HideIcons = 1; ShowTaskViewButton = 0; HideFileExt = 0; TaskbarAl = 1 }.GetEnumerator()) { Set-ItemProperty $adv $kv.Key $kv.Value -Type DWord }
  $per = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"; $v = [int]$light
  Set-ItemProperty $per AppsUseLightTheme $v -Type DWord; Set-ItemProperty $per SystemUsesLightTheme $v -Type DWord
  New-Item -Force "HKCU:\Software\Microsoft\Notepad" | Out-Null
  foreach ($kv in @{ iPointSize = 150; fWrap = 1; lfWeight = 400; StatusBar = 0 }.GetEnumerator()) { Set-ItemProperty "HKCU:\Software\Microsoft\Notepad" $kv.Key $kv.Value -Type DWord }
  Set-ItemProperty "HKCU:\Software\Microsoft\Notepad" lfFaceName "Segoe UI"
  Write-Host "scale: $([Stage]::Scale($step))"; Wait 2
  Add-Type -Name W -Namespace S -MemberDefinition '[DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern bool SystemParametersInfo(int a, int b, string p, int f);' -ErrorAction SilentlyContinue
  Stop-Process -Name explorer -Force; Wait 5
  if (-not (Get-Process explorer -ErrorAction SilentlyContinue)) { Start-Process explorer; Wait 5 }
  $null = [S.W]::SystemParametersInfo(20, 0, "$Home2\Pictures\$wall", 3)
  foreach ($c in "CASCADIA_HOSTING_WINDOW_CLASS", "ConsoleWindowClass", "CabinetWClass", "#32770") { for ($i = 0; $i -lt 4; $i++) { $h = [Stage]::Find($c, "", 1, 9999); if ($h -ne [IntPtr]::Zero) { [Stage]::Hide($h) } } }
  Wait 2; Write-Host ([Stage]::List())
}
function Start-Model { $script:Procs += Start-Process python -ArgumentList "$Here\model.py" -PassThru -WindowStyle Hidden -RedirectStandardError "$Out\$Take-model.txt" }
# $extra: more settings, as a hashtable.
function Start-App($extra = @{}) {
  New-Item -ItemType Directory -Force $Cfg | Out-Null
  $c = @{ version = 1; provider = @{ kind = "custom"; base_url = "http://127.0.0.1:18090/v1"; model = "scripted-demo-model"; reasoning = "off" }; allowed_roots = @($Home2); updates = @{ automatic = $false } }
  foreach ($k in $extra.Keys) { $c[$k] = $extra[$k] }
  $c | ConvertTo-Json -Depth 5 | Set-Content "$Cfg\config.json"
  $script:App = Start-Process "target\release\winassist.exe" -PassThru -NoNewWindow; $script:Procs += $script:App
  $script:Main = WaitWin "" "WinAssist" 30; Wait 3
}
function Record {
  $ffm = (Get-ChildItem ffmpeg -Recurse -Filter ffmpeg.exe | Select-Object -First 1).FullName
  # The first of these that keeps running films the screen.
  foreach ($src in "-f gdigrab -framerate 30 -draw_mouse 1 -i desktop", "-f lavfi -i ddagrab=framerate=30:draw_mouse=1,hwdownload,format=bgra", "-f lavfi -i gfxcapture=monitor_idx=0:max_framerate=30,hwdownload,format=bgra") {
    $psi = New-Object System.Diagnostics.ProcessStartInfo $ffm
    $psi.Arguments = "-hide_banner -nostats -y $src -c:v libx264 -preset ultrafast -crf 14 -pix_fmt yuv444p `"$Out\$Take-raw.mkv`""
    $psi.RedirectStandardInput = $true; $psi.RedirectStandardError = $true; $psi.UseShellExecute = $false; $psi.CreateNoWindow = $true
    $script:Rec = [System.Diagnostics.Process]::Start($psi); $script:RecLog = $script:Rec.StandardError.ReadToEndAsync(); Wait 2.5
    if (-not $script:Rec.HasExited) { Mark "start $src"; return }
    Write-Host "recorder stopped: $src"; Write-Host $script:RecLog.Result; Add-Content "$Out\$Take-ffmpeg.txt" $script:RecLog.Result
  }
  $script:Rec = $null; Mark "no recorder"
}
function Cut {
  Mark "cut"; if (-not $script:Rec) { return }
  try { $script:Rec.StandardInput.Write("q"); $script:Rec.StandardInput.Flush(); $null = $script:Rec.WaitForExit(20000) } catch { Write-Host "recorder: $_" }
  $script:RecLog.Result | Add-Content "$Out\$Take-ffmpeg.txt"; $script:Rec = $null
}
function Element($name, $secs = 20) {
  for ($i = 0; $i -lt $secs * 4; $i++) {
    foreach ($w in $AE::RootElement.FindAll($TS::Children, (New-Object System.Windows.Automation.PropertyCondition($AE::ProcessIdProperty, $script:App.Id)))) {
      $e = $w.FindFirst($TS::Descendants, (New-Object System.Windows.Automation.PropertyCondition($AE::NameProperty, $name))); if ($e) { return $e.Current.BoundingRectangle }
    }
    Wait .25
  }
  return $null
}
function Point($r, $ms = 650, $fx = .5) { [Stage]::Move([int]($r.X + $r.Width * $fx), [int]($r.Y + $r.Height * .5), $ms) }
function Tap($name, $ms = 650, $secs = 20) { $r = Element $name $secs; if (-not $r) { Mark "MISSING $name"; return }; Point $r $ms; Wait .2; Mark "click $name"; [Stage]::Click() }
function Say($text, $ms = 45) { Mark "type $text"; [Stage]::Type($text, $ms); Wait .35; Mark "send"; [Stage]::Press(0x0D) }
# Until the app has nothing left to do: the model log has been quiet for a while.
function Settle($quiet = 2, $secs = 40) { $f = "$Out\$Take-model.txt"; $end = (Get-Date).AddSeconds($secs); while ((Get-Date) -lt $end) { Wait .3; if (((Get-Date) - (Get-Item $f).LastWriteTime).TotalSeconds -gt $quiet) { break } }; Mark "settled" }
function Strike {
  Cut; Copy-Item "$Cfg\winassist.log" "$Out\$Take-app.txt" -ErrorAction SilentlyContinue
  foreach ($p in $script:Procs) { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue }; $script:Procs = @()
}
