#!/usr/bin/env bash
# Signs the built release APK with Anora's own key, for GitHub releases: bash android/sign.sh Anora-Android-1.11.0.apk
# The first copies had a PC's test key. The lineage has that key vouch for the new
# one, so they still update. Android before 13 goes on checking the old key.
set -euo pipefail
export MSYS_NO_PATHCONV=1
keys=${ANORA_KEYS:-$HOME/Anora-signing-key}
signer="$(ls -d "${ANDROID_HOME:?}"/build-tools/*/ | tail -1)lib/apksigner.jar"
if command -v cygpath > /dev/null; then keys=$(cygpath -m "$keys") signer=$(cygpath -m "$signer"); fi
java -jar "$signer" sign --lineage "$keys/lineage" \
  --ks "$keys/old.keystore" --ks-pass pass:android \
  --next-signer --ks "$keys/anora.keystore" --ks-pass "file:$keys/password.txt" \
  --in "$(dirname "$0")/app/build/outputs/apk/prod/release/app-prod-universal-release-unsigned.apk" --out "$1"
rm -f "$1.idsig"
java -jar "$signer" verify --verbose --print-certs "$1" | grep -E '^Verified|certificate (DN|SHA-256)'
