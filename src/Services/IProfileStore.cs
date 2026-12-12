using Prism.Native;

namespace Prism.Services;

internal interface IProfileStore
{
    (List<ClientProfile> Profiles, string? ActiveId, bool AutoConnect) LoadProfiles();
    void SaveProfiles(List<ClientProfile> profiles);
    void SaveConfig(SaveConfigRequest request);
}
