using System.Collections.ObjectModel;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using Prism.Common;
using Prism.I18n;
using Prism.Services;

namespace Prism.ViewModels;

public partial class AdminOverviewViewModel : ViewModelBase, INavigationAware
{
    private readonly AdminApiClient _api = AdminApiClient.Instance;
    private readonly NativeClientService _client = NativeClientService.Instance;

    [ObservableProperty]
    private int _connectionCount = 0;

    [ObservableProperty]
    private int _serviceCount = 0;

    [ObservableProperty]
    private string _configPath = "";

    [ObservableProperty]
    private string _endpoint = "";

    [ObservableProperty]
    private string _savedRatioText = "0.0%";

    public ObservableCollection<ServiceRowItem> PreviewServices { get; } = new();

    [ObservableProperty]
    private string? _reloadMessage;

    [ObservableProperty]
    private bool _isLoading;

    [ObservableProperty]
    private string? _errorMessage;

    [ObservableProperty]
    private AdminReadyState _readyState = AdminReadyState.Loading;

    [ObservableProperty]
    private bool _isReady;

    [ObservableProperty]
    private bool _isHealthy;

    [ObservableProperty]
    private bool _autoRefresh = true;

    [ObservableProperty]
    private string _autoRefreshText = "";

    private CancellationTokenSource? _autoRefreshCts;

    public AdminOverviewViewModel()
    {
        UpdateAutoRefreshText();
        _ = LoadDataAsync();
    }

    public void OnNavigatedTo()
    {
        UpdateAutoRefreshText();
        if (_client.CurrentStatus?.Running == true)
        {
            _ = LoadDataAsync();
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
    public void GoToConnect() => NavigationService.Instance.NavigateTo("client.overview");

    [RelayCommand]
    public void OpenConnections() => NavigationService.Instance.NavigateTo("admin.connections");

    [RelayCommand]
    public void OpenServices() => NavigationService.Instance.NavigateTo("admin.services");

    [RelayCommand]
    public void OpenTraffic() => NavigationService.Instance.NavigateTo("admin.traffic");

    [RelayCommand]
    public void OpenConnectors() => NavigationService.Instance.NavigateTo("admin.connectors");

    [RelayCommand]
    public void DismissError() => ErrorMessage = null;

    private void StartAutoRefresh()
    {
        AutoRefreshHelper.Stop(ref _autoRefreshCts);
        if (AutoRefresh)
        {
            _autoRefreshCts = AutoRefreshHelper.Start(LoadDataAsync, TimeSpan.FromSeconds(8), () => IsReady && !IsLoading);
        }
    }

    private void StopAutoRefresh() => AutoRefreshHelper.Stop(ref _autoRefreshCts);

    [RelayCommand]
    public async Task LoadDataAsync()
    {
        if (_client.CurrentStatus?.Running != true)
        {
            ReadyState = AdminReadyState.Disconnected;
            IsReady = false;
            ErrorMessage = null;
            IsHealthy = false;
            ConnectionCount = 0;
            ServiceCount = 0;
            ConfigPath = "";
            Endpoint = "";
            PreviewServices.Clear();
            return;
        }

        try
        {
            IsLoading = true;
            ErrorMessage = null;
            ReadyState = AdminReadyState.Ready;
            IsReady = true;

            var healthTask = _api.GetHealthAsync();
            var connsTask = _api.GetConnectionsAsync();
            var servicesTask = _api.GetTunnelServicesAsync();
            var configTask = _api.GetConfigPathAsync();
            var statsTask = _api.GetOptimizerStatsAsync();

            await Task.WhenAll(healthTask, connsTask, servicesTask, configTask, statsTask);

            IsHealthy = (await healthTask).Ok;
            var services = await servicesTask;
            ConnectionCount = (await connsTask).Count;
            ServiceCount = services.Count;
            var path = (await configTask).Path;
            ConfigPath = string.IsNullOrWhiteSpace(path) ? "" : path;
            Endpoint = ResolveEndpoint();
            PreviewServices.Clear();
            foreach (var row in services.Take(6).Select(ServiceRowItem.FromSnapshot))
            {
                PreviewServices.Add(row);
            }
            try
            {
                SavedRatioText = Formatters.FormatPercentage((await statsTask).Global.SavedRatio);
            }
            catch
            {
                SavedRatioText = "0.0%";
            }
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

    private string ResolveEndpoint()
    {
        return _client.CurrentStatus?.ServerAddr ?? "";
    }

    [RelayCommand]
    public async Task ReloadServerAsync()
    {
        try
        {
            ReloadMessage = Messages.CommonLoading();
            var res = await _api.TriggerReloadAsync();
            ReloadMessage = Messages.ReloadOk(res.Seq);
            AppServices.ShowSuccess(ReloadMessage);
        }
        catch (Exception ex)
        {
            ReloadMessage = ex.Message;
            AppServices.ShowError(ex.Message, Messages.ReloadFailed());
        }
    }
}
