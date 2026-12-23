#!/bin/sh
set -eu
root=$1
package=$2
pid=$3
while kill -0 "$pid" 2>/dev/null; do sleep 1; done
backup=$(mktemp -d "$root/../.animethemes-backup-XXXXXX")
files="animethemes-encoder ffmpeg/bin/ffmpeg ffmpeg/bin/ffprobe ffmpeg/LICENSE ffmpeg/README.txt FFMPEG-BUILD.txt README.md LICENSE"
for f in $files; do
    test -f "$package/$f"
    mkdir -p "$(dirname "$backup/$f")"
    if test -f "$root/$f"; then cp -p "$root/$f" "$backup/$f"; fi
done
for f in $files; do
    if ! cp -p "$package/$f" "$root/$f.new" || ! mv "$root/$f.new" "$root/$f"; then
        for previous in $files; do
            if test -f "$backup/$previous"; then cp -p "$backup/$previous" "$root/$previous"; fi
        done
        break
    fi
done
"$root/animethemes-encoder" &
