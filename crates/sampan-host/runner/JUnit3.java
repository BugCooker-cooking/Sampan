package sampan.runner;

import java.lang.reflect.Modifier;
import java.util.ArrayList;
import java.util.Collections;
import java.util.IdentityHashMap;
import java.util.List;
import java.util.Map;
import junit.framework.AssertionFailedError;
import junit.framework.Test;
import junit.framework.TestCase;
import junit.framework.TestListener;
import junit.framework.TestResult;
import junit.framework.TestSuite;

/** JUnit 3, for projects that have nothing newer. */
final class JUnit3 implements Framework, TestListener {
    private Wire wire;
    private final Map<Test, Integer> nodes = new IdentityHashMap<>();
    private final Map<Test, Throwable> failures = new IdentityHashMap<>();

    @Override
    public boolean run(Wire wire, List<String[]> requests) throws Exception {
        this.wire = wire;
        List<Test> tests = new ArrayList<>();
        Map<Class<?>, TestSuite> single = new IdentityHashMap<>();
        for (String[] request : requests) {
            switch (request[0]) {
                case "class":
                    tests.add(all(Code.load(request[1])));
                    break;
                case "method":
                case "again":
                    Class<?> type = Code.load(request[1]);
                    if (!single.containsKey(type)) {
                        single.put(type, new TestSuite(type.getName()));
                        tests.add(single.get(type));
                    }
                    single.get(type).addTest(TestSuite.createTest(type, request[2]));
                    break;
                case "package":
                    for (Class<?> found : Code.search(request[1], request[2], TestCase.class::isAssignableFrom)) {
                        tests.add(all(found));
                    }
                    break;
                default:
                    throw new IllegalArgumentException(request[0]);
            }
        }
        for (Test test : tests) {
            add(0, test);
        }
        TestResult result = new TestResult();
        result.addListener(this);
        for (Test test : tests) {
            wire.start(nodes.get(test));
            test.run(result);
            wire.pass(nodes.get(test));
        }
        return result.wasSuccessful();
    }

    /** A class can put its tests together itself. */
    private static Test all(Class<?> type) throws ReflectiveOperationException {
        try {
            java.lang.reflect.Method suite = type.getMethod("suite");
            if (Modifier.isStatic(suite.getModifiers())) {
                return (Test) suite.invoke(null);
            }
        } catch (NoSuchMethodException e) {
            // Most do not.
        }
        return new TestSuite(type);
    }

    private void add(int parent, Test test) {
        boolean isSuite = test instanceof TestSuite;
        String name = isSuite ? ((TestSuite) test).getName() : test instanceof TestCase ? ((TestCase) test).getName() : "";
        String shown = name == null || name.isEmpty() ? test.getClass().getSimpleName() : name;
        String type = isSuite ? shown : test.getClass().getName();
        String method = isSuite ? "" : shown;
        if (isSuite) {
            shown = shown.substring(shown.lastIndexOf('.') + 1);
        }
        nodes.put(test, wire.add(parent, !isSuite, shown, type, method, type + "\t" + method));
        if (isSuite) {
            for (Object child : Collections.list(((TestSuite) test).tests())) {
                add(nodes.get(test), (Test) child);
            }
        }
    }

    @Override
    public synchronized void startTest(Test test) {
        wire.start(nodes.computeIfAbsent(test, t -> wire.add(0, true, t.toString(), t.getClass().getName(), "", "")));
    }

    @Override
    public synchronized void addError(Test test, Throwable why) {
        failures.putIfAbsent(test, why);
    }

    @Override
    public synchronized void addFailure(Test test, AssertionFailedError why) {
        failures.putIfAbsent(test, why);
    }

    @Override
    public synchronized void endTest(Test test) {
        Throwable why = failures.remove(test);
        if (why == null) {
            wire.pass(nodes.get(test));
        } else {
            wire.fail(nodes.get(test), why);
        }
    }
}
