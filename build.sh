#!/usr/bin/env bash
# Build the legato release for macOS, Linux and Windows into dist/.
#
#   ./build.sh              # every target
#   ./build.sh mac          # only the targets whose name matches "mac"
#   ./build.sh linux amd64  # anything matching "linux" OR "amd64"
#
# The app opens its native window by default: a double-click, or `legato`
# alone (`legato flow` is the page in the browser).
#
# Unlike Go, Rust needs a standard library and a linker for each target, so
# each one is built with what this machine has, and the others are skipped
# with what they lack:
#   - this machine's own platform, always (on Windows with a MinGW toolchain,
#     the -gnu target stands for the -msvc one);
#   - the other architecture of the same system (an Intel Mac from an ARM
#     one, ARM Windows from x64 Windows): `rustup target add <target>`;
#   - Linux from anywhere: cargo-zigbuild (and zig);
#   - macOS from Linux: cargo-zigbuild and the macOS SDK, its path in SDKROOT;
#   - Windows from Linux or macOS: cargo-xwin, with clang, lld-link and
#     llvm-lib (`dnf install clang lld llvm`, `apt install clang lld llvm`,
#     `brew install llvm`): ring compiles C, and cargo-xwin only brings the
#     MSVC headers and libraries.
# The simplest full release is this script run once on a Mac, once on
# Windows (Git Bash) and once on Linux, each filling its own dist/.
#
# LEGATO_SKIP_TESTS=1 skips `cargo test`; LEGATO_MACOS_P12 and friends sign the
# Mac app (packaging/macos-signing.md).
set -euo pipefail

cd "$(dirname "$0")"
app=legato
out=${LEGATO_OUT:-dist}

# rust-target output-name
targets=(
  "aarch64-apple-darwin      ${app}-macos-arm64"        # Apple Silicon Macs
  "x86_64-apple-darwin       ${app}-macos-amd64"        # Intel Macs
  "x86_64-pc-windows-msvc    ${app}-windows-amd64.exe"  # standard PCs
  "aarch64-pc-windows-msvc   ${app}-windows-arm64.exe"  # Snapdragon / Surface ARM
  "x86_64-unknown-linux-gnu  ${app}-linux-amd64"        # most distros
  "aarch64-unknown-linux-gnu ${app}-linux-arm64"        # Graviton, Raspberry Pi 4/5 64-bit
)

