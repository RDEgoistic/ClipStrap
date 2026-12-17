using System.Drawing;
using System.Text.Json;
using System.Windows.Forms;

namespace ClipStrap;

internal static class AppPaths
{
    public static string Data { get; } = Path.Combine(
        Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "ClipStrap");

    public static string DefaultClipFolder { get; } = Path.Combine(
        Environment.GetFolderPath(Environment.SpecialFolder.MyVideos), "ClipStrap");

    public static string ConfigFile => Path.Combine(Data, "config.json");

    public static void EnsureData()
    {
        Directory.CreateDirectory(Data);
    }
}

internal sealed class AppConfig
{
    // clip length kept in the shadow buffer, in seconds
    public int ClipSeconds { get; set; } = 30;
    public int Fps { get; set; } = 60;
    // low | balanced | high
    public string Quality { get; set; } = "balanced";
    // auto | h264_nvenc | h264_amf | h264_qsv | libx264
    public string Encoder { get; set; } = "auto";
    // resolved at first run, e.g. "h264_qsv+hwdl"
    public string EncoderProfile { get; set; } = "";
    // keep a second buffer without the pointer, so the no-cursor hotkey is instant too
    public bool KeepCleanBuffer { get; set; } = true;
    // full | window
    public string CaptureMode { get; set; } = "full";
    public int DisplayIndex { get; set; } = 0;
    // dshow device name, empty means no audio at all
    public string AudioDevice { get; set; } = "";
    public string ClipFolder { get; set; } = "";
    public string HotkeyClip { get; set; } = "F8";
    public string HotkeyClipNoCursor { get; set; } = "F7";
    public string HotkeyRecord { get; set; } = "F9";
    // stamp the image into every saved clip
    public bool Watermark { get; set; } = true;
    // the packaged default is asta.png; a picked image is stored under its own name in Data
    public string WatermarkFile { get; set; } = "asta.png";
    // stamped box in frame pixels; 0 width means "not set", which falls back to bottom left
    public int WatermarkX { get; set; }
    public int WatermarkY { get; set; }
    public int WatermarkW { get; set; }
    public int WatermarkH { get; set; }
    public bool PlaySound { get; set; } = true;
    public bool StartWithWindows { get; set; } = false;
    public bool StartBuffer { get; set; } = true;
    public string FfmpegPath { get; set; } = "ffmpeg";

    static readonly JsonSerializerOptions JsonOptions = new() { WriteIndented = true };

    public static AppConfig Load()
    {
        try
        {
            AppPaths.EnsureData();
            var file = AppPaths.ConfigFile;
            if (File.Exists(file))
            {
                var cfg = JsonSerializer.Deserialize<AppConfig>(File.ReadAllText(file));
                if (cfg != null) { cfg.Normalize(); return cfg; }
            }
        }
        catch
        {
        }
        var fresh = new AppConfig();
        fresh.Normalize();
        fresh.Save();
        return fresh;
    }

    public void Normalize()
    {
        ClipSeconds = Math.Clamp(ClipSeconds, 5, 600);
        if (Fps < 15) Fps = 15;   // 15 is the floor the pipeline was built for
        if (Fps > 60) Fps = 60;
        if (Quality is not ("low" or "balanced" or "high" or "ultra")) Quality = "balanced";
        if (CaptureMode is not ("full" or "window")) CaptureMode = "full";
        if (string.IsNullOrWhiteSpace(ClipFolder)) ClipFolder = AppPaths.DefaultClipFolder;
        if (string.IsNullOrWhiteSpace(HotkeyClip)) HotkeyClip = "F8";
        if (string.IsNullOrWhiteSpace(HotkeyClipNoCursor)) HotkeyClipNoCursor = "F7";
        if (string.IsNullOrWhiteSpace(HotkeyRecord)) HotkeyRecord = "F9";
        if (string.IsNullOrWhiteSpace(FfmpegPath)) FfmpegPath = "ffmpeg";
        if (string.IsNullOrWhiteSpace(WatermarkFile)) WatermarkFile = "asta.png";
        // a full path is kept as the file name next to the config, so a moved folder cannot break it
        WatermarkFile = Path.GetFileName(WatermarkFile);
        // a half-written box is worse than the default, so either all four numbers or none
        if (WatermarkW < 16 || WatermarkH < 16 || WatermarkX < 0 || WatermarkY < 0)
        {
            WatermarkX = WatermarkY = WatermarkW = WatermarkH = 0;
        }
        DisplayIndex = Math.Max(0, DisplayIndex);
    }

