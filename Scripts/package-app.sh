#!/bin/zsh
# Empaqueta el binario Rust de Curlbrew en un `Curlbrew.app` firmado ad-hoc.
#
#   ./Scripts/package-app.sh                        -> Curlbrew.app (release)
#   CURLBREW_PROFILE=debug ./Scripts/package-app.sh -> iteración rápida
#   CURLBREW_VERSION=1.2.3 ./Scripts/package-app.sh -> versión explícita
#
# `BUILD_PATH` es el `CARGO_TARGET_DIR` (por defecto /tmp, nunca Documents: su
# proveedor de archivos estampa FinderInfo y codesign rechaza el bundle).
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
export MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-14.0}"

build="${BUILD_PATH:-/tmp/curlbrew-cargo-target}"
export CARGO_TARGET_DIR="$build"

# `debug` compila sin optimizar para iterar; cualquier otro perfil se pasa tal
# cual a cargo (p. ej. CURLBREW_PROFILE=release-fast con un [profile] propio).
profile="${CURLBREW_PROFILE:-release}"
case "$profile" in
  release)
    cargo_args=(--release)
    profile_dir="release"
    ;;
  debug)
    cargo_args=()
    profile_dir="debug"
    ;;
  *)
    cargo_args=(--profile "$profile")
    profile_dir="$profile"
    ;;
esac

cargo build "${cargo_args[@]}" -p curlbrew-app --manifest-path "$root/Cargo.toml"

# [[bin]] del crate se llama Curlbrew. Cargo oficial usa $CARGO_TARGET_DIR, pero
# forks como huacnlee/cargo ignoran CARGO_TARGET_DIR y dejan el binario en $root/target.
# Aceptamos ambos eligiendo el target_directory que reporte cargo (o el ejecutable más reciente).
detected_target=$(python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])' \
  < <(cargo metadata --no-deps --format-version 1 --manifest-path "$root/Cargo.toml" 2>/dev/null) 2>/dev/null || true)

binary=""
if [[ -n "$detected_target" && -x "$detected_target/$profile_dir/Curlbrew" ]]; then
  binary="$detected_target/$profile_dir/Curlbrew"
else
  for candidate in "$CARGO_TARGET_DIR/$profile_dir/Curlbrew" "$root/target/$profile_dir/Curlbrew"; do
    if [[ -x "$candidate" ]]; then
      if [[ -z "$binary" || "$candidate" -nt "$binary" ]]; then
        binary="$candidate"
      fi
    fi
  done
fi
if [[ -z "$binary" || ! -x "$binary" ]]; then
  echo "no está el binario de Curlbrew ni en $CARGO_TARGET_DIR/$profile_dir ni en $root/target/$profile_dir" >&2
  exit 1
fi

arch=$(lipo -archs "$binary")
if [[ "$arch" != "arm64" ]]; then
  echo "el binario es '$arch' y Curlbrew solo publica arm64" >&2
  exit 1
fi

# Sin CURLBREW_VERSION, usa el ultimo tag (v0.3.1 -> 0.3.1) para no
# empaquetar por defecto una version vieja.
default_version=$(git -C "$root" describe --tags --abbrev=0 2>/dev/null || true)
version="${CURLBREW_VERSION:-$default_version}"
if [[ -z "$version" ]]; then
  echo "no hay tag ni CURLBREW_VERSION; indica la version, p. ej. CURLBREW_VERSION=0.3.1" >&2
  exit 1
fi
version="${version#v}"
if [[ ! "$version" =~ '^[0-9]+\.[0-9]+\.[0-9]+$' ]]; then
  echo "versión no válida: $version (usa 0.2.0 o v0.2.0)" >&2
  exit 1
fi

final="$root/Curlbrew.app"
# Se firma fuera de Documents: su proveedor de archivos estampa FinderInfo
# sobre el bundle y codesign lo rechaza.
app="$build/package/Curlbrew.app"
rm -rf "$app" "$final"
mkdir -p "$app/Contents/MacOS"
cp "$binary" "$app/Contents/MacOS/Curlbrew"
cat > "$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleExecutable</key>
  <string>Curlbrew</string>
  <key>CFBundleIdentifier</key>
  <string>app.curlbrew.macos</string>
  <key>CFBundleName</key>
  <string>Curlbrew</string>
  <key>CFBundleDisplayName</key>
  <string>Curlbrew</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>${version}</string>
  <key>CFBundleVersion</key>
  <string>${version}</string>
  <key>CFBundleIconFile</key>
  <string>AppIcon</string>
  <key>LSMinimumSystemVersion</key>
  <string>14.0</string>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>CFBundleSupportedPlatforms</key>
  <array>
    <string>MacOSX</string>
  </array>
</dict>
</plist>
EOF

icon_src="$root/Resources/AppIcon.png"
if [[ -f "$icon_src" ]]; then
  work=$(mktemp -d)
  iconset="$work/AppIcon.iconset"
  mkdir -p "$iconset" "$app/Contents/Resources"
  for size in 16 32 128 256 512; do
    sips -z "$size" "$size" "$icon_src" --out "$iconset/icon_${size}x${size}.png" >/dev/null
    double=$((size * 2))
    sips -z "$double" "$double" "$icon_src" --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
  done
  iconutil -c icns "$iconset" -o "$app/Contents/Resources/AppIcon.icns"
  rm -rf "$work"
fi

xattr -cr "$app"
codesign --force --deep --sign - "$app"

# La firma ad-hoc con firma profunda se comprueba en /tmp, donde no hay
# FinderInfo, antes de copiar el bundle al repo.
codesign --verify --deep --strict "$app"

rm -rf "$final"
ditto "$app" "$final"
xattr -cr "$final"
# Sin --strict aquí: el proveedor de archivos de Documents puede volver a
# estampar com.apple.FinderInfo justo después de copiar.
codesign --verify "$final"
echo "$final"
