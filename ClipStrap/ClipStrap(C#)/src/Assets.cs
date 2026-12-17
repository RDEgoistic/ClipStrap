using System.Reflection;

namespace ClipStrap;

/// <summary>
/// Files packed into the exe and unpacked next to the config, so the app stays a single file
/// and the user can still replace either of them on disk.
/// </summary>
internal static class Assets
  {
    public static string? Extract(string fileName)
    {
        AppPaths.EnsureData();
        var target = Path.Combine(AppPaths.Data, fileName);

        try
        {
            // a file that is already there wins: replacing it is how you swap the watermark or the
            // save sound with your own
            if (File.Exists(target)) return target;

            var asm = Assembly.GetExecutingAssembly();
            var name = asm.GetManifestResourceNames()
                .FirstOrDefault(n => n.EndsWith(fileName, StringComparison.OrdinalIgnoreCase));
            if (name == null) return null;

            using var stream = asm.GetManifestResourceStream(name);
            if (stream == null) return null;

            using var file = File.Create(target);
            stream.CopyTo(file);
            return target;
        }
        catch
        {
            return File.Exists(target) ? target : null;
        }
    }
  }