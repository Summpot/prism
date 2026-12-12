using System;
using System.Collections.Generic;
using System.Collections.ObjectModel;
using System.Threading.Tasks;
using Avalonia;
using Avalonia.Input.Platform;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using Prism.Common;
using Prism.I18n;
using Prism.Native;
using Prism.Services;

namespace Prism.ViewModels;

public partial class ClientOverviewViewModel : ViewModelBase
{
    private readonly NativeClientService _client = NativeClientService.Instance;

    public List<string> SupportedProtocols { get; } = new()
    {
        "auto://",
        "prism://",
        "wt://",
        "quic://",
        "tcp://",
        "kcp://",
        "ws://",
        "wss://"
    };

    [ObservableProperty]
    private string _selectedProtocol = "auto://";

    [ObservableProperty]
    private string _remoteLinkInput = "";

    [ObservableProperty]
    private string _listenAddress = "127.0.0.1:25565";

    [ObservableProperty]
    private string _mappingText = "";

    [ObservableProperty]
    private string _discoveredServicesBadgeText = "";

    [ObservableProperty]
    private string _discoveredServicesEmptyTitle = "";

    [ObservableProperty]
    private string _discoveredServicesEmptyHint = "";

    [ObservableProperty]
    private bool _hasCumulativeHistory;

    [ObservableProperty]
    private string _cumulativeHistoryText = "";

    partial void OnRemoteLinkInputChanged(string value)
    {
        if (string.IsNullOrWhiteSpace(value)) return;
        var idx = value.IndexOf("://", StringComparison.Ordinal);
        if (idx > 0)
        {
            var proto = value.Substring(0, idx + 3);
            if (SupportedProtocols.Contains(proto))
            {
                SelectedProtocol = proto;
                RemoteLinkInput = value.Substring(idx + 3);
            }
        }
    }

    [RelayCommand]
    public async Task PasteToRemoteLinkInputAsync()
    {
        if (Avalonia.Application.Current?.ApplicationLifetime is Avalonia.Controls.ApplicationLifetimes.IClassicDesktopStyleApplicationLifetime desktop &&
            desktop.MainWindow?.Clipboard != null)
        {
            var text = await desktop.MainWindow.Clipboard.TryGetTextAsync();
            if (!string.IsNullOrWhiteSpace(text))
            {
                RemoteLinkInput = text.Trim();
            }
        }
    }

    [RelayCommand]
    public void ClearRemoteLinkInput()
    {
        RemoteLinkInput = "";
    }

    [RelayCommand]
    public async Task CopyServerAddressAsync()
    {
        if (string.IsNullOrWhiteSpace(ServerAddress)) return;
        if (Avalonia.Application.Current?.ApplicationLifetime is Avalonia.Controls.ApplicationLifetimes.IClassicDesktopStyleApplicationLifetime desktop &&
            desktop.MainWindow?.Clipboard != null)
        {
            await desktop.MainWindow.Clipboard.SetTextAsync(ServerAddress);
            AppServices.ShowSuccess(Messages.CommonCopied(), Messages.CommonCopy());
        }
    }

    [RelayCommand]
    public async Task CopyConnectionAsync()
    {
        string fullUrl = RemoteLinkInput.Contains("://") ? RemoteLinkInput : $"{SelectedProtocol}{RemoteLinkInput}";
        if (string.IsNullOrWhiteSpace(fullUrl)) return;
        if (Avalonia.Application.Current?.ApplicationLifetime is Avalonia.Controls.ApplicationLifetimes.IClassicDesktopStyleApplicationLifetime desktop &&
            desktop.MainWindow?.Clipboard != null)
        {
            await desktop.MainWindow.Clipboard.SetTextAsync(fullUrl);
            AppServices.ShowSuccess(Messages.CommonCopied(), Messages.CommonCopy());
        }
    }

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
    private string _serverAddress = "";

    [ObservableProperty]
    private string _statsViewMode = "session"; // "session" or "lifetime"

    [ObservableProperty]
    private string _uptimeText = "0s";

