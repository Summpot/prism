using System.Collections.ObjectModel;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using Prism.I18n;
using Prism.Services;

namespace Prism.ViewModels;

public partial class AdminTunnelServicesViewModel : ViewModelBase, INavigationAware
{
    private readonly AdminApiClient _api = AdminApiClient.Instance;
    private readonly NativeClientService _client = NativeClientService.Instance;

    private readonly List<ServiceRowItem> _allServices = new();
    public ObservableCollection<ServiceRowItem> Services { get; } = new();

    [ObservableProperty] private string _searchQuery = "";
    [ObservableProperty] private bool _primaryOnly;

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

    [RelayCommand]
    public void GoToConnect() => NavigationService.Instance.NavigateTo("client.overview");

    public AdminTunnelServicesViewModel()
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

    [RelayCommand]
    public void TogglePrimaryOnly() => PrimaryOnly = !PrimaryOnly;

    partial void OnSearchQueryChanged(string value) => ApplyFilter();
    partial void OnPrimaryOnlyChanged(bool value) => ApplyFilter();

    private void ApplyFilter()
    {
        Services.Clear();
        var q = SearchQuery.Trim();
        foreach (var row in _allServices)
        {
            if (PrimaryOnly && !row.Primary) continue;
            if (!string.IsNullOrWhiteSpace(q) &&
                !row.Name.Contains(q, StringComparison.OrdinalIgnoreCase) &&
                !row.ClientDisplay.Contains(q, StringComparison.OrdinalIgnoreCase) &&
                !row.Remote.Contains(q, StringComparison.OrdinalIgnoreCase) &&
                !row.LocalAddr.Contains(q, StringComparison.OrdinalIgnoreCase) &&
                !row.RemoteAddr.Contains(q, StringComparison.OrdinalIgnoreCase))
            {
                continue;
            }
            Services.Add(row);
        }
    }

    private void StartAutoRefresh()
    {
        AutoRefreshHelper.Stop(ref _autoRefreshCts);
        if (AutoRefresh)
        {
            _autoRefreshCts = AutoRefreshHelper.Start(RefreshAsync, TimeSpan.FromSeconds(5), () => _client.CurrentStatus?.Running == true && !IsLoading);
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
            _allServices.Clear();
            Services.Clear();
            return;
        }

        try
        {
            IsLoading = true;
            ErrorMessage = null;
            ReadyState = AdminReadyState.Ready;
            IsReady = true;
            var list = await _api.GetTunnelServicesAsync();

            _allServices.Clear();
            _allServices.AddRange(list.Select(ServiceRowItem.FromSnapshot));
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
