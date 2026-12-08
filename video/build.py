"""Builds roofline-pitch.mp4 and roofline-technical.mp4 (two separate videos) from scripts.json.
Narration: audio/<scene>.mp3 (e.g. ElevenLabs) if present, else audio_tts/<scene>.wav (Windows SAPI).
Run: python -I build.py   (needs ffmpeg via ./.tools imageio-ffmpeg)"""
import json, os, subprocess, sys
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, ".tools"))
import imageio_ffmpeg
FF = imageio_ffmpeg.get_ffmpeg_exe()
PAD = 0.8  # seconds of silence after each scene

def run(cmd):
    r = subprocess.run(cmd, capture_output=True, text=True)
    if r.returncode: raise SystemExit(r.stderr[-1500:])

def audio_for(sid):
    for p in (f"audio/{sid}.mp3", f"audio/{sid}.wav", f"audio_tts/{sid}.wav"):
        if os.path.exists(os.path.join(HERE, p)): return os.path.join(HERE, p), p
    raise SystemExit(f"no audio for {sid}")

def build(key, outname, data):
    seg_dir = os.path.join(HERE, "segments", key); os.makedirs(seg_dir, exist_ok=True)
    segs = []
    for sc in data["scenes"]:
        a, used = audio_for(sc["id"])
        out = os.path.join(seg_dir, sc["id"] + ".mp4")
        run([FF, "-y", "-loop", "1", "-framerate", "30", "-i", os.path.join(HERE, "shots", sc["image"]), "-i", a,
             "-vf", "scale=1920:1080,format=yuv420p,fade=t=in:st=0:d=0.4", "-af", f"apad=pad_dur={PAD},aresample=44100",
             "-c:v", "libx264", "-preset", "medium", "-crf", "20", "-tune", "stillimage", "-c:a", "aac", "-b:a", "192k", "-ar", "44100", "-ac", "2",
             "-shortest", out])
        segs.append(out); print(sc["id"], "<-", used)
    lst = os.path.join(seg_dir, "list.txt")
    open(lst, "w").write("".join(f"file '{s.replace(chr(92), '/')}'\n" for s in segs))
    final = os.path.join(HERE, outname)
    run([FF, "-y", "-f", "concat", "-safe", "0", "-i", lst, "-c", "copy", "-movflags", "+faststart", final])
    print("->", final)

d = json.load(open(os.path.join(HERE, "scripts.json"), encoding="utf-8"))
build("pitch", "roofline-pitch.mp4", d["pitch"])
build("technical", "roofline-technical.mp4", d["technical"])
