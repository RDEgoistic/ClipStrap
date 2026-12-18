# ClipStrap

Shadow-buffer game clipper for Windows. Keeps the last N seconds of the screen encoded on disk,
and writes a clip the instant you press the hotkey. Built for Roblox: 60 fps, GPU encode, no overlay,
no launcher, no Electron. Two buffers run side by side, one with the mouse pointer burned in and one
without, so the key you press decides whether the clip has a cursor.

`dist\ClipStrap.exe` is the app (self contained, single file).

## Hotkeys

| key | action |
| --- | --- |
| `F8` | save the last N seconds **with** the mouse cursor |
| `F7` | save the last N seconds **without** the mouse cursor |
| `F9` | start / stop a normal recording (with cursor) |

All three are rebindable in Settings (click a hotkey box, press the keys). Duplicates are rejected,
and a key Windows already owns shows a warning instead of silently doing nothing. Every tray menu
entry does the same thing without the keys.

## How it stays cheap

```
Desktop Duplication API (GPU surface, no screen copy)
        |  ddagrab=output_idx..:draw_mouse=1:framerate=60      -> ring\             (F8)
        |  ddagrab=output_idx..:draw_mouse=0:framerate=60      -> ring-nocursor\    (F7)
        v
hwdownload + encoder (hardware NVENC / AMF / QSV, or x264 on one core)  ->  2s .mkv segments
        |                                                  (ring, oldest overwritten)
        v
hotkey  ->  concat demuxer  ->  -c copy  ->  mp4   (no re-encode, no frame buffer in RAM)
                                   |
                                   +->  optional watermark pass -> mp4
```

`ddagrab` paints the pointer into the captured frame at grab time, so a single pipeline can only
ever produce one of the two variants. Two independent pipelines, each with its own ring on disk, is
what makes both keys instant. Turn the no-cursor buffer off in Settings (it is on by default) and the
second pipeline stops, at the cost of `F7` refusing to save.

- The buffer lives on disk, not in memory: ~2s segments overwrite themselves, so RAM does not
  grow with clip length and a 60s buffer is only ~20 MB of disk. One segment is dropped/built per
  save, and saving is a stream copy, so it takes ~150ms even for a long clip.
- The corner image is stamped on save, never in the live pipeline. Overlaying it while capturing
  measured 28 cpu-seconds per 22s of 1366x768 60fps against 8 without it, so the buffers would
  have cost ~3x more CPU for a decoration. On save it is one extra hardware pass: ~1s for a 10s
  15fps clip, ~6.5s for 30s of 60fps. Uncheck it and saving is the plain copy again.
- Encoding runs on the GPU's dedicated encoder block (`h264_nvenc`, `h264_amf`, `h264_qsv`), so the
  game keeps its frames. On a machine with only an integrated one, x264 `ultrafast` pinned to a
  single thread is cheaper in memory (86 MB vs 123 MB per pipeline) at ~1 CPU-second per 10s and
  ~1.7x the bytes, so this build ships the CPU profile. Switch Encoder back to Auto in Settings on
  a dedicated GPU. The encoder is picked by actually encoding two seconds with each candidate at
  first launch and remembering the one that worked.
- No frame queue: `-filter_threads 1 -async_depth 1 -bf 0` keeps the encoder pipeline shallow, which
  is also what makes segment splices exact.
- Window mode (`Capture area: Roblox window only`) uses ffmpeg's `gfxcapture` (Windows Graphics
  Capture) to read the Roblox window's own surface. The clip has only Roblox even when other windows
  cover it, or when Roblox is borderless fullscreen and you alt-tab. This needs an ffmpeg with the
  `gfxcapture` filter (8.0+; 9.x checked). On an older ffmpeg it falls back to cropping the desktop
  to the Roblox window rectangle, where overlapping windows can show up.
- If the app dies, a kill-on-close job object takes ffmpeg with it. No orphan capture process.

Measured on the machine this was built on: 8 logical cores, Intel UHD, 1366x768, 60 fps, QSV,
20s samples of CPU time while a 1366x768 60fps test pattern played fullscreen:

| | private bytes | working set | CPU |
| --- | --- | --- | --- |
| ffmpeg, both buffers (2 pipelines) | 148 MB each | ~140 MB each | 152% of one core (19% of the 8) |
| ffmpeg, cursor buffer only | 146 MB | ~140 MB | 46% of one core (6% of the 8) |
| ClipStrap tray app | ~46 MB | 21-106 MB (OS trims it) | 0.5s over 60s |
| ring buffers on disk | - | - | ~2 MB per 46s of 60 fps, per buffer |

