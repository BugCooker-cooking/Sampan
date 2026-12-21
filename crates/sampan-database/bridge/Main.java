package sampan.database;

import java.io.FileDescriptor;
import java.io.FileOutputStream;
import java.io.IOException;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;

/**
 * Talks to databases for Sampan, through the drivers the project has anyway. The IDE compiles this
 * with the JDK of the project, so it has to stay within Java 8.
 *
 * <p>Requests come in through the standard input and answers leave through the standard output, see
 * {@link Wire}. Whatever there is to decide is decided on the other side, in `bridge.rs`.
 */
public final class Main {
    private static final Map<String, Session> sessions = new ConcurrentHashMap<>();

    private Main() {}

    public static void main(String[] args) {
        Wire wire = new Wire(System.in, new FileOutputStream(FileDescriptor.out));
        // Some drivers print. That must not get in between the answers.
        System.setOut(System.err);
        try {
            for (Request request = wire.next(); request != null; request = wire.next()) {
                accept(request);
            }
        } catch (IOException e) {
            // The IDE is gone.
        }
        // Drivers leave threads behind. Servers undo what was not committed.
        Runtime.getRuntime().halt(0);
    }

    private static void accept(Request request) throws IOException {
        Session session = sessions.get(request.session);
        switch (request.what) {
            case 'O':
                Session fresh = new Session();
                Session old = sessions.put(request.session, fresh);
                if (old != null) {
                    old.close();
                }
                fresh.handle(request);
                return;
            case 'C':
                if (session != null) {
                    session.cancel();
                }
                request.reply.done();
                return;
            case 'Q':
                sessions.remove(request.session);
                if (session != null) {
                    session.close();
                }
                request.reply.done();
                return;
            default:
                if (session == null) {
                    request.reply.fail(Reply.GONE, "", 0, 0, "not connected", "");
                } else {
                    session.handle(request);
                }
        }
    }
}
