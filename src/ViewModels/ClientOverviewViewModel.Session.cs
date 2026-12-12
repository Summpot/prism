using System;
using System.Threading.Tasks;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using Prism.Common;
using Prism.I18n;
using Prism.Native;
using Prism.Services;

namespace Prism.ViewModels;

public partial class ClientOverviewViewModel
{
    private readonly SessionRefreshSchedule _sessionRefresh = new();
    private static readonly System.Net.Http.HttpClient _httpClient = new();

    [ObservableProperty]
    private bool _isSessionAuthenticated;

    [ObservableProperty]
    private string _sessionUsername = "";

    [ObservableProperty]
    private bool _sessionIsAdmin;

    [ObservableProperty]
    private string _sessionRole = "";

    [ObservableProperty]
    private string? _sessionAvatarUrl;

    [ObservableProperty]
    private Avalonia.Media.Imaging.Bitmap? _userAvatarBitmap;

    private long _avatarRequest;

    private async Task LoadAvatarBitmapAsync(string url)
    {
        var request = ++_avatarRequest;
        bool IsCurrent() => request == _avatarRequest && SessionAvatarUrl == url;
        try
        {
            var bytes = await _httpClient.GetByteArrayAsync(url);
            if (!IsCurrent()) return;
            using var ms = new System.IO.MemoryStream(bytes);
            UserAvatarBitmap = new Avalonia.Media.Imaging.Bitmap(ms);
        }
        catch
        {
            if (IsCurrent()) UserAvatarBitmap = null;
        }
    }

    [ObservableProperty]
    private bool _showLoggedInCard;

    [ObservableProperty]
    private bool _showConnectAndLoginHero = true;

    [ObservableProperty]
    private bool _showLoginMethods = true;

    [ObservableProperty]
    private bool _loginRequired;

    [ObservableProperty]
    private bool _showGitHubLogin;

    [ObservableProperty]
    private bool _showAnonymousLogin;

    [ObservableProperty]
    private string _loginMethodsBadgeText = "";

    [ObservableProperty]
    private string? _providersError;

    [ObservableProperty]
    private bool _bypassLogin;

    [RelayCommand]
    public void DismissLoginMethods()
    {
        BypassLogin = true;
        UpdateComputedProperties();
    }

    [ObservableProperty]
    private bool _isGithubAuthAvailable;

    [ObservableProperty]
    private bool _showOAuthExchanging;

    partial void OnShowOAuthExchangingChanged(bool value) => UpdateComputedProperties();

    [ObservableProperty]
    private bool _showOAuthWaiting;

    partial void OnShowOAuthWaitingChanged(bool value) => UpdateComputedProperties();

    [ObservableProperty]
    private string _manualCallbackInput = "";

    private void OnDeepLinkReceived(string link)
    {
        Avalonia.Threading.Dispatcher.UIThread.Post(async () =>
        {
            await HandleDeepLinkAsync(link);
        });
    }

    public async Task HandleDeepLinkAsync(string link)
    {
        if (string.IsNullOrWhiteSpace(link)) return;

        var result = PrismLinkService.ParseDeepLink(link);
        if (result.Kind == "auth" && !string.IsNullOrWhiteSpace(result.Token))
        {
            if (IsSessionAuthenticated)
            {
                ErrorMessage = Messages.ClientOauthUnsolicited();
                return;
            }
            try
            {
                var patch = ClientConfigChanges.Empty with
                {
                    AuthToken = result.Token,
                    Username = result.Username
                };
                _config.SaveConfig(new SaveConfigRequest(null, patch));
            }
            catch { }

            IsSessionAuthenticated = true;
            SessionUsername = NameOrFallback(result.Username);
            SessionIsAdmin = SessionIsAdmin || string.Equals(result.Role, "admin", StringComparison.OrdinalIgnoreCase);
            CancelOAuth();
            UpdateComputedProperties();
            await ReconnectTunnelWithTokenAsync(result.Token);
        }
        else if (result.Kind == "auth-code" && !string.IsNullOrWhiteSpace(result.Code))
        {
            await ExchangeAuthCodeAsync(result.Code, result.State);
        }
        else if (result.Kind == "profile" && result.Profile != null)
        {
            RemoteLinkInput = result.Profile.ServerAddr;
            SelectedProtocol = string.IsNullOrWhiteSpace(result.Profile.Transport) || result.Profile.Transport == "auto"
                ? "auto://"
                : result.Profile.Transport + "://";
            await ConnectFromLinkAsync();
        }
        else
        {
            var trimmed = link.Trim();
            if (trimmed.Length is >= 16 and <= 64 && trimmed.All(char.IsLetterOrDigit))
            {
                await ExchangeAuthCodeAsync(trimmed, DesktopService.PendingOAuthState);
            }
        }
    }

