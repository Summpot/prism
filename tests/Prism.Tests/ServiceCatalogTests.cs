using System.Collections.ObjectModel;
using System.Text.Json;
using Prism.Native;
using Prism.ViewModels;
using Xunit;

namespace Prism.Tests;

public class ServiceCatalogTests
{
    [Fact]
    public void TargetAddressesMatchTheNativeCatalogIndexBoundaries()
    {
        var json = File.ReadAllText(Path.Combine(AppContext.BaseDirectory, "contracts", "loopback.json"));
        using var cases = JsonDocument.Parse(json);
        foreach (var row in cases.RootElement.EnumerateArray())
        {
            var index = row.GetProperty("index").GetInt32();
            // A native out-of-range index retains the desktop's historical default address.
            var ip = row.GetProperty("ip").GetString() ?? "127.0.0.1";
            Assert.Equal(ip, ServiceCatalog.GetLoopbackTarget(index, ""));
            Assert.Equal(ip, ServiceCatalog.GetLoopbackTarget(index, "127.0.0.1:25565"));
            Assert.Equal(ip + ":8080", ServiceCatalog.GetLoopbackTarget(index, "[::1]:8080"));
        }
    }

    [Fact]
    public void UnchangedRowsRetainTheClipboardIndicator()
    {
        var rows = new ObservableCollection<DiscoveredServiceItem>();
        ClientRegisteredService[] catalog = [new("test", "tcp", "", false, "", "host", null)];
        Assert.True(ServiceCatalog.Sync(rows, catalog, "127.0.0.1:25565"));
        var first = Assert.Single(rows);
        first.IsCopied = true;
        Assert.False(ServiceCatalog.Sync(rows, catalog, "127.0.0.1:25565"));
        Assert.Same(first, Assert.Single(rows));
        Assert.True(first.IsCopied);
        Assert.True(ServiceCatalog.Sync(rows, catalog, "127.0.0.1:25100"));
        Assert.Equal("127.0.0.1:25100", Assert.Single(rows).TargetAddress);
        Assert.True(ServiceCatalog.Sync(rows, [], ""));
        Assert.Empty(rows);
    }
}
