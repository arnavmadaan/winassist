"""Add silence around a WAV: pad.py in.wav out.wav [lead seconds] [tail seconds]"""
import sys, wave
src, dst = sys.argv[1:3]
lead, tail = [float(x) for x in (sys.argv[3:] + ["1", "4"][len(sys.argv) - 3:])]
r = wave.open(src)
size = r.getnchannels() * r.getsampwidth()
quiet = lambda s: bytes(int(r.getframerate() * s) * size)
w = wave.open(dst, "wb")
w.setnchannels(r.getnchannels()); w.setsampwidth(r.getsampwidth()); w.setframerate(r.getframerate())
w.writeframes(quiet(lead) + r.readframes(r.getnframes()) + quiet(tail))
w.close()
