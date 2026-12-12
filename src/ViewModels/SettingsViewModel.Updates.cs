using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using Prism.I18n;
using Prism.Native;
using Prism.Services;

namespace Prism.ViewModels;

public partial class SettingsViewModel
{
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

    partial void OnUpdateChannelChanged(string value)
    {
        SaveConfig(ClientConfigChanges.Empty with { UpdateChannel = value });
        OnPropertyChanged(nameof(VersionChannelText));
    }

    partial void OnAutoCheckUpdateChanged(bool value) =>
        SaveConfig(ClientConfigChanges.Empty with { AutoCheckUpdate = value });

    // Availability cannot identify the current operation, error or native version.
    // Only retain the message and string arguments, never the exception or reply.
    private Func<string?, string>? _formatStatus;

    partial void OnUpdateStatusMessageChanged(string? value) => _formatStatus = null;

    private string ShowStatus(Func<string?, string> message, string? locale = null)
    {
        var text = message(locale ?? Messages.CurrentLocale);
        UpdateStatusMessage = text;
        _formatStatus = message;
        return text;
    }

    private string ShowStatus(Func<string?, object?, string> message, string detail) =>
        ShowStatus(locale => message(locale, detail));

    internal void RefreshUpdateStatus(string locale)
    {
        if (_formatStatus is { } render) ShowStatus(render, locale);
    }

    [ObservableProperty]
    private bool _isInstallingUpdate;

    [RelayCommand]
    public Task CheckUpdateAsync() =>
        CheckForUpdateAsync(static channel => NativeClientService.Instance.CheckUpdateAsync(channel));

    internal async Task CheckForUpdateAsync(Func<string?, Task<UpdateCheckResponse>> check)
    {
        try
        {
            IsCheckingUpdate = true;
            ShowStatus(Messages.ClientUpdateCheckingForLocale);
            var res = await check(UpdateChannel);
            UpdateAvailable = res.Available;
            LatestVersion = res.Version ?? "";
            UpdateChangelog = res.Body ?? "";
            if (res.Available)
            {
                ShowStatus(Messages.ClientUpdateFoundForLocale, res.Version ?? "");
            }
            else
            {
                var currentVer = !string.IsNullOrWhiteSpace(res.CurrentVersion) ? res.CurrentVersion : AppVersion;
                ShowStatus(Messages.ClientUpdateUpToDateForLocale, currentVer);
            }
        }
        catch (Exception ex)
        {
            ShowStatus(Messages.ClientUpdateCheckFailedForLocale, ex.Message);
        }
        finally
        {
            IsCheckingUpdate = false;
        }
    }

    [RelayCommand]
    public Task InstallUpdateAsync() =>
        InstallAsync(static channel => NativeClientService.Instance.InstallUpdateAsync(channel));

    internal async Task InstallAsync(Func<string?, Task> install)
    {
        try
        {
            IsInstallingUpdate = true;
            ShowStatus(Messages.ClientUpdateInstallingForLocale);
            AppServices.ShowInfo(
                Messages.ClientUpdatePromptUpdating(),
                Messages.ClientUpdatePromptTitle());
            await install(UpdateChannel);
            ShowStatus(Messages.ClientUpdatePromptUpdatingForLocale);
        }
        catch (Exception ex)
        {
            var error = ShowStatus(Messages.ClientUpdateFailedForLocale, ex.Message);
            AppServices.ShowError(error, Messages.ClientUpdatePromptTitle());
        }
        finally
        {
            IsInstallingUpdate = false;
        }
    }
}
