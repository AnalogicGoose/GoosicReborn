#!/bin/sh
# Runs a release from its release branch to a draft, and the Mac update feed after it is published.
#
# A version is x.y.z, or x.y.z-beta.N for the Nth beta of it (Apple's scheme); a beta is always
# published as an experimental release.
#
#   sh tools/release.sh <x.y.z>        the whole release up to its draft: freeze the version,
#                                      open the deploy pull request, wait for Codex, and ship
#                                      when Codex finds nothing. A finding stops it before
#                                      shipping, with the review's link.
#   sh tools/release.sh prepare <x.y.z>
#                                      the same, but stop once the deploy pull request is open
#   sh tools/release.sh ship <x.y.z>   merge the deploy pull request once CI is green; the
#                                      release workflow then tags it and builds the draft
#   sh tools/release.sh feed <x.y.z>   after the draft is published: sign the Mac ZIP and add it
#                                      to updates/macos-alpha.xml on development. The Mac feed
#                                      workflow runs this on publication; run it by hand only
#                                      when that workflow could not.
#
#   sh tools/release.sh cut <x.y> [<commit>]
#                                      start release/<x.y> from development, or from a commit of
#                                      it. The first beta of a new x.y.0 does this by itself.
#   sh tools/release.sh carry <x.y>    merge release/<x.y> into development once CI is green. The
#                                      Carry fixes forward workflow runs this on every push there.
#
# Every version x.y.z ships from release/<x.y>, which takes fixes only, while development stays
# open for features. See "The release cycle" in docs/RELEASING.md.
#
# The feed step signs with the private key in SPARKLE_PRIVATE_KEY when that is set, which is how
# the workflow passes its secret, and otherwise with the key in this Mac's keychain.
#
# Before freezing, it asks tools/release-train.sh whether the release train allows this version
# yet; see "The release cycle" in docs/RELEASING.md.
#
# Every step can be run again: it finds what an earlier run already did and carries on from
# there, so an interrupted release is resumed by repeating the same command. It never touches
# the checkout it is run from; the work happens in a temporary worktree. See docs/RELEASING.md.
#
# The branches have no required checks, so `gh pr merge --auto` would merge at once instead of
# waiting. This script waits for every check itself and merges only when they have all passed.
set -eu

usage() {
    echo "Usage: sh tools/release.sh [prepare|ship|feed] <x.y.z | x.y.z-beta.N>" >&2
    echo "       sh tools/release.sh cut <x.y> [<commit>] | carry <x.y>" >&2
    exit 2
}

case "${1:-}" in
    prepare | ship | feed | cut | carry) step=$1; version=${2:-} ;;
    *) step=release; version=${1:-} ;;
esac
case $step in
    cut | carry) pattern='^[0-9]+\.[0-9]+$' ;;
    *) pattern='^[0-9]+\.[0-9]+\.[0-9]+(-beta\.[1-9][0-9]?)?$' ;;
esac
printf '%s\n' "$version" | grep -Eq "$pattern" || usage
# The branch this version ships from.
case $step in
    cut | carry) lane="release/$version" ;;
    *) lane=${version%-beta.*}; lane="release/${lane%.*}" ;;
esac
tag="v$version"
# What a person reads: 0.4.7-beta.2 is "0.4.7 beta 2".
label=$(printf '%s' "$version" | sed 's/-beta\./ beta /')

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
command -v gh >/dev/null || { echo "The GitHub CLI (gh) is required." >&2; exit 1; }
gh auth status >/dev/null 2>&1 || { echo "Sign in first: gh auth login" >&2; exit 1; }
git fetch --quiet origin

say() { printf '\n==> %s\n' "$*"; }

# The open pull request from $1 into $2, or nothing.
open_pr() {
    gh pr list --state open --head "$1" --base "$2" --json number --jq '.[0].number // empty'
}

# Opens a pull request from $1 into $2 unless one is open, and prints its number.
ensure_pr() {
    head=$1 base=$2 title=$3 body=$4
    number=$(open_pr "$head" "$base")
    if [ -z "$number" ]; then
        gh pr create --head "$head" --base "$base" --title "$title" --body "$body" >/dev/null
        number=$(open_pr "$head" "$base")
    fi
    echo "$number"
}

