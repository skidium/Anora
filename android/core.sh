#!/bin/sh
# Builds the Rust side (crates/mobile) into app/src/main/jniLibs: sh android/core.sh [x86_64|arm64-v8a|armeabi-v7a]...
# Needs ANDROID_NDK_HOME, and a Rust with the Android targets (CARGO names it if it isn't the one on PATH).
set -e
cd "$(dirname "$0")/.."
bin=$(cd "$ANDROID_NDK_HOME"/toolchains/llvm/prebuilt/*/bin && pwd)
case "$(uname -s)" in MINGW* | MSYS*) bin=$(cygpath -m "$bin") cmd=.cmd exe=.exe ;; esac
sdk=26
use() { # <rust target> <clang's name for it>
    under=$(echo "$1" | tr - _)
    export "CC_$under=$bin/$2$sdk-clang$cmd" "CXX_$under=$bin/$2$sdk-clang++$cmd" "AR_$under=$bin/llvm-ar$exe"
    export "CARGO_TARGET_$(echo "$under" | tr a-z A-Z)_LINKER=$bin/$2$sdk-clang$cmd"
}
[ $# -gt 0 ] || set -- arm64-v8a armeabi-v7a x86_64
for abi; do
    case $abi in
        x86_64) t=x86_64-linux-android; use $t $t ;;
        arm64-v8a) t=aarch64-linux-android; use $t $t ;;
        armeabi-v7a) t=armv7-linux-androideabi; use $t armv7a-linux-androideabi ;;
        *) echo "unknown: $abi"; exit 1 ;;
    esac
    # Only here a cdylib: the iPhone links the static library that Cargo.toml asks for.
    # The sound library is C++; what it needs goes in, and anything still missing fails here and not on the phone.
    "${CARGO:-cargo}" rustc -p mobile --lib --crate-type cdylib --release --locked --target $t -- \
        -C link-arg=-lc++_static -C link-arg=-lc++abi -C link-arg=-Wl,--no-undefined
    mkdir -p "android/app/src/main/jniLibs/$abi"
    "$bin/llvm-strip$exe" -o "android/app/src/main/jniLibs/$abi/libanora_mobile.so" "target/$t/release/libanora_mobile.so"
done
