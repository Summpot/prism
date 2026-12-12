using System.Text.Json;
using Prism.Native;
using Prism.Services;
using Prism.ViewModels;
using Xunit;

namespace Prism.Tests;

public class MiddlewareEditorTests
{
    [Fact]
    public void LocalAndRemoteFieldsRoundTripToTheSameStringConfig()
    {
        var item = new MiddlewareItem("example", new MiddlewareConfigSchema([
            new("enabled", "", "bool", "true", ""),
            new("count", "", "u16", "3", "sample"),
            new("toggle", "Toggle", "boolean", "false", ""),
            new("name", "Name", "string", "base", "")
        ]), new() { ["enabled"] = "False", ["count"] = "5", ["toggle"] = "true" });
        var remote = JsonSerializer.Deserialize("""
            [{
              "name": "example",
              "schema": {"fields": [
                {"key":"enabled","field_type":"bool","default_value":true},
                {"key":"count","field_type":"u16","default_value":3,"description":"sample"},
                {"key":"toggle","field_type":"boolean","default_value":false,"label":"Toggle"},
                {"key":"name","field_type":"string","default_value":"base","label":"Name"}
              ]},
              "effective_config":{"enabled":false,"count":5,"toggle":true}
            }]
            """, AdminJsonContext.Default.ListAdminMiddlewareItem);
        Assert.NotNull(remote);

        List<MiddlewareFieldViewModel> localFields = [], remoteFields = [];
        Assert.False(MiddlewareEditor.Populate(localFields, item));
        Assert.False(MiddlewareEditor.Populate(remoteFields, Assert.Single(remote)));

        foreach (var fields in new[] { localFields, remoteFields })
        {
            Assert.Equal(["count", "toggle", "name"], fields.Select(f => f.Key));
            Assert.Equal("count", fields[0].Label);
            Assert.Equal("sample", fields[0].Description);
            Assert.True(fields[0].IsModified);
            Assert.False(fields[2].IsModified);
            Assert.IsType<NumberMiddlewareFieldViewModel>(fields[0]).Value = 6;
            Assert.IsType<BoolMiddlewareFieldViewModel>(fields[1]).Value = false;
            Assert.Equal(new Dictionary<string, string> {
                ["count"] = "6", ["toggle"] = "false", ["name"] = "base", ["enabled"] = "true"
            }, MiddlewareEditor.ToConfig(fields, true));
        }
    }

    [Fact]
    public void SwitchWorksWithoutSchemaAndDefaultsOn()
    {
        var fields = new List<MiddlewareFieldViewModel>();
        Assert.True(MiddlewareEditor.Populate(fields, new AdminMiddlewareItem()));
        Assert.False(MiddlewareEditor.Populate(fields,
            new MiddlewareItem("example", null, new() { ["enabled"] = "false" })));
        Assert.Empty(fields);
        Assert.Equal("false", MiddlewareEditor.ToConfig(fields, false)["enabled"]);
    }
}
