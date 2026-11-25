#!/bin/bash
# Builds the small ffmpeg + ffprobe that 考拉考卡 ships for still frames.
#
# Decoding only, LGPL (no --enable-gpl, no external libraries), static, for this Mac's
# architecture. What is enabled is exactly what core/src/still.rs uses: reading MP4 / MOV /
# MXF / MTS / AVI / MKV, decoding H.264, H.265, ProRes, DNxHD, MPEG-2/4, the scale and lut3d
# filters, and writing one JPEG or TIFF image.
#
#   tools/build_ffmpeg.sh            -> vendor/ffmpeg/ffmpeg, vendor/ffmpeg/ffprobe
#
# The source comes from the official release on ffmpeg.org. The app bundles the two programs
# (src-tauri/tauri.conf.json, "resources") with ffmpeg's licence and a link to this source.
set -euo pipefail

VERSION=7.1.2
URL="https://ffmpeg.org/releases/ffmpeg-$VERSION.tar.xz"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
WORK="$ROOT/vendor/ffmpeg-build"
OUT="$ROOT/vendor/ffmpeg"

mkdir -p "$WORK" "$OUT"
cd "$WORK"
if [ ! -f "ffmpeg-$VERSION.tar.xz" ]; then
  curl -fL --proto '=https' -o "ffmpeg-$VERSION.tar.xz.part" "$URL"
  mv "ffmpeg-$VERSION.tar.xz.part" "ffmpeg-$VERSION.tar.xz"
fi
rm -rf "ffmpeg-$VERSION"
tar -xf "ffmpeg-$VERSION.tar.xz"
cd "ffmpeg-$VERSION"

./configure \
  --prefix="$WORK/install" \
  --cc=clang \
  --extra-cflags="-mmacosx-version-min=11.0" \
  --extra-ldflags="-mmacosx-version-min=11.0" \
  --enable-static --disable-shared \
  --disable-autodetect --disable-everything \
  --disable-doc --disable-debug --disable-network --disable-ffplay \
  --enable-ffmpeg --enable-ffprobe \
  --enable-protocol=file,pipe \
  --enable-demuxer=mov,mxf,mpegts,mpegps,avi,matroska \
  --enable-decoder=h264,hevc,prores,dnxhd,mpeg2video,mpeg4,mjpeg \
  --enable-parser=h264,hevc,mpegvideo,mpeg4video,dnxhd \
  --enable-encoder=mjpeg,tiff \
  --enable-muxer=image2 \
  --enable-filter=buffer,buffersink,abuffer,abuffersink,format,aformat,null,anull,trim,atrim,setpts,scale,lut3d,transpose,hflip,vflip

make -j"$(sysctl -n hw.ncpu)"
cp ffmpeg ffprobe "$OUT/"
cp COPYING.LGPLv2.1 "$OUT/LICENSE-ffmpeg.txt"
cat > "$OUT/README-ffmpeg.txt" <<EOF
考拉考卡 uses FFmpeg $VERSION (https://ffmpeg.org) for still frames, built as an LGPL v2.1 program
without GPL or non-free parts. Source: $URL
Build script: tools/build_ffmpeg.sh in the 考拉考卡 source.
EOF
strip "$OUT/ffmpeg" "$OUT/ffprobe"
"$OUT/ffmpeg" -hide_banner -version | head -1
ls -lh "$OUT"