# Waits until every check on pull request $1 has finished, fails if one failed, then merges it
# with a merge commit, which is what the branch history is built from.
merge_when_green() {
    number=$1
    say "Waiting for CI on #$number"
    empty=0
    passed=0
    # gh exits 0 when every check passed, 8 while any is pending, and 1 both when one failed and
    # when none is reported. None is reported for a moment after a push, and again whenever the
    # base moves and the checks restart, which is what happens to the second pull request into
    # development once the first merges. So "none" is waited out, never read as a failure, and a
    # pass is believed only when it is still a pass on the next look.
    while :; do
        code=0
        output=$(gh pr checks "$number" 2>&1) || code=$?
        # The carry workflow runs on the very commit it merges, so its own job is one of these
        # checks and would be waited for until it timed out. When nothing else is pending and
        # another check has passed, the rest are what it waited for.
        if [ "$code" -eq 8 ] && [ -n "${GOOSIC_OWN_CHECK:-}" ]; then
            others=$(printf '%s\n' "$output" | awk -F'\t' -v own="$GOOSIC_OWN_CHECK" '$1 != own { print $2 }')
            if printf '%s\n' "$others" | grep -qx pass && ! printf '%s\n' "$others" | grep -qx pending; then
                code=0
            fi
        fi
        case $code in
            0)
                passed=$((passed + 1))
                [ "$passed" -lt 2 ] || break
                sleep 20
                ;;
            8)
                passed=0
                sleep 30
                ;;
            *)
                passed=0
                if printf '%s' "$output" | grep -q "no checks reported"; then
                    empty=$((empty + 1))
                    [ "$empty" -lt 40 ] || { echo "No checks reported on #$number." >&2; exit 1; }
                    sleep 15
                else
                    printf '%s\n' "$output" | grep -v -e '	pass	' -e '	skipping	' >&2 || true
                    echo "CI failed on #$number: $(gh pr view "$number" --json url --jq .url)" >&2
                    exit 1
                fi
                ;;
        esac
    done
    gh pr merge "$number" --merge >/dev/null
    echo "Merged #$number."
}

