using System;
using System.Threading.Tasks;
using Avalonia;
using Avalonia.Input.Platform;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using Prism.I18n;
using Prism.Native;
using Prism.Services;

namespace Prism.ViewModels;

public partial class SettingsViewModel : ViewModelBase, INavigationAware
{
    private readonly IClientConfigStore _config;
    private readonly Action<bool, bool> _setAutostart;

    [ObservableProperty]
    private string _activeTab = "general";

    [ObservableProperty]
    private string _currentLocale = Messages.DefaultLocale;

    [ObservableProperty]
    private string _selectedTheme = Common.DesktopTheme.DefaultId;

    [ObservableProperty]
    private bool _autoConnect;

    [ObservableProperty]
    private bool _autostart;

    [ObservableProperty]
    private bool _silentAutostart;

    [ObservableProperty]
    private bool _fakeLanBroadcast;

    [ObservableProperty]
    private string _deviceId = "";

    [ObservableProperty]
    private string _updateChannel = Common.UpdateChannelOption.Default.Id;

    [ObservableProperty]
    private bool _autoCheckUpdate = true;

    [ObservableProperty]
    private string? _updateStatusMessage;

    [ObservableProperty]
    private bool _isCheckingUpdate;

    [ObservableProperty]
    private bool _updateAvailable;

    [ObservableProperty]
    private string? _latestVersion;

    [ObservableProperty]
    private string? _updateChangelog;

    public static readonly Common.LocaleOption[] AvailableLanguages =
        Common.LocaleOption.CreateChoices();

    public static readonly string[] AvailableThemes = Common.DesktopTheme.Names();
    public static readonly string[] AvailableUpdateChannels =
        Common.UpdateChannelOption.All.Select(option => option.Id).ToArray();

    public string AppVersion
    {
        get
        {
            var version = typeof(App).Assembly.GetName().Version;
            return version == null ? "v0.1.0" : $"v{version.ToString(3)}";
        }
    }

    public string VersionChannelText => $"{AppVersion} ({UpdateChannel})";

    public string ArchitectureText =>
        $"{System.Runtime.InteropServices.RuntimeInformation.OSDescription} {System.Runtime.InteropServices.RuntimeInformation.ProcessArchitecture}";

    private bool _isLoading;

    public SettingsViewModel() : this(NativeClientService.Instance, DesktopService.SetAutostart)
        => OnNavigatedTo();

    internal SettingsViewModel(IClientConfigStore config, Action<bool, bool> setAutostart)
    {
        _config = config;
        _setAutostart = setAutostart;
    }

    public void OnNavigatedTo()
    {
        CurrentLocale = LocalizationManager.Instance.CurrentLocale;
        SelectedTheme = DesktopService.GetUiTheme();
        try
        {
            LoadPreferences(DesktopService.IsAutostartEnabled());
            IsAdmin = AdminApiClient.Instance.CurrentSession?.IsAdmin == true;
        }
        catch
        {
        }
    }

    public void OnNavigatedFrom()
    {
    }

    internal void LoadPreferences(bool systemAutostart)
    {
        try
        {
            _isLoading = true;
            var cfg = _config.GetConfig();
            AutoConnect = cfg.ActiveConfig.AutoConnect;
            FakeLanBroadcast = cfg.ActiveConfig.FakeLanBroadcast;
            DeviceId = !string.IsNullOrWhiteSpace(cfg.DeviceId) ? cfg.DeviceId : Guid.NewGuid().ToString("N")[..16];
            UpdateChannel = Common.UpdateChannelOption.Resolve(cfg.ActiveConfig.UpdateChannel).Id;
            AutoCheckUpdate = cfg.ActiveConfig.AutoCheckUpdate;
            Autostart = systemAutostart || cfg.ActiveConfig.Autostart;
            SilentAutostart = cfg.ActiveConfig.SilentAutostart;
        }
        finally
        {
            _isLoading = false;
        }
    }

    private void SaveConfig(ClientConfigPatch patch)
    {
        if (_isLoading) return;

        try
        {
            // Apply to the current selection in the storage transaction.
            _config.SaveConfig(new SaveConfigRequest(null, patch));
        }
        catch
        {
        }
    }

    partial void OnCurrentLocaleChanged(string value)
    {
        LocalizationManager.Instance.CurrentLocale = value;
        DesktopService.SetUiLocale(value);
        if (UpdateAvailable)
        {
            UpdateStatusMessage = Messages.ClientUpdateFound(LatestVersion ?? "");
        }
        else if (!string.IsNullOrEmpty(UpdateStatusMessage))
        {
            UpdateStatusMessage = Messages.ClientUpdateUpToDate(AppVersion);
        }
    }

