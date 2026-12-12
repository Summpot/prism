using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using Prism.Common;
using Prism.I18n;
using Prism.Services;

namespace Prism.ViewModels;

public partial class AdminTrafficViewModel : ViewModelBase, INavigationAware
{
    private readonly AdminApiClient _api = AdminApiClient.Instance;
    private readonly NativeClientService _client = NativeClientService.Instance;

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

    [ObservableProperty] private bool _isLoading;
    [ObservableProperty] private string? _errorMessage;
    [ObservableProperty] private AdminReadyState _readyState = AdminReadyState.Loading;
    [ObservableProperty] private bool _isReady;

    [ObservableProperty] private bool _autoRefresh = true;
    [ObservableProperty] private string _autoRefreshText = "";
    private CancellationTokenSource? _autoRefreshCts;

    [RelayCommand]
    public void GoToConnect() => NavigationService.Instance.NavigateTo("client.overview");

    [RelayCommand]
    public void OpenConnectors() => NavigationService.Instance.NavigateTo("admin.connectors");

    private static string FormatBatching(Quantiles? q)
    {
        if (q == null) return "—";
        return $"{q.P50Us / 1000.0:0.##} / {q.P99Us / 1000.0:0.##} ms";
    }

    public AdminTrafficViewModel()
    {
        UpdateAutoRefreshText();
        _ = RefreshAsync();
    }

    public void OnNavigatedTo()
    {
        UpdateAutoRefreshText();
        if (_client.CurrentStatus?.Running == true)
        {
            _ = RefreshAsync();
        }
        if (AutoRefresh)
        {
            StartAutoRefresh();
        }
    }

    public void OnNavigatedFrom()
    {
        StopAutoRefresh();
    }

    partial void OnAutoRefreshChanged(bool value)
    {
        UpdateAutoRefreshText();
        if (value) StartAutoRefresh();
        else StopAutoRefresh();
    }

    protected override void OnLocaleChanged()
    {
        base.OnLocaleChanged();
        UpdateAutoRefreshText();
    }

    private void UpdateAutoRefreshText()
    {
        string stateStr = AutoRefresh
            ? Messages.AdminOn()
            : Messages.AdminOff();
        AutoRefreshText = Messages.AdminAutoRefresh(stateStr);
    }

    [RelayCommand]
    public void ToggleAutoRefresh() => AutoRefresh = !AutoRefresh;

    private void StartAutoRefresh()
    {
        AutoRefreshHelper.Stop(ref _autoRefreshCts);
        if (AutoRefresh)
        {
            _autoRefreshCts = AutoRefreshHelper.Start(RefreshAsync, TimeSpan.FromSeconds(3), () => _client.CurrentStatus?.Running == true && !IsLoading);
        }
    }

    private void StopAutoRefresh() => AutoRefreshHelper.Stop(ref _autoRefreshCts);

    [RelayCommand]
    public async Task RefreshAsync()
    {
        if (_client.CurrentStatus?.Running != true)
        {
            ReadyState = AdminReadyState.Disconnected;
            IsReady = false;
            ErrorMessage = null;
            return;
        }

        try
        {
            IsLoading = true;
            ErrorMessage = null;
            ReadyState = AdminReadyState.Ready;
            IsReady = true;

            var statsTask = _api.GetOptimizerStatsAsync();
            var connsTask = _api.GetConnectionsAsync();

            await Task.WhenAll(statsTask, connsTask);

            var stats = (await statsTask).Global;
            var conns = await connsTask;

            RawBytesText = Formatters.FormatBytes(stats.RawBytes);
            WireBytesText = Formatters.FormatBytes(stats.WireBytes);
            SavedBytesText = Formatters.FormatBytes(stats.SavedBytes);
            SavedRatioText = Formatters.FormatPercentage(stats.SavedRatio);
            LiveSessionsCount = conns.Count;

            ulong connsRaw = 0;
            ulong connsWire = 0;
            foreach (var c in conns)
            {
                connsRaw += c.RawBytes;
                connsWire += c.WireBytes;
            }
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
        catch (Exception ex)
        {
            ErrorMessage = Messages.AdminLoadFailed(ex.Message);
        }
        finally
        {
            IsLoading = false;
        }
    }
}
