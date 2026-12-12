using System.Collections.ObjectModel;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using Prism.I18n;
using Prism.Services;

namespace Prism.ViewModels;

public class ConnectorGroupItem : ObservableObject
{
    public string ClientId { get; set; } = "";
    public string RemoteAddr { get; set; } = "";
    public bool Primary { get; set; }
    public List<AdminRegisteredService> Services { get; set; } = new();
    public int ServiceCount => Services.Count;
}

public partial class AdminConnectorsViewModel : ViewModelBase, INavigationAware
{
    private readonly AdminApiClient _api = AdminApiClient.Instance;
    private readonly NativeClientService _client = NativeClientService.Instance;

    private readonly List<ConnectorGroupItem> _allConnectors = new();
    public ObservableCollection<ConnectorGroupItem> Connectors { get; } = new();
    public ObservableCollection<ServiceRowItem> Unattached { get; } = new();

    [ObservableProperty] private string _searchQuery = "";
    [ObservableProperty] private bool _isLoading;
    [ObservableProperty] private string? _errorMessage;
    [ObservableProperty] private AdminReadyState _readyState = AdminReadyState.Loading;
    [ObservableProperty] private bool _isReady;

    [ObservableProperty] private bool _autoRefresh = true;
    [ObservableProperty] private string _autoRefreshText = "";
    private CancellationTokenSource? _autoRefreshCts;

    [RelayCommand]
    public void GoToConnect() => NavigationService.Instance.NavigateTo("client.overview");

    public AdminConnectorsViewModel()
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
            _autoRefreshCts = AutoRefreshHelper.Start(RefreshAsync, TimeSpan.FromSeconds(4), () => _client.CurrentStatus?.Running == true && !IsLoading);
        }
    }

    private void StopAutoRefresh() => AutoRefreshHelper.Stop(ref _autoRefreshCts);

    partial void OnSearchQueryChanged(string value) => ApplyFilter();

    private void ApplyFilter()
    {
        Connectors.Clear();
        var q = SearchQuery.Trim().ToLowerInvariant();
        var matches = string.IsNullOrWhiteSpace(q)
            ? _allConnectors
            : _allConnectors.Where(c => c.ClientId.ToLowerInvariant().Contains(q) ||
                                       c.RemoteAddr.ToLowerInvariant().Contains(q) ||
                                       c.Services.Any(s => s.Name.ToLowerInvariant().Contains(q)));
        foreach (var c in matches)
        {
            Connectors.Add(c);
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
            Connectors.Clear();
            _allConnectors.Clear();
            Unattached.Clear();
            return;
        }

        try
        {
            IsLoading = true;
            ErrorMessage = null;
            ReadyState = AdminReadyState.Ready;
            IsReady = true;
            var snapshots = await _api.GetTunnelServicesAsync();

            var groups = new Dictionary<string, ConnectorGroupItem>();
            var unattached = new List<ServiceRowItem>();
            foreach (var s in snapshots)
            {
                if (string.IsNullOrWhiteSpace(s.ClientId))
                {
                    unattached.Add(ServiceRowItem.FromSnapshot(s));
                    continue;
                }
                if (!groups.TryGetValue(s.ClientId, out var grp))
                {
                    grp = new ConnectorGroupItem
                    {
                        ClientId = s.ClientId,
                        RemoteAddr = s.Remote,
                        Primary = s.Primary,
                        Services = new List<AdminRegisteredService>()
                    };
                    groups[s.ClientId] = grp;
                }
                grp.Services.Add(s.Service);
            }

            _allConnectors.Clear();
            _allConnectors.AddRange(groups.Values);
            Unattached.Clear();
            foreach (var row in unattached)
            {
                Unattached.Add(row);
            }
            ApplyFilter();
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
