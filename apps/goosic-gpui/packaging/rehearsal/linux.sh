#!/bin/bash
# Opens the AppImage as someone who had the GTK Flatpak would, and checks what they would find. For
# a throwaway Linux with xvfb, ImageMagick and Mesa: it works in a home folder of its own.
#
# Usage: bash linux.sh <AppImage, or the folder it unpacks to> <folder for screenshots>
# Optional GOOSIC_REHEARSAL_POSITION_PROBE: an executable for an authorized fixture.
# Its "start" action prepares playback in the running app; "sample" prints confirmed
# playback position in whole milliseconds, failing if the fixture is not playing.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd)
image=$(readlink -f "$1"); mkdir -p "$2"; shots=$(readlink -f "$2")
failures=0
check() { if eval "$2"; then echo "ok      $1"; else echo "FAILED  $1"; failures=$((failures + 1)); fi; }

HOME=$(mktemp -d); export HOME
unset XDG_CONFIG_HOME XDG_DATA_HOME XDG_CACHE_HOME
export XDG_RUNTIME_DIR=$HOME/run; mkdir -m 700 "$XDG_RUNTIME_DIR"
export APPIMAGE_EXTRACT_AND_RUN=1 NO_AT_BRIDGE=1
if [ -d "$image" ]; then
    ln -s "$image/AppRun" "$HOME/Goosic.AppImage"
else
    cp "$image" "$HOME/Goosic.AppImage"; chmod +x "$HOME/Goosic.AppImage"
fi
# A container has nobody to clear away processes that have ended.
alive() { ps -eo stat=,args= | awk '$1 !~ /^Z/' | grep -E "$1" | grep -vE "grep|rehearsal"; }

account=11111111-1111-4111-8111-111111111111
profile=abcdef12-2222-4222-8222-222222222222
flatpak=$HOME/.var/app/io.github.analogicgoose.Goosic
jar=$flatpak/data/goosic/profiles/$(echo $profile | tr a-z A-Z)/data
mkdir -p "$flatpak/config/goosic" "$jar"
cat > "$flatpak/config/goosic/accounts.json" <<J
{"version":1,"epoch":1,"activeAccountId":"$account","accounts":[{"id":"$account","webkitProfileId":"$profile","displayName":"Rehearsal"}]}
J
# The jar libsoup keeps, with a cookie nobody issued.
sqlite3 "$jar/cookies.sqlite" "CREATE TABLE moz_cookies (id INTEGER PRIMARY KEY, name TEXT, value TEXT, host TEXT, path TEXT, expiry INTEGER, lastAccessed INTEGER, isSecure INTEGER, isHttpOnly INTEGER, sameSite INTEGER);
INSERT INTO moz_cookies VALUES (1,'REHEARSAL','kept','.youtube.com','/',4102444800,0,1,0,0);"

export DISPLAY=:77
Xvfb :77 -screen 0 1280x800x24 > /dev/null 2>&1 & screen=$!
sleep 2
run() { "$HOME/Goosic.AppImage" > "$shots/$1.log" 2>&1 & app=$!; }
shot() { import -window root "$shots/$1.png" 2>/dev/null; }

run 1-from-flatpak
sleep 40; shot 1-from-flatpak
ours=$HOME/.local/share/goosic/gpui-web-profiles/$profile
check 'the shell is running' 'pgrep -x goosic > /dev/null'
check 'its service is running' 'pgrep -f usr/bin/goosic-service > /dev/null'
check 'its web host is running' 'pgrep -f libexec/goosic-web-host > /dev/null'
check 'WebKit'"'"'s own processes are the ones that came with it' 'pgrep -f "lib/x86_64-linux-gnu/webkit2gtk-4.1/WebKitWebProcess" > /dev/null'
check 'WebKit has a network process' 'pgrep -f WebKitNetworkProcess > /dev/null'
check 'the Flatpak'"'"'s account came over' 'grep -q "$account" "$HOME/.config/goosic/accounts.json"'
check 'its cookies are in use' '[ "$(sqlite3 "$ours/cookies.sqlite" "SELECT value FROM moz_cookies WHERE name='"'REHEARSAL'"'")" = kept ]'
check 'its page was reached, and left cookies in the same jar' '[ "$(sqlite3 "$ours/cookies.sqlite" "SELECT count(*) FROM moz_cookies")" -gt 1 ]'
check 'the Flatpak still has its own' '[ -f "$jar/cookies.sqlite" ] && [ -f "$flatpak/config/goosic/accounts.json" ]'
timeout 20 "$HOME/Goosic.AppImage" > /dev/null 2>&1; second=$?
check 'opening it again leaves by itself' '[ "$second" -eq 0 ]'
ps -eo pid,stat,etime,args | grep -E '[u]sr/bin/goosic|[G]oosic.AppImage'
check 'opening it again does not start a second one' '[ "$(alive "usr/bin/goosic$" | wc -l)" -eq 1 ]'
cat "$HOME/.config/goosic/logs/goosic-gpui.log" 2>/dev/null
pkill -x goosic; sleep 5
alive "goosic-web-host|goosic-service|WebKit.*Process"
check 'closing it ends all of it' '! alive "goosic-web-host|goosic-service" > /dev/null'
pkill -f 'usr/bin/goosic|libexec/goosic'; sleep 1

