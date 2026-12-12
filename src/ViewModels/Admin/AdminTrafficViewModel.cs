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

    internal AdminTrafficDirection Uplink { get; } = new();
    internal AdminTrafficDirection Downlink { get; } = new();

    // Preserve the public flat properties and notifications for existing bindings.
    public string UplinkRawWire { get => Uplink.RawWire; set => Uplink.RawWire = value; }
    public string UplinkP50 { get => Uplink.P50; set => Uplink.P50 = value; }
    public string UplinkP90 { get => Uplink.P90; set => Uplink.P90 = value; }
    public string UplinkP99 { get => Uplink.P99; set => Uplink.P99 = value; }
    public string UplinkMax { get => Uplink.Max; set => Uplink.Max = value; }
    public string UplinkBatching { get => Uplink.Batching; set => Uplink.Batching = value; }

    public string DownlinkRawWire { get => Downlink.RawWire; set => Downlink.RawWire = value; }
    public string DownlinkP50 { get => Downlink.P50; set => Downlink.P50 = value; }
    public string DownlinkP90 { get => Downlink.P90; set => Downlink.P90 = value; }
    public string DownlinkP99 { get => Downlink.P99; set => Downlink.P99 = value; }
    public string DownlinkMax { get => Downlink.Max; set => Downlink.Max = value; }
    public string DownlinkBatching { get => Downlink.Batching; set => Downlink.Batching = value; }

    private void Observe(AdminTrafficDirection direction, string prefix)
    {
        direction.PropertyChanging += (_, e) => OnPropertyChanging(prefix + e.PropertyName);
        direction.PropertyChanged += (_, e) => OnPropertyChanged(prefix + e.PropertyName);
    }

    [RelayCommand]
    public void OpenConnectors() => NavigationService.Instance.NavigateTo(DesktopRoutes.AdminConnectors);

    internal AdminTrafficViewModel(AdminApiClient api) : base(api)
    {
        Observe(Uplink, nameof(Uplink));
        Observe(Downlink, nameof(Downlink));
    }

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

        Uplink.Update(stats.Uplink);
        Downlink.Update(stats.Downlink);
    }
}
