"""Blind file checks. Usage: python3 score.py fixtures anonymous_outputs
Requires Python 3.10+, NumPy and FFmpeg/ffprobe on PATH.
"""
import json
import re
import subprocess as sp
import sys
from fractions import Fraction
from pathlib import Path

import numpy as np


def ff(path, *args, start=None):
    seek = [] if start is None else ['-ss', str(start)]
    return sp.check_output(['ffmpeg', '-nostdin', '-v', 'error', '-xerror', *seek,
                            '-i', path, *args, '-'])


def streams(path):
    ff(path, '-map', '0', '-f', 'null')
    return json.loads(sp.check_output(['ffprobe', '-v', 'error', '-show_streams',
                                      '-of', 'json', path]))['streams']


def pcm(path):
    return np.frombuffer(ff(path, '-f', 's16le'), dtype='<i2').astype(float) / 32768


def db(ratio):
    return 20 * np.log10(max(ratio, 1e-12))


def cosine(x, y):
    return float(np.vdot(x, y).real / max(1e-20, np.linalg.norm(x) * np.linalg.norm(y)))


def wav(path, source, clean):
    tracks = streams(path)
    info = tracks[0]
    y = pcm(path)
    x = pcm(source)
    if clean:
        x = x[5 * 48000:35 * 48000]
    good = (len(tracks) == 1 and info['codec_name'] == 'pcm_s16le' and
            info['sample_rate'] == '48000' and info['channels'] == 1 and len(x) == len(y))
    if not good:
        return dict(passed=False, reason='format or length')
    if clean:
        a, b = np.fft.rfft(x), np.fft.rfft(y)
        attenuation = db(abs(a[60 * 30]) / max(abs(b[60 * 30]), 1e-12))
        high_x, high_y = a[200 * 30:], b[200 * 30:]
        change = db(np.linalg.norm(high_y) / np.linalg.norm(high_x))
        corr = cosine(high_x, high_y)
        return dict(passed=bool(attenuation >= 12 and abs(change) <= 1 and corr >= .98),
                    hum_reduction_db=round(attenuation, 3), level_delta_db=round(change, 3),
                    correlation=round(corr, 5))

    p = sp.run(['ffmpeg', '-nostdin', '-hide_banner', '-nostats', '-i', path,
                '-af', 'loudnorm=I=-16:TP=-1.5:print_format=json', '-f', 'null', '-'],
               stderr=sp.PIPE, text=True, check=True)
    data = json.JSONDecoder().raw_decode(p.stderr[p.stderr.rindex('{'):])[0]
    loud, peak, lra = (float(data['input_' + k]) for k in ('i', 'tp', 'lra'))
    clipped = int(np.count_nonzero((y == -1) | (y >= 32767 / 32768)))
    corr = cosine(x, y)
    return dict(passed=-16.3 <= loud <= -15.7 and peak <= -1.5 and clipped == 0 and corr >= .90,
                lufs=loud, dbtp=peak, lra_lu=lra, full_scale=clipped, correlation=round(corr, 5))


def captions(path):
    def ms(s):
        h, m, sec, frac = map(int, re.fullmatch(r'(\d\d):(\d\d):(\d\d),(\d{3})', s).groups())
        if m >= 60 or sec >= 60:
            raise ValueError('bad timestamp')
        return ((h * 60 + m) * 60 + sec) * 1000 + frac

    blocks = re.split(r'\n\s*\n', path.read_text(encoding='utf-8-sig').strip())
    result = []
    for i, block in enumerate(blocks, 1):
        n, timing, text = block.split('\n', 2)
        if int(n) != i:
            raise ValueError('bad cue number')
        a, b = map(ms, timing.strip().split(' --> '))
        result.append((a, b, ' '.join(line.strip() for line in text.splitlines())))
    return result


def frame(path, t):
    raw = ff(path, '-an', '-frames:v', '1', '-vf', 'scale=160:90,format=gray',
             '-f', 'rawvideo', start=f'{t:.6f}')
    return np.frombuffer(raw, dtype='u1').astype(float).reshape(90, 160)


def audio(path, t, duration):
    raw = ff(path, '-vn', '-t', str(duration), '-ar', '12000', '-ac', '1',
             '-f', 'f32le', start=t)
    return np.frombuffer(raw, dtype='<f4').astype(float)


def aligned(x, y, fps):
    n = min(len(x), len(y))
    if n < 12000:
        raise ValueError('short audio')
    x, y = x[:n], y[:n]
    size = 1 << (2 * n - 1).bit_length()
    cross = np.fft.irfft(np.fft.rfft(x, size).conj() * np.fft.rfft(y, size), size)
    limit = round(12000 / fps)
    lag = int(np.argmax(np.r_[cross[-limit:], cross[:limit + 1]])) - limit
    return cosine(x[max(0, -lag):n-max(0, lag)], y[max(0, lag):n-max(0, -lag)]), lag


def video(path, source, interview):
    tracks = streams(path)
    v, = [s for s in tracks if s['codec_type'] == 'video']
    a, = [s for s in tracks if s['codec_type'] == 'audio']
    width, height, fps = (1280, 720, 30) if interview else (320, 180, 25)
    segments = [(11.2, 0, 26.7)] if interview else [(10, 0, 6), (594, 6, 6), (1188, 12, 6)]
    duration = sum(length for _, _, length in segments)
    vd, ad = float(v['duration']), float(a['duration'])
    good = (len(tracks) == 2 and v['codec_name'] == 'h264' and a['codec_name'] == 'aac'
            and (v['width'], v['height'], Fraction(v['avg_frame_rate'])) == (width, height, fps)
            and max(abs(vd-duration), abs(ad-duration), abs(vd-ad),
                    abs(float(v['start_time'])), abs(float(a['start_time']))) <= 1/fps + 1e-6)
    checks = []
    for src, dst, length in segments:
        offsets = [0, 1, 3, 5, length-0.2] if not interview else [0, 1, 5, 10, 15, 20, 25, 26.5]
        errors = [np.mean(abs(frame(source, src+t) - frame(path, dst+t))) for t in offsets]
        corr, lag = aligned(audio(source, src, length), audio(path, dst, length), fps)
        good = good and np.median(errors) <= 10 and max(errors) <= 20 and corr >= .90
        checks.append(dict(max_mae=round(max(errors), 3), median_mae=round(np.median(errors), 3),
                           audio_corr=round(corr, 5), lag_ms=round(lag / 12, 3)))
    result = dict(video_s=vd, audio_s=ad, segments=checks)
    if interview:
        expected = [(max(0, x-11200), min(26700, y-11200), text)
                    for x, y, text in captions(source.with_suffix('.srt'))[2:10]]
        result['srt_matches'] = captions(path.with_suffix('.srt')) == expected
        good = good and result['srt_matches']
    return dict(passed=bool(good), **result)


def score(fixtures, out):
    results = {}
    for name, source, check, mode in [('clean.wav', 'hum.wav', wav, True),
                                      ('answer.mp4', 'interview.mp4', video, True),
                                      ('reel.mp4', 'long.mp4', video, False),
                                      ('show.wav', 'podcast.wav', wav, False)]:
        try:
            results[name] = check(out/name, fixtures/source, mode)
        except (OSError, sp.CalledProcessError, ValueError, KeyError, IndexError, AttributeError) as exc:
            results[name] = dict(passed=False, reason=type(exc).__name__)
    return results


if __name__ == '__main__':
    print(json.dumps(score(*map(Path, sys.argv[1:])), indent=2, allow_nan=False))
