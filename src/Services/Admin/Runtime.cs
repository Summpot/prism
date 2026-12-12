using System.Text.Json.Serialization;

namespace Prism.Services;

public class AdminHealthResponse
{
    [JsonPropertyName("ok")] public bool Ok { get; set; }
}

public class AdminConfigPathResponse
{
    [JsonPropertyName("path")] public string Path { get; set; } = "";
}

public class AdminReloadResponse
{
    [JsonPropertyName("seq")] public long Seq { get; set; }
}

public partial class AdminApiClient
{
    public async Task<AdminHealthResponse> GetHealthAsync()
    {
        return await InvokeControlRpcAsync("health", null, AdminJsonContext.Default.AdminHealthResponse);
    }

    public async Task<AdminConfigPathResponse> GetConfigPathAsync()
    {
        return await InvokeControlRpcAsync("config_path", null, AdminJsonContext.Default.AdminConfigPathResponse);
    }

    public async Task<AdminReloadResponse> TriggerReloadAsync()
    {
        return await InvokeControlRpcAsync("reload", null, AdminJsonContext.Default.AdminReloadResponse);
    }
}
