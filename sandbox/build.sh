PROJECT_DIR=$(git rev-parse --show-toplevel)
BUILD_DIR=$(mktemp -d)

cargo build --target wasm32-wasip1

cp "$PROJECT_DIR/target/wasm32-wasip1/debug/navidrome_smart_plugin.wasm" "$BUILD_DIR/plugin.wasm"
cp "$PROJECT_DIR/manifest.json" "$BUILD_DIR/manifest.json"

pushd "$BUILD_DIR" || exit

zip "$PROJECT_DIR/sandbox/data/plugins/smart-plugin.ndp" \
  ./plugin.wasm \
  ./manifest.json
