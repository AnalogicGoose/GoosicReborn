#!/bin/sh
# Checks the release train's rules, which docs/RELEASING.md describes under "The release cycle".
# They are checked by machine so that no person or assistant has to remember them.
#
#   sh tools/release-train.sh release <x.y.z | x.y.z-beta.N>
#       May this version be released now? tools/release.sh asks before it freezes anything.
#       - A beta of a new version waits until the previous version has shipped as stable.
#       - Beta N+1 waits at least a day after beta N was published.
#       - A stable version follows its own last beta, at least three days after that beta was
#         published, and only when nothing but documentation has changed since that beta.
#   sh tools/release-train.sh pull-request <head-branch> <base-branch>
#       May this pull request merge now? The Release train workflow asks for every pull
#       request, from a checkout of its merge result. While development is frozen at a beta, a
#       feature/ branch that changes the app (crates/, apps/ or the Cargo files) cannot merge
#       into development or a platform branch. fix/ branches can, and so can a change to
#       documentation, tools or workflows, which no listener runs.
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
    list=$(published)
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
                *) refuse "A stable version ships as its own last beta, and the newest release is $newest, not a beta of $base." ;;
            esac
            [ "$newest_age" -ge "$quiet_hours" ] \
                || refuse "$newest was published ${newest_age}h ago. Stable follows ${quiet_hours}h of daily use with no new bug."
            git rev-parse --quiet --verify "refs/tags/$newest" >/dev/null \
                || git fetch --quiet origin "refs/tags/$newest:refs/tags/$newest"
            changed=$(git diff --name-only "$newest" origin/development -- . \
                ':(exclude)docs' ':(exclude)updates' ':(exclude,glob)**/*.md')
            [ -z "$changed" ] || refuse "development changed since $newest, so stable would ship code nobody has used:
$changed
Release the next beta and give it its ${quiet_hours}h."
            ;;
    esac
    echo "Release train: $version may be released."
}

check_pull_request() {
    head=$1 base=$2
    case $base in development | platform/*) ;; *) echo "Release train: $base is not on the train."; return ;; esac
    git fetch --quiet origin development "$base"
    frozen=$(workspace_version origin/development)
    case $frozen in
        *-beta.*)
            app=$(git diff --name-only "origin/$base...HEAD" -- crates apps Cargo.toml Cargo.lock)
            case $head in
                feature/*) [ -z "$app" ] || refuse "development is frozen at $frozen, so it takes fixes only. $head is a feature: it waits on its branch and merges the day ${frozen%-beta.*} ships as stable." ;;
            esac
            echo "Release train: development is frozen at $frozen; $head is a fix or changes no app code, so it may merge."
            ;;
        *) echo "Release train: development is open for features." ;;
    esac
}

case "${1:-}" in
    release) [ $# -eq 2 ] || { echo "Usage: sh tools/release-train.sh release <version>" >&2; exit 2; }
        check_release "$2" ;;
    pull-request) [ $# -eq 3 ] || { echo "Usage: sh tools/release-train.sh pull-request <head> <base>" >&2; exit 2; }
        check_pull_request "$2" "$3" ;;
    *) echo "Usage: sh tools/release-train.sh release <version> | pull-request <head> <base>" >&2; exit 2 ;;
esac