The pointer copy (`hwdownload`) is the expensive half of a pipeline, so the second buffer roughly
doubles it. On a machine where that matters, uncheck *Also keep a no-cursor buffer* and you are back
to one pipeline; `F7` then tells you the buffer is off instead of saving. Software `libx264` measured
~480 MB for a single pipeline, which is why hardware encode is the default and CPU is the last
fallback. Clip saving is a stream copy: no re-encode, ~150 ms, +0 MB sustained.

## Requirements

- Windows 10/11 x64.
- ffmpeg with `ddagrab` (5.0+) on PATH, or drop `ffmpeg.exe` next to `ClipStrap.exe`.
  Window-only mode needs an ffmpeg with `gfxcapture` (8.0+). `winget install Gyan.FFmpeg` is enough.
  The GPU encoder itself comes from the driver.

## Settings

Right click the tray icon -> Settings.

- **Clip length** - 5 to 600 seconds of gameplay kept. The key press saves exactly that much.
- **Frame rate** - 15, 30 or 60 fps. 15 is the floor: half the frames, mostly half the encode
  and ring cost. 30 is the sane middle, 60 the default.
- **Quality** - Small files (QP 30), Balanced (25), High (20), Ultra (16). Hardware encoders are
  fast enough that even Ultra costs almost nothing; it only makes the ring bigger on disk.
- **Encoder** - leave on Auto. It falls back to CPU x264 if no hardware encoder answers, and Test
  encoder prints the one that actually works.
- **Capture area** - full display, or the Roblox window only.
- **Hotkeys** - save with cursor, save without cursor, start/stop recording.
- **Buffers** - also keep a no-cursor buffer (2 pipelines) or not (1 pipeline).
- **Audio source** - ffmpeg dshow devices. For game sound, enable *Stereo Mix* in Windows sound
  settings (or install VB-Cable) and pick it here; your mic shows up under its own name. Clips are
  video only until you pick a device.
- **Play a sound when a clip is saved** - a short ascending two note chime, generated into the exe;
  drop your own `notify.wav` in `%APPDATA%\ClipStrap` to replace it.
- **Watermark on saved clips** - stamps `asta.png` (or a picked png/jpg/bmp/webp, `CHANGE`) into
  every clip and recording. On by default.
- **PLACE** - throws the image over the live screen at the size it is stamped: drag it to move it,
  drag a corner to resize, arrows nudge, `+`/`-` grow or shrink, Enter saves, Esc cancels. Stored as
  a box in frame pixels (`WatermarkX/Y/W/H`); until you place one it sits bottom left at 34% of the
  frame width. `RESET` puts the default image back and clears the box. Window capture measures the
  frame from the game window's top left, so PLACE puts itself on that window.
- **Clips folder** - defaults to `Videos\ClipStrap`.

## Build

```powershell
.\build.ps1            # -> dist\ClipStrap.exe
.\build.ps1 -SkipPublish  # build only
```

`ClipStrap.exe --selftest <logfile>` runs the whole pipeline headless: probes encoders, starts both
buffers, waits 14s, saves a 6s clip from each ring and writes a report. That is how the numbers
above were checked. `ClipStrap.exe --settings` opens the settings window on its own.

## Files it writes

- `%APPDATA%\ClipStrap\config.json` - settings and the resolved encoder.
- `%APPDATA%\ClipStrap\ring\` - rolling segments with the cursor (wiped on start/exit).
- `%APPDATA%\ClipStrap\ring-nocursor\` - rolling segments without it.
- `%APPDATA%\ClipStrap\asta.png` - the watermark image, unpacked from the exe on first run.
- `%APPDATA%\ClipStrap\notify.wav` - the save chime, same deal. Delete either file to get the
  packaged one back, or overwrite it with your own.
- `%APPDATA%\ClipStrap\clipstrap.log` - hotkey, start/clip/failure lines.
- `%USERPROFILE%\Videos\ClipStrap\` - finished clips and recordings.

## Notes

- The settings window and the tray menu are drawn by the app: black ground, red accent, no
  native title bar. Drag it by the header, `Esc` cancels, `Enter` saves.
- `*.part.mp4` in the clips folder is a clip that was being written when the app was killed; they
  are deleted on the next launch.
- Roblox in *exclusive* fullscreen cannot be captured by Desktop Duplication; use borderless or
  windowed fullscreen (Roblox's default).
- HDR monitors fall back to 8-bit capture.
- Multi monitor: pick the display in Settings; window mode follows the window across displays.
