using Avalonia.Styling;

namespace Prism.Common;

internal static class DesktopTheme
{
    internal const string DefaultId = "Default";

    private static readonly (string Id, ThemeVariant Variant)[] Options =
    [
        (DefaultId, ThemeVariant.Default),
        ("Light", ThemeVariant.Light),
        ("Dark", ThemeVariant.Dark)
    ];

    internal static string[] Names() => [.. Options.Select(option => option.Id)];

    internal static ThemeVariant Resolve(string? id)
    {
        foreach (var option in Options)
            if (option.Id == id) return option.Variant;
        return ThemeVariant.Default;
    }
}
