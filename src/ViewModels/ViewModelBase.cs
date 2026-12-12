using System.Collections.Concurrent;
using System.ComponentModel;
using CommunityToolkit.Mvvm.ComponentModel;
using Prism.I18n;

namespace Prism.ViewModels;

public interface INavigationAware
{
    void OnNavigatedTo();
    void OnNavigatedFrom() { }
}

public abstract class ViewModelBase : ObservableObject
{
    protected ViewModelBase()
    {
        Messages.CurrentLocaleChanged += () =>
        {
            Avalonia.Threading.Dispatcher.UIThread.Post(OnLocaleChanged);
        };
    }

    // The child is owned by this page. Preserve its flat binding names
    // without allocating two new names and event objects on every sample.
    private protected void ForwardPropertyChanges(ObservableObject child, string prefix)
    {
        var events = new ConcurrentDictionary<string, (PropertyChangingEventArgs, PropertyChangedEventArgs)>();

        (PropertyChangingEventArgs Before, PropertyChangedEventArgs After) For(string? property) =>
            events.GetOrAdd(property ?? "", static (name, prefix) =>
            {
                var alias = prefix + name;
                return (new PropertyChangingEventArgs(alias), new PropertyChangedEventArgs(alias));
            }, prefix);

        child.PropertyChanging += (_, e) => OnPropertyChanging(For(e.PropertyName).Before);
        child.PropertyChanged += (_, e) => OnPropertyChanged(For(e.PropertyName).After);
    }

    protected virtual void OnLocaleChanged()
    {
    }
}
