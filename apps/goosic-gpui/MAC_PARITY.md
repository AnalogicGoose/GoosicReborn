# Replacing the SwiftUI app on the Mac

On 2026-12-21 the owner made this shell the Mac's next app. It ships in the betas since 0.5.0
beta 1, and in stable from 0.5.0, which the owner decided on 2026-12-27 does not wait for parity.
This page tracks what the SwiftUI app does and whether it has been seen to work here. The Windows
list is [`PARITY.md`](PARITY.md), and most screens are the same code, so only what the Mac asks
for itself is listed here.

**Seen** means someone watched it work in the packaged app on a Mac. A build or a passing test is
not that. Everything seen so far was as a guest, on one Apple silicon Mac with macOS 27.3.

| What the SwiftUI app does | Here | State on 2026-12-21 |
|---|---|---|
| Liquid Glass from the system | `native_glass.rs` in the vendored platform | Seen. On macOS 26 and later SparkGlass is never started. Small buttons that scroll with a page are a plain translucent fill, because a system view follows the page a frame late |
| Menu bar | `menu_bar.rs` | Seen: names, greyed items, Play, Pause, Close, About and Quit |
| Closing the window keeps the music, the Dock brings it back | `mac.rs` | Seen |
| Now Playing and the media keys | `now_playing.rs` in the web host | Seen: title, artist, album, times, play, pause, next and previous. Seeking from Control Center is built, not seen |
| Updates through Sparkle | `mac.rs`, `tools/package-macos.sh` | A copy of the released 0.4.8 beta 7 updated itself to this shell from a local feed, with a test identifier and key, and kept its account and WebKit profile. That copy then updated itself to a later build of this shell the same way |
| `Goosic.app`, icon, signature | `tools/package-macos.sh` | Seen for Apple silicon. The released ZIP is universal, and the release workflow checks that both halves are in it; nobody has run it on an Intel Mac |
| Discord status | `discord.rs` | Tested against a stand-in for Discord, not against Discord itself |
| Pause for sleep | `mac.rs` | Built, not seen |
| Settings and queue carried over from the SwiftUI app | `preferences.rs`, `saved_queue.rs` | The queue was seen to carry over. The settings are built, not seen |
| Sign-ins carried over | the bundle identifier, which names WebKit's stores | Not seen. A person's own sign-in has to confirm it |
| Accounts, Liked Music, likes, playlist editing | shared | Needs a real account |

**Not here yet**

- Editing a playlist's description.
- The sleep timer in the menu bar. It is in the player's menu.
- The Liquid Glass slider. macOS draws the glass, so its own setting applies and the row is hidden.
- A check with VoiceOver, in full screen and on a second display.
- A check on Macs before macOS 26, which have no system glass and fall back to SparkGlass.
