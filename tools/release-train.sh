#!/bin/sh
# Checks the release train's rules, which docs/RELEASING.md describes under "The release cycle".
# They are checked by machine so that no person or assistant has to remember them.
#
#   sh tools/release-train.sh release <x.y.z | x.y.z-beta.N>
#       May this version be released now? tools/release.sh asks before it freezes anything.
#       - The first beta of a new x.y.0 waits until the version before it has shipped as stable.
#         A patch answers only to its own x.y, so 0.5.1 can ship while 0.6.0 is in its betas.
#       - Beta N+1 waits at least a day after beta N was published.
#       - A stable version follows its own last beta, at least three days after that beta was
#         published, and only when nothing but documentation has changed on its release branch since.
#   sh tools/release-train.sh pull-request <head-branch> <base-branch>
#       May this pull request merge now? The Release train workflow asks for every pull
#       request, from a checkout of its merge result. development is always open. A release
#       branch, release/<x.y>, takes fixes only: a feature/ branch that changes the app (crates/,
#       apps/ or the Cargo files) is refused, and so is any branch cut from development, which
#       would bring every feature merged there into the release.
#
# GOOSIC_TRAIN_OVERRIDE, set to a reason, lets the check pass and prints the reason. It exists
# for an emergency the owner has approved, never as a way past a refusal. The workflow sets it
# when a pull request carries the train-override label.
set -eu

beta_gap_hours=24
quiet_hours=72

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

refuse() {
    echo "Release train: $*" >&2
    if [ -n "${GOOSIC_TRAIN_OVERRIDE:-}" ]; then
        echo "Release train: overridden ($GOOSIC_TRAIN_OVERRIDE)." >&2
        exit 0
    fi
    echo "See docs/RELEASING.md, \"The release cycle\". Only the owner may approve an override." >&2
    exit 1
}

workspace_version() {
    git show "$1:Cargo.toml" | sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\([^"]*\)"/\1/p'
}

# Published releases and betas, newest first, one per line: "<tag> <hours since publication>".
# Platform test builds such as -linux-alpha.N are not part of the train.
published() {
    gh release list --exclude-drafts --limit 100 --json tagName,publishedAt --jq '
        map(select(.tagName | test("^v[0-9]+\\.[0-9]+\\.[0-9]+(-beta\\.[0-9]+)?$")))
        | sort_by(.publishedAt) | reverse
        | .[] | "\(.tagName) \(((now - (.publishedAt | fromdateiso8601)) / 3600) | floor)"'
}

check_release() {
    version=$1
    base=${version%-beta.*}
    lane="release/${base%.*}"
    list=$(published)
    case $version in
        *.0-beta.1) ;;
        *) list=$(printf '%s\n' "$list" | grep -F "v${base%.*}." || true) ;;
    esac
    newest=$(printf '%s\n' "$list" | head -n 1 | cut -d' ' -f1)
    newest_age=$(printf '%s\n' "$list" | head -n 1 | cut -d' ' -f2)
    newest_version=${newest#v}
    newest_base=${newest_version%-beta.*}

    case $version in
        *-beta.*)
            n=${version##*-beta.}
            if [ "$newest_version" != "$newest_base" ] && [ "$newest_base" != "$base" ]; then
                refuse "$newest_base is still in its betas. Ship it as stable before $version starts a new train."
            fi
            if [ "$n" -gt 1 ]; then
                previous="v$base-beta.$((n - 1))"
                age=$(printf '%s\n' "$list" | awk -v t="$previous" '$1 == t { print $2 }')
                [ -n "$age" ] || refuse "$previous has not been published, so $version cannot follow it."
                [ "$age" -ge "$beta_gap_hours" ] \
                    || refuse "$previous was published ${age}h ago. A beta gets at least ${beta_gap_hours}h of use before the next one replaces it."
            fi
            ;;
        *)
            case $newest_version in
                "$base"-beta.*) ;;
                *) refuse "A stable version ships as its own last beta, and the newest release of ${base%.*} is ${newest:-none}, not a beta of $base." ;;
            esac
            [ "$newest_age" -ge "$quiet_hours" ] \
                || refuse "$newest was published ${newest_age}h ago. Stable follows ${quiet_hours}h of daily use with no new bug."
            git rev-parse --quiet --verify "refs/tags/$newest" >/dev/null \
                || git fetch --quiet origin "refs/tags/$newest:refs/tags/$newest"
            git fetch --quiet origin "+refs/heads/$lane:refs/remotes/origin/$lane" \
                || refuse "there is no $lane to ship $version from."
            # The tag is the merge into main, which can keep files the release branch never had, such
            # as the superseded GTK shell. What this branch gained is measured from its own commit.
            shipped=$(git merge-base "$newest" "origin/$lane")
            changed=$(git diff --name-only "$shipped" "origin/$lane" -- . \
                ':(exclude)docs' ':(exclude)updates' ':(exclude,glob)**/*.md')
            [ -z "$changed" ] || refuse "$lane changed since $newest, so stable would ship code nobody has used:
$changed
Release the next beta and give it its ${quiet_hours}h."
            ;;
    esac
    echo "Release train: $version may be released."
}

check_pull_request() {
    head=$1 base=$2
    if ! printf '%s\n' "$base" | grep -Eq '^release/[0-9]+\.[0-9]+$'; then
        echo "Release train: $base is open."
        return
    fi
    git fetch --quiet origin "+refs/heads/development:refs/remotes/origin/development" \
        "+refs/heads/$base:refs/remotes/origin/$base"
    app=$(git diff --name-only "origin/$base...HEAD" -- crates apps Cargo.toml Cargo.lock)
    case $head in
        feature/*) [ -z "$app" ] || refuse "$base takes fixes only, and $head is a feature. Open it into development." ;;
    esac
    # Only development's own line of merges counts: a fix cut from the release branch may have
    # been merged into development as well, and is still a fix.
    trunk=$(mktemp)
    git rev-list --first-parent origin/development "^origin/$base" > "$trunk"
    strays=$(git rev-list "origin/$base..HEAD" | grep -Fxc -f "$trunk" || true)
    rm -f "$trunk"
    [ "$strays" -eq 0 ] || refuse "$head carries $strays commits of development into $base, features included. Cut the fix from $base instead."
    echo "Release train: $head may merge into $base."
}

case "${1:-}" in
    release) [ $# -eq 2 ] || { echo "Usage: sh tools/release-train.sh release <version>" >&2; exit 2; }
        check_release "$2" ;;
    pull-request) [ $# -eq 3 ] || { echo "Usage: sh tools/release-train.sh pull-request <head> <base>" >&2; exit 2; }
        check_pull_request "$2" "$3" ;;
    *) echo "Usage: sh tools/release-train.sh release <version> | pull-request <head> <base>" >&2; exit 2 ;;
esac
