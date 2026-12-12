using CommunityToolkit.Mvvm.ComponentModel;

namespace Prism.ViewModels;

public abstract class MiddlewareFieldViewModel : ObservableObject
{
    public string Key { get; set; } = "";
    public string Label { get; set; } = "";
    public string Description { get; set; } = "";
    public string DefaultValue { get; set; } = "";

    public bool IsModified => !string.Equals(GetStringValue().Trim(), DefaultValue.Trim(), StringComparison.OrdinalIgnoreCase);

    public abstract string GetStringValue();
    public abstract void SetStringValue(string value);

    public static MiddlewareFieldViewModel Create(string key, string label, string description, string fieldType, string initialValue, string defaultValue)
    {
        MiddlewareFieldViewModel vm = fieldType.ToLowerInvariant() switch
        {
            "bool" or "boolean" => new BoolMiddlewareFieldViewModel(),
            "number" or "int" or "integer" or "float" or "u8" or "u16" or "u32" or "i32" or "i64" or "f32" or "f64" => new NumberMiddlewareFieldViewModel(),
            "list_string" or "string[]" or "list" => new ListStringMiddlewareFieldViewModel(),
            _ => new StringMiddlewareFieldViewModel()
        };
        vm.Key = key;
        vm.Label = label;
        vm.Description = description;
        vm.DefaultValue = defaultValue;
        vm.SetStringValue(initialValue);
        return vm;
    }
}

public partial class BoolMiddlewareFieldViewModel : MiddlewareFieldViewModel
{
    [ObservableProperty]
    private bool _value;

    partial void OnValueChanged(bool value) => OnPropertyChanged(nameof(IsModified));

    public override string GetStringValue() => Value ? "true" : "false";
    public override void SetStringValue(string value) => Value = bool.TryParse(value, out var b) && b;
}

public partial class NumberMiddlewareFieldViewModel : MiddlewareFieldViewModel
{
    [ObservableProperty]
    private decimal _value;

    partial void OnValueChanged(decimal value) => OnPropertyChanged(nameof(IsModified));

    public override string GetStringValue() => Value.ToString(System.Globalization.CultureInfo.InvariantCulture);
    public override void SetStringValue(string value) => Value = decimal.TryParse(value, System.Globalization.NumberStyles.Any, System.Globalization.CultureInfo.InvariantCulture, out var d) ? d : 0;
}

public partial class StringMiddlewareFieldViewModel : MiddlewareFieldViewModel
{
    [ObservableProperty]
    private string _value = "";

    partial void OnValueChanged(string value) => OnPropertyChanged(nameof(IsModified));

    public override string GetStringValue() => Value;
    public override void SetStringValue(string value) => Value = value ?? "";
}

public partial class ListStringMiddlewareFieldViewModel : MiddlewareFieldViewModel
{
    [ObservableProperty]
    private string _value = "";

    partial void OnValueChanged(string value) => OnPropertyChanged(nameof(IsModified));

    public override string GetStringValue() => Value;
    public override void SetStringValue(string value) => Value = value ?? "";
}
