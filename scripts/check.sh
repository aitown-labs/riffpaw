#!/bin/sh
# Offline regression run. Keep compiler caches, build products and fixtures here.
set -eu
root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd -P)
cd "$root"
test -f Cargo.toml && test -f crates/audio/Cargo.toml || exit 1
for dir in .tools .tools/cargo .tools/rustup target target/tmp; do
    if test -L "$dir"; then
        printf 'Refusing a symlinked build directory: %s\n' "$dir" >&2
        exit 1
    fi
done
export CARGO_HOME="$root/.tools/cargo" CARGO_TARGET_DIR="$root/target"
if test -x "$CARGO_HOME/bin/cargo" && test -d "$root/.tools/rustup"; then
    export RUSTUP_HOME="$root/.tools/rustup"
    export PATH="$CARGO_HOME/bin:$PATH"
fi
mkdir -p "$CARGO_TARGET_DIR/tmp"
export TMPDIR="$CARGO_TARGET_DIR/tmp"
cargo fmt --all --check
cargo clippy --workspace --offline --locked --all-targets -- -D warnings
cargo test --workspace --offline --locked
cargo build --workspace --offline --locked --release
