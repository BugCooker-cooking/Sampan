package sampan.runner;

import java.net.InetAddress;
import java.net.Socket;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Paths;
import java.util.ArrayList;
import java.util.List;

/**
 * Runs tests for Sampan. The IDE compiles this with the JDK of the project, so it has to stay
 * within Java 8.
 *
 * <p>The only argument is a file. Its first lines are the port the IDE listens on, a word that
 * proves who is calling, and the name of a {@link Framework}. Requests follow, one in each line.
 */
public final class Main {
    private Main() {}

    public static void main(String[] args) throws Exception {
        List<String> lines = Files.readAllLines(Paths.get(args[0]), StandardCharsets.UTF_8);
        List<String[]> requests = new ArrayList<>();
        for (String line : lines.subList(3, lines.size())) {
            requests.add(line.split("\t", -1));
        }
        Socket socket = new Socket(InetAddress.getByName("127.0.0.1"), Integer.parseInt(lines.get(0)));
        Wire wire = new Wire(socket, lines.get(1));
        System.setOut(wire.stream(false));
        System.setErr(wire.stream(true));

        boolean passed = false;
        try {
            Class<?> framework = Class.forName("sampan.runner." + lines.get(2));
            passed = ((Framework) framework.getDeclaredConstructor().newInstance()).run(wire, requests);
        } catch (Throwable t) {
            t.printStackTrace();
        }
        wire.done();
        // Tests can leave threads behind that would keep the program alive. The connection stays
        // open, because there may be something to say while everything is shut down.
        System.exit(passed ? 0 : 1);
    }
}
