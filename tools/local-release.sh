#!/bin/sh
# Packages a release on your own machine when GitHub has no runner for it.
#
#   sh tools/local-release.sh pack <version> [macos|windows|linux]
#       builds one system's downloads from the release tag, checks them, and leaves them in
#       dist/release-<version>/<system>. The system is this machine's unless named. Windows needs
#       Windows (run it from Git Bash); Linux needs Ubuntu 22.04 on x86_64, or Docker on a Mac.
#   sh tools/local-release.sh draft <version>
#       makes the release draft from the parts packed here and, for every other system, the ones
#       the release workflow already built. Copy a part packed on another machine into
#       dist/release-<version>/ first. It never publishes.
#
# The rules are the release workflow's: everything is built from the tag, never from this
# checkout; no draft is made without every system; and none is made from a tree whose tests
# failed. Tests GitHub never got to run are run by `pack`. See docs/RELEASING.md.
set -eu

usage() { sed -n '4,12p' "$0" | sed 's/^# \{0,1\}//' >&2; exit 2; }
fail() { echo "$*" >&2; exit 1; }
say() { printf '\n==> %s\n' "$*"; }

step=${1:-} version=${2:-} part=${3:-}
case $step in pack | draft) ;; *) usage ;; esac
printf '%s\n' "$version" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+(-beta\.[1-9][0-9]?)?$' || usage
tag="v$version"

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
command -v gh >/dev/null || fail "The GitHub CLI (gh) is required."
gh auth status >/dev/null 2>&1 || fail "Sign in first: gh auth login"

# The remote's tag, because a clone keeps the old commit of a tag that was moved.
commit=$(git ls-remote origin "refs/tags/$tag" "refs/tags/$tag^{}" | tail -n 1 | cut -f 1)
[ -n "$commit" ] || fail "$tag does not exist on GitHub. A release is packaged from its tag."
git cat-file -e "$commit^{commit}" 2>/dev/null || git fetch --quiet origin "refs/tags/$tag"
commit=$(git rev-parse "$commit^{commit}")
workflow=$(git show "$commit:.github/workflows/release.yml")
parts="macos windows"
if printf '%s\n' "$workflow" | grep -q '^    linux:'; then parts="$parts linux"; fi
store="$root/dist/release-$version"

# The run that belongs to this commit, and one "name<tab>conclusion" line for each of its jobs.
run=$(gh api "repos/{owner}/{repo}/actions/workflows/release.yml/runs?head_sha=$commit" \
    --jq '.workflow_runs[0].id // empty')
jobs=""
[ -z "$run" ] || jobs=$(gh api "repos/{owner}/{repo}/actions/runs/$run/jobs?per_page=100" \
    --jq '.jobs[] | "\(.name)\t\(.conclusion)"')
job() { printf '%s\n' "$jobs" | awk -F '\t' -v name="$1" 'index($1, name) == 1 { print $2; exit }'; }
test_job() {
    case $1 in
        macos) job 'Test the release tree (macOS)' ;;
        windows) job 'Test the release tree (Windows)' ;;
        linux) echo success ;; # the workflow has no Linux test job
    esac
}
build_job() {
    case $1 in
        macos) job 'Goosic.app (macOS' ;;
        windows) job 'Goosic (Windows' ;;
        linux) job 'Goosic (Linux' ;;
    esac
}
files_of() {
    case $1 in
        macos) echo "Goosic-$version-macos-universal.zip SHA256SUMS-macos.txt" ;;
        windows) echo "Goosic-$version-windows-x64.zip Goosic-$version-windows-x64-setup.exe SHA256SUMS.txt" ;;
        linux) echo "Goosic-$version-linux-x86_64.AppImage SHA256SUMS-linux.txt" ;;
    esac
}
# Every file is there, and the checksum file covers each download and matches it.
check_part() {
    for file in $(files_of "$1"); do
        [ -s "$2/$file" ] || fail "$2 has no $file"
        case $file in
            SHA256SUMS*) ;;
            *) grep -qF "  $file" "$2"/SHA256SUMS* || fail "$file is not in the $1 checksums" ;;
        esac
    done
    for sums in "$2"/SHA256SUMS*; do
        if command -v shasum >/dev/null; then (cd "$2" && tr -d '\r' < "$sums" | shasum -a 256 -c -)
        else (cd "$2" && tr -d '\r' < "$sums" | sha256sum -c -); fi || fail "The $1 checksums do not match."
    done
}

tree=""
downloads=""
cleanup() {
    [ -z "$tree" ] || git -C "$root" worktree remove --force "$tree" >/dev/null 2>&1 || true
    [ -z "$downloads" ] || rm -rf "$downloads"
}
trap cleanup EXIT
trap 'exit 130' INT TERM

