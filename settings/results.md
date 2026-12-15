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

