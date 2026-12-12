using Prism.Services;

namespace Prism.ViewModels;

/// <summary>One eagerly constructed instance per page. Aliases preserve the incoming route.</summary>
internal sealed class DesktopPages(IReadOnlyDictionary<string, ViewModelBase> pages)
{
    internal static DesktopPages Create() => new(new Dictionary<string, ViewModelBase>(StringComparer.Ordinal)
    {
        [DesktopRoutes.ClientOverview] = new ClientOverviewViewModel(),
        [DesktopRoutes.ClientTraffic] = new ClientTrafficViewModel(),
        [DesktopRoutes.ClientLogs] = new ClientLogsViewModel(),
        [DesktopRoutes.ClientProfiles] = new ClientProfilesViewModel(),
        [DesktopRoutes.ClientMiddleware] = new ClientMiddlewareViewModel(),
        [DesktopRoutes.ClientOptimizer] = new ClientOptimizerViewModel(),
        [DesktopRoutes.Settings] = new SettingsViewModel(),
        [DesktopRoutes.AdminOverview] = new AdminOverviewViewModel(),
        [DesktopRoutes.AdminConnections] = new AdminConnectionsViewModel(),
        [DesktopRoutes.AdminServices] = new AdminTunnelServicesViewModel(),
        [DesktopRoutes.AdminTraffic] = new AdminTrafficViewModel(),
        [DesktopRoutes.AdminConnectors] = new AdminConnectorsViewModel(),
        [DesktopRoutes.AdminMiddleware] = new AdminMiddlewareViewModel(),
        [DesktopRoutes.AdminRuntime] = new AdminRuntimeViewModel(),
        [DesktopRoutes.AdminUsers] = new AdminUsersViewModel(),
    });

    internal ViewModelBase Home => pages[DesktopRoutes.ClientOverview];

    internal ViewModelBase Resolve(string? route)
    {
        var key = route switch
        {
            "client.middlewares" => DesktopRoutes.ClientMiddleware,
            "client.settings" => DesktopRoutes.Settings,
            _ => route
        };
        return key != null && pages.TryGetValue(key, out var page) ? page : Home;
    }
}
