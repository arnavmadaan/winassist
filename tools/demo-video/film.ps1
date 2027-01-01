# Films one scene: pwsh tools/demo-video/film.ps1 look|files|time|sky|paint|voice|phone
param([string]$Take = "look")
. "$PSScriptRoot\stage.ps1"
try {
  switch ($Take) {
    "look" {
      Set-Stage 2; Start-Model; Start-App
      [Stage]::Place($Main, 1000, 30, 850, 930); [Stage]::Front($Main); [Stage]::Jump(700, 620); Wait 1
      Record; Wait 1
      Say "Go dark, use my night wallpaper and an orange accent, and move the taskbar icons left"; Settle 5; Wait 3
    }
    "files" {
      $dl = "$Home2\Downloads"; New-Item -ItemType Directory -Force $dl, "$Home2\Documents" | Out-Null
      python "$Here\props.py" $dl "$Home2\Documents"
      Set-Stage 1; Start-Model; Start-App
      Start-Process explorer $dl; $ex = WaitWin "CabinetWClass" "" 30; Wait 4
      [Stage]::Place($ex, 40, 40, 1080, 900); [Stage]::Place($Main, 1160, 30, 720, 920); Wait 1; [Stage]::Front($Main); [Stage]::Jump(900, 700); Wait 1
      Record; Wait 1
      Say "Sort my Downloads into folders by type"; Settle 4; Wait 1.5
      Say "Delete the old installer"; $null = Element "Allow"; Mark "asks"; Wait 1.6; Tap "Allow" 800; Settle 3; Wait 1
      Say "Which documents mention the budget?"; Settle 3; Wait 1
      Start-Process msedge "about:blank"; Wait 3; [Stage]::Minimize((WaitWin "Chrome_WidgetWin_1" "" 15)); [Stage]::Front($Main); Wait .5
      Say "What's using the most memory?"; Settle 3; Wait 2
    }
    "time" {
      Set-Stage 2; Start-Model; Start-App
      [Stage]::Place($Main, 535, 30, 850, 930); [Stage]::Front($Main); [Stage]::Jump(420, 700); Wait 1
      while ((Get-Date).Second -gt 20) { Wait .5 }
      Record; Wait 1
      Say "Every weekday at 9, open Notepad"; $null = Element "Allow"; Mark "asks"; Wait 1.6; Tap "Allow" 800; Settle 3; Wait 1
      Say "Remind me in a minute to stretch"; Settle 3; Wait 1
      $null = Element "Snooze 10 min" 75; Mark "rings"; Wait 5
    }
    "sky" {
      Set-Stage 2; $doc = "$Home2\Documents\message.txt"
      Set-Content $doc "hey priya can u send me the final report by tmrw, wanna check it b4 the client call on fri thx" -NoNewline
      Start-Model; Start-App; Start-Process notepad $doc; $np = WaitWin "Notepad" "message" 20
      [Stage]::Minimize($Main); [Stage]::Place($np, 120, 90, 1150, 620); [Stage]::Front($np); [Stage]::Jump(900, 560); Wait 1.5
      Record; Wait 1.2
      [Stage]::SelectAll($np); Mark "selected"; Wait .9
      Mark "hotkey"; [Stage]::Chord([byte[]](0x11, 0x12, 0x57)); $pop = WaitWin "" "WinAssist" 10 780 870; Wait 1.6
      $r = [Stage]::Rect($pop); Mark "popup $($r -join ',')"
      [Stage]::Move($r[0] + 75, $r[1] + 200, 800); Wait .3; Mark "click Fix grammar"; [Stage]::Click(); Settle 2.2; Wait 1
      $r = [Stage]::Rect($pop); Mark "popup $($r -join ',')"; [Stage]::Move($r[0] + 90, $r[1] + 632, 700); Wait .3; Mark "click Replace"; [Stage]::Click(); Wait 4
    }
    "paint" {
      Set-Stage 1; Start-Model; Start-App
      [Stage]::Place($Main, 20, 30, 640, 920); [Stage]::Front($Main); [Stage]::Jump(700, 800); Wait 1
      # Paint remembers its place: open it once where the camera wants it.
      Start-Process mspaint; $p = WaitWin "MSPaintApp" "" 40; Wait 3; [Stage]::Place($p, 680, 30, 1220, 920); Wait 1; Get-Process mspaint | ForEach-Object { $null = $_.CloseMainWindow() }; Wait 2
      [Stage]::Front($Main); Record; Wait 1
      Say "Draw a house in Paint"
      $null = Element "Allow" 60; Mark "asks"; Wait 1.2; Tap "Allow" 700; Settle 5 60; Wait 3
    }
    "voice" {
      python -m pip install --quiet faster-whisper
      Add-Type -AssemblyName System.Speech; $raw = "$env:TEMP\raw.wav"; $tts = New-Object System.Speech.Synthesis.SpeechSynthesizer
      $fmt = New-Object System.Speech.AudioFormat.SpeechAudioFormatInfo 16000, Sixteen, Mono
      $tts.SetOutputToWaveFile($raw, $fmt); $tts.Speak("Remind me in one minute to stretch."); $tts.Dispose()
      python "$Here\..\voice-smoke\pad.py" $raw "$Out\voice-say.wav" 0.9 0.4
      $env:WINASSIST_MIC_WAV = "$Out\voice-say.wav"
      $script:Procs += Start-Process python -ArgumentList "-u", "$Here\..\voice-smoke\stt_server.py", "--whisper", "base.en" -RedirectStandardOutput "$Out\voice-stt.txt" -PassThru -WindowStyle Hidden
      for ($i = 0; $i -lt 180 -and -not ((Get-Content "$Out\voice-stt.txt" -ErrorAction SilentlyContinue) -match "READY"); $i++) { Wait 1 }
      Set-Stage 2 $false "night.png"; Start-Model; Start-App @{ voice = @{ service = "custom"; base_url = "http://127.0.0.1:18091/v1" } }
      [Stage]::Place($Main, 535, 30, 850, 930); [Stage]::Front($Main); [Stage]::Jump(420, 700); Wait 1
      while ((Get-Date).Second -gt 30) { Wait .5 }
      Record; Wait 1.2
      Mark "hotkey"; [Stage]::Chord([byte[]](0x11, 0x12, 0x56)); Wait 7; Settle 3; Wait 1
      $null = Element "Snooze 10 min" 75; Mark "rings"; Wait 5
    }
    "phone" {
      New-Item -ItemType Directory -Force "$Home2\Downloads" | Out-Null; Set-Content "$Home2\Downloads\old-installer.exe" "x"
      $link = "$env:TEMP\pair-link.txt"; $env:WINASSIST_DEV_PAIR_LINK_FILE = $link; $env:COMPUTERNAME = "SAM-PC"
      Set-Stage 1; Start-Model; Start-App @{ remote = @{ enabled = $true; transport = "lan"; port = 18766; allow_control = $true } }
      for ($i = 0; $i -lt 60 -and -not (Test-Path $link); $i++) { Wait 1 }
      [Stage]::Place($Main, 600, 30, 720, 920); [Stage]::Front($Main); Wait 1
      Record; Wait 1
      Tap "Settings"; Wait .8; Tap "Phone"; Wait .8; Tap "Pair a phone"; Wait 3.5; Mark "qr"; [Stage]::Press(0x1B); Wait .6; [Stage]::Press(0x1B); Wait 1
      Remove-Item $link; for ($i = 0; $i -lt 30 -and -not (Test-Path $link); $i++) { Wait .5 }; Wait .5
      [Stage]::Jump(1000, 990); [Stage]::Place($Main, 60, 30, 720, 920); Wait 1; Mark "phone"
      $ph = Start-Process node -ArgumentList "$Here\phone.cjs", (Get-Content $link -Raw), "$Out\phone" -PassThru -NoNewWindow; $null = $ph.Handle
      $asked = $false; $placed = $false
      for ($i = 0; $i -lt 900 -and -not $ph.HasExited; $i++) {
        Wait .2; $np = [Stage]::Find("Notepad", "", 200, 3000); if ($np -eq [IntPtr]::Zero) { continue }
        if (-not $placed) { [Stage]::Place($np, 840, 70, 900, 560); $placed = $true; Mark "notepad" }
        if (-not $asked -and (Test-Path "$Out\phone\need-drag")) {
          $asked = $true; $r = [Stage]::Rect($np); $x = $r[0] + 420; $y = $r[1] + 20
          [IO.File]::WriteAllText("$Out\phone\drag.json", ("[[{0:F4},{1:F4}],[{2:F4},{3:F4}]]" -f ($x / 1920), ($y / 1080), (($x + 110) / 1920), (($y + 300) / 1080)))
        }
      }; Wait 1
    }
  }
} catch { Mark "FAILED $_"; Write-Host $_.ScriptStackTrace } finally { Strike }
# A smaller copy to keep; the picture starts at the wall-clock time in the ffmpeg log.
$ff = (Get-ChildItem ffmpeg -Recurse -Filter ffmpeg.exe | Select-Object -First 1).FullName
if (Test-Path "$Out\$Take-raw.mkv") { & $ff -v error -y -i "$Out\$Take-raw.mkv" -c:v libx264 -preset medium -crf 15 -pix_fmt yuv444p -g 30 "$Out\$Take.mp4"; Remove-Item "$Out\$Take-raw.mkv" }
Get-ChildItem $Out | Format-Table Name, Length; Get-Content "$Out\$Take-marks.txt"
