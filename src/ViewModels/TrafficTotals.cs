using Prism.Native;

namespace Prism.ViewModels;

internal readonly record struct TrafficTotals(ulong RawBytes, ulong WireBytes, ulong Sessions, double SavedRatio)
{
    internal ulong SavedBytes => RawBytes >= WireBytes ? RawBytes - WireBytes : 0;

    // Overview requires history, includes the latest sample even after disconnect,
    // and shows the saved ratio reported for the completed sessions.
    internal static TrafficTotals? ForOverview(ClientStatusResponse status) =>
        status.CumulativeStats is { } history ? Combine(history, status.Stats) : null;

    // Traffic counts a live session only while running and computes the combined ratio.
    internal static TrafficTotals ForTraffic(ClientStatusResponse? status)
    {
        var sum = Combine(status?.CumulativeStats, status is { Running: true } ? status.Stats : null);
        return sum with { SavedRatio = sum.RawBytes > 0 ? (double)sum.SavedBytes / sum.RawBytes : 0 };
    }

    private static TrafficTotals Combine(CumulativeStats? history, ClientOptimizerStats? current) =>
        new((history?.RawBytes ?? 0) + (current?.RawBytes ?? 0),
            (history?.WireBytes ?? 0) + (current?.WireBytes ?? 0),
            (history?.SessionsCount ?? 0) + (current is null ? 0UL : 1UL),
            history?.SavedRatio ?? 0);
}