    [RelayCommand]
    public async Task StartGitHubLoginAsync()
    {
        try
        {
            ErrorMessage = null;
            string state = Guid.NewGuid().ToString("N");
            DesktopService.PendingOAuthState = state;
            string? targetUrl = null;

            // Request login URL via in-band control RPC
            if (IsConnected)
            {
                try
                {
                    var resp = await _admin.GetGitHubLoginUrlAsync(state);
                    if (!string.IsNullOrWhiteSpace(resp.Url))
                    {
                        targetUrl = resp.Url;
                    }
                }
                catch (Exception ex)
                {
                    ErrorMessage = string.IsNullOrWhiteSpace(ex.Message)
                        ? Messages.ClientProbeFailed()
                        : ex.Message;
                    return;
                }
            }

            if (string.IsNullOrWhiteSpace(targetUrl))
            {
                ErrorMessage = Messages.ClientProbeFailed();
                return;
            }

            System.Diagnostics.Process.Start(new System.Diagnostics.ProcessStartInfo
            {
                FileName = targetUrl,
                UseShellExecute = true
            });

            ShowOAuthWaiting = true;
        }
        catch (Exception ex)
        {
            ErrorMessage = Messages.AdminLoadFailed(ex.Message);
        }
    }

    [RelayCommand]
    public async Task VerifyManualCallbackAsync()
    {
        if (string.IsNullOrWhiteSpace(ManualCallbackInput)) return;

        try
        {
            ErrorMessage = null;
            ShowOAuthExchanging = true;
            await HandleDeepLinkAsync(ManualCallbackInput.Trim());
        }
        catch (Exception ex)
        {
            ErrorMessage = $"Verification failed: {ex.Message}";
        }
        finally
        {
            ShowOAuthExchanging = false;
        }
    }

    [RelayCommand]
    public void CancelOAuth()
    {
        ShowOAuthWaiting = false;
        ShowOAuthExchanging = false;
        ManualCallbackInput = "";
    }

    private async Task ExchangeAuthCodeAsync(string code, string? state)
    {
        if (!string.IsNullOrWhiteSpace(DesktopService.PendingOAuthState) &&
            !string.Equals(DesktopService.PendingOAuthState, state, StringComparison.Ordinal))
        {
            ErrorMessage = Messages.ClientOauthStateMismatch();
            return;
        }
        ShowOAuthExchanging = true;
        try
        {
            var cfg = _config.GetConfig();
            string? deviceId = cfg?.DeviceId;

            string token = "";
            string username = "GitHub User";
            string? avatarUrl = null;
            bool isAdmin = false;
            string? role = null;
            string? tokenId = null;
            string? userId = null;
            ulong? expiresAt = null;

            // Exchange on the current control channel before restarting the tunnel.
            if (IsConnected)
            {
                try
                {
                    var exchangeResp = await _admin.ExchangeGitHubCodeAsync(code, deviceId);
                    token = exchangeResp.Token;
                    tokenId = exchangeResp.TokenId;
                    if (exchangeResp.ExpiresAtUnixMs is long expiresMs && expiresMs > 0)
                    {
                        expiresAt = (ulong)expiresMs;
                    }
                    if (exchangeResp.User != null)
                    {
                        username = !string.IsNullOrWhiteSpace(exchangeResp.User.DisplayName) ? exchangeResp.User.DisplayName : exchangeResp.User.Username;
                        avatarUrl = exchangeResp.User.AvatarUrl;
                        role = exchangeResp.User.Role;
                        userId = exchangeResp.User.Id;
                        isAdmin = string.Equals(role, "admin", StringComparison.OrdinalIgnoreCase);
                    }
                }
                catch { }
            }

            if (string.IsNullOrWhiteSpace(token))
            {
                ErrorMessage = Messages.ClientGithubExchangeFailed();
                return;
            }

            try
            {
                var patch = ClientConfigChanges.Empty with
                {
                    AuthToken = token,
                    TokenId = tokenId ?? cfg?.ActiveConfig?.TokenId,
                    UserId = string.IsNullOrWhiteSpace(userId) ? null : userId,
                    Username = username,
                    ExpiresAt = expiresAt
                };
                _config.SaveConfig(new SaveConfigRequest(null, patch));
            }
            catch { }

            IsSessionAuthenticated = true;
            SessionUsername = username;
            SessionAvatarUrl = avatarUrl;
            SessionRole = role ?? "";
            SessionIsAdmin = isAdmin;
            CancelOAuth();
            ProvidersError = null;
            UpdateComputedProperties();

            if (!string.IsNullOrWhiteSpace(avatarUrl))
            {
                _ = LoadAvatarBitmapAsync(avatarUrl);
            }

            await ReconnectTunnelWithTokenAsync(token);
        }
        catch (Exception ex)
        {
            ErrorMessage = $"OAuth exchange failed: {ex.Message}";
        }
        finally
        {
            ShowOAuthExchanging = false;
        }
    }

