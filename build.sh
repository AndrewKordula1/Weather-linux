#!/bin/sh
# Build Weather (GTK 4) in release mode and copy the binary to
# ./weather-gtk next to this script.
set -e
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:$PATH"
cargo build --release
cp target/release/weather-gtk ./weather-gtk
echo "Built ./weather-gtk"
