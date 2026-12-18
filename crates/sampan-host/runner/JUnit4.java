package sampan.runner;

import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.Deque;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.stream.Stream;
import org.junit.Ignore;
import org.junit.Test;
import org.junit.runner.Description;
import org.junit.runner.JUnitCore;
import org.junit.runner.Request;
import org.junit.runner.RunWith;
import org.junit.runner.Runner;
import org.junit.runner.manipulation.Filter;
import org.junit.runner.notification.Failure;
import org.junit.runner.notification.RunListener;

/** JUnit 4, and the tests for JUnit 3 that it can run as well. */
final class JUnit4 extends RunListener implements Framework {
    private Wire wire;
    /** Several tests can have the same description. They are run in the order they were announced. */
    private final Map<Description, Deque<Integer>> waiting = new HashMap<>();
    private final Map<Description, Integer> running = new HashMap<>();
    private final Map<Description, Failure> failures = new HashMap<>();
    private final Map<Description, Failure> assumptions = new HashMap<>();
    /** The class that is being run. */
    private int top;

    @Override
    public boolean run(Wire wire, List<String[]> requests) throws Exception {
        this.wire = wire;
        // The tests of each class that are wanted, or none if all of them are.
        Map<Class<?>, Set<String>> wanted = new LinkedHashMap<>();
        for (String[] request : requests) {
            switch (request[0]) {
                case "class":
                    wanted.put(Code.load(request[1]), new LinkedHashSet<>());
                    break;
                case "method":
                case "again":
                    wanted.computeIfAbsent(Code.load(request[1]), c -> new LinkedHashSet<>()).add(request[2]);
                    break;
                case "package":
                    for (Class<?> type : Code.search(request[1], request[2], JUnit4::isTest)) {
                        wanted.put(type, new LinkedHashSet<>());
                    }
                    break;
                default:
                    throw new IllegalArgumentException(request[0]);
            }
        }

        Map<Integer, Runner> runners = new LinkedHashMap<>();
        wanted.forEach((type, names) -> {
            Request request = Request.aClass(type);
            Runner runner = (names.isEmpty() ? request : request.filterWith(new Only(names))).getRunner();
            runners.put(add(0, runner.getDescription(), type), runner);
        });
        JUnitCore core = new JUnitCore();
        core.addListener(this);
        boolean passed = true;
        for (Map.Entry<Integer, Runner> one : runners.entrySet()) {
            top = one.getKey();
            wire.start(top);
            passed &= core.run(Request.runner(one.getValue())).wasSuccessful();
            end(top, one.getValue().getDescription());
            // What is left went wrong between the tests of a class inside of this one.
            for (Description description : new ArrayList<>(failures.keySet())) {
                end(next(description), description);
            }
        }
        return passed;
    }

    private void end(int node, Description description) {
        Failure failure = failures.remove(description);
        Failure assumption = assumptions.remove(description);
        if (failure != null) {
            wire.fail(node, failure.getException());
        } else if (assumption != null) {
            wire.skip(node, assumption.getMessage());
        } else {
            wire.pass(node);
        }
    }

    static boolean isTest(Class<?> type) {
        return type.isAnnotationPresent(RunWith.class)
                || junit.framework.TestCase.class.isAssignableFrom(type)
                || Stream.of(type.getMethods()).anyMatch(m -> m.isAnnotationPresent(Test.class));
    }

    /** `test(com.acme.SomeTest)` is how a description is written. Everything else is a class. */
    private static String[] parts(Description description) {
        String text = description.getDisplayName();
        int open = text.lastIndexOf('(');
        boolean isMethod = open > 0 && text.endsWith(")");
        return isMethod
                ? new String[] {text.substring(0, open), text.substring(open + 1, text.length() - 1)}
                : new String[] {"", text};
    }

    private int add(int parent, Description description, Class<?> type) {
        String[] parts = parts(description);
        boolean isTest = !parts[0].isEmpty();
        String name = isTest ? parts[0] : parts[1].substring(parts[1].lastIndexOf('.') + 1);
        // Parameterized tests have a level for each set of values, like `[0]`.
        boolean isClass = !isTest && !parts[1].startsWith("[");
        String method = parts[0].replaceFirst("\\[.*", "");
        String id = type.getName() + "\t" + description.getDisplayName();
        int node = wire.add(parent, isTest, name, isTest || isClass ? parts[1] : type.getName(), method, id);
        waiting.computeIfAbsent(description, d -> new ArrayDeque<>()).add(node);
        for (Description child : new ArrayList<>(description.getChildren())) {
            add(node, child, type);
        }
        return node;
    }

    private int next(Description description) {
        Deque<Integer> known = waiting.get(description);
        if (known != null && !known.isEmpty()) {
            return known.remove();
        }
        // Some runners only know their tests when they run them.
        String[] parts = parts(description);
        return wire.add(top, true, parts[0].isEmpty() ? parts[1] : parts[0], parts[1], parts[0], "");
    }

    @Override
    public synchronized void testStarted(Description description) {
        int node = next(description);
        running.put(description, node);
        wire.start(node);
    }

    @Override
    public synchronized void testFailure(Failure failure) {
        failures.merge(failure.getDescription(), failure, (first, next) -> {
            // Cleaning up can fail as well.
            if (first.getException() != next.getException()) {
                first.getException().addSuppressed(next.getException());
            }
            return first;
        });
    }

    @Override
    public synchronized void testAssumptionFailure(Failure failure) {
        assumptions.put(failure.getDescription(), failure);
    }

    @Override
    public synchronized void testIgnored(Description description) {
        Ignore why = description.getAnnotation(Ignore.class);
        wire.skip(next(description), why == null ? "" : why.value());
    }

    @Override
    public synchronized void testFinished(Description description) {
        Integer node = running.remove(description);
        if (node != null) {
            end(node, description);
        }
    }

    /** Accepts methods by name, and single tests by description. */
    private static final class Only extends Filter {
        private final Set<String> names;

        Only(Set<String> names) {
            this.names = names;
        }

        @Override
        public boolean shouldRun(Description description) {
            if (names.contains(description.getDisplayName())) {
                return true;
            }
            String method = parts(description)[0];
            return names.contains(method)
                    || !method.isEmpty() && names.contains(method.replaceFirst("\\[.*", ""))
                    || description.getChildren().stream().anyMatch(this::shouldRun);
        }

        @Override
        public String describe() {
            return String.join(", ", names);
        }
    }
}
