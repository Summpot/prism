using Prism.Native;

namespace Prism.Services;

internal interface IClientConfigStore
{
    ClientConfigResponse GetConfig();
    void SaveConfig(SaveConfigRequest request);
}
