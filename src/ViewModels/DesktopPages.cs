using Prism.Services;

namespace Prism.ViewModels;

/// <summary>One eagerly constructed instance per page. Aliases preserve the incoming route.</summary>
internal sealed class DesktopPages(IReadOnlyDictionary<string, ViewModelBase> pages)
{
    internal static DesktopPages Create() => new(new Dictionary<string, ViewModelBase>(StringComparer.Ordinal)
    {
        [NavigationService.HomeRoute] = new ClientOverviewViewModel(),
        ["client.traffic"] = new ClientTrafficViewModel(),
        ["client.logs"] = new ClientLogsViewModel(),
        ["client.profiles"] = new ClientProfilesViewModel(),
        ["client.middleware"] = new ClientMiddlewareViewModel(),
        ["client.optimizer"] = new ClientOptimizerViewModel(),
        ["settings"] = new SettingsViewModel(),
        ["admin.overview"] = new AdminOverviewViewModel(),
        ["admin.connections"] = new AdminConnectionsViewModel(),
        ["admin.services"] = new AdminTunnelServicesViewModel(),
        ["admin.traffic"] = new AdminTrafficViewModel(),
        ["admin.connectors"] = new AdminConnectorsViewModel(),
        ["admin.middleware"] = new AdminMiddlewareViewModel(),
        ["admin.runtime"] = new AdminRuntimeViewModel(),
        ["admin.users"] = new AdminUsersViewModel(),
    });

    internal ViewModelBase Home => pages[NavigationService.HomeRoute];

    internal ViewModelBase Resolve(string? route)
    {
        var key = route switch
        {
            "client.middlewares" => "client.middleware",
            "client.settings" => "settings",
            _ => route
        };
        return key != null && pages.TryGetValue(key, out var page) ? page : Home;
    }
}
