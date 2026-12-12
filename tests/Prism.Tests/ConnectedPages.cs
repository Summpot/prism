using Prism.Services;
using Prism.ViewModels;

namespace Prism.Tests;

// Keep the normal constructors and page logic. Supply RPC replies per test
// without opening a tunnel, starting the native runtime or setting up a tray.
internal static class ConnectedPages
{
    internal sealed class Connections(AdminApiClient api) : AdminConnectionsViewModel(api)
    {
        protected override bool IsConnected => true;
    }

    internal sealed class Services(AdminApiClient api) : AdminTunnelServicesViewModel(api)
    {
        protected override bool IsConnected => true;
    }

    internal sealed class Connectors(AdminApiClient api) : AdminConnectorsViewModel(api)
    {
        protected override bool IsConnected => true;
    }

    internal sealed class Accounts(AdminApiClient api) : AdminUsersViewModel(api)
    {
        protected override bool IsConnected => true;
    }

    internal sealed class Overview(AdminApiClient api) : AdminOverviewViewModel(api,
        new NativeClientService(() => throw new NotSupportedException(),
            _ => throw new NotSupportedException(), () => throw new NotSupportedException()))
    {
        protected override bool IsConnected => true;
    }

    internal sealed class Traffic(AdminApiClient api) : AdminTrafficViewModel(api)
    {
        protected override bool IsConnected => true;
    }

    internal sealed class Runtime(AdminApiClient api) : AdminRuntimeViewModel(api)
    {
        protected override bool IsConnected => true;
    }
}
