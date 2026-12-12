using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using Prism.Common;
using Prism.Services;

namespace Prism.ViewModels;

public partial class AdminTrafficViewModel : AdminRefreshViewModel
{
    [ObservableProperty] private string _rawBytesText = "0 B";
    [ObservableProperty] private string _wireBytesText = "0 B";
    [ObservableProperty] private string _savedBytesText = "0 B";
    [ObservableProperty] private string _savedRatioText = "0.0%";
    [ObservableProperty] private int _liveSessionsCount = 0;
    [ObservableProperty] private string _liveThroughputText = "0 B -> 0 B";

    [ObservableProperty] private string _uplinkRawWire = "0 B / 0 B (0%)";
    [ObservableProperty] private string _uplinkP50 = "0 ms";
    [ObservableProperty] private string _uplinkP90 = "0 ms";
    [ObservableProperty] private string _uplinkP99 = "0 ms";
    [ObservableProperty] private string _uplinkMax = "0 ms";
    [ObservableProperty] private string _uplinkBatching = "0 ms";

    [ObservableProperty] private string _downlinkRawWire = "0 B / 0 B (0%)";
    [ObservableProperty] private string _downlinkP50 = "0 ms";
    [ObservableProperty] private string _downlinkP90 = "0 ms";
    [ObservableProperty] private string _downlinkP99 = "0 ms";
    [ObservableProperty] private string _downlinkMax = "0 ms";
    [ObservableProperty] private string _downlinkBatching = "0 ms";

    [RelayCommand]
    public void OpenConnectors() => NavigationService.Instance.NavigateTo(DesktopRoutes.AdminConnectors);

    private static string FormatBatching(Quantiles? q)
    {
        if (q == null) return "—";
        return $"{q.P50Us / 1000.0:0.##} / {q.P99Us / 1000.0:0.##} ms";
    }

    internal AdminTrafficViewModel(AdminApiClient api) : base(api) { }

    public AdminTrafficViewModel() : this(AdminApiClient.Instance)
    {
        _ = RefreshAsync();
    }

    protected override TimeSpan RefreshInterval => TimeSpan.FromSeconds(3);

    protected override async Task RefreshCoreAsync()
    {
        var refresh = CurrentRefresh;
        var statsTask = Management.GetOptimizerStatsAsync();
        var connsTask = Management.GetConnectionsAsync();

        await Task.WhenAll(statsTask, connsTask);
        if (!CanPublish(refresh)) return;

        var stats = (await statsTask).Global;
        var conns = await connsTask;

        ulong connsRaw = 0;
        ulong connsWire = 0;
        foreach (var c in conns)
        {
            connsRaw += c.RawBytes;
            connsWire += c.WireBytes;
        }

        RawBytesText = Formatters.FormatBytes(stats.RawBytes);
        WireBytesText = Formatters.FormatBytes(stats.WireBytes);
        SavedBytesText = Formatters.FormatBytes(stats.SavedBytes);
        SavedRatioText = Formatters.FormatPercentage(stats.SavedRatio);
        LiveSessionsCount = conns.Count;
        LiveThroughputText = $"{Formatters.FormatBytes(connsRaw)} -> {Formatters.FormatBytes(connsWire)}";

        if (stats.Uplink != null)
        {
            var up = stats.Uplink;
            UplinkRawWire = $"{Formatters.FormatBytes(up.RawBytes)} / {Formatters.FormatBytes(up.WireBytes)} ({Formatters.FormatPercentage(up.SavedRatio)})";
            UplinkP50 = $"{up.CompressionTime?.P50Us / 1000.0:0.##} ms";
            UplinkP90 = $"{up.CompressionTime?.P90Us / 1000.0:0.##} ms";
            UplinkP99 = $"{up.CompressionTime?.P99Us / 1000.0:0.##} ms";
            UplinkMax = $"{up.CompressionTime?.MaxUs / 1000.0:0.##} ms";
            UplinkBatching = FormatBatching(up.BatchingDelay);
        }

        if (stats.Downlink != null)
        {
            var down = stats.Downlink;
            DownlinkRawWire = $"{Formatters.FormatBytes(down.RawBytes)} / {Formatters.FormatBytes(down.WireBytes)} ({Formatters.FormatPercentage(down.SavedRatio)})";
            DownlinkP50 = $"{down.CompressionTime?.P50Us / 1000.0:0.##} ms";
            DownlinkP90 = $"{down.CompressionTime?.P90Us / 1000.0:0.##} ms";
            DownlinkP99 = $"{down.CompressionTime?.P99Us / 1000.0:0.##} ms";
            DownlinkMax = $"{down.CompressionTime?.MaxUs / 1000.0:0.##} ms";
            DownlinkBatching = FormatBatching(down.BatchingDelay);
        }
    }
}
