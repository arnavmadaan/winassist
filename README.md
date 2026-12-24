# Windows UI smoke screenshots

Commit a160e8076ce6207d6364fe3f4abf9983faaedc44, run 51606509595

## Overlay checks
```

PASS probe-sees-notepad foreground window is Notepad
PASS probe-selection selection: EditControl editable=true whole=true "hey can u send me the report by tmrw, thx"
PASS overlay-opens overlay window at 366,103,560,258
PASS fix-grammar-pressed 
PASS replace-pressed 
PASS notepad-replaced notepad now says: Hey, can you send me the report by tomorrow? Thanks.
```

## Voice checks
```

PASS speech-service-ready Whisper base.en
PASS no-microphone-message clear message, app still running: True
PASS virtual-microphone VB-CABLE recording devices: 1
PASS blocked-microphone-message points to the privacy setting
PASS microphone-recorded-and-transcribed HEARD 3.60s auth=no text='Switch to dark mode.'
PASS spoken-command-ran Windows is in dark mode
PASS window-follows-dark-mode brightness 0.1392157
PASS overlay-heard HEARD 3.86s auth=no text='Switch to dark mode.'
PASS transcript-not-logged the log has timings only
```

## 01-start.png
![01-start.png](01-start.png)

## 02-processes-and-search.png
![02-processes-and-search.png](02-processes-and-search.png)

## 03-approval.png
![03-approval.png](03-approval.png)

## 04-denied.png
![04-denied.png](04-denied.png)

## 05-alarm.png
![05-alarm.png](05-alarm.png)

## 06-dark-mode.png
![06-dark-mode.png](06-dark-mode.png)

## 07-wifi-off-approval.png
![07-wifi-off-approval.png](07-wifi-off-approval.png)

## 08-paste-key.png
![08-paste-key.png](08-paste-key.png)

## 09-paste-menu.png
![09-paste-menu.png](09-paste-menu.png)

## 10-paste-chat.png
![10-paste-chat.png](10-paste-chat.png)

## 11-overlay.png
![11-overlay.png](11-overlay.png)

## 11-wrong-address.png
![11-wrong-address.png](11-wrong-address.png)

## 12-fix-grammar.png
![12-fix-grammar.png](12-fix-grammar.png)

## 13-replaced.png
![13-replaced.png](13-replaced.png)

## 15-closed.png
![15-closed.png](15-closed.png)

## 20-voice-no-microphone.png
![20-voice-no-microphone.png](20-voice-no-microphone.png)

## 20b-voice-blocked.png
![20b-voice-blocked.png](20b-voice-blocked.png)

## 21-voice-listening.png
![21-voice-listening.png](21-voice-listening.png)

## 22-voice-dark-mode.png
![22-voice-dark-mode.png](22-voice-dark-mode.png)

## 23-voice-overlay-listening.png
![23-voice-overlay-listening.png](23-voice-overlay-listening.png)

## 24-voice-overlay-answer.png
![24-voice-overlay-answer.png](24-voice-overlay-answer.png)

## 10-probe-screenshot.jpg
![10-probe-screenshot.jpg](10-probe-screenshot.jpg)

# Settings smoke (week 2)

| check | tool | expect | pass | note |
|---|---|---|---|---|
| read personalisation | `personalization_get` | ok | yes |  |
| dark mode | `theme_set` | ok | yes |  |
| accent colour | `accent_color_set` | ok | yes |  |
| bad colour rejected | `accent_color_set` | reject | yes | invalid arguments: 'reddish' is not a hex colour like #0078D4 |
| wallpaper | `wallpaper_set` | ok | yes |  |
| wallpaper outside allowed folders rejected | `wallpaper_set` | reject | yes | not allowed: C:\Windows\System32\cmd.exe is outside the folders WinAssist may access. The user can add folders in Settings → Safety. |
| taskbar left + task view off | `taskbar_set` | ok | yes |  |
| taskbar auto-hide | `taskbar_set` | ok | yes |  |
| taskbar auto-hide off | `taskbar_set` | ok | yes |  |
| toggle back to light | `theme_set` | ok | yes |  |
| volume read | `volume_get` | either | yes | ok |
| volume set 35 | `volume_set` | either | yes | ok |
| volume out of range rejected | `volume_set` | reject | yes | invalid arguments: level must be between 0 and 100 |
| brightness read | `brightness_get` | either | yes | not supported on this platform: no screen here supports software brightness control (desktop monitors need DDC/CI switched on in their own menu; virtual machines have none) |
| wifi list | `wifi_list` | either | yes | not supported on this platform: Wi-Fi is not available (WLAN service not running or no adapter): The service has not been started. |
| bluetooth list | `bluetooth_list` | either | yes | not supported on this platform: Bluetooth is not available: Object server is stopping when OLE service contacts it |
| bluetooth connect without the device | `bluetooth_connect` | either | yes | not supported on this platform: Bluetooth is not available: Object server is stopping when OLE service contacts it |
| bluetooth radio | `radio_set` | either | yes | not supported on this platform: this PC has no Bluetooth radio |
| settings page | `settings_open` | ok | yes |  |
| open a Start menu app by name | `app_open` | ok | yes |  |
| unknown app is a clean error | `app_open` | either | yes | no app named 'no such app 123' is installed |
| schedule a task | `schedule_create` | ok | yes |  |
| scheduled task is listed | `schedule_list` | ok | yes |  |
| past one-off task rejected | `schedule_create` | reject | yes | invalid arguments: 2020-01-01 09:00 is in the past |
| delete scheduled task | `schedule_delete` | ok | yes |  |


