# Voice input on a real Windows machine (GitHub Actions windows-latest).
# Runs after overlay.ps1. Nothing is faked between the microphone and the text:
#  - VB-CABLE is a virtual sound card, so speech played on the PC arrives at WinAssist
#    as a microphone (WASAPI). Windows' own text-to-speech provides the voice.
#  - stt_server.py transcribes with Whisper behind the same API as OpenAI and Groq.
#  1. No microphone: the talk hotkey gives a clear message.
#  2. Microphone blocked by Windows' privacy setting: says where to allow it.
#  3. Ctrl+Alt+V in the chat window, "Switch to dark mode": Windows goes dark.
#  4. Ctrl+Alt+V over Notepad: the overlay opens, listens and acts.
# Results go to $Out\voice-results.txt; the job fails on any FAIL.
param([string]$Exe = "target\release\winassist.exe", [string]$Out = "screenshots")
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Windows.Forms, System.Drawing, System.Speech
New-Item -ItemType Directory -Force $Out | Out-Null
$results = Join-Path $Out "voice-results.txt"; Set-Content $results ""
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
$wsh = New-Object -ComObject WScript.Shell
$cfgDir = Join-Path $env:APPDATA "WinAssist"; New-Item -ItemType Directory -Force $cfgDir | Out-Null
$log = Join-Path $cfgDir "winassist.log"
$personalize = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"
function StartApp {
  Get-Process winassist -ErrorAction SilentlyContinue | Stop-Process -Force
  Start-Sleep -Seconds 1
  Remove-Item $log -ErrorAction SilentlyContinue
  $p = Start-Process $Exe -PassThru
  Start-Sleep -Seconds 7
  return $p
}
function Talk { [System.Windows.Forms.SendKeys]::SendWait("^%v") }
function WaitFor($what, $seconds) {
  $end = (Get-Date).AddSeconds($seconds)
  do { if (& $what) { return $true }; Start-Sleep -Milliseconds 400 } while ((Get-Date) -lt $end)
  return $false
}
'{"provider":{"kind":"custom","base_url":"http://127.0.0.1:18090/v1","model":"scripted-test-model","reasoning":"off"},"voice":{"service":"custom","base_url":"http://127.0.0.1:18091/v1"}}' | Set-Content (Join-Path $cfgDir "config.json")

# Speech service (real Whisper) and scripted chat model.
python -m pip install --quiet faster-whisper
$heard = Join-Path $env:TEMP "stt.log"; Remove-Item $heard -ErrorAction SilentlyContinue
$stt = Start-Process python -ArgumentList "-u", "tools\voice-smoke\stt_server.py", "--whisper", "base.en" -RedirectStandardOutput $heard -RedirectStandardError "$heard.err" -PassThru -WindowStyle Hidden
$mock = Start-Process python -ArgumentList "tools\ui-smoke\mock_model.py" -PassThru -WindowStyle Hidden
# The n-th transcript so far (from 1), or an empty string.
function Heard($n) { $l = @(Get-Content $heard -ErrorAction SilentlyContinue | Where-Object { $_ -like "HEARD*" }); if ($l.Count -ge $n) { $l[$n - 1] } else { "" } }
Check "speech-service-ready" (WaitFor { (Get-Content $heard -ErrorAction SilentlyContinue) -match "READY" } 180) "Whisper base.en"

# The voice.
$raw = Join-Path $env:TEMP "raw.wav"; $say = Join-Path $env:TEMP "voice-say.wav"
$tts = New-Object System.Speech.Synthesis.SpeechSynthesizer
$tts.SetOutputToWaveFile($raw); $tts.Rate = -1; $tts.Speak("Switch to dark mode"); $tts.Dispose()
python tools\voice-smoke\pad.py $raw $say 0.3 0.5

# 1. No microphone on this machine yet.
Add-Type -Namespace Mic -Name Api -MemberDefinition '[DllImport("winmm.dll")] public static extern uint waveInGetNumDevs();'
if ([Mic.Api]::waveInGetNumDevs() -eq 0) {
  $app = StartApp
  $null = $wsh.AppActivate("WinAssist"); Start-Sleep -Milliseconds 500; Talk; Start-Sleep -Seconds 3
  Shot "20-voice-no-microphone"
  Check "no-microphone-message" ((Get-Content $log -Raw) -match "voice: No microphone found") "clear message, app still running: $(-not $app.HasExited)"
} else { Add-Content $results "SKIP no-microphone-message (this machine has one)" }

