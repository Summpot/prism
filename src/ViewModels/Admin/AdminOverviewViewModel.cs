using System.Collections.ObjectModel;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using Prism.Common;
using Prism.I18n;
using Prism.Services;

namespace Prism.ViewModels;

public partial class AdminOverviewViewModel : AdminRefreshViewModel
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
    private bool _isHealthy;

    public AdminOverviewViewModel()
    {
        _ = LoadDataAsync();
    }

    protected override TimeSpan RefreshInterval => TimeSpan.FromSeconds(8);
    protected override bool CanPoll => IsReady;
    protected override string FormatLoadError(Exception error) => error.Message;

    [RelayCommand]
    public void OpenConnections() => NavigationService.Instance.NavigateTo(DesktopRoutes.AdminConnections);

    [RelayCommand]
    public void OpenServices() => NavigationService.Instance.NavigateTo(DesktopRoutes.AdminServices);

    [RelayCommand]
    public void OpenTraffic() => NavigationService.Instance.NavigateTo(DesktopRoutes.AdminTraffic);

    [RelayCommand]
    public void OpenConnectors() => NavigationService.Instance.NavigateTo(DesktopRoutes.AdminConnectors);

    [RelayCommand]
    public Task LoadDataAsync() => RefreshAsync();

    protected override Task ClearWhenNotReadyAsync()
    {
        IsHealthy = false;
        ConnectionCount = 0;
        ServiceCount = 0;
        ConfigPath = "";
        Endpoint = "";
        PreviewServices.Clear();
        return Task.CompletedTask;
    }

    protected override async Task RefreshCoreAsync()
    {
        var refresh = CurrentRefresh;
        var healthTask = _api.GetHealthAsync();
        var connsTask = _api.GetConnectionsAsync();
        var servicesTask = _api.GetTunnelServicesAsync();
        var configTask = _api.GetConfigPathAsync();
        var statsTask = _api.GetOptimizerStatsAsync();

        await Task.WhenAll(healthTask, connsTask, servicesTask, configTask, statsTask);
        if (!CanPublish(refresh)) return;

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
