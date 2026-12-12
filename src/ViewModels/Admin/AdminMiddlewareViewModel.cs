using System.Collections.ObjectModel;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using Prism.I18n;
using Prism.Services;

namespace Prism.ViewModels;

public partial class AdminMiddlewareViewModel : ViewModelBase, INavigationAware
{
    private readonly AdminApiClient _api;
    private readonly Func<bool> _isConnected;

    public ObservableCollection<AdminMiddlewareItem> Middlewares { get; } = new();
    public ObservableCollection<MiddlewareFieldViewModel> ConfigFields { get; } = new();

    [ObservableProperty] private AdminMiddlewareItem? _selectedMiddleware;
    [ObservableProperty] private bool _isMiddlewareEnabled = true;
    [ObservableProperty] private string? _statusMessage;
    [ObservableProperty] private bool _isLoading;
    [ObservableProperty] private AdminReadyState _readyState = AdminReadyState.Loading;
    [ObservableProperty] private bool _isReady;
    [ObservableProperty] private string? _errorMessage;

    [RelayCommand]
    public void GoToConnect() => NavigationService.Instance.NavigateTo(DesktopRoutes.ClientOverview);

    public AdminMiddlewareViewModel()
        : this(AdminApiClient.Instance, () => NativeClientService.Instance.CurrentStatus?.Running == true)
    {
        _ = LoadDataAsync();
    }

    internal AdminMiddlewareViewModel(AdminApiClient api, Func<bool> isConnected)
    {
        _api = api;
        _isConnected = isConnected;
    }

    public void OnNavigatedTo() => _ = LoadDataAsync(SelectedMiddleware?.Name);
    public void OnNavigatedFrom() { }

    // This page is cached. An earlier navigation can still be waiting for its
    // catalog when the next navigation or a post-save reload starts.
    private object? _activeLoad;
    private AdminTarget _catalogTarget;
    private int _pendingWrites;

    private void UpdateLoading() => IsLoading = _activeLoad != null || _pendingWrites > 0;

    private bool CheckConnection()
    {
        if (_isConnected()) return true;
        ReadyState = AdminReadyState.Disconnected;
        IsReady = false;
        StatusMessage = null;
        Middlewares.Clear();
        SelectedMiddleware = null;
        return false;
    }

    public async Task LoadDataAsync(string? preserveName = null)
    {
        var load = _activeLoad = new object();
        var target = new AdminTarget(_api);
        bool CanPublish() => _activeLoad == load && CheckConnection() && target.IsCurrent(_api);

        try
        {
            if (!CheckConnection()) return;
            Middlewares.Clear();
            UpdateLoading();
            StatusMessage = null;
            ReadyState = AdminReadyState.Ready;
            IsReady = true;
            var list = await _api.GetMiddlewaresAsync();
            if (!CanPublish()) return;
            foreach (var item in list)
            {
                Middlewares.Add(item);
            }
            _catalogTarget = target;
            SelectedMiddleware = (!string.IsNullOrWhiteSpace(preserveName)
                ? Middlewares.FirstOrDefault(m => string.Equals(m.Name, preserveName, StringComparison.OrdinalIgnoreCase))
                : null) ?? Middlewares.FirstOrDefault();
        }
        catch (Exception ex)
        {
            if (CanPublish()) StatusMessage = ex.Message;
        }
        finally
        {
            if (_activeLoad == load)
            {
                _activeLoad = null;
                UpdateLoading();
            }
        }
    }

    partial void OnSelectedMiddlewareChanged(AdminMiddlewareItem? value)
    {
        ConfigFields.Clear();
        if (value == null) return;

        IsMiddlewareEnabled = MiddlewareEditor.Populate(ConfigFields, value);
    }

    [RelayCommand]
    public Task SaveConfigAsync() => ChangeConfigAsync(reset: false);

    [RelayCommand]
    public Task ResetConfigAsync() => ChangeConfigAsync(reset: true);

    private async Task ChangeConfigAsync(bool reset)
    {
        if (SelectedMiddleware is not { } selected || !_catalogTarget.CanSubmit(_api)) return;

        var context = _api.SessionContext;
        _pendingWrites++;
        try
        {
            UpdateLoading();
            var name = selected.Name;
            if (reset)
            {
                await _api.ResetMiddlewareConfigAsync(name);
            }
            else
            {
                var config = MiddlewareEditor.ToConfig(ConfigFields, IsMiddlewareEnabled);
                await _api.UpdateMiddlewareConfigAsync(name, config);
            }

            if (_api.SessionContext != context) return;
            StatusMessage = reset ? Messages.MiddlewareResetOk(name) : Messages.MiddlewareSaved(name);
            AppServices.ShowSuccess(StatusMessage, Messages.CommonSuccess());
            await LoadDataAsync(name);
        }
        catch (Exception ex)
        {
            if (_api.SessionContext != context) return;
            StatusMessage = ex.Message;
            AppServices.ShowError(ex.Message, reset ? Messages.CommonResetFailed() : Messages.CommonSaveFailed());
        }
        finally
        {
            _pendingWrites--;
            UpdateLoading();
        }
    }
}
