using System;
using System.Collections.Generic;
using System.Collections.ObjectModel;
using System.ComponentModel;
using System.Linq;
using System.Threading.Tasks;
using Avalonia.Input.Platform;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using Prism.I18n;
using Prism.Native;
using Prism.Services;

namespace Prism.ViewModels;

public class EditableProfile : ObservableObject
{
    public string Id { get; set; } = "";

    private string _name = "New Profile";
    public string Name
    {
        get => _name;
        set => SetProperty(ref _name, value);
    }

    private string _serverAddr = "relay.example.com:443";
    public string ServerAddr
    {
        get => _serverAddr;
        set => SetProperty(ref _serverAddr, value);
    }

    private string _transport = "auto";
    public string Transport
    {
        get => _transport;
        set => SetProperty(ref _transport, value);
    }

    private string _listenAddr = "127.0.0.1:25565";
    public string ListenAddr
    {
        get => _listenAddr;
        set => SetProperty(ref _listenAddr, value);
    }

    private bool _fakeLanBroadcast = true;
    public bool FakeLanBroadcast
    {
        get => _fakeLanBroadcast;
        set => SetProperty(ref _fakeLanBroadcast, value);
    }

    private bool _autoConnect = false;
    public bool AutoConnect
    {
        get => _autoConnect;
        set => SetProperty(ref _autoConnect, value);
    }

    private string _authToken = "";
    public string AuthToken
    {
        get => _authToken;
        set => SetProperty(ref _authToken, value);
    }

    private bool _isActive;
    public bool IsActive
    {
        get => _isActive;
        set => SetProperty(ref _isActive, value);
    }

    internal ClientProfile ToNative() =>
        new(Id: Id, Name: Name, ServerAddr: ServerAddr, Transport: Transport,
            AuthToken: AuthToken ?? "", ListenAddr: ListenAddr, FakeLanBroadcast: FakeLanBroadcast);

    public EditableProfile Clone()
    {
        var copy = new EditableProfile();
        copy.CopyFrom(this);
        return copy;
    }

    public void CopyFrom(EditableProfile other)
    {
        Id = other.Id;
        ApplyDraft(other);
        IsActive = other.IsActive;
    }

    // The selected row owns its identity and activation, even if the user
    // switched the active profile while this draft was open.
    internal void ApplyDraft(EditableProfile other)
    {
        Name = other.Name;
        ServerAddr = other.ServerAddr;
        Transport = other.Transport;
        ListenAddr = other.ListenAddr;
        FakeLanBroadcast = other.FakeLanBroadcast;
        AutoConnect = other.AutoConnect;
        AuthToken = other.AuthToken;
    }
}

public partial class ClientProfilesViewModel : ViewModelBase, INavigationAware
{
    private readonly IProfileStore _client;

    public List<string> AvailableTransports { get; } = new()
    {
        "auto",
        "webtransport",
        "tcp",
        "kcp",
        "quic",
        "websocket"
    };

    public ObservableCollection<EditableProfile> Profiles { get; } = new();

    [ObservableProperty]
    private EditableProfile? _selectedProfile;

    [ObservableProperty]
    private EditableProfile? _draftProfile;

    [ObservableProperty]
    private bool _isDirty;

    [ObservableProperty]
    private bool _isCopied;

    [ObservableProperty]
    private string _profilesCountText = "";

    [ObservableProperty]
    private string _editProfileTitle = "";

    private bool _suppressSelectionChange;

    partial void OnSelectedProfileChanged(EditableProfile? oldValue, EditableProfile? newValue)
    {
        if (_suppressSelectionChange) return;

        if (IsDirty && oldValue != null && oldValue != newValue)
        {
            var previousDraft = DraftProfile;
            Avalonia.Threading.Dispatcher.UIThread.Post(async () =>
            {
                bool discard = await AppServices.ConfirmAsync(
                    Messages.NodecfgUnsaved(),
                    Messages.ClientDiscardPrompt(),
                    Messages.CommonDiscard());
                if (!discard)
                {
                    _suppressSelectionChange = true;
                    try
                    {
                        SelectedProfile = oldValue;
                        DraftProfile = previousDraft;
                        IsDirty = true;
                    }
                    finally
                    {
                        _suppressSelectionChange = false;
                    }
                    UpdateComputed();
                }
            });
        }

        PingMs = null;
        ResetDraft();
    }

    partial void OnDraftProfileChanged(EditableProfile? oldValue, EditableProfile? newValue)
    {
        if (oldValue != null) oldValue.PropertyChanged -= OnDraftEdited;
        if (newValue != null) newValue.PropertyChanged += OnDraftEdited;
    }

