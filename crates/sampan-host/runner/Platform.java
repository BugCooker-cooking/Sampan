package sampan.runner;

import static org.junit.platform.engine.discovery.DiscoverySelectors.selectClass;
import static org.junit.platform.engine.discovery.DiscoverySelectors.selectClasspathRoots;
import static org.junit.platform.engine.discovery.DiscoverySelectors.selectMethod;
import static org.junit.platform.engine.discovery.DiscoverySelectors.selectUniqueId;

import java.lang.reflect.Method;
import java.nio.file.Paths;
import java.util.Collections;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.concurrent.ConcurrentHashMap;
import java.util.stream.Collectors;
import org.junit.platform.engine.TestExecutionResult;
import org.junit.platform.engine.TestSource;
import org.junit.platform.engine.discovery.PackageNameFilter;
import org.junit.platform.engine.reporting.ReportEntry;
import org.junit.platform.engine.support.descriptor.ClassSource;
import org.junit.platform.engine.support.descriptor.MethodSource;
import org.junit.platform.launcher.TestExecutionListener;
import org.junit.platform.launcher.TestIdentifier;
import org.junit.platform.launcher.TestPlan;
import org.junit.platform.launcher.core.LauncherDiscoveryRequestBuilder;
import org.junit.platform.launcher.core.LauncherFactory;

/** JUnit 5 and later, and everything else that has an engine for the JUnit Platform. */
final class Platform implements Framework, TestExecutionListener {
    private Wire wire;
    private final Map<String, Integer> nodes = new ConcurrentHashMap<>();
    private volatile boolean passed = true;

    @Override
    public boolean run(Wire wire, List<String[]> requests) throws Exception {
        this.wire = wire;
        LauncherDiscoveryRequestBuilder wanted = LauncherDiscoveryRequestBuilder.request();
        for (String[] request : requests) {
            switch (request[0]) {
                case "class":
                    wanted.selectors(selectClass(Code.load(request[1])));
                    break;
                case "method":
                    Class<?> type = Code.load(request[1]);
                    for (Method method : Code.methods(type, request[2], request[3])) {
                        wanted.selectors(selectMethod(type, method));
                    }
                    break;
                case "again":
                    wanted.selectors(selectUniqueId(request[1]));
                    break;
                case "package":
                    wanted.selectors(selectClasspathRoots(Collections.singleton(Paths.get(request[1]))));
                    if (!request[2].isEmpty()) {
                        wanted.filters(PackageNameFilter.includePackageNames(request[2]));
                    }
                    break;
                default:
                    throw new IllegalArgumentException(request[0]);
            }
        }
        LauncherFactory.create().execute(wanted.build(), this);
        return passed;
    }

    @Override
    public void testPlanExecutionStarted(TestPlan plan) {
        // The level of the engines says something only if there are several of them.
        Set<TestIdentifier> busy =
                plan.getRoots().stream().filter(e -> !plan.getChildren(e).isEmpty()).collect(Collectors.toSet());
        for (TestIdentifier engine : plan.getRoots()) {
            if (busy.size() > 1 && busy.contains(engine)) {
                add(0, engine);
            } else {
                nodes.put(engine.getUniqueId(), 0);
            }
            addChildren(plan, engine);
        }
    }

    private void addChildren(TestPlan plan, TestIdentifier above) {
        int parent = nodes.get(above.getUniqueId());
        for (TestIdentifier child : plan.getChildren(above)) {
            add(parent, child);
            addChildren(plan, child);
        }
    }

    private int add(int parent, TestIdentifier test) {
        String type = "";
        String method = "";
        TestSource source = test.getSource().orElse(null);
        if (source instanceof MethodSource) {
            type = ((MethodSource) source).getClassName();
            method = ((MethodSource) source).getMethodName();
        } else if (source instanceof ClassSource) {
            type = ((ClassSource) source).getClassName();
        }
        String name = test.getDisplayName();
        if (name.equals(method + "()")) {
            name = method;
        }
        int node = wire.add(parent, test.isTest(), name, type, method, test.getUniqueId());
        nodes.put(test.getUniqueId(), node);
        return node;
    }

    @Override
    public void dynamicTestRegistered(TestIdentifier test) {
        add(test.getParentId().map(nodes::get).orElse(0), test);
    }

    @Override
    public void executionStarted(TestIdentifier test) {
        int node = nodes.get(test.getUniqueId());
        if (node != 0) {
            wire.start(node);
        }
    }

    @Override
    public void executionSkipped(TestIdentifier test, String reason) {
        int node = nodes.get(test.getUniqueId());
        if (node != 0) {
            wire.skip(node, reason);
        }
    }

    @Override
    public void executionFinished(TestIdentifier test, TestExecutionResult result) {
        int node = nodes.get(test.getUniqueId());
        Throwable why = result.getThrowable().orElse(null);
        if (result.getStatus() == TestExecutionResult.Status.FAILED) {
            passed = false;
            // An engine is only shown if something is wrong with it.
            wire.fail(node == 0 ? add(0, test) : node, why == null ? new Error("failed") : why);
        } else if (node == 0) {
            return;
        } else if (result.getStatus() == TestExecutionResult.Status.ABORTED) {
            wire.skip(node, why == null ? "" : why.getMessage());
        } else {
            wire.pass(node);
        }
    }

    @Override
    public void reportingEntryPublished(TestIdentifier test, ReportEntry entry) {
        StringBuilder text = new StringBuilder();
        entry.getKeyValuePairs().forEach((key, value) -> text.append(key).append(" = ").append(value).append('\n'));
        wire.print(nodes.get(test.getUniqueId()), text.toString());
    }
}
