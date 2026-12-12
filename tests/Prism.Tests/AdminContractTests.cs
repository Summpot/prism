using System.Text.Json;
using Prism.Services;
using Xunit;

namespace Prism.Tests;

[Trait("Category", "Contract")]
public class AdminContractTests
{
    [Fact]
    public void SessionUsesTheRustControlResponseShape()
    {
        var json = File.ReadAllText(Path.Combine(AppContext.BaseDirectory, "contracts", "auth_session.json"));
        var session = JsonSerializer.Deserialize(json, AdminJsonContext.Default.AdminSessionResponse);
        Assert.NotNull(session);
        Assert.True(session.Authenticated);
        Assert.True(session.IsAdmin);
        Assert.Equal("u17", session.UserId);
        Assert.Equal("test-user", session.Username);
        Assert.Equal("Test User", session.DisplayName);
        Assert.Null(session.AvatarUrl);
        Assert.Equal("admin", session.Role);
        Assert.Equal(["sandbox-*"], session.ServiceRules);
    }
}
