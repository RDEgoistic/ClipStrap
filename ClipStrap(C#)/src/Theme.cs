using System.Drawing;
using System.Drawing.Drawing2D;
using System.Windows.Forms;

namespace ClipStrap;

/// <summary>Red on black. Every control the settings window uses draws itself from these tokens.</summary>
internal static class Theme
{
    public static readonly Color Bg = Color.FromArgb(9, 9, 11);
    public static readonly Color Surface = Color.FromArgb(18, 18, 21);
    public static readonly Color Field = Color.FromArgb(24, 24, 28);
    public static readonly Color FieldHot = Color.FromArgb(32, 32, 38);
    public static readonly Color Border = Color.FromArgb(44, 44, 51);
    public static readonly Color Line = Color.FromArgb(30, 30, 36);
    public static readonly Color Text = Color.FromArgb(240, 240, 245);
    public static readonly Color Muted = Color.FromArgb(136, 136, 146);
    public static readonly Color Accent = Color.FromArgb(255, 45, 45);
    public static readonly Color AccentDeep = Color.FromArgb(150, 16, 20);
    public static readonly Color AccentGlow = Color.FromArgb(60, 255, 45, 45);

    public static Font Sans(float size, FontStyle style = FontStyle.Regular) =>
        new("Segoe UI", size, style, GraphicsUnit.Point);

    public static Font Mono(float size, FontStyle style = FontStyle.Regular) =>
        new("Consolas", size, style, GraphicsUnit.Point);

    public static GraphicsPath Rounded(Rectangle rect, int radius)
    {
        var path = new GraphicsPath();
        if (radius <= 0)
        {
            path.AddRectangle(rect);
            return path;
        }
        int d = radius * 2;
        if (d > rect.Width) d = rect.Width;
        if (d > rect.Height) d = rect.Height;
        path.AddArc(rect.X, rect.Y, d, d, 180, 90);
        path.AddArc(rect.Right - d, rect.Y, d, d, 270, 90);
        path.AddArc(rect.Right - d, rect.Bottom - d, d, d, 0, 90);
        path.AddArc(rect.X, rect.Bottom - d, d, d, 90, 90);
        path.CloseFigure();
        return path;
    }

    /// <summary>Opaque base under a rounded shape, so the corners do not keep stale pixels.</summary>
    public static void Clear(Graphics g, Control control)
    {
        using var brush = new SolidBrush(Bg);
        g.FillRectangle(brush, control.ClientRectangle);
    }

    public static void FillRounded(Graphics g, Rectangle rect, Color color, int radius)
    {
        using var path = Rounded(rect, radius);
        using var brush = new SolidBrush(color);
        g.FillPath(brush, path);
    }

    public static void StrokeRounded(Graphics g, Rectangle rect, Color color, int radius, float width = 1f)
    {
        var inner = new Rectangle(rect.X, rect.Y, rect.Width - 1, rect.Height - 1);
        using var path = Rounded(inner, radius);
        using var pen = new Pen(color, width);
        g.SmoothingMode = SmoothingMode.AntiAlias;
        g.DrawPath(pen, path);
    }
}

internal sealed class UIButton : Button
{
    bool _hot;
    bool _down;

    public bool Accent { get; set; }
    public bool Ghost { get; set; }

    public UIButton(string text)
    {
        Text = text;
        SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer, true);
        FlatStyle = FlatStyle.Flat;
        FlatAppearance.BorderSize = 0;
        BackColor = Theme.Bg;
        ForeColor = Theme.Text;
        Font = Theme.Sans(9f, FontStyle.Bold);
        SetStyle(ControlStyles.Opaque, true);
        Cursor = Cursors.Hand;
        AutoSize = false;
        Height = 34;
        UseVisualStyleBackColor = false;
    }

    protected override void OnMouseEnter(EventArgs e) { _hot = true; Invalidate(); base.OnMouseEnter(e); }
    protected override void OnMouseLeave(EventArgs e) { _hot = false; _down = false; Invalidate(); base.OnMouseLeave(e); }
    protected override void OnMouseDown(MouseEventArgs e) { _down = true; Invalidate(); base.OnMouseDown(e); }
    protected override void OnMouseUp(MouseEventArgs e) { _down = false; Invalidate(); base.OnMouseUp(e); }

    protected override void OnPaint(PaintEventArgs e)
    {
        var g = e.Graphics;
        g.SmoothingMode = SmoothingMode.AntiAlias;
        Theme.Clear(g, this);
        var rect = new Rectangle(0, 0, Width, Height);
        var body = new Rectangle(1, 1, Width - 2, Height - 2);

        Color fill;
        Color border;
        Color text;

        if (Accent)
        {
            fill = _down ? Color.FromArgb(190, 24, 26) : _hot ? Theme.Accent : Color.FromArgb(216, 32, 34);
            border = _hot ? Theme.Accent : Theme.AccentDeep;
            text = Color.White;
        }
        else if (Ghost)
        {
            fill = _down ? Theme.FieldHot : _hot ? Theme.Field : Color.Transparent;
            border = _hot ? Theme.Accent : Theme.Border;
            text = _hot ? Theme.Text : Theme.Muted;
        }
        else
        {
            fill = _down ? Color.FromArgb(40, 40, 47) : _hot ? Theme.FieldHot : Theme.Field;
            border = _hot ? Color.FromArgb(90, 255, 60, 60) : Theme.Border;
            text = Theme.Text;
        }

        if (fill.A > 0) Theme.FillRounded(g, body, fill, 6);
        if (Accent && _hot)
        {
            using var glow = new Pen(Color.FromArgb(70, 255, 45, 45), 2f);
            using var glowPath = Theme.Rounded(new Rectangle(0, 0, Width - 1, Height - 1), 7);
            g.DrawPath(glow, glowPath);
        }
        Theme.StrokeRounded(g, body, border, 6);
        TextRenderer.DrawText(g, Text, Font, rect, text,
            TextFormatFlags.HorizontalCenter | TextFormatFlags.VerticalCenter | TextFormatFlags.EndEllipsis);
    }
}

