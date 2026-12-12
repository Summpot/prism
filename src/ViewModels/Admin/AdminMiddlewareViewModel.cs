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
        try
        {
            if (!CheckConnection()) return;
            Middlewares.Clear();
            IsLoading = true;
            StatusMessage = null;
            ReadyState = AdminReadyState.Ready;
            IsReady = true;
            var list = await _api.GetMiddlewaresAsync();
            if (_activeLoad != load || !CheckConnection()) return;
            foreach (var item in list)
            {
                Middlewares.Add(item);
            }
            SelectedMiddleware = (!string.IsNullOrWhiteSpace(preserveName)
                ? Middlewares.FirstOrDefault(m => string.Equals(m.Name, preserveName, StringComparison.OrdinalIgnoreCase))
                : null) ?? Middlewares.FirstOrDefault();
        }
        catch (Exception ex)
        {
            if (_activeLoad == load && CheckConnection())
                StatusMessage = ex.Message;
        }
        finally
        {
            if (_activeLoad == load)
            {
                _activeLoad = null;
                IsLoading = false;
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
    public async Task SaveConfigAsync()
    {
        if (SelectedMiddleware == null) return;

        try
        {
            IsLoading = true;
            var dict = MiddlewareEditor.ToConfig(ConfigFields, IsMiddlewareEnabled);

            string currentName = SelectedMiddleware.Name;
            await _api.UpdateMiddlewareConfigAsync(currentName, dict);
            StatusMessage = Messages.MiddlewareSaved(currentName);
            AppServices.ShowSuccess(StatusMessage, Messages.CommonSuccess());
            await LoadDataAsync(currentName);
        }
        catch (Exception ex)
        {
            StatusMessage = ex.Message;
            AppServices.ShowError(ex.Message, Messages.CommonSaveFailed());
        }
        finally
        {
            IsLoading = false;
        }
    }

    [RelayCommand]
    public async Task ResetConfigAsync()
    {
        if (SelectedMiddleware == null) return;

        try
        {
            IsLoading = true;
            string currentName = SelectedMiddleware.Name;
            await _api.ResetMiddlewareConfigAsync(currentName);
            StatusMessage = Messages.MiddlewareResetOk(currentName);
            AppServices.ShowSuccess(StatusMessage, Messages.CommonSuccess());
            await LoadDataAsync(currentName);
        }
        catch (Exception ex)
        {
            StatusMessage = ex.Message;
            AppServices.ShowError(ex.Message, Messages.CommonResetFailed());
        }
        finally
        {
            IsLoading = false;
        }
    }
}
