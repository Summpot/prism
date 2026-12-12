using System;
using System.IO;
using System.Text.RegularExpressions;
using Prism.Common;
using Prism.I18n;

namespace Prism.Services;

// One instance owns the desktop_ui.json read/modify/write cycle in this process.
internal sealed class DesktopPreferences(string path)
{
    private readonly object _sync = new();

    internal (string Theme, string Locale) Read()
    {
        lock (_sync) return Load();
    }

    internal void SetTheme(string theme)
    {
        lock (_sync) Write(theme, Load().Locale);
    }

    internal void SetLocale(string locale)
    {
        lock (_sync) Write(Load().Theme, locale);
    }

    private (string Theme, string Locale) Load()
    {
        var text = "";
        try
        {
            if (File.Exists(path)) text = File.ReadAllText(path);
        }
        catch
        {
            // Missing or unreadable files use the same defaults as missing fields.
        }

        // Older files can contain a valid setting in an incomplete document.
        string Field(string key, string fallback)
        {
            try
            {
                var match = Regex.Match(text, $@"""{key}""\s*:\s*""([^""]+)""");
                return match.Success ? match.Groups[1].Value : fallback;
            }
            catch (RegexMatchTimeoutException)
            {
                return fallback;
            }
        }
        return (Field("theme", DesktopTheme.DefaultId), Field("locale", Messages.DefaultLocale));
    }

    private void Write(string theme, string locale)
    {
        try
        {
            var dir = Path.GetDirectoryName(path);
            if (!string.IsNullOrEmpty(dir)) Directory.CreateDirectory(dir);

            var json = $"{{\n  \"theme\": \"{theme}\",\n  \"locale\": \"{locale}\"\n}}";
            File.WriteAllText(path, json);
        }
        catch (Exception ex)
        {
            Console.WriteLine($"[WARN] Failed to save desktop UI setting: {ex.Message}");
        }
    }
}