pack() {
    case "$(uname -s)" in
        Darwin) here=macos ;;
        Linux) here=linux ;;
        MINGW* | MSYS* | CYGWIN*) here=windows ;;
        *) here=other ;;
    esac
    part=${part:-$here}
    case " $parts " in *" $part "*) ;; *) fail "$tag has no $part download; it has: $parts" ;; esac
    container=no
    if [ "$part" != "$here" ]; then
        [ "$part" = linux ] && [ "$here" = macos ] \
            || fail "The $part download cannot be built on this machine. Run this on $part."
        docker info >/dev/null 2>&1 \
            || fail "Building the Linux download on a Mac needs Docker running (Docker Desktop, OrbStack or Colima)."
        container=yes
    fi

    # Find what is missing before a build that takes minutes.
    case $part in
        macos)
            # The Homebrew Rust builds for this Mac's processor only, and can sit beside rustup.
            for dir in "$HOME/.cargo/bin" /opt/homebrew/opt/rustup/bin /usr/local/opt/rustup/bin; do
                [ ! -x "$dir/rustup" ] || { PATH="$dir:$PATH"; break; }
            done
            command -v rustup >/dev/null || fail "Install rustup first: brew install rustup && rustup default stable"
            for target in aarch64-apple-darwin x86_64-apple-darwin; do
                rustup target list --installed | grep -qx "$target" \
                    || fail "Add the missing target: rustup target add $target"
            done
            # The Xcode the workflow pins: another SDK can change how the app looks and behaves.
            pinned=$(printf '%s\n' "$workflow" | sed -n "s/.*xcode-version: '\([0-9.]*\)'.*/\1/p" | head -n 1)
            wanted=${GOOSIC_RELEASE_XCODE:-$pinned}
            found=""
            for xcode in "${DEVELOPER_DIR:-}" /Applications/Xcode*.app/Contents/Developer; do
                [ -n "$xcode" ] && [ -x "$xcode/usr/bin/xcodebuild" ] || continue
                have=$(DEVELOPER_DIR="$xcode" xcodebuild -version | sed -n 's/^Xcode //p')
                [ "$have" != "$wanted" ] || { found=$xcode; break; }
            done
            [ -n "$found" ] || fail "Releases are built with Xcode $pinned, and $wanted is not in /Applications.