rm "$HOME/.config/goosic/accounts.json" && rm -r "$flatpak"
# Never start the external demo song. Without a fixture the lifetime checks still
# run, but cannot tell whether playback progresses.
unset GOOSIC_DEMO_SONG
probe=${GOOSIC_REHEARSAL_POSITION_PROBE:-}
position() {
    local sample
    sample=$(timeout 10 "$probe" sample) || return 1
    [[ "$sample" =~ ^[0-9]{1,12}$ ]] || return 1
    printf '%s\n' "$((10#$sample))"
}
if [ -z "$probe" ]; then
    echo 'SKIPPED background playback progression (no deterministic playback fixture)'
fi
run 2-guest-window
sleep 40; shot 2-guest-window
check 'it is still running' 'pgrep -x goosic > /dev/null'
if [ -n "$probe" ]; then
    check 'authorized fixture starts' 'timeout 30 "$probe" start'
    check 'fixture is playing before close' 'before=$(position)'
fi
python3 "$here/close_window.py" Goosic; closed=$?
check 'the main window was asked to close' '[ "$closed" -eq 0 ]'
sleep 5
python3 "$here/close_window.py" --find Goosic; found=$?
check 'the main window is absent (not an X11 probe error)' '[ "$found" -eq 3 ]'
if [ -n "$probe" ]; then
    check 'fixture is playing after close' 'closed_start=$(position) && [ "$closed_start" -ge "$before" ]'
fi
sleep 40
if [ -n "$probe" ]; then
    check 'fixture progresses while the window is closed' 'closed_end=$(position) && [ "$closed_end" -gt "$closed_start" ]'
fi
check 'closing the window leaves Goosic running' 'pgrep -x goosic > /dev/null'
check 'closing the window leaves its web host running' 'pgrep -f libexec/goosic-web-host > /dev/null'
shot 2b-window-closed
timeout 20 "$HOME/Goosic.AppImage" > "$shots/2c-reopen.log" 2>&1
sleep 10; shot 2c-reopened
check 'opening it again brings the window back' 'python3 "$here/close_window.py" --find Goosic'
if [ -n "$probe" ]; then
    check 'fixture progresses after reopening' 'reopened=$(position) && [ "$reopened" -gt "$closed_end" ]'
fi
cat "$HOME/.config/goosic/logs/goosic-gpui.log" 2>/dev/null
pkill -x goosic; sleep 3
for view in changelog whats-new; do
    unset GOOSIC_DEMO_SONG
    GOOSIC_SHOW=$view run 4-$view
    sleep 30; shot 4-$view
    pkill -x goosic; sleep 3
done
# The AppImage brings its own UI font, so a system with only DejaVu still has every weight.
cat "$shots"/*.log "$HOME/.config/goosic/logs/"*.log 2>/dev/null | grep 'failed to load font' | sort | uniq -c | head
check 'every font it asks for loads' '! cat "$shots"/*.log "$HOME/.config/goosic/logs/"*.log 2>/dev/null | grep -q "failed to load font"'
if [ -f "$image" ]; then
    echo '== The new app updating itself'
    unset GOOSIC_DEMO_SONG
    cp "$image" "$HOME/next"; next=$(stat -c %i "$HOME/next")
    GOOSIC_UPDATE_FILE=$HOME/next run 3-updated-itself
    sleep 40; shot 3-updated-itself
    check 'the new file took the old one'"'"'s place' '[ "$(stat -c %i "$HOME/Goosic.AppImage")" = "$next" ]'
    check 'the updated app opened by itself' '[ "$(alive "usr/bin/goosic$" | wc -l)" -eq 1 ] && ! kill -0 $app 2> /dev/null'
    check 'its web host is running' 'pgrep -f libexec/goosic-web-host > /dev/null'
    pkill -x goosic; sleep 2
fi
kill $screen
for log in "$shots"/*.log; do echo "== $log"; tail -40 "$log"; done
[ "$failures" -eq 0 ] || { echo "$failures checks failed"; exit 1; }
