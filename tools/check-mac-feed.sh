#!/bin/sh
# Asks the Mac update feed what each installed copy would be offered, and fails when a copy
# would be offered the wrong thing.
#
#   sh tools/check-mac-feed.sh [feed]        (updates/macos-alpha.xml unless named)
#
# Sparkle decides, not the feed's order. In Sparkle 2.10 (SUAppcastDriver.m), an update check
# keeps the items on the default channel, which have no <sparkle:channel>, and those on a channel
# the copy allows; picks the one with the highest sparkle:version, wherever it sits in the feed;
# and offers it only when that is above the copy's own CFBundleVersion. A copy on Stable allows
# no channel and one on Experimental allows "experimental" (updates::sparkle_channels). Neither
# app replaces Sparkle's choice or its version comparison.
#
# That rule is applied here to a copy of every release the feed carries, on both channels, and
# the answers are printed. It fails when:
#   - an item has no build number, or two items share one;
#   - the items are not in falling build order, which is how a person reads the feed;
#   - a copy on Stable below the newest stable item is not offered that item;
#   - a copy on Experimental is not offered the newest item above it;
#   - any copy is offered a build that is not above its own.
# The last three follow from Sparkle's rule; they are here so the answers are read, not assumed.
#
# Both channels can carry a release at once. A stable release may come after a beta of a later
# version has already shipped, as 0.4.8 did after 0.5.0 beta 1: its build is lower, so it sits
# below the beta in the feed, copies on Stable are offered it, and copies on Experimental, and
# the beta's own copies, never see it.
set -eu

feed=${1:-"$(cd "$(dirname "$0")/.." && pwd)/updates/macos-alpha.xml"}
[ -r "$feed" ] || { echo "No feed at $feed" >&2; exit 2; }

# One line per item: "<build> <channel or -> <short version>".
items=$(awk '
    /<item>/ { inside = 1; build = ""; channel = "-"; label = ""; next }
    inside && /<sparkle:version>/ {
        line = $0; sub(/.*<sparkle:version>/, "", line); sub(/<\/sparkle:version>.*/, "", line); build = line
    }
    inside && /<sparkle:channel>/ {
        line = $0; sub(/.*<sparkle:channel>/, "", line); sub(/<\/sparkle:channel>.*/, "", line); channel = line
    }
    inside && /<sparkle:shortVersionString>/ {
        line = $0; sub(/.*<sparkle:shortVersionString>/, "", line); sub(/<\/sparkle:shortVersionString>.*/, "", line); label = line
    }
    /<\/item>/ { inside = 0; print (build == "" ? "?" : build), channel, label }
' "$feed")
[ -n "$items" ] || { echo "The feed has no items." >&2; exit 1; }

printf '%s\n' "$items" | awk '
    function offer(host, allow_experimental,    i, best) {
        best = 0
        for (i = 1; i <= n; i++) {
            if (channel[i] != "-" && !(allow_experimental && channel[i] == "experimental")) continue
            if (build[i] + 0 > best) best = build[i] + 0
        }
        return best > host ? best : 0
    }
    {
        n++; build[n] = $1; channel[n] = $2; $1 = ""; $2 = ""; sub(/^  /, ""); label[n] = $0
        if (build[n] !~ /^[0-9]+$/) { print "An item has no build number: " label[n]; failed = 1 }
        if (build[n] in seen) { print "Build " build[n] " appears twice."; failed = 1 }
        seen[build[n]] = n
        if (n > 1 && build[n] + 0 >= build[n - 1] + 0) {
            print "Build " build[n] " (" label[n] ") sits below " build[n - 1] "; the feed is not in falling order."
            failed = 1
        }
        if (channel[n] == "-" && build[n] + 0 > newest_stable) newest_stable = build[n] + 0
        if (build[n] + 0 > newest) newest = build[n] + 0
    }
    END {
        for (i = 1; i <= n; i++) name[build[i]] = label[i] (channel[i] == "-" ? "" : " (" channel[i] ")")
        for (i = 1; i <= n; i++) {
            host = build[i] + 0
            stable = offer(host, 0)
            experimental = offer(host, 1)
            printf "%-26s %6d  Stable: %-24s Experimental: %s\n", label[i], host,
                (stable ? name[stable] : "nothing"), (experimental ? name[experimental] : "nothing")
            if (stable && stable <= host || experimental && experimental <= host) {
                print "  A copy of build " host " would be offered a build that is not newer."; failed = 1
            }
            if (host < newest_stable && stable != newest_stable) {
                print "  A copy of build " host " on Stable is not offered the newest stable item, " newest_stable "."; failed = 1
            }
            if (host < newest && experimental != newest) {
                print "  A copy of build " host " on Experimental is not offered the newest item, " newest "."; failed = 1
            }
        }
        exit failed
    }
' || { echo "The Mac feed would offer installed copies the wrong update: $feed" >&2; exit 1; }
echo "Every copy in the feed is offered the right update."
