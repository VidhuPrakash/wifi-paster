#!/bin/sh
# Build the Rust core for Android into the app's jniLibs.
set -eu
cd "$(dirname "$0")/../.."
NDK="${ANDROID_NDK_HOME:-${ANDROID_HOME:-$HOME/Android/Sdk}/ndk/27.1.12297006}"
BIN="$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin"
API=29
for pair in arm64-v8a:aarch64-linux-android x86_64:x86_64-linux-android; do
  abi=${pair%:*}
  target=${pair#*:}
  upper=$(echo "$target" | tr 'a-z-' 'A-Z_')
  under=$(echo "$target" | tr '-' '_')
  env "CARGO_TARGET_${upper}_LINKER=$BIN/${target}${API}-clang" \
    "CARGO_TARGET_${upper}_RUSTFLAGS=-Clink-arg=-Wl,-z,max-page-size=16384" \
    "CC_${under}=$BIN/${target}${API}-clang" \
    "AR_${under}=$BIN/llvm-ar" \
    cargo build -q --release -p wp-mobile --target "$target"
  mkdir -p "apps/mobile/android/app/src/main/jniLibs/$abi"
  cp "target/$target/release/libwifipaster.so" "apps/mobile/android/app/src/main/jniLibs/$abi/"
done
