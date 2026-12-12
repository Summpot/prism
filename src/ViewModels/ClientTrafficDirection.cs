using CommunityToolkit.Mvvm.ComponentModel;
using Prism.Common;
using Prism.Native;

namespace Prism.ViewModels;

internal sealed partial class ClientTrafficDirection : ObservableObject
{
    [ObservableProperty] private string _rawWireText = "0 B → 0 B";
    [ObservableProperty] private string _savedRatio = "0.0%";
    [ObservableProperty] private string _batches = "0";
    [ObservableProperty] private string _batchingP50 = "0µs";
    [ObservableProperty] private string _batchingP90 = "0µs";
    [ObservableProperty] private string _batchingP99 = "0µs";
    [ObservableProperty] private string _batchingMax = "0µs";
    [ObservableProperty] private string _compP50 = "0µs";
    [ObservableProperty] private string _compP90 = "0µs";
    [ObservableProperty] private string _compP99 = "0µs";
    [ObservableProperty] private string _compMax = "0µs";

    internal void Update(DirectionStatsSnapshotFfi stats)
    {
        RawWireText = $"{Formatters.FormatBytes(stats.RawBytes)} → {Formatters.FormatBytes(stats.WireBytes)}";
        SavedRatio = Formatters.FormatPercentage(stats.SavedRatio);
        Batches = $"{stats.Batches}";
        (BatchingP50, BatchingP90, BatchingP99, BatchingMax) = Microseconds(stats.BatchingDelay);
        (CompP50, CompP90, CompP99, CompMax) = Microseconds(stats.CompressionTime);
    }

    private static (string P50, string P90, string P99, string Max) Microseconds(DirectionQuantiles q) =>
        ($"{q.P50Us:0}µs", $"{q.P90Us:0}µs", $"{q.P99Us:0}µs", $"{q.MaxUs:0}µs");
}
