using Prism.Native;

namespace Prism.Services;

// UI entry points share the same session invalidation. Callers still decide
// which address to use, how to report errors and whether to refresh after a start.
internal static class DesktopConnection
{
    internal static Task ToggleAsync(NativeClientService client, AdminApiClient admin, bool running) =>
        ChangeAsync(admin, running ? client.StopAsync : () => client.StartAsync());

    internal static async Task<long> ChangeAsync(AdminApiClient admin, Func<Task> change)
    {
        var context = admin.ChangeSessionContext();
        await change();
        return context;
    }

    // A failed selection keeps the previous connection context and pending reads.
    internal static void SelectProfile(
        AdminApiClient admin, Action<SaveConfigRequest> save, ClientProfile profile, bool? autoConnect = null)
    {
        save(ClientConfigChanges.SelectProfile(profile, autoConnect));
        admin.ChangeSessionContext();
    }
}
