using System.Text.Json;
using System.Text.Json.Serialization;

namespace Prism.Services;

public class AdminUserRecord
{
    [JsonPropertyName("id")] public string Id { get; set; } = "";
    [JsonPropertyName("username")] public string Username { get; set; } = "";
    [JsonPropertyName("display_name")] public string? DisplayName { get; set; }
    [JsonPropertyName("avatar_url")] public string? AvatarUrl { get; set; }
    [JsonPropertyName("role")] public string Role { get; set; } = "member";
    [JsonPropertyName("service_rules")] public List<string> ServiceRules { get; set; } = new();
    [JsonPropertyName("created_at_unix_ms")] public long CreatedAtUnixMs { get; set; }
    [JsonPropertyName("last_login_unix_ms")] public long LastLoginUnixMs { get; set; }
}

public class AdminTokenRecord
{
    [JsonPropertyName("id")] public string Id { get; set; } = "";
    [JsonPropertyName("user_id")] public string UserId { get; set; } = "";
    [JsonPropertyName("token_type")] public string TokenType { get; set; } = "client";
    [JsonPropertyName("name")] public string Name { get; set; } = "";
    [JsonPropertyName("device_id")] public string? DeviceId { get; set; }
    [JsonPropertyName("service_rules")] public List<string>? ServiceRules { get; set; }
    [JsonPropertyName("created_at_unix_ms")] public long CreatedAtUnixMs { get; set; }
    [JsonPropertyName("expires_at_unix_ms")] public long? ExpiresAtUnixMs { get; set; }
    [JsonPropertyName("last_used_unix_ms")] public long LastUsedUnixMs { get; set; }
}

public class AdminCreateTokenResponse
{
    [JsonPropertyName("raw_token")] public string RawToken { get; set; } = "";
    [JsonPropertyName("token")] public AdminTokenRecord Token { get; set; } = new();
}

public class AdminRevokeTokenResponse
{
    [JsonPropertyName("revoked")] public bool Revoked { get; set; }
}

public partial class AdminApiClient
{
    public async Task<List<AdminUserRecord>> GetUsersAsync()
    {
        return await InvokeControlRpcAsync("auth.users", null, AdminJsonContext.Default.ListAdminUserRecord);
    }

    public async Task<List<AdminTokenRecord>> GetTokensAsync()
    {
        return await InvokeControlRpcAsync("auth.tokens.list", null, AdminJsonContext.Default.ListAdminTokenRecord);
    }

    public async Task<AdminCreateTokenResponse> CreateTokenAsync(string name, string userId, string? tokenType = null, int? expiresInDays = null)
    {
        var parameters = new Dictionary<string, string>
        {
            ["name"] = name,
            ["user_id"] = userId,
            ["token_type"] = string.IsNullOrWhiteSpace(tokenType) ? "client" : tokenType.Trim().ToLowerInvariant()
        };
        if (expiresInDays.HasValue && expiresInDays.Value > 0)
        {
            parameters["expires_in_days"] = expiresInDays.Value.ToString();
        }
        return await InvokeControlRpcAsync("auth.tokens.create", parameters, AdminJsonContext.Default.AdminCreateTokenResponse);
    }

    public async Task<AdminRevokeTokenResponse> RevokeTokenAsync(string tokenId)
    {
        var parameters = new Dictionary<string, string>
        {
            ["token_id"] = tokenId
        };
        return await InvokeControlRpcAsync("auth.tokens.revoke", parameters, AdminJsonContext.Default.AdminRevokeTokenResponse);
    }

    public async Task PutUserAsync(string userId, string role, List<string>? serviceRules = null)
    {
        var parameters = new Dictionary<string, string>
        {
            ["user_id"] = userId,
            ["role"] = role
        };
        if (serviceRules != null && serviceRules.Count > 0)
        {
            parameters["service_rules"] = JsonSerializer.Serialize(serviceRules, AdminJsonContext.Default.ListString);
        }
        await InvokeControlRpcAsync<object>("auth.user.put", parameters, AdminJsonContext.Default.Object);
    }
}
