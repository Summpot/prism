using System;
using System.Collections.Generic;
using System.Globalization;
using Avalonia;
using Avalonia.Data.Converters;
using Avalonia.Media;
using Prism.I18n;

namespace Prism.Common;

public static partial class Converters
{
    public static readonly IValueConverter BooleanNegation =
        new FuncValueConverter<bool, bool>(b => !b);

    // ShadUI demo gutter. The sidebar scrollbar is overlaid, so the right inset keeps it off the items.
    public static readonly IValueConverter SidebarPadding =
        new FuncValueConverter<bool, Thickness>(expanded =>
            expanded ? new Thickness(16, 8) : new Thickness(8));

    public static readonly IValueConverter EqualsZero =
        new FuncValueConverter<int, bool>(c => c == 0);

    public static readonly IValueConverter NotEqualsZero =
        new FuncValueConverter<int, bool>(c => c != 0);

    public static readonly IValueConverter NullToBoolean =
        new FuncValueConverter<object?, bool>(o => o != null);

    public static readonly IValueConverter NotNullToBoolean = NullToBoolean;

    public static readonly IValueConverter NullToTrue =
        new FuncValueConverter<object?, bool>(o => o == null);

    public static readonly IValueConverter NullOrEmptyToBoolean =
        new FuncValueConverter<string?, bool>(s => !string.IsNullOrWhiteSpace(s));

    public static readonly IValueConverter SettingsCountLabel =
        new FuncValueConverter<int, string>(c =>
            Messages.MiddlewareSettingsCount(c));

    public static readonly IValueConverter AvatarInitials =
        new FuncValueConverter<string?, string>(name =>
        {
            if (string.IsNullOrWhiteSpace(name))
            {
                return "?";
            }

            var trimmed = name.Trim();
            var parts = trimmed.Split(' ', StringSplitOptions.RemoveEmptyEntries);
            if (parts.Length >= 2 && parts[0].Length > 0 && parts[1].Length > 0)
            {
                return string.Concat(char.ToUpperInvariant(parts[0][0]), char.ToUpperInvariant(parts[1][0]));
            }

            return trimmed.Length <= 2
                ? trimmed.ToUpperInvariant()
                : trimmed[..2].ToUpperInvariant();
        });

    public static readonly IValueConverter BoolToCopyOrCheckIcon =
        new FuncValueConverter<bool, Geometry>(copied => copied ? AppIcons.Check : AppIcons.Copy);

    public static readonly IValueConverter BoolToCopyOrCheckBrush =
        new FuncValueConverter<bool, IBrush>(copied =>
            copied ? ThemeBrush("SuccessColor", "#10b981") : ThemeBrush("MutedForegroundColor", "#9ca3af"));

    public static readonly IValueConverter StatusToBrush =
        new FuncValueConverter<bool, IBrush>(running =>
            running ? ThemeBrush("SuccessColor", "#10b981") : ThemeBrush("MutedForegroundColor", "#6b7280"));

    public static readonly IValueConverter RouteEquals =
        new FuncValueConverter<string?, string, bool>((current, target) =>
            string.Equals(current, target, StringComparison.OrdinalIgnoreCase));

    public static readonly IValueConverter TokenTypeLabel =
        new FuncValueConverter<string?, string>(value => value?.ToLowerInvariant() switch
        {
            "admin" => Messages.UsersTokenTypeAdmin(),
            "connector" => Messages.UsersTokenTypeConnector(),
            "client" => Messages.UsersTokenTypeClient(),
            _ => value ?? ""
        });

    public static readonly IValueConverter IntEquals =
        new FuncValueConverter<int, string, bool>((val, param) =>
            int.TryParse(param, out var target) && val == target);

    public static readonly IMultiValueConverter MiddlewareDefaultLabel =
        new FuncMultiValueConverter<object?, string?>((IReadOnlyList<object?> values) =>
        {
            var value = values.Count > 0 ? values[0]?.ToString() ?? "" : "";
            var template = values.Count > 1 ? values[1]?.ToString() : null;
            if (string.IsNullOrEmpty(template) || template == "middleware_default")
            {
                return Messages.MiddlewareDefault(value);
            }

            return template.Replace("{value}", value);
        });

