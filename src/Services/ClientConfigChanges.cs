using Prism.Native;

namespace Prism.Services;

internal static class ClientConfigChanges
{
    // UniFFI emits a positional record. Null means "leave this field alone".
    public static ClientConfigPatch Empty { get; } = new(
        ProfileName: null,
        ServerAddr: null,
        Transport: null,
        AuthToken: null,
        ListenAddr: null,
        FakeLanBroadcast: null,
        AutoConnectPanel: null,
        AutoConnect: null,
        ManagementUrl: null,
        TokenId: null,
        TokenType: null,
        UserId: null,
        Username: null,
        ExpiresAt: null,
        AutoCheckUpdate: null,
        UpdateChannel: null,
        Autostart: null,
        SilentAutostart: null,
        OptimizerEnabled: null,
        OptimizerZstdLevel: null,
        OptimizerAdaptiveFlush: null,
        OptimizerFlushIntervalMs: null,
        OptimizerBufferThreshold: null);

    public static SaveConfigRequest SelectProfile(ClientProfile profile, bool? autoConnect = null) =>
        new(profile.Id, Empty with
        {
            ProfileName = profile.Name,
            ServerAddr = profile.ServerAddr,
            Transport = profile.Transport,
            AuthToken = profile.AuthToken,
            ListenAddr = profile.ListenAddr,
            FakeLanBroadcast = profile.FakeLanBroadcast,
            AutoConnect = autoConnect
        });
}