    [ObservableProperty]
    private string _rawBytesText = "0 B";

    [ObservableProperty]
    private string _wireBytesText = "0 B";

    [ObservableProperty]
    private string _savedRatioText = "0.0%";

    [ObservableProperty]
    private string _uplinkStatsText = "0 B (0%)";

    [ObservableProperty]
    private string _downlinkStatsText = "0 B (0%)";

    [ObservableProperty]
    private string _throughputText = "0 B/s";

    public ObservableCollection<ulong> ThroughputSamples { get; } = new();

    [ObservableProperty]
    private string? _errorMessage;

    public ObservableCollection<Prism.Native.ClientProfile> AvailableProfiles { get; } = new();

    [ObservableProperty]
    private Prism.Native.ClientProfile? _selectedProfile;

    private bool _isSwitchingProfile;

    public ObservableCollection<DiscoveredServiceItem> DiscoveredServices { get; } = new();

    public ClientOverviewViewModel()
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
            var cfg = _client.GetConfig();
            ProfileName = cfg.ActiveConfig.ProfileName ?? cfg.ActiveProfileId ?? "Default";
            ServerAddress = cfg.ActiveConfig.ServerAddr ?? "";
            ListenAddress = cfg.ActiveConfig.ListenAddr ?? "127.0.0.1:25565";
            ActiveTransport = (cfg.ActiveConfig.Transport ?? "AUTO").ToUpperInvariant();

            if (!string.IsNullOrWhiteSpace(ServerAddress))
            {
                var idx = ServerAddress.IndexOf("://", StringComparison.Ordinal);
                if (idx > 0)
                {
                    SelectedProtocol = ServerAddress.Substring(0, idx + 3);
                    RemoteLinkInput = ServerAddress.Substring(idx + 3);
                }
                else
                {
                    SelectedProtocol = "auto://";
                    RemoteLinkInput = ServerAddress;
                }
            }
            else
            {
                SelectedProtocol = "auto://";
                RemoteLinkInput = "";
            }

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
        string listen = !string.IsNullOrWhiteSpace(ListenAddress) ? ListenAddress : "127.0.0.1:25565";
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
            _client.SaveConfig(ClientConfigChanges.SelectProfile(value));

            ProfileName = value.Name;
            ServerAddress = value.ServerAddr;
            ListenAddress = value.ListenAddr;
            ActiveTransport = (value.Transport ?? "AUTO").ToUpperInvariant();
            if (!string.IsNullOrWhiteSpace(value.ServerAddr))
            {
                var idx = value.ServerAddr.IndexOf("://", StringComparison.Ordinal);
                if (idx > 0)
                {
                    SelectedProtocol = value.ServerAddr.Substring(0, idx + 3);
                    RemoteLinkInput = value.ServerAddr.Substring(idx + 3);
                }
                else
                {
                    RemoteLinkInput = value.ServerAddr;
                }
            }