# With arguments, keep only the targets matching one of them.
if [ $# -gt 0 ]; then
  selected=()
  for t in "${targets[@]}"; do
    for want in "$@"; do
      if [[ "$t" == *"$want"* ]]; then
        selected+=("$t")
        break
      fi
    done
  done
  if [ ${#selected[@]} -eq 0 ]; then
    echo "no target matches: $*" >&2
    printf '  %s\n' "${targets[@]}" >&2
    exit 1
  fi
  targets=("${selected[@]}")
fi

host=$(rustc -vV | sed -n 's/^host: //p')
# A MinGW toolchain on Windows has no MSVC linker: it builds its own ABI in
# place of the MSVC target of the same architecture.
if [[ "$host" == *-windows-gnu ]]; then
  targets=("${targets[@]/${host%-gnu}-msvc/$host}")
fi
have() { command -v "$1" >/dev/null 2>&1; }
# Read once: `grep -q` leaving early would kill rustup with SIGPIPE, which
# `pipefail` takes for a missing target, at random.
installed=$(have rustup && rustup target list --installed 2>/dev/null || true)
has_std() { grep -qx "$1" <<<"$installed"; }

# How to build target $1 here: the cargo subcommand, or "-" and all that
# is missing.
how() {
  local t=$1 sub="" missing=()
  if [ "$t" = "$host" ]; then echo build; return; fi
  case "$t" in
    *-apple-darwin)
      if [[ "$host" == *-apple-darwin ]]; then sub=build
      elif have cargo-zigbuild && have zig && [ -n "${SDKROOT:-}" ]; then sub=zigbuild
      else missing+=("a Mac, or cargo-zigbuild with the macOS SDK in SDKROOT"); fi ;;
    *-windows-msvc)
      if [[ "$host" == *-windows-msvc ]]; then sub=build
      elif have cargo-xwin && have clang && have lld-link && have llvm-lib; then sub="xwin build"
      else missing+=("Windows, or cargo-xwin with clang, lld-link and llvm-lib"); fi ;;
    *-linux-gnu)
      if have cargo-zigbuild && have zig; then sub=zigbuild
      else missing+=("cargo-zigbuild and zig"); fi ;;
  esac
  has_std "$t" || missing+=("rustup target add $t")
  if [ ${#missing[@]} -gt 0 ]; then
    local IFS=";"
    echo "- ${missing[*]}" | sed 's/;/; /g'
  else
    echo "$sub"
  fi
}

if [ -z "${LEGATO_SKIP_TESTS:-}" ]; then
  echo "▸ checks"
  cargo test --release --quiet
  echo
fi

echo "▸ building ${#targets[@]} target(s) into $out/ (this machine: $host)"
rm -rf "$out"
mkdir -p "$out"
built=()
failed=()
for t in "${targets[@]}"; do
  read -r triple name <<<"$t"
  sub=$(how "$triple")
  printf '  %-26s ' "$triple"
  if [ "${sub%% *}" = "-" ]; then
    echo "skipped: needs ${sub#- }"
    continue
  fi
  # The machine's own target builds where `cargo build` does, sharing its
  # cache; another goes under target/<triple>/.
  # A target that fails is said, and the others are still built.
  if [ "$triple" = "$host" ]; then
    dir=target/release
    # shellcheck disable=SC2086
    log=$(cargo $sub --release --quiet --bin "$app" 2>&1) || { echo "FAILED"; echo "$log" | tail -20 >&2; failed+=("$triple"); continue; }
  else
    dir=target/$triple/release
    # shellcheck disable=SC2086
    log=$(cargo $sub --release --quiet --bin "$app" --target "$triple" 2>&1) || { echo "FAILED"; echo "$log" | tail -20 >&2; failed+=("$triple"); continue; }
  fi
  exe=$app
  [[ "$triple" == *windows* ]] && exe=$app.exe
  cp "$dir/$exe" "$out/$name"
  built+=("$t")
  printf 'ok  %-26s %s\n' "$name" "$(du -h "$out/$name" | cut -f1)"
done
[ ${#built[@]} -gt 0 ] || { echo "nothing could be built here" >&2; exit 1; }

# rcodesign logs every step on stderr; only a failure is worth showing.
quiet() {
  local log
  log=$("$@" 2>&1) || { echo "$log" >&2; return 1; }
}

# A bare Mach-O file double-clicked in Finder opens in Terminal; a .app bundle
# is what makes it a windowed application. The zip keeps the executable bit,
# which a plain copy off a non-Mac host would lose.
for t in "${built[@]}"; do
  read -r triple name <<<"$t"
  [[ "$triple" == *-apple-darwin ]] || continue
  arch=${name##*-}
  bundle="$out/$app-macos-$arch.app"
  mkdir -p "$bundle/Contents/MacOS" "$bundle/Contents/Resources"
  cp packaging/icon.icns "$bundle/Contents/Resources/$app.icns"
  cp "$out/$name" "$bundle/Contents/MacOS/$app"
  cat >"$bundle/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Legato</string>
  <key>CFBundleDisplayName</key><string>Legato</string>
  <key>CFBundleIdentifier</key><string>io.github.$app</string>
  <key>CFBundleExecutable</key><string>$app</string>
  <key>CFBundleIconFile</key><string>$app</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>1.0</string>
  <key>LSMinimumSystemVersion</key><string>12.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
  chmod +x "$bundle/Contents/MacOS/$app"
  # Gatekeeper judges the signature of what a browser, Teams or Mail brought:
  # none, "damaged"; ad hoc, "Open Anyway" in Privacy & Security; Developer
  # ID notarized and stapled, a double-click. See packaging/macos-signing.md.
  if ! have rcodesign; then
    echo "  (rcodesign not found: $bundle left unsigned, macOS will call it damaged)" >&2
  elif [ -n "${LEGATO_MACOS_P12:-}" ]; then
    quiet rcodesign sign --for-notarization \
      --p12-file "$LEGATO_MACOS_P12" --p12-password-file "${LEGATO_MACOS_P12_PASSWORD_FILE:?with LEGATO_MACOS_P12}" \
      "$bundle"
    if [ -n "${LEGATO_NOTARY_KEY:-}" ]; then
      printf '  %-26s ' "notarization"
      quiet rcodesign notary-submit --api-key-file "$LEGATO_NOTARY_KEY" --staple "$bundle"
      echo "ok  $app-macos-$arch.app"
    else
      echo "  (LEGATO_NOTARY_KEY not set: $bundle signed but not notarized, macOS will still ask)" >&2
    fi
  else
    quiet rcodesign sign "$bundle"
  fi
  (cd "$out" && zip -qry -X "$app-macos-$arch.app.zip" "$app-macos-$arch.app")
  rm -rf "$bundle" "${out:?}/$name"
  printf '  %-26s ok  %-26s %s\n' "app bundle" "$app-macos-$arch.app.zip" "$(du -h "$out/$app-macos-$arch.app.zip" | cut -f1)"
done

# A Linux binary carries no icon; the launcher reads it from a .desktop entry.
for t in "${built[@]}"; do
  read -r triple name <<<"$t"
  [[ "$triple" == *-linux-gnu ]] || continue
  stage=$(mktemp -d)
  cp "$out/$name" packaging/install-linux.sh "$stage/"
  cp packaging/icon.png "$stage/$app.png"
  cp packaging/legato.desktop "$stage/$app.desktop"
  tar -C "$stage" -czf "$out/$name.tar.gz" .
  rm -rf "$stage" "${out:?}/$name"
  printf '  %-26s ok  %-26s %s\n' "linux bundle" "$name.tar.gz" "$(du -h "$out/$name.tar.gz" | cut -f1)"
done

# Checksums, so a binary copied to another machine can be verified.
if have sha256sum; then
  (cd "$out" && sha256sum "$app"-* > SHA256SUMS.txt)
elif have shasum; then
  (cd "$out" && shasum -a 256 "$app"-* > SHA256SUMS.txt)
fi
[ -f "$out/SHA256SUMS.txt" ] && printf '  %-26s ok  SHA256SUMS.txt\n' "checksums"

echo
echo "Done: ${#built[@]} of ${#targets[@]} target(s) in $out/."
echo "On Linux, unpack the .tar.gz and run install-linux.sh to get the icon in the launcher."
if compgen -G "$out/$app-windows-*.exe" >/dev/null; then
  echo "On Windows, the .exe has no icon yet (packaging/icon.ico is not embedded)."
fi
if [ -z "${LEGATO_NOTARY_KEY:-}" ] && compgen -G "$out/$app-macos-*.app.zip" >/dev/null; then
  echo "On macOS, the app is not notarized: the first launch goes through"
  echo "System Settings > Privacy & Security > Open Anyway (see packaging/macos-signing.md)."
fi
if [ ${#failed[@]} -gt 0 ]; then
  echo "Failed: ${failed[*]} (the errors are above)." >&2
  exit 1
fi
