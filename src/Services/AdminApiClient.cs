using System.Text.Json;
using Prism.Native;

namespace Prism.Services;

public partial class AdminApiClient
{
    private static readonly Lazy<AdminApiClient> _instance = new(() => new AdminApiClient());
    public static AdminApiClient Instance => _instance.Value;

    private readonly NativeClientService _client = NativeClientService.Instance;

    public async Task<T> InvokeControlRpcAsync<T>(string method, Dictionary<string, string>? parameters, System.Text.Json.Serialization.Metadata.JsonTypeInfo<T> typeInfo)
    {
        string? token = null;
        try
        {
            var cfg = _client.GetConfig();
            token = cfg?.ActiveConfig?.AuthToken;
            if (!string.IsNullOrWhiteSpace(token) && token.StartsWith("***"))
            {
                token = null;
            }
        }
        catch { }

        var rpcReq = new AdminRpcRequest(
            Method: method,
            Params: parameters ?? new Dictionary<string, string>(),
            Token: string.IsNullOrWhiteSpace(token) ? null : token.Trim()
        );

        var resp = await _client.ControlRpcAsync(rpcReq);
        if (!resp.Ok)
        {
            throw new Exception(resp.Message ?? $"$control RPC '{method}' failed with status {resp.Status}");
        }

        var result = JsonSerializer.Deserialize(resp.Body, typeInfo);
        if (result == null)
        {
            throw new Exception($"Empty or invalid response from $control RPC '{method}'.");
        }
        return result;
    }
}
