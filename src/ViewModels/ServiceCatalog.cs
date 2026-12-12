using System.Collections.ObjectModel;
using CommunityToolkit.Mvvm.ComponentModel;
using Prism.Native;

namespace Prism.ViewModels;

public class DiscoveredServiceItem : ObservableObject
{
    public string Name { get; set; } = "";
    public string Proto { get; set; } = "";
    public string TargetAddress { get; set; } = "";
    public string MasqueradeHost { get; set; } = "";

    private bool _isCopied;
    public bool IsCopied
    {
        get => _isCopied;
        set => SetProperty(ref _isCopied, value);
    }
}

internal static class ServiceCatalog
{
    internal static bool Sync(
        ObservableCollection<DiscoveredServiceItem> rows,
        IReadOnlyList<ClientRegisteredService> services,
        string listenAddress)
    {
        if (IsCurrent(rows, services, listenAddress)) return false;

        rows.Clear();
        for (int index = 0; index < services.Count; index++)
        {
            var service = services[index];
            rows.Add(new DiscoveredServiceItem
            {
                Name = service.Name,
                Proto = service.Proto,
                TargetAddress = GetLoopbackTarget(index, listenAddress),
                MasqueradeHost = service.MasqueradeHost
            });
        }
        return true;
    }

    private static bool IsCurrent(
        ObservableCollection<DiscoveredServiceItem> rows,
        IReadOnlyList<ClientRegisteredService> services,
        string listenAddress)
    {
        if (rows.Count != services.Count) return false;
        for (int index = 0; index < services.Count; index++)
        {
            var row = rows[index];
            var service = services[index];
            if (row.Name != service.Name || row.Proto != service.Proto ||
                row.MasqueradeHost != service.MasqueradeHost ||
                row.TargetAddress != GetLoopbackTarget(index, listenAddress))
                return false;
        }
        return true;
    }

    // Mirrors tunnel::client::loopback_ip_for_service_index. Only display adds a port or fallback.
    internal static string GetLoopbackTarget(int idx, string listenAddr)
    {
        string port = "25565";
        if (!string.IsNullOrWhiteSpace(listenAddr) && listenAddr.Contains(':'))
        {
            port = listenAddr[(listenAddr.LastIndexOf(':') + 1)..];
        }

        string ip = "127.0.0.1";
        if (idx <= 254)
        {
            ip = $"127.0.0.{idx + 1}";
        }
        else
        {
            int offset = idx - 255;
            int b = 1 + offset / 65536;
            if (b <= 7)
            {
                int rem = offset % 65536;
                int c = rem / 256;
                int d = rem % 256;
                ip = $"127.{b}.{c}.{d}";
            }
        }
        return port == "25565" ? ip : $"{ip}:{port}";
    }
}
