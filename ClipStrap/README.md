# ClipStrap

Shadow-buffer game clipper for Windows. It keeps the last N seconds of the screen encoded on disk and saves a clip the moment you press the hotkey. Built for Roblox: 60 fps, GPU encode, no overlay, no Electron.

Two buffers run side by side, one with the mouse pointer burned in and one without, so the key you press decides whether the clip has a cursor.

## Versions

| folder | language | status |
| --- | --- | --- |
| `ClipStrapV3` | C# (.NET 8, WinForms) | stable |
| `ClipStrapV4` | Rust (Win32, no GUI framework) | port of V3 |

Both versions have the same features:

- **Hotkeys** - save with cursor, save without cursor, start/stop recording. All rebindable in Settings.
- **Capture area** - full display, or Roblox window only. If window mode is selected and no Roblox window is open, the app shows `Roblox Not Found` and starts when the window appears.
- **Encoders** - hardware NVENC / AMF / QSV, fallback to x264 on one thread. Auto-detected at first launch.
- **Ring buffers on disk** - low RAM use, fast stream-copy clip save.
- **Watermark** - custom image, placed and resized in the app.
- **Audio source** - any ffmpeg dshow device.
- **Dark custom-drawn settings window and tray menu.**
- Config, watermark and sound live in `%APPDATA%\ClipStrap`, so settings carry over between V3 and V4.

## Requirements

- Windows 10/11 x64.
- ffmpeg 5.0+ with `ddagrab` on PATH, or `ffmpeg.exe` next to `ClipStrap.exe`. `winget install Gyan.FFmpeg` is enough.
- To build V3: .NET 8 SDK.
- To build V4: Rust toolchain (`cargo`).

## Build

V3:

```powershell
cd ClipStrapV3
.\build.ps1                # -> dist\ClipStrap.exe
.\build.ps1 -SkipPublish   # build only
```

V4:

```powershell
cd ClipStrapV4
.\build.ps1                # -> dist\ClipStrap.exe
# or: cargo build --release
```

## Run a self test

```powershell
ClipStrap.exe --selftest <logfile>
ClipStrap.exe --settings
```

`--selftest` probes encoders, starts the buffers, saves a clip, and writes a report. `--settings` opens the settings window alone.

## Push this folder to GitHub

The folder is already a git repository with one commit. To publish it:

```bash
cd ClipStrap
git remote add origin https://github.com/<your-username>/ClipStrap.git
git push -u origin main
```

Create an empty repository named `ClipStrap` on GitHub first (no README, no .gitignore, no license).

You can also use **Import repository** on GitHub, but that needs a hosted git URL. For a local folder, `git push` is the direct way.

## Files the app writes

- `%APPDATA%\ClipStrap\config.json` - settings and the resolved encoder.
- `%APPDATA%\ClipStrap\ring\` - rolling segments with cursor.
- `%APPDATA%\ClipStrap\ring-nocursor\` - rolling segments without cursor.
- `%APPDATA%\ClipStrap\asta.png` - watermark image, unpacked on first run.
- `%APPDATA%\ClipStrap\notify.wav` - save chime, unpacked on first run.
- `%APPDATA%\ClipStrap\clipstrap.log` - log.
- `%USERPROFILE%\Videos\ClipStrap\` - finished clips.

See `ClipStrapV3/README.md` for full feature and settings details.
