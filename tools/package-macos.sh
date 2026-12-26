#!/bin/sh
# Builds Goosic.app for macOS and zips it, ready to hand to a tester.
#
# Usage: sh tools/package-macos.sh [version]
#
# The app carries everything it needs: the shell, the service beside it in Contents/MacOS, and the
# target's resource bundle in Contents/Resources, which is where GoosicResources looks first. Both
# halves are built for Apple silicon and Intel and joined, so one download runs on either Mac.
#
# GOOSIC_MAC_SHELL chooses the shell inside: `gpui`, the default and what is released, or `swift`,
# the one it replaced (docs/GPUI_SHELL_PLAN.md). Both make the same app to macOS: one name, one
# identifier, one update feed and one place for settings and sign-ins, so the first arrives as an
# update to the second. GOOSIC_MAC_ARCHS builds for fewer processors, for a quick local check.
#
# It is signed ad hoc, with no Developer ID, because this is a build for people we hand it to
# directly rather than something distributed through the store. macOS will refuse to open it until
# the person allows it once; docs/RELEASING.md says how.
set -eu

test "$(uname -s)" = Darwin || { echo "macOS app bundles are built on macOS" >&2; exit 2; }

shell=${GOOSIC_MAC_SHELL:-gpui}
case $shell in
    swift | gpui) ;;
    *) echo "GOOSIC_MAC_SHELL is swift or gpui" >&2; exit 2 ;;
esac
archs=${GOOSIC_MAC_ARCHS:-arm64 x86_64}

version=${1:-0.5.0-beta.4}
version=${version#v}
# Versions follow Apple's scheme: x.y.z is a release and x.y.z-beta.N its Nth beta. Finder's
# bundle version is the numeric x.y.z either way; the beta lives in the build number.
bundle_version=${version%%+*}
beta=""
case $bundle_version in
    *-beta.*) beta=${bundle_version##*-beta.}; bundle_version=${bundle_version%%-*} ;;
    *-*) echo "Only a -beta.N suffix is a release version, as in 0.4.7-beta.2" >&2; exit 2 ;;
esac
if ! printf '%s\n' "$bundle_version" | /usr/bin/grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+$'; then
    echo "Expected a version such as 0.4.7 or 0.4.7-beta.2" >&2
    exit 2
fi
if [ -n "$beta" ] && ! { printf '%s\n' "$beta" | /usr/bin/grep -Eq '^[1-9][0-9]?$' && [ "$beta" -lt 99 ]; }; then
    echo "A beta is numbered 1 to 98" >&2
    exit 2
fi
# Sparkle offers an update only when CFBundleVersion is higher than the installed one, so it is
# derived from the version rather than typed: (MAJOR*10000 + MINOR*100 + PATCH) * 100, plus the
# beta number, or 99 for the release itself. 0.4.7 beta 2 is build 40702 and 0.4.7 is 40799, so
# a release always follows its betas, and every number beats the 1 to 407 the feed carried
# before betas existed. `updates::ReleaseVersion::build_number` in goosic-shell-support is the
# same rule; docs/RELEASING.md explains the scheme.
major=${bundle_version%%.*}
patch=${bundle_version##*.}
minor=${bundle_version#*.}
minor=${minor%.*}
if [ "$minor" -ge 100 ] || [ "$patch" -ge 100 ]; then
    echo "Minor and patch must stay below 100 for the derived build number" >&2
    exit 2
fi
derived_build=$(( (major * 10000 + minor * 100 + patch) * 100 + ${beta:-99} ))
build_version=${GOOSIC_MACOS_BUILD_VERSION:-$derived_build}
if ! printf '%s\n' "$build_version" | /usr/bin/grep -Eq '^[0-9]+(\.[0-9]+){0,2}$'; then
    echo "Expected a numeric macOS build version" >&2
    exit 2
fi
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

# Keep the service's deployment floor aligned with the shell and bundle. Cross-target C
# dependencies also need the selected Xcode SDK rather than an implicit build-host SDK.
export MACOSX_DEPLOYMENT_TARGET=14.0
SDKROOT=${SDKROOT:-$(xcrun --sdk macosx --show-sdk-path)}
CC=${CC:-$(xcrun --sdk macosx --find clang)}
export SDKROOT CC
# Preserve linker output: stripping release proc-macro dylibs with the macOS 27 toolchain
# can produce a misaligned LINKEDIT string pool that rustc cannot load.
CARGO_PROFILE_RELEASE_STRIP=${CARGO_PROFILE_RELEASE_STRIP:-none}
export CARGO_PROFILE_RELEASE_STRIP

scratch="$HOME/Library/Caches/goosic-swift-build"
dist="$root/dist"
# Assemble outside file-provider directories: Finder can restore metadata after xattr clears
# it, invalidating an otherwise signed app while the ZIP is being written.
stage=$(mktemp -d "${TMPDIR:-/tmp}/goosic-package.XXXXXX")
trap 'rm -rf "$stage"' EXIT
app="$stage/Goosic.app"
case $archs in
    "arm64 x86_64") kind=universal ;;
    arm64 | x86_64) kind=$archs ;;
    *) echo "GOOSIC_MAC_ARCHS is arm64, x86_64, or both as 'arm64 x86_64'" >&2; exit 2 ;;