            bool hasToken = !string.IsNullOrWhiteSpace(value.AuthToken);
            IsSessionAuthenticated = hasToken;
            UpdateComputedProperties();
        }
        catch (Exception ex)
        {
            ErrorMessage = Messages.AdminLoadFailed(ex.Message);
        }
    }

    private void OnThroughputSample(ulong bps)
    {
        ThroughputText = $"{Formatters.FormatBytes(bps)}/s";
        Avalonia.Threading.Dispatcher.UIThread.Post(() =>
        {
            ThroughputSamples.Add(bps);
            while (ThroughputSamples.Count > 30)
            {
                ThroughputSamples.RemoveAt(0);
            }
        });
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

        if (StatsViewMode == "session")
        {
            UptimeText = Formatters.FormatUptime(_client.UptimeSeconds);
            RawBytesText = Formatters.FormatBytes(status.Stats.RawBytes);
            WireBytesText = Formatters.FormatBytes(status.Stats.WireBytes);
            SavedRatioText = Formatters.FormatPercentage(status.Stats.SavedRatio);
        }
        else
        {
            var cum = status.CumulativeStats;
            if (cum != null)
            {
                UptimeText = $"{cum.SessionsCount + 1}";
                RawBytesText = Formatters.FormatBytes(cum.RawBytes + status.Stats.RawBytes);
                WireBytesText = Formatters.FormatBytes(cum.WireBytes + status.Stats.WireBytes);
                SavedRatioText = Formatters.FormatPercentage(cum.SavedRatio);
            }
            else
            {
                UptimeText = Formatters.FormatUptime(_client.UptimeSeconds);
                RawBytesText = Formatters.FormatBytes(status.Stats.RawBytes);
                WireBytesText = Formatters.FormatBytes(status.Stats.WireBytes);
                SavedRatioText = Formatters.FormatPercentage(status.Stats.SavedRatio);
            }
        }

        UplinkStatsText = $"{Formatters.FormatBytes(status.Stats.Uplink.WireBytes)} ({Formatters.FormatPercentage(status.Stats.Uplink.SavedRatio)})";
        DownlinkStatsText = $"{Formatters.FormatBytes(status.Stats.Downlink.WireBytes)} ({Formatters.FormatPercentage(status.Stats.Downlink.SavedRatio)})";

        // Update cumulative history for disconnected state
        var cumStat = status.CumulativeStats;
        if (!IsConnected && cumStat != null && cumStat.RawBytes > 0)
        {
            HasCumulativeHistory = true;
            CumulativeHistoryText = $"{Formatters.FormatBytes(cumStat.RawBytes)} 原始 • {Formatters.FormatBytes(cumStat.WireBytes)} 线路 • {Formatters.FormatPercentage(cumStat.SavedRatio)} 节省 ({cumStat.SessionsCount} 会话)";
        }
        else
        {
            HasCumulativeHistory = false;
        }

        ServiceCatalog.Sync(DiscoveredServices, status.KnownServices, status.ListenAddr);

        UpdateComputedProperties();

        RefreshSessionIfDue(status.Running);
    }

    [RelayCommand]
    public async Task ToggleTunnelAsync()
    {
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
    public async Task ConnectFromLinkAsync()
    {
        if (string.IsNullOrWhiteSpace(RemoteLinkInput)) return;

        try
        {
            ErrorMessage = null;
            if (IsRunning)
            {
                await _client.StopAsync();
            }
            string raw = RemoteLinkInput.Contains("://") ? RemoteLinkInput : $"{SelectedProtocol}{RemoteLinkInput}";
            
            var parsed = PrismLinkService.Parse(raw);
            string serverAddr = parsed?.ServerAddr ?? raw;
            string transport = parsed?.Transport ?? "auto";
            string listen = parsed?.ListenAddr ?? ListenAddress;
            string? token = !string.IsNullOrWhiteSpace(parsed?.AuthToken) ? parsed.AuthToken : null;
            string? name = parsed?.Name;

            var patch = ClientConfigChanges.Empty with
            {
                ProfileName = name,
                ServerAddr = serverAddr,
                Transport = transport,
                AuthToken = token,
                ListenAddr = listen,
                FakeLanBroadcast = parsed?.FakeLanBroadcast
            };
            _client.SaveConfig(new SaveConfigRequest(null, patch));

            if (!string.IsNullOrWhiteSpace(token))
            {
                IsSessionAuthenticated = true;
                UpdateComputedProperties();
            }

            await _client.StartAsync(
                serverAddr: serverAddr,
                transport: transport,
                authToken: token,
                listenAddr: listen,
                profileName: name
            );

            _ = Task.Run(async () =>
            {
                await Task.Delay(1000);
                await RefreshControlSessionAsync();
            });
        }
        catch (Exception ex)
        {
            ErrorMessage = ex.Message;
        }
    }

    [RelayCommand]
    public void SetStatsMode(string mode)
    {
        StatsViewMode = mode;
        if (_client.CurrentStatus != null)
        {
            OnStatusUpdated(_client.CurrentStatus);
        }
    }

    [RelayCommand]
    public void ResetStats()
    {
        _client.ResetStats();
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
