# Paste test on windows-latest, starting as a new user does: first start, no key.
# Text that another program put on the clipboard is pasted into the API key box
# with Ctrl+V and with right-click > Paste, then into the chat box. The saved key
# is read back from Credential Manager. Any failed check fails the run.
# Last, a wrong model address must end in an error, not in endless work.
param([string]$Exe = "target\release\winassist.exe", [string]$Out = "screenshots")
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Windows.Forms, System.Drawing, UIAutomationClient, UIAutomationTypes
Add-Type @"
using System; using System.Text; using System.Runtime.InteropServices;
public static class PasteTest {
  [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] static extern void mouse_event(uint f, int x, int y, uint d, UIntPtr e);
  public static void Click(int x, int y, bool right) {
    SetCursorPos(x, y); System.Threading.Thread.Sleep(200);
    mouse_event(right ? 8u : 2u, 0, 0, 0, UIntPtr.Zero); System.Threading.Thread.Sleep(80);
    mouse_event(right ? 16u : 4u, 0, 0, 0, UIntPtr.Zero); System.Threading.Thread.Sleep(700);
  }
  [DllImport("user32.dll")] static extern void keybd_event(byte vk, byte scan, uint f, UIntPtr e);
  // Ctrl + a key, held for a moment as a person does. SendKeys presses and
  // releases both in the same instant, and now and then the Ctrl got lost.
  public static void Ctrl(char key) {
    foreach (var k in new[] { Tuple.Create((byte)0x11, 0u), Tuple.Create((byte)key, 0u), Tuple.Create((byte)key, 2u), Tuple.Create((byte)0x11, 2u) }) {
      keybd_event(k.Item1, 0, k.Item2, UIntPtr.Zero); System.Threading.Thread.Sleep(40);
    }
  }
  [StructLayout(LayoutKind.Sequential)] struct Cred {
    public uint Flags, Type; public IntPtr Target, Comment; public long Written;
    public uint Size; public IntPtr Blob; public uint Persist, Count; public IntPtr Attributes, Alias, User;
  }
  [DllImport("advapi32.dll", CharSet = CharSet.Unicode)] static extern bool CredReadW(string t, uint type, uint f, out IntPtr c);
  [DllImport("advapi32.dll")] static extern void CredFree(IntPtr c);
  public static string Secret(string target) {
    IntPtr p; if (!CredReadW(target, 1, 0, out p)) return null;
    var c = Marshal.PtrToStructure<Cred>(p); var b = new byte[c.Size];
    Marshal.Copy(c.Blob, b, 0, b.Length); CredFree(p); return Encoding.UTF8.GetString(b);
  }
}
"@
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

$AE = [System.Windows.Automation.AutomationElement]
$CT = [System.Windows.Automation.ControlType]
$TS = [System.Windows.Automation.TreeScope]
function Cond($prop, $value) { New-Object System.Windows.Automation.PropertyCondition($prop, $value) }
# The first element in the app's windows that matches, waiting up to 10 s for it.
function Find($cond) {
  for ($i = 0; $i -lt 20; $i++) {
    foreach ($w in $AE::RootElement.FindAll($TS::Children, (Cond $AE::ProcessIdProperty $app.Id))) {
      $e = $w.FindFirst($TS::Descendants, $cond)
      if ($e) { return $e }
    }
    Start-Sleep -Milliseconds 500
  }
  Shot "paste-not-found"; throw "not found in the app's window"
}
function Named($name) { Find (Cond $AE::NameProperty $name) }
function Box { Find (Cond $AE::ControlTypeProperty $CT::Edit) }
function Click($e, [switch]$Right) {
  $r = $e.Current.BoundingRectangle
  [PasteTest]::Click([int]($r.X + $r.Width / 2), [int]($r.Y + $r.Height / 2), [bool]$Right)
}
function Ctrl($key) { [PasteTest]::Ctrl($key); Start-Sleep -Milliseconds 400 }

$cfg = Join-Path $env:APPDATA "WinAssist\config.json"
$kept = if (Test-Path $cfg) { Get-Content $cfg -Raw }
Remove-Item $cfg -ErrorAction SilentlyContinue
$app = $null
try {
  $app = Start-Process $Exe -PassThru
  $null = Named "Save key"
  $null = (New-Object -ComObject WScript.Shell).AppActivate("WinAssist"); Start-Sleep 1

  Set-Clipboard "sk-pasted-with-ctrl-v-1111"
  Click (Box); Ctrl "V"; Shot "08-paste-key"
  Click (Named "Save key")
  Check "key box: Ctrl+V" ([PasteTest]::Secret("WinAssist/deepseek") -ceq "sk-pasted-with-ctrl-v-1111")

  Set-Clipboard "sk-pasted-with-right-click-2222"
  Click (Box) -Right; Shot "09-paste-menu"
  Click (Named "Paste"); Click (Named "Save key")
  Check "key box: right-click, Paste" ([PasteTest]::Secret("WinAssist/deepseek") -ceq "sk-pasted-with-right-click-2222")

  Click (Named "Back to chat")
  Set-Clipboard "pasted into the chat"
  Click (Box); Ctrl "V"; Shot "10-paste-chat"
  $text = (Box).GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).Current.Value
  Check "chat box: Ctrl+V" ($text -ceq "pasted into the chat")
  $missed = 0
  foreach ($n in 1..40) {
    Set-Clipboard "something else"
    Ctrl "A"; Ctrl "C"
    $got = "$(Get-Clipboard -Raw)".Trim()
    if ($got -cne "pasted into the chat") { $missed++; Write-Host "copy ${n}: [$got]" }
  }
  Check "chat box: Ctrl+C reaches other programs, 40 of 40 times" ($missed -eq 0)

  # A model name typed as the address used to leave the chat "Working" forever.
  Stop-Process -Id $app.Id -Force; Start-Sleep 1
  '{"provider":{"kind":"custom","base_url":"deepseek-ai/DeepSeek-V4.1-Flash-1214","model":"m","reasoning":"off"}}' | Set-Content $cfg
  $app = Start-Process $Exe -PassThru
  Click (Box)
  Set-Clipboard "hello"; Ctrl "V"
  Click (Named "Send"); Start-Sleep 2; Shot "11-wrong-address"
  Check "wrong address: the chat is free again" ($null -ne (Named "Send"))
} catch {
  Check "ran to the end ($_)" $false
} finally {
  if ($app) { Stop-Process -Id $app.Id -Force -ErrorAction SilentlyContinue }
  cmdkey /delete:WinAssist/deepseek | Out-Null
  if ($kept) { Set-Content $cfg $kept } else { Remove-Item $cfg -ErrorAction SilentlyContinue }
}
$results.GetEnumerator() | ForEach-Object { "{0}: {1}" -f $_.Key, $_.Value } | Set-Content (Join-Path $Out "paste-results.txt")
if ($results.Values -contains $false) { exit 1 }
exit 0
