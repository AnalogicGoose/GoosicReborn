#!/bin/sh
# Rehearses the two lanes in a throwaway repository, with a stand-in for GitHub's CLI: what each
# branch may take, when a version may ship, and how a release branch starts and is carried back.
# Nothing here reaches the network or the real repository.
set -eu

tools=$(cd "$(dirname "$0")" && pwd)
box=$(mktemp -d "${TMPDIR:-/tmp}/goosic-lanes.XXXXXX")
trap 'rm -rf "$box"' EXIT INT TERM
unset GOOSIC_TRAIN_OVERRIDE
export GIT_AUTHOR_NAME=test GIT_AUTHOR_EMAIL=test@example.invalid
export GIT_COMMITTER_NAME=test GIT_COMMITTER_EMAIL=test@example.invalid
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1

mkdir "$box/bin" "$box/prs"
cat > "$box/bin/gh" <<'GH'
#!/bin/sh
# Pull requests are files named by number holding "<head> <base>"; merging one really merges it.
# What follows gh's --jq is not run: each answer is what the scripts' own query would print.
value() { want=$1; shift; while [ $# -gt 0 ]; do [ "$1" != "$want" ] || { echo "$2"; return; }; shift; done; }
head_of() { git --git-dir="$BOX/origin" rev-parse "refs/heads/$(cut -d' ' -f1 "$BOX/prs/$1")"; }
echo "$*" >> "$BOX/calls"
case "$1 $2" in
    "auth status") ;;
    # Every check has passed, unless "checks" says otherwise. "checks-next" is the look after it.
    "pr checks")
        [ -f "$BOX/checks" ] || exit 0
        shown=$(cat "$BOX/checks"); printf '%s\n' "$shown"
        [ ! -f "$BOX/checks-next" ] || mv "$BOX/checks-next" "$BOX/checks"
        case $shown in *"	fail"*) exit 1 ;; *"	pending"*) exit 8 ;; esac ;;
    "release list") case "$*" in *publishedAt*) cat "$RELEASES" ;; *) cut -d' ' -f1 "$RELEASES" ;; esac ;;
    "pr list") grep -lx "$(value --head "$@") $(value --base "$@")" "$BOX"/prs/* 2>/dev/null | sed 's:.*/::' | head -n 1 ;;
    "pr create")
        n=$(($(cat "$BOX/count" 2>/dev/null || echo 0) + 1)); echo "$n" > "$BOX/count"
        echo "$(value --head "$@") $(value --base "$@")" > "$BOX/prs/$n" ;;
    "pr view") case "$*" in *headRefOid*) head_of "$3" ;; *) echo "pull/$3" ;; esac ;;
    "api --paginate") echo "$(head_of "$(echo "$3" | sed 's:.*issues/\([0-9]*\)/.*:\1:')") completed false" ;;
    "pr merge")
        read -r head base < "$BOX/prs/$3"
        git clone -q "$BOX/origin" "$BOX/merging" -b "$base"
        git -C "$BOX/merging" merge -q --no-ff -m "Merge $head" "origin/$head"
        git -C "$BOX/merging" push -q origin "$base"
        rm -rf "$BOX/merging" "$BOX/prs/$3" ;;
    *) echo "unexpected: gh $*" >&2; exit 1 ;;
esac
GH
printf '#!/bin/sh\n' > "$box/bin/sleep"
chmod +x "$box/bin/gh" "$box/bin/sleep"
export BOX="$box" RELEASES="$box/releases" PATH="$box/bin:$PATH"

git init -q --bare "$box/origin"
git init -q "$box/work"
cd "$box/work"
git remote add origin "$box/origin"
mkdir tools crates docs updates
: > updates/macos-alpha.xml
cp "$tools/release.sh" "$tools/release-train.sh" tools/
printf '#!/bin/sh\n' > tools/check-updaters.sh
printf '#!/bin/sh\nsed "s/^version = .*/version = \\"$1\\"/" Cargo.toml > new && mv new Cargo.toml\n' > tools/bump-version.sh
printf '[workspace.package]\nversion = "0.5.0-beta.2"\n' > Cargo.toml
echo one > crates/app; echo notes > docs/README.md
save() { git add -A; git commit -q -m "$1"; }
save start
git branch -M development
git tag v0.5.0-beta.2
git push -q origin development development:main v0.5.0-beta.2

passed=0
ok() { what=$1; shift; if "$@" >"$box/out" 2>&1; then passed=$((passed + 1)); else echo "FAILED: $what"; cat "$box/out"; exit 1; fi; }
no() {
    what=$1 why=$2; shift 2
    if "$@" >"$box/out" 2>&1; then echo "FAILED, it was allowed: $what"; exit 1; fi
    grep -q "$why" "$box/out" || { echo "FAILED for another reason: $what"; cat "$box/out"; exit 1; }
    passed=$((passed + 1))
}
train() { sh tools/release-train.sh "$@"; }
release() { sh tools/release.sh "$@"; }

ok "a release branch starts from development" release cut 0.5
ok "starting it again changes nothing" release cut 0.5

git switch -q -c feature/new development; echo feature > crates/feature; save feature
ok "a feature merges into development during a beta" train pull-request feature/new development
git fetch -q origin
no "a feature into a release" "takes fixes only" train pull-request feature/new release/0.5
git switch -q development; git merge -q --no-ff -m "merge feature" feature/new; git push -q origin development