To use another one on purpose, set GOOSIC_RELEASE_XCODE to its version and say so in the notes."
            export DEVELOPER_DIR="$found"
            ;;
        linux)
            [ "$container" = yes ] || { [ "$(uname -m)" = x86_64 ] && grep -q '^VERSION_ID="22.04"' /etc/os-release; } \
                || fail "The AppImage is built on Ubuntu 22.04 on x86_64, or it will not start on older systems."
            ;;
    esac
    tested=$(test_job "$part")
    [ "$tested" != failure ] || fail "The $part tests failed on GitHub. Fix that instead of packaging around it."

    tree=$(mktemp -d "${TMPDIR:-/tmp}/goosic-local.XXXXXX")
    rmdir "$tree"
    git worktree add --quiet --detach "$tree" "$commit"
    cd "$tree"

    if [ "$tested" != success ]; then
        say "GitHub has not tested $tag on $part; testing it here"
        case $part in
            macos) make test ;;
            windows)
                cargo test --workspace
                dotnet test apps/goosic-windows/Goosic.Windows.Tests/Goosic.Windows.Tests.csproj
                ;;
        esac
        # Releases before 0.5.0 ship the shells GPUI replaced, and have no Linux part.
        case " $parts " in *" linux "*) (cd apps/goosic-gpui && cargo test --workspace) ;; esac
    fi

    say "Packaging $version for $part from $tag ($(printf %.10s "$commit"))"
    case $part in
        macos)
            # actool leaves a helper running, and one left by an earlier temporary tree can fail every
            # later icon with "currentDirectoryPath is unexpectedly nil". A new one starts by itself.
            pkill -x ibtoold || true
            sh tools/package-macos.sh "$version"
            zip="dist/Goosic-$version-macos-universal.zip"
            # macOS marks files built on a person's Mac with com.apple.provenance. Tags up to 0.5.0
            # beta 1 zip that as "._" files, which break the signature wherever plain unzip is used.
            if unzip -Z1 "$zip" | grep -qE '(^|/)\._'; then
                ditto -x -k "$zip" dist/clean
                rm "$zip"
                ditto -c -k --norsrc --noextattr --keepParent dist/clean/Goosic.app "$zip"
            fi
            unzip -q "$zip" -d dist/verify
            app=dist/verify/Goosic.app
            codesign --verify --deep --strict "$app"
            # Not lipo -verify_arch, which Xcode 27 changed.
            for program in "$app"/Contents/MacOS/*; do
                case " $(lipo -archs "$program") " in *" arm64 "*) ;; *) fail "$program does not run on Apple silicon" ;; esac
                case " $(lipo -archs "$program") " in *" x86_64 "*) ;; *) fail "$program does not run on Intel" ;; esac
            done
            test -x "$app/Contents/MacOS/Goosic"
            test -x "$app/Contents/MacOS/goosic-service"
            test -d "$app/Contents/Frameworks/Sparkle.framework"
            test -f "$app/Contents/Resources/LICENSE-GPL-3.0"
            echo "Build $(/usr/libexec/PlistBuddy -c 'Print :CFBundleVersion' "$app/Contents/Info.plist"), Xcode $wanted"
            (cd dist && shasum -a 256 "Goosic-$version-macos-universal.zip" > SHA256SUMS-macos.txt)
            ;;
        windows)
            powershell.exe -NoProfile -ExecutionPolicy Bypass \
                -File apps/goosic-windows/build-installer.ps1 -Version "$version"
            ;;
        linux)
            if [ "$container" = yes ]; then
                # The packages the workflow installs, read from the tag so there is one list.
                packages=$(printf '%s\n' "$workflow" | awk '
                    /^    linux:/ { inside = 1 }
                    inside && /apt-get install/ { list = 1 }
                    list { line = $0; sub(/.*--no-install-recommends/, "", line); more = sub(/\\$/, "", line)
                           print line; if (!more) exit }' | tr -s ' \n' ' ')
                [ -n "$packages" ] || fail "The package list was not found in $tag's release workflow."
                docker run --rm --platform linux/amd64 -v "$tree:/goosic" -w /goosic \
                    -e PACKAGES="$packages" -e VERSION="$version" ubuntu:22.04 bash -euc '
                        export DEBIAN_FRONTEND=noninteractive
                        apt-get update -q
                        apt-get install -yq --no-install-recommends ca-certificates curl $PACKAGES
                        curl --proto "=https" -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal
                        . "$HOME/.cargo/env"
                        bash apps/goosic-gpui/packaging/linux/build-appimage.sh "$VERSION"'
            else
                bash apps/goosic-gpui/packaging/linux/build-appimage.sh "$version"
            fi
            ;;
    esac

    check_part "$part" "$tree/dist"
    rm -rf "${store:?}/$part"
    mkdir -p "$store/$part"
    for file in $(files_of "$part"); do cp "dist/$file" "$store/$part/"; done
    printf '%s\n' "$commit" > "$store/$part/built-from"
    cd "$root"
    say "Packed: $store/$part"
    echo "Once every system has a part: sh tools/local-release.sh draft $version"
}

draft() {
    # Two builds of one version must never both be out, so the workflow has to be over first.
    if [ -n "$run" ]; then
        [ "$(gh api "repos/{owner}/{repo}/actions/runs/$run" --jq .status)" = completed ] \
            || fail "The release workflow is still running. Stop it first: gh run cancel $run"
    fi
    ! gh release view "$tag" >/dev/null 2>&1 || fail "$tag already has a release or a draft; nothing was changed."

    downloads=$(mktemp -d "${TMPDIR:-/tmp}/goosic-draft.XXXXXX")
    set --
    for part in $parts; do
        tested=$(test_job "$part")
        if [ -d "$store/$part" ]; then
            [ "$(cat "$store/$part/built-from" 2>/dev/null)" = "$commit" ] \
                || fail "$store/$part was not built from $tag. Pack it again."
            # `pack` ran the tests itself unless GitHub had, and stops when they fail.
            [ "$tested" != failure ] || fail "The $part tests failed on GitHub."
            from=$store/$part
            echo "$part: packed locally"
        else
            [ "$tested" = success ] || fail "$part was never tested. Run: sh tools/local-release.sh pack $version $part"
            [ "$(build_job "$part")" = success ] \
                || fail "$part was not built on GitHub. Run: sh tools/local-release.sh pack $version $part"
            from=$downloads/$part
            gh run download "$run" --name "$part" --dir "$from"
            echo "$part: built by GitHub"
        fi
        check_part "$part" "$from"
        for file in $(files_of "$part"); do set -- "$@" "$from/$file"; done
    done

    if [ "$(job 'Installed copies will be offered it')" != success ]; then
        say "Asking earlier versions whether they would offer $version"
        sh tools/check-updaters.sh "$version"
    fi

    notes=$downloads/notes.md
    git show "$commit:docs/RELEASE_$version.md" > "$notes" || fail "$tag has no release notes."
    channel=--latest
    case $version in *-beta.*) channel=--prerelease ;; esac
    ! head -n 1 "$notes" | grep -q '<!-- channel: experimental -->' || channel=--prerelease
    gh release create "$tag" "$@" --draft --verify-tag "$channel" \
        --title "Goosic $(printf '%s' "$version" | sed 's/-beta\./ beta /')" --notes-file "$notes"
    say "The $version draft is ready. Inspect it, then publish it."
}

"$step"
