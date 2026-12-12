using Prism.I18n;

namespace Prism.Common;

public class LocaleOption
{
    public string Key { get; set; } = "";
    public string Value { get; set; } = "";

    public LocaleOption() { }
    public LocaleOption(string key, string value)
    {
        Key = key;
        Value = value;
    }

    // The two public lists expose mutable options, so they must not share rows.
    internal static LocaleOption[] CreateChoices() =>
    [
        new("zh-CN", Messages.LanguageChineseForLocale("zh-CN")),
        new("en", Messages.LanguageEnglishForLocale("en"))
    ];
}
