using System.Windows.Forms;

namespace ClipStrap;

internal static class Program
{
    [STAThread]
    static void Main(string[] args)
    {
        ApplicationConfiguration.Initialize();

        if (args.Length > 0 && args[0] == "--selftest")
        {
            var logPath = args.Length > 1 ? args[1] : Path.Combine(AppPaths.Data, "selftest.log");
            Environment.ExitCode = SelfTest.Run(logPath);
            return;
        }

        if (args.Length > 0 && args[0] == "--settings")
        {
            var cfg = AppConfig.Load();
            using var form = new SettingsForm(cfg, Ffmpeg.Resolve(cfg.FfmpegPath));
            if (form.ShowDialog() == DialogResult.OK)
            {
                form.ApplyTo(cfg);
                cfg.Save();
            }
            return;
        }

        using var single = new Mutex(true, "ClipStrap.SingleInstance", out var created);
        if (!created)
        {
            MessageBox.Show("ClipStrap is already running — look for the icon in the tray.", "ClipStrap", MessageBoxButtons.OK, MessageBoxIcon.Information);
            return;
        }

        TrayApp? tray = null;
        try
        {
            tray = new TrayApp();
            Application.Run(tray);
        }
        catch (Exception ex)
        {
            MessageBox.Show(ex.ToString(), "ClipStrap", MessageBoxButtons.OK, MessageBoxIcon.Error);
        }
        finally
        {
            tray?.Dispose();
        }
    }
}

internal static class SelfTest
{
    public static int Run(string logPath)
    {
        var log = new List<string>();
        void L(string line) => log.Add(line);
        int exit = 0;

        try
        {
            var cfg = AppConfig.Load();
            cfg.EncoderProfile = string.Empty;
            var ffmpeg = Ffmpeg.Resolve(cfg.FfmpegPath);
            L("ffmpeg=" + ffmpeg);
            L("ddagrab=" + Ffmpeg.HasDesktopDuplication(ffmpeg));

            using var cursor = new CaptureEngine(cfg, ffmpeg, drawCursor: true, "ring", "record", s => L("engine: " + s));
            using var clean = new CaptureEngine(cfg, ffmpeg, drawCursor: false, "ring-nocursor", "record-nocursor", s => L("engine[clean]: " + s));

            cursor.EnsureProfile();
            L("profile=" + cursor.Profile);

            if (!cursor.StartBuffer(out var error))
            {
                L("cursor buffer failed: " + error);
                L("stderr: " + cursor.TailText());
                exit = 2;
            }
            else if (!clean.StartBuffer(out var cleanError))
            {
                L("clean buffer failed: " + cleanError);
                L("stderr: " + clean.TailText());
                exit = 2;
            }
            else
            {
                Thread.Sleep(14000);

                foreach (var (name, engine) in new[] { ("cursor", cursor), ("clean", clean) })
                {
                    var segments = ClipSaver.SegmentFiles(engine.RingDir);
                    L(name + " segments=" + segments.Count + " mb=" + Math.Round(segments.Sum(s => s.Length) / 1048576.0, 2));
                }

                var (clip, message) = ClipSaver.SaveClip(ffmpeg, cfg, cursor.RingDir, 6, "Clip");
                var (cleanClip, cleanMessage) = ClipSaver.SaveClip(ffmpeg, cfg, clean.RingDir, 6, "Clip (no cursor)");
                L("clip=" + (clip ?? "FAILED: " + message));
                L("clip-no-cursor=" + (cleanClip ?? "FAILED: " + cleanMessage));
                exit = clip != null && cleanClip != null ? 0 : 3;
            }
        }
        catch (Exception ex)
        {
            L("EX " + ex);
            exit = 1;
        }

        try
        {
            var dir = Path.GetDirectoryName(logPath);
            if (!string.IsNullOrEmpty(dir)) Directory.CreateDirectory(dir);
            File.WriteAllLines(logPath, log);
        }
        catch
        {
        }

        return exit;
    }
}
