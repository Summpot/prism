using Prism.Native;

namespace Prism.Services;

internal interface IMiddlewareStore
{
    List<MiddlewareItem> ListMiddlewares();
    MiddlewareItem UpdateMiddlewareConfig(string name, Dictionary<string, string> config);
    MiddlewareItem ResetMiddlewareConfig(string name);
}

public partial class NativeClientService : IMiddlewareStore
{
    public List<MiddlewareItem> ListMiddlewares() =>
        PrismNativeMethods.ClientListMiddlewares();

    public MiddlewareItem UpdateMiddlewareConfig(string name, Dictionary<string, string> config) =>
        PrismNativeMethods.ClientUpdateMiddlewareConfig(name, config);

    public MiddlewareItem ResetMiddlewareConfig(string name) =>
        PrismNativeMethods.ClientResetMiddlewareConfig(name);
}
