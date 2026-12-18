import java.lang.invoke.CallSite;
import java.lang.invoke.ConstantCallSite;
import java.lang.invoke.MethodHandle;
import java.lang.invoke.MethodHandles;
import java.lang.invoke.MethodType;
import java.lang.reflect.InvocationHandler;
import java.lang.reflect.Method;
import java.lang.reflect.Proxy;

/**
 * Makes the lambdas in expressions that the debugger evaluates. The class they
 * are in has no name, and what the JDK makes of lambdas looks for it by name.
 */
public final class Lambdas implements InvocationHandler {
    /** May use everything. Set by the debugger. */
    static MethodHandles.Lookup trusted;

    private final MethodHandle body;

    private Lambdas(MethodHandle body) {
        this.body = body;
    }

    public static CallSite metafactory(MethodHandles.Lookup caller, String name, MethodType made,
            MethodType erased, MethodHandle body, MethodType type) throws Throwable {
        return altMetafactory(caller, name, made, erased, body, type);
    }

    public static CallSite altMetafactory(MethodHandles.Lookup caller, String name, MethodType made,
            Object... args) throws Throwable {
        MethodHandle make = MethodHandles.lookup().findStatic(Lambdas.class, "make", MethodType.methodType(
                Object.class, Class.class, MethodHandle.class, MethodType.class, Object[].class));
        make = MethodHandles.insertArguments(make, 0, made.returnType(), args[1], args[2]);
        return new ConstantCallSite(
                make.asCollector(Object[].class, made.parameterCount()).asType(made));
    }

    static Object make(Class<?> type, MethodHandle body, MethodType as, Object[] captured) {
        MethodHandle bound = MethodHandles.insertArguments(body, 0, captured).asType(as);
        return Proxy.newProxyInstance(type.getClassLoader(), new Class<?>[] {type}, new Lambdas(bound));
    }

    @Override
    public Object invoke(Object self, Method method, Object[] args) throws Throwable {
        if (method.getDeclaringClass() == Object.class) {
            switch (method.getName()) {
                case "equals":
                    return self == args[0];
                case "hashCode":
                    return System.identityHashCode(self);
                default:
                    return "lambda";
            }
        }
        MethodHandle run = body;
        if (method.isDefault()) {
            run = trusted.unreflectSpecial(method, method.getDeclaringClass()).bindTo(self);
        }
        return run.invokeWithArguments(args == null ? new Object[0] : args);
    }
}
