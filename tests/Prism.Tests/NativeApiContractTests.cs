using System.Reflection;
using Prism.Native;
using Xunit;

namespace Prism.Tests;

[Trait("Category", "Contract")]
public class NativeApiContractTests
{
    [Fact]
    public void DefaultSessionForwardsTheSameCommandsAsAnExplicitSession()
    {
        var commands = typeof(IPrismClientSession).GetMethods()
            .Where(method => method.Name != nameof(IPrismClientSession.Workdir))
            .ToDictionary(method => method.Name);
        var globals = typeof(PrismNativeMethods).GetMethods(BindingFlags.Static | BindingFlags.Public)
            .Where(method => method.Name is not (nameof(PrismNativeMethods.InitClient)
                or nameof(PrismNativeMethods.OpenExternalUrl)))
            .ToDictionary(method => method.Name);

        Assert.NotEmpty(commands);
        Assert.Equal(commands.Keys.Order(), globals.Keys.Order());
        var nullability = new NullabilityInfoContext();
        foreach (var (name, command) in commands)
        {
            var global = globals[name];
            var expected = command.GetParameters();
            var actual = global.GetParameters();
            Assert.Equal(expected.Select(p => p.Name), actual.Select(p => p.Name));
            CheckType(nullability.Create(command.ReturnParameter), nullability.Create(global.ReturnParameter));
            foreach (var (left, right) in expected.Zip(actual))
                CheckType(nullability.Create(left), nullability.Create(right));
        }
    }

    private static void CheckType(NullabilityInfo expected, NullabilityInfo actual)
    {
        Assert.Equal(expected.Type, actual.Type);
        Assert.Equal(expected.ReadState, actual.ReadState);
        foreach (var (left, right) in expected.GenericTypeArguments.Zip(actual.GenericTypeArguments))
            CheckType(left, right);
    }
}