## settings/00-before.png
![settings/00-before.png](settings/00-before.png)

## settings/01-dark-accent-wallpaper-taskbar.png
![settings/01-dark-accent-wallpaper-taskbar.png](settings/01-dark-accent-wallpaper-taskbar.png)

## settings/02-light.png
![settings/02-light.png](settings/02-light.png)

## settings/03-settings-app.png
![settings/03-settings-app.png](settings/03-settings-app.png)

# Phone access (week 3)

## phone/01-paired.png
<img src="phone/01-paired.png" width="360">

## phone/02-chat.png
<img src="phone/02-chat.png" width="360">

## phone/03-approval.png
<img src="phone/03-approval.png" width="360">

## phone/04-approved.png
<img src="phone/04-approved.png" width="360">

## phone/05-screen.png
<img src="phone/05-screen.png" width="360">

## phone/06-control.png
<img src="phone/06-control.png" width="360">

## phone/desktop-after-phone-control.png
<img src="phone/desktop-after-phone-control.png" width="360">

## phone/desktop-after-phone-settings.png
<img src="phone/desktop-after-phone-settings.png" width="360">

## phone/desktop-after-phone.png
<img src="phone/desktop-after-phone.png" width="360">

## phone/phone-1-listening.png
<img src="phone/phone-1-listening.png" width="360">

## phone/phone-1b-approval.png
<img src="phone/phone-1b-approval.png" width="360">

## phone/phone-2-done.png
<img src="phone/phone-2-done.png" width="360">

## phone/phone-3-live-screen.png
<img src="phone/phone-3-live-screen.png" width="360">

## phone/phone-4-live-screen-sent.png
<img src="phone/phone-4-live-screen-sent.png" width="360">

# Operating the PC from the phone

## phone/control/01-task-done.png
<img src="phone/control/01-task-done.png" width="360">

## phone/control/02-approval.png
<img src="phone/control/02-approval.png" width="360">

## phone/control/03-typed.png
<img src="phone/control/03-typed.png" width="360">

## phone/control/04-sky-result.png
<img src="phone/control/04-sky-result.png" width="360">

## phone/control/05-sky-replaced.png
<img src="phone/control/05-sky-replaced.png" width="360">

## phone/control/06-chat.png
<img src="phone/control/06-chat.png" width="360">

# Phone Settings screen

| check | pass |
|---|---|
| app operated from phone (Notepad text) | True |
| dark mode set from phone | True |
| taskbar left set from phone | True |
| phone photo is the wallpaper | True |
| model changed from phone | True |
| folder added from phone | True |
| phone access settings untouched | True |

## phone/settings/00-streaming.png
<img src="phone/settings/00-streaming.png" width="360">

## phone/settings/01-this-pc.png
<img src="phone/settings/01-this-pc.png" width="360">

## phone/settings/02-wallpaper-sent.png
<img src="phone/settings/02-wallpaper-sent.png" width="360">

## phone/settings/03-approval-sheet.png
<img src="phone/settings/03-approval-sheet.png" width="360">

## phone/settings/04-winassist-settings.png
<img src="phone/settings/04-winassist-settings.png" width="360">

## phone/settings/05-bad-folder.png
<img src="phone/settings/05-bad-folder.png" width="360">

## phone/settings/06-chat-after.png
<img src="phone/settings/06-chat-after.png" width="360">

## phone/settings/phone-photo.png
<img src="phone/settings/phone-photo.png" width="360">

# Installer (week 4)

| installer was built | True |
| installer exit code 0 | True |
| installed without admin under LocalAppData | True |
| uninstaller present | True |
| Start menu shortcut | True |
| start at login registered (--background) | True |
| listed in Installed apps | True |
| background start: running, no visible window | True |
| second launch exits (single instance) | True |
| first instance shows its window when launched again | True |
| only one WinAssist running | True |
| uninstaller exit code 0 | True |
| app stopped by uninstall | True |
| exe removed | True |
| Start menu shortcut removed | True |
| start at login removed | True |

## installer/00-background-start.png
![installer/00-background-start.png](installer/00-background-start.png)

## installer/01-after-second-launch.png
![installer/01-after-second-launch.png](installer/01-after-second-launch.png)
