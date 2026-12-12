using Prism.Services;

namespace Prism.ViewModels;

/// <summary>Admin-only pages also reject an authenticated non-admin session locally.</summary>
public abstract partial class AdminPageViewModelBase : AdminRefreshViewModel
{
    protected readonly AdminApiClient Api;
    protected readonly NativeClientService Client = NativeClientService.Instance;

    protected AdminPageViewModelBase() => Api = Management;

    protected override bool RefreshOnNavigation => true;
    protected override bool CanPoll => IsReady;
    protected override string FormatLoadError(Exception error) => error.Message;

    protected override AdminReadyState CheckReadiness()
    {
        if (!IsConnected) return AdminReadyState.Disconnected;
        return Api.CurrentSession is { Authenticated: true, IsAdmin: false }
            ? AdminReadyState.AccessDenied
            : AdminReadyState.Ready;
    }
}
