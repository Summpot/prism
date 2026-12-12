using System;
using System.Collections.Generic;
using System.Collections.ObjectModel;
using System.Linq;
using System.Text;
using System.Threading.Tasks;
using Avalonia;
using Avalonia.Input.Platform;
using Avalonia.Media;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using Prism.Common;
using Prism.I18n;
using Prism.Native;
using Prism.Services;

namespace Prism.ViewModels;

public partial class ClientLogsViewModel : ViewModelBase, INavigationAware
{
    private readonly NativeClientService _client;
    private readonly LogWindow _window = new();

    [ObservableProperty]
    private string _filterLevel = "ALL";

    [ObservableProperty]
    private string _searchQuery = "";

    [ObservableProperty]
    private bool _autoScroll = true;

    [ObservableProperty]
    private string _scrollButtonText = "";

    [ObservableProperty]
    private bool _isWordWrap = true;

    [ObservableProperty]
    private string _wrapButtonText = "";

    [ObservableProperty]
    private bool _hasLogs;

    [ObservableProperty]
    private bool _isEmpty = true;

    [ObservableProperty]
    private bool _copiedAll;

    [ObservableProperty]
    private string _copyButtonText = "";

    [ObservableProperty]
    private bool _isAtBottom = true;

    [ObservableProperty]
    private bool _showScrollToBottom;

    public event Action? ScrollToBottomRequested;

    public ObservableCollection<ClientLogEntry> FilteredLogs => _window.Entries;

    public IBrush AutoScrollBrush => !AutoScroll
        ? Converters.ThemeBrush("MutedForegroundColor", "#9ca3af")
        : (IsAtBottom
            ? Converters.ThemeBrush("PrimaryColor", "#2563eb")
            : Converters.ThemeBrush("WarningColor", "#f59e0b"));

    public IBrush WrapBrush => IsWordWrap
        ? Converters.ThemeBrush("PrimaryColor", "#2563eb")
        : Converters.ThemeBrush("MutedForegroundColor", "#9ca3af");

    public ClientLogsViewModel() : this(NativeClientService.Instance) { }

    internal ClientLogsViewModel(NativeClientService client)
    {
        _client = client;
        _client.LogsUpdated += OnLogsUpdated;
        UpdateScrollButtonText();
        UpdateWrapButtonText();
        OnLogsUpdated(_client.CurrentLogs);
    }

    protected override void OnLocaleChanged()
    {
        base.OnLocaleChanged();
        UpdateScrollButtonText();
        UpdateWrapButtonText();
        OnPropertyChanged(nameof(AutoScrollBrush));
        OnPropertyChanged(nameof(WrapBrush));
    }

    public void OnNavigatedTo()
    {
        _ = _client.RefreshLogsAsync();
    }

    public void OnNavigatedFrom()
    {
    }

    private void UpdateScrollButtonText()
    {
        string stateStr = AutoScroll
            ? (IsAtBottom
                ? Messages.ClientLogsOn()
                : Messages.ClientLogsPaused())
            : Messages.ClientLogsOff();
        ScrollButtonText = Messages.ClientLogsScroll(stateStr);
        if (!CopiedAll)
        {
            CopyButtonText = Messages.ClientLogsCopyAll();
        }
    }

    private void UpdateWrapButtonText()
    {
        string stateStr = IsWordWrap
            ? Messages.ClientLogsOn()
            : Messages.ClientLogsOff();
        WrapButtonText = Messages.ClientLogsWrap(stateStr);
    }

    private void OnLogsUpdated(List<ClientLogEntry> logs)
    {
        if (!Avalonia.Threading.Dispatcher.UIThread.CheckAccess())
        {
            Avalonia.Threading.Dispatcher.UIThread.Post(() => OnLogsUpdated(logs));
            return;
        }

        _window.Update(logs, FilterLevel, SearchQuery);
        HasLogs = FilteredLogs.Count > 0;
        IsEmpty = !HasLogs;
        ShowScrollToBottom = !IsAtBottom && HasLogs;
    }

    partial void OnFilterLevelChanged(string value)
    {
        OnLogsUpdated(_client.CurrentLogs);
    }

    partial void OnSearchQueryChanged(string value)
    {
        OnLogsUpdated(_client.CurrentLogs);
    }

    partial void OnAutoScrollChanged(bool value)
    {
        UpdateScrollButtonText();
        OnPropertyChanged(nameof(AutoScrollBrush));
    }

    partial void OnIsWordWrapChanged(bool value)
    {
        UpdateWrapButtonText();
        OnPropertyChanged(nameof(WrapBrush));
        if (AutoScroll && IsAtBottom)
        {
            ScrollToBottomRequested?.Invoke();
        }
    }

    partial void OnIsAtBottomChanged(bool value)
    {
        UpdateScrollButtonText();
        ShowScrollToBottom = !value && FilteredLogs.Count > 0;
        OnPropertyChanged(nameof(AutoScrollBrush));
    }

    [RelayCommand]
    public void SetFilter(string level)
    {
        FilterLevel = level;
    }

    [RelayCommand]
    public void ToggleWordWrap()
    {
        IsWordWrap = !IsWordWrap;
    }

    [RelayCommand]
    public void ToggleAutoScroll()
    {
        if (AutoScroll && IsAtBottom)
        {
            AutoScroll = false;
        }
        else
        {
            AutoScroll = true;
            ScrollToBottomRequested?.Invoke();
        }
    }

    [RelayCommand]
    public void ScrollToBottom()
    {
        AutoScroll = true;
        ScrollToBottomRequested?.Invoke();
    }

    [RelayCommand]
    public async Task ClearLogsAsync()
    {
        if (!await AppServices.ConfirmAsync(
                Messages.CommonConfirm(),
                Messages.ConfirmClearLogs(),
                Messages.ClientLogsClear()))
        {
            return;
        }
        await _client.ClearLogsAsync();
        AppServices.ShowInfo(Messages.LogsCleared());
    }

    [RelayCommand]
    public async Task CopyAllLogsAsync()
    {
        if (Application.Current?.ApplicationLifetime is Avalonia.Controls.ApplicationLifetimes.IClassicDesktopStyleApplicationLifetime desktop &&
            desktop.MainWindow?.Clipboard != null)
        {
            var logsSnapshot = FilteredLogs.ToList();
            string text = await Task.Run(() =>
            {
                var sb = new StringBuilder();
                foreach (var l in logsSnapshot)
                {
                    sb.AppendLine($"[{l.Timestamp}] [{l.Level}] {l.Target}: {l.Message}");
                }
                return sb.ToString();
            });

            await desktop.MainWindow.Clipboard.SetTextAsync(text);
            CopiedAll = true;
            CopyButtonText = Messages.CommonCopied();
            _ = Task.Delay(2000).ContinueWith(_ =>
            {
                Avalonia.Threading.Dispatcher.UIThread.Post(() =>
                {
                    CopiedAll = false;
                    CopyButtonText = Messages.ClientLogsCopyAll();
                });
            });
        }
    }
}