    private async Task ReconnectTunnelWithTokenAsync(string token)
    {
        if (string.IsNullOrWhiteSpace(token))
        {
            return;
        }

        long context;
        try
        {
            context = await DesktopConnection.ChangeAsync(_admin, () => _client.StartAsync(authToken: token));
        }
        catch (Exception ex)
        {
            ErrorMessage = ex.Message;
            return;
        }

        if (context != _admin.SessionContext) return;
        _sessionRefresh.Reset();
        for (var attempt = 0; attempt < 8; attempt++)
        {
            await Task.Delay(500);
            if (context != _admin.SessionContext) return;
            try
            {
                var session = await _admin.GetSessionAsync();
                if (context != _admin.SessionContext || !_admin.IsCurrentSession(session)) return;
                if (session.Authenticated)
                {
                    ApplyControlSession(session);
                    return;
                }
            }
            catch
            {
                // The new control channel is still opening.
            }
        }
    }

    private void ApplyControlSession(AdminSessionResponse session)
    {
        IsSessionAuthenticated = true;
        var name = session.DisplayName ?? session.Username;
        SessionUsername = NameOrFallback(name);
        SessionIsAdmin = session.IsAdmin;
        SessionRole = session.Role ?? "";
        if (!string.IsNullOrWhiteSpace(session.AvatarUrl) && session.AvatarUrl != SessionAvatarUrl)
        {
            SessionAvatarUrl = session.AvatarUrl;
            _ = LoadAvatarBitmapAsync(session.AvatarUrl);
        }
        ProvidersError = null;
        UpdateComputedProperties();
    }

    private long _latestRefresh;

    internal async Task RefreshControlSessionAsync(Task? delay = null)
    {
        var context = _admin.SessionContext;
        if (delay != null) await delay;
        if (context != _admin.SessionContext) return;

        var refresh = ++_latestRefresh;
        bool IsCurrent() => context == _admin.SessionContext && refresh == _latestRefresh;

        try
        {
            var session = await _admin.GetSessionAsync();
            if (!IsCurrent() || !_admin.IsCurrentSession(session)) return;
            if (session.Authenticated)
            {
                ApplyControlSession(session);
            }
        }
        catch
        {
            // Control RPC is only accessible once the tunnel is ready.
            if (!IsCurrent()) return;
        }

        try
        {
            var providers = await _admin.GetAuthProvidersAsync();
            if (!IsCurrent()) return;
            IsGithubAuthAvailable = providers.GithubEnabled || providers.Providers.Contains("github");
            ProvidersError = null;
        }
        catch (Exception ex)
        {
            if (!IsCurrent()) return;
            ProvidersError = string.IsNullOrWhiteSpace(ex.Message)
                ? Messages.ClientProbeFailed()
                : ex.Message;
        }
        UpdateComputedProperties();
    }

    [RelayCommand]
    public async Task SignOutAsync()
    {
        try
        {
            var patch = ClientConfigChanges.Empty with
            {
                AuthToken = "",
                Username = ""
            };
            _config.SaveConfig(new SaveConfigRequest(null, patch));
            _admin.ClearSession();
            UserAvatarBitmap = null;
            SessionAvatarUrl = null;
            IsSessionAuthenticated = false;
            SessionUsername = "";
            SessionIsAdmin = false;
            SessionRole = "";
            UpdateComputedProperties();
            if (IsRunning)
            {
                await _client.StopAsync();
            }
        }
        catch (Exception ex)
        {
            ErrorMessage = ex.Message;
        }
    }

    private string NameOrFallback(string? name) =>
        !string.IsNullOrWhiteSpace(name) ? name :
        !string.IsNullOrWhiteSpace(SessionUsername) ? SessionUsername : "User";

    private void UpdateLoginOptions()
    {
        ShowLoggedInCard = IsSessionAuthenticated;
        ShowConnectAndLoginHero = !IsSessionAuthenticated;

        LoginRequired = IsConnected && !IsSessionAuthenticated && DiscoveredServices.Count == 0;
        ShowGitHubLogin = IsGithubAuthAvailable || LoginRequired;
        ShowAnonymousLogin = !LoginRequired;
        LoginMethodsBadgeText = LoginRequired
            ? Messages.ClientWaitingForLogin()
            : Messages.ClientOptionalLogin();

        ShowLoginMethods = !ShowOAuthWaiting && !ShowOAuthExchanging && !IsSessionAuthenticated
            && (LoginRequired || (!BypassLogin && (IsGithubAuthAvailable || IsConnected || !string.IsNullOrWhiteSpace(ProvidersError))));
    }

    private void RefreshSessionIfDue(bool running)
    {
        if (_sessionRefresh.OnStatus(running, IsSessionAuthenticated, ProvidersError, DateTime.UtcNow))
        {
            _ = RefreshControlSessionAsync();
        }
    }
}

internal sealed class SessionRefreshSchedule
{
    private bool _wasRunning;
    private DateTime _lastCheck;

    internal void Reset() => _lastCheck = DateTime.MinValue;

    internal bool OnStatus(bool running, bool authenticated, string? providerError, DateTime now)
    {
        bool started = running && !_wasRunning;
        _wasRunning = running;
        if (!running) return false;

        bool retry = !authenticated && !string.IsNullOrWhiteSpace(providerError);
        if (!started && (now - _lastCheck).TotalSeconds <= (retry ? 3 : 30)) return false;

        _lastCheck = now;
        return true;
    }
}
