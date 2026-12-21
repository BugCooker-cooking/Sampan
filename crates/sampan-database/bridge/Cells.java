package sampan.database;

import java.io.IOException;
import java.io.Reader;
import java.sql.Blob;
import java.sql.ResultSet;
import java.sql.ResultSetMetaData;
import java.sql.SQLException;
import java.sql.SQLFeatureNotSupportedException;
import java.sql.Types;
import java.util.Arrays;

/** Rows as they are shown: every value is a text, nothing, or the start of something binary. */
final class Cells {
    private static final int SMALL = 4096;

    private Cells() {}

    /** How much is read at most. 0 is everything. */
    static final class Limits {
        final int rows;
        /** Characters of one value. */
        final int text;
        /** Bytes of one value that is no text. */
        final int bytes;
        /** Bytes of all rows. */
        final int total;

        Limits(int rows, int text, int bytes, int total) {
            this.rows = rows;
            this.text = text;
            this.bytes = bytes;
            this.total = total;
        }
    }

    static void write(Reply reply, ResultSet rows, Limits limits) throws SQLException, IOException {
        ResultSetMetaData about = rows.getMetaData();
        int count = about.getColumnCount();
        int[] types = new int[count];
        boolean[] areFlags = new boolean[count];
        reply.mark('S').integer(count);
        for (int i = 0; i < count; i++) {
            int column = i + 1;
            String type = text(() -> about.getColumnTypeName(column));
            types[i] = about.getColumnType(column);
            areFlags[i] = types[i] == Types.BOOLEAN || type.equalsIgnoreCase("bool");
            reply.text(text(() -> about.getColumnLabel(column)))
                    .text(text(() -> about.getColumnName(column)))
                    .text(text(() -> about.getTableName(column)))
                    .text(text(() -> about.getSchemaName(column)))
                    .text(text(() -> about.getCatalogName(column)))
                    .integer(types[i])
                    .text(type)
                    .integer(number(() -> about.getPrecision(column)))
                    .integer(number(() -> about.getScale(column)));
        }
        int read = 0;
        int sent = 0;
        boolean isCut = false;
        while (rows.next()) {
            if (limits.rows > 0 && read == limits.rows || limits.total > 0 && sent > limits.total) {
                isCut = true;
                break;
            }
            reply.mark('r');
            for (int i = 0; i < count; i++) {
                cell(reply, rows, i + 1, types[i], areFlags[i], limits);
            }
            read++;
            sent += reply.part();
        }
        reply.mark('e').flag(isCut);
    }

    private static void cell(Reply reply, ResultSet rows, int i, int type, boolean isFlag, Limits limits)
            throws IOException {
        int limit = limits.text;
        try {
            if (isFlag) {
                boolean value = rows.getBoolean(i);
                text(reply, rows.wasNull() ? null : String.valueOf(value), limit);
                return;
            }
            switch (type) {
                case Types.BINARY:
                case Types.VARBINARY:
                case Types.LONGVARBINARY:
                    binary(reply, rows.getBytes(i), limits.bytes);
                    return;
                case Types.BLOB:
                    blob(reply, rows, i, limits.bytes);
                    return;
                case Types.CLOB:
                case Types.NCLOB:
                case Types.LONGVARCHAR:
                case Types.LONGNVARCHAR:
                    characters(reply, rows, i, limit);
                    return;
                case Types.TIMESTAMP:
                    String when = rows.getString(i);
                    // Some drivers add a tenth of a second that nobody has stored.
                    text(reply, when != null && when.endsWith(".0") ? when.substring(0, when.length() - 2) : when, limit);
                    return;
                default:
                    text(reply, rows.getString(i), limit);
            }
        } catch (SQLException | RuntimeException e) {
            // One bad value is no reason to withhold the others.
            reply.mark('!').text(String.valueOf(e.getMessage()));
        }
    }

    private static void text(Reply reply, String value, int limit) throws IOException {
        if (value == null) {
            reply.mark('0');
        } else if (limit > 0 && value.length() > limit) {
            reply.mark('c').number(value.length()).text(value.substring(0, whole(value, limit)));
        } else {
            reply.mark('t').text(value);
        }
    }

    /** Characters beyond the first 65536 are stored as two, which belong together. */
    private static int whole(CharSequence value, int end) {
        return Character.isHighSurrogate(value.charAt(end - 1)) ? end - 1 : end;
    }

    /** A long text may be too long to have all of it in memory. */
    private static void characters(Reply reply, ResultSet rows, int i, int limit) throws SQLException, IOException {
        if (limit == 0) {
            text(reply, rows.getString(i), 0);
            return;
        }
        Reader reader;
        try {
            reader = rows.getCharacterStream(i);
        } catch (SQLFeatureNotSupportedException | UnsupportedOperationException e) {
            text(reply, rows.getString(i), limit);
            return;
        }
        if (reader == null) {
            reply.mark('0');
            return;
        }
        StringBuilder text = new StringBuilder();
        char[] buffer = new char[SMALL];
        try {
            while (text.length() <= limit) {
                int length = reader.read(buffer);
                if (length < 0) {
                    reply.mark('t').text(text.toString());
                    return;
                }
                text.append(buffer, 0, length);
            }
        } finally {
            reader.close();
        }
        // Nobody knows how long it is without reading all of it.
        reply.mark('c').number(-1).text(text.substring(0, whole(text, limit)));
    }

    private static void blob(Reply reply, ResultSet rows, int i, int limit) throws SQLException, IOException {
        Blob blob;
        try {
            blob = rows.getBlob(i);
        } catch (SQLException | UnsupportedOperationException e) {
            binary(reply, rows.getBytes(i), limit);
            return;
        }
        if (blob == null) {
            reply.mark('0');
            return;
        }
        long length = blob.length();
        long wanted = Math.min(length, limit > 0 ? limit : Integer.MAX_VALUE);
        byte[] start = length == 0 ? new byte[0] : blob.getBytes(1, (int) wanted);
        reply.mark('b').number(length).binary(start);
    }

    private static void binary(Reply reply, byte[] bytes, int limit) throws IOException {
        if (bytes == null) {
            reply.mark('0');
            return;
        }
        boolean isWhole = limit == 0 || bytes.length <= limit;
        reply.mark('b').number(bytes.length).binary(isWhole ? bytes : Arrays.copyOf(bytes, limit));
    }

    private interface Text {
        String get() throws SQLException;
    }

    private interface Number {
        int get() throws SQLException;
    }

    private static String text(Text question) {
        try {
            return question.get();
        } catch (SQLException | RuntimeException e) {
            return "";
        }
    }

    private static int number(Number question) {
        try {
            return question.get();
        } catch (SQLException | RuntimeException e) {
            return 0;
        }
    }
}
