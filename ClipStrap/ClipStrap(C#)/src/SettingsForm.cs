using System.Drawing;
using System.Windows.Forms;

namespace ClipStrap;

internal sealed class SettingsForm : Form
{
    static readonly int[] FpsValues = { 15, 30, 60 };
    static readonly string[] FpsLabels = { "15 fps", "30 fps", "60 fps" };

    static readonly string[] QualityValues = { "low", "balanced", "high", "ultra" };
    static readonly string[] QualityLabels = { "Small files (30)", "Balanced (25)", "High (20)", "Ultra (16)" };

    static readonly string[] EncoderValues = { "auto", "h264_nvenc", "h264_amf", "h264_qsv", "libx264" };
    static readonly string[] EncoderLabels =
    {
        "Auto (recommended)",
        "NVIDIA NVENC",
        "AMD AMF",
        "Intel Quick Sync",
        "CPU (x264)",
    };

    readonly AppConfig _cfg;
    readonly string _ffmpeg;
    readonly string _originalEncoder;
    readonly ToolTip _tips = new() { AutoPopDelay = 14000 };

    readonly UIStepper _clipLength = new() { Width = 150 };
    readonly UICombo _fps = new();
    readonly UICombo _quality = new();
    readonly UICombo _encoder = new();
    readonly UICombo _mode = new();
    readonly UICombo _display = new();
    readonly UICombo _audio = new();
    readonly UIInput _folder = new() { ReadOnly = true };
    readonly HotkeyBox _hotkeyClip = new() { Width = 148 };
    readonly HotkeyBox _hotkeyClean = new() { Width = 148 };
    readonly HotkeyBox _hotkeyRecord = new() { Width = 148 };
    readonly OptionList _options = new(
        "Watermark on saved clips",
        "Also keep a no-cursor buffer",
        "Keep the buffer running on launch",
        "Start with Windows",
        "Play a sound when a clip is saved");
    readonly UIImage _watermarkPreview = new() { Width = 38, Height = 30, Margin = new Padding(0, 0, 8, 0), Cursor = Cursors.Hand };
    readonly Label _position = new()
    {
        AutoSize = false, Width = 120, Height = 30, ForeColor = Theme.Muted, Font = Theme.Mono(8.5f),
        TextAlign = ContentAlignment.MiddleLeft, AutoEllipsis = true, Margin = new Padding(0, 0, 6, 0),
    };
    readonly Label _watermarkName = new()
    {
        Text = Watermark.DefaultName, AutoSize = false, Width = 120, Height = 30,
        ForeColor = Theme.Text, Font = Theme.Sans(9f), TextAlign = ContentAlignment.MiddleLeft,
        AutoEllipsis = true, Cursor = Cursors.Hand, Margin = new Padding(0, 0, 6, 0),
    };
    // the dragged box, kept on the form until SAVE so CANCEL really cancels
    int _wmX, _wmY, _wmW, _wmH;
    // file name in AppPaths.Data, resolved when the window opens
    string _watermarkFile = Watermark.DefaultName;
    Label _status = null!;
    readonly Label _testResult = new()
    {
        Text = string.Empty, AutoSize = false, ForeColor = Theme.Muted, Font = Theme.Sans(8.5f),
        TextAlign = ContentAlignment.MiddleLeft, Height = 34, Width = 300,
    };

    public SettingsForm(AppConfig cfg, string ffmpeg)
    {
        _cfg = cfg;
        _wmX = cfg.WatermarkX; _wmY = cfg.WatermarkY; _wmW = cfg.WatermarkW; _wmH = cfg.WatermarkH;
        _ffmpeg = ffmpeg;
        _originalEncoder = cfg.Encoder;

        SuspendLayout();

        Text = "ClipStrap settings";
        FormBorderStyle = FormBorderStyle.None;
        MaximizeBox = false;
        MinimizeBox = false;
        ShowInTaskbar = true;
        StartPosition = FormStartPosition.CenterScreen;
        BackColor = Theme.Bg;
        ForeColor = Theme.Text;
        Font = Theme.Sans(9.5f);
        AutoScaleMode = AutoScaleMode.Dpi;
        AutoScaleDimensions = new SizeF(96F, 96F);
        ClientSize = new Size(1000, 700);
        MinimumSize = new Size(1000, 700);
        DoubleBuffered = true;
        KeyPreview = true;

        PopulateChoices();

        var left = new ColumnGrid(176);
        var right = new ColumnGrid(160);

        left.Header("CAPTURE");
        left.Row("Clip length", With(_clipLength, new Label
        {
            Text = "sec", AutoSize = true, ForeColor = Theme.Muted,
            Font = Theme.Sans(9f), Margin = new Padding(10, 8, 0, 0),
        }));
        left.Row("Frame rate", _fps);
        left.Row("Quality", _quality);
        left.Row("Encoder", _encoder);
        left.Row("Capture area", _mode);
        left.Row("Display", _display);

        left.Header("SOUND");
        left.Row("Audio source", With(Bracket("REFRESH", LoadAudioDevices), _audio));

        right.Header("HOTKEYS");
        right.Row("Save clip, pointer in", _hotkeyClip);
        right.Row("Save clip, no pointer", _hotkeyClean);
        right.Row("Start / stop recording", _hotkeyRecord);

        right.Header("WATERMARK");
        right.Row("Corner image", With(new[] { 0, 4 }, _watermarkPreview, _watermarkName, Small("CHANGE", PickWatermark, 82)));
        right.Spare(With(new[] { 0, 9 }, Small("PLACE", PlaceOnScreen, 84), _position, Small("RESET", ResetWatermark, 72)));

        right.Header("CLIPS");
        _folder.Width = 226;
        _folder.Margin = new Padding(0, 0, 6, 0);
        var folderRow = new FlowLayoutPanel
        {
            AutoSize = true, WrapContents = false, Margin = Padding.Empty, Padding = Padding.Empty,
        };
        folderRow.Controls.Add(_folder);
        right.Row("Folder", With(new[] { 0 }, folderRow, Small("BROWSE", BrowseFolder, 82)));

        _options.Width = 300;
        _options.Margin = new Padding(0, 6, 0, 0);
        right.Spare(_options);

        // what the pipeline will actually use, so a stale encoder line never looks like a bug
        var status = new Label
        {
            AutoSize = false, Height = 60, Margin = new Padding(0, 12, 0, 0), ForeColor = Theme.Muted,
            Font = Theme.Mono(8f), TextAlign = ContentAlignment.TopLeft,
        };
        left.Spare(status);
        _status = status;
        _mode.SelectedIndexChanged += (_, _) => ShowStatus();

        var body = new BufferedTable
        {
            ColumnCount = 2, Dock = DockStyle.Fill, Padding = new Padding(28, 6, 28, 4),
            BackColor = Theme.Bg,
        };
        body.ColumnCount = 3;
        body.ColumnStyles.Add(new ColumnStyle(SizeType.Percent, 50f));
        body.ColumnStyles.Add(new ColumnStyle(SizeType.Absolute, 44f));
        body.ColumnStyles.Add(new ColumnStyle(SizeType.Percent, 50f));
        body.RowStyles.Add(new RowStyle(SizeType.Percent, 100f));
        body.Controls.Add(left.Host, 0, 0);
        body.Controls.Add(right.Host, 2, 0);
        left.AutoFit(() => FitLeft(left.ValueWidth));
        right.AutoFit(() => FitRight(right.ValueWidth));

        var header = new HeaderBar();
        var footer = BuildFooter();

        var root = new TableLayoutPanel { ColumnCount = 1, RowCount = 3, Dock = DockStyle.Fill, BackColor = Theme.Bg };
        root.RowStyles.Add(new RowStyle(SizeType.Absolute, 86f));
        root.RowStyles.Add(new RowStyle(SizeType.Percent, 100f));
        root.RowStyles.Add(new RowStyle(SizeType.Absolute, 66f));
        root.Controls.Add(header, 0, 0);
        root.Controls.Add(body, 0, 1);
        root.Controls.Add(footer, 0, 2);
        Controls.Add(root);

        AcceptButton = _saveButton;
        CancelButton = _cancelButton;

        foreach (var (caption, hint) in new (Control, string)[]
                 {
                     (_fps, "15 fps is the floor. 60 matches the game and is what the encoder was tuned for."),
                     (_quality, "Lower QP = better picture, bigger buffer. Hardware encoders barely notice."),
                     (_encoder, "Auto picks the fastest encoder that works on this machine."),
                     (_mode, "Window mode encodes only the game, so it costs less."),
                     (_display, "Ignored in window mode."),
                     (_audio, "For game sound enable Stereo Mix or install VB-Cable, then pick it here."),
                     (_hotkeyClip, "Click the box, press the keys. Adds the mouse pointer."),
                     (_hotkeyClean, "Same clip without the pointer burned in."),
                     (_hotkeyRecord, "Records until you press it again."),
                     (_watermarkPreview, "This is what gets stamped. Click to pick another png, jpg, bmp or webp."),
                     (_watermarkName, "Stored next to the config, so moving the original file does not break it."),
                 })
        {
            _tips.SetToolTip(caption, hint);
        }
        _tips.SetToolTip(_clipLength, "How many seconds of gameplay are kept. The key press saves exactly that much.");

        Load += (_, _) =>
        {
            ShowWatermark();
            LoadAudioDevices();
            ShowStatus();
            TopMost = true;
            TopMost = false;
            Activate();
            if (IsHandleCreated)
            {
                BeginInvoke(new Action(() =>
                {
                    Invalidate(true);
                    Update();
                }));
            }
        };
        FormClosing += OnFormClosing;
        Resize += (_, _) => ApplyRoundedRegion();

        // no border means no native grip either, so the corner is drawn and dragged by hand
        _grip = new ResizeGrip();
        Controls.Add(_grip);
        _grip.BringToFront();

        ResumeLayout(performLayout: true);
        ApplyRoundedRegion();
    }

    // ---------------------------------------------------------------- chrome

    sealed class BufferedTable : TableLayoutPanel
    {
        public BufferedTable()
        {
            DoubleBuffered = true;
        }
    }

    protected override void OnPaint(PaintEventArgs e)
    {
        base.OnPaint(e);
        e.Graphics.SmoothingMode = System.Drawing.Drawing2D.SmoothingMode.AntiAlias;
        Theme.StrokeRounded(e.Graphics, new Rectangle(0, 0, Width, Height), Color.FromArgb(58, 58, 66), 8);
    }

    void ApplyRoundedRegion()
    {
        using var path = Theme.Rounded(new Rectangle(0, 0, Width, Height), 8);
        var previous = Region;
        Region = new Region(path);
        previous?.Dispose();
        if (_grip != null) _grip.Location = new Point(Width - _grip.Width - 2, Height - _grip.Height - 2);
    }

    ResizeGrip _grip = null!;

    /// <summary>Bottom-right corner: three hairlines and a drag that resizes the window.</summary>
    sealed class ResizeGrip : Control
    {
        bool _down;
        Point _origin;
        Size _start;

        public ResizeGrip()
        {
            SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer
                     | ControlStyles.Opaque, true);
            Size = new Size(26, 26);
            BackColor = Theme.Bg;
            Cursor = Cursors.SizeNWSE;
        }

        protected override void OnMouseDown(MouseEventArgs e)
        {
            base.OnMouseDown(e);
            if (e.Button != MouseButtons.Left) return;
            _down = true;
            _origin = PointToScreen(e.Location);
            _start = FindForm()!.Size;
        }

        protected override void OnMouseMove(MouseEventArgs e)
        {
            base.OnMouseMove(e);
            if (!_down) return;
            var form = FindForm();
            if (form == null) return;
            var now = PointToScreen(e.Location);
            int w = Math.Max(MinimumSizeOr(form), _start.Width + (now.X - _origin.X));
            int h = Math.Max(form.MinimumSize.Height, _start.Height + (now.Y - _origin.Y));
            form.Size = new Size(w, h);
        }

        static int MinimumSizeOr(Form form) => Math.Max(form.MinimumSize.Width, 640);

        protected override void OnMouseUp(MouseEventArgs e)
        {
            _down = false;
            base.OnMouseUp(e);
        }

        protected override void OnPaint(PaintEventArgs e)
        {
            var g = e.Graphics;
            Theme.Clear(g, this);
            g.SmoothingMode = System.Drawing.Drawing2D.SmoothingMode.AntiAlias;
            using var pen = new Pen(Theme.Border, 1.4f) { StartCap = System.Drawing.Drawing2D.LineCap.Round, EndCap = System.Drawing.Drawing2D.LineCap.Round };
            for (int i = 0; i < 3; i++)
            {
                int offset = 5 + i * 5;
                g.DrawLine(pen, Width - offset, Height - 5, Width - 5, Height - offset);
            }
        }

        protected override void OnMouseEnter(EventArgs e) { Invalidate(); base.OnMouseEnter(e); }
    }

    sealed class HeaderBar : Panel
    {
        public HeaderBar()
        {
            Dock = DockStyle.Fill;
            BackColor = Theme.Bg;
            DoubleBuffered = true;

            var close = new UIButton("\u2715")
            {
                Ghost = true, Width = 34, Height = 30, DialogResult = DialogResult.Cancel,
                Font = Theme.Sans(9f), TabStop = false, Anchor = AnchorStyles.Top | AnchorStyles.Right,
            };
            Controls.Add(close);
            Resize += (_, _) => close.Location = new Point(Width - 48, 18);
        }

        protected override void OnPaint(PaintEventArgs e)
        {
            var g = e.Graphics;
            g.TextRenderingHint = System.Drawing.Text.TextRenderingHint.ClearTypeGridFit;

            using (var title = Theme.Sans(20f, FontStyle.Bold))
            using (var sub = Theme.Sans(8.5f, FontStyle.Bold))
            using (var accentBrush = new SolidBrush(Theme.Accent))
            using (var mutedBrush = new SolidBrush(Theme.Muted))
            {
                g.DrawString("CLIPSTRAP", title, accentBrush, 26, 16);
                g.DrawString("SHADOW  REPLAY  /  SETTINGS", sub, mutedBrush, 28, 56);
            }

            using (var line = new Pen(Theme.Line))
            using (var accent = new Pen(Theme.Accent, 2f))
            {
                g.DrawLine(line, 26, Height - 1, Width - 26, Height - 1);
                g.DrawLine(accent, 26, Height - 1, 126, Height - 1);
            }
        }
    }

    Button _saveButton = null!;
    Button _cancelButton = null!;

    Control BuildFooter()
    {
        var host = new Panel { Dock = DockStyle.Fill, BackColor = Theme.Bg, Padding = new Padding(28, 0, 28, 0) };

        var test = new UIButton("TEST ENCODER") { Width = 140, Height = 34, Font = Theme.Sans(8f, FontStyle.Bold) };
        test.Click += (_, _) => RunEncoderTest(test);
        test.Location = new Point(28, 16);
        _testResult.Location = new Point(180, 16);

        _cancelButton = new UIButton("CANCEL") { Width = 118, Height = 36, Ghost = true, DialogResult = DialogResult.Cancel, Font = Theme.Sans(8.5f, FontStyle.Bold) };
        _saveButton = new UIButton("SAVE") { Width = 130, Height = 36, Accent = true, DialogResult = DialogResult.OK, Font = Theme.Sans(8.5f, FontStyle.Bold) };

        host.Controls.Add(test);
        host.Controls.Add(_testResult);
        host.Controls.Add(_cancelButton);
        host.Controls.Add(_saveButton);

        host.Resize += (_, _) =>
        {
            _saveButton.Location = new Point(host.Width - 28 - _saveButton.Width, 15);
            _cancelButton.Location = new Point(_saveButton.Left - 12 - _cancelButton.Width, 15);
        };

        var wrapper = new Panel { Dock = DockStyle.Fill, BackColor = Theme.Bg };
        var divider = new Panel { Dock = DockStyle.Top, Height = 1, BackColor = Theme.Line };
        wrapper.Controls.Add(host);
        wrapper.Controls.Add(divider);
        return wrapper;
    }

    // ---------------------------------------------------------------- watermark

    /// <summary>One line that says what pressing Save would actually start.</summary>
    void ShowStatus()
    {
        string chosen = EncoderValues[Math.Clamp(_encoder.SelectedIndex, 0, EncoderValues.Length - 1)];
        string line = chosen == "auto"
            ? "encoder  auto" + (string.IsNullOrWhiteSpace(_cfg.EncoderProfile) ? "" : " -> " + _cfg.EncoderProfile)
            : "encoder  " + chosen;
        if (chosen != "auto" && !string.IsNullOrWhiteSpace(_cfg.EncoderProfile)) line += " (" + _cfg.EncoderProfile + ")";
        line += "\ncapture  " + (_mode.SelectedIndex == 1 && CaptureTarget.FindRobloxWindow() == IntPtr.Zero
            ? "Roblox Not Found"
            : (_mode.SelectedIndex == 1 ? "Roblox window" : "full display"));
        line += "\nbuffers  " + (_cfg.StartBuffer ? "pointer" : "-") + (_cfg.KeepCleanBuffer ? " + no-cursor" : "");
        _status.Text = line;
    }

    /// <summary>Every row is sized from the column the layout actually gave it, so nothing clips.</summary>
    void FitLeft(int width)
    {
        int w = width - 2;
        _fps.Width = _quality.Width = _encoder.Width = _mode.Width = _display.Width = w;
        _audio.Width = Math.Max(120, w - 102);
        _clipLength.Width = Math.Min(150, w);
        _status.Width = w;
    }

    void FitRight(int width)
    {
        int w = width - 2;
        _hotkeyClip.Width = _hotkeyClean.Width = _hotkeyRecord.Width = Math.Max(90, w);
        _watermarkName.Width = Math.Max(50, w - 40 - 6 - 82 - 6);
        _folder.Width = Math.Max(60, w - 82 - 6);
        _position.Width = Math.Max(70, w - 84 - 9 - 72 - 14);
        _options.Width = w;
    }

    /// <summary>Grid that reports the width it was actually given, plus its own painted background.</summary>
    sealed class Grid : TableLayoutPanel
    {
        public event EventHandler? WidthChanged;

        public Grid()
        {
            DoubleBuffered = true;
            BackColor = Theme.Bg;
        }

        protected override void OnSizeChanged(EventArgs e)
        {
            base.OnSizeChanged(e);
            WidthChanged?.Invoke(this, EventArgs.Empty);
        }
    }

    void ShowWatermark()
    {
        var path = Watermark.EnsureFile(new AppConfig { WatermarkFile = _watermarkFile });
        _watermarkPreview.Load(path);
        _watermarkName.Text = Watermark.IsDefault(new AppConfig { WatermarkFile = _watermarkFile })
            ? Watermark.DefaultName
            : _watermarkFile;
        _watermarkName.ForeColor = Theme.Text;
    }

    void PickWatermark()
    {
        using var dialog = new OpenFileDialog
        {
            Title = "Pick the corner image",
            Filter = "Images (*.png;*.jpg;*.jpeg;*.bmp;*.webp)|*.png;*.jpg;*.jpeg;*.bmp;*.webp|All files (*.*)|*.*",
            InitialDirectory = AppPaths.Data,
            CheckFileExists = true,
        };
        if (dialog.ShowDialog(this) != DialogResult.OK) return;

        var stored = Watermark.Adopt(dialog.FileName);
        if (stored == null)
        {
            Warn("That file could not be copied next to the config. Pick another image.");
            return;
        }

        _watermarkFile = stored;
        ShowWatermark();
        if (!_options[0]) _options[0] = true;
    }

    void ResetWatermark()
    {
        _watermarkFile = Watermark.DefaultName;
        ShowWatermark();
        _wmX = _wmY = _wmW = _wmH = 0;
        ShowPosition();
        _options[0] = true;
    }

    void ShowPosition()
    {
        _position.Text = _wmW > 0 ? _wmW + "x" + _wmH + " @" + _wmX + "," + _wmY : "bottom left";
    }

    /// <summary>
    /// Lays the image over the live screen at capture coordinates, so dragging it puts it exactly
    /// where the stamp lands: window capture measures the frame from the game window's top left.
    /// </summary>
    void PlaceOnScreen()
    {
        var frame = CaptureTarget.Resolve(_cfg, out _);

        var staged = new AppConfig
        {
            WatermarkFile = _watermarkFile, WatermarkX = _wmX, WatermarkY = _wmY, WatermarkW = _wmW, WatermarkH = _wmH,
        };
        var editor = new WatermarkEditor(staged, frame) { Box = Watermark.Resolve(staged, frame.Width, frame.Height) };

        var previousTopMost = TopMost;
        Hide();
        try
        {
            if (editor.ShowDialog(null) != DialogResult.OK || editor.Result is not { } box) return;
            _wmX = box.X; _wmY = box.Y; _wmW = box.W; _wmH = box.H;
        }
        finally
        {
            editor.Dispose();
            Show();
            TopMost = previousTopMost;
            Activate();
        }

        ShowPosition();
        _options[0] = true;
    }
    // ---------------------------------------------------------------- small builders

    static FlowLayoutPanel With(params Control[] controls) => With(Array.Empty<int>(), controls);

    static FlowLayoutPanel With(int[] gaps, params Control[] controls)
    {
        var panel = new FlowLayoutPanel
        {
            AutoSize = true,
            AutoSizeMode = AutoSizeMode.GrowAndShrink,
            WrapContents = false,
            Margin = Padding.Empty,
            Padding = Padding.Empty,
        };
        for (int i = 0; i < controls.Length; i++)
        {
            int gap = i > 0 && i - 1 < gaps.Length ? gaps[i - 1] : 0;
            controls[i].Margin = new Padding(gap, 0, 0, 0);
            panel.Controls.Add(controls[i]);
        }
        return panel;
    }

    static Label Bracket(string text, Action onClick, int width = 92)
    {
        var label = new Label
        {
            Text = text,
            AutoSize = false,
            Size = new Size(width, 30),
            TextAlign = ContentAlignment.MiddleLeft,
            ForeColor = Theme.Muted,
            Font = Theme.Sans(8f, FontStyle.Bold),
            Cursor = Cursors.Hand,
            Margin = new Padding(10, 0, 0, 0),
            BackColor = Color.Transparent,
        };
        label.MouseEnter += (_, _) => { label.ForeColor = Theme.Accent; };
        label.MouseLeave += (_, _) => { label.ForeColor = Theme.Muted; };
        label.Click += (_, _) => onClick();
        return label;
    }

    /// <summary>Small bordered button for rows that must stay inside their column.</summary>
    static UIButton Small(string text, Action onClick, int width = 96)
    {
        var button = new UIButton(text)
        {
            Width = width, Height = 30, Font = Theme.Sans(7.5f, FontStyle.Bold),
            Margin = Padding.Empty, TabStop = false,
        };
        button.Click += (_, _) => onClick();
        return button;
    }

    sealed class ColumnGrid
    {
        readonly TableLayoutPanel _grid;
        readonly int _labelWidth;
        int _row;

        public ColumnGrid(int labelWidth)
        {
            _labelWidth = labelWidth;
            _grid = new Grid
            {
                ColumnCount = 2,
                Dock = DockStyle.Top,
                AutoSize = true,
                AutoSizeMode = AutoSizeMode.GrowAndShrink,
                Margin = Padding.Empty,
                Padding = Padding.Empty,
                BackColor = Theme.Bg,
            };
            _grid.ColumnStyles.Add(new ColumnStyle(SizeType.Absolute, labelWidth + 14));
            _grid.ColumnStyles.Add(new ColumnStyle(SizeType.Percent, 100f));
        }

        /// <summary>Width of the control column, once the grid has been laid out.</summary>
        public int ValueWidth => _grid.Width > _labelWidth + 14 ? _grid.Width - _labelWidth - 14 - 2 : 0;

        public event EventHandler? WidthChanged
        {
            add => ((Grid)_grid).WidthChanged += value;
            remove => ((Grid)_grid).WidthChanged -= value;
        }

        /// <summary>Calls back once both columns have their final width.</summary>
        public void AutoFit(Action fit)
        {
            void Run()
            {
                if (ValueWidth > 0) fit();
            }
            Run();
            WidthChanged += (_, _) => Run();
        }

        public Control Host => _grid;

        public void Header(string text)
        {
            _grid.RowCount = _row + 1;
            _grid.RowStyles.Add(new RowStyle(SizeType.AutoSize));

            var host = new Panel { Height = 34, Width = 400, Margin = new Padding(0, _row == 0 ? 0 : 14, 0, 4), BackColor = Theme.Bg };
            var label = new Label
            {
                Text = text,
                AutoSize = true,
                ForeColor = Theme.Accent,
                Font = Theme.Sans(7.5f, FontStyle.Bold),
                Location = new Point(0, 10),
                BackColor = Color.Transparent,
            };
            var rule = new Panel { Height = 1, BackColor = Theme.Line, Location = new Point(0, 28) };
            host.Controls.Add(label);
            host.Controls.Add(rule);
            host.Resize += (_, _) => rule.Width = host.Width;

            _grid.Controls.Add(host, 0, _row);
            _grid.SetColumnSpan(host, 2);
            _row++;
        }

        public void Row(string label, Control control, int height = 38)
        {
            _grid.RowCount = _row + 1;
            _grid.RowStyles.Add(new RowStyle(SizeType.AutoSize));

            var caption = new Label
            {
                Text = label,
                AutoSize = false,
                Width = _labelWidth,
                Height = height - 8,
                ForeColor = Theme.Muted,
                Font = Theme.Sans(9f),
                TextAlign = ContentAlignment.MiddleLeft,
                AutoEllipsis = true,
                Margin = new Padding(0, 0, 14, 8),
                BackColor = Color.Transparent,
            };
            _grid.Controls.Add(caption, 0, _row);

            control.Margin = new Padding(0, 0, 0, 8);
            _grid.Controls.Add(control, 1, _row);
            _row++;
        }

        public void Spare(Control control)
        {
            _grid.RowCount = _row + 1;
            _grid.RowStyles.Add(new RowStyle(SizeType.AutoSize));
            control.Margin = new Padding(0, 0, 0, 0);
            _grid.Controls.Add(control, 1, _row);
            _row++;
        }
    }

    // ---------------------------------------------------------------- validation

    void OnFormClosing(object? sender, FormClosingEventArgs e)
    {
        if (DialogResult != DialogResult.OK) return;

        foreach (var box in new[] { _hotkeyClip, _hotkeyClean, _hotkeyRecord })
        {
            if (!HotkeyParser.TryParse(box.Spec, out _, out _))
            {
                e.Cancel = true;
                Warn("Every hotkey needs at least one key that is not a modifier (Ctrl, Shift, Alt, Win).");
                box.Focus();
                return;
            }
        }

        var duplicate = new[] { _hotkeyClip.Spec, _hotkeyClean.Spec, _hotkeyRecord.Spec }
            .GroupBy(s => s, StringComparer.OrdinalIgnoreCase)
            .FirstOrDefault(g => g.Count() > 1);
        if (duplicate != null)
        {
            e.Cancel = true;
            Warn("The hotkey " + duplicate.Key + " is used twice. Pick a different key for each action.");
        }
    }

    void Warn(string message)
    {
        MessageBox.Show(this, message, "ClipStrap", MessageBoxButtons.OK, MessageBoxIcon.Warning);
    }

    // ---------------------------------------------------------------- data

    void PopulateChoices()
    {
        foreach (var combo in new[] { _fps, _quality, _encoder, _mode, _display }) combo.Width = 300;
        _audio.Width = 230;

        _fps.Items.Clear();
        foreach (var label in FpsLabels) _fps.Items.Add(label);
        // nearest step, so a config left at 30 shows 30 and not the default
        int fpsIndex = 0;
        int best = int.MaxValue;
        for (int i = 0; i < FpsValues.Length; i++)
        {
            int distance = Math.Abs(FpsValues[i] - _cfg.Fps);
            if (distance < best) { best = distance; fpsIndex = i; }
        }
        _fps.SelectedIndex = fpsIndex;

        _quality.Items.Clear();
        foreach (var label in QualityLabels) _quality.Items.Add(label);
        int quality = Array.IndexOf(QualityValues, _cfg.Quality);
        _quality.SelectedIndex = quality >= 0 ? quality : 1;

        _encoder.Items.Clear();
        foreach (var label in EncoderLabels) _encoder.Items.Add(label);
        _encoder.SelectedIndex = Math.Max(0, Array.IndexOf(EncoderValues, _cfg.Encoder));

        _mode.Items.Clear();
        _mode.Items.Add("Full display");
        _mode.Items.Add("Roblox window only");
        _mode.SelectedIndex = _cfg.CaptureMode == "window" ? 1 : 0;

        _display.Items.Clear();
        var screens = Screen.AllScreens;
        for (int i = 0; i < screens.Length; i++)
        {
            var bounds = screens[i].Bounds;
            _display.Items.Add("Display " + (i + 1) + "  " + bounds.Width + "x" + bounds.Height);
        }
        if (_display.Items.Count == 0) _display.Items.Add("Primary");
        _display.SelectedIndex = Math.Clamp(_cfg.DisplayIndex, 0, _display.Items.Count - 1);

        _clipLength.Value = Math.Clamp(_cfg.ClipSeconds, 5, 600);
        _watermarkFile = Watermark.FileName(_cfg);
        _watermarkPreview.Click += (_, _) => PickWatermark();
        _watermarkName.Click += (_, _) => PickWatermark();
        _options[0] = _cfg.Watermark;
        _options[1] = _cfg.KeepCleanBuffer;
        _options[2] = _cfg.StartBuffer;
        _options[3] = _cfg.StartWithWindows;
        _options[4] = _cfg.PlaySound;
        _folder.Text = _cfg.ClipFolder;
        _hotkeyClip.Spec = _cfg.HotkeyClip;
        _hotkeyClean.Spec = _cfg.HotkeyClipNoCursor;
        _hotkeyRecord.Spec = _cfg.HotkeyRecord;
    }

    void LoadAudioDevices()
    {
        var previous = _audio.SelectedText;
        _audio.Items.Clear();
        _audio.Items.Add("(no audio)");
        foreach (var device in Ffmpeg.ListAudioDevices(_ffmpeg)) _audio.Items.Add(device);

        var wanted = _cfg.AudioDevice;
        if (string.IsNullOrWhiteSpace(wanted) && previous.Length > 0 && previous != "(no audio)") wanted = previous;

        int index = string.IsNullOrWhiteSpace(wanted) ? 0 : _audio.Items.IndexOf(wanted);
        _audio.SelectedIndex = Math.Max(0, index);
        _audio.Invalidate();
    }

    void BrowseFolder()
    {
        using var dialog = new FolderBrowserDialog
        {
            Description = "Where finished clips go",
            SelectedPath = Directory.Exists(_folder.Text) ? _folder.Text : string.Empty,
            UseDescriptionForTitle = true,
        };
        if (dialog.ShowDialog(this) == DialogResult.OK) _folder.Text = dialog.SelectedPath;
    }

    void RunEncoderTest(Control anchor)
    {
        _testResult.ForeColor = Theme.Muted;
        _testResult.Text = "probing...";
        Application.DoEvents();

        var profile = Ffmpeg.Probe(_ffmpeg, _cfg.Encoder, _cfg.Quality, out _);
        bool ok = profile != null;
        _testResult.ForeColor = ok ? Color.FromArgb(120, 230, 140) : Theme.Accent;
        _testResult.Text = ok ? "OK  " + profile : "no encoder answered";
        if (ok) _cfg.EncoderProfile = profile!.ToString()!;
    }

    public void ApplyTo(AppConfig cfg)
    {
        cfg.ClipSeconds = _clipLength.Value;
        cfg.Fps = FpsValues[Math.Clamp(_fps.SelectedIndex, 0, FpsValues.Length - 1)];
        cfg.Quality = QualityValues[Math.Clamp(_quality.SelectedIndex, 0, QualityValues.Length - 1)];
        cfg.Encoder = EncoderValues[Math.Clamp(_encoder.SelectedIndex, 0, EncoderValues.Length - 1)];
        cfg.CaptureMode = _mode.SelectedIndex == 1 ? "window" : "full";
        cfg.DisplayIndex = Math.Max(0, _display.SelectedIndex);
        cfg.AudioDevice = _audio.SelectedIndex <= 0 ? string.Empty : _audio.SelectedText;
        cfg.ClipFolder = _folder.Text;
        cfg.HotkeyClip = _hotkeyClip.Spec;
        cfg.HotkeyClipNoCursor = _hotkeyClean.Spec;
        cfg.HotkeyRecord = _hotkeyRecord.Spec;
        cfg.Watermark = _options[0];
        cfg.WatermarkFile = _watermarkFile;
        cfg.WatermarkX = _wmX;
        cfg.WatermarkY = _wmY;
        cfg.WatermarkW = _wmW;
        cfg.WatermarkH = _wmH;
        cfg.KeepCleanBuffer = _options[1];
        cfg.StartBuffer = _options[2];
        cfg.StartWithWindows = _options[3];
        cfg.PlaySound = _options[4];

        if (cfg.Encoder != "auto" && cfg.Encoder != _originalEncoder) cfg.EncoderProfile = string.Empty;
    }
}
