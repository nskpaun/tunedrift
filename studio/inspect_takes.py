"""Read-only tempo, repetition and ending-level comparisons for Studio recordings."""
import argparse
import json
from pathlib import Path
import subprocess

import numpy as np


def pulse(audio, target):
    # Spectral flux, sampled every 5 ms. Report both primary and near-target pulse.
    frames = np.lib.stride_tricks.sliding_window_view(audio, 1024)[::120]
    bins = np.abs(np.fft.rfft(frames * np.hanning(1024), axis=1))
    onset = np.maximum(np.diff(np.log1p(10 * bins), axis=0), 0).sum(axis=1)
    onset -= np.mean(onset)
    power = abs(np.fft.rfft(onset, len(onset) * 2)) ** 2
    ac = np.fft.irfft(power)[:1300]
    periods = np.arange(50, 301)
    scores = ac[periods] + 0.5 * ac[2 * periods] + 0.2 * ac[3 * periods]
    print(f"Pulse estimate {12000 / periods[scores.argmax()]:.1f} BPM")
    if target:
        near = abs(12000 / periods - target) < target * 0.045
        if near.any():
            tempo = 12000 / periods[near][scores[near].argmax()]
            print(f"Near target {target} BPM, strongest pulse {tempo:.1f} BPM")


def repetition(audio):
    # Compare normalized spectra to passages outside the current window.
    frames = np.lib.stride_tricks.sliding_window_view(audio, 8192)[::1200]
    window = np.hanning(8192)
    bins = np.unique(np.rint(np.geomspace(25, 1500, 96)).astype(int))
    spectrum = np.vstack([
        np.add.reduceat(abs(np.fft.rfft(frames[i:i+180] * window))[:, :1510], bins, axis=1)
        for i in range(0, len(frames), 180)
    ])
    features = np.log1p(spectrum)
    features -= features.mean(axis=1, keepdims=True)
    features -= features.mean(axis=0, keepdims=True)
    for seconds in (4, 8, 12):
        length = seconds * 20
        if len(features) < length * 2 + 40:
            continue
        chunks = np.lib.stride_tricks.sliding_window_view(features, length, axis=0)[::2]
        flat = chunks.reshape(len(chunks), -1).copy()
        flat /= np.linalg.norm(flat, axis=1, keepdims=True) + 1e-10
        scores = flat[::10] @ flat.T
        gap = abs(np.arange(len(scores))[:, None] * 10 - np.arange(len(flat))[None, :])
        scores[gap < length // 2 + 20] = -np.inf
        best = scores.max(axis=1)
        median, upper = np.percentile(best[np.isfinite(best)], [50, 90])
        print(f"{seconds}s repetition, median {median:.3f}, 90th percentile {upper:.3f}")


def levels(stereo):
    blocks = stereo[:len(stereo) // 6000 * 6000].reshape(-1, 6000, 2)
    power = (blocks ** 2).mean(axis=(1, 2))
    spectrum = np.fft.rfft(blocks * np.hanning(6000)[None, :, None], axis=1) / 6000
    highs = (abs(spectrum[:, 750:]) ** 2).sum(axis=1).mean(axis=1) * 2 / 0.375
    for label, part in (("Body", slice(32, -120)), ("Last 30s", slice(-120, None)),
                        ("Last 10s", slice(-40, None))):
        if len(power[part]):
            values = np.array([np.median(power[part]), power[part].max(),
                               np.median(highs[part]), highs[part].max()])
            print(label, "RMS then 3–12 kHz (median, peak dB)", np.round(10*np.log10(values + 1e-12), 1))


def inspect(path):
    print(path.name)
    data = subprocess.check_output(["ffmpeg", "-nostdin", "-v", "error", "-i", path,
                                    "-vn", "-ar", "24000", "-ac", "2", "-f", "f32le", "-"])
    stereo = np.frombuffer(data, dtype="<f4").reshape(-1, 2)
    if len(stereo) < 24000 * 10:
        raise ValueError("Expected a Studio recording at least ten seconds long")
    settings = path.with_suffix(".json")
    target = json.loads(settings.read_text()).get("bpm") if settings.exists() else None
    mono = stereo.mean(axis=1)
    pulse(mono, target)
    repetition(mono)
    levels(stereo)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("files", type=Path, nargs="+")
    for recording in parser.parse_args().files:
        inspect(recording)
