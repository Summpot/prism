using Prism.I18n;

namespace Prism.Common;

internal sealed record UpdateChannelOption(string Id, string MessageKey, string Fallback)
{
    internal static readonly UpdateChannelOption[] All =
    [
        new("release", "client_update_channel_release", "Release (Stable)"),
        new("dev", "client_update_channel_dev", "Dev (Preview)")
    ];

    internal static UpdateChannelOption Default => All[0];

    internal static UpdateChannelOption Resolve(string? id) =>
        Array.Find(All, option => string.Equals(id, option.Id, StringComparison.OrdinalIgnoreCase)) ?? Default;

    internal string Label => LocalizationManager.Instance[MessageKey] ?? Fallback;
}