    partial void OnSelectedThemeChanged(string value)
    {
        DesktopService.SetUiTheme(value);
        if (Application.Current != null)
        {
            Application.Current.RequestedThemeVariant = Common.DesktopTheme.Resolve(value);
        }
    }

    private void SaveStartup(bool updateCommand)
    {
        if (_isLoading) return;
        if (updateCommand) _setAutostart(Autostart, SilentAutostart);
        SaveConfig(ClientConfigChanges.Empty with
        {
            Autostart = Autostart,
            SilentAutostart = SilentAutostart
        });
    }

    partial void OnAutostartChanged(bool value) => SaveStartup(updateCommand: true);
    partial void OnSilentAutostartChanged(bool value) => SaveStartup(updateCommand: Autostart);

    partial void OnAutoConnectChanged(bool value) =>
        SaveConfig(ClientConfigChanges.Empty with { AutoConnect = value });

    partial void OnFakeLanBroadcastChanged(bool value) =>
        SaveConfig(ClientConfigChanges.Empty with { FakeLanBroadcast = value });

    partial void OnUpdateChannelChanged(string value)
    {
        SaveConfig(ClientConfigChanges.Empty with { UpdateChannel = value });
        OnPropertyChanged(nameof(VersionChannelText));
    }

    partial void OnAutoCheckUpdateChanged(bool value) =>
        SaveConfig(ClientConfigChanges.Empty with { AutoCheckUpdate = value });

    [ObservableProperty]
    private bool _isAdmin;

    [ObservableProperty]
    private bool _copiedDeviceIdNotice;

    [RelayCommand]
    public void SelectTab(string tab)
    {
        ActiveTab = tab;
    }

    [RelayCommand]
    public void SelectTheme(string theme)
    {
        SelectedTheme = theme;
    }

    [RelayCommand]
    public void SelectLocale(string locale)
    {
        CurrentLocale = locale;
    }

    [RelayCommand]
    public void GoToProfiles()
    {
        NavigationService.Instance.NavigateTo(DesktopRoutes.ClientProfiles);
    }

    [RelayCommand]
    public void OpenGitHub()
    {
        NativeClientService.Instance.OpenExternalUrl("https://github.com/Summpot/prism");
    }

    [RelayCommand]
    public async Task CopyDeviceIdAsync()
    {
        if (Application.Current?.ApplicationLifetime is Avalonia.Controls.ApplicationLifetimes.IClassicDesktopStyleApplicationLifetime desktop &&
            desktop.MainWindow?.Clipboard != null)
        {
            await desktop.MainWindow.Clipboard.SetTextAsync(DeviceId);
            CopiedDeviceIdNotice = true;
            _ = Task.Delay(2000).ContinueWith(_ =>
            {
                Avalonia.Threading.Dispatcher.UIThread.Post(() => CopiedDeviceIdNotice = false);
            });
        }
    }

    [ObservableProperty]
    private bool _isInstallingUpdate;

    [RelayCommand]
    public async Task CheckUpdateAsync()
    {
        try
        {
            IsCheckingUpdate = true;
            UpdateStatusMessage = Messages.ClientUpdateChecking();
            var res = await NativeClientService.Instance.CheckUpdateAsync(UpdateChannel);
            UpdateAvailable = res.Available;
            LatestVersion = res.Version ?? "";
            UpdateChangelog = res.Body ?? "";
            if (res.Available)
            {
                UpdateStatusMessage = Messages.ClientUpdateFound(res.Version ?? "");
            }
            else
            {
                var currentVer = !string.IsNullOrWhiteSpace(res.CurrentVersion) ? res.CurrentVersion : AppVersion;
                UpdateStatusMessage = Messages.ClientUpdateUpToDate(currentVer);
            }
        }
        catch (Exception ex)
        {
            UpdateStatusMessage = Messages.ClientUpdateCheckFailed(ex.Message);
        }
        finally
        {
            IsCheckingUpdate = false;
        }
    }

    [RelayCommand]
    public async Task InstallUpdateAsync()
    {
        try
        {
            IsInstallingUpdate = true;
            UpdateStatusMessage = Messages.ClientUpdateInstalling();
            AppServices.ShowInfo(
                Messages.ClientUpdatePromptUpdating(),
                Messages.ClientUpdatePromptTitle());
            await NativeClientService.Instance.InstallUpdateAsync(UpdateChannel);
            UpdateStatusMessage = Messages.ClientUpdatePromptUpdating();
        }
        catch (Exception ex)
        {
            UpdateStatusMessage = Messages.ClientUpdateFailed(ex.Message);
            AppServices.ShowError(UpdateStatusMessage, Messages.ClientUpdatePromptTitle());
        }
        finally
        {
            IsInstallingUpdate = false;
        }
    }
}
