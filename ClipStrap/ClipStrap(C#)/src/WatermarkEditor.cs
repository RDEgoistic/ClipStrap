using System.Drawing;
using System.Windows.Forms;

namespace ClipStrap;

/// <summary>
/// The watermark laid over the live screen at the exact size it is stamped. Dragging the middle
/// moves it, dragging a corner resizes it, and the result is a box in frame pixels of the capture
/// — so what you place is what the clip gets, without a test clip.
/// </summary>
internal sealed class WatermarkEditor : Form
{
    readonly CaptureRegion _frame;
    readonly Rectangle _screen;
    readonly Image? _image;
    readonly string _path;

    Point _downCursor;
    Point _startTopLeft;
    Size _startSize;
    Handle _active = Handle.None;

    enum Handle { None, Move, TopLeft, TopRight, BottomLeft, BottomRight }

    const int HandleSize = 14;
    const int MinSide = 24;

    /// <summary>Committing the box, or null when the user backed out.</summary>
    public WatermarkBox? Result { get; private set; }

    public WatermarkEditor(AppConfig cfg, CaptureRegion frame)
    {
        _frame = frame;
        _screen = Screen.FromPoint(new Point(frame.X, frame.Y)).Bounds;

        var path = Watermark.EnsureFile(cfg);
        _path = path;
        _image = LoadImage(path);

        FormBorderStyle = FormBorderStyle.None;
        ShowInTaskbar = false;
        TopMost = true;
        StartPosition = FormStartPosition.Manual;
        BackColor = Theme.Bg;
        DoubleBuffered = true;
        KeyPreview = true;
        Bounds = _screen;
        Cursor = Cursors.SizeAll;

        Result = null;
    }

    public WatermarkBox Box { get; set; }

    static Image? LoadImage(string path)
    {
        try
        {
            using var stream = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite);
            using var decoded = Image.FromStream(stream);
            return new Bitmap(decoded);
        }
        catch
        {
            return null;
        }
    }

    /// <summary>Where the box lands, in this window's client coordinates.</summary>
    Point ClientPoint(int screenX, int screenY) => new(screenX - _screen.X, screenY - _screen.Y);

    Rectangle ScreenRect(WatermarkBox box) =>
        RectangleToScreen(new Rectangle(ClientPoint(box.X, box.Y), new Size(box.W, box.H)));

    // the capture is the screen minus the capture offset, so screen pixels map 1:1 onto frame pixels
    WatermarkBox BoxFrom(Rectangle screenBox) =>
        Watermark.Clamp(new WatermarkBox(screenBox.X - _screen.X, screenBox.Y - _screen.Y, screenBox.Width, screenBox.Height),
                        _frame.Width, _frame.Height);

    Handle HandleAt(Point p, Rectangle box)
    {
        int s = HandleSize;
        var corners = new (Handle H, Rectangle R)[]
        {
            (Handle.TopLeft, new Rectangle(box.Left - s / 2, box.Top - s / 2, s, s)),
            (Handle.TopRight, new Rectangle(box.Right - s / 2, box.Top - s / 2, s, s)),
            (Handle.BottomLeft, new Rectangle(box.Left - s / 2, box.Bottom - s / 2, s, s)),
            (Handle.BottomRight, new Rectangle(box.Right - s / 2, box.Bottom - s / 2, s, s)),
        };
        foreach (var (h, r) in corners)
        {
            if (r.Contains(p)) return h;
        }
        return box.Contains(p) ? Handle.Move : Handle.None;
    }

    protected override void OnMouseDown(MouseEventArgs e)
    {
        base.OnMouseDown(e);
        if (e.Button != MouseButtons.Left) return;
        _active = HandleAt(PointToScreen(e.Location), ScreenRect(Box));
        if (_active == Handle.None) return;
        _downCursor = Cursor.Position;
        _startTopLeft = new Point(Box.X, Box.Y);
        _startSize = new Size(Box.W, Box.H);
    }

    protected override void OnMouseMove(MouseEventArgs e)
    {
        base.OnMouseMove(e);

        if (_active == Handle.None)
        {
            Cursor = HandleAt(PointToScreen(e.Location), ScreenRect(Box)) switch
            {
                Handle.Move => Cursors.SizeAll,
                Handle.TopLeft or Handle.BottomRight => Cursors.SizeNWSE,
                Handle.TopRight or Handle.BottomLeft => Cursors.SizeNESW,
                _ => Cursors.Cross,
            };
            return;
        }

        int dx = Cursor.Position.X - _downCursor.X;
        int dy = Cursor.Position.Y - _downCursor.Y;
        int left = _startTopLeft.X, top = _startTopLeft.Y;
        int right = left + _startSize.Width, bottom = top + _startSize.Height;

        switch (_active)
        {
            case Handle.Move:
                left += dx; right += dx; top += dy; bottom += dy;
                break;
            case Handle.TopLeft:
                left += dx; top += dy;
                break;
            case Handle.TopRight:
                right += dx; top += dy;
                break;
            case Handle.BottomLeft:
                left += dx; bottom += dy;
                break;
            case Handle.BottomRight:
                right += dx; bottom += dy;
                break;
        }

        // keep the dragged edge on the far side of the opposite one
        if (right - left < MinSide) { if (_active is Handle.TopLeft or Handle.BottomLeft) left = right - MinSide; else right = left + MinSide; }
        if (bottom - top < MinSide) { if (_active is Handle.TopLeft or Handle.TopRight) top = bottom - MinSide; else bottom = top + MinSide; }

        Box = BoxFrom(new Rectangle(left, top, right - left, bottom - top));
        Invalidate();
    }
    protected override void OnMouseUp(MouseEventArgs e)
    {
        _active = Handle.None;
        base.OnMouseUp(e);
    }

    protected override void OnKeyDown(KeyEventArgs e)
    {
        base.OnKeyDown(e);
        if (e.KeyCode == Keys.Escape)
        {
            Result = null;
            DialogResult = DialogResult.Cancel;
            Close();
        }
        else if (e.KeyCode == Keys.Enter)
        {
            Result = Box;
            DialogResult = DialogResult.OK;
            Close();
        }
        else if (e.KeyCode is Keys.Left or Keys.Right or Keys.Up or Keys.Down)
        {
            int step = e.Shift ? 10 : 1;
            int x = Box.X + (e.KeyCode == Keys.Left ? -step : e.KeyCode == Keys.Right ? step : 0);
            int y = Box.Y + (e.KeyCode == Keys.Up ? -step : e.KeyCode == Keys.Down ? step : 0);
            Box = Watermark.Clamp(new WatermarkBox(x, y, Box.W, Box.H), _frame.Width, _frame.Height);
            Invalidate();
        }
        else if (e.KeyCode is Keys.Oemplus or Keys.Add or Keys.OemMinus or Keys.Subtract)
        {
            int factor = e.KeyCode is Keys.Oemplus or Keys.Add ? 10 : -10;
            int w = Math.Max(MinSide, Box.W + factor);
            int cx = Box.X + Box.W / 2, cy = Box.Y + Box.H / 2;
            Box = Watermark.Clamp(new WatermarkBox(cx - w / 2, cy - w / 2, w, w), _frame.Width, _frame.Height);
            Invalidate();
        }
    }

    protected override void OnPaint(PaintEventArgs e)
    {
        var g = e.Graphics;
        g.SmoothingMode = System.Drawing.Drawing2D.SmoothingMode.AntiAlias;

        // a faint wash so the overlay reads as a placement screen, not as a new desktop
        using (var wash = new SolidBrush(Color.FromArgb(26, 0, 0, 0))) g.FillRectangle(wash, ClientRectangle);

        var origin = ClientPoint(Box.X, Box.Y);
        var rect = new Rectangle(origin.X, origin.Y, Box.W, Box.H);
        {
            // image and frame share the same pixels on screen, so no scaling here
            if (_image != null)
            {
                g.InterpolationMode = System.Drawing.Drawing2D.InterpolationMode.HighQualityBicubic;
                g.DrawImage(_image, rect);
            }
            using var stroke = new Pen(Theme.Accent, 1.5f) { DashStyle = System.Drawing.Drawing2D.DashStyle.Dash };
            g.DrawRectangle(stroke, rect);

            using var corner = new SolidBrush(Theme.Accent);
            int s = HandleSize;
            foreach (var p in new[]
                     {
                         new Point(rect.Left, rect.Top), new Point(rect.Right, rect.Top),
                         new Point(rect.Left, rect.Bottom), new Point(rect.Right, rect.Bottom),
                     })
            {
                g.FillRectangle(corner, p.X - s / 2, p.Y - s / 2, s, s);
            }
        }

        DrawBanner(g);
    }

    void DrawBanner(Graphics g)
    {
        var text = "Drag the image to move it  ·  drag a corner to resize  ·  Enter saves  ·  Esc cancels\n" +
                   Box + "   in a " + _frame.Width + "x" + _frame.Height + " clip  ·  " + Path.GetFileName(_path);
        using var font = Theme.Sans(9.5f, FontStyle.Bold);
        var size = TextRenderer.MeasureText(text, font);
        var pad = new Rectangle(16, 16, size.Width + 28, size.Height + 18);
        using (var path = Theme.Rounded(pad, 6))
        using (var fill = new SolidBrush(Color.FromArgb(235, 9, 9, 11)))
        using (var pen = new Pen(Theme.Accent, 1.5f))
        {
            g.FillPath(fill, path);
            g.DrawPath(pen, path);
        }
        TextRenderer.DrawText(g, text, font, pad, Theme.Text,
            TextFormatFlags.Left | TextFormatFlags.VerticalCenter | TextFormatFlags.WordBreak);
    }
}
