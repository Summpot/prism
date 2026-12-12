using System.Collections.ObjectModel;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using Prism.Common;
using Prism.I18n;
using Prism.Services;

namespace Prism.ViewModels;

public partial class AdminOverviewViewModel : AdminRefreshViewModel
{
    private readonly NativeClientService _client;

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

    internal AdminOverviewViewModel(AdminApiClient api, NativeClientService client) : base(api) => _client = client;

    public AdminOverviewViewModel() : this(AdminApiClient.Instance, NativeClientService.Instance)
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
        var healthTask = Management.GetHealthAsync();
        var connsTask = Management.GetConnectionsAsync();
        var servicesTask = Management.GetTunnelServicesAsync();
        var configTask = Management.GetConfigPathAsync();
        var statsTask = Management.GetOptimizerStatsAsync();

        await Task.WhenAll(healthTask, connsTask, servicesTask, configTask, statsTask);
        if (!CanPublish(refresh)) return;

        var services = await servicesTask;
        var preview = services.Take(6).Select(ServiceRowItem.FromSnapshot).ToArray();
        IsHealthy = (await healthTask).Ok;
        ConnectionCount = (await connsTask).Count;
        ServiceCount = services.Count;
        var path = (await configTask).Path;
        ConfigPath = string.IsNullOrWhiteSpace(path) ? "" : path;
        Endpoint = ResolveEndpoint();
        PreviewServices.Clear();
        foreach (var row in preview)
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

    private long _latestReload;

    [RelayCommand]
    public async Task ReloadServerAsync()
    {
        var reload = ++_latestReload;
        try
        {
            ReloadMessage = Messages.CommonLoading();
            var res = await Management.ReloadCurrentServerAsync();
            if (reload != _latestReload) return;
            if (res == null)
            {
                ReloadMessage = null;
                return;
            }
            ReloadMessage = Messages.ReloadOk(res.Seq);
            AppServices.ShowSuccess(ReloadMessage);
        }
        catch (Exception ex)
        {
            if (reload != _latestReload) return;
            ReloadMessage = ex.Message;
            AppServices.ShowError(ex.Message, Messages.ReloadFailed());
        }
    }
}
