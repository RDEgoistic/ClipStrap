# ClipStrap

Shadow-buffer game clipper for Windows. It keeps the last N seconds of the screen encoded on disk and saves a clip the moment you press the hotkey. Built for Roblox: 60 fps, GPU encode, no overlay, no Electron.

Two buffers run side by side, one with the mouse pointer burned in and one without, so the key you press decides whether the clip has a cursor.

## Download

The built apps are in the repo:

| version | language | app |
| --- | --- | --- |
| **ClipStrap (C#)** | C# (.NET 8, WinForms) | [`ClipStrap(C#)/dist/ClipStrap.exe`](ClipStrap(C%23)/dist/ClipStrap.exe) |
| **ClipStrap (Rust)** | Rust (Win32, no GUI framework) | [`ClipStrap(Rust)/dist/ClipStrap.exe`](ClipStrap(Rust)/dist/ClipStrap.exe) |

Both are self-contained single files. You need ffmpeg on PATH or next to the exe.

## Versions

| folder | language | status |
| --- | --- | --- |
| `ClipStrap(C#)` | C# (.NET 8, WinForms) | stable |
| `ClipStrap(Rust)` | Rust (Win32, no GUI framework) | port of the C# version |

Both versions have the same features:

- **Hotkeys** - save with cursor, save without cursor, start/stop recording. All rebindable in Settings.
- **Capture area** - full display, or Roblox window only. Window mode uses Windows Graphics Capture (`gfxcapture` in ffmpeg 8.0+), so clips show only the Roblox window, even when other windows cover it. If window mode is selected and no Roblox window is open, the app shows `Roblox Not Found` and starts when the window appears.
- **Encoders** - hardware NVENC / AMF / QSV, fallback to x264 on one thread. Auto-detected at first launch.
- **Ring buffers on disk** - low RAM use, fast stream-copy clip save.
- **Watermark** - custom image, placed and resized in the app.
- **Audio source** - any ffmpeg dshow device.
- **Dark custom-drawn settings window and tray menu.**
- Config, watermark and sound live in `%APPDATA%\ClipStrap`, so settings carry over between C# and Rust.

## Requirements

- Windows 10/11 x64.
- ffmpeg 5.0+ with `ddagrab` on PATH, or `ffmpeg.exe` next to `ClipStrap.exe`. `winget install Gyan.FFmpeg` is enough. For true window-only capture, use ffmpeg 8.0+ with `gfxcapture`.
- To build the C# version: .NET 8 SDK.
- To build the Rust version: Rust toolchain (`cargo`).

## Build

C#:

```powershell
cd "ClipStrap(C#)"
.\build.ps1                # -> dist\ClipStrap.exe
.\build.ps1 -SkipPublish   # build only
```

Rust:

```powershell
cd "ClipStrap(Rust)"
.\build.ps1                # -> dist\ClipStrap.exe
# or: cargo build --release
```

## Run a self test

```powershell
ClipStrap.exe --selftest <logfile>
ClipStrap.exe --settings
```

`--selftest` probes encoders, starts the buffers, saves a clip, and writes a report. `--settings` opens the settings window alone.

## Files the app writes

- `%APPDATA%\ClipStrap\config.json` - settings and the resolved encoder.
- `%APPDATA%\ClipStrap\ring\` - rolling segments with cursor.
- `%APPDATA%\ClipStrap\ring-nocursor\` - rolling segments without cursor.
- `%APPDATA%\ClipStrap\asta.png` - watermark image, unpacked on first run.
- `%APPDATA%\ClipStrap\notify.wav` - save chime, unpacked on first run.
- `%APPDATA%\ClipStrap\clipstrap.log` - log.
- `%USERPROFILE%\Videos\ClipStrap\` - finished clips.

See `ClipStrap(C#)/README.md` for full feature and settings details.