esac
name="Goosic-$version-macos-$kind"
# A build of the old shell is never mistaken for the release beside it.
test "$shell" = gpui || name="Goosic-$version-macos-$shell-$kind"

targets=""
for arch in $archs; do
    case $arch in
        arm64) targets="$targets aarch64-apple-darwin" ;;
        x86_64) targets="$targets x86_64-apple-darwin" ;;
    esac
done
flags=""
for target in $targets; do flags="$flags --target $target"; done

# Joins one built file, `$2`, from each architecture's folder under `$1` into `$3`.
join() {
    parts=""
    for target in $targets; do parts="$parts $1/$target/release/$2"; done
    # shellcheck disable=SC2086 # The list is meant to split; a target folder has no spaces.
    (cd "$root" && lipo -create -output "$3" $parts)
}

mkdir -p "$dist"
rm -f "$dist/$name.zip"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$app/Contents/Frameworks"
cp LICENSE LICENSE-GPL-3.0 "$app/Contents/Resources/"

# shellcheck disable=SC2086
cargo build --release $flags -p goosic-service
rust_target=${CARGO_TARGET_DIR:-target}
join "$rust_target" goosic-service "$app/Contents/MacOS/goosic-service"

if [ "$shell" = gpui ]; then
    gpui_target=${CARGO_TARGET_DIR:-apps/goosic-gpui/target}
    # shellcheck disable=SC2086
    GOOSIC_VERSION="$version" cargo build --release $flags \
        --manifest-path apps/goosic-gpui/Cargo.toml -p goosic-gpui -p goosic-web-host
    join "$gpui_target" goosic-gpui "$app/Contents/MacOS/Goosic"
    # Beside the app's own program, so that WebKit files its sign-ins under this bundle's
    # identifier, which is where the SwiftUI app's already are.
    join "$gpui_target" goosic-web-host "$app/Contents/MacOS/goosic-web-host"
    # The release profile keeps line numbers for profiling, which a download does not need.
    strip -S "$app/Contents/MacOS/Goosic" "$app/Contents/MacOS/goosic-web-host"
    # The updater comes from the Swift package's pinned, checksummed copy. The app finds it in the
    # bundle when it runs (mac.rs), so nothing links it.
    swift package --package-path apps/goosic-swift --scratch-path "$scratch" resolve
    sparkle="$scratch/artifacts/sparkle/Sparkle/Sparkle.xcframework"
    ditto "$sparkle/macos-arm64_x86_64/Sparkle.framework" "$app/Contents/Frameworks/Sparkle.framework"
else

# The shared shell rules, linked into the app statically: one universal archive, so the
# executable carries both architectures' copies and the bundle ships no extra library.
# shellcheck disable=SC2086
cargo build --release $flags -p goosic-shell-support-ffi
ffi_library="$stage/libgoosic_shell_support_ffi.a"
join "$rust_target" libgoosic_shell_support_ffi.a "$ffi_library"
export GOOSIC_FFI_LIBRARY="$ffi_library"

