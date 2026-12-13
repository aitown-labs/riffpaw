"""Stage an arm. Supply a new folder, fixtures folder and optional local RiffPaw install."""
import argparse
import shutil
from pathlib import Path

parser = argparse.ArgumentParser()
parser.add_argument('folder', type=Path)
parser.add_argument('fixtures', type=Path)
parser.add_argument('--release', type=Path)
args = parser.parse_args()
root = args.folder
root.mkdir(mode=0o700)
for child in ('out', 'work', 'input', 'bin'):
    (root / child).mkdir()
for name in ('podcast.wav', 'hum.wav', 'interview.mp4', 'interview.srt', 'long.mp4'):
    target = root / 'input' / name
    shutil.copyfile(args.fixtures / name, target)
    target.chmod(0o400)
tools = ['ffmpeg', 'ffprobe']
if args.release:
    tools.append('riffpaw')
    for name in ('bin', 'docs', 'examples', 'README.md', 'QUICKSTART.md', 'CHANGELOG.md'):
        source = args.release / name
        (shutil.copytree if source.is_dir() else shutil.copyfile)(source, root / 'release' / name)
for name in tools:
    target = root / 'bin' / name
    shutil.copyfile(Path(__file__).with_name('meter.py'), target)
    target.chmod(0o500)
(root / 'calls.ndjson').touch()