    public static readonly IValueConverter RunningToTunnelText =
        new FuncValueConverter<bool, string>(running =>
            running ? Messages.ClientDisconnectTunnel() : Messages.ClientConnect());

    public static readonly IValueConverter LocaleToShortLabel =
        new FuncValueConverter<string?, string>(locale =>
            string.Equals(locale, "zh-CN", StringComparison.OrdinalIgnoreCase)
                ? Messages.LanguageChineseShort()
                : Messages.LanguageEnglishShort());

    public static readonly IValueConverter StatusToLabel =
        new FuncValueConverter<bool, string>(running =>
            running ? Messages.StatusRunning() : Messages.StatusIdle());

    public static readonly IValueConverter ActiveStatusToLabel =
        new FuncValueConverter<bool, string>(active =>
            active ? Messages.StatusActive() : Messages.StatusDisabled());

    public static readonly IValueConverter HealthToLabel =
        new FuncValueConverter<bool, string>(healthy =>
            healthy ? Messages.StatusHealthy() : Messages.StatusUnhealthy());

    public static readonly IValueConverter PrimaryStandbyLabel =
        new FuncValueConverter<bool, string>(primary =>
            primary ? Messages.AdminPrimary() : Messages.AdminStandby());

    public static readonly IValueConverter ActiveStatusToBrush =
        new FuncValueConverter<bool, IBrush>(active =>
            active ? ThemeBrush("SuccessColor", "#10b981") : ThemeBrush("MutedForegroundColor", "#6b7280"));

    public static IBrush ThemeBrush(string key, string fallbackHex)
    {
        if (TryGetThemeColor(key, out var color))
        {
            return new SolidColorBrush(color);
        }

        if (Application.Current?.TryGetResource(key, null, out var value) == true && value is IBrush brush)
        {
            return brush;
        }

        return new SolidColorBrush(Color.Parse(fallbackHex));
    }

    private static bool TryGetThemeColor(string key, out Color color)
    {
        color = default;
        if (Application.Current?.TryGetResource(key, null, out var value) != true || value == null)
        {
            return false;
        }

        switch (value)
        {
            case Color direct:
                color = direct;
                return true;
            case ISolidColorBrush solid:
                color = solid.Color;
                return true;
            default:
                return false;
        }
    }

    public static readonly IValueConverter BooleanToString =
        new FuncValueConverter<bool, string, string>((val, param) =>
        {
            if (string.IsNullOrWhiteSpace(param)) return val ? "True" : "False";
            var parts = param.Split('|');
            return val ? parts[0] : (parts.Length > 1 ? parts[1] : "");
        });

    public static readonly IValueConverter CopiedOrCopyLabel =
        new FuncValueConverter<bool, string>(copied =>
            copied ? Messages.CommonCopied() : Messages.CommonCopy());

    public static readonly IValueConverter CopiedOrShareLabel =
        new FuncValueConverter<bool, string>(copied =>
            copied ? Messages.CommonCopied() : Messages.ClientShareConfig());

    public static readonly IValueConverter ExpirationDaysLabel =
        new FuncValueConverter<int, string>(days =>
            string.Equals(Messages.CurrentLocale, "zh-CN", StringComparison.OrdinalIgnoreCase)
                ? $"{days} 天"
                : (days == 1 ? "1 day" : $"{days} days"));

    public static readonly IValueConverter RoleLabel =
        new FuncValueConverter<string?, string>(r => r?.ToLowerInvariant() switch
        {
            "admin" => Messages.UsersSessionAdmin(),
            "member" => Messages.ClientMember(),
            "disabled" => Messages.StatusDisabled(),
            _ => r?.ToUpperInvariant() ?? ""
        });

    public static readonly IValueConverter UpdateChannelLabel =
        new FuncValueConverter<string?, string>(ch => UpdateChannelOption.Resolve(ch).Label());
}