/// <summary>Dark replacement for ComboBox: the closed control is painted here, the list is a themed menu.</summary>
internal sealed class UICombo : Control
{
    readonly List<string> _items = new();
    int _index;
    bool _hot;
    bool _open;

    public event EventHandler? SelectedIndexChanged;

    public UICombo()
    {
        SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer
                 | ControlStyles.Selectable | ControlStyles.Opaque, true);
        BackColor = Theme.Bg;
        Height = 30;
        Width = 320;
        Cursor = Cursors.Hand;
        Font = Theme.Sans(9.5f);
        ForeColor = Theme.Text;
        TabStop = true;
    }

    public IList<string> Items => _items;

    public int SelectedIndex
    {
        get => _index;
        set
        {
            if (value < -1 || value >= _items.Count || value == _index) return;
            _index = value;
            Invalidate();
            SelectedIndexChanged?.Invoke(this, EventArgs.Empty);
        }
    }

    public string SelectedText => _index >= 0 && _index < _items.Count ? _items[_index] : string.Empty;

    protected override void OnMouseEnter(EventArgs e) { _hot = true; Invalidate(); base.OnMouseEnter(e); }
    protected override void OnMouseLeave(EventArgs e) { _hot = false; Invalidate(); base.OnMouseLeave(e); }

    protected override void OnMouseUp(MouseEventArgs e)
    {
        base.OnMouseUp(e);
        OpenList();
    }

    protected override void OnKeyDown(KeyEventArgs e)
    {
        base.OnKeyDown(e);
        if (e.KeyCode is Keys.Space or Keys.Enter or Keys.Down) OpenList();
        else if (e.KeyCode is Keys.Up && _index > 0) SelectedIndex = _index - 1;
        else if (e.KeyCode is Keys.Down && _index < _items.Count - 1) SelectedIndex = _index + 1;
    }

    void OpenList()
    {
        if (_open || _items.Count == 0) return;
        _open = true;
        Focus();

        var menu = new ContextMenuStrip
        {
            Renderer = new DarkRenderer(),
            BackColor = Theme.Surface,
            ForeColor = Theme.Text,
            Font = Theme.Sans(9.5f),
            ShowImageMargin = false,
            DropShadowEnabled = true,
        };
        menu.Closed += (_, _) => { _open = false; Invalidate(); };

        for (int i = 0; i < _items.Count; i++)
        {
            int index = i;
            var item = new ToolStripMenuItem(_items[i])
            {
                ForeColor = i == _index ? Theme.Accent : Theme.Text,
                AutoSize = false,
                Size = new Size(Math.Max(Width, 160), 28),
            };
            item.Click += (_, _) => SelectedIndex = index;
            menu.Items.Add(item);
        }

        menu.Show(this, new Point(0, Height + 2));
    }

    protected override void OnPaint(PaintEventArgs e)
    {
        var g = e.Graphics;
        g.SmoothingMode = SmoothingMode.AntiAlias;
        Theme.Clear(g, this);
        var body = new Rectangle(0, 0, Width - 1, Height - 1);
        Theme.FillRounded(g, body, _hot ? Theme.FieldHot : Theme.Field, 6);
        Theme.StrokeRounded(g, body, _hot ? Color.FromArgb(90, 255, 60, 60) : Theme.Border, 6);

        var textRect = new Rectangle(10, 0, Width - 34, Height);
        TextRenderer.DrawText(g, SelectedText, Font, textRect, Theme.Text,
            TextFormatFlags.Left | TextFormatFlags.VerticalCenter | TextFormatFlags.EndEllipsis);

        using var pen = new Pen(_hot ? Theme.Accent : Theme.Muted, 1.6f);
        int cx = Width - 17, cy = Height / 2;
        g.DrawLines(pen, new[] { new Point(cx - 4, cy - 2), new Point(cx, cy + 2), new Point(cx + 4, cy - 2) });
    }
}

