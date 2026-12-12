using System;
using Avalonia;
using Avalonia.Controls;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using Prism.I18n;
using Prism.Services;
using ShadUI;
using Window = Avalonia.Controls.Window;

namespace Prism.ViewModels;

public partial class MainWindowViewModel : ViewModelBase
{
    public NavigationService Navigation { get; } = NavigationService.Instance;
    public NativeClientService NativeClient { get; } = NativeClientService.Instance;

    public DialogManager DialogManager => AppServices.DialogManager;
    public ToastManager ToastManager => AppServices.ToastManager;

    [ObservableProperty]
    private bool _isSidebarExpanded = true;

    [ObservableProperty]
    private string _currentLocale = Messages.DefaultLocale;

    public static readonly Common.LocaleOption[] AvailableLocales =
        Common.LocaleOption.CreateChoices();

    partial void OnCurrentLocaleChanged(string value)
    {
        if (string.IsNullOrWhiteSpace(value)) return;
        if (!string.Equals(LocalizationManager.Instance.CurrentLocale, value, StringComparison.Ordinal))
        {
            LocalizationManager.Instance.CurrentLocale = value;
        }
        DesktopService.SetUiLocale(value);
    }

    [ObservableProperty]
    private bool _isAdmin = false;

    [RelayCommand]
    public void SelectLocale(string locale)
    {
        CurrentLocale = locale;
    }

    [ObservableProperty]
    private ViewModelBase _currentPageViewModel;

    private readonly DesktopPages _pages;

    public MainWindowViewModel()
    {
        CurrentLocale = LocalizationManager.Instance.CurrentLocale;
        Messages.CurrentLocaleChanged += () =>
        {
            var next = LocalizationManager.Instance.CurrentLocale;
            if (!string.Equals(CurrentLocale, next, StringComparison.Ordinal))
            {
                CurrentLocale = next;
            }
        };

        _pages = DesktopPages.Create();
        _currentPageViewModel = _pages.Home;

        Navigation.Navigated += OnNavigated;

        AdminApiClient.Instance.SessionUpdated += session =>
            Avalonia.Threading.Dispatcher.UIThread.Post(() => SetAdminAccess(session?.IsAdmin == true));

        NativeClient.StatusUpdated += status =>
        {
            if (!status.Running)
                Avalonia.Threading.Dispatcher.UIThread.Post(() => SetAdminAccess(false));
        };
    }

    private void SetAdminAccess(bool isAdmin)
    {
        IsAdmin = isAdmin;
        if (!IsAdmin && Navigation.CurrentRoute.StartsWith(DesktopRoutes.AdminPrefix))
            Navigation.NavigateTo(DesktopRoutes.ClientOverview);
    }

    private void OnNavigated(string route)
    {
        (CurrentPageViewModel as INavigationAware)?.OnNavigatedFrom();

        var newVm = _pages.Resolve(route);

        CurrentPageViewModel = newVm;
        (newVm as INavigationAware)?.OnNavigatedTo();
    }

    [RelayCommand]
    public void Navigate(string route)
    {
        Navigation.NavigateTo(route);
    }

    [RelayCommand]
    public void ToggleSidebar()
    {
        IsSidebarExpanded = !IsSidebarExpanded;
    }

    [RelayCommand]
    public void SwitchLanguage(string locale)
    {
        CurrentLocale = locale;
        LocalizationManager.Instance.CurrentLocale = locale;
    }

    [RelayCommand]
    public void MinimizeWindow(Window window)
    {
        if (window != null)
        {
            window.WindowState = WindowState.Minimized;
        }
    }

    [RelayCommand]
    public void ToggleMaximize(Window window)
    {
        if (window != null)
        {
            window.WindowState = window.WindowState == WindowState.Maximized ? WindowState.Normal : WindowState.Maximized;
        }
    }

    [RelayCommand]
    public void CloseToTray(Window window)
    {
        if (window != null)
        {
            window.Hide();
        }
    }
}
