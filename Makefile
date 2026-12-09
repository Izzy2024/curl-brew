.PHONY: build release test clippy snap app dmg clean engine

export MACOSX_DEPLOYMENT_TARGET ?= 14.0
# Documents is a file provider on this Mac and stamps FinderInfo onto build
# artifacts, which makes codesign reject the bundle. /tmp is a normal volume.
export BUILD_PATH ?= /tmp/curlbrew-cargo-target

# Captura headless de la UI (`cargo run -p curlbrew-app -- --snap <ruta>`).
SNAP_PATH ?= /tmp/curlbrew-snap.png
SNAP_SCENE ?= overview

build:
	CARGO_TARGET_DIR="$(BUILD_PATH)" cargo build -p curlbrew-app --manifest-path Cargo.toml

release:
	CARGO_TARGET_DIR="$(BUILD_PATH)" cargo build --release -p curlbrew-app --manifest-path Cargo.toml

# Motor NDJSON que consume la CLI en TypeScript (`cli/`).
engine:
	CARGO_TARGET_DIR="$(BUILD_PATH)" cargo build --release -p curlbrew-engine --manifest-path Cargo.toml

test:
	CARGO_TARGET_DIR="$(BUILD_PATH)" cargo test --workspace

clippy:
	CARGO_TARGET_DIR="$(BUILD_PATH)" cargo clippy --workspace --all-targets -- -D warnings

snap:
	CARGO_TARGET_DIR="$(BUILD_PATH)" cargo run -p curlbrew-app -- --snap "$(SNAP_PATH)" --scene "$(SNAP_SCENE)" --size 1120x760 --settle

# package-app.sh compila el perfil release por sí mismo (CURLBREW_PROFILE=debug
# para iterar) y firma fuera de Documents antes de copiar a ./Curlbrew.app.
app:
	BUILD_PATH="$(BUILD_PATH)" ./Scripts/package-app.sh

# Necesita create-dmg: brew install create-dmg
dmg: app
	./Scripts/package-dmg.sh

clean:
	rm -rf Curlbrew.app dist
	@case "$(BUILD_PATH)" in \
	  /tmp/*) rm -rf "$(BUILD_PATH)";; \
	  *) echo "no borro $(BUILD_PATH): no está bajo /tmp" >&2;; \
	esac