    public void Save()
    {
        try
        {
            AppPaths.EnsureData();
            File.WriteAllText(AppPaths.ConfigFile, JsonSerializer.Serialize(this, JsonOptions));
        }
        catch
        {
        }
    }

    public string EnsureClipFolder()
    {
        try { Directory.CreateDirectory(ClipFolder); } catch { }
        return ClipFolder;
    }
}

internal static class KeyName
{
    // Keys.ToString() answers "Oem3" for the key under Esc; these are the names a person reads
    static readonly Dictionary<int, string> Symbols = new()
    {
        [0xBA] = ";",
        [0xBB] = "=",
        [0xBC] = ",",
        [0xBD] = "-",
        [0xBE] = ".",
        [0xBF] = "/",
        [0xC0] = "`",
        [0xDB] = "[",
        [0xDC] = "\\",
        [0xDD] = "]",
        [0xDE] = "'",
        [0x20] = "Space",
        [0x09] = "Tab",
        [0x0D] = "Enter",
        [0x1B] = "Esc",
        [0x08] = "Backspace",
        [0x2D] = "Insert",
        [0x2E] = "Delete",
        [0x24] = "Home",
        [0x23] = "End",
        [0x21] = "PageUp",
        [0x22] = "PageDown",
        [0x25] = "Left",
        [0x26] = "Up",
        [0x27] = "Right",
        [0x28] = "Down",
    };

    public static string Format(Keys key)
    {
        int k = (int)key;
        if (k >= (int)Keys.A && k <= (int)Keys.Z) return ((char)('A' + (k - (int)Keys.A))).ToString();
        if (k >= (int)Keys.D0 && k <= (int)Keys.D9) return ((char)('0' + (k - (int)Keys.D0))).ToString();
        if (k >= (int)Keys.F1 && k <= (int)Keys.F24) return "F" + (k - (int)Keys.F1 + 1);
        if (Symbols.TryGetValue(k, out var symbol)) return symbol;
        return key.ToString();
    }

    public static bool TrySymbol(string text, out Keys key)
    {
        foreach (var pair in Symbols)
        {
            if (string.Equals(pair.Value, text, StringComparison.OrdinalIgnoreCase))
            {
                key = (Keys)pair.Key;
                return true;
            }
        }
        key = Keys.None;
        return false;
    }
}

internal static class HotkeyParser
{
    public static bool TryParse(string? text, out uint modifiers, out uint virtualKey)
    {
        modifiers = 0;
        virtualKey = 0;
        if (string.IsNullOrWhiteSpace(text)) return false;

        var parts = text.Split('+', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries);
        var key = Keys.None;
        foreach (var raw in parts)
        {
            switch (raw.ToLowerInvariant())
            {
                case "ctrl":
                case "control":
                    modifiers |= Native.MOD_CONTROL;
                    continue;
                case "alt":
                    modifiers |= Native.MOD_ALT;
                    continue;
                case "shift":
                    modifiers |= Native.MOD_SHIFT;
                    continue;
                case "win":
                case "windows":
                    modifiers |= Native.MOD_WIN;
                    continue;
            }

            if (raw.Length == 1 && char.IsDigit(raw[0])) { key = (Keys)((int)Keys.D0 + (raw[0] - '0')); continue; }
            if (raw.Length == 1 && char.IsLetter(raw[0])) { key = (Keys)((int)Keys.A + (char.ToUpperInvariant(raw[0]) - 'A')); continue; }
            if (KeyName.TrySymbol(raw, out var symbolKey)) { key = symbolKey; continue; }
            if (!Enum.TryParse<Keys>(raw, true, out key)) return false;
        }

        if (key == Keys.None) return false;
        virtualKey = (uint)(int)key;
        modifiers |= Native.MOD_NOREPEAT;
        return true;
    }
}
