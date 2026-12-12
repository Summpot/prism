using CommunityToolkit.Mvvm.ComponentModel;
using Prism.I18n;
using Prism.Services;

namespace Prism.ViewModels;

public class ServiceRowItem : ObservableObject
{
    public string Name { get; set; } = "";
    public string Proto { get; set; } = "TCP";
    public string LocalAddr { get; set; } = "";
    public string RemoteAddr { get; set; } = "";
    public string Masquerade { get; set; } = "";
    public string ClientId { get; set; } = "";
    public string Remote { get; set; } = "";
    public bool Primary { get; set; }
    public bool RouteOnly { get; set; }
    public bool IsActive { get; set; } = true;
    public string RoleText { get; set; } = "";
    public string RouteText { get; set; } = "";
    public string ClientDisplay { get; set; } = "";

    public static ServiceRowItem FromSnapshot(AdminServiceSnapshot snap)
    {
        var s = snap.Service ?? new AdminRegisteredService();
        return new ServiceRowItem
        {
            Name = s.Name,
            Proto = string.IsNullOrWhiteSpace(s.Proto) ? "" : s.Proto.ToUpperInvariant(),
            LocalAddr = s.LocalAddr,
            RemoteAddr = s.RemoteAddr,
            Masquerade = string.IsNullOrWhiteSpace(s.MasqueradeHost) ? "—" : s.MasqueradeHost,
            ClientId = snap.ClientId ?? "",
            Remote = snap.Remote ?? "",
            Primary = snap.Primary,
            RouteOnly = s.RouteOnly,
            IsActive = true,
            RoleText = snap.Primary ? Messages.ServicesPrimary() : Messages.ServicesSecondary(),
            RouteText = s.RouteOnly ? Messages.ServicesRouteOnly() : "",
            ClientDisplay = string.IsNullOrWhiteSpace(snap.ClientId) ? Messages.AdminUnknown() : snap.ClientId
        };
    }
}
