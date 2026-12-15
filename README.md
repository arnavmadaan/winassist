# Windows UI smoke screenshots

Commit 74b4cec7d9242eee046fc91dfc8826414b93d5a7, run 49665249565

## Overlay checks
```

PASS probe-sees-notepad foreground window is Notepad
PASS probe-selection selection: EditControl editable=true whole=true "hey can u send me the report by tmrw, thx"
PASS overlay-opens overlay window at 366,103,560,460
PASS fix-grammar-pressed 
PASS replace-pressed 
PASS notepad-replaced notepad now says: Hey, can you send me the report by tomorrow? Thanks.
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

## 11-overlay.png
![11-overlay.png](11-overlay.png)

## 12-fix-grammar.png
![12-fix-grammar.png](12-fix-grammar.png)

## 13-replaced.png
![13-replaced.png](13-replaced.png)

## 15-closed.png
![15-closed.png](15-closed.png)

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
| wallpaper outside allowed folders rejected | `wallpaper_set` | reject | yes | not allowed: C:\Windows\System32\cmd.exe is outside the folders WinAssist may access. The user can add folders in Settings → Allowed folders. |
| taskbar left + task view off | `taskbar_set` | ok | yes |  |
| taskbar auto-hide | `taskbar_set` | ok | yes |  |
| taskbar auto-hide off | `taskbar_set` | ok | yes |  |
| toggle back to light | `theme_set` | ok | yes |  |
| volume read | `volume_get` | either | yes | no playback device: Element not found. |
| volume set 35 | `volume_set` | either | yes | no playback device: Element not found. |
| volume out of range rejected | `volume_set` | reject | yes | invalid arguments: level must be between 0 and 100 |
| brightness read | `brightness_get` | either | yes | not supported on this platform: no screen here supports software brightness control (desktop monitors need DDC/CI switched on in their own menu; virtual machines have none) |
| wifi list | `wifi_list` | either | yes | not supported on this platform: Wi-Fi is not available (WLAN service not running or no adapter): The service has not been started. |
| bluetooth list | `bluetooth_list` | either | yes | not supported on this platform: Bluetooth is not available: Object server is stopping when OLE service contacts it |
| bluetooth radio | `radio_set` | either | yes | not supported on this platform: this PC has no Bluetooth radio |
| settings page | `settings_open` | ok | yes |  |


## settings/00-before.png
![settings/00-before.png](settings/00-before.png)

## settings/01-dark-accent-wallpaper-taskbar.png
![settings/01-dark-accent-wallpaper-taskbar.png](settings/01-dark-accent-wallpaper-taskbar.png)

## settings/02-light.png
![settings/02-light.png](settings/02-light.png)

## settings/03-settings-app.png
![settings/03-settings-app.png](settings/03-settings-app.png)
