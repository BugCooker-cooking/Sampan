package sampan.database;

import java.io.ByteArrayOutputStream;
import java.io.DataOutputStream;
import java.io.IOException;
import java.nio.charset.StandardCharsets;

/** The answer to one request. A long one leaves in parts. */
final class Reply {
    /** Why something has failed. */
    static final int FAILED = 0;
    static final int CANCELLED = 1;
    /** The connection is no longer there. */
    static final int GONE = 2;
    /** The driver cannot be used. */
    static final int DRIVER = 3;
    /** A change that was meant for one row would have hit another number of them. */
    static final int COUNT = 4;
    static final int STALE = 5;

    private static final int PART = 1 << 18;

    private static final class Bytes extends ByteArrayOutputStream {
        void send(Wire wire, int request, char what) throws IOException {
            wire.send(request, what, buf, count);
            reset();
        }
    }

    private final Wire wire;
    private final int request;
    private final Bytes bytes = new Bytes();
    private final DataOutputStream out = new DataOutputStream(bytes);

    Reply(Wire wire, int request) {
        this.wire = wire;
        this.request = request;
    }

    Reply mark(char mark) throws IOException {
        out.writeByte(mark);
        return this;
    }

    Reply integer(int value) throws IOException {
        out.writeInt(value);
        return this;
    }

    Reply number(long value) throws IOException {
        out.writeLong(value);
        return this;
    }

    Reply flag(boolean value) throws IOException {
        out.writeBoolean(value);
        return this;
    }

    Reply text(String text) throws IOException {
        return binary(text == null ? new byte[0] : text.getBytes(StandardCharsets.UTF_8));
    }

    Reply binary(byte[] value) throws IOException {
        out.writeInt(value.length);
        out.write(value);
        return this;
    }

    /** Sends what there is so far if it is worth it, and says how much that was. */
    int part() throws IOException {
        int size = bytes.size();
        if (size < PART) {
            return 0;
        }
        bytes.send(wire, request, 'R');
        return size;
    }

    void done() throws IOException {
        bytes.send(wire, request, 'D');
    }

    /**
     * @param position where in the statement the mistake is, counted from 1, or 0
     * @param cause what is behind it, if that says more
     */
    void fail(int why, String state, int code, int position, String message, String cause) throws IOException {
        bytes.reset();
        mark((char) why).text(state).integer(code).integer(position).text(message).text(cause);
        bytes.send(wire, request, 'E');
    }
}
