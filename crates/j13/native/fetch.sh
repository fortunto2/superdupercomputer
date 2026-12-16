#!/bin/sh
# Sources the `j13` binary compiles in (build.rs, feature native), outside git:
#   $J13_SRC/sms          SMS 0f53aae + CaDiCaL submodule + native/j13_propagators.patch
#   $J13_SRC/nauty2_8_8   nauty 2.8.8 (= pynauty 2.8.8.1), configured --enable-generic (headers only)
# J13_SRC defaults to ~/.cache/j13-src. Offline machines: copy that directory over instead.
set -eu
here="$(cd "$(dirname "$0")" && pwd)"
patch="$here/j13_propagators.patch"
src="${J13_SRC:-$HOME/.cache/j13-src}"
mkdir -p "$src" && cd "$src"
if [ ! -d sms ]; then
  git clone -q https://github.com/markirch/sat-modulo-symmetries.git sms
fi
(cd sms && git checkout -q 0f53aae && git submodule update -q --init cadical &&
  if git apply --check "$patch" 2>/dev/null; then git apply "$patch"; else git apply --check -R "$patch"; fi)
if [ ! -f nauty2_8_8/nauty.h ]; then
  curl -sSfLO https://pallini.di.uniroma1.it/nauty2_8_8.tar.gz
  echo "159d2156810a6bb240410cd61eb641add85088d9f15c888cdaa37b8681f929ce  nauty2_8_8.tar.gz" | shasum -a 256 -c -
  tar xzf nauty2_8_8.tar.gz
  (cd nauty2_8_8 && ./configure --enable-generic > /dev/null)
fi
echo "sources ready in $src"
