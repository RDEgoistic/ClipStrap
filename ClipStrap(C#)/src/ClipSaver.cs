using System.Text;

namespace ClipStrap;

/// <summary>
/// Turns the on-disk segment ring into a finished clip. The concat itself is stream-copied,
/// so saving only re-encodes for a damaged segment or for the watermark pass.
/// </summary>
internal static class ClipSaver
{
    public static (string? Path, string Message) SaveClip(
        string ffmpeg, AppConfig cfg, string ringDir, int? seconds = null, string prefix = "Clip")
    {
        int want = Math.Max(2, seconds ?? cfg.ClipSeconds);
        var segments = SegmentFiles(ringDir);
        if (segments.Count == 0) return (null, "shadow buffer is still filling up");

        int need = Math.Max(1, (int)Math.Ceiling(want / (double)CaptureEngine.RingSegmentSeconds));
        var chosen = segments.Skip(Math.Max(0, segments.Count - need)).ToList();

        var outPath = BuildOutputPath(cfg, prefix);
        var work = cfg.Watermark ? TempPath(outPath) : outPath;
        var (ok, log) = Concat(ffmpeg, chosen, work, copy: true);

        if (!ok && chosen.Count > 1)
        {
            // the newest segment can be mid-write; drop it and try once more
            (ok, log) = Concat(ffmpeg, chosen.Take(chosen.Count - 1).ToList(), work, copy: true);
        }
        if (!ok)
        {
            (ok, log) = Concat(ffmpeg, chosen, work, copy: false);
        }
        if (!ok) return (null, FirstLine(log));

        if (cfg.Watermark && !Stamp(ffmpeg, cfg, work, outPath))
        {
            // stamping failed: keep the clean copy rather than losing the clip
            try { File.Move(work, outPath, overwrite: true); } catch { }
            return (File.Exists(outPath) ? outPath : null, "watermark pass failed, saved without it");
        }
        if (cfg.Watermark) TryDelete(work);
        return (outPath, string.Empty);
    }

    public static string? FinalizeRecording(string ffmpeg, AppConfig cfg, string recordDir, out string error)
    {
        error = string.Empty;
        var segments = SegmentFiles(recordDir);
        if (segments.Count == 0)
        {
            error = "nothing was recorded";
            return null;
        }

        var outPath = BuildOutputPath(cfg, "Recording");
        var work = cfg.Watermark ? TempPath(outPath) : outPath;
        var (ok, log) = Concat(ffmpeg, segments, work, copy: true);
        if (!ok && segments.Count > 1)
        {
            (ok, log) = Concat(ffmpeg, segments.Take(segments.Count - 1).ToList(), work, copy: true);
        }
        if (!ok)
        {
            error = FirstLine(log);
            return null;
        }

        foreach (var segment in segments)
        {
            try { File.Delete(segment.FullName); } catch { }
        }

        if (cfg.Watermark && !Stamp(ffmpeg, cfg, work, outPath))
        {
            try { File.Move(work, outPath, overwrite: true); } catch { }
            if (File.Exists(outPath)) return outPath;
            error = "watermark pass failed";
            return null;
        }
        if (cfg.Watermark) TryDelete(work);
        return outPath;
    }

    /// <summary>
    /// Second pass that burns the corner image in. Only the save pays for it: doing this in the
    /// live pipeline measured ~90% of a core per buffer, and saving is allowed to take seconds.
    /// </summary>
    static bool Stamp(string ffmpeg, AppConfig cfg, string source, string output)
    {
        var image = Watermark.EnsureFile(cfg);
        if (!File.Exists(image)) return false;

        // the stored box is in frame pixels, so it is only valid for the size it was picked on;
        // a clip from another resolution or capture mode gets the same box scaled to fit
        var frame = Ffmpeg.FrameSize(ffmpeg, source);
        if (frame == null) return false;
        var box = Watermark.Resolve(cfg, frame.Value.Width, frame.Value.Height);

        var profile = EncoderProfile.Parse(cfg.EncoderProfile);
        var args = new List<string> { "-hide_banner", "-loglevel", "error", "-y", "-i", source };
        args.AddRange(Watermark.FilterComplex(image, box));
        args.AddRange(Ffmpeg.VideoArgs(profile, cfg.Quality));
        args.AddRange(new[] { "-c:a", "copy", "-movflags", "+faststart", output });

        var (ok, _) = Ffmpeg.Run(ffmpeg, args, 900000);
        bool produced = false;
        try { produced = File.Exists(output) && new FileInfo(output).Length > 4096; } catch { }
        if (ok && produced) return true;

        TryDelete(output);
        return false;
    }

    /// <summary>Half-written clips from a crash or a hard shutdown; nobody wants those listed.</summary>
    public static void CleanupPartials(string folder)
    {
        try
        {
            foreach (var stale in Directory.EnumerateFiles(folder, "*.part.mp4"))
            {
                try { File.Delete(stale); } catch { }
            }
        }
        catch
        {
        }
    }

    static string TempPath(string finalPath) =>
        Path.Combine(Path.GetDirectoryName(finalPath)!, Path.GetFileNameWithoutExtension(finalPath) + ".part.mp4");

    static void TryDelete(string path)
    {
        try { File.Delete(path); } catch { }
    }

    public static List<FileInfo> SegmentFiles(string dir)
    {
        var list = new List<FileInfo>();
        if (!Directory.Exists(dir)) return list;

        foreach (var file in Directory.GetFiles(dir, "seg_*.mkv"))
        {
            try
            {
                var info = new FileInfo(file);
                if (info.Length > 8192) list.Add(info);
            }
            catch
            {
            }
        }

        // ring segments wrap their file names, so creation order is the only reliable order
        list.Sort((a, b) =>
        {
            int byTime = a.LastWriteTimeUtc.CompareTo(b.LastWriteTimeUtc);
            return byTime != 0 ? byTime : string.CompareOrdinal(a.Name, b.Name);
        });
        return list;
    }

    static string BuildOutputPath(AppConfig cfg, string prefix)
    {
        var folder = cfg.EnsureClipFolder();
        var stamp = DateTime.Now.ToString("yyyy-MM-dd HH.mm.ss");
        var path = Path.Combine(folder, prefix + " " + stamp + ".mp4");
        int suffix = 2;
        while (File.Exists(path))
        {
            path = Path.Combine(folder, prefix + " " + stamp + " (" + suffix++ + ").mp4");
        }
        return path;
    }

    public static (bool Ok, string Log) Concat(string ffmpeg, List<FileInfo> files, string outPath, bool copy)
    {
        if (files.Count == 0) return (false, "no segments to write");

        AppPaths.EnsureData();
        var listPath = Path.Combine(AppPaths.Data, "concat-" + Guid.NewGuid().ToString("N") + ".txt");
        var builder = new StringBuilder();
        foreach (var file in files)
        {
            var path = file.FullName.Replace('\\', '/');
            builder.Append("file '").Append(path.Replace("'", "'\\''")).Append("'\n");
        }
        File.WriteAllText(listPath, builder.ToString(), new UTF8Encoding(false));

        var args = new List<string>
        {
            "-hide_banner", "-loglevel", "error", "-y",
            "-f", "concat", "-safe", "0", "-i", listPath,
        };
        if (copy)
        {
            args.AddRange(new[] { "-c", "copy", "-movflags", "+faststart" });
        }
        else
        {
            args.AddRange(new[]
            {
                "-c:v", "libx264", "-preset", "veryfast", "-crf", "20", "-pix_fmt", "yuv420p",
                "-c:a", "aac", "-b:a", "160k", "-movflags", "+faststart"
            });
        }
        args.Add(outPath);

        var (ok, output) = Ffmpeg.Run(ffmpeg, args, 300000);
        try { File.Delete(listPath); } catch { }

        bool produced = false;
        try { produced = File.Exists(outPath) && new FileInfo(outPath).Length > 4096; } catch { }
        return (ok && produced, output);
    }

    static string FirstLine(string text)
    {
        if (string.IsNullOrWhiteSpace(text)) return "ffmpeg failed without output";
        var line = text.Split('\n')[0].Trim();
        return line.Length > 200 ? line[..200] : line;
    }
}
