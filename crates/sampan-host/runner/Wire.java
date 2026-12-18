package sampan.runner;

import java.io.BufferedOutputStream;
import java.io.DataOutputStream;
import java.io.IOException;
import java.io.OutputStream;
import java.io.PrintStream;
import java.io.PrintWriter;
import java.io.StringWriter;
import java.net.Socket;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;

/**
 * Tells the IDE what happens. This has a connection of its own, so that nothing a test prints can
 * be mistaken for it. The other end is `testing.rs`.
 */
final class Wire {
    static final int PASSED = 0;
    static final int FAILED = 1;
    static final int BROKEN = 2;
    static final int SKIPPED = 3;

    private final DataOutputStream out;
    /** By number, which counts from 1. Number 0 stands for everything. */
    private final List<Integer> parents = new ArrayList<>();
    private final List<Long> starts = new ArrayList<>();
    /** What a thread is working on. Threads belong to whatever was running when they were made. */
    private final ThreadLocal<Integer> current = new InheritableThreadLocal<>();
    /** For threads that are older than the tests. */
    private int latest;

    Wire(Socket socket, String word) throws IOException {
        socket.setTcpNoDelay(true);
        out = new DataOutputStream(new BufferedOutputStream(socket.getOutputStream(), 1 << 16));
        parents.add(0);
        starts.add(0L);
        write(word);
        out.flush();
    }

    /**
     * Announces a test, or something that contains tests.
     *
     * @param type the binary name of a class, or nothing
     * @param method the name of a method, or nothing
     * @param id what it takes to run exactly this again
     */
    synchronized int add(int parent, boolean isTest, String name, String type, String method, String id) {
        int node = parents.size();
        parents.add(parent);
        starts.add(0L);
        send(() -> {
            out.writeByte('N');
            out.writeInt(node);
            out.writeInt(parent);
            out.writeBoolean(isTest);
            write(name);
            write(type);
            write(method);
            write(id);
        });
        return node;
    }

    synchronized void start(int node) {
        starts.set(node, System.nanoTime());
        current.set(node);
        latest = node;
        send(() -> {
            out.writeByte('S');
            out.writeInt(node);
        });
    }

    void pass(int node) {
        end(node, PASSED, "", null);
    }

    void skip(int node, String reason) {
        end(node, SKIPPED, reason, null);
    }

    void fail(int node, Throwable why) {
        boolean isAssertion = why instanceof AssertionError;
        // Before JUnit 4, failures were not assertions.
        for (Class<?> c = why.getClass(); c != null; c = c.getSuperclass()) {
            isAssertion |= c.getSimpleName().equals("AssertionFailedError");
        }
        String message;
        try {
            message = String.valueOf(why);
        } catch (Throwable t) {
            message = why.getClass().getName();
        }
        end(node, isAssertion ? FAILED : BROKEN, message, why);
    }

    private synchronized void end(int node, int state, String message, Throwable why) {
        long start = starts.get(node);
        long nanos = start == 0 ? 0 : System.nanoTime() - start;
        // What follows belongs to the class again.
        current.set(parents.get(node));
        if (latest == node) {
            latest = parents.get(node);
        }
        String trace = why == null ? "" : trace(why);
        String[] comparison = why == null ? null : comparison(why);
        send(() -> {
            out.writeByte('E');
            out.writeInt(node);
            out.writeByte(state);
            out.writeLong(nanos / 1000);
            write(message == null ? "" : message);
            write(trace);
            out.writeBoolean(comparison != null);
            if (comparison != null) {
                write(comparison[0]);
                write(comparison[1]);
            }
        });
    }

    void done() {
        send(() -> out.writeByte('D'));
    }

    /** A replacement for `System.out` or `System.err`. */
    PrintStream stream(boolean isError) throws IOException {
        OutputStream target = new OutputStream() {
            @Override
            public void write(int b) {
                write(new byte[] {(byte) b}, 0, 1);
            }

            @Override
            public void write(byte[] bytes, int from, int length) {
                Integer node = current.get();
                print(node == null ? latest : node, isError, bytes, from, length);
            }
        };
        return new PrintStream(target, true, "UTF-8");
    }

    void print(int node, String text) {
        byte[] bytes = text.getBytes(StandardCharsets.UTF_8);
        print(node, false, bytes, 0, bytes.length);
    }

    private void print(int node, boolean isError, byte[] bytes, int from, int length) {
        send(() -> {
            out.writeByte('O');
            out.writeInt(node);
            out.writeBoolean(isError);
            out.writeInt(length);
            out.write(bytes, from, length);
        });
    }

    private interface Message {
        void write() throws IOException;
    }

    private synchronized void send(Message message) {
        try {
            message.write();
            out.flush();
        } catch (IOException e) {
            // The IDE is gone, and there is nobody else to tell.
        }
    }

    private void write(String text) throws IOException {
        byte[] bytes = text.getBytes(StandardCharsets.UTF_8);
        out.writeInt(bytes.length);
        out.write(bytes);
    }

    private static String trace(Throwable why) {
        StringWriter text = new StringWriter();
        try (PrintWriter writer = new PrintWriter(text)) {
            why.printStackTrace(writer);
        } catch (Throwable t) {
            text.append(why.getClass().getName());
        }
        return text.toString();
    }

    /**
     * What was expected and what came out instead, if the exception knows. JUnit 3, 4 and opentest4j
     * have a class for this that cannot be mentioned here, because it may not exist.
     */
    private static String[] comparison(Throwable why) {
        try {
            Class<?> type = why.getClass();
            for (String check : new String[] {"isExpectedDefined", "isActualDefined"}) {
                try {
                    if (!(Boolean) type.getMethod(check).invoke(why)) {
                        return null;
                    }
                } catch (NoSuchMethodException e) {
                    // Those of JUnit 3 and 4 always have both.
                }
            }
            Object expected = type.getMethod("getExpected").invoke(why);
            Object actual = type.getMethod("getActual").invoke(why);
            return new String[] {text(expected), text(actual)};
        } catch (ReflectiveOperationException | RuntimeException e) {
            return null;
        }
    }

    private static String text(Object value) throws ReflectiveOperationException {
        if (value == null) {
            return "null";
        }
        try {
            return String.valueOf(value.getClass().getMethod("getStringRepresentation").invoke(value));
        } catch (NoSuchMethodException e) {
            return String.valueOf(value);
        }
    }
}
