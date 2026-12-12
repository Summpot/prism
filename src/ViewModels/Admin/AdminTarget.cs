using Prism.I18n;
using Prism.Services;

namespace Prism.ViewModels;

// Row IDs and middleware names are local to one management connection. Keep
// only the revision, never a client, a token or another copy of the row.
internal readonly struct AdminTarget(AdminApiClient api)
{
    private readonly long? _context = api.SessionContext;

    // Existing public constructors can also supply rows without a catalog.
    internal bool IsCurrent(AdminApiClient current) => _context == null || _context == current.SessionContext;

    internal bool CanSubmit(AdminApiClient current)
    {
        if (IsCurrent(current)) return true;
        AppServices.ShowError(Messages.AdminConnectionChanged());
        return false;
    }

    // For changes whose caller only needs success or failure. Commands with
    // a return value (especially one-time credentials) handle their own reply.
    internal async Task<bool> SubmitAsync(AdminApiClient current, Func<Task> send)
    {
        var submitted = _context.HasValue ? this : new AdminTarget(current);
        if (!submitted.CanSubmit(current)) return false;
        try
        {
            await send();
            return submitted.IsCurrent(current);
        }
        catch (Exception) when (!submitted.IsCurrent(current))
        {
            return false;
        }
    }
}