/// <summary>− / value / + so the clip length is adjustable without typing.</summary>
internal sealed class UIStepper : Control
{
    readonly UIButton _minus;
    readonly UIButton _plus;
    readonly TextBox _value;

    public int Minimum { get; set; } = 5;
    public int Maximum { get; set; } = 600;
    public int Step { get; set; } = 5;

    public event EventHandler? ValueChanged;

    public UIStepper()
    {
        SetStyle(ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer | ControlStyles.Opaque, true);
        BackColor = Theme.Bg;
        Size = new Size(150, 30);

        _minus = new UIButton("\u2212") { Size = new Size(30, 30), Font = Theme.Sans(12f, FontStyle.Bold) };
        _plus = new UIButton("+") { Size = new Size(30, 30), Font = Theme.Sans(12f, FontStyle.Bold) };
        _value = new TextBox
        {
            BorderStyle = BorderStyle.None,
            BackColor = Theme.Field,
            ForeColor = Theme.Text,
            Font = Theme.Mono(11f),
            TextAlign = HorizontalAlignment.Center,
            Width = 84,
            Text = "30",
        };

        _minus.Click += (_, _) => Value -= Step;
        _plus.Click += (_, _) => Value += Step;
        _value.TextChanged += (_, _) =>
        {
            if (int.TryParse(_value.Text, out var parsed)) _pending = Math.Clamp(parsed, Minimum, Maximum);
        };
        _value.Leave += (_, _) => _value.Text = Value.ToString();

        Controls.Add(_minus);
        Controls.Add(_value);
        Controls.Add(_plus);
        LayoutChildren();
    }

    int _pending = 30;

    public int Value
    {
        get => _pending;
        set
        {
            int clamped = Math.Clamp(value, Minimum, Maximum);
            if (clamped == _pending && _value.Text == clamped.ToString()) return;
            _pending = clamped;
            _value.Text = clamped.ToString();
            ValueChanged?.Invoke(this, EventArgs.Empty);
        }
    }

