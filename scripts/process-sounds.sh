#!/usr/bin/env bash
# Turn raw voice recordings into the game's voice samples (crates/client/assets/sounds/):
# trim the silence at both ends, mono, cut rumble, even loudness, short fades, Ogg Vorbis 44.1 kHz.
# Usage: scripts/process-sounds.sh RAW_DIR   (needs ffmpeg)
set -euo pipefail
export LC_ALL=C
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SRC="${1:?usage: $0 RAW_DIR}"
OUT="$ROOT/crates/client/assets/sounds"
mkdir -p "$OUT"

# output name = raw recording
declare -A MAP=(
  [zombie_moan_1]=zombie_moan.ogg
  [zombie_moan_2]=zombie_moan_2.ogg
  [zombie_moan_3]=zombie_moan_3.ogg
  [zombie_brains_1]=brains_1.ogg
  [zombie_brains_2]=brains_2.ogg
  [zombie_scream_1]=zombie_scream.ogg
  [zombie_scream_2]=zombie_srceam_2.ogg
  [zombie_bite_1]=zombie_eating.ogg
  [zombie_bite_2]=zombie_eating_2.ogg
  [zombie_bite_3]=zombie_eating_4.ogg
  [zombie_death_1]=zombie_death.ogg
  [zombie_death_2]=zombie_death_2.ogg
  [zombie_death_3]=zombie_death_3.ogg
  [zombie_death_4]=zombie_death_4.ogg
  [devil_hurt_1]=devil_hit_1.ogg
  [devil_hurt_2]=devil_hit_2.ogg
  [devil_hurt_3]=devil_hit_3.ogg
  [devil_hurt_4]=devil_hit_4.ogg
  [devil_spit_1]=devil_spit_4.ogg
  [devil_spit_2]=devil_spit_5.ogg
  [devil_spit_3]=devil_spit_6.ogg
  [player_hurt_1]=player_hit_1.ogg
  [player_hurt_2]=player_hit_2.ogg
  [player_hurt_3]=player_hit_3.ogg
  [player_hurt_4]=player_hit_4.ogg
  [player_death_1]=player_death_1.ogg
  [player_death_2]=player_death_2.ogg
  [player_death_3]=player_death_3.ogg
  [player_death_4]=player_death_4.ogg
)

TRIM="silenceremove=start_periods=1:start_threshold=-45dB:start_silence=0.05"
FILTER="$TRIM,areverse,$TRIM,areverse,highpass=f=80,loudnorm=I=-18:TP=-1.5:LRA=11,afade=t=in:d=0.02,areverse,afade=t=in:d=0.08,areverse"

for name in "${!MAP[@]}"; do
  ffmpeg -hide_banner -loglevel error -y -i "$SRC/${MAP[$name]}" -af "$FILTER" \
    -ac 1 -ar 44100 -c:a libvorbis -q:a 3 -map_metadata -1 "$OUT/$name.ogg"
done

for f in "$OUT"/*.ogg; do
  printf '%-22s %5.2f s  %6d bytes\n' "$(basename "$f")" \
    "$(ffprobe -v error -show_entries format=duration -of csv=p=0 "$f")" "$(stat -c %s "$f")"
done
