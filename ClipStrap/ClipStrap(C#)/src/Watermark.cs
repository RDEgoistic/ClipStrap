namespace ClipStrap;

/// <summary>
/// Where the watermark sits, in frame pixels of the capture: X/Y measured from the top left,
/// W/H the stamped size. Stored absolute so the clip looks the same no matter how the game moves.
/// </summary>
internal readonly record struct WatermarkBox(int X, int Y, int W, int H)
{
    public override string ToString() => W + "x" + H + "+" + X + "+" + Y;
}

/// <summary>
/// The default PNG is embedded in the exe and unpacked next to the config, so the app stays one
/// file; a picked image is copied there under its own name. Only applied on save: burning it into
/// the live pipeline cost ~90% of a core per buffer, which is exactly what this app is not allowed
/// to do.
/// </summary>
internal static class Watermark
{
    /// <summary>Default width as a share of the frame, and the margin from the corner.</summary>
    public const double WidthFraction = 0.34;
    public const int Margin = 24;

    public const string DefaultName = "asta.png";

    public static readonly string[] PickFilter = { "png", "jpg", "jpeg", "bmp", "webp" };

    public static string FileName(AppConfig? cfg) =>
        cfg == null || string.IsNullOrWhiteSpace(cfg.WatermarkFile) ? DefaultName : cfg.WatermarkFile;

    public static bool IsDefault(AppConfig? cfg) =>
        string.Equals(FileName(cfg), DefaultName, StringComparison.OrdinalIgnoreCase);

    public static string PathOf(string fileName) => Path.Combine(AppPaths.Data, fileName);

    /// <summary>The image to stamp, unpacking the embedded default on first use.</summary>
    public static string EnsureFile(AppConfig? cfg = null)
    {
        var name = FileName(cfg);
        if (string.Equals(name, DefaultName, StringComparison.OrdinalIgnoreCase)) return Assets.Extract(DefaultName) ?? PathOf(DefaultName);

        var path = PathOf(name);
        if (File.Exists(path)) return path;
        // the picked file vanished: the app still has to save something rather than skip the stamp
        return Assets.Extract(DefaultName) ?? path;
    }

    /// <summary>Copy a picked image next to the config. Answers the stored file name, or null.</summary>
    public static string? Adopt(string source)
    {
        try
        {
            AppPaths.EnsureData();
            var extension = Path.GetExtension(source).TrimStart('.').ToLowerInvariant();
            var name = "user-watermark." + (extension == "jpeg" ? "jpg" : extension);
            var target = PathOf(name);
            if (!string.Equals(Path.GetFullPath(source), Path.GetFullPath(target), StringComparison.OrdinalIgnoreCase))
            {
                File.Copy(source, target, overwrite: true);
            }
            return name;
        }
        catch
        {
            return null;
        }
    }

    /// <summary>The box a frame of this size gets when the user has not dragged one yet: bottom left.</summary>
    public static WatermarkBox Default(int frameWidth, int frameHeight)
    {
        int w = Math.Max(16, (int)Math.Round(frameWidth * WidthFraction) & ~1);
        int h = Math.Max(16, w & ~1);
        return Place(w, h, frameWidth, frameHeight);
    }

    /// <summary>Pixel bounds on the stored rect that keep the image inside the frame.</summary>
    public static WatermarkBox Clamp(WatermarkBox box, int frameWidth, int frameHeight)
    {
        int w = Math.Clamp(box.W, 16, Math.Max(16, frameWidth));
        int h = Math.Clamp(box.H, 16, Math.Max(16, frameHeight));
        int x = Math.Clamp(box.X, 0, Math.Max(0, frameWidth - w));
        int y = Math.Clamp(box.Y, 0, Math.Max(0, frameHeight - h));
        return new WatermarkBox(x & ~1, y & ~1, w & ~1, h & ~1);
    }

    /// <summary>Bottom left with the margin, for a given stamped size.</summary>
    public static WatermarkBox Place(int w, int h, int frameWidth, int frameHeight) =>
        Clamp(new WatermarkBox(Margin, frameHeight - h - Margin, w, h), frameWidth, frameHeight);

    /// <summary>The stored box, or the bottom-left default when the user has not changed it.</summary>
    public static WatermarkBox Resolve(AppConfig cfg, int frameWidth, int frameHeight)
    {
        if (cfg.WatermarkW > 0 && cfg.WatermarkH > 0)
        {
            return Clamp(new WatermarkBox(cfg.WatermarkX, cfg.WatermarkY, cfg.WatermarkW, cfg.WatermarkH), frameWidth, frameHeight);
        }
        return Default(frameWidth, frameHeight);
    }

    /// <summary>Graphics plus the two-input filter graph that stamps the box.</summary>
    public static string[] FilterComplex(string imagePath, WatermarkBox box)
    {
        int w = box.W & ~1;
        int h = box.H & ~1;
        int x = Math.Max(0, box.X) & ~1;
        int y = Math.Max(0, box.Y) & ~1;
        var graph =
            "[1:v]scale=" + w + ":" + h + ":force_original_aspect_ratio=decrease," +
            "pad=" + w + ":" + h + ":0:0:color=black@0.0,setsar=1[wm];" +
            "[0:v][wm]overlay=x=" + x + ":y=" + y + ":format=yuv420:shortest=1[out]";
        return new[] { "-loop", "1", "-i", imagePath, "-filter_complex", graph, "-map", "[out]", "-map", "0:a?" };
    }
}
