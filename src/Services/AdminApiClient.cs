using System.Text.Json;
using Prism.Native;

namespace Prism.Services;

public partial class AdminApiClient
{
    private static readonly Lazy<AdminApiClient> _instance = new(() => new AdminApiClient());
    public static AdminApiClient Instance => _instance.Value;

    private readonly Func<string?> _readToken;
    private readonly Func<AdminRpcRequest, Task<AdminRpcResponse>> _send;

    public AdminApiClient() : this(
        () => NativeClientService.Instance.GetConfig()?.ActiveConfig?.AuthToken,
        NativeClientService.Instance.ControlRpcAsync)
    {
    }

    internal AdminApiClient(Func<string?> readToken, Func<AdminRpcRequest, Task<AdminRpcResponse>> send)
    {
        _readToken = readToken;
        _send = send;
    }

    private string? SessionToken()
    {
        var token = _readToken();
        return string.IsNullOrWhiteSpace(token) || token.StartsWith("***") ? null : token.Trim();
    }

    public async Task<T> InvokeControlRpcAsync<T>(string method, Dictionary<string, string>? parameters, System.Text.Json.Serialization.Metadata.JsonTypeInfo<T> typeInfo)
    {
        string? token;
        try { token = SessionToken(); }
        catch { token = null; }

        var resp = await _send(new AdminRpcRequest(method, parameters ?? new(), token));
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
