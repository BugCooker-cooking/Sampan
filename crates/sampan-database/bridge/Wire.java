package sampan.database;

import java.io.BufferedInputStream;
import java.io.BufferedOutputStream;
import java.io.DataInputStream;
import java.io.DataOutputStream;
import java.io.EOFException;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;

/**
 * Both directions consist of frames: a length, the number of the request, a letter that says what
 * it is, and the rest. Texts are UTF-8 with their length in front.
 */
final class Wire {
    private final DataInputStream in;
    private final DataOutputStream out;

    Wire(InputStream in, OutputStream out) {
        this.in = new DataInputStream(new BufferedInputStream(in, 1 << 16));
        this.out = new DataOutputStream(new BufferedOutputStream(out, 1 << 16));
    }

    /** Waits for the next request. There is none once the IDE has closed its end. */
    Request next() throws IOException {
        int length;
        try {
            length = in.readInt();
        } catch (EOFException e) {
            return null;
        }
        byte[] bytes = new byte[length];
        in.readFully(bytes);
        return new Request(this, bytes);
    }

    synchronized void send(int request, char what, byte[] bytes, int length) throws IOException {
        out.writeInt(length + 5);
        out.writeInt(request);
        out.writeByte(what);
        out.write(bytes, 0, length);
        out.flush();
    }
}
