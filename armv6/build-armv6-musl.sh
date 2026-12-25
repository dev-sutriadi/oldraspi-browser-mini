#!/bin/sh
# Cross-build an ARMv6 (Pi 1) musl binary from an x86_64 Debian/Ubuntu PC.
# Usage: sh build-armv6-musl.sh <cargo args...>   e.g. -p gridcraft-cli
# Needs: rustup target add arm-unknown-linux-musleabihf; apt install gcc-arm-linux-gnueabihf
# Verify: the result must show 0 hits for ARMv7-only instructions and run under
#   qemu-arm-static -cpu arm1176 <binary>
set -eu
export CARGO_TARGET_ARM_UNKNOWN_LINUX_MUSLEABIHF_LINKER=arm-linux-gnueabihf-gcc
export CARGO_TARGET_ARM_UNKNOWN_LINUX_MUSLEABIHF_RUSTFLAGS="-C target-cpu=arm1176jzf-s -C target-feature=+crt-static -C link-self-contained=yes -C link-arg=-march=armv6 -C link-arg=-marm -C link-arg=-mfpu=vfp -C link-arg=-mfloat-abi=hard"
export CFLAGS_arm_unknown_linux_musleabihf="-march=armv6 -marm -mfpu=vfp -mfloat-abi=hard -U_FORTIFY_SOURCE -D_FORTIFY_SOURCE=0 -U_TIME_BITS -U_FILE_OFFSET_BITS"
export CC_arm_unknown_linux_musleabihf=arm-linux-gnueabihf-gcc
export CARGO_PROFILE_RELEASE_OPT_LEVEL=s CARGO_PROFILE_RELEASE_STRIP=symbols CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1
cargo build --locked --release --target arm-unknown-linux-musleabihf "$@"
