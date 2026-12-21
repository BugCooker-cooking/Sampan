package sampan.database;

import java.io.ByteArrayInputStream;
import java.io.DataInputStream;
import java.io.IOException;
import java.math.BigDecimal;
import java.nio.charset.StandardCharsets;
import java.sql.Date;
import java.sql.PreparedStatement;
import java.sql.SQLException;
import java.sql.Timestamp;
import java.sql.Types;
import java.util.ArrayList;
import java.util.List;

/** Something to do, and where to say what came of it. */
final class Request {
    final char what;
    final String session;
    final Reply reply;
    private final DataInputStream in;

    Request(Wire wire, byte[] bytes) throws IOException {
        in = new DataInputStream(new ByteArrayInputStream(bytes));
        reply = new Reply(wire, in.readInt());
        what = (char) in.readByte();
        session = text();
    }

    int integer() throws IOException {
        return in.readInt();
    }

    boolean flag() throws IOException {
        return in.readBoolean();
    }

    /** A text, or nothing. */
    String text() throws IOException {
        int length = in.readInt();
        if (length < 0) {
            return null;
        }
        byte[] bytes = new byte[length];
        in.readFully(bytes);
        return new String(bytes, StandardCharsets.UTF_8);
    }

    List<String> texts() throws IOException {
        int count = in.readInt();
        List<String> all = new ArrayList<>(count);
        for (int i = 0; i < count; i++) {
            all.add(text());
        }
        return all;
    }

    /** What stands for the question marks of a statement. */
    List<Parameter> parameters() throws IOException {
        int count = in.readInt();
        List<Parameter> all = new ArrayList<>(count);
        for (int i = 0; i < count; i++) {
            all.add(new Parameter((char) in.readByte(), in.readInt(), text()));
        }
        return all;
    }

    /** A value as it was typed, and how the driver wants to have it. */
    static final class Parameter {
        private final char how;
        private final int type;
        private final String text;

        Parameter(char how, int type, String text) {
            this.how = how;
            this.type = type;
            this.text = text;
        }

        void set(PreparedStatement statement, int at) throws SQLException {
            if (text == null) {
                statement.setNull(at, type);
                return;
            }
            switch (how) {
                case 'i':
                    statement.setLong(at, Long.parseLong(text));
                    break;
                case 'd':
                    statement.setBigDecimal(at, new BigDecimal(text));
                    break;
                case 'f':
                    statement.setDouble(at, Double.parseDouble(text));
                    break;
                case 'b':
                    statement.setBoolean(at, Boolean.parseBoolean(text));
                    break;
                case 'y':
                    statement.setDate(at, Date.valueOf(text));
                    break;
                case 't':
                    statement.setTimestamp(at, Timestamp.valueOf(text));
                    break;
                case 'o':
                    // The server makes of it what the column needs.
                    statement.setObject(at, text, Types.OTHER);
                    break;
                default:
                    statement.setString(at, text);
            }
        }
    }
}
