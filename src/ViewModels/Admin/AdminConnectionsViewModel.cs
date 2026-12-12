using System.Collections.ObjectModel;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using Prism.Common;
using Prism.I18n;
using Prism.Services;

namespace Prism.ViewModels;

public class ConnectionItem : ObservableObject
{
    public string Id { get; set; } = "";
    public string Client { get; set; } = "";
    public string Host { get; set; } = "";
    public string Upstream { get; set; } = "";
    public string PeerAddr { get; set; } = "";
    public string Proto { get; set; } = "";
    public string Duration { get; set; } = "0s";
    public string StartedAt { get; set; } = "";
    public string RawBytes { get; set; } = "0 B";
    public string WireBytes { get; set; } = "0 B";
    public string UplinkText { get; set; } = "";
    public string DownlinkText { get; set; } = "";
    public string OptimizerText { get; set; } = "";
}

public partial class AdminConnectionsViewModel : ViewModelBase, INavigationAware
{
    private readonly AdminApiClient _api = AdminApiClient.Instance;
    private readonly NativeClientService _client = NativeClientService.Instance;

    private readonly List<ConnectionItem> _allConnections = new();
    public ObservableCollection<ConnectionItem> Connections { get; } = new();

    [ObservableProperty]
    private string _searchQuery = "";

    [ObservableProperty]
    private bool _isLoading;

    [ObservableProperty]
    private string? _errorMessage;

    [ObservableProperty]
    private AdminReadyState _readyState = AdminReadyState.Loading;

    [ObservableProperty]
    private bool _isReady;

    [ObservableProperty]
    private bool _autoRefresh = true;

    [ObservableProperty]
    private string _autoRefreshText = "";

    private CancellationTokenSource? _autoRefreshCts;

    public AdminConnectionsViewModel()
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

    partial void OnSearchQueryChanged(string value)
    {
        ApplyFilter();
    }

    private void ApplyFilter()
    {
        Connections.Clear();
        var q = SearchQuery.Trim();
        var matches = string.IsNullOrWhiteSpace(q)
            ? _allConnections
            : _allConnections.Where(c => c.Id.Contains(q, StringComparison.OrdinalIgnoreCase) ||
                                         c.PeerAddr.Contains(q, StringComparison.OrdinalIgnoreCase) ||
                                         c.Client.Contains(q, StringComparison.OrdinalIgnoreCase) ||
                                         c.Host.Contains(q, StringComparison.OrdinalIgnoreCase) ||
                                         c.Upstream.Contains(q, StringComparison.OrdinalIgnoreCase) ||
                                         c.Proto.Contains(q, StringComparison.OrdinalIgnoreCase));
        foreach (var c in matches)
        {
            Connections.Add(c);
        }
    }

    [RelayCommand]
    public async Task RefreshAsync()
    {
        if (_client.CurrentStatus?.Running != true)
        {
            ReadyState = AdminReadyState.Disconnected;
            IsReady = false;
            ErrorMessage = null;
            _allConnections.Clear();
            Connections.Clear();
            return;
        }

        try
        {
            IsLoading = true;
            ErrorMessage = null;
            ReadyState = AdminReadyState.Ready;
            IsReady = true;
            var list = await _api.GetConnectionsAsync();

            _allConnections.Clear();
            long nowMs = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();

            foreach (var r in list)
            {
                long durMs = Math.Max(0, nowMs - r.StartedAtUnixMs);
                var duration = Formatters.FormatUptime((ulong)(durMs / 1000));
                var raw = Formatters.FormatBytes(r.RawBytes);
                var wire = Formatters.FormatBytes(r.WireBytes);
                string started = r.StartedAtUnixMs > 0
                    ? DateTimeOffset.FromUnixTimeMilliseconds(r.StartedAtUnixMs).ToLocalTime().ToString("HH:mm:ss")
                    : "";

                _allConnections.Add(new ConnectionItem
                {
                    Id = r.Id,
                    Client = r.Client,
                    Host = r.Host,
                    Upstream = r.Upstream,
                    PeerAddr = string.IsNullOrWhiteSpace(r.Client) ? r.Host : r.Client,
                    Proto = "",
                    Duration = duration,
                    StartedAt = started,
                    RawBytes = raw,
                    WireBytes = wire,
                    OptimizerText = r.RawBytes == 0
                        ? "—"
                        : Formatters.FormatPercentage(r.RawBytes > r.WireBytes
                            ? (double)(r.RawBytes - r.WireBytes) / r.RawBytes
                            : 0),
                    UplinkText = $"{Formatters.FormatBytes(r.UplinkRawBytes)} → {Formatters.FormatBytes(r.UplinkWireBytes)}",
                    DownlinkText = $"{Formatters.FormatBytes(r.DownlinkRawBytes)} → {Formatters.FormatBytes(r.DownlinkWireBytes)}"
                });
            }

            ApplyFilter();
        }
        catch (Exception ex)
        {
            ErrorMessage = ex.Message;
        }
        finally
        {
            IsLoading = false;
        }
    }

    [RelayCommand]
    public void GoToConnect() => NavigationService.Instance.NavigateTo("client.overview");

    [RelayCommand]
    public async Task DisconnectAsync(ConnectionItem? item)
    {
        if (item == null) return;
        if (!await AppServices.ConfirmAsync(
                Messages.CommonConfirm(),
                Messages.ConfirmDisconnectSession(),
                Messages.SessionDisconnect(),
                destructive: true))
        {
            return;
        }
        try
        {
            await _api.CloseConnectionAsync(item.Id);
            _allConnections.Remove(item);
            Connections.Remove(item);
            AppServices.ShowSuccess(item.Id);
        }
        catch (Exception ex)
        {
            ErrorMessage = ex.Message;
            AppServices.ShowError(ex.Message);
        }
    }
}
