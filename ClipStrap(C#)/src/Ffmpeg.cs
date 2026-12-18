using System.Diagnostics;
using System.Text;
using System.Text.RegularExpressions;

namespace ClipStrap;

internal sealed record EncoderProfile(string Encoder, bool Download)
{
    public override string ToString() => Encoder + (Download ? "+hwdl" : "");

    public static EncoderProfile Parse(string? text)
    {
        if (string.IsNullOrWhiteSpace(text)) return new EncoderProfile("h264_qsv", true);
        var parts = text.Split('+', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries);
        var encoder = parts.Length > 0 ? parts[0] : "h264_qsv";
        var download = parts.Length > 1 && parts[1].Equals("hwdl", StringComparison.OrdinalIgnoreCase);
        return new EncoderProfile(encoder, download);
    }
}

internal static class Ffmpeg
{
    /// <summary>Static + session wide checks against the ffmpeg binary.</summary>
    public const int ProbeQuality = 25;

    static HashSet<string>? _encoderCache;

    public static string Resolve(string configured)
    {
        foreach (var candidate in new[] { configured, "ffmpeg" })
        {
            if (string.IsNullOrWhiteSpace(candidate)) continue;
            if (candidate.Contains('\\') || candidate.Contains('/'))
            {
                if (File.Exists(candidate)) return Path.GetFullPath(candidate);
                continue;
            }

            var onPath = FindOnPath(candidate);
            if (onPath != null) return onPath;
        }

        foreach (var probe in CommonLocations())
        {
            if (File.Exists(probe)) return probe;
        }

        return configured;
    }

    static IEnumerable<string> CommonLocations()
    {
        yield return Path.Combine(AppContext.BaseDirectory, "ffmpeg.exe");
        var local = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
        yield return Path.Combine(local, "Microsoft", "WinGet", "Links", "ffmpeg.exe");
        yield return "C:\\ffmpeg\\bin\\ffmpeg.exe";
        yield return "C:\\Program Files\\ffmpeg\\bin\\ffmpeg.exe";
        yield return "C:\\ProgramData\\chocolatey\\bin\\ffmpeg.exe";
    }

    static string? FindOnPath(string exe)
    {
        if (exe.EndsWith(".exe", StringComparison.OrdinalIgnoreCase))
        {
            var dirs = (Environment.GetEnvironmentVariable("PATH") ?? string.Empty)
                .Split(Path.PathSeparator, StringSplitOptions.RemoveEmptyEntries);
            foreach (var dir in dirs)
            {
                try
                {
                    var full = Path.Combine(dir.Trim('"'), exe);
                    if (File.Exists(full)) return full;
                }
                catch
                {
                }
            }
            return null;
        }
        return FindOnPath(exe + ".exe");
    }

    public static (bool Ok, string Output) Run(string exe, List<string> args, int timeoutMs)
    {
        var psi = new ProcessStartInfo(exe)
        {
            UseShellExecute = false,
            CreateNoWindow = true,
            RedirectStandardOutput = true,
            RedirectStandardError = true,
            StandardOutputEncoding = Encoding.UTF8,
            StandardErrorEncoding = Encoding.UTF8,
        };
        foreach (var a in args) psi.ArgumentList.Add(a);

        try
        {
            using var p = new Process { StartInfo = psi };
            if (!p.Start()) return (false, "could not start " + exe);
            var stdout = p.StandardOutput.ReadToEndAsync();
            var stderr = p.StandardError.ReadToEndAsync();
            if (!p.WaitForExit(timeoutMs))
            {
                try { p.Kill(true); } catch { }
                return (false, "timed out after " + timeoutMs + "ms");
            }
            var text = (stdout.GetAwaiter().GetResult() + stderr.GetAwaiter().GetResult()).Trim();
            return (p.ExitCode == 0, text);
        }
        catch (Exception ex)
        {
            return (false, ex.Message);
        }
    }

    public static HashSet<string> AvailableEncoders(string exe)
    {
        if (_encoderCache != null) return _encoderCache;
        var set = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        var (_, output) = Run(exe, new List<string> { "-hide_banner", "-encoders" }, 20000);
        foreach (var line in output.Split('\n'))
        {
            var m = Regex.Match(line, @"\s(h264_[a-z0-9_]+|hevc_[a-z0-9_]+|libx264)\s");
            if (m.Success) set.Add(m.Groups[1].Value);
        }
        _encoderCache = set;
        return set;
    }

    /// <summary>
    /// Pixels of the first video stream, or null when the file will not open. The size comes out of
    /// ffmpeg's own trailer, which prints for the mapped stream at info level, so the banner has to
    /// stay on and nothing may be hidden.
    /// </summary>
    public static (int Width, int Height)? FrameSize(string exe, string file)
    {
        var (_, output) = Run(exe, new List<string>
        {
            "-hide_banner", "-i", file,
            "-map", "0:v:0", "-frames:v", "1", "-f", "null", "-",
        }, 60000);

        var match = Regex.Match(output, @"Video: .*?(\d{2,5})x(\d{2,5})");
        if (match.Success && int.TryParse(match.Groups[1].Value, out var w) && int.TryParse(match.Groups[2].Value, out var h))
        {
            return (w, h);
        }
        return null;
    }

    static bool? _gfxCaptureCache;

    /// <summary>True when this ffmpeg has the gfxcapture filter (Windows Graphics Capture, per-window).</summary>
    public static bool HasGfxCapture(string exe)
    {
        if (_gfxCaptureCache.HasValue) return _gfxCaptureCache.Value;
        var (_, output) = Run(exe, new List<string> { "-hide_banner", "-filters" }, 20000);
        _gfxCaptureCache = Regex.IsMatch(output, @"\bgfxcapture\b");
        return _gfxCaptureCache.Value;
    }

    public static bool HasDesktopDuplication(string exe)
    {
        var (ok, _) = Run(exe, new List<string>
        {
            "-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", "ddagrab=framerate=30",
            "-frames:v", "1", "-f", "null", "-"
        }, 20000);
        return ok;
    }

    public static List<string> ListAudioDevices(string exe)
    {
        var devices = new List<string>();
        var (_, output) = Run(exe, new List<string>
        {
            "-hide_banner", "-list_devices", "true", "-f", "dshow", "-i", "dummy"
        }, 20000);

        foreach (var line in output.Split('\n'))
        {
            var m = Regex.Match(line, "\"([^\"]+)\"\\s*\\(audio\\)");
            if (m.Success && !devices.Contains(m.Groups[1].Value)) devices.Add(m.Groups[1].Value);
        }
        return devices;
    }

    /// <summary>Candidate encoder/filter combinations, most efficient first.</summary>
    public static IEnumerable<EncoderProfile> Candidates(string requested)
    {
        requested = string.IsNullOrWhiteSpace(requested) ? "auto" : requested.Trim();
        if (requested.Equals("auto", StringComparison.OrdinalIgnoreCase))
        {
            // Dedicated encode blocks first, then the integrated ones, CPU last.
            yield return new EncoderProfile("h264_nvenc", false);
            yield return new EncoderProfile("h264_nvenc", true);
            yield return new EncoderProfile("h264_amf", false);
            yield return new EncoderProfile("h264_amf", true);
            yield return new EncoderProfile("h264_qsv", true);
            yield return new EncoderProfile("libx264", true);
            yield break;
        }

        if (requested is "h264_nvenc" or "h264_amf") yield return new EncoderProfile(requested, false);
        yield return new EncoderProfile(requested, true);
    }

    public static int QualityValue(string quality, string encoder) => quality switch
    {
        "ultra" => 16,
        "high" => 20,
        "low" => 30,
        _ => 25,
    };

    public static string[] FilterArgs(EncoderProfile profile, bool hardwareFrames)
    {
        if (!hardwareFrames) return Array.Empty<string>();
        if (!profile.Download) return Array.Empty<string>();
        // the CPU path converts to yuv420p here and lets x264 pick its own input; duplicating that
        // step into VideoArgs measured no memory win and cost size
        return profile.Encoder == "libx264"
            ? new[] { "-vf", "hwdownload,format=bgra,format=nv12" }
            : new[] { "-vf", "hwdownload,format=bgra" };
    }

    public static string[] VideoArgs(EncoderProfile profile, string quality)
    {
        int q = QualityValue(quality, profile.Encoder);
        switch (profile.Encoder)
        {
            // -bf 0 and a shallow async depth keep the encoder queue small and make segment
            // splices exact, which is what keeps the buffer cheap and the clips clean.
            case "h264_nvenc":
                return new[] { "-c:v", "h264_nvenc", "-preset", "p4", "-tune", "hq", "-rc", "vbr", "-cq", q.ToString(), "-b:v", "0", "-rc-lookahead", "0", "-bf", "0" };
            case "h264_amf":
                return new[] { "-c:v", "h264_amf", "-quality", "speed", "-rc", "cqp", "-qp_i", q.ToString(), "-qp_p", q.ToString(), "-bf", "0" };
            case "h264_qsv":
                return new[] { "-c:v", "h264_qsv", "-preset", "veryfast", "-global_quality", q.ToString(), "-look_ahead", "0", "-async_depth", "1", "-bf", "0" };
            default:
                // one thread and ultrafast: the shadow buffer keeps up at 15-60 fps on a single core
                // and holds ~35 MB less memory per pipeline than the hardware encoder path
                return new[] { "-c:v", "libx264", "-preset", "ultrafast", "-threads", "1", "-crf", q.ToString(), "-pix_fmt", "nv12", "-bf", "0" };
        }
    }

    /// <summary>Finds an encoder that really produces video on this machine.</summary>
    public static EncoderProfile Probe(string exe, string requested, string quality, out string log)
    {
        var sb = new StringBuilder();
        var encoders = AvailableEncoders(exe);
        var tmp = Path.Combine(Path.GetTempPath(), "clipstrap-probe-" + Environment.ProcessId + ".mp4");

        foreach (var profile in Candidates(requested))
        {
            if (encoders.Count > 0 && !encoders.Contains(profile.Encoder))
            {
                sb.AppendLine(profile + ": not built into this ffmpeg");
                continue;
            }

            var args = new List<string>
            {
                "-hide_banner", "-loglevel", "error", "-y",
                "-f", "lavfi", "-i", "ddagrab=framerate=30:draw_mouse=0",
            };
            args.AddRange(FilterArgs(profile, true));
            args.AddRange(VideoArgs(profile, quality));
            args.AddRange(new[] { "-t", "2", "-an", tmp });

            var (ok, output) = Run(exe, args, 30000);
            long size = File.Exists(tmp) ? new FileInfo(tmp).Length : 0;
            try { File.Delete(tmp); } catch { }

            if (ok && size > 10_000)
            {
                sb.AppendLine(profile + ": ok (" + (size / 1024) + " KB in 2s)");
                log = sb.ToString();
                return profile;
            }

            sb.AppendLine(profile + ": failed " + FirstLine(output));
        }

        log = sb.ToString();
        return new EncoderProfile("libx264", true);
    }

    static string FirstLine(string text)
    {
        if (string.IsNullOrWhiteSpace(text)) return string.Empty;
        var line = text.Split('\n')[0].Trim();
        return line.Length > 160 ? line[..160] : line;
    }
}