    void LayoutChildren()
    {
        if (_minus is null || _value is null || _plus is null) return;
        _minus.Location = new Point(0, 0);
        _value.Location = new Point(38, (Height - _value.PreferredHeight) / 2);
        _plus.Location = new Point(Width - 30, 0);
    }

    protected override void OnResize(EventArgs e)
    {
        base.OnResize(e);
        LayoutChildren();
    }

    protected override void OnPaint(PaintEventArgs e)
    {
        var g = e.Graphics;
        g.SmoothingMode = SmoothingMode.AntiAlias;
        Theme.Clear(g, this);
        var body = new Rectangle(30, 0, Width - 60, Height - 1);
        Theme.FillRounded(g, body, Theme.Field, 6);
        Theme.StrokeRounded(g, body, Theme.Border, 6);
    }

    protected override void OnGotFocus(EventArgs e)
    {
        base.OnGotFocus(e);
        _value.Focus();
        _value.SelectAll();
    }
}

internal sealed class UICheck : CheckBox
{
    bool _hot;

    public UICheck(string text)
    {
        Text = text;
        SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer
                 | ControlStyles.Opaque, true);
        BackColor = Theme.Bg;
        ForeColor = Theme.Text;
        Font = Theme.Sans(9.5f);
        AutoSize = false;
        Height = 24;
        Width = 320;
        Cursor = Cursors.Hand;
        Padding = new Padding(0);
    }

    protected override void OnMouseEnter(EventArgs e) { _hot = true; Invalidate(); base.OnMouseEnter(e); }
    protected override void OnMouseLeave(EventArgs e) { _hot = false; Invalidate(); base.OnMouseLeave(e); }

    protected override void OnPaint(PaintEventArgs e)
    {
        var g = e.Graphics;
        g.SmoothingMode = SmoothingMode.AntiAlias;
        Theme.Clear(g, this);

        var box = new Rectangle(0, (Height - 16) / 2, 16, 16);
        if (Checked) Theme.FillRounded(g, box, Theme.Accent, 4);
        else Theme.FillRounded(g, box, Theme.Field, 4);
        Theme.StrokeRounded(g, box, Checked ? Theme.Accent : _hot ? Color.FromArgb(90, 255, 60, 60) : Theme.Border, 4);

        if (Checked)
        {
            using var pen = new Pen(Color.White, 2f) { StartCap = LineCap.Round, EndCap = LineCap.Round };
            g.DrawLines(pen, new[]
            {
                new Point(box.X + 4, box.Y + 8),
                new Point(box.X + 7, box.Y + 11),
                new Point(box.X + 12, box.Y + 5),
            });
        }

        TextRenderer.DrawText(g, Text, Font, new Rectangle(24, 0, Width - 24, Height), Theme.Text,
            TextFormatFlags.Left | TextFormatFlags.VerticalCenter);
    }
}

/// <summary>Stack of toggle rows painted by one control. No child controls, so no repaint seams.</summary>
internal sealed class OptionList : Control
{
    readonly string[] _labels;
    readonly bool[] _values;
    int _hotRow = -1;

    public event EventHandler? Changed;

