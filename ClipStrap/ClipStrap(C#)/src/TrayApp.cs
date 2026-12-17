using System.Diagnostics;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Windows.Forms;
using Microsoft.Win32;

namespace ClipStrap;

internal sealed class TrayApp : ApplicationContext
{
    const int IdSaveClip = 0x7A01;
    const int IdSaveClean = 0x7A02;
    const int IdRecord = 0x7A03;

    readonly AppConfig _cfg;
    readonly string _ffmpeg;
    readonly CaptureEngine _cursor;
    readonly CaptureEngine _clean;
    readonly NotifyIcon _tray;
    readonly MessageWindow _window;
    readonly System.Windows.Forms.Timer _watch;
    readonly ToolStripMenuItem _clipItem;
    readonly ToolStripMenuItem _cleanItem;
    readonly ToolStripMenuItem _recordItem;
    readonly ToolStripMenuItem _bufferItem;
    readonly ToolStripMenuItem _statusItem;
    readonly Icon _idleIcon;
    readonly Icon _recordingIcon;
    readonly string _logFile;

    bool _bufferDesired;
    bool _busy;
    bool _starting;
    int _restarts;
    DateTime _restartWindow = DateTime.UtcNow;
    int _failedStarts;

    public TrayApp()
    {
        _cfg = AppConfig.Load();
        _ffmpeg = Ffmpeg.Resolve(_cfg.FfmpegPath);
        _logFile = Path.Combine(AppPaths.Data, "clipstrap.log");

        if (!File.Exists(_ffmpeg) && !_ffmpeg.EndsWith("ffmpeg", StringComparison.OrdinalIgnoreCase))
        {
            MessageBox.Show(
                "ffmpeg was not found.\n\nInstall it (winget install Gyan.FFmpeg) or drop ffmpeg.exe next to ClipStrap.exe.",
                "ClipStrap", MessageBoxButtons.OK, MessageBoxIcon.Error);
            throw new InvalidOperationException("ffmpeg missing");
        }

        _cursor = new CaptureEngine(_cfg, _ffmpeg, drawCursor: true, "ring", "record", Log);
        _clean = new CaptureEngine(_cfg, _ffmpeg, drawCursor: false, "ring-nocursor", "record-nocursor",
            message => Log("[no cursor] " + message));

        _window = new MessageWindow();
        _window.HotkeyPressed += OnHotkey;

        _idleIcon = BuildIcon(false);
        _recordingIcon = BuildIcon(true);

        _clipItem = new ToolStripMenuItem("Save clip", null, (_, _) => SaveClipNow(_cursor, "Clip", "with cursor"));
        _cleanItem = new ToolStripMenuItem("Save clip", null, (_, _) => SaveClipNow(_clean, "Clip (no cursor)", "without cursor"));
        _recordItem = new ToolStripMenuItem("Start recording", null, (_, _) => ToggleRecording());
        _bufferItem = new ToolStripMenuItem("Shadow buffer", null, (_, _) => ToggleBuffer()) { CheckOnClick = false };
        _statusItem = new ToolStripMenuItem("starting…") { Enabled = false };

        var menu = new ContextMenuStrip
        {
            Renderer = new DarkRenderer(),
            BackColor = Theme.Bg,
            ForeColor = Theme.Text,
            Font = Theme.Sans(9.5f),
            ShowImageMargin = false,
        };
        menu.Items.Add(_clipItem);
        menu.Items.Add(_cleanItem);
        menu.Items.Add(_recordItem);
        menu.Items.Add(new ToolStripSeparator());
        menu.Items.Add(_bufferItem);
        menu.Items.Add(_statusItem);
        menu.Items.Add(new ToolStripSeparator());
        menu.Items.Add(new ToolStripMenuItem("Open clips folder", null, (_, _) => OpenClipsFolder()));
        menu.Items.Add(new ToolStripMenuItem("Settings…", null, (_, _) => OpenSettings()));
        menu.Items.Add(new ToolStripMenuItem("Exit", null, (_, _) => ExitApp()));
        foreach (ToolStripItem item in menu.Items)
        {
            item.ForeColor = item.Enabled ? Theme.Text : Theme.Muted;
        }

        _tray = new NotifyIcon
        {
            Icon = _idleIcon,
            Text = "ClipStrap",
            ContextMenuStrip = menu,
            Visible = true,
        };
        _tray.DoubleClick += (_, _) => OpenClipsFolder();

        _ = Task.Delay(3000).ContinueWith(_ => PromoteTrayIcon());
        _ = Task.Delay(30000).ContinueWith(_ => PromoteTrayIcon());

        _watch = new System.Windows.Forms.Timer { Interval = 3000 };
        _watch.Tick += (_, _) => OnWatch();

        ClipSaver.CleanupPartials(_cfg.EnsureClipFolder());
        RegisterHotkeys();
        ApplyStartWithWindows();
        UpdateMenu();

        _bufferDesired = _cfg.StartBuffer;
        if (_bufferDesired) _ = Task.Run(StartBufferWork);
        _watch.Start();
    }

    void OnHotkey(int id)
    {
        Log("hotkey 0x" + id.ToString("X4"));
        switch (id)
        {
            case IdSaveClip:
                SaveClipNow(_cursor, "Clip", "with cursor");
                break;
            case IdSaveClean:
                SaveClipNow(_clean, "Clip (no cursor)", "without cursor");
                break;
            case IdRecord:
                ToggleRecording();
                break;
        }
    }

    // ---------------------------------------------------------------- buffer

    void StartBufferWork()
    {
        if (_starting) return;
        _starting = true;

        bool ok;
        bool cleanOk = true;
        string error;
        string cleanError = "";

        try
        {
            // a cached encoder can stop working (driver update, new machine): re-probe instead of looping
            if (_failedStarts >= 2)
            {
                _cursor.ResetProfile();
                _clean.ResetProfile();
            }

            // probe once, the second pipeline picks the resolved profile up from the config
            _cursor.EnsureProfile();
            ok = _cursor.StartBuffer(out error);

            if (_cfg.KeepCleanBuffer)
            {
                cleanOk = _clean.StartBuffer(out cleanError);
            }
            else
            {
                _clean.Stop();
            }
        }
        finally
        {
            _starting = false;
        }

        Post(() =>
        {
            UpdateMenu();
            if (ok && cleanOk)
            {
                _failedStarts = 0;
                return;
            }

            // Window mode with no game open is a normal waiting state, not a failure.
            if (_cfg.CaptureMode == "window" && _cursor.TargetMissing && (!_cfg.KeepCleanBuffer || _clean.TargetMissing))
            {
                _failedStarts = 0;
                Notify("Roblox Not Found", "Open Roblox to start the shadow buffer. Capture area is set to Roblox window only.", ToolTipIcon.Warning);
                return;
            }

            _failedStarts++;
            if (_failedStarts > 2) return;

            if (!ok) Notify("Shadow buffer failed", BuildErrorMessage(_cursor, error), ToolTipIcon.Warning);
            else if (!cleanOk) Notify("No-cursor buffer failed", BuildErrorMessage(_clean, cleanError), ToolTipIcon.Warning);
        });
    }

    static string BuildErrorMessage(CaptureEngine engine, string error)
    {
        var tail = engine.TailText();
        var text = error.Length > 0 ? error : "unknown error";
        if (tail.Length > 0) text += " — " + tail;
        return text.Length > 240 ? text[..240] : text;
    }

    void OnWatch()
    {
        try
        {
            if (!_bufferDesired) return;

            // CheckEnvironment also runs while waiting for Roblox, so window mode starts by itself.
            _cursor.CheckEnvironment();
            _clean.CheckEnvironment();

            bool cursorUp = _cursor.Running;
            bool cleanUp = !_cfg.KeepCleanBuffer || _clean.Running;

            if (cursorUp && cleanUp)
            {
                UpdateMenu();
                return;
            }

            if (_cfg.CaptureMode == "window" && _cursor.TargetMissing
                && (!_cfg.KeepCleanBuffer || _clean.TargetMissing))
            {
                UpdateMenu();
                return;
            }

            if (_busy || _starting) return;

            if ((DateTime.UtcNow - _restartWindow).TotalSeconds > 60)
            {
                _restartWindow = DateTime.UtcNow;
                _restarts = 0;
            }
            if (_restarts > 6) return;
            _restarts++;

            _ = Task.Run(StartBufferWork);
        }
        catch (Exception ex)
        {
            Log("watch error: " + ex.Message);
        }
    }

    void ToggleBuffer()
    {
        _bufferDesired = !_bufferDesired;
        _cfg.StartBuffer = _bufferDesired;
        _cfg.Save();
        if (_bufferDesired)
        {
            _failedStarts = 0;
            _ = Task.Run(StartBufferWork);
            Notify("Shadow buffer on", "Keeping the last " + _cfg.ClipSeconds + "s ready.", ToolTipIcon.None);
        }
        else
        {
            _cursor.Stop();
            _clean.Stop();
            Notify("Shadow buffer off", "Nothing new is being kept.", ToolTipIcon.None);
        }
        UpdateMenu();
    }

    // ---------------------------------------------------------------- clips

    void SaveClipNow(CaptureEngine engine, string prefix, string label)
    {
        if (_busy)
        {
            Log("save skipped, still busy: " + label);
            return;
        }
        if (!engine.Running)
        {
            if (engine.TargetMissing)
            {
                Notify("Roblox Not Found", "Open Roblox to use Roblox window only mode.", ToolTipIcon.Warning);
                return;
            }
            var why = ReferenceEquals(engine, _clean) && !_cfg.KeepCleanBuffer
                ? "The no-cursor buffer is off — enable it in Settings."
                : "Shadow buffer is off — turn it on first.";
            Notify("ClipStrap", why, ToolTipIcon.Warning);
            return;
        }

        _busy = true;
        Task.Run(() =>
        {
            // Close the segment that is being written right now and copy the ring out, so the
            // clip ends at the moment the key was pressed instead of at the last 2s boundary.
            var snapshot = engine.SnapshotRing(out var snapshotError);
            if (snapshot == null && snapshotError.Length > 0) Log("ring snapshot skipped: " + snapshotError);
            var (path, message) = ClipSaver.SaveClip(_ffmpeg, _cfg, snapshot ?? engine.RingDir, null, prefix);
            if (snapshot != null)
            {
                try { Directory.Delete(snapshot, true); } catch { }
            }
            Post(() =>
            {
                _busy = false;
                if (path != null)
                {
                    if (_cfg.PlaySound) PlaySaveSound();
                    Notify("Clip saved (" + label + ")", Path.GetFileName(path), ToolTipIcon.None);
                    Log("clip saved (" + label + "): " + path);
                }
                else
                {
                    Notify("No clip saved", message, ToolTipIcon.Warning);
                    Log("clip failed (" + label + "): " + message);
                }
                UpdateMenu();
            });
        });
    }

    void ToggleRecording()
    {
        if (_busy) return;
        if (_cursor.IsRecording) StopRecordingFlow();
        else StartRecordingFlow();
    }

    void StartRecordingFlow()
    {
        _busy = true;
        Task.Run(() =>
        {
            bool ok = _cursor.StartRecording(out var error);
            Post(() =>
            {
                _busy = false;
                UpdateMenu();
                if (!ok && _cursor.TargetMissing)
                    Notify("Roblox Not Found", "Open Roblox to record with Roblox window only mode.", ToolTipIcon.Warning);
                else
                    Notify(ok ? "Recording" : "Recording failed",
                           ok ? "Everything is written to one file until you stop." : BuildErrorMessage(_cursor, error),
                           ok ? ToolTipIcon.None : ToolTipIcon.Warning);
                if (_cfg.PlaySound && ok) PlaySaveSound();
            });
        });
    }

    void StopRecordingFlow()
    {
        _busy = true;
        Task.Run(() =>
        {
            var path = _cursor.StopRecording();
            Post(() =>
            {
                _busy = false;
                Notify(path != null ? "Recording saved" : "Recording lost",
                       path != null ? Path.GetFileName(path) : _cursor.LastError,
                       path != null ? ToolTipIcon.None : ToolTipIcon.Warning);
                if (_cfg.PlaySound && path != null) PlaySaveSound();
                UpdateMenu();
                if (_bufferDesired) _ = Task.Run(StartBufferWork);
            });
        });
    }

    // ---------------------------------------------------------------- UI bits

    void OpenSettings()
    {
        using var form = new SettingsForm(_cfg, _ffmpeg);
        if (form.ShowDialog() != DialogResult.OK) return;

        form.ApplyTo(_cfg);
        _cfg.Save();
        ApplyStartWithWindows();
        RegisterHotkeys();

        _bufferDesired = _cfg.StartBuffer;
        _failedStarts = 0;
        if (_bufferDesired) _ = Task.Run(StartBufferWork);
        else
        {
            _cursor.Stop();
            _clean.Stop();
        }
        UpdateMenu();
    }

    void OpenClipsFolder()
    {
        try
        {
            var folder = _cfg.EnsureClipFolder();
            Process.Start(new ProcessStartInfo { FileName = folder, UseShellExecute = true });
        }
        catch (Exception ex)
        {
            Notify("ClipStrap", ex.Message, ToolTipIcon.Warning);
        }
    }

    void UpdateMenu()
    {
        _clipItem.Text = "Save clip, with cursor  (" + _cfg.HotkeyClip + ")";
        _cleanItem.Text = "Save clip, no cursor  (" + _cfg.HotkeyClipNoCursor + ")";
        _cleanItem.Enabled = _cfg.KeepCleanBuffer;
        _recordItem.Text = _cursor.IsRecording
            ? "Stop recording  (" + _cfg.HotkeyRecord + ")"
            : "Start recording  (" + _cfg.HotkeyRecord + ")";
        _bufferItem.Checked = _bufferDesired;

        string status;
        bool running = _cursor.Running;
        bool cleanRunning = _cfg.KeepCleanBuffer && _clean.Running;
        if (_cursor.IsRecording) status = "recording";
        else if (_cfg.CaptureMode == "window" && _cursor.TargetMissing) status = "Roblox Not Found";
        else if (running) status = "buffering " + _cfg.ClipSeconds + "s @ " + _cfg.Fps + "fps" + (cleanRunning ? " (2 buffers)" : "");
        else status = _bufferDesired ? "buffer stopped" : "buffer off";
        _statusItem.Text = "Status: " + status;

        var tooltip = "ClipStrap — " + status;
        _tray.Text = tooltip.Length > 60 ? tooltip[..60] : tooltip;
        _tray.Icon = _cursor.IsRecording ? _recordingIcon : _idleIcon;
    }

    void RegisterHotkeys()
    {
        var hwnd = _window.Handle;
        Native.UnregisterHotKey(hwnd, IdSaveClip);
        Native.UnregisterHotKey(hwnd, IdSaveClean);
        Native.UnregisterHotKey(hwnd, IdRecord);

        Register(hwnd, IdSaveClip, _cfg.HotkeyClip, "saving a clip with the cursor");
        Register(hwnd, IdSaveClean, _cfg.HotkeyClipNoCursor, "saving a clip without the cursor");
        Register(hwnd, IdRecord, _cfg.HotkeyRecord, "recording");
    }

    void Register(IntPtr hwnd, int id, string spec, string what)
    {
        if (HotkeyParser.TryParse(spec, out var modifiers, out var key) && Native.RegisterHotKey(hwnd, id, modifiers, key))
        {
            return;
        }

        Notify("Hotkey unavailable", "Could not register " + spec + " for " + what + ".", ToolTipIcon.Warning);
        Log("hotkey failed: " + spec + " (" + what + ")");
    }

    void ApplyStartWithWindows()
    {
        try
        {
            using var key = Registry.CurrentUser.OpenSubKey(
                @"Software\Microsoft\Windows\CurrentVersion\Run", writable: true);
            if (key == null) return;
            if (_cfg.StartWithWindows)
            {
                var exe = Environment.ProcessPath ?? Application.ExecutablePath;
                key.SetValue("ClipStrap", "\"" + exe + "\"");
            }
            else
            {
                key.DeleteValue("ClipStrap", throwOnMissingValue: false);
            }
        }
        catch (Exception ex)
        {
            Log("startup registry: " + ex.Message);
        }
    }

    /// <summary>Windows 11 hides new tray icons in the overflow flyout; ask the shell to keep ours visible.</summary>
    void PromoteTrayIcon()
    {
        try
        {
            var exe = Environment.ProcessPath;
            if (string.IsNullOrEmpty(exe)) return;

            using var settings = Registry.CurrentUser.OpenSubKey(@"Control Panel\NotifyIconSettings");
            if (settings == null) return;

            foreach (var name in settings.GetSubKeyNames())
            {
                using var icon = settings.OpenSubKey(name);
                if (icon?.GetValue("ExecutablePath") is not string path) continue;
                if (!string.Equals(path, exe, StringComparison.OrdinalIgnoreCase)) continue;
                if (icon.GetValue("IsPromoted") is int promoted && promoted == 1) continue;

                using var write = settings.OpenSubKey(name, writable: true);
                write?.SetValue("IsPromoted", 1, RegistryValueKind.DWord);
            }
        }
        catch (Exception ex)
        {
            Log("tray promote: " + ex.Message);
        }
    }

    void PlaySaveSound()
    {
        Sfx.Play();
    }

    void Notify(string title, string text, ToolTipIcon icon)
    {
        try
        {
            _tray.BalloonTipTitle = title;
            _tray.BalloonTipText = text;
            _tray.BalloonTipIcon = icon;
            _tray.ShowBalloonTip(4000);
        }
        catch
        {
        }
    }

    void Post(Action action)
    {
        if (_window.IsHandleCreated && !_window.IsDisposed) _window.BeginInvoke(action);
        else action();
    }

    void Log(string message)
    {
        try
        {
            AppPaths.EnsureData();
            var info = new FileInfo(_logFile);
            if (info.Exists && info.Length > 1_000_000) File.WriteAllText(_logFile, string.Empty);
            File.AppendAllText(_logFile, DateTime.Now.ToString("yyyy-MM-dd HH:mm:ss ") + message + Environment.NewLine);
        }
        catch
        {
        }
    }

    static GraphicsPath RoundRect(Rectangle rect, int radius)
    {
        var path = new GraphicsPath();
        int d = radius * 2;
        path.AddArc(rect.X, rect.Y, d, d, 180, 90);
        path.AddArc(rect.Right - d, rect.Y, d, d, 270, 90);
        path.AddArc(rect.Right - d, rect.Bottom - d, d, d, 0, 90);
        path.AddArc(rect.X, rect.Bottom - d, d, d, 90, 90);
        path.CloseFigure();
        return path;
    }

    static Icon BuildIcon(bool recording)
    {
        using var bitmap = new Bitmap(32, 32);
        using (var graphics = Graphics.FromImage(bitmap))
        {
            graphics.SmoothingMode = SmoothingMode.AntiAlias;
            graphics.Clear(Color.Transparent);
            var rect = new Rectangle(1, 1, 30, 30);
            using var path = RoundRect(rect, 8);
            using var brush = new LinearGradientBrush(
                rect,
                recording ? Color.FromArgb(255, 45, 45) : Color.FromArgb(26, 26, 30),
                recording ? Color.FromArgb(120, 8, 12) : Color.FromArgb(8, 8, 10),
                45f);
            graphics.FillPath(brush, path);
            using var edge = new Pen(Color.FromArgb(recording ? 255 : 180, 255, 45, 45), 2f);
            graphics.DrawPath(edge, path);
            using var red = new SolidBrush(Color.FromArgb(255, 45, 45));
            using var white = new SolidBrush(Color.White);
            if (recording) graphics.FillRectangle(white, 11, 11, 10, 10);
            else graphics.FillPolygon(red, new[] { new PointF(12.5f, 9f), new PointF(24f, 16f), new PointF(12.5f, 23f) });
        }

        var handle = bitmap.GetHicon();
        try
        {
            using var temp = Icon.FromHandle(handle);
            return (Icon)temp.Clone();
        }
        finally
        {
            Native.DestroyIcon(handle);
        }
    }

    void ExitApp()
    {
        try
        {
            _watch.Stop();
            _cursor.Dispose();
            _clean.Dispose();
            _window.HotkeyPressed -= OnHotkey;
            Native.UnregisterHotKey(_window.Handle, IdSaveClip);
            Native.UnregisterHotKey(_window.Handle, IdSaveClean);
            Native.UnregisterHotKey(_window.Handle, IdRecord);
            _tray.Visible = false;
            _tray.Dispose();
        }
        catch
        {
        }
        ExitThread();
    }
}

internal sealed class MessageWindow : Form
{
    public event Action<int>? HotkeyPressed;

    public MessageWindow()
    {
        FormBorderStyle = FormBorderStyle.None;
        ShowInTaskbar = false;
        StartPosition = FormStartPosition.Manual;
        Location = new Point(-32000, -32000);
        Size = new Size(1, 1);
        Text = "ClipStrap";
        _ = Handle;
    }

    protected override void SetVisibleCore(bool value) => base.SetVisibleCore(false);

    protected override void WndProc(ref Message m)
    {
        if (m.Msg == Native.WM_HOTKEY)
        {
            HotkeyPressed?.Invoke(m.WParam.ToInt32());
            return;
        }
        base.WndProc(ref m);
    }
}
