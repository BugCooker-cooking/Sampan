package sampan.runner;

import java.io.IOException;
import java.lang.reflect.Method;
import java.lang.reflect.Modifier;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.function.Predicate;
import java.util.stream.Collectors;
import java.util.stream.Stream;

/** Looks up classes and methods. */
final class Code {
    private Code() {}

    /** Loads a class without running any of its code. */
    static Class<?> load(String name) throws ClassNotFoundException {
        return Class.forName(name, false, Code.class.getClassLoader());
    }

    /** The methods with a name, with these parameters if there are several. */
    static List<Method> methods(Class<?> type, String name, String parameters) {
        Map<String, Method> found = new LinkedHashMap<>();
        collect(type, name, found);
        Method exact = found.get(parameters);
        List<Method> all = new ArrayList<>(found.values());
        return exact == null ? all : all.subList(all.indexOf(exact), all.indexOf(exact) + 1);
    }

    private static void collect(Class<?> type, String name, Map<String, Method> found) {
        if (type == null) {
            return;
        }
        for (Method method : type.getDeclaredMethods()) {
            if (method.getName().equals(name) && !method.isBridge() && !method.isSynthetic()) {
                String parameters =
                        Stream.of(method.getParameterTypes()).map(Class::getSimpleName).collect(Collectors.joining(","));
                found.putIfAbsent(parameters, method);
            }
        }
        collect(type.getSuperclass(), name, found);
        for (Class<?> above : type.getInterfaces()) {
            collect(above, name, found);
        }
    }

    /**
     * The test classes in a folder, for frameworks that do not look for them on their own. Classes
     * inside of others are only run with those.
     */
    static List<Class<?>> search(String folder, String name, Predicate<Class<?>> isTest) throws IOException {
        Path root = Paths.get(folder);
        Path start = name.isEmpty() ? root : root.resolve(name.replace('.', '/'));
        List<String> names = new ArrayList<>();
        if (Files.isDirectory(start)) {
            try (Stream<Path> files = Files.walk(start)) {
                files.map(f -> root.relativize(f).toString().replace('\\', '/'))
                        .filter(f -> f.endsWith(".class") && !f.contains("$"))
                        .forEach(f -> names.add(f.substring(0, f.length() - 6).replace('/', '.')));
            }
        }
        names.sort(null);
        List<Class<?>> found = new ArrayList<>();
        for (String one : names) {
            try {
                Class<?> type = load(one);
                if (!Modifier.isAbstract(type.getModifiers()) && isTest.test(type)) {
                    found.add(type);
                }
            } catch (ClassNotFoundException | LinkageError e) {
                // It needs something that is not there, so no test could run anyway.
                System.err.println(one + ": " + e);
            }
        }
        return found;
    }
}
