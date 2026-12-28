#!/usr/bin/env bash
# Speech for the macOS end-to-end test (`npm run test:e2e:mac`), made with the system's own voices:
# 16 kHz, mono, 16-bit WAV, the one format Rehearse plays (`audio/fixture.rs`). Writes
# <folder>/ja.wav, a Japanese sentence with kanji, so the test can look for furigana. Quiet and
# repeatable: the same voice and the same words every time.
#
#   bash scripts/make-test-audio.sh [folder]      # default: e2e/mac/audio
set -euo pipefail

out=${1:-e2e/mac/audio}
mkdir -p "$out"

# Kyoko is the voice every Mac with Japanese support has; otherwise the first Japanese voice.
voice=$(say -v '?' | sed -nE 's/^(Kyoko) +ja_JP.*/\1/p' | head -n 1)
if [ -z "$voice" ]; then
  voice=$(say -v '?' | sed -nE 's/^(.*[^ ]) +ja_JP .*/\1/p' | head -n 1)
fi
if [ -z "$voice" ]; then
  echo "No Japanese voice is installed: add one in System Settings > Accessibility > Spoken Content." >&2
  exit 1
fi

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
say -v "$voice" -o "$tmp/ja.aiff" "今日は天気がいいので、公園に散歩に行きましょう。"
afconvert -f WAVE -d LEI16@16000 -c 1 "$tmp/ja.aiff" "$out/ja.wav"
echo "wrote $out/ja.wav ($voice)"