    private void OnDraftEdited(object? sender, PropertyChangedEventArgs e)
    {
        IsDirty = true;
        UpdateComputed();
    }

    private void ResetDraft()
    {
        DraftProfile = SelectedProfile?.Clone();
        IsDirty = false;
        UpdateComputed();
    }

    protected override void OnLocaleChanged()
    {
        base.OnLocaleChanged();
        UpdateComputed();
    }

    private void UpdateComputed()
    {
        ProfilesCountText = Messages.ClientProfileCount(Profiles.Count);
        EditProfileTitle = Messages.ClientEditProfile(DraftProfile?.Name ?? "");
    }

    [RelayCommand]
    public void RevertDraft()
    {
        if (SelectedProfile != null)
        {
            ResetDraft();
            AppServices.ShowInfo(Messages.ClientRevertedToast(), Messages.CommonRevert());
        }
    }

    [ObservableProperty]
    private string? _statusMessage;

    [ObservableProperty]
    private string _importInputText = "";

    [ObservableProperty]
    private bool _showImportBox;

    [ObservableProperty]
    private int? _pingMs;

    [ObservableProperty]
    private bool _isPinging;

    public ClientProfilesViewModel() : this(NativeClientService.Instance) { }

    internal ClientProfilesViewModel(IProfileStore client)
    {
        _client = client;
        LoadProfiles();
    }

    public void OnNavigatedTo()
    {
        LoadProfiles();
    }

    public void OnNavigatedFrom()
    {
    }

    private void LoadProfiles()
    {
        var prevSelectedId = SelectedProfile?.Id;
        Profiles.Clear();
        try
        {
            var (rawProfiles, activeId, autoConnect) = _client.LoadProfiles();

            foreach (var p in rawProfiles)
            {
                Profiles.Add(new EditableProfile
                {
                    Id = p.Id,
                    Name = p.Name,
                    ServerAddr = p.ServerAddr,
                    Transport = p.Transport,
                    AuthToken = p.AuthToken,
                    ListenAddr = p.ListenAddr,
                    FakeLanBroadcast = p.FakeLanBroadcast,
                    AutoConnect = autoConnect,
                    IsActive = p.Id == activeId
                });
            }

            SelectedProfile = (prevSelectedId != null ? Profiles.FirstOrDefault(p => p.Id == prevSelectedId) : null)
                ?? Profiles.FirstOrDefault(p => p.IsActive)
                ?? Profiles.FirstOrDefault();
            UpdateComputed();
        }
        catch (Exception ex)
        {
            StatusMessage = ex.Message;
        }
    }

    [RelayCommand]
    public void ToggleImportBox()
    {
        ShowImportBox = !ShowImportBox;
    }

    [RelayCommand]
    public void ImportLink()
    {
        if (string.IsNullOrWhiteSpace(ImportInputText)) return;

        var parsed = PrismLinkService.Parse(ImportInputText);
        if (parsed == null || string.IsNullOrWhiteSpace(parsed.ServerAddr))
        {
            StatusMessage = "Invalid prism:// link or address.";
            return;
        }

        var newProf = new EditableProfile
        {
            Id = $"profile-{DateTimeOffset.UtcNow.ToUnixTimeMilliseconds()}",
            Name = string.IsNullOrWhiteSpace(parsed.Name) ? parsed.ServerAddr : parsed.Name,
            ServerAddr = parsed.ServerAddr,
            Transport = parsed.Transport,
            AuthToken = parsed.AuthToken ?? "",
            ListenAddr = parsed.ListenAddr,
            FakeLanBroadcast = parsed.FakeLanBroadcast
        };

        Profiles.Add(newProf);
        SelectedProfile = newProf;
        ImportInputText = "";
        ShowImportBox = false;
        SaveSelectedProfile();
        StatusMessage = $"Imported profile '{newProf.Name}'.";
    }

    [RelayCommand]
    public async Task ShareLinkAsync()
    {
        if (SelectedProfile == null) return;
        var link = PrismLinkService.Encode(
            SelectedProfile.Name,
            SelectedProfile.ServerAddr,
            SelectedProfile.Transport,
            SelectedProfile.ListenAddr,
            SelectedProfile.FakeLanBroadcast,
            SelectedProfile.AuthToken
        );

        if (Avalonia.Application.Current?.ApplicationLifetime is Avalonia.Controls.ApplicationLifetimes.IClassicDesktopStyleApplicationLifetime desktop && desktop.MainWindow?.Clipboard != null)
        {
            await desktop.MainWindow.Clipboard.SetTextAsync(link);
            StatusMessage = "Prism link copied to clipboard!";
            IsCopied = true;
            await Task.Delay(2000);
            IsCopied = false;
        }
    }

