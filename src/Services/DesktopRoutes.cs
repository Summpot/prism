namespace Prism.Services;

/// <summary>Stable IDs shared by AXAML, page lookup and navigation commands.</summary>
internal static class DesktopRoutes
{
    public const string ClientOverview = "client.overview";
    public const string ClientTraffic = "client.traffic";
    public const string ClientLogs = "client.logs";
    public const string ClientProfiles = "client.profiles";
    public const string ClientMiddleware = "client.middleware";
    public const string ClientOptimizer = "client.optimizer";

    internal const string AdminPrefix = "admin.";
    public const string AdminOverview = AdminPrefix + "overview";
    public const string AdminConnections = AdminPrefix + "connections";
    public const string AdminServices = AdminPrefix + "services";
    public const string AdminTraffic = AdminPrefix + "traffic";
    public const string AdminConnectors = AdminPrefix + "connectors";
    public const string AdminMiddleware = AdminPrefix + "middleware";
    public const string AdminRuntime = AdminPrefix + "runtime";
    public const string AdminUsers = AdminPrefix + "users";

    public const string Settings = "settings";
}
