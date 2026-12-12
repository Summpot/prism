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

public partial class ClientProfilesViewModel : ViewModelBase, INavigationAware
{
    private readonly IProfileStore _client;
    private readonly AdminApiClient _admin;

    public List<string> AvailableTransports { get; } = PrismLinkService.ProfileTransports();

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

    public ClientProfilesViewModel() : this(NativeClientService.Instance, AdminApiClient.Instance) { }

    internal ClientProfilesViewModel(IProfileStore client, AdminApiClient admin)
    {
        _client = client;
        _admin = admin;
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
                Profiles.Add(EditableProfile.FromNative(p, activeId, autoConnect));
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

        var newProf = EditableProfile.Import(parsed);
        Profiles.Add(newProf);
        SelectedProfile = newProf;
        ImportInputText = "";
        ShowImportBox = false;
        if (TrySaveSelectedProfile()) StatusMessage = $"Imported profile '{newProf.Name}'.";
    }

    [RelayCommand]
    public async Task ShareLinkAsync()
    {
        if (SelectedProfile == null) return;
        var link = SelectedProfile.ShareLink();

        if (AppServices.Clipboard is { } clipboard)
        {
            await clipboard.SetTextAsync(link);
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
        var p = EditableProfile.Create();
        Profiles.Add(p);
        SelectedProfile = p;
    }

    [RelayCommand]
    public void SaveSelectedProfile() => TrySaveSelectedProfile();

    private bool TrySaveSelectedProfile()
    {
        var selected = SelectedProfile;
        if (selected == null) return false;

        try
        {
            var candidate = selected.Clone();
            if (DraftProfile != null) candidate.ApplyDraft(DraftProfile);

            // List and preferences are separate writes. Only reflect a saved row
            // after the list succeeds, and keep the draft dirty until both finish.
            _client.SaveProfiles(Profiles.Select(p => (p == selected ? candidate : p).ToNative()).ToList());
            selected.ApplyProfileFields(candidate);
            if (selected.IsActive)
            {
                SaveActiveProfile(candidate);
            }
            else
            {
                _client.SaveConfig(new SaveConfigRequest(null, ClientConfigChanges.Empty));
            }
            selected.AutoConnect = candidate.AutoConnect;
        }
        catch (Exception ex)
        {
            IsDirty = true;
            StatusMessage = ex.Message;
            AppServices.ShowError(ex.Message, Messages.CommonSaveFailed());
            return false;
        }

        IsDirty = false;
        StatusMessage = Messages.CommonSave();
        AppServices.ShowSuccess(selected.Name);
        return true;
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

    private void SaveActiveProfile(EditableProfile profile) =>
        DesktopConnection.SelectProfile(_admin, _client.SaveConfig, profile.ToNative(), profile.AutoConnect);

    [RelayCommand]
    public void SetActiveProfile()
    {
        var selected = SelectedProfile;
        if (selected == null) return;
        try
        {
            SaveActiveProfile(selected);
            foreach (var p in Profiles)
            {
                p.IsActive = p.Id == selected.Id;
            }
            StatusMessage = $"'{selected.Name}' set as active profile.";
        }
        catch (Exception ex)
        {
            StatusMessage = ex.Message;
        }
    }
}
