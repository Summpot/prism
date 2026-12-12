using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using Prism.I18n;
using Prism.Services;

namespace Prism.ViewModels;

public partial class AdminRuntimeViewModel : AdminRefreshViewModel
{
    private readonly AdminApiClient _api = AdminApiClient.Instance;

    [ObservableProperty] private bool _isHealthy;
    [ObservableProperty] private string _healthText = "";
    [ObservableProperty] private string _configPath = "";
    [ObservableProperty] private string? _reloadResult;

    public AdminRuntimeViewModel()
    {
        _ = LoadDataAsync();
    }

    protected override TimeSpan RefreshInterval => TimeSpan.FromSeconds(5);

    [RelayCommand]
    public Task LoadDataAsync() => RefreshAsync();

    protected override Task ClearWhenNotReadyAsync()
    {
        IsHealthy = false;
        HealthText = "";
        ConfigPath = "";
        return Task.CompletedTask;
    }

    protected override async Task RefreshCoreAsync()
    {
        var refresh = CurrentRefresh;
        var healthTask = _api.GetHealthAsync();
        var pathTask = _api.GetConfigPathAsync();

        await Task.WhenAll(healthTask, pathTask);
        if (!CanPublish(refresh)) return;

        IsHealthy = (await healthTask).Ok;
        HealthText = IsHealthy ? Messages.RuntimeHealthOk() : Messages.RuntimeHealthDown();
        var path = (await pathTask).Path;
        ConfigPath = string.IsNullOrWhiteSpace(path) ? "" : path;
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
