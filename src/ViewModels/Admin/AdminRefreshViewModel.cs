using System;
using System.Threading;
using System.Threading.Tasks;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using Prism.I18n;
using Prism.Services;

namespace Prism.ViewModels;

public abstract partial class AdminRefreshViewModel : ViewModelBase, INavigationAware
{
    [ObservableProperty]
    private AdminReadyState _readyState = AdminReadyState.Loading;

    [ObservableProperty]
    private bool _isReady;

    [ObservableProperty]
    private bool _isLoading;

    [ObservableProperty]
    private string? _errorMessage;

    [ObservableProperty]
    private bool _autoRefresh = true;

    [ObservableProperty]
    private string _autoRefreshText = "";

    private CancellationTokenSource? _autoRefreshCts;

    protected abstract TimeSpan RefreshInterval { get; }

    protected virtual bool PauseAutoRefresh => false;

    protected virtual bool IsConnected => NativeClientService.Instance.CurrentStatus?.Running == true;
    protected virtual bool RefreshOnNavigation => IsConnected;
    protected virtual bool CanPoll => IsConnected;

    protected virtual AdminReadyState CheckReadiness() =>
        IsConnected ? AdminReadyState.Ready : AdminReadyState.Disconnected;

    protected virtual string FormatLoadError(Exception error) => Messages.AdminLoadFailed(error.Message);

    private protected AdminApiClient Management { get; }

    protected AdminRefreshViewModel() : this(AdminApiClient.Instance) { }

    private protected AdminRefreshViewModel(AdminApiClient management)
    {
        Management = management;
        UpdateAutoRefreshText();
    }

    private protected virtual Task<bool> ConfirmRemovalAsync(string message, string confirmText) =>
        AppServices.ConfirmAsync(Messages.CommonConfirm(), message, confirmText, destructive: true);

    // Approval belongs to the connection that displayed the prompt. A switch
    // while the command is in flight also makes its reply irrelevant here.
    private protected async Task<bool> ConfirmAndRemoveAsync(string message, string confirmText, Func<Task> send)
    {
        var context = Management.SessionContext;
        if (!await ConfirmRemovalAsync(message, confirmText) || context != Management.SessionContext)
            return false;

        try
        {
            await send();
            return context == Management.SessionContext;
        }
        catch (Exception) when (context != Management.SessionContext)
        {
            return false;
        }
    }

    protected override void OnLocaleChanged()
    {
        base.OnLocaleChanged();
        UpdateAutoRefreshText();
    }

    public virtual void OnNavigatedTo()
    {
        UpdateAutoRefreshText();
        if (RefreshOnNavigation) _ = RefreshAsync();
        if (AutoRefresh)
        {
            StartAutoRefresh();
        }
    }

    public virtual void OnNavigatedFrom()
    {
        StopAutoRefresh();
    }

    partial void OnAutoRefreshChanged(bool value)
    {
        UpdateAutoRefreshText();
        if (value) StartAutoRefresh();
        else StopAutoRefresh();
    }

    protected void UpdateAutoRefreshText()
    {
        string stateStr = AutoRefresh
            ? Messages.AdminOn()
            : Messages.AdminOff();
        AutoRefreshText = Messages.AdminAutoRefresh(stateStr);
    }

    [RelayCommand]
    public void ToggleAutoRefresh() => AutoRefresh = !AutoRefresh;

    [RelayCommand]
    public void GoToConnect()
    {
        NavigationService.Instance.NavigateTo(DesktopRoutes.ClientOverview);
    }

    [RelayCommand]
    public void DismissError()
    {
        ErrorMessage = null;
    }

    protected void StartAutoRefresh()
    {
        StopAutoRefresh();
        if (!AutoRefresh) return;

        _autoRefreshCts = new CancellationTokenSource();
        _ = PollAsync(_autoRefreshCts.Token);
    }

    protected void StopAutoRefresh()
    {
        _autoRefreshCts?.Cancel();
        _autoRefreshCts?.Dispose();
        _autoRefreshCts = null;
    }

    private async Task PollAsync(CancellationToken token)
    {
        using var timer = new PeriodicTimer(RefreshInterval);
        try
        {
            while (await timer.WaitForNextTickAsync(token).ConfigureAwait(false))
            {
                // Recheck on the UI thread. Navigation or a dialog may have intervened.
                await Avalonia.Threading.Dispatcher.UIThread.InvokeAsync(() => PollOnceAsync(token));
            }
        }
        catch (OperationCanceledException) when (token.IsCancellationRequested) { }
    }

    internal Task PollOnceAsync(CancellationToken token) =>
        !token.IsCancellationRequested && CanPoll && !IsLoading && !PauseAutoRefresh
            ? RefreshAsync()
            : Task.CompletedTask;

    protected bool BeginReadyCheck()
    {
        ReadyState = CheckReadiness();
        IsReady = ReadyState == AdminReadyState.Ready;
        if (!IsReady) ErrorMessage = null;
        return IsReady;
    }

    // A connection switch can leave the last session visible and both
    // endpoints ready. Match the original context as well as the latest poll.
    private long _refreshContext;
    private protected long CurrentRefresh { get; private set; }

    private protected bool CanPublish(long refresh) =>
        refresh == CurrentRefresh && _refreshContext == Management.SessionContext
        && CheckReadiness() == AdminReadyState.Ready;

    [RelayCommand]
    public async Task RefreshAsync()
    {
        var refresh = ++CurrentRefresh;
        _refreshContext = Management.SessionContext;
        if (!BeginReadyCheck())
        {
            IsLoading = false;
            await ClearWhenNotReadyAsync();
            return;
        }

        try
        {
            IsLoading = true;
            ErrorMessage = null;
            await RefreshCoreAsync();
        }
        catch (Exception ex)
        {
            if (CanPublish(refresh)) ErrorMessage = FormatLoadError(ex);
        }
        finally
        {
            if (refresh == CurrentRefresh)
            {
                IsLoading = false;
                if (!BeginReadyCheck()) await ClearWhenNotReadyAsync();
            }
        }
    }

    protected virtual Task ClearWhenNotReadyAsync() => Task.CompletedTask;

    protected abstract Task RefreshCoreAsync();
}
