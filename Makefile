.PHONY: build release test clippy snap app dmg clean swift-test

export MACOSX_DEPLOYMENT_TARGET ?= 14.0
# Documents is a file provider on this Mac and stamps FinderInfo onto build
# artifacts, which makes codesign reject the bundle. /tmp is a normal volume.
export BUILD_PATH ?= /tmp/curlbrew-cargo-target

# Captura headless de la UI (`cargo run -p curlbrew-app -- --snap <ruta>`).
SNAP_PATH ?= /tmp/curlbrew-snap.png

# Solo para `swift-test`: Swift 6.4 Command Line Tools keep the Testing macro
# plugin in usr/lib/swift/host/plugins/testing, and SwiftPM stops searching the
# host plugin paths once --arch is passed, so @Test fails to resolve.
TESTING_PLUGIN_PATH := $(shell p="$$(xcode-select -p)/usr/lib/swift/host/plugins/testing"; [ -d "$$p" ] && echo "$$p")
TESTING_PLUGIN_FLAGS := $(if $(TESTING_PLUGIN_PATH),-Xswiftc -plugin-path -Xswiftc $(TESTING_PLUGIN_PATH))

build:
	CARGO_TARGET_DIR="$(BUILD_PATH)" cargo build -p curlbrew-app --manifest-path Cargo.toml

release:
	CARGO_TARGET_DIR="$(BUILD_PATH)" cargo build --release -p curlbrew-app --manifest-path Cargo.toml

test:
	CARGO_TARGET_DIR="$(BUILD_PATH)" cargo test --workspace

clippy:
	CARGO_TARGET_DIR="$(BUILD_PATH)" cargo clippy --workspace --all-targets -- -D warnings

SNAP_SCENE ?= overview

snap:
	CARGO_TARGET_DIR="$(BUILD_PATH)" cargo run -p curlbrew-app -- --snap "$(SNAP_PATH)" --scene "$(SNAP_SCENE)" --size 1120x760 --settle

# package-app.sh compila el perfil release por sí mismo (CURLBREW_PROFILE=debug
# para iterar) y firma fuera de Documents antes de copiar a ./Curlbrew.app.
app:
	BUILD_PATH="$(BUILD_PATH)" ./Scripts/package-app.sh

# Necesita create-dmg: brew install create-dmg
dmg: app
	./Scripts/package-dmg.sh

# Verifica la versión Swift heredada mientras siga en la rama.
swift-test:
	swift test --arch arm64 --build-path "$(BUILD_PATH)/swift" $(TESTING_PLUGIN_FLAGS)

clean:
	rm -rf Curlbrew.app dist
	@case "$(BUILD_PATH)" in \
	  /tmp/*) rm -rf "$(BUILD_PATH)";; \
	  *) echo "no borro $(BUILD_PATH): no está bajo /tmp" >&2;; \
	esac
