using System;
using System.Collections.Generic;
using System.Threading.Tasks;
using Avalonia.Input.Platform;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using Prism.I18n;
using Prism.Native;
using Prism.Services;

namespace Prism.ViewModels;

public partial class ClientOverviewViewModel
{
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
    private string _listenAddress = ProfileDefaults.ListenAddress;

    [ObservableProperty]
    private string _serverAddress = "";

    internal string ConnectionAddress =>
        RemoteLinkInput.Contains("://") ? RemoteLinkInput : $"{SelectedProtocol}{RemoteLinkInput}";

    private static (string? Protocol, string Address) SplitAddress(string value)
    {
        var marker = value.IndexOf("://", StringComparison.Ordinal);
        if (marker <= 0) return (null, value);
        var start = marker + 3;
        return (value[..start], value[start..]);
    }

    partial void OnRemoteLinkInputChanged(string value)
    {
        if (string.IsNullOrWhiteSpace(value)) return;
        var (protocol, address) = SplitAddress(value);
        if (protocol == null || !SupportedProtocols.Contains(protocol)) return;
        SelectedProtocol = protocol;
        RemoteLinkInput = address;
    }

    private void ApplySavedEndpoint(string server, string listen, string? transport)
    {
        ServerAddress = server;
        ListenAddress = listen;
        ActiveTransport = (transport ?? "AUTO").ToUpperInvariant();

        // A stored scheme may be absent from the shortcut menu. A bare host
        // keeps the current selection, initially auto. Empty profiles leave
        // the text being edited intact.
        if (string.IsNullOrWhiteSpace(server)) return;
        var (protocol, address) = SplitAddress(server);
        if (protocol != null) SelectedProtocol = protocol;
        RemoteLinkInput = address;
    }

    [RelayCommand]
    public async Task PasteToRemoteLinkInputAsync()
    {
        if (AppServices.Clipboard is { } clipboard)
        {
            var text = await clipboard.TryGetTextAsync();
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
    public Task CopyServerAddressAsync() => CopyAddressAsync(ServerAddress);

    [RelayCommand]
    public Task CopyConnectionAsync() => CopyAddressAsync(ConnectionAddress);

    private static async Task CopyAddressAsync(string address)
    {
        if (string.IsNullOrWhiteSpace(address) || AppServices.Clipboard is not { } clipboard) return;
        await clipboard.SetTextAsync(address);
        AppServices.ShowSuccess(Messages.CommonCopied(), Messages.CommonCopy());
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
                await DesktopConnection.ChangeAsync(_admin, _client.StopAsync);
            }
            string raw = ConnectionAddress;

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
            _config.SaveConfig(new SaveConfigRequest(null, patch));

            if (!string.IsNullOrWhiteSpace(token))
            {
                IsSessionAuthenticated = true;
                UpdateComputedProperties();
            }

            var context = await DesktopConnection.ChangeAsync(_admin, () => _client.StartAsync(
                serverAddr: serverAddr,
                transport: transport,
                authToken: token,
                listenAddr: listen,
                profileName: name
            ));

            if (context == _admin.SessionContext)
                _ = RefreshControlSessionAsync(Task.Delay(1000));
        }
        catch (Exception ex)
        {
            ErrorMessage = ex.Message;
        }
    }
}