    public OptionList(params string[] labels)
    {
        _labels = labels;
        _values = new bool[labels.Length];
        SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer
                 | ControlStyles.Opaque | ControlStyles.ResizeRedraw, true);
        BackColor = Theme.Bg;
        Font = Theme.Sans(9.5f);
        Height = RowHeight * labels.Length;
        Cursor = Cursors.Hand;
    }

    public int RowHeight { get; set; } = 30;

    public bool this[int index]
    {
        get => _values[index];
        set
        {
            if (_values[index] == value) return;
            _values[index] = value;
            Invalidate();
            Changed?.Invoke(this, EventArgs.Empty);
        }
    }

    int RowAt(int y) => y / Math.Max(1, RowHeight) is var row && row >= 0 && row < _labels.Length ? row : -1;

    protected override void OnMouseMove(MouseEventArgs e)
    {
        base.OnMouseMove(e);
        int row = RowAt(e.Y);
        if (row != _hotRow)
        {
            _hotRow = row;
            Invalidate();
        }
    }

    protected override void OnMouseLeave(EventArgs e)
    {
        _hotRow = -1;
        Invalidate();
        base.OnMouseLeave(e);
    }

    protected override void OnMouseClick(MouseEventArgs e)
    {
        base.OnMouseClick(e);
        int row = RowAt(e.Y);
        if (row >= 0) this[row] = !_values[row];
    }

    protected override void OnPaint(PaintEventArgs e)
    {
        var g = e.Graphics;
        g.SmoothingMode = SmoothingMode.AntiAlias;
        using var bg = new SolidBrush(Theme.Bg);
        g.FillRectangle(bg, ClientRectangle);

        for (int row = 0; row < _labels.Length; row++)
        {
            int top = row * RowHeight;
            var hit = new Rectangle(0, top, Width, RowHeight - 2);
            if (row == _hotRow) Theme.FillRounded(g, hit, Theme.Field, 6);

            var box = new Rectangle(4, top + (RowHeight - 2 - 16) / 2, 16, 16);
            if (_values[row]) Theme.FillRounded(g, box, Theme.Accent, 4);
            else Theme.FillRounded(g, box, Theme.Field, 4);
            Theme.StrokeRounded(g, box, _values[row] ? Theme.Accent : Theme.Border, 4);

            if (_values[row])
            {
                using var pen = new Pen(Color.White, 2f) { StartCap = LineCap.Round, EndCap = LineCap.Round };
                g.DrawLines(pen, new[]
                {
                    new Point(box.X + 4, box.Y + 8),
                    new Point(box.X + 7, box.Y + 11),
                    new Point(box.X + 12, box.Y + 5),
                });
            }

            TextRenderer.DrawText(g, _labels[row], Font, new Rectangle(30, top, Width - 34, RowHeight - 2),
                _values[row] ? Theme.Text : Theme.Muted, TextFormatFlags.Left | TextFormatFlags.VerticalCenter);
        }
    }
}

/// <summary>Read-only key capture field. Click, press the combination, done.</summary>
internal sealed class HotkeyBox : Control
{
    string _spec = string.Empty;
    bool _hot;

    public event EventHandler? SpecChanged;

    public HotkeyBox()
    {
        SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer
                 | ControlStyles.Selectable | ControlStyles.Opaque, true);
        BackColor = Theme.Bg;
        Height = 30;
        Font = Theme.Mono(10f);
        Cursor = Cursors.Hand;
        TabStop = true;
    }

    public string Spec
    {
        get => _spec;
        set
        {
            _spec = value ?? string.Empty;
            Invalidate();
            SpecChanged?.Invoke(this, EventArgs.Empty);
        }
    }

    protected override void OnMouseEnter(EventArgs e) { _hot = true; Invalidate(); base.OnMouseEnter(e); }
    protected override void OnMouseLeave(EventArgs e) { _hot = false; Invalidate(); base.OnMouseLeave(e); }
    protected override void OnGotFocus(EventArgs e) { Invalidate(); base.OnGotFocus(e); }
    protected override void OnLostFocus(EventArgs e) { Invalidate(); base.OnLostFocus(e); }

    protected override void OnMouseDown(MouseEventArgs e)
    {
        base.OnMouseDown(e);
        Focus();
    }

    protected override bool IsInputKey(Keys keyData) => true;

    protected override void OnKeyDown(KeyEventArgs e)
    {
        e.Handled = true;
        e.SuppressKeyPress = true;

        var key = e.KeyCode;
        if (key == Keys.Escape) return;
        if (key is Keys.ControlKey or Keys.ShiftKey or Keys.Menu or Keys.LWin or Keys.RWin or Keys.None) return;

        var parts = new List<string>();
        if (e.Control) parts.Add("Ctrl");
        if (e.Shift) parts.Add("Shift");
        if (e.Alt) parts.Add("Alt");
        parts.Add(KeyName.Format(key));
        Spec = string.Join("+", parts);
        base.OnKeyDown(e);
    }

    protected override void OnPaint(PaintEventArgs e)
    {
        var g = e.Graphics;
        g.SmoothingMode = SmoothingMode.AntiAlias;
        Theme.Clear(g, this);
        bool active = Focused;
        var body = new Rectangle(0, 0, Width - 1, Height - 1);

        Theme.FillRounded(g, body, active ? Theme.FieldHot : Theme.Field, 6);
        if (active)
        {
            using var glow = new Pen(Color.FromArgb(70, 255, 45, 45), 2f);
            using var path = Theme.Rounded(new Rectangle(0, 0, Width - 1, Height - 1), 7);
            g.DrawPath(glow, path);
        }
        Theme.StrokeRounded(g, body, active ? Theme.Accent : _hot ? Color.FromArgb(90, 255, 60, 60) : Theme.Border, 6);

        TextRenderer.DrawText(g, _spec, Font, body, active ? Theme.Accent : Theme.Text,
            TextFormatFlags.HorizontalCenter | TextFormatFlags.VerticalCenter);
    }
}

