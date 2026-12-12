using Avalonia.Controls.Primitives;
using Avalonia.Data.Converters;
using Avalonia.Media;

namespace Prism.Common;

public static partial class Converters
{
    public static readonly IValueConverter BoolToTextWrapping =
        new FuncValueConverter<bool, TextWrapping>(wrap => LogLayout(wrap).Text);

    public static readonly IValueConverter BoolToHorizontalScrollBarVisibility =
        new FuncValueConverter<bool, ScrollBarVisibility>(wrap => LogLayout(wrap).Horizontal);

    private static (TextWrapping Text, ScrollBarVisibility Horizontal) LogLayout(bool wrap) =>
        wrap ? (TextWrapping.Wrap, ScrollBarVisibility.Disabled)
             : (TextWrapping.NoWrap, ScrollBarVisibility.Auto);

    public static readonly IValueConverter LogLevelToBrush =
        new FuncValueConverter<string?, IBrush>(level => LogLevelBrush(level, background: false));

    public static readonly IValueConverter LogLevelToBackgroundBrush =
        new FuncValueConverter<string?, IBrush>(level => LogLevelBrush(level, background: true));

    private static IBrush LogLevelBrush(string? level, bool background)
    {
        var (key, fallback, alpha) = level?.ToUpperInvariant() switch
        {
            "ERROR" => ("DestructiveColor", "#ef4444", 0x23),
            "WARN" => ("WarningColor", "#f59e0b", 0x23),
            "DEBUG" => (background ? "MutedColor" : "MutedForegroundColor", "#6b7280", 0x19),
            _ => ("SuccessColor", "#10b981", 0x23)
        };
        if (!background) return ThemeBrush(key, fallback);

        var color = TryGetThemeColor(key, out var theme) ? theme : Color.Parse(fallback);
        return new SolidColorBrush(Color.FromArgb((byte)alpha, color.R, color.G, color.B));
    }

    public static readonly IValueConverter TimestampToTimeStr =
        new FuncValueConverter<string?, string>(ts =>
        {
            if (string.IsNullOrEmpty(ts)) return "";
            var s = ts.Trim();
            if (s.Contains('T'))
            {
                var parts = s.Split('T');
                if (parts.Length > 1) s = parts[1];
            }
            else if (s.Contains(' '))
            {
                var parts = s.Split(' ');
                if (parts.Length > 1) s = parts[1];
            }
            var dotIdx = s.IndexOf('.');
            if (dotIdx > 0)
            {
                s = s.Substring(0, dotIdx);
            }
            else if (s.Length > 8)
            {
                s = s.Substring(0, 8);
            }
            return "[" + s + "]";
        });

    public static readonly IValueConverter LogTargetToShortStr =
        new FuncValueConverter<string?, string>(target =>
        {
            if (string.IsNullOrWhiteSpace(target)) return "";
            var t = target.Trim();
            if (t.StartsWith("prism_native::prism::", StringComparison.OrdinalIgnoreCase))
                t = t.Substring("prism_native::prism::".Length);
            else if (t.StartsWith("prism_native::", StringComparison.OrdinalIgnoreCase))
                t = t.Substring("prism_native::".Length);
            else if (t.StartsWith("prism::", StringComparison.OrdinalIgnoreCase))
                t = t.Substring("prism::".Length);

            var parts = t.Split(new[] { "::" }, StringSplitOptions.RemoveEmptyEntries);
            if (parts.Length > 2)
            {
                t = $"{parts[^2]}::{parts[^1]}";
            }
            return string.IsNullOrEmpty(t) ? "" : $"{t}:";
        });
}
