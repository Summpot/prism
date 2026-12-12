using Avalonia.Controls;
using Avalonia.Controls.Primitives;
using Avalonia.Threading;
using Avalonia.VisualTree;
using Prism.Native;
using Prism.Services;
using Prism.ViewModels;
using Prism.Views;
using Xunit;

namespace Prism.Tests;

[Collection(nameof(HeadlessViews))]
[Trait("Category", "Contract")]
public class MiddlewareBindingTests
{
    [Fact]
    public Task LocalAndRemoteEditorsSendAllFourControlTypesBackToTheForm() =>
        HeadlessViews.RunAsync(() =>
        {
            var schema = new MiddlewareConfigSchema([
                new("toggle", "Switch", "bool", "true", ""),
                new("limit", "Limit", "number", "20", ""),
                new("names", "Names", "list", "one", ""),
                new("note", "Note", "string", "sample", "")
            ]);
            var local = new ClientMiddlewareViewModel(new LocalMiddlewareStore
            {
                Catalog = [new MiddlewareItem("example", schema, new())]
            });
            Check(new ClientMiddlewareView { DataContext = local }, local.ConfigFields);

            var api = new AdminApiClient(() => null, _ => throw new NotSupportedException());
            var remote = new AdminMiddlewareViewModel(api, () => true)
            {
                IsReady = true, ReadyState = AdminReadyState.Ready
            };
            var item = new AdminMiddlewareItem
            {
                Name = "example",
                Schema = new AdminMiddlewareConfigSchema
                {
                    Fields = schema.Fields.ConvertAll(field => new AdminMiddlewareConfigField
                    {
                        Key = field.Key, Label = field.Label,
                        FieldType = field.FieldType, DefaultValue = field.DefaultValue
                    })
                }
            };
            remote.Middlewares.Add(item);
            remote.SelectedMiddleware = item;
            Check(new AdminMiddlewareView { DataContext = remote }, remote.ConfigFields);
        });

    private static void Check(UserControl view, IList<MiddlewareFieldViewModel> fields)
    {
        var window = new Window { Width = 1120, Height = 1000, Content = view };
        T Editor<T>(int index) where T : Control =>
            Assert.Single(view.GetVisualDescendants().OfType<T>(), c => ReferenceEquals(c.DataContext, fields[index]));
        try
        {
            window.Show();
            Dispatcher.UIThread.RunJobs();
            window.UpdateLayout();
            Assert.Equal(4, fields.Count);
            var toggle = Editor<ToggleSwitch>(0);
            var number = Editor<NumericUpDown>(1);
            var list = Editor<TextBox>(2);
            var text = Editor<TextBox>(3);
            Assert.True(toggle.IsChecked);
            Assert.Equal(20m, number.Value);
            Assert.True(list.AcceptsReturn);
            Assert.False(text.AcceptsReturn);
            Assert.Equal("sample", text.Text);

            toggle.IsChecked = false;
            number.Value = 42;
            list.Text = "two\nthree";
            text.Text = "changed";
            Dispatcher.UIThread.RunJobs();
            Assert.Equal(["false", "42", "two\nthree", "changed"],
                fields.Select(field => field.GetStringValue().ReplaceLineEndings("\n")));
            Assert.All(fields, field => Assert.True(field.IsModified));
        }
        finally
        {
            window.Close();
        }
    }
}
