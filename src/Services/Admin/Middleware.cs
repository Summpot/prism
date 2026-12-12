using System.Text.Json;
using System.Text.Json.Serialization;

namespace Prism.Services;

public class AdminMiddlewareConfigField
{
    [JsonPropertyName("key")] public string Key { get; set; } = "";
    [JsonPropertyName("label")] public string Label { get; set; } = "";
    [JsonPropertyName("field_type")] public string FieldType { get; set; } = "string";
    [JsonPropertyName("default_value")] public object? DefaultValue { get; set; }
    [JsonPropertyName("description")] public string Description { get; set; } = "";
}

public class AdminMiddlewareConfigSchema
{
    [JsonPropertyName("name")] public string Name { get; set; } = "";
    [JsonPropertyName("fields")] public List<AdminMiddlewareConfigField> Fields { get; set; } = new();
}

public class AdminMiddlewareItem
{
    [JsonPropertyName("name")] public string Name { get; set; } = "";
    [JsonPropertyName("schema")] public AdminMiddlewareConfigSchema? Schema { get; set; }
    [JsonPropertyName("effective_config")] public Dictionary<string, object> EffectiveConfig { get; set; } = new();
}

public class AdminUpdateMiddlewareResponse
{
    [JsonPropertyName("status")] public string Status { get; set; } = "";
    [JsonPropertyName("name")] public string Name { get; set; } = "";
    [JsonPropertyName("config")] public Dictionary<string, object> Config { get; set; } = new();
}

public class AdminResetMiddlewareResponse
{
    [JsonPropertyName("status")] public string Status { get; set; } = "";
    [JsonPropertyName("name")] public string Name { get; set; } = "";
    [JsonPropertyName("reset")] public bool Reset { get; set; }
}

public partial class AdminApiClient
{
    public async Task<List<AdminMiddlewareItem>> GetMiddlewaresAsync()
    {
        return await InvokeControlRpcAsync("middlewares.list", null, AdminJsonContext.Default.ListAdminMiddlewareItem);
    }

    public async Task<AdminMiddlewareConfigSchema> GetMiddlewareSchemaAsync(string name)
    {
        return await InvokeControlRpcAsync("middlewares.schema", new Dictionary<string, string> { ["name"] = name }, AdminJsonContext.Default.AdminMiddlewareConfigSchema);
    }

    public async Task<AdminUpdateMiddlewareResponse> UpdateMiddlewareConfigAsync(string name, Dictionary<string, string> config)
    {
        var parameters = new Dictionary<string, string>
        {
            ["name"] = name,
            ["config"] = JsonSerializer.Serialize(config, AdminJsonContext.Default.DictionaryStringString)
        };
        return await InvokeControlRpcAsync("middlewares.config.put", parameters, AdminJsonContext.Default.AdminUpdateMiddlewareResponse);
    }

    public async Task<AdminResetMiddlewareResponse> ResetMiddlewareConfigAsync(string name)
    {
        return await InvokeControlRpcAsync("middlewares.config.reset", new Dictionary<string, string> { ["name"] = name }, AdminJsonContext.Default.AdminResetMiddlewareResponse);
    }
}
