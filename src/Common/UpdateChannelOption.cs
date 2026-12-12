using Prism.I18n;

namespace Prism.Common;

internal sealed record UpdateChannelOption(string Id, Func<string> Label)
{
    internal static readonly UpdateChannelOption[] All =
    [
        new("release", Messages.ClientUpdateChannelRelease),
        new("dev", Messages.ClientUpdateChannelDev)
    ];

    internal static UpdateChannelOption Default => All[0];

    internal static UpdateChannelOption Resolve(string? id) =>
        Array.Find(All, option => string.Equals(id, option.Id, StringComparison.OrdinalIgnoreCase)) ?? Default;
}
