using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using Prism.I18n;
using Prism.Services;

namespace Prism.ViewModels;

public partial class AdminRuntimeViewModel : ViewModelBase, INavigationAware
{
    private readonly AdminApiClient _api = AdminApiClient.Instance;
    private readonly NativeClientService _client = NativeClientService.Instance;

    [ObservableProperty] private bool _isHealthy;
    [ObservableProperty] private string _healthText = "";
    [ObservableProperty] private string _configPath = "";
    [ObservableProperty] private string? _reloadResult;
    [ObservableProperty] private bool _isLoading;
    [ObservableProperty] private string? _errorMessage;
    [ObservableProperty] private AdminReadyState _readyState = AdminReadyState.Loading;
    [ObservableProperty] private bool _isReady;

    [RelayCommand]
    public void GoToConnect() => NavigationService.Instance.NavigateTo("client.overview");

    [ObservableProperty] private bool _autoRefresh = true;
    [ObservableProperty] private string _autoRefreshText = "";
    private CancellationTokenSource? _autoRefreshCts;

    public AdminRuntimeViewModel()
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

    private void StartAutoRefresh()
    {
        AutoRefreshHelper.Stop(ref _autoRefreshCts);
        if (AutoRefresh)
        {
            _autoRefreshCts = AutoRefreshHelper.Start(LoadDataAsync, TimeSpan.FromSeconds(5), () => _client.CurrentStatus?.Running == true && !IsLoading);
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
            HealthText = "";
            ConfigPath = "";
            return;
        }

        try
        {
            IsLoading = true;
            ErrorMessage = null;
            ReadyState = AdminReadyState.Ready;
            IsReady = true;

            var healthTask = _api.GetHealthAsync();
            var pathTask = _api.GetConfigPathAsync();

            await Task.WhenAll(healthTask, pathTask);

            IsHealthy = (await healthTask).Ok;
            HealthText = IsHealthy ? Messages.RuntimeHealthOk() : Messages.RuntimeHealthDown();
            var path = (await pathTask).Path;
            ConfigPath = string.IsNullOrWhiteSpace(path) ? "" : path;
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

    [RelayCommand]
    public async Task TriggerReloadAsync()
    {
        try
        {
            var res = await _api.TriggerReloadAsync();
            ReloadResult = Messages.AdminReloadSent(res.Seq);
            AppServices.ShowSuccess(ReloadResult, Messages.AdminReload());
            await LoadDataAsync();
        }
        catch (Exception ex)
        {
            ReloadResult = Messages.AdminReloadFailed(ex.Message);
            AppServices.ShowError(ex.Message, Messages.ReloadFailed());
        }
    }
}