/// <summary>Field wrapper: paints the dark rounded box, the editable text lives inside.</summary>
internal sealed class UIInput : Control
{
    readonly TextBox _box = new()
    {
        BorderStyle = BorderStyle.None,
        BackColor = Theme.Field,
        ForeColor = Theme.Text,
        Font = Theme.Mono(9f),
    };

    bool _hot;

    public UIInput()
    {
        SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer
                 | ControlStyles.Opaque, true);
        BackColor = Theme.Bg;
        Height = 30;
        Controls.Add(_box);
        _box.TextChanged += (_, _) => TextChanged?.Invoke(this, EventArgs.Empty);
        _box.GotFocus += (_, _) => Invalidate();
        _box.LostFocus += (_, _) => Invalidate();
        _box.Location = new Point(10, 7);
    }

    public new event EventHandler? TextChanged;

    public bool ReadOnly
    {
        get => _box.ReadOnly;
        set => _box.ReadOnly = value;
    }

    [System.Diagnostics.CodeAnalysis.AllowNull]
    public override string Text
    {
        get => _box.Text;
        set => _box.Text = value ?? string.Empty;
    }

    protected override void OnResize(EventArgs e)
    {
        base.OnResize(e);
        _box.Width = Math.Max(10, Width - 20);
        _box.Location = new Point(10, (Height - _box.PreferredHeight) / 2);
    }

    protected override void OnMouseEnter(EventArgs e) { _hot = true; Invalidate(); base.OnMouseEnter(e); }
    protected override void OnMouseLeave(EventArgs e) { _hot = false; Invalidate(); base.OnMouseLeave(e); }
    protected override void OnMouseDown(MouseEventArgs e) { Focus(); _box.Focus(); base.OnMouseDown(e); }

    protected override void OnPaint(PaintEventArgs e)
    {
        var g = e.Graphics;
        g.SmoothingMode = SmoothingMode.AntiAlias;
        Theme.Clear(g, this);
        var body = new Rectangle(0, 0, Width - 1, Height - 1);
        bool active = _box.Focused;
        Theme.FillRounded(g, body, active ? Theme.FieldHot : Theme.Field, 6);
        Theme.StrokeRounded(g, body, active ? Theme.Accent : _hot ? Color.FromArgb(90, 255, 60, 60) : Theme.Border, 6);
    }
}

