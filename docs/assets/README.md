# Recording the demo GIF

Target: `docs/assets/demo.gif`, ~10 s, 820 px wide, keyboard only, no mouse cursor visible.
Once it exists, uncomment the demo block at the top of the root `README.md`.

## Script

1. Start with a clean database: `XDG_DATA_HOME=$(mktemp -d) cargo run -p ray-task --release`
2. Create 3–4 realistic tasks first (e.g. "Renew passport", "Review PR #42", "Buy coffee"), then start recording.
3. `Ctrl+N` → type `Write release notes` → `Enter`
4. `Ctrl+D` → `A` (tomorrow)
5. `Ctrl+T` → type `work` → `Enter`
6. `↑` to another task → `Ctrl+Enter` (complete it)
7. `Ctrl+2` (Upcoming) → `Ctrl+1` (Today)
8. Stop recording.

## Record and convert (Fedora, GNOME Wayland)

- Record: `Ctrl+Shift+Alt+R` (GNOME screencast) or the screenshot UI's video mode; it saves a `.webm` in `~/Videos/Screencasts`.
- Convert:
  ```bash
  sudo dnf install ffmpeg gifski
  mkdir -p /tmp/frames
  ffmpeg -i ~/Videos/Screencasts/<file>.webm -vf "fps=20,scale=820:-1" /tmp/frames/f%04d.png
  gifski --fps 20 --width 820 --quality 90 -o docs/assets/demo.gif /tmp/frames/f*.png
  ```
- Keep it under 5 MB (GitHub renders larger GIFs slowly). Lower `--quality` or `fps` if needed.

## App icon

Edit [icon.svg](icon.svg). The window, desktop shortcuts, README and Windows
installer use pre-rendered assets. To regenerate them from the repository root
with Inkscape, ImageMagick 7 and Python 3, run the following in Bash.

```bash
inkscape docs/assets/icon.svg -w 2048 -o docs/assets/icon.png
for n in 16 32 48 64 128 256 512; do
  magick docs/assets/icon.png -resize "${n}x${n}" -strip -depth 8 \
    "PNG32:crates/app-slint/assets/icon/ray-task-$n.png"
done

# Package the exact PNGs in the ICO container. A size byte of 0 means 256 px.
python3 - <<'PY'
from pathlib import Path
from struct import pack

app = Path('crates/app-slint')
sizes = [16, 32, 48, 64, 128, 256]
directory = pack('<HHH', 0, 1, len(sizes))
offset = 6 + 16 * len(sizes)
payload = b''
for n in sizes:
    png = (app / f'assets/icon/ray-task-{n}.png').read_bytes()
    directory += pack('<BBBBHHII', n % 256, n % 256, 0, 0, 1, 32, len(png), offset + len(payload))
    payload += png
(app / 'wix/Product.ico').write_bytes(directory + payload)
PY
```

## Social preview

`social-preview.png` is rendered from [social-preview.html](social-preview.html).
From the repository root, run the following with Chrome or Chromium.

```bash
google-chrome --headless --force-color-profile=srgb --window-size=1280,640 \
  --screenshot="$PWD/docs/assets/social-preview.png" "file://$PWD/docs/assets/social-preview.html"
```

Upload the PNG in GitHub Settings → General → Social preview.
