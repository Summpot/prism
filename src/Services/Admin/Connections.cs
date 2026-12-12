using System.Text.Json.Serialization;
using Prism.Native;

namespace Prism.Services;

public class AdminConnectionRecord
{
    [JsonPropertyName("id")] public string Id { get; set; } = "";
    [JsonPropertyName("client")] public string Client { get; set; } = "";
    [JsonPropertyName("host")] public string Host { get; set; } = "";
    [JsonPropertyName("upstream")] public string Upstream { get; set; } = "";
    [JsonPropertyName("started_at_unix_ms")] public long StartedAtUnixMs { get; set; }
    [JsonPropertyName("raw_bytes")] public ulong RawBytes { get; set; }
    [JsonPropertyName("wire_bytes")] public ulong WireBytes { get; set; }
    [JsonPropertyName("uplink_raw_bytes")] public ulong UplinkRawBytes { get; set; }
    [JsonPropertyName("uplink_wire_bytes")] public ulong UplinkWireBytes { get; set; }
    [JsonPropertyName("downlink_raw_bytes")] public ulong DownlinkRawBytes { get; set; }
    [JsonPropertyName("downlink_wire_bytes")] public ulong DownlinkWireBytes { get; set; }
}

public class AdminRegisteredService
{
    [JsonPropertyName("name")] public string Name { get; set; } = "";
    [JsonPropertyName("proto")] public string Proto { get; set; } = "TCP";
    [JsonPropertyName("local_addr")] public string LocalAddr { get; set; } = "";
    [JsonPropertyName("remote_addr")] public string RemoteAddr { get; set; } = "";
    [JsonPropertyName("masquerade_host")] public string MasqueradeHost { get; set; } = "";
    [JsonPropertyName("route_only")] public bool RouteOnly { get; set; }
}

public class AdminServiceSnapshot
{
    [JsonPropertyName("service")] public AdminRegisteredService Service { get; set; } = new();
    [JsonPropertyName("client_id")] public string ClientId { get; set; } = "";
    [JsonPropertyName("remote")] public string Remote { get; set; } = "";
    [JsonPropertyName("primary")] public bool Primary { get; set; }
}

public partial class AdminApiClient
{
    public async Task<List<AdminConnectionRecord>> GetConnectionsAsync()
    {
        return await InvokeControlRpcAsync("connections", null, AdminJsonContext.Default.ListAdminConnectionRecord);
    }

    public async Task<List<AdminServiceSnapshot>> GetTunnelServicesAsync()
    {
        return await InvokeControlRpcAsync("tunnel_services", null, AdminJsonContext.Default.ListAdminServiceSnapshot);
    }

    public async Task CloseConnectionAsync(string id)
    {
        string? token = null;
        try
        {
            var cfg = _client.GetConfig();
            token = cfg?.ActiveConfig?.AuthToken;
        }
        catch { }

        var rpcReq = new AdminRpcRequest(
            Method: "connections.close",
            Params: new Dictionary<string, string> { ["id"] = id },
            Token: string.IsNullOrWhiteSpace(token) ? null : token.Trim()
        );
        var resp = await _client.ControlRpcAsync(rpcReq);
        if (!resp.Ok)
        {
            throw new Exception(string.IsNullOrWhiteSpace(resp.Message)
                ? Prism.I18n.Messages.CloseConnectionFailed()
                : resp.Message);
        }
    }
}