workspace_version() {
    git show "$1:Cargo.toml" | sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\([^"]*\)"/\1/p'
}

worktree=""
cleanup() { [ -z "$worktree" ] || git worktree remove --force "$worktree" >/dev/null 2>&1 || true; }
trap cleanup EXIT INT TERM

# A worktree on branch $1, cut from origin/$2 (development unless named) when it is new.
work_on() {
    worktree=$(mktemp -d "${TMPDIR:-/tmp}/goosic-release.XXXXXX")
    rmdir "$worktree"
    if git rev-parse --verify --quiet "origin/$1" >/dev/null; then
        git worktree add --quiet -B "$1" "$worktree" "origin/$1"
    else
        git worktree add --quiet -B "$1" "$worktree" "origin/${2:-development}"
    fi
}

# A published release that never reached the Mac feed looks like nothing at all: every Mac just
# reports itself up to date. Say so before another release is started on top of it.
warn_about_mac_feed() {
    last=$(gh release list --exclude-drafts --limit 30 --json tagName --jq '.[].tagName' \
        | grep -E '^v[0-9]+\.[0-9]+\.[0-9]+(-beta\.[0-9]+)?$' | head -n 1) || true
    [ -n "$last" ] && [ "$last" != "$tag" ] || return 0
    last_label=$(printf '%s' "${last#v}" | sed 's/-beta\./ beta /')
    git show origin/development:updates/macos-alpha.xml \
        | grep -q "<sparkle:shortVersionString>$last_label</sparkle:shortVersionString>" \
        || echo "Warning: installed Macs were never offered $last_label. Run: sh tools/release.sh feed ${last#v}" >&2
}

lane_exists() { git rev-parse --verify --quiet "refs/remotes/origin/$lane" >/dev/null; }

# Starts release/<x.y>. A fix still waiting on an older release branch would be missing from the
# new one, so every one of them must have reached development first.
start_lane() {
    from=${1:-origin/development}
    ! lane_exists || { echo "$lane already exists."; return 0; }
    git merge-base --is-ancestor "$from" origin/development \
        || { echo "$from is not part of development." >&2; exit 1; }
    for older in $(git for-each-ref --format='%(refname:lstrip=3)' refs/remotes/origin/release \
        | grep -E '^release/[0-9]+\.[0-9]+$'); do
        git merge-base --is-ancestor "origin/$older" "$from" \
            || { echo "$older has fixes $from lacks. Run: sh tools/release.sh carry ${older#release/}" >&2; exit 1; }
    done
    git push --quiet origin "$(git rev-parse "$from^{commit}"):refs/heads/$lane"
    git fetch --quiet origin
    say "$lane is open for fixes; development stays open for features."
}

# Brings a release branch's fixes into development, so no bug fixed in a release returns in the
# next one. A conflict needs a person or an assistant who knows both sides.
carry() {
    lane_exists || { echo "There is no $lane." >&2; exit 1; }
    if git merge-base --is-ancestor "origin/$lane" origin/development; then
        echo "development already has everything in $lane."
        return 0
    fi
    number=$(ensure_pr "$lane" development "Carry $lane into development" \
        "Brings the fixes made for the release into development. Opened by \`tools/release.sh carry\`.")
    if ! git merge-tree --write-tree origin/development "origin/$lane" >/dev/null 2>&1; then
        echo "$lane conflicts with development, so #$number needs a hand. Cut fix/carry-$version from" >&2
        echo "development, merge origin/$lane into it, keep both intentions, and open it into development." >&2
        exit 4
    fi
    merge_when_green "$number"
}

prepare() {
    notes="docs/RELEASE_$version.md"
    warn_about_mac_feed
    # The release train decides whether this version may go out yet: betas a day apart, and
    # stable only after its last beta's quiet days. A repeat of a release already frozen skips
    # it, so an interrupted run can always be resumed.
    if ! lane_exists || [ "$(workspace_version "origin/$lane")" != "$version" ]; then
        sh tools/release-train.sh release "$version"
    fi
    # Before the freeze, while the version's name can still change.
    say "Asking earlier versions whether they would offer $version"
    sh tools/check-updaters.sh "$version"

    if ! lane_exists; then
        case $version in
            *.0-beta.1) start_lane ;;
            *) echo "There is no $lane to ship $version from. Start it: sh tools/release.sh cut ${lane#release/}" >&2; exit 1 ;;
        esac
    fi

    # Freeze the version on its release branch, with its notes.
    if [ "$(workspace_version "origin/$lane")" = "$version" ]; then
        echo "$lane is already at $version."
    else
        if ! git cat-file -e "origin/$lane:$notes" 2>/dev/null && [ ! -f "$notes" ]; then
            echo "Write $notes first; the release publishes it as the notes." >&2
            exit 1
        fi
        case $version in
            *-beta.*)
                if [ -f "$notes" ]; then first=$(head -n 1 "$notes")
                else first=$(git show "origin/$lane:$notes" 2>/dev/null | head -n 1); fi
                printf '%s\n' "$first" | grep -q '<!-- channel: experimental -->' \
                    || { echo "A beta is experimental: start $notes with <!-- channel: experimental -->." >&2; exit 1; }
                ;;
        esac
        branch="release/$version"
        work_on "$branch" "$lane"
        [ -f "$worktree/$notes" ] || cp "$notes" "$worktree/$notes"
        if [ "$(workspace_version "$branch")" != "$version" ]; then
            (cd "$worktree" && sh tools/bump-version.sh "$version" >/dev/null)
        fi
        (
            cd "$worktree"
            git add -A
            git diff --cached --quiet || git commit --quiet -m "Freeze the version at $version

Moves every version default a release reads to $version and adds its notes, before the
deploy pull request opens, so the deployment carries the final number."
            git push --quiet -u origin "$branch"
        )
        cleanup
        worktree=""
        number=$(ensure_pr "$branch" "$lane" "Freeze the version at $version" \
            "Moves every version default to $version and adds \`$notes\`. Opened by \`tools/release.sh\`.")
        merge_when_green "$number"
        git fetch --quiet origin
    fi

    [ "$(workspace_version "origin/$lane")" = "$version" ] \
        || { echo "$lane is not at $version yet." >&2; exit 1; }

    # The deploy pull request is reviewed once by Codex. Its diff covers everything since
    # the last release.
    deploy=$(ensure_pr "$lane" main "Deploy $version" \
        "Deploys $version. Notes: \`docs/RELEASE_$version.md\`. Opened by \`tools/release.sh\`, which ships it once CI is green and Codex finds nothing.")
    ask_codex "$deploy"
    say "Deploy pull request: $(gh pr view "$deploy" --json url --jq .url)"
}