git switch -q -c fix/stray development; echo stray > crates/stray; save stray
no "a fix cut from development into a release" "Cut the fix from release/0.5" train pull-request fix/stray release/0.5
git switch -q -c fix/good origin/release/0.5; echo fixed > crates/app; save fix
ok "a fix cut from the release branch" train pull-request fix/good release/0.5
git switch -q development; git merge -q --no-ff -m "merge fix" fix/good; git push -q origin development
git switch -q fix/good
ok "the same fix after development has it" train pull-request fix/good release/0.5
# The owner may move all of development into the release; the next fix must still pass.
before=$(git rev-parse origin/release/0.5)
git push -q origin development:release/0.5
git switch -q -c fix/after-all development; echo again > crates/app; save "fix again"
ok "a fix once the release has all of development" train pull-request fix/after-all release/0.5
git push -q --force origin "$before:refs/heads/release/0.5"; git fetch -q origin
git switch -q fix/good
git push -q origin development~1:refs/heads/development --force

echo "v0.5.0-beta.2" > "$RELEASES"
ok "stable straight after its beta, whatever development gained" train release 0.5.0
# A beta is tagged on its merge into main, and main may hold files its release branch does not.
git switch -q --detach v0.5.0-beta.2; echo old > crates/main-only; save "deploy beta 2"
git tag -f v0.5.0-beta.2 >/dev/null
ok "stable although main keeps files of its own" train release 0.5.0
git switch -q fix/good
git push -q origin fix/good:release/0.5
echo "v0.5.0-beta.2" > "$RELEASES"
no "stable with a fix no beta had" "release/0.5 changed since" train release 0.5.0
ok "the next beta instead" train release 0.5.0-beta.3
no "a new version during another's betas" "still in its betas" train release 0.6.0-beta.1
no "a stable release with no beta" "not a beta of 0.7.0" train release 0.7.0

git switch -q development; git fetch -q origin
no "a new branch while a fix is left behind" "release.sh carry 0.5" release cut 0.6
at() { git fetch -q origin; git show "origin/$1:$2" 2>/dev/null; }
has() { what=$1 where=$2 file=$3 text=$4; ok "$what" sh -c 'git fetch -q origin; git show "origin/$1:$2" | grep -q "$3"' _ "$where" "$file" "$text"; }
lacks() { what=$1; if at "$2" "$3" >/dev/null; then echo "FAILED: $what"; exit 1; fi; passed=$((passed + 1)); }

no "a beta with no notes" "Write docs/RELEASE_0.5.0-beta.3.md first" release 0.5.0-beta.3
printf '<!-- channel: experimental -->\n' > docs/RELEASE_0.5.0-beta.3.md
ok "a whole beta, from its release branch to main" release 0.5.0-beta.3
rm docs/RELEASE_0.5.0-beta.3.md
has "main is at the beta" main Cargo.toml beta.3
has "main has the fix" main crates/app fixed
lacks "main does not have the feature" main crates/feature
has "development's version did not move" development Cargo.toml beta.2
echo "v0.8.0-beta.1" > "$RELEASES"
no "a version whose release branch was never started" "Start it: sh tools/release.sh cut 0.8" release 0.8.0-beta.2
printf 'v0.6.0-beta.1\nv0.5.0\n' > "$RELEASES"
ok "a patch while the next version is in its betas" train release 0.5.1-beta.1
printf 'v0.6.0-beta.2\nv0.5.1-beta.1\nv0.6.0-beta.1\n' > "$RELEASES"
ok "a second beta of a patch on the same day" train release 0.5.1-beta.2
no "a beta whose predecessor is not out" "has not been published" train release 0.5.1-beta.3
echo "v0.5.0-beta.3" > "$RELEASES"

# The carry's own job is among the checks it waits for. It waits for every other one.
export GOOSIC_OWN_CHECK="Merge it"
printf 'Merge it\tpending\t0\nLane\tpass\t5s\nCI\tpending\t0\n' > "$box/checks"
printf 'Merge it\tpending\t0\nLane\tpass\t5s\nCI\tfail\t9s\n' > "$box/checks-next"
no "a carry before the other checks are done" "CI failed" release carry 0.5
printf 'Merge it\tpending\t0\n' > "$box/checks"
printf 'Merge it\tpending\t0\nCI\tfail\t9s\n' > "$box/checks-next"
no "a carry before any other check is reported" "CI failed" release carry 0.5
printf 'Merge it\tpending\t0\nCI\tpass\t9s\n' > "$box/checks"
ok "a release branch is carried into development" release carry 0.5
rm "$box/checks"; unset GOOSIC_OWN_CHECK
has "development has the fix" development crates/app fixed
has "development still has the feature" development crates/feature feature
git reset -q --hard origin/development
ok "nothing left to carry" release carry 0.5
echo "v0.5.0" > "$RELEASES"
printf '<!-- channel: experimental -->\n' > docs/RELEASE_0.6.0-beta.1.md
ok "the next version's first beta starts its own branch" release 0.6.0-beta.1
rm docs/RELEASE_0.6.0-beta.1.md
has "it carries what development gathered" main crates/feature feature
has "0.5 is left where it was" release/0.5 Cargo.toml beta.3
echo mine > crates/app; save rework; git push -q origin development
git switch -q -c again origin/release/0.5; echo theirs > crates/app; save again; git push -q origin again:release/0.5
no "a carry that conflicts" "conflicts with development" release carry 0.5
no "a version where a branch is meant" "Usage" release cut 0.5.0
echo "Release lanes: $passed checks passed."
