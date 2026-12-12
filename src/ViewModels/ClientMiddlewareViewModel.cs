using System.Collections.ObjectModel;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using Prism.I18n;
using Prism.Services;

namespace Prism.ViewModels;

public partial class ClientMiddlewareViewModel : ViewModelBase, INavigationAware
{
    private readonly IMiddlewareStore _client;

    public ObservableCollection<Prism.Native.MiddlewareItem> Middlewares { get; } = new();
    public ObservableCollection<MiddlewareFieldViewModel> ConfigFields { get; } = new();

    [ObservableProperty]
    private Prism.Native.MiddlewareItem? _selectedMiddleware;

    [ObservableProperty]
    private bool _isMiddlewareEnabled = true;

    [ObservableProperty]
    private string? _statusMessage;

    public ClientMiddlewareViewModel() : this(NativeClientService.Instance) { }

    internal ClientMiddlewareViewModel(IMiddlewareStore client)
    {
        _client = client;
        LoadData();
    }

    public void OnNavigatedTo()
    {
        LoadData(SelectedMiddleware?.Name);
    }

    public void OnNavigatedFrom()
    {
    }

    public void LoadData(string? preserveName = null)
    {
        try
        {
            ReloadCatalog(preserveName);
        }
        catch (Exception ex)
        {
            StatusMessage = ex.Message;
        }
    }

    private void ReloadCatalog(string? preserveName)
    {
        var list = _client.ListMiddlewares();
        Middlewares.Clear();
        SelectedMiddleware = MiddlewareEditor.FillCatalog(Middlewares, list, preserveName, item => item.Name);
    }

    partial void OnSelectedMiddlewareChanged(Prism.Native.MiddlewareItem? value)
    {
        ConfigFields.Clear();
        if (value == null) return;

        IsMiddlewareEnabled = MiddlewareEditor.Populate(ConfigFields, value);
    }

    [RelayCommand]
    public void SaveConfig()
    {
        if (SelectedMiddleware is { } selected) ChangeConfig(selected.Name, reset: false);
    }

    private protected virtual Task<bool> ConfirmResetAsync() =>
        AppServices.ConfirmAsync(Messages.CommonConfirm(), Messages.ConfirmResetMiddleware(), Messages.CommonReset());

    [RelayCommand]
    public async Task ResetConfigAsync()
    {
        if (SelectedMiddleware is not { } selected) return;
        if (!await ConfirmResetAsync() || SelectedMiddleware?.Name != selected.Name) return;
        ChangeConfig(selected.Name, reset: true);
    }

    private void ChangeConfig(string name, bool reset)
    {
        try
        {
            if (reset) _client.ResetMiddlewareConfig(name);
            else _client.UpdateMiddlewareConfig(name, MiddlewareEditor.ToConfig(ConfigFields, IsMiddlewareEnabled));

            ReloadCatalog(name);
            StatusMessage = reset ? Messages.MiddlewareResetDone(name) : Messages.MiddlewareApplied(name);
            AppServices.ShowSuccess(StatusMessage);
        }
        catch (Exception ex)
        {
            StatusMessage = ex.Message;
            if (reset) AppServices.ShowError(ex.Message);
        }
    }
}