# Codex keeps a machine-readable summary in a comment on the pull request: the commit it
# reviewed, whether that review is complete, and whether any finding is unresolved. A clean
# result is that comment and a receipt, never a pull request review, so waiting for a review
# would wait forever. Prints clean, findings, or pending for pull request $1's head commit.
codex_state() {
    head=$(gh pr view "$1" --json headRefOid --jq .headRefOid)
    state=$(gh api --paginate "repos/{owner}/{repo}/issues/$1/comments" --jq '.[]
        | select(.user.login == "chatgpt-codex-connector[bot]")
        | select(.body | test("codex-review-state:v1"))
        | .body | capture("codex-review-state:v1 (?<j>\\{.*?\\}) -->").j | fromjson | .code_review
        | "\(.commit_sha) \(.status) \(.has_unresolved_findings)"' | tail -n 1)
    case "$state" in
        "$head completed false") echo clean ;;
        "$head completed true") echo findings ;;
        *) echo pending ;;
    esac
}

# Asks Codex to review pull request $1, unless it already reviewed the head commit or was asked
# since that commit was made.
ask_codex() {
    [ "$(codex_state "$1")" = pending ] || return 0
    head=$(gh pr view "$1" --json headRefOid --jq .headRefOid)
    since=$(gh api "repos/{owner}/{repo}/commits/$head" --jq .commit.committer.date)
    asked=$(gh api --paginate "repos/{owner}/{repo}/issues/$1/comments" \
        --jq '.[] | select(.body | startswith("@codex review")) | .created_at' | tail -n 1)
    if [ -z "$asked" ] || [ "$asked" \< "$since" ]; then
        gh pr comment "$1" --body "@codex review" >/dev/null
        echo "Codex has been asked to review #$1."
    fi
}

# Waits for Codex's verdict on pull request $1. Codex usually answers in two to four minutes;
# half an hour without one means it is not coming, and a person should look.
wait_for_codex() {
    say "Waiting for Codex on #$1"
    waited=0
    while :; do
        verdict=$(codex_state "$1")
        case $verdict in
            clean) echo "Codex found no major issues."; return 0 ;;
            findings)
                echo "Codex has findings on #$1: $(gh pr view "$1" --json url --jq .url)" >&2
                echo "Fix the ones that block the release on $lane, then run this again." >&2
                exit 3
                ;;
        esac
        [ "$waited" -lt 1800 ] || {
            echo "No Codex verdict on #$1 after 30 minutes. Look at the pull request, then run:" >&2
            echo "    sh tools/release.sh ship $version" >&2
            exit 3
        }
        sleep 20
        waited=$((waited + 20))
    done
}

# The whole release up to its draft, in one command.
release() {
    prepare
    wait_for_codex "$deploy"
    ship
}

ship() {
    deploy=$(open_pr "$lane" main)
    [ -n "$deploy" ] || { echo "No open deploy pull request from $lane into main." >&2; exit 1; }
    [ "$(workspace_version "origin/$lane")" = "$version" ] \
        || { echo "$lane is not at $version." >&2; exit 1; }
    merge_when_green "$deploy"
    say "Deployed. The release workflow tags $tag and builds the draft."
    echo "Follow it with: gh run list --workflow Release --limit 1"
    echo "Inspect the downloads and publish the draft. Publishing starts the Mac feed workflow,"
    echo "which offers $version to installed Macs: gh run list --workflow 'Mac update feed' --limit 1"
}

