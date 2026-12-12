using CommunityToolkit.Mvvm.ComponentModel;
using Prism.Common;
using Prism.Services;

namespace Prism.ViewModels;

internal sealed partial class AdminTrafficDirection : ObservableObject
{
    [ObservableProperty] private string _rawWire = "0 B / 0 B (0%)";
    [ObservableProperty] private string _p50 = "0 ms";
    [ObservableProperty] private string _p90 = "0 ms";
    [ObservableProperty] private string _p99 = "0 ms";
    [ObservableProperty] private string _max = "0 ms";
    [ObservableProperty] private string _batching = "0 ms";

    internal void Update(DirectionStatsSnapshot? stats)
    {
        // An absent direction leaves its previous readings in place.
        if (stats == null) return;
        RawWire = $"{Formatters.FormatBytes(stats.RawBytes)} / {Formatters.FormatBytes(stats.WireBytes)} ({Formatters.FormatPercentage(stats.SavedRatio)})";
        P50 = Milliseconds(stats.CompressionTime?.P50Us);
        P90 = Milliseconds(stats.CompressionTime?.P90Us);
        P99 = Milliseconds(stats.CompressionTime?.P99Us);
        Max = Milliseconds(stats.CompressionTime?.MaxUs);
        Batching = stats.BatchingDelay is { } delay
            ? $"{delay.P50Us / 1000.0:0.##} / {delay.P99Us / 1000.0:0.##} ms"
            : "—";
    }

    private static string Milliseconds(ulong? us) => $"{us / 1000.0:0.##} ms";
}