internal sealed class DarkColorTable : ProfessionalColorTable
{
    public override Color ToolStripDropDownBackground => Theme.Surface;
    public override Color ImageMarginGradientBegin => Theme.Surface;
    public override Color ImageMarginGradientMiddle => Theme.Surface;
    public override Color ImageMarginGradientEnd => Theme.Surface;
    public override Color MenuBorder => Theme.Border;
    public override Color MenuItemBorder => Theme.AccentDeep;
    public override Color MenuItemSelected => Color.FromArgb(58, 255, 45, 45);
    public override Color MenuItemSelectedGradientBegin => Color.FromArgb(58, 255, 45, 45);
    public override Color MenuItemSelectedGradientEnd => Color.FromArgb(58, 255, 45, 45);
    public override Color SeparatorDark => Theme.Line;
    public override Color SeparatorLight => Theme.Line;
    public override Color CheckBackground => Theme.AccentDeep;
    public override Color CheckSelectedBackground => Theme.Accent;
    public override Color ButtonSelectedBorder => Theme.Border;
}

internal sealed class DarkRenderer : ToolStripProfessionalRenderer
{
    public DarkRenderer() : base(new DarkColorTable())
    {
        RoundedEdges = false;
    }

    protected override void OnRenderItemText(ToolStripItemTextRenderEventArgs e)
    {
        e.TextColor = !e.Item.Enabled ? Theme.Muted : e.Item.Selected ? Color.White : e.TextColor;
        base.OnRenderItemText(e);
    }

    protected override void OnRenderToolStripBackground(ToolStripRenderEventArgs e)
    {
        using var brush = new SolidBrush(Theme.Bg);
        e.Graphics.FillRectangle(brush, e.AffectedBounds);
    }

    protected override void OnRenderToolStripBorder(ToolStripRenderEventArgs e)
    {
        using var pen = new Pen(Theme.Border);
        var rect = new Rectangle(0, 0, e.ToolStrip.Width - 1, e.ToolStrip.Height - 1);
        e.Graphics.DrawRectangle(pen, rect);
    }

    protected override void OnRenderSeparator(ToolStripSeparatorRenderEventArgs e)
    {
        using var pen = new Pen(Theme.Line);
        int y = e.Item.Height / 2;
        e.Graphics.DrawLine(pen, 8, y, e.Item.Width - 8, y);
    }
}

/// <summary>Small preview of the corner image, so the picker shows what will be stamped.</summary>
internal sealed class UIImage : Control
{
    Image? _image;

    public UIImage()
    {
        SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer
                 | ControlStyles.Opaque, true);
        BackColor = Theme.Bg;
        Width = 30;
        Height = 30;
        Font = Theme.Sans(8f, FontStyle.Bold);
    }

    public void Load(string? path)
    {
        var previous = _image;
        _image = null;
        previous?.Dispose();

        if (path != null && File.Exists(path))
        {
            try
            {
                using var stream = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite);
                using var decoded = Image.FromStream(stream);
                // a copy, the stream is gone after this line
                _image = new Bitmap(decoded);
            }
            catch
            {
                _image = null;
            }
        }
        Invalidate();
    }

    protected override void OnPaint(PaintEventArgs e)
    {
        var g = e.Graphics;
        g.SmoothingMode = SmoothingMode.AntiAlias;
        Theme.Clear(g, this);
        var body = new Rectangle(0, 0, Width - 1, Height - 1);
        Theme.FillRounded(g, body, Theme.Field, 6);

        var inner = new Rectangle(body.X + 4, body.Y + 4, body.Width - 8, body.Height - 8);
        if (_image == null)
        {
            TextRenderer.DrawText(g, "NONE", Font, inner, Theme.Muted, TextFormatFlags.HorizontalCenter | TextFormatFlags.VerticalCenter);
        }
        else
        {
            float scale = Math.Min((float)inner.Width / _image.Width, (float)inner.Height / _image.Height);
            int w = Math.Max(1, (int)(_image.Width * scale));
            int h = Math.Max(1, (int)(_image.Height * scale));
            var fit = new Rectangle(inner.X + (inner.Width - w) / 2, inner.Y + (inner.Height - h) / 2, w, h);
            g.InterpolationMode = InterpolationMode.HighQualityBicubic;
            g.DrawImage(_image, fit);
        }

        Theme.StrokeRounded(g, body, Theme.Border, 6);
    }
}
