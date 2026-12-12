using Prism.Native;
using Prism.Services;

namespace Prism.Tests;

internal sealed class RecordingConfigStore : IClientConfigStore
{
    public ClientConfigState State { get; set; } = new(
        ProfileName: "First", ServerAddr: "server.test:7000", Transport: "auto",
        AuthToken: "", ListenAddr: ":12000", FakeLanBroadcast: true,
        AutoConnectPanel: true, AutoConnect: true, ManagementUrl: "",
        TokenId: "opaque", TokenType: "", UserId: "", Username: "", ExpiresAt: null,
        AutoCheckUpdate: false, UpdateChannel: "DEV", Autostart: false, SilentAutostart: true,
        OptimizerEnabled: true, OptimizerZstdLevel: 3, OptimizerAdaptiveFlush: true,
        OptimizerFlushIntervalMs: 20, OptimizerBufferThreshold: 65536);

    public int Reads { get; private set; }
    public List<SaveConfigRequest> Changes { get; } = [];

    public ClientConfigResponse GetConfig()
    {
        Reads++;
        return new("p1", State, [], new(0, 0, 0, 0, 0, null), "device-test");
    }

    public void SaveConfig(SaveConfigRequest request) => Changes.Add(request);
}