swift_archs=""
for arch in $archs; do swift_archs="$swift_archs --arch $arch"; done
GOOSIC_MACOS_SDK="$(xcrun --sdk macosx --show-sdk-version)" swift build -c release \
    --package-path apps/goosic-swift --scratch-path "$scratch" \
    $swift_archs
built=$(GOOSIC_MACOS_SDK="$(xcrun --sdk macosx --show-sdk-version)" swift build -c release \
    --package-path apps/goosic-swift --scratch-path "$scratch" \
    $swift_archs --show-bin-path)
cp "$built/goosic-swift" "$app/Contents/MacOS/Goosic"
ditto "$built/Sparkle.framework" "$app/Contents/Frameworks/Sparkle.framework"
cp -R "$built/goosic-swift_GoosicSwift.bundle" "$app/Contents/Resources/"
fi

# The Finder and Dock icon. `Goosic.icon` is the Icon Composer document, with its layers, and
# `actool` compiles it into Assets.car, from which macOS 26 and later render the Default, Dark,
# Clear and Tinted appearances. The same call writes Goosic.icns, a flattened Default rendering
# that earlier releases read through CFBundleIconFile. `actool` ships with Xcode 26 and later,
# not with the Command Line Tools.
xcrun --find actool >/dev/null 2>&1 || {
    echo "actool not found: select Xcode 26 or later with xcode-select or DEVELOPER_DIR" >&2
    exit 2
}
xcrun actool apps/goosic-swift/Goosic.icon --compile "$app/Contents/Resources" \
    --platform macosx --minimum-deployment-target 14.0 --app-icon Goosic \
    --output-partial-info-plist "$stage/icon-info.plist" \
    --errors --warnings --output-format human-readable-text >/dev/null
test -f "$app/Contents/Resources/Assets.car" && test -f "$app/Contents/Resources/Goosic.icns" || {
    echo "actool did not produce the app icon" >&2
    exit 1
}

cat >"$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>Goosic</string>
    <key>CFBundleDisplayName</key><string>Goosic</string>
    <key>CFBundleExecutable</key><string>Goosic</string>
    <key>CFBundleIdentifier</key><string>io.github.analogicgoose.Goosic</string>
    <key>CFBundleIconFile</key><string>Goosic</string>
    <key>CFBundleIconName</key><string>Goosic</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$bundle_version</string>
    <key>CFBundleVersion</key><string>$build_version</string>
    <key>SUFeedURL</key><string>https://raw.githubusercontent.com/AnalogicGoose/GoosicReborn/development/updates/macos-alpha.xml</string>
    <key>SUPublicEDKey</key><string>Ci4/2HQuY9YM4a+c4L/gE5soALNo6edEJvPDZHzRMzM=</string>
    <key>SUVerifyUpdateBeforeExtraction</key><true/>
    <key>LSMinimumSystemVersion</key><string>14.0</string>
    <key>NSHighResolutionCapable</key><true/>
    <key>NSHumanReadableCopyright</key><string>GPL-3.0</string>
</dict>
</plist>
PLIST

# File-provider/Finder metadata is not part of the generated bundle and prevents signing.
xattr -cr "$app"
codesign --force --deep --sign - "$app"
codesign --verify --deep --strict "$app"

# Without --norsrc and --noextattr, ditto keeps attributes that xattr cannot clear, such as macOS's
# own com.apple.provenance, as ._ files. unzip writes those into the app, which breaks its seal.
ditto -c -k --norsrc --noextattr --keepParent "$app" "$dist/$name.zip"
# What is handed out is the ZIP, so the app that comes out of it is what has to verify.
mkdir "$stage/unpacked"
unzip -q "$dist/$name.zip" -d "$stage/unpacked"
codesign --verify --deep --strict "$stage/unpacked/Goosic.app"
echo "Packaged $dist/$name.zip"
