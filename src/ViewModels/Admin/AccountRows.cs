using CommunityToolkit.Mvvm.ComponentModel;
using Prism.I18n;
using Prism.Services;

namespace Prism.ViewModels;

public class UserRowItem : ObservableObject
{
    internal AdminTarget Target { get; init; }
    public string Id { get; set; } = "";
    public string Username { get; set; } = "";

    private string _role = "member";
    public string Role
    {
        get => _role;
        set => SetProperty(ref _role, value);
    }

    public string GithubId { get; set; } = "";
    public string CreatedAt { get; set; } = "";
    public List<string> ServiceRules { get; set; } = new();
}

public class TokenRowItem : ObservableObject
{
    internal AdminTarget Target { get; init; }
    public string Id { get; set; } = "";
    public string Name { get; set; } = "";
    public string TokenType { get; set; } = "client";
    public string CreatedAt { get; set; } = "";
    public string ExpiresAt { get; set; } = "";
    public string LastUsed { get; set; } = "";
}

internal static class AccountRows
{
    private static string LocalTime(long millis) =>
        DateTimeOffset.FromUnixTimeMilliseconds(millis).ToLocalTime().ToString("yyyy-MM-dd HH:mm");

    private static string Created(long millis) => millis > 0 ? LocalTime(millis) : "";

    internal static UserRowItem User(AdminUserRecord user, AdminTarget target = default) => new()
    {
        Target = target,
        Id = user.Id,
        Username = string.IsNullOrWhiteSpace(user.DisplayName)
            ? user.Username
            : $"{user.DisplayName} ({user.Username})",
        Role = user.Role.ToUpperInvariant(),
        GithubId = string.IsNullOrWhiteSpace(user.Id) ? user.Username : user.Id,
        CreatedAt = Created(user.CreatedAtUnixMs),
        ServiceRules = user.ServiceRules ?? []
    };

    internal static TokenRowItem Token(
        AdminTokenRecord token, string? requestedType = null, AdminTarget target = default) => new()
    {
        Target = target,
        Id = token.Id,
        Name = token.Name,
        TokenType = (requestedType != null && string.IsNullOrWhiteSpace(token.TokenType)
            ? requestedType
            : token.TokenType).ToUpperInvariant(),
        CreatedAt = Created(token.CreatedAtUnixMs),
        ExpiresAt = token.ExpiresAtUnixMs is { } expires ? LocalTime(expires) : Messages.CommonNever(),
        LastUsed = token.LastUsedUnixMs > 0 ? LocalTime(token.LastUsedUnixMs) : Messages.UsersNever()
    };
}
