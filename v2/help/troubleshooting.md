# Troubleshooting

Things that look broken but have a simple cause. Look here before you
[open an issue](https://github.com/Stevy2191/Sentinel/issues).

## The background of the sign-in page is not moving

Small colored orbs should travel along the lines behind the sign-in (login) box. The
eye above the box should burn and look around. If
you see the lines but no orbs, and the eye stands still, your computer or phone is asking apps and
websites for less motion, and Sentinel respects that. Nothing is wrong
with the browser or the server. It often works on one device and not on
another, because each device has its own setting.

If the orbs move and only the eye stands still, an administrator turned off
**Living eye on the sign-in page** in [Settings](settings.md), under **Look**.

To see the animation, change the setting on that device:

| System | Where | Set to |
| --- | --- | --- |
| Windows 11 | **Settings > Accessibility > Visual effects > Animation effects** | On |
| Windows 10 | **Settings > Ease of Access > Display > Show animations in Windows** | On |
| macOS | **System Settings > Accessibility > Motion > Reduce motion** (macOS 15 and older: under **Display**) | Off |
| iPhone, iPad | **Settings > Accessibility > Motion > Reduce Motion** | Off |
| Android | **Settings > Accessibility > Remove animations** (on some phones under **Color and motion** or **Visibility enhancements**) | Off |
| Linux (GNOME) | **Settings > Accessibility > Seeing > Reduced animation** | Off |
| Linux (KDE Plasma) | **System Settings > Workspace Behavior > General Behavior > Animation speed** | Anything but Instant |

The page usually follows at once; if not, reload it. The setting covers the
whole device, so other apps will move more too.

If you prefer less motion, leave it as it is: everything else in Sentinel
works the same.
