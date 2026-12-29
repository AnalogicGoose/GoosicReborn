#!/bin/sh
# Runs this computer's share of CI here, and tells GitHub so it does not run it again.
#
#   sh tools/local-check.sh [--base <branch>] [--full] [--no-stamp]
#
# On a Mac it does the macOS checks, and in Git Bash on Windows the Windows ones. Linux stays on
# GitHub. It checks what CI checks: HEAD merged into origin/<base> (`development` unless another
# is named), in a worktree of its own beside this one, so nothing uncommitted is in it and no
# assistant's build folder is touched. When everything passes it pushes a tag named after that
# exact tree, and ci.yml leaves this system's jobs out for it. So run it before pushing a branch
# or opening its pull request. A failure pushes nothing, and GitHub then checks as it always did.
#
# --full adds the retired native shell, which every base but `development` needs, so there it is
# on already. --no-stamp only runs the checks.
#
# Nothing here listens for work or takes orders from GitHub, on purpose: this repository is public
# and a self-hosted runner could be made to run a stranger's pull request. Run it only on commits
# from this repository. See docs/BRANCHING.md.
set -eu

usage() {
    echo "Usage: sh tools/local-check.sh [--base <branch>] [--full] [--no-stamp]" >&2
    exit 2
}

base=development
full=false
stamp=true
while [ $# -gt 0 ]; do
    case "$1" in
        --base) [ $# -ge 2 ] || usage; base=$2; shift ;;
        --full) full=true ;;
        --no-stamp) stamp=false ;;
        *) usage ;;
    esac
    shift
done
[ "$base" = development ] || full=true

case "$(uname -s)" in
    Darwin) system=macos ;;
    MINGW* | MSYS*) system=windows ;;
    *) echo "Linux is checked on GitHub; run this on a Mac or in Git Bash on Windows." >&2; exit 2 ;;
esac

top=$(git rev-parse --show-toplevel)
cd "$top"
[ -z "$(git status --porcelain)" ] \
    || echo "Note: uncommitted changes are not part of this check; it takes the last commit." >&2

git fetch --quiet origin "+refs/heads/$base:refs/remotes/origin/$base"
onto=$(git rev-parse "refs/remotes/origin/$base")
head=$(git rev-parse HEAD)
# The same merge GitHub proposes for the pull request, made without touching any checkout.
tree=$(git merge-tree --write-tree "$onto" "$head") \
    || { echo "HEAD does not merge cleanly into $base; bring it up to date first." >&2; exit 1; }
merge=$(git -c user.name=local-check -c user.email=local-check@localhost \
    commit-tree "$tree" -p "$onto" -p "$head" -m "Local check of $head on $base")

if $full; then passport=ci-local-$system; else passport=ci-local-gpui-$system; fi

common=$(git rev-parse --path-format=absolute --git-common-dir)
work=$(dirname "$common")-localcheck
lock=$common/goosic-local-check.lock
mkdir "$lock" 2>/dev/null || {
    echo "Another local check is running. If none is, remove $lock" >&2
    exit 1
}
trap 'rmdir "$lock"' EXIT
trap 'exit 130' INT TERM

if [ -e "$work/.git" ]; then
    git -C "$work" checkout --quiet --force --detach "$merge"
else
    git worktree add --quiet --detach "$work" "$merge"
fi
cd "$work"
# Leftovers would be checked as if they were part of the tree. Ignored build folders stay warm.
git clean -fdq
test "$(git rev-parse 'HEAD^{tree}')" = "$tree"

# Rust's own folders stay where they are; everything Goosic would read or write moves into the
# worktree's target folder, so no test can reach the settings and sign-ins of whoever owns this
# computer.
home=$work/target/local-check-home
mkdir -p "$home/roaming" "$home/local"
export CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}" RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}"
# rustup's Rust, as on GitHub, even where Homebrew has put another one first.
PATH="$CARGO_HOME/bin:$PATH"
if [ "$system" = windows ]; then
    APPDATA=$(cygpath -w "$home/roaming")
    LOCALAPPDATA=$(cygpath -w "$home/local")
    GOOSIC_TEST_DATA_DIR=$LOCALAPPDATA
    export APPDATA LOCALAPPDATA GOOSIC_TEST_DATA_DIR
else
    export HOME="$home" CFFIXED_USER_HOME="$home" GOOSIC_TEST_DATA_DIR="$home/local"
fi
unset GOOSIC_SERVICE_PATH GOOSIC_WEB_HOST_PATH

# Uses every core, but gives way to whatever the person at the computer is doing.
run() {
    echo "==> $*"
    nice -n 10 "$@"
}

# GitHub always takes the newest stable Rust. 1.100 is the oldest known to build the GPUI shell;
# 1.97 stops minutes in, inside a dependency, with an error that says nothing about its age.
rust=$(rustc --version | sed 's/^rustc 1\.\([0-9]*\).*/\1/')
rustc --version
[ "$rust" -ge 100 ] 2>/dev/null \
    || { echo "Rust 1.100 or newer is needed: rustup update stable" >&2; exit 1; }

started=$(date +%s)
run cargo test --workspace
run cargo build -p goosic-service
(
    cd apps/goosic-gpui
    run cargo build --workspace --all-targets
    run cargo test --workspace
)
if $full && [ "$system" = macos ]; then
    run make build-swift
    run make test-swift
elif $full; then
    run dotnet test apps/goosic-windows/Goosic.Windows.Tests/Goosic.Windows.Tests.csproj
    run dotnet build apps/goosic-windows/Goosic.Windows -c Debug -p:Platform=x64
fi

# A test that rewrote a tracked file has checked something other than this tree.
[ -z "$(git status --porcelain --untracked-files=no)" ] \
    || { echo "The checks changed tracked files; not stamping." >&2; exit 1; }
echo "Tree $tree passed on $system in $(( $(date +%s) - started )) seconds."
if $stamp; then
    git push --quiet origin "+$merge:refs/tags/$passport/$tree"
    echo "Stamped $passport/$tree. GitHub will leave the $system jobs out for it."
fi
