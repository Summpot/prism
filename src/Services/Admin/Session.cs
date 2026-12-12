using System.Text.Json.Serialization;

namespace Prism.Services;

public class OAuthExchangeRequest
{
    [JsonPropertyName("code")] public string Code { get; set; } = "";
    [JsonPropertyName("state")] public string? State { get; set; }
}

public class AdminSessionResponse
{
    [JsonPropertyName("authenticated")] public bool Authenticated { get; set; }
    [JsonPropertyName("user_id")] public string? UserId { get; set; }
    [JsonPropertyName("username")] public string? Username { get; set; }
    [JsonPropertyName("display_name")] public string? DisplayName { get; set; }
    [JsonPropertyName("avatar_url")] public string? AvatarUrl { get; set; }
    [JsonPropertyName("role")] public string? Role { get; set; }
    [JsonPropertyName("service_rules")] public List<string>? ServiceRules { get; set; }
    [JsonPropertyName("is_admin")] public bool IsAdmin { get; set; }
}

public class AdminAuthProvidersResponse
{
    [JsonPropertyName("github_enabled")] public bool GithubEnabled { get; set; }
    [JsonPropertyName("github_client_id")] public string? GithubClientId { get; set; }
    [JsonPropertyName("mode")] public string Mode { get; set; } = "token";
    [JsonPropertyName("providers")] public List<string> Providers { get; set; } = new();
}

public class AdminGitHubLoginUrlResponse
{
    [JsonPropertyName("url")] public string Url { get; set; } = "";
    [JsonPropertyName("state")] public string? State { get; set; }
}

public class AdminGitHubExchangeResponse
{
    [JsonPropertyName("token")] public string Token { get; set; } = "";
    [JsonPropertyName("token_id")] public string TokenId { get; set; } = "";
    [JsonPropertyName("user")] public AdminUserRecord? User { get; set; }
    [JsonPropertyName("expires_at_unix_ms")] public long? ExpiresAtUnixMs { get; set; }
}

public partial class AdminApiClient
{
    private readonly object _sessionSync = new();
    private long _sessionRequest;
    private long _sessionContext;
    private volatile AdminSessionResponse? _currentSession;

    public AdminSessionResponse? CurrentSession
    {
        get => _currentSession;
        private set => _currentSession = value;
    }

    public event Action<AdminSessionResponse?>? SessionUpdated;

    public void ClearSession() => PublishSession(null);

    // Switching profile or connection invalidates reads and delayed work.
    // ClearSession also removes the published snapshot.
    internal long SessionContext
    {
        get { lock (_sessionSync) return _sessionContext; }
    }

    internal long ChangeSessionContext()
    {
        lock (_sessionSync) return AdvanceContextLocked();
    }

    private long AdvanceContextLocked()
    {
        ++_sessionRequest;
        return ++_sessionContext;
    }

    private long BeginSessionRequest()
    {
        lock (_sessionSync) return ++_sessionRequest;
    }

    // Callers still receive their own RPC result. A deferred UI update must
    // check that it is the snapshot which was actually published.
    internal bool IsCurrentSession(AdminSessionResponse? session) => ReferenceEquals(CurrentSession, session);

    private bool IsCurrentRequest(long request)
    {
        lock (_sessionSync) return request == _sessionRequest;
    }

    private void PublishSession(AdminSessionResponse? session, long? request = null)
    {
        lock (_sessionSync)
        {
            if (request == null) AdvanceContextLocked();
            else if (request != _sessionRequest) return;
            CurrentSession = session;
        }
        SessionUpdated?.Invoke(session);
    }

    public Task<AdminSessionResponse> AuthenticateAsync(string token) => AuthenticateAsync(token, null);

    private async Task<AdminSessionResponse> AuthenticateAsync(string token, long? request)
    {
        if (string.IsNullOrWhiteSpace(token) || token.Trim().StartsWith("***"))
        {
            throw new ArgumentException("Invalid token", nameof(token));
        }
        request ??= BeginSessionRequest();
        var parameters = new Dictionary<string, string>
        {
            ["token"] = token.Trim()
        };
        var session = await InvokeControlRpcAsync("authenticate", parameters, AdminJsonContext.Default.AdminSessionResponse);
        PublishSession(session, request);
        return session;
    }

    public async Task<AdminSessionResponse> GetSessionAsync()
    {
        var request = BeginSessionRequest();
        try
        {
            var session = await InvokeControlRpcAsync("auth.session", null, AdminJsonContext.Default.AdminSessionResponse);
            if (!session.Authenticated && SessionToken() is { } token && IsCurrentRequest(request))
            {
                try
                {
                    var authed = await AuthenticateAsync(token, request);
                    if (authed.Authenticated) return authed;
                }
                catch { }
            }
            PublishSession(session, request);
            return session;
        }
        catch
        {
            PublishSession(null, request);
            throw;
        }
    }

    public async Task<AdminAuthProvidersResponse> GetAuthProvidersAsync()
    {
        return await InvokeControlRpcAsync("auth.providers", null, AdminJsonContext.Default.AdminAuthProvidersResponse);
    }

    public async Task<AdminGitHubLoginUrlResponse> GetGitHubLoginUrlAsync(string? state = null)
    {
        var parameters = !string.IsNullOrWhiteSpace(state) ? new Dictionary<string, string> { ["state"] = state } : null;
        return await InvokeControlRpcAsync("auth.github.login", parameters, AdminJsonContext.Default.AdminGitHubLoginUrlResponse);
    }

    public async Task<AdminGitHubExchangeResponse> ExchangeGitHubCodeAsync(string code, string? deviceId = null)
    {
        var parameters = new Dictionary<string, string> { ["code"] = code };
        if (!string.IsNullOrWhiteSpace(deviceId))
        {
            parameters["device_id"] = deviceId;
        }
        return await InvokeControlRpcAsync("auth.github.exchange", parameters, AdminJsonContext.Default.AdminGitHubExchangeResponse);
    }
}
