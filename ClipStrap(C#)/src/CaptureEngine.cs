using System.Diagnostics;
using System.Drawing;
using System.Text;
using System.Windows.Forms;

namespace ClipStrap;

internal readonly record struct CaptureRegion(int X, int Y, int Width, int Height, int OutputIndex, bool FromWindow = false, long Hwnd = 0)
{
    public override string ToString() => $"output {OutputIndex} {Width}x{Height}+{X}+{Y}{(FromWindow ? " (window)" : "")}";
}

internal static class CaptureTarget
{
    static readonly string[] PlayerProcesses = { "RobloxPlayerBeta", "RobloxPlayer", "Roblox", "Windows10Universal" };
    static readonly string[] HostProcesses = { "ApplicationFrameHost" };

    /// <summary>
    /// Largest visible window of the Roblox player. Picking the biggest window instead of
    /// MainWindowHandle keeps a stray helper window or console from stealing the capture.
    /// </summary>
    public static IntPtr FindRobloxWindow()
    {
        var pids = new HashSet<uint>();
        foreach (var name in PlayerProcesses) Collect(pids, name);

        if (pids.Count > 0)
        {
            var hwnd = Native.FindLargestWindow(pids, 320, 200);
            if (hwnd != IntPtr.Zero) return hwnd;
        }

        // Store build lives inside the UWP frame host, and helper processes can own the real
        // game window. Match those by window class/title as well as by process name.
        var hostPids = new HashSet<uint>();
        foreach (var name in HostProcesses) Collect(hostPids, name);

        return Native.FindLargestWindow(hwnd =>
        {
            Native.GetWindowThreadProcessId(hwnd, out var pid);
            if (pids.Contains(pid)) return true;

            var cls = Native.ClassName(hwnd);
            var title = Native.WindowTitle(hwnd);
            bool robloxTitle = title.Contains("Roblox", StringComparison.OrdinalIgnoreCase);

            if (hostPids.Contains(pid) && robloxTitle) return true;
            if (robloxTitle && (cls.Contains("Roblox", StringComparison.OrdinalIgnoreCase)
                                || ProcessName(pid).Contains("Roblox", StringComparison.OrdinalIgnoreCase))) return true;
            if (cls.Equals("WINDOWSCLIENT", StringComparison.OrdinalIgnoreCase) && robloxTitle) return true;
            return false;
        }, 320, 200);
    }

    static string ProcessName(uint pid)
    {
        try
        {
            using var p = Process.GetProcessById((int)pid);
            return p.ProcessName;
        }
        catch
        {
            return string.Empty;
        }
    }

    static void Collect(HashSet<uint> pids, string processName)
    {
        try
        {
            foreach (var p in Process.GetProcessesByName(processName))
            {
                try { pids.Add((uint)p.Id); }
                catch { }
                finally { p.Dispose(); }
            }
        }
        catch
        {
        }
    }

    public static CaptureRegion Resolve(AppConfig cfg, out string note)
    {
        note = string.Empty;
        var screens = Screen.AllScreens;
        if (screens.Length == 0) return new CaptureRegion(0, 0, 1280, 720, 0);

        int index = Math.Clamp(cfg.DisplayIndex, 0, screens.Length - 1);

        if (cfg.CaptureMode == "window")
        {
            var hwnd = FindRobloxWindow();
            if (hwnd == IntPtr.Zero)
            {
                note = "Roblox Not Found";
            }
            else if (Native.GetVisibleBounds(hwnd, out var rect))
            {
                var center = new Point((rect.Left + rect.Right) / 2, (rect.Top + rect.Bottom) / 2);
                var screen = Screen.FromPoint(center);
                int screenIndex = Array.IndexOf(screens, screen);
                if (screenIndex >= 0) index = screenIndex;

                int x = rect.Left - screen.Bounds.Left;
                int y = rect.Top - screen.Bounds.Top;
                int w = rect.Right - rect.Left;
                int h = rect.Bottom - rect.Top;
                x = Math.Clamp(x, 0, Math.Max(0, screen.Bounds.Width - 64));
                y = Math.Clamp(y, 0, Math.Max(0, screen.Bounds.Height - 64));
                w = Math.Min(w, screen.Bounds.Width - x);
                h = Math.Min(h, screen.Bounds.Height - y);

                if (w >= 160 && h >= 120)
                {
                    return new CaptureRegion(x & ~1, y & ~1, w & ~1, h & ~1, index, true, hwnd.ToInt64());
                }
                note = "Roblox window too small";
            }
        }

        var full = screens[index].Bounds;
        return new CaptureRegion(0, 0, full.Width & ~1, full.Height & ~1, index, false);
    }
}

internal sealed class CaptureEngine : IDisposable
{
    public const int RingSegmentSeconds = 2;
    public const int RecordSegmentSeconds = 6;

    readonly object _gate = new();
    readonly AppConfig _cfg;
    readonly string _ffmpeg;
    readonly Action<string> _log;
    readonly StringBuilder _stderr = new();
    readonly Native.ChildJob _job = new();

    Process? _proc;
    CaptureRegion _region;
    bool _useDesktopDuplication = true;
    bool _useGfxCapture;
    bool _recordingProcess;
    bool _targetMissing;
    readonly bool _drawCursor;

    public string RingDir { get; }
    public string RecordDir { get; }
    public string LastError { get; private set; } = string.Empty;
    public EncoderProfile Profile { get; private set; } = new("h264_qsv", true);
    public CaptureRegion ActiveRegion { get { lock (_gate) return _region; } }

    public bool Running
    {
        get
        {
            lock (_gate)
            {
                try { return _proc is { HasExited: false }; } catch { return false; }
            }
        }
    }

    public bool IsRecording { get { lock (_gate) return _recordingProcess && RunningCore(); } }
    public bool TargetMissing { get { lock (_gate) return _targetMissing; } }

    bool RunningCore()
    {
        try { return _proc is { HasExited: false }; } catch { return false; }
    }

    public CaptureEngine(AppConfig cfg, string ffmpeg, bool drawCursor, string ringFolder, string recordFolder, Action<string> log)
    {
        _cfg = cfg;
        _ffmpeg = ffmpeg;
        _drawCursor = drawCursor;
        _log = log;
        RingDir = Path.Combine(AppPaths.Data, ringFolder);
        RecordDir = Path.Combine(AppPaths.Data, recordFolder);
        AppPaths.EnsureData();
        Directory.CreateDirectory(RingDir);
        Directory.CreateDirectory(RecordDir);
    }

    public EncoderProfile EnsureProfile()
    {
        if (!string.IsNullOrWhiteSpace(_cfg.EncoderProfile))
        {
            Profile = EncoderProfile.Parse(_cfg.EncoderProfile);
            return Profile;
        }

        Profile = Ffmpeg.Probe(_ffmpeg, _cfg.Encoder, _cfg.Quality, out var probeLog);
        _log("encoder probe: " + probeLog.Replace("\r", string.Empty));
        _cfg.EncoderProfile = Profile.ToString();
        _cfg.Save();
        return Profile;
    }

    public void ResetProfile()
    {
        _cfg.EncoderProfile = string.Empty;
        _cfg.Save();
    }

    public bool StartBuffer(out string error)
    {
        EnsureProfile();
        _useDesktopDuplication = Ffmpeg.HasDesktopDuplication(_ffmpeg);
        _useGfxCapture = _useDesktopDuplication && Ffmpeg.HasGfxCapture(_ffmpeg);

        lock (_gate)
        {
            StopLocked();
            ResetRing();
            _region = CaptureTarget.Resolve(_cfg, out var note);
            if (note.Length > 0) _log(note);
            _recordingProcess = false;
            error = string.Empty;
            if (_cfg.CaptureMode == "window" && !_region.FromWindow)
            {
                // Window mode must never fall back to the whole display.
                _targetMissing = true;
                error = note.StartsWith("Roblox Not Found", StringComparison.Ordinal) ? "Roblox Not Found" : note;
                LastError = error;
                _log(error);
                return false;
            }
            _targetMissing = false;
            if (!Spawn(BuildArgs(RingDir, recording: false), out error))
            {
                LastError = error;
                _log("buffer start failed: " + error + " :: " + TailText());
                return false;
            }
            string backend = _useGfxCapture && _region.FromWindow ? "gfxcapture" : (_useDesktopDuplication ? "ddagrab" : "gdigrab");
            _log($"buffer running: {Profile} {_region} at {_cfg.Fps} fps using {backend}, cursor {(_drawCursor ? "on" : "off")}");
            return true;
        }
    }

    public bool StartRecording(out string error)
    {
        EnsureProfile();
        _useDesktopDuplication = Ffmpeg.HasDesktopDuplication(_ffmpeg);
        _useGfxCapture = _useDesktopDuplication && Ffmpeg.HasGfxCapture(_ffmpeg);

        lock (_gate)
        {
            StopLocked();
            ResetDirectory(RecordDir);
            _region = CaptureTarget.Resolve(_cfg, out var note);
            if (note.Length > 0) _log(note);
            _recordingProcess = true;
            error = string.Empty;
            if (_cfg.CaptureMode == "window" && !_region.FromWindow)
            {
                _recordingProcess = false;
                _targetMissing = true;
                error = note.StartsWith("Roblox Not Found", StringComparison.Ordinal) ? "Roblox Not Found" : note;
                LastError = error;
                _log(error);
                return false;
            }
            _targetMissing = false;
            if (!Spawn(BuildArgs(RecordDir, recording: true), out error))
            {
                LastError = error;
                _recordingProcess = false;
                _log("record start failed: " + error + " :: " + TailText());
                return false;
            }
            _log("recording started: " + _region);
            return true;
        }
    }

    public string? StopRecording()
    {
        lock (_gate)
        {
            StopLocked();
            _recordingProcess = false;
        }

        var path = ClipSaver.FinalizeRecording(_ffmpeg, _cfg, RecordDir, out var error);
        if (path == null)
        {
            LastError = error;
            if (!string.IsNullOrEmpty(error)) _log("recording finalize failed: " + error);
        }
        return path;
    }

    public void Stop()
    {
        lock (_gate) StopLocked();
    }

    /// <summary>
    /// Stops the pipeline to close the segment being written at this instant, copies the ring to
    /// a private folder, then starts capture again. The saved clip then ends at the hotkey press
    /// and not at the last finished 2s segment. The ring is kept while the new process starts,
    /// so the buffer history survives and back-to-back clips still have the full length.
    /// </summary>
    public string? SnapshotRing(out string error)
    {
        error = string.Empty;
        string snapshot;
        lock (_gate)
        {
            // Never interrupt a normal recording; its own stop path flushes and saves it.
            if (_recordingProcess)
            {
                error = "recording in progress";
                return null;
            }

            bool wasRunning = RunningCore();
            StopLocked();

            snapshot = Path.Combine(Path.GetTempPath(), "clipstrap-snap-" + Guid.NewGuid().ToString("N"));
            try
            {
                Directory.CreateDirectory(snapshot);
                foreach (var file in ClipSaver.SegmentFiles(RingDir))
                {
                    File.Copy(file.FullName, Path.Combine(snapshot, file.Name), overwrite: true);
                }
            }
            catch (Exception ex)
            {
                error = "could not copy the buffer: " + ex.Message;
                _log(error);
                try { Directory.Delete(snapshot, true); } catch { }
                if (wasRunning) RestartRingLocked();
                return null;
            }

            if (wasRunning) RestartRingLocked();
            return snapshot;
        }
    }

    void RestartRingLocked()
    {
        _region = CaptureTarget.Resolve(_cfg, out var note);
        if (note.Length > 0) _log(note);
        if (_cfg.CaptureMode == "window" && !_region.FromWindow)
        {
            _targetMissing = true;
            _log("Roblox Not Found");
            return;
        }
        _targetMissing = false;
        if (!Spawn(BuildArgs(RingDir, recording: false), out var restartError))
        {
            LastError = restartError;
            _log("buffer restart after snapshot failed: " + restartError);
        }
    }

    /// <summary>Restarts the pipeline when the target window moved or the display changed.</summary>
    public void CheckEnvironment()
    {
        var current = CaptureTarget.Resolve(_cfg, out _);
        bool running = Running;
        CaptureRegion active;
        bool recording;
        bool missing;
        lock (_gate)
        {
            active = _region;
            recording = _recordingProcess;
            missing = _targetMissing;
        }

        if (!running)
        {
            // Window mode is waiting for Roblox. Start by itself as soon as the window appears.
            if (missing && current.FromWindow)
            {
                _log("Roblox window found, starting capture: " + current);
                string startError;
                if (recording) StartRecording(out startError);
                else StartBuffer(out startError);
            }
            return;
        }

        // FromWindow matters: when the buffer started before Roblox opened it fell back to the
        // whole display, and it has to switch to the window as soon as that window appears.
        bool moved = current.FromWindow != active.FromWindow
            || current.OutputIndex != active.OutputIndex
            || Math.Abs(current.X - active.X) > 6
            || Math.Abs(current.Y - active.Y) > 6
            || Math.Abs(current.Width - active.Width) > 6
            || Math.Abs(current.Height - active.Height) > 6;
        if (!moved) return;

        _log("capture target changed, restarting pipeline: " + current);
        string error;
        if (recording) StartRecording(out error);
        else StartBuffer(out error);
    }

    List<string> BuildArgs(string outputDir, bool recording)
    {
        var args = new List<string> { "-hide_banner", "-loglevel", "error", "-y", "-filter_threads", "1" };
        args.AddRange(VideoInputArgs());

        bool audio = !string.IsNullOrWhiteSpace(_cfg.AudioDevice);
        if (audio) args.AddRange(new[] { "-f", "dshow", "-i", "audio=" + _cfg.AudioDevice });

        args.AddRange(Ffmpeg.FilterArgs(Profile, hardwareFrames: _useDesktopDuplication));
        args.AddRange(Ffmpeg.VideoArgs(Profile, _cfg.Quality));

        args.AddRange(new[] { "-map", "0:v" });
        if (audio)
        {
            args.AddRange(new[] { "-map", "1:a", "-c:a", "aac", "-b:a", "160k", "-ar", "48000" });
        }

        int keyframeInterval = Math.Max(1, _cfg.Fps * 2);
        args.AddRange(new[] { "-g", keyframeInterval.ToString() });

        int segmentSeconds = recording ? RecordSegmentSeconds : RingSegmentSeconds;
        args.AddRange(new[] { "-f", "segment", "-segment_time", segmentSeconds.ToString(), "-reset_timestamps", "1", "-segment_format", "matroska" });
        if (!recording) args.AddRange(new[] { "-segment_wrap", RingWrapSegments().ToString() });
        args.Add(Path.Combine(outputDir, "seg_%05d.mkv"));
        return args;
    }

    IEnumerable<string> VideoInputArgs()
    {
        var region = _region;
        int mouse = _drawCursor ? 1 : 0;

        // gfxcapture uses Windows Graphics Capture: it reads the window's own surface, so the
        // clip holds only Roblox even when other windows cover it or Roblox is borderless fullscreen.
        if (_useGfxCapture && region.FromWindow && region.Hwnd != 0)
        {
            var spec = $"gfxcapture=hwnd={region.Hwnd}:capture_cursor={mouse}:max_framerate={_cfg.Fps},fps={_cfg.Fps}";
            return new[] { "-f", "lavfi", "-i", spec };
        }

        if (_useDesktopDuplication)
        {
            var spec = new StringBuilder();
            spec.Append("ddagrab=output_idx=").Append(region.OutputIndex);
            spec.Append(":framerate=").Append(_cfg.Fps);
            spec.Append(":draw_mouse=").Append(mouse);
            spec.Append(":video_size=").Append(region.Width).Append('x').Append(region.Height);
            spec.Append(":offset_x=").Append(region.X);
            spec.Append(":offset_y=").Append(region.Y);
            return new[] { "-f", "lavfi", "-i", spec.ToString() };
        }

        return new[]
        {
            "-f", "gdigrab", "-framerate", _cfg.Fps.ToString(), "-draw_mouse", mouse.ToString(),
            "-offset_x", region.X.ToString(), "-offset_y", region.Y.ToString(),
            "-video_size", region.Width + "x" + region.Height, "-i", "desktop"
        };
    }

    public int RingWrapSegments() => Math.Max(4, _cfg.ClipSeconds / RingSegmentSeconds + 8);

    bool Spawn(List<string> args, out string error)
    {
        error = string.Empty;
        var psi = new ProcessStartInfo(_ffmpeg)
        {
            UseShellExecute = false,
            CreateNoWindow = true,
            RedirectStandardError = true,
            RedirectStandardInput = true,
            WorkingDirectory = AppPaths.Data,
        };
        foreach (var a in args) psi.ArgumentList.Add(a);

        try
        {
            var proc = new Process { StartInfo = psi };
            proc.ErrorDataReceived += (_, e) => { if (!string.IsNullOrEmpty(e.Data)) AppendStderr(e.Data); };
            if (!proc.Start())
            {
                error = "ffmpeg did not start";
                return false;
            }
            proc.BeginErrorReadLine();
            _job.Add(proc);
            _stderr.Clear();
            _proc = proc;
            return true;
        }
        catch (Exception ex)
        {
            error = ex.Message;
            return false;
        }
    }

    void StopLocked()
    {
        var proc = _proc;
        _proc = null;
        if (proc == null) return;
        try
        {
            if (!proc.HasExited)
            {
                try
                {
                    proc.StandardInput.WriteLine("q");
                    proc.StandardInput.Flush();
                }
                catch
                {
                }
                if (!proc.WaitForExit(3000)) proc.Kill(true);
            }
        }
        catch
        {
        }
        finally
        {
            try { proc.Dispose(); } catch { }
        }
    }

    void ResetRing()
    {
        ResetDirectory(RingDir);
    }

    static void ResetDirectory(string dir)
    {
        try
        {
            if (Directory.Exists(dir))
            {
                foreach (var file in Directory.GetFiles(dir))
                {
                    try { File.Delete(file); } catch { }
                }
            }
            Directory.CreateDirectory(dir);
        }
        catch
        {
        }
    }

    void AppendStderr(string line)
    {
        lock (_stderr)
        {
            _stderr.AppendLine(line);
            if (_stderr.Length > 8000) _stderr.Remove(0, _stderr.Length - 4000);
        }
    }

    public string TailText()
    {
        lock (_stderr)
        {
            var lines = _stderr.ToString().Split('\n', StringSplitOptions.RemoveEmptyEntries);
            return string.Join(" | ", lines.TakeLast(4)).Trim();
        }
    }

    public void Dispose()
    {
        lock (_gate) StopLocked();
        ResetDirectory(RingDir);
        ResetDirectory(RecordDir);
        _job.Dispose();
    }
}