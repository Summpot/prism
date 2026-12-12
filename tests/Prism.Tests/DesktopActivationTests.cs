using Prism.Services;
using Xunit;

namespace Prism.Tests;

[Trait("Category", "Contract")]
public class DesktopActivationTests
{
    [Fact]
    public void FirstSubscriberReplaysPendingLinksOnceInOrderAndDuplicatesIgnoreCase()
    {
        var activation = new DesktopActivation();
        activation.Publish(" ");
        activation.Publish(" prism://A ");
        activation.Publish("PRISM://a");
        activation.Publish("prism://b");

        var first = new List<string>();
        var second = new List<string>();
        activation.Received += first.Add;
        activation.Received += second.Add;
        Assert.Equal(["prism://A", "prism://b"], first);
        Assert.Empty(second);

        activation.Publish("prism://B");
        activation.Publish("prism://C");
        activation.Received -= first.Add;
        activation.Publish("prism://d");
        Assert.Equal(["prism://A", "prism://b", "prism://C"], first);
        Assert.Equal(["prism://C", "prism://d"], second);

        activation.Received -= second.Add;
        activation.Publish("prism://e");
        activation.Received += first.Add;
        Assert.Equal("prism://e", first[^1]);
        Assert.Equal(4, first.Count);
    }

    [Fact]
    public void FirstLaunchAndForwardedArgumentsKeepDifferentAcceptanceRules()
    {
        string[] args = ["--autostart", "activate", "PRISM://one", "tcp://two", "prism://",
            "https://example.org/login?code=c", "http://", "localhost:1234"];
        var activation = new DesktopActivation();
        var links = new List<string>();
        activation.Received += links.Add;
        activation.PublishArguments(args, forwarded: false);
        Assert.Equal(["PRISM://one", "prism://"], links);
        activation.PublishArguments(args, forwarded: true);
        Assert.Equal(["PRISM://one", "prism://", "tcp://two", "https://example.org/login?code=c"], links);
    }

    [Fact]
    public void ParallelSubscriptionChangesDoNotLoseHandlersOrDuplicateConsumption()
    {
        var activation = new DesktopActivation();
        int received = 0;
        void Count(string _) => Interlocked.Increment(ref received);
        Parallel.For(0, 64, _ => activation.Received += Count);
        Parallel.For(0, 64, _ => activation.Publish("prism://one"));
        Assert.Equal(64, received);
        Parallel.For(0, 64, _ => activation.Received -= Count);
        activation.Publish("prism://two");
        Assert.Equal(64, received);
    }
}
