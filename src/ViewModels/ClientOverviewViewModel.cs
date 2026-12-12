using System;
using System.Collections.ObjectModel;
using System.Threading.Tasks;
using Avalonia;
using Avalonia.Input.Platform;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using Prism.I18n;
using Prism.Native;
using Prism.Services;

namespace Prism.ViewModels;

public partial class ClientOverviewViewModel : ViewModelBase
{
    private readonly NativeClientService _client;
    private readonly AdminApiClient _admin;
    private readonly IClientConfigStore _config;

    [ObservableProperty]
    private string _mappingText = "";

    [ObservableProperty]
    private string _discoveredServicesBadgeText = "";

    [ObservableProperty]
    private string _discoveredServicesEmptyTitle = "";

    [ObservableProperty]
    private string _discoveredServicesEmptyHint = "";

    [ObservableProperty]
    private bool _isRunning;

    partial void OnIsRunningChanged(bool value)
    {
        OnPropertyChanged(nameof(TunnelButtonText));
    }

    [ObservableProperty]
    private bool _isConnected;

    [ObservableProperty]
    private bool _isConnecting;

    partial void OnIsConnectingChanged(bool value)
    {
        OnPropertyChanged(nameof(TunnelButtonText));
    }

    public string TunnelButtonText => IsConnecting
        ? Messages.ClientConnecting()
        : Messages.ClientConnect();

    [ObservableProperty]
    private string _profileName = "Default";

    [ObservableProperty]
    private string _activeTransport = "AUTO";

    [ObservableProperty]
    private string? _errorMessage;

    public ObservableCollection<Prism.Native.ClientProfile> AvailableProfiles { get; } = new();

    [ObservableProperty]
    private Prism.Native.ClientProfile? _selectedProfile;

    private bool _isSwitchingProfile;

    public ObservableCollection<DiscoveredServiceItem> DiscoveredServices { get; } = new();

    internal ClientOverviewViewModel(NativeClientService client, AdminApiClient admin, IClientConfigStore? config = null)
    {
        _client = client;
        _admin = admin;
        _config = config ?? client;
    }

    public ClientOverviewViewModel() : this(NativeClientService.Instance, AdminApiClient.Instance)
    {
        _client.StatusUpdated += OnStatusUpdated;
        _client.ThroughputSampleAdded += OnThroughputSample;
        DesktopService.DeepLinkReceived += OnDeepLinkReceived;

        RefreshInitial();
    }

    private void RefreshInitial()
    {
        try
        {
            var cfg = _config.GetConfig();
            ProfileName = cfg.ActiveConfig.ProfileName ?? cfg.ActiveProfileId ?? "Default";
            ApplySavedEndpoint(cfg.ActiveConfig.ServerAddr ?? "",
                cfg.ActiveConfig.ListenAddr ?? PrismLinkService.DefaultListenAddress, cfg.ActiveConfig.Transport);

            bool hasToken = !string.IsNullOrWhiteSpace(cfg.ActiveConfig.AuthToken);
            SessionUsername = string.IsNullOrWhiteSpace(cfg.ActiveConfig.Username) ? "User" : cfg.ActiveConfig.Username;
            IsSessionAuthenticated = hasToken;

            _isSwitchingProfile = true;
            AvailableProfiles.Clear();
            var profiles = _client.GetProfiles();
            foreach (var p in profiles)
            {
                AvailableProfiles.Add(p);
            }
            SelectedProfile = AvailableProfiles.FirstOrDefault(p => p.Id == cfg.ActiveProfileId) ?? AvailableProfiles.FirstOrDefault();
            _isSwitchingProfile = false;

            UpdateComputedProperties();
        }
        catch
        {
            _isSwitchingProfile = false;
            UpdateComputedProperties();
        }
    }

    protected override void OnLocaleChanged()
    {
        base.OnLocaleChanged();
        UpdateComputedProperties();
        OnPropertyChanged(nameof(TunnelButtonText));
    }

    public void UpdateComputedProperties()
    {
        UpdateLoginOptions();

        string host = !string.IsNullOrWhiteSpace(ServerAddress) ? ServerAddress : RemoteLinkInput;
        string listen = !string.IsNullOrWhiteSpace(ListenAddress) ? ListenAddress : PrismLinkService.DefaultListenAddress;
        MappingText = $"{host} -> {listen}";

        string activeWord = Messages.ClientActive();
        DiscoveredServicesBadgeText = $"{DiscoveredServices.Count} {activeWord}";

        if (IsConnected)
        {
            DiscoveredServicesEmptyTitle = Messages.ClientWaitingServices();
            DiscoveredServicesEmptyHint = "";
        }
        else
        {
            DiscoveredServicesEmptyTitle = Messages.ClientNotConnectedService();
            DiscoveredServicesEmptyHint = Messages.ClientServiceHint();
        }
        OnPropertyChanged(nameof(TunnelButtonText));
    }

    partial void OnSelectedProfileChanged(Prism.Native.ClientProfile? value)
    {
        if (_isSwitchingProfile || value == null) return;

        try
        {
            _config.SaveConfig(ClientConfigChanges.SelectProfile(value));
            _admin.ChangeSessionContext();

            ProfileName = value.Name;
            ApplySavedEndpoint(value.ServerAddr, value.ListenAddr, value.Transport);

            bool hasToken = !string.IsNullOrWhiteSpace(value.AuthToken);
            IsSessionAuthenticated = hasToken;
            UpdateComputedProperties();
        }
        catch (Exception ex)
        {
            ErrorMessage = Messages.AdminLoadFailed(ex.Message);
        }
    }

    private void OnStatusUpdated(ClientStatusResponse status)
    {
        IsRunning = status.Running;
        IsConnected = status.Running && !string.IsNullOrWhiteSpace(status.ServerAddr);
        IsConnecting = status.Running && string.IsNullOrWhiteSpace(status.ServerAddr);

        if (!string.IsNullOrWhiteSpace(status.ServerAddr))
        {
            ServerAddress = status.ServerAddr;
        }

        if (!string.IsNullOrWhiteSpace(status.ListenAddr))
        {
            ListenAddress = status.ListenAddr;
        }

        ActiveTransport = (status.ActualTransport ?? status.Transport ?? "AUTO").ToUpperInvariant();

        UpdateTraffic(status);

        ServiceCatalog.Sync(DiscoveredServices, status.KnownServices, status.ListenAddr);

        UpdateComputedProperties();

        RefreshSessionIfDue(status.Running);
    }

    [RelayCommand]
    public async Task ToggleTunnelAsync()
    {
        _admin.ChangeSessionContext();
        try
        {
            ErrorMessage = null;
            if (IsRunning)
            {
                await _client.StopAsync();
            }
            else
            {
                await _client.StartAsync();
            }
        }
        catch (Exception ex)
        {
            ErrorMessage = ex.Message;
        }
    }

    [RelayCommand]
    public void DismissError()
    {
        ErrorMessage = null;
    }

    [RelayCommand]
    public async Task CopyTargetAsync(DiscoveredServiceItem item)
    {
        if (item == null) return;
        if (Application.Current?.ApplicationLifetime is Avalonia.Controls.ApplicationLifetimes.IClassicDesktopStyleApplicationLifetime desktop &&
            desktop.MainWindow?.Clipboard != null)
        {
            await desktop.MainWindow.Clipboard.SetTextAsync(item.TargetAddress);
            item.IsCopied = true;
            await Task.Delay(2000);
            item.IsCopied = false;
        }
    }
}
