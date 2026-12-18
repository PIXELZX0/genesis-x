#!/bin/sh
# Renders every Genesis X character and puts the pictures where the apps read them: paint
# maps the apps colour themselves (see render.c), and each in its own colour for the designs.
# Needs a C compiler with OpenMP, ImageMagick (convert) and cwebp.
#
#   sh design/characters/render.sh
set -eu
cd "$(dirname "$0")/../.."
out=target/characters
web=web/src/assets/characters
ios=ios/App/Resources/Assets.xcassets/Characters
mkdir -p "$out" "$web" "$ios"
${CC:-cc} -O3 -ffast-math -fopenmp design/characters/render.c -o "$out/render" -lm
printf '{\n  "info" : { "author" : "xcode", "version" : 1 },\n  "properties" : { "provides-namespace" : true }\n}\n' > "$ios/Contents.json"
for c in exi nova puff dew tofu mochi boo bean; do
  for e in open blink; do
    n=$c; [ "$e" = open ] || n=$c-blink
    "$out/render" "$c" "$e" 512 > "$out/$n.pam"
    convert "$out/$n.pam" "$out/$n.png"
    [ "$e" = blink ] || { "$out/render" "$c" open 512 own > "$out/$c-own.pam"; convert "$out/$c-own.pam" -strip "design/characters/$c.png"; }
    convert "$out/$n.png" -resize 256x256 -strip "$out/$n-256.png"
    cwebp -quiet -near_lossless 40 -m 6 "$out/$n-256.png" -o "$web/$n.webp"
    mkdir -p "$ios/$n.imageset"
    cp "$out/$n-256.png" "$ios/$n.imageset/$n.png"
    printf '{\n  "images" : [ { "filename" : "%s.png", "idiom" : "universal" } ],\n  "info" : { "author" : "xcode", "version" : 1 }\n}\n' "$n" > "$ios/$n.imageset/Contents.json"
  done
done
