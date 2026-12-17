using System.Media;

namespace ClipStrap;

/// <summary>
/// The save blip: an ascending two note chime, generated once and shipped as a wav so it costs
/// nothing at runtime. Swapping %APPDATA%\\ClipStrap\\notify.wav swaps the sound.
/// </summary>
internal static class Sfx
  {
    static SoundPlayer? _player;

    public static void Play()
    {
        try
        {
            var path = Assets.Extract("notify.wav");
            if (path != null)
            {
                _player ??= new SoundPlayer(path);
                _player.Stop();
                _player.Play();
                return;
            }
        }
        catch
        {
            _player = null;
        }

        try { SystemSounds.Asterisk.Play(); } catch { }
    }
  }