feed() {
    # A repeat after the feed item merged has nothing left to do; the merged pull request is no
    # longer open, so looking for one would try to open another.
    if git show origin/development:updates/macos-alpha.xml \
        | grep -q "<sparkle:shortVersionString>$label</sparkle:shortVersionString>"; then
        say "development's feed already offers $label to installed Macs."
        return 0
    fi
    [ "$(gh release view "$tag" --json isDraft --jq .isDraft)" = false ] \
        || { echo "Publish the $tag draft first; the feed points at its download." >&2; exit 1; }
    sign=${SPARKLE_SIGN_UPDATE:-}
    for candidate in "$HOME/Library/Caches/goosic-swift-build/artifacts/sparkle/Sparkle/bin/sign_update" \
        "$root/apps/goosic-swift/.build/artifacts/sparkle/Sparkle/bin/sign_update"; do
        [ -n "$sign" ] || [ ! -x "$candidate" ] || sign=$candidate
    done
    [ -n "$sign" ] || { echo "sign_update not found: run make build-swift, or set SPARKLE_SIGN_UPDATE." >&2; exit 1; }

    # An experimental release reaches only Macs that chose the experimental channel: Sparkle
    # skips an item whose channel the copy has not allowed, and older copies allow none.
    channel_line=""
    kind="macOS alpha"
    if [ "$(gh release view "$tag" --json isPrerelease --jq .isPrerelease)" = true ]; then
        channel_line="            <sparkle:channel>experimental</sparkle:channel>"
        kind="macOS experimental"
    fi

    zip="Goosic-$version-macos-universal.zip"
    scratch=$(mktemp -d "${TMPDIR:-/tmp}/goosic-feed.XXXXXX")
    gh release download "$tag" --pattern "$zip" --dir "$scratch"
    (cd "$scratch" && unzip -q "$zip" Goosic.app/Contents/Info.plist)
    build=$(/usr/libexec/PlistBuddy -c 'Print :CFBundleVersion' "$scratch/Goosic.app/Contents/Info.plist")
    trusted=$(/usr/libexec/PlistBuddy -c 'Print :SUPublicEDKey' "$scratch/Goosic.app/Contents/Info.plist")
    # Prints sparkle:edSignature="…" length="…". The key goes to sign_update on standard input,
    # so it is never written to a file or shown in a process list.
    if [ -n "${SPARKLE_PRIVATE_KEY:-}" ]; then
        signature=$(printf '%s\n' "$SPARKLE_PRIVATE_KEY" | "$sign" --ed-key-file - "$scratch/$zip")
    elif [ -n "${SPARKLE_ED_KEY_FILE:-}" ]; then
        signature=$("$sign" --ed-key-file "$SPARKLE_ED_KEY_FILE" "$scratch/$zip")
    else
        signature=$("$sign" "$scratch/$zip")
    fi
    # Sparkle installs an update only when its signature verifies against the public key inside
    # the app, so a feed item signed with any other key is an update no Mac will ever install.
    # Refuse it here, before it is merged and every Mac is offered it.
    edsig=$(printf '%s' "$signature" | sed -n 's/.*sparkle:edSignature="\([^"]*\)".*/\1/p')
    swift "$root/tools/verify-sparkle-signature.swift" "$scratch/$zip" "$edsig" "$trusted" \
        || { echo "The signing key is not the one installed Macs trust; the feed is unchanged." >&2; exit 1; }
    rm -rf "$scratch"

    branch="release/sparkle-$version"
    work_on "$branch"
    feedfile="$worktree/updates/macos-alpha.xml"
    if grep -q "<sparkle:shortVersionString>$label</sparkle:shortVersionString>" "$feedfile"; then
        echo "The feed already offers $label."
    else
        newest=$(sed -n 's:.*<sparkle\:version>\([0-9]*\)</sparkle\:version>.*:\1:p' "$feedfile" | sort -n | tail -1)
        # A release normally has the highest build. A stable release may follow a beta of a later
        # version, as 0.4.8 followed 0.5.0 beta 1: Sparkle picks the highest build a copy's
        # channels allow, wherever it sits, so the item goes below the newer betas and is offered
        # to copies on Stable only. That needs every item at or above its build to be on a
        # channel, which copies on Stable never read, and its build above every stable item.
        if [ "$build" -le "${newest:-0}" ]; then
            [ -z "$channel_line" ] \
                || { echo "Build $build is not above the feed's newest, $newest; Sparkle would offer nothing." >&2; exit 1; }
            awk -v build="$build" '
                /<item>/ { inside = 1; v = ""; ch = ""; next }
                inside && /<sparkle:version>/ { v = $0; gsub(/[^0-9]/, "", v) }
                inside && /<sparkle:channel>/ { ch = "yes" }
                /<\/item>/ {
                    inside = 0
                    if (v + 0 == build + 0) { print "Build " build " is already in the feed."; bad = 1 }
                    else if (v + 0 > build + 0 && ch == "") { print "Stable build " v " is above " build "; copies on Stable would never be offered it."; bad = 1 }
                }
                END { exit bad }' "$feedfile" >&2 \
                || { echo "The feed is unchanged." >&2; exit 1; }
            echo "Build $build is below the newest beta, $newest; it goes under the betas and reaches copies on Stable."
        fi
        url="https://github.com/AnalogicGoose/GoosicReborn/releases"
        item=$(mktemp)
        cat > "$item" <<EOF
        <item>
            <title>$label $kind</title>
            <pubDate>$(LC_ALL=C date -u '+%a, %d %b %Y %H:%M:%S +0000')</pubDate>
            <sparkle:version>$build</sparkle:version>
            <sparkle:shortVersionString>$label</sparkle:shortVersionString>
            <sparkle:minimumSystemVersion>14.0</sparkle:minimumSystemVersion>
            <sparkle:releaseNotesLink>$url/tag/$tag</sparkle:releaseNotesLink>
$channel_line
            <enclosure url="$url/download/$tag/$zip" $signature type="application/octet-stream" />
        </item>
EOF
        # Items stay in falling build order: the new one goes before the first item whose build is
        # below it, which is the top unless newer betas are already there, or last when none is.
        awk -v item="$item" -v build="$build" '
            function put() { while ((getline line < item) > 0) print line; done = 1 }
            /<item>/ && !done { held = $0; holding = 1; next }
            holding {
                held = held "\n" $0
                if (/<sparkle:version>/) {
                    v = $0; gsub(/[^0-9]/, "", v)
                    if (v + 0 < build + 0) put()
                    print held; holding = 0
                }
                next
            }
            /<\/channel>/ && !done { put() }
            { print }' "$feedfile" > "$feedfile.new"
        # Never edit an item that is already published: the new feed is the old one with lines added.
        if diff "$feedfile" "$feedfile.new" | grep -q '^<'; then
            echo "Adding $label would change an item already in the feed; the feed is unchanged." >&2
            exit 1
        fi
        sh "$root/tools/check-mac-feed.sh" "$feedfile.new" \
            || { echo "The feed is unchanged." >&2; exit 1; }
        mv "$feedfile.new" "$feedfile"
        rm -f "$item"
        (
            cd "$worktree"
            git commit --quiet -am "Offer $version to installed Macs through the Sparkle feed"
            git push --quiet -u origin "$branch"
        )
    fi
    cleanup
    worktree=""
    number=$(open_pr "$branch" development)
    [ -n "$number" ] || number=$(ensure_pr "$branch" development "Offer $version to installed Macs through the Sparkle feed" \
        "Adds build $build of $version to \`updates/macos-alpha.xml\`. Opened by \`tools/release.sh feed\`.")
    merge_when_green "$number"
    say "Installed Macs are now offered $version."
}

if [ "$step" = cut ]; then start_lane "${3:-}"; else "$step"; fi