    [RelayCommand]
    public async Task PingServerAsync()
    {
        if (SelectedProfile == null || string.IsNullOrWhiteSpace(SelectedProfile.ServerAddr)) return;
        IsPinging = true;
        PingMs = null;
        try
        {
            var sw = System.Diagnostics.Stopwatch.StartNew();
            string addr = SelectedProfile.ServerAddr.Trim();
            int schemeIdx = addr.IndexOf("://", StringComparison.Ordinal);
            if (schemeIdx >= 0)
            {
                addr = addr[(schemeIdx + 3)..];
            }
            string host = addr;
            int port = 7000;
            if (addr.StartsWith('['))
            {
                int close = addr.IndexOf(']');
                if (close > 0)
                {
                    host = addr.Substring(1, close - 1);
                    if (close + 1 < addr.Length && addr[close + 1] == ':')
                    {
                        int.TryParse(addr[(close + 2)..], out port);
                    }
                }
            }
            else if (addr.Contains(':'))
            {
                var parts = addr.Split(':');
                host = parts[0];
                int.TryParse(parts[^1], out port);
            }

            using var client = new System.Net.Sockets.TcpClient();
            using var cts = new System.Threading.CancellationTokenSource(TimeSpan.FromSeconds(3));
            await client.ConnectAsync(host, port, cts.Token);
            sw.Stop();
            PingMs = (int)sw.ElapsedMilliseconds;
            StatusMessage = $"Ping to {host}:{port} succeeded in {PingMs}ms.";
        }
        catch (Exception ex)
        {
            PingMs = -1;
            StatusMessage = $"Ping failed: {ex.Message}";
        }
        finally
        {
            IsPinging = false;
        }
    }

    [RelayCommand]
    public void NewProfile()
    {
        var p = new EditableProfile
        {
            Id = $"profile-{DateTimeOffset.UtcNow.ToUnixTimeMilliseconds()}",
            Name = "New Profile",
            ServerAddr = "relay.example.com",
            Transport = "auto",
            ListenAddr = "127.0.0.1:25565",
            FakeLanBroadcast = true
        };
        Profiles.Add(p);
        SelectedProfile = p;
    }

    [RelayCommand]
    public void SaveSelectedProfile()
    {
        if (SelectedProfile == null) return;
        try
        {
            if (DraftProfile != null)
            {
                SelectedProfile.ApplyDraft(DraftProfile);
                IsDirty = false;
            }

            _client.SaveProfiles(Profiles.Select(p => p.ToNative()).ToList());

            if (SelectedProfile.IsActive)
            {
                _client.SaveConfig(ClientConfigChanges.SelectProfile(
                    SelectedProfile.ToNative(), SelectedProfile.AutoConnect));
            }
            else
            {
                _client.SaveConfig(new SaveConfigRequest(null, ClientConfigChanges.Empty));
            }

            StatusMessage = Messages.CommonSave();
            AppServices.ShowSuccess(SelectedProfile.Name);
        }
        catch (Exception ex)
        {
            StatusMessage = ex.Message;
            AppServices.ShowError(ex.Message, Messages.CommonSaveFailed());
        }
    }

    [RelayCommand]
    public async Task DeleteProfileAsync(EditableProfile? profile)
    {
        var target = profile ?? SelectedProfile;
        if (target == null) return;
        if (!await AppServices.ConfirmAsync(
                Messages.CommonConfirm(),
                Messages.ConfirmDeleteProfile(),
                Messages.CommonDelete(),
                destructive: true))
        {
            return;
        }
        bool wasActive = target.IsActive;

        Profiles.Remove(target);
        if (SelectedProfile == target)
        {
            SelectedProfile = Profiles.FirstOrDefault();
        }

        if (wasActive && SelectedProfile != null)
        {
            SetActiveProfile();
        }
        else
        {
            SaveSelectedProfile();
        }
    }

    [RelayCommand]
    public async Task DeleteSelectedProfileAsync()
    {
        await DeleteProfileAsync(SelectedProfile);
    }

    [RelayCommand]
    public void SetActiveProfile()
    {
        if (SelectedProfile == null) return;
        foreach (var p in Profiles)
        {
            p.IsActive = p.Id == SelectedProfile.Id;
        }

        try
        {
            _client.SaveConfig(ClientConfigChanges.SelectProfile(
                SelectedProfile.ToNative(), SelectedProfile.AutoConnect));
            StatusMessage = $"'{SelectedProfile.Name}' set as active profile.";
        }
        catch (Exception ex)
        {
            StatusMessage = ex.Message;
        }
    }
}
