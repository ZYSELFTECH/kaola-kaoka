#!/usr/bin/env python3
"""Generate sample camera cards for tests and demos.

The folder layout mirrors real cards; file contents are random bytes and
all serial numbers / UMIDs are fake. Nothing here comes from real footage.

    python3 -I testdata/make_sample_cards.py [OUT_DIR] [--scale N]

OUT_DIR defaults to testdata/cards. --scale multiplies media file sizes
(default 1: clips are 64-640 KB, enough for tests and quick demos).
"""

import argparse
import os
import random
import shutil
import subprocess
import tempfile
from datetime import datetime, timedelta, timezone

RNG = random.Random(20261122)  # deterministic output
TZ = timezone(timedelta(hours=8))
BASE_TIME = datetime(2026, 11, 22, 17, 30, 0, tzinfo=TZ)


def write(path, data):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    mode = "wb" if isinstance(data, bytes) else "w"
    with open(path, mode, **({} if mode == "wb" else {"encoding": "utf-8"})) as f:
        f.write(data)


def random_bytes(n):
    return RNG.randbytes(n)


def set_mtime(path, when):
    ts = when.timestamp()
    os.utime(path, (ts, ts))


def make_jpeg(path, w, h, hue):
    """Small gradient JPEG via a PPM file converted with macOS sips."""
    import colorsys

    rows = []
    for y in range(h):
        row = bytearray()
        for x in range(w):
            light = 0.25 + 0.5 * (x / w) * 0.6 + 0.3 * (1 - y / h)
            r, g, b = colorsys.hls_to_rgb(hue, min(light, 0.9), 0.45)
            row += bytes((int(r * 255), int(g * 255), int(b * 255)))
        rows.append(bytes(row))
    ppm = b"P6\n%d %d\n255\n" % (w, h) + b"".join(rows)
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with tempfile.NamedTemporaryFile(suffix=".ppm", delete=False) as tmp:
        tmp.write(ppm)
        tmp_path = tmp.name
    try:
        subprocess.run(
            ["sips", "-s", "format", "jpeg", tmp_path, "--out", path],
            check=True,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
    finally:
        os.unlink(tmp_path)


def fake_umid():
    return "060A2B340101010501010D4313000000" + "".join(RNG.choice("0123456789ABCDEF") for _ in range(32))


def clip_suffix():
    return "".join(RNG.choice("0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ") for _ in range(2))


# --------------------------------------------------------------------------- FX5

M01_TEMPLATE = """<?xml version="1.0" encoding="UTF-8"?>
<NonRealTimeMeta xmlns="urn:schemas-professionalDisc:nonRealTimeMeta:ver.2.30" xmlns:lib="urn:schemas-professionalDisc:lib:ver.2.00" lastUpdate="{iso}">
\t<TargetMaterial umidRef="{umid}"/>
\t<Duration value="{dur}"/>
\t<LtcChangeTable tcFps="30" halfStep="false">
\t\t<LtcChange frameCount="0" value="00000000" status="increment"/>
\t\t<LtcChange frameCount="{last}" value="00000000" status="end"/>
\t</LtcChangeTable>
\t<CreationDate value="{iso}"/>
\t<VideoFormat>
\t\t<VideoRecPort port="DIRECT"/>
\t\t<VideoFrame videoCodec="{codec}" captureFps="{fps}" formatFps="{fps}"/>
\t\t<VideoLayout pixel="{w}" numOfVerticalLine="{h}" aspectRatio="{aspect}" flip="none" pixelAspect="1:1"/>
\t</VideoFormat>
\t<AudioFormat numOfChannel="4">
\t\t<AudioRecPort port="DIRECT" audioCodec="LPCM24" trackDst="CH1" samplingRate="48000"/>
\t\t<AudioRecPort port="DIRECT" audioCodec="LPCM24" trackDst="CH2" samplingRate="48000"/>
\t</AudioFormat>
\t<Device manufacturer="Sony" modelName="{model}" serialNo="0000000">
\t\t<Element hardware="Main-Board" software="1.00"/>
\t</Device>
\t<Lens manufacturer="" modelName="FE 24-50mm F2.8 G"/>
\t<RecordingMode type="normal" cacheRec="false"/>
</NonRealTimeMeta>
"""

MEDIAPRO_HEAD = """<?xml version="1.0" encoding="UTF-8"?>
<MediaProfile xmlns="http://xmlns.sony.net/pro/metadata/mediaprofile" createdAt="{iso}" version="2.60">
\t<Properties>
\t\t<System systemId="0000000000000000" systemKind="{model} ver.1.000" masterVersion="AXS@2.10.00"/>
\t\t<Attached mediaId="{media_id}" mediaKind="{media_kind}"
\t\t\tmediaName="{label}"/>
\t</Properties>
\t<Contents>
"""

MEDIAPRO_MATERIAL = """\t\t<Material uri="{uri}" type="{type}" offset="0" dur="{dur}" fps="{fps}" aspectRatio="{aspect}" ch="4"
\t\t\tvideoType="{codec}" audioType="LPCM24"
\t\t\tumid="{umid}"
\t\t\tstatus="none" pixelAspect="1:1" flip="none">
\t\t\t<RelevantInfo uri="{xml}" type="XML"/>
\t\t\t<RelevantInfo uri="{thumb}" type="JPG"/>
\t\t</Material>
"""

MEDIAPRO_TAIL = """\t</Contents>
</MediaProfile>
"""


def make_fx5(out, scale):
    label = "A001TEST"
    root = os.path.join(out, label)
    cine = os.path.join(root, f"{label}_CINE")
    media_id = "".join(RNG.choice("0123456789ABCDEF") for _ in range(32))
    mediapro = [MEDIAPRO_HEAD.format(iso=BASE_TIME.isoformat(), model="ILME-FX5",
                                     media_id=media_id, media_kind="AXSMemoryCard", label=label)]
    when = BASE_TIME
    for i in range(1, 31):
        name = f"A001C{i:03d}_261122{clip_suffix()}"
        dur = RNG.randint(90, 900)
        umid = fake_umid()
        when += timedelta(seconds=dur / 29.97 + RNG.randint(20, 240))
        clip_dir = os.path.join(cine, "Clip", name)
        mxf = os.path.join(clip_dir, f"{name}.mxf")
        write(mxf, random_bytes(RNG.randint(64, 640) * 1024 * scale))
        xml = os.path.join(clip_dir, f"{name}M01.xml")
        write(xml, M01_TEMPLATE.format(iso=when.isoformat(), umid=umid, dur=dur, last=dur - 1,
                                       codec="X-OCN_H_C2_5K_3:2", fps="29.97p", w=4992, h=3328,
                                       aspect="3:2", model="ILME-FX5"))
        thumb = os.path.join(cine, "Thmbnl", f"{name}T01.jpg")
        make_jpeg(thumb, 96, 64, (i * 0.031) % 1.0)
        for p in (mxf, xml, thumb):
            set_mtime(p, when)
        mediapro.append(MEDIAPRO_MATERIAL.format(
            uri=f"./Clip/{name}/{name}.mxf", type="MXF", dur=dur, fps="29.97p", aspect="3:2",
            codec="X-OCN_H_C2_5K_3:2", umid=umid,
            xml=f"./Clip/{name}/{name}M01.xml", thumb=f"./Thmbnl/{name}T01.jpg"))
    mediapro.append(MEDIAPRO_TAIL)
    write(os.path.join(cine, "MEDIAPRO.xml"), "".join(mediapro))
    for empty in ("General", "Sub", "Wav"):
        os.makedirs(os.path.join(cine, empty), exist_ok=True)
    write(os.path.join(root, "PRIVATE", "DATABASE", "DATABASE.BIN"), random_bytes(4096))
    write(os.path.join(root, "SONY", "SONYCARD.IND"), b"")
    for ext in ("INP", "BNP", "INT"):
        write(os.path.join(root, "AVF_INFO", f"AVIN0001.{ext}"), random_bytes(512))
    return root


# ---------------------------------------------------------------- Sony mirrorless (photo + video)

def make_mixed(out, scale):
    label = "Untitled"
    root = os.path.join(out, "A7_MIXED")  # folder name; the volume label is "Untitled"
    m4 = os.path.join(root, "PRIVATE", "M4ROOT")
    media_id = "".join(RNG.choice("0123456789ABCDEF") for _ in range(32))
    mediapro = [MEDIAPRO_HEAD.format(iso=BASE_TIME.isoformat(), model="ILCE-7M4",
                                     media_id=media_id, media_kind="SDMemoryCard", label=label)]
    when = BASE_TIME
    # Photos: RAW+JPEG pairs and JPEG-only shots
    for i in range(1, 9):
        when += timedelta(seconds=RNG.randint(5, 90))
        jpg = os.path.join(root, "DCIM", "100MSDCF", f"DSC{i:05d}.JPG")
        make_jpeg(jpg, 120, 80, (0.55 + i * 0.05) % 1.0)
        set_mtime(jpg, when)
        if i <= 6:
            arw = os.path.join(root, "DCIM", "100MSDCF", f"DSC{i:05d}.ARW")
            write(arw, random_bytes(RNG.randint(200, 400) * 1024 * scale))
            set_mtime(arw, when)
    # Videos (XAVC S in MP4)
    for i in range(1, 5):
        name = f"C{i:04d}"
        dur = RNG.randint(150, 1200)
        umid = fake_umid()
        when += timedelta(seconds=dur / 25 + RNG.randint(20, 120))
        mp4 = os.path.join(m4, "CLIP", f"{name}.MP4")
        write(mp4, random_bytes(RNG.randint(128, 512) * 1024 * scale))
        xml = os.path.join(m4, "CLIP", f"{name}M01.XML")
        write(xml, M01_TEMPLATE.format(iso=when.isoformat(), umid=umid, dur=dur, last=dur - 1,
                                       codec="AVC_3840_2160_HP@L51", fps="25p", w=3840, h=2160,
                                       aspect="16:9", model="ILCE-7M4"))
        thumb = os.path.join(m4, "THMBNL", f"{name}T01.JPG")
        make_jpeg(thumb, 96, 54, (i * 0.17) % 1.0)
        for p in (mp4, xml, thumb):
            set_mtime(p, when)
        mediapro.append(MEDIAPRO_MATERIAL.format(
            uri=f"./CLIP/{name}.MP4", type="MP4", dur=dur, fps="25p", aspect="16:9",
            codec="AVC_3840_2160_HP@L51", umid=umid,
            xml=f"./CLIP/{name}M01.XML", thumb=f"./THMBNL/{name}T01.JPG"))
    mediapro.append(MEDIAPRO_TAIL)
    write(os.path.join(m4, "MEDIAPRO.XML"), "".join(mediapro))
    write(os.path.join(m4, "STATUS.BIN"), random_bytes(1024))
    # A proxy file the classifier does not know: must still be copied (to 其他/)
    write(os.path.join(m4, "SUB", "C0001S03.MP4"), random_bytes(48 * 1024 * scale))
    write(os.path.join(root, "AVF_INFO", "AVIN0001.INP"), random_bytes(512))
    return root


def main():
    here = os.path.dirname(os.path.abspath(__file__))
    ap = argparse.ArgumentParser()
    ap.add_argument("out", nargs="?", default=os.path.join(here, "cards"))
    ap.add_argument("--scale", type=int, default=1)
    args = ap.parse_args()
    out = os.path.abspath(args.out)
    marker = os.path.join(out, ".kaola-sample-cards")
    if os.path.exists(out):
        if not os.path.exists(marker):
            raise SystemExit(f"refusing to delete {out}: not created by this script")
        shutil.rmtree(out)
    os.makedirs(out)
    write(marker, b"")
    for make in (make_fx5, make_mixed):
        print(make(out, args.scale))


if __name__ == "__main__":
    main()
