using System.Collections.ObjectModel;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using Prism.I18n;
using Prism.Services;

namespace Prism.ViewModels;

public partial class ClientMiddlewareViewModel : ViewModelBase, INavigationAware
{
    private readonly NativeClientService _client = NativeClientService.Instance;

    public ObservableCollection<Prism.Native.MiddlewareItem> Middlewares { get; } = new();
    public ObservableCollection<MiddlewareFieldViewModel> ConfigFields { get; } = new();

    [ObservableProperty]
    private Prism.Native.MiddlewareItem? _selectedMiddleware;

    [ObservableProperty]
    private bool _isMiddlewareEnabled = true;

    [ObservableProperty]
    private string? _statusMessage;

    public ClientMiddlewareViewModel()
    {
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
        Middlewares.Clear();
        try
        {
            var list = _client.ListMiddlewares();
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
            StatusMessage = ex.Message;
        }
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
        if (SelectedMiddleware == null) return;

        try
        {
            var dict = MiddlewareEditor.ToConfig(ConfigFields, IsMiddlewareEnabled);

            string currentName = SelectedMiddleware.Name;
            _client.UpdateMiddlewareConfig(currentName, dict);
            StatusMessage = Messages.MiddlewareApplied(currentName);
            LoadData(currentName);
            AppServices.ShowSuccess(StatusMessage);
        }
        catch (Exception ex)
        {
            StatusMessage = ex.Message;
        }
    }

    [RelayCommand]
    public async Task ResetConfigAsync()
    {
        if (SelectedMiddleware == null) return;
        if (!await AppServices.ConfirmAsync(
                Messages.CommonConfirm(),
                Messages.ConfirmResetMiddleware(),
                Messages.CommonReset()))
        {
            return;
        }

        try
        {
            string currentName = SelectedMiddleware.Name;
            _client.ResetMiddlewareConfig(currentName);
            StatusMessage = Messages.MiddlewareResetDone(currentName);
            LoadData(currentName);
            AppServices.ShowSuccess(StatusMessage);
        }
        catch (Exception ex)
        {
            StatusMessage = ex.Message;
            AppServices.ShowError(ex.Message);
        }
    }
}