# A virtual sound card to speak into.
Start-Service audiosrv -ErrorAction SilentlyContinue
# Third-party helper pinned to a reviewed commit: installs VB-CABLE and trusts its driver.
$helper = Join-Path $env:TEMP "sound-ci-helpers"
git clone -q https://github.com/LABSN/sound-ci-helpers $helper
git -C $helper checkout -q 8d23f568d34e481a2ce2bc94445795476d29b53a
if ($LASTEXITCODE) { throw "could not get the pinned sound helper" }
powershell -ExecutionPolicy Bypass -File (Join-Path $helper "windows\setup_sound.ps1") | Write-Host
$null = WaitFor { [Mic.Api]::waveInGetNumDevs() -gt 0 } 30
Check "virtual-microphone" ([Mic.Api]::waveInGetNumDevs() -gt 0) "VB-CABLE recording devices: $([Mic.Api]::waveInGetNumDevs())"
$player = New-Object System.Media.SoundPlayer $say

# 2. The privacy switch for desktop apps, off and then on again.
function MicAccess($value) {
  foreach ($root in "HKLM:", "HKCU:") {
    foreach ($sub in "", "\NonPackaged") {
      $k = "$root\SOFTWARE\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone$sub"
      if (-not (Test-Path $k)) { New-Item -Path $k -Force | Out-Null }
      Set-ItemProperty $k Value $value
    }
  }
}
MicAccess "Deny"
$app = StartApp
$null = $wsh.AppActivate("WinAssist"); Start-Sleep -Milliseconds 500; Talk; Start-Sleep -Seconds 3
Shot "20b-voice-blocked"
Check "blocked-microphone-message" ((Get-Content $log -Raw) -match "voice: Windows is blocking the microphone") "points to the privacy setting"
MicAccess "Allow"

# 3. Chat window.
Set-ItemProperty $personalize AppsUseLightTheme 1
$app = StartApp
$null = $wsh.AppActivate("WinAssist"); Start-Sleep -Milliseconds 500; Talk; Start-Sleep -Milliseconds 700
$player.Play(); Start-Sleep -Milliseconds 1300; Shot "21-voice-listening"
$null = WaitFor { Heard 1 } 40
Check "microphone-recorded-and-transcribed" ((Heard 1) -match "(?i)dark mode") (Heard 1)
Check "spoken-command-ran" (WaitFor { (Get-ItemProperty $personalize).AppsUseLightTheme -eq 0 } 15) "Windows is in dark mode"
# The window itself has to follow Windows (sampled in the empty lower left).
Add-Type -Namespace Win -Name Api -MemberDefinition '[DllImport("user32.dll")] public static extern bool GetWindowRect(System.IntPtr h, int[] r);'
function Brightness {
  $r = New-Object int[] 4; $app.Refresh(); $null = [Win.Api]::GetWindowRect($app.MainWindowHandle, $r)
  $bmp = New-Object System.Drawing.Bitmap 1, 1; $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.CopyFromScreen($r[0] + 14, $r[1] + 300, 0, 0, $bmp.Size); $b = $bmp.GetPixel(0, 0).GetBrightness()
  $g.Dispose(); $bmp.Dispose(); return $b
}
Check "window-follows-dark-mode" (WaitFor { (Brightness) -lt 0.3 } 8) "brightness $(Brightness)"
Shot "22-voice-dark-mode"

# 4. Overlay, summoned by the talk hotkey over another app.
$doc = Join-Path $env:TEMP "voice-note.txt"; Set-Content $doc "shopping list" -NoNewline
$np = Start-Process notepad $doc -PassThru; Start-Sleep -Seconds 3
$null = $wsh.AppActivate("voice-note"); Start-Sleep -Milliseconds 500; Talk; Start-Sleep -Milliseconds 900
$player.Play(); Start-Sleep -Milliseconds 1200; Shot "23-voice-overlay-listening"
$null = WaitFor { Heard 2 } 40
Check "overlay-heard" ((Heard 2) -match "(?i)dark mode") (Heard 2)
Start-Sleep -Seconds 5; Shot "24-voice-overlay-answer"

Get-Content $log -ErrorAction SilentlyContinue | Select-Object -Last 25
Check "transcript-not-logged" (-not ((Get-Content $log -Raw) -match "(?i)dark mode")) "the log has timings only"
Get-Content "$heard.err" -ErrorAction SilentlyContinue | Select-Object -Last 5
foreach ($p in $app, $np, $stt, $mock) { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue }
if ($env:GITHUB_STEP_SUMMARY) { "## Voice input`n``````" , (Get-Content $results), "``````" | Add-Content $env:GITHUB_STEP_SUMMARY }
if ($failed) { exit 1 }
