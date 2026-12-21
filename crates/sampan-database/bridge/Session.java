package sampan.database;

import java.io.File;
import java.io.IOException;
import java.net.MalformedURLException;
import java.net.URL;
import java.net.URLClassLoader;
import java.sql.Connection;
import java.sql.DatabaseMetaData;
import java.sql.Driver;
import java.sql.PreparedStatement;
import java.sql.ResultSet;
import java.sql.SQLException;
import java.sql.SQLNonTransientConnectionException;
import java.sql.SQLRecoverableException;
import java.sql.SQLWarning;
import java.sql.Statement;
import java.util.Iterator;
import java.util.List;
import java.util.Map;
import java.util.Properties;
import java.util.ServiceConfigurationError;
import java.util.ServiceLoader;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

/** One connection. What is asked of it happens one after the other, on a thread of its own. */
final class Session {
    /** Some drivers repeat the last count for ever. */
    private static final int MAX_RESULTS = 1000;
    private static final int MAX_WARNINGS = 100;
    /** After so many nanoseconds, the server may have closed the connection. */
    private static final long IDLE = 30_000_000_000L;

    /** Connections with the same jars share the classes of the driver. */
    private static final Map<List<String>, ClassLoader> loaders = new ConcurrentHashMap<>();

    private final ExecutorService worker = Executors.newSingleThreadExecutor(task -> {
        Thread thread = new Thread(task, "connection");
        thread.setDaemon(true);
        return thread;
    });
    private volatile Connection connection;
    private volatile Statement running;
    private volatile boolean isCancelled;
    private volatile boolean isClosed;
    private long lastUsed = System.nanoTime();

    void handle(Request request) {
        worker.execute(() -> {
            isCancelled = false;
            try {
                try {
                    if (request.what != 'O' && System.nanoTime() - lastUsed > IDLE && !isAlive()) {
                        request.reply.fail(Reply.STALE, "", 0, 0, "the connection was closed", "");
                        return;
                    }
                    answer(request);
                } catch (Throwable t) {
                    fail(request.reply, t);
                } finally {
                    lastUsed = System.nanoTime();
                }
            } catch (IOException e) {
                // The IDE is gone, and there is nobody else to tell.
            }
        });
    }

    /** Whether the server still answers. It is asked before anything is sent that counts. */
    private boolean isAlive() {
        try {
            return connection.isValid(5);
        } catch (SQLException e) {
            return false;
        } catch (AbstractMethodError e) {
            return true;
        }
    }

    private void answer(Request request) throws Exception {
        switch (request.what) {
            case 'O':
                open(request);
                break;
            case 'M':
                describe(request);
                break;
            case 'X':
                execute(request);
                break;
            case 'U':
                change(request);
                break;
            case 'T':
                transaction(request);
                break;
            default:
                throw new IllegalArgumentException("unknown request " + request.what);
        }
        request.reply.done();
    }

    /** Stops what is being done, if the driver knows how. This may need a connection of its own. */
    void cancel() {
        isCancelled = true;
        Statement statement = running;
        if (statement != null) {
            aside(() -> statement.cancel());
        }
    }

    void close() {
        isClosed = true;
        cancel();
        worker.shutdown();
        Connection open = connection;
        if (open != null) {
            aside(() -> {
                try {
                    if (!open.getAutoCommit()) {
                        open.rollback();
                    }
                } finally {
                    open.close();
                }
            });
        }
    }

    private interface Task {
        void run() throws Exception;
    }

    private static void aside(Task task) {
        Thread thread = new Thread(() -> {
            try {
                task.run();
            } catch (Throwable t) {
                // It has ended by itself, or it goes on.
            }
        }, "aside");
        thread.setDaemon(true);
        thread.start();
    }

    // ---- connecting --------------------------------------------------------

    private void open(Request request) throws Exception {
        List<String> jars = request.texts();
        String type = request.text();
        String url = request.text();
        Properties properties = new Properties();
        for (int i = request.integer(); i > 0; i--) {
            properties.setProperty(request.text(), request.text());
        }
        boolean isReadOnly = request.flag();

        ClassLoader loader = loaders.computeIfAbsent(jars, Session::load);
        Thread.currentThread().setContextClassLoader(loader);
        Driver driver = driver(loader, type, url);
        Connection opened = driver.connect(url, properties);
        if (opened == null) {
            throw new NoDriver("the driver does not accept " + url);
        }
        connection = opened;
        if (isClosed) {
            opened.close();
            throw new SQLNonTransientConnectionException("not connected");
        }
        if (isReadOnly) {
            try {
                opened.setReadOnly(true);
            } catch (SQLException e) {
                // Only a hint for the server. The IDE checks the statements itself.
            }
        }
        DatabaseMetaData about = opened.getMetaData();
        request.reply
                .text(about.getDatabaseProductName())
                .text(about.getDatabaseProductVersion())
                .text(about.getDriverName())
                .text(about.getDriverVersion())
                .text(quietly(about::getUserName))
                .text(quietly(opened::getCatalog))
                .text(quietly(opened::getSchema));
    }

    private static ClassLoader load(List<String> jars) {
        URL[] urls = new URL[jars.size()];
        for (int i = 0; i < urls.length; i++) {
            try {
                urls[i] = new File(jars.get(i)).toURI().toURL();
            } catch (MalformedURLException e) {
                throw new IllegalArgumentException(e);
            }
        }
        // The parent of this one has the classes of the JDK and nothing else.
        return new URLClassLoader(urls, ClassLoader.getSystemClassLoader().getParent());
    }

    private static Driver driver(ClassLoader loader, String type, String url) throws Exception {
        if (!type.isEmpty()) {
            try {
                Object driver = Class.forName(type, true, loader).getDeclaredConstructor().newInstance();
                if (driver instanceof Driver && ((Driver) driver).acceptsURL(url)) {
                    return (Driver) driver;
                }
            } catch (ClassNotFoundException e) {
                // Another version of the driver, in which it has another name.
            }
        }
        Iterator<Driver> known = ServiceLoader.load(Driver.class, loader).iterator();
        while (true) {
            try {
                if (!known.hasNext()) {
                    throw new NoDriver("no driver accepts " + url);
                }
                Driver driver = known.next();
                if (driver.acceptsURL(url)) {
                    return driver;
                }
            } catch (ServiceConfigurationError e) {
                // Another driver, which lacks something.
            }
        }
    }

    private static final class NoDriver extends Exception {
        NoDriver(String message) {
            super(message);
        }
    }

    private interface Question {
        String ask() throws SQLException;
    }

    /** Old drivers do not know every question. */
    private static String quietly(Question question) {
        try {
            return question.ask();
        } catch (SQLException | AbstractMethodError | UnsupportedOperationException e) {
            return "";
        }
    }

    // ---- statements --------------------------------------------------------

    private void execute(Request request) throws Exception {
        String sql = request.text();
        Cells.Limits limits = new Cells.Limits(
                request.integer(), request.integer(), request.integer(), request.integer());
        int fetch = request.integer();
        // SQL Server would not only return fewer rows after this, but also change fewer.
        boolean isQuery = request.flag();
        // Some databases only send rows bit by bit inside of a transaction.
        boolean needsTransaction = request.flag();
        List<Request.Parameter> parameters = request.parameters();

        boolean isOwn = needsTransaction && connection.getAutoCommit();
        if (isOwn) {
            connection.setAutoCommit(false);
        }
        try (Statement statement = parameters.isEmpty()
                ? connection.createStatement()
                : connection.prepareStatement(sql)) {
            running = statement;
            if (limits.rows > 0 && isQuery) {
                // One more, to know whether that is all.
                statement.setMaxRows(limits.rows + 1);
            }
            if (fetch != 0) {
                statement.setFetchSize(fetch);
            }
            for (int i = 0; i < parameters.size(); i++) {
                parameters.get(i).set((PreparedStatement) statement, i + 1);
            }
            long start = System.nanoTime();
            boolean hasRows = parameters.isEmpty()
                    ? statement.execute(sql)
                    : ((PreparedStatement) statement).execute();
            request.reply.mark('T').number((System.nanoTime() - start) / 1000);
            for (int i = 0; i < MAX_RESULTS; i++) {
                if (hasRows) {
                    try (ResultSet rows = statement.getResultSet()) {
                        Cells.write(request.reply, rows, limits);
                    }
                } else {
                    int count = statement.getUpdateCount();
                    if (count < 0) {
                        break;
                    }
                    request.reply.mark('C').number(count);
                }
                hasRows = statement.getMoreResults();
            }
            warnings(request.reply, statement);
        } finally {
            running = null;
            if (isOwn) {
                connection.rollback();
                connection.setAutoCommit(true);
            }
        }
    }

    private static void warnings(Reply reply, Statement statement) throws IOException {
        try {
            SQLWarning warning = statement.getWarnings();
            for (int i = 0; warning != null && i < MAX_WARNINGS; i++) {
                reply.mark('W').text(warning.getMessage());
                warning = warning.getNextWarning();
            }
        } catch (SQLException e) {
            // Then there is nothing to warn of.
        }
    }

    /** Makes changes that each concern exactly one row: all of them, or none. */
    private void change(Request request) throws Exception {
        boolean wasAutomatic = connection.getAutoCommit();
        if (wasAutomatic) {
            connection.setAutoCommit(false);
        }
        boolean isDone = false;
        try {
            int count = request.integer();
            for (int i = 0; i < count; i++) {
                try (PreparedStatement statement = connection.prepareStatement(request.text())) {
                    running = statement;
                    List<Request.Parameter> parameters = request.parameters();
                    for (int p = 0; p < parameters.size(); p++) {
                        parameters.get(p).set(statement, p + 1);
                    }
                    int changed = statement.executeUpdate();
                    if (changed != 1) {
                        connection.rollback();
                        request.reply.fail(Reply.COUNT, "", changed, i, "", "");
                        throw new Told();
                    }
                }
            }
            if (wasAutomatic) {
                connection.commit();
            }
            isDone = true;
        } finally {
            running = null;
            if (!isDone) {
                connection.rollback();
            }
            if (wasAutomatic) {
                connection.setAutoCommit(true);
            }
        }
    }

    /** The answer is out already. */
    private static final class Told extends Exception {}

    private void transaction(Request request) throws Exception {
        switch (request.text()) {
            case "manual":
                connection.setAutoCommit(false);
                break;
            case "commit":
                connection.commit();
                break;
            case "rollback":
                connection.rollback();
                break;
            default:
                // This commits, so what is still open has to be decided before.
                connection.setAutoCommit(true);
        }
    }

    // ---- structure ---------------------------------------------------------

    private void describe(Request request) throws Exception {
        String what = request.text();
        String catalog = request.text();
        String schema = request.text();
        String name = request.text();
        List<String> kinds = request.texts();
        DatabaseMetaData about = connection.getMetaData();
        try (ResultSet rows = ask(about, what, catalog, schema, name, kinds)) {
            Cells.write(request.reply, rows, new Cells.Limits(0, 0, 0, 0));
        }
    }

    private static ResultSet ask(
            DatabaseMetaData about, String what, String catalog, String schema, String name, List<String> kinds)
            throws SQLException {
        switch (what) {
            case "catalogs":
                return about.getCatalogs();
            case "schemas":
                return about.getSchemas();
            case "tables":
                return about.getTables(catalog, schema, name, kinds.isEmpty() ? null : kinds.toArray(new String[0]));
            case "columns":
                return about.getColumns(catalog, schema, name, null);
            case "primary":
                return about.getPrimaryKeys(catalog, schema, name);
            case "indexes":
                return about.getIndexInfo(catalog, schema, name, false, true);
            case "foreign":
                return about.getImportedKeys(catalog, schema, name);
            case "referring":
                return about.getExportedKeys(catalog, schema, name);
            case "procedures":
                return about.getProcedures(catalog, schema, name);
            case "functions":
                return about.getFunctions(catalog, schema, name);
            default:
                throw new IllegalArgumentException("unknown question " + what);
        }
    }

    // ---- mistakes ----------------------------------------------------------

    private void fail(Reply reply, Throwable why) throws IOException {
        if (why instanceof Told) {
            return;
        }
        String state = "";
        int code = 0;
        int kind = Reply.FAILED;
        if (why instanceof SQLException) {
            SQLException e = (SQLException) why;
            state = e.getSQLState() == null ? "" : e.getSQLState();
            code = e.getErrorCode();
            boolean isGone = state.startsWith("08")
                    || why instanceof SQLNonTransientConnectionException
                    || why instanceof SQLRecoverableException;
            kind = isGone ? Reply.GONE : Reply.FAILED;
        } else if (why instanceof NoDriver || why instanceof LinkageError || why instanceof ReflectiveOperationException) {
            kind = Reply.DRIVER;
        }
        if (isCancelled && connection != null) {
            kind = Reply.CANCELLED;
        }
        Throwable root = why;
        while (root.getCause() != null && root.getCause() != root) {
            root = root.getCause();
        }
        String message = why instanceof SQLException && why.getMessage() != null ? why.getMessage() : why.toString();
        String cause = root == why ? "" : root.getMessage() == null ? root.toString() : root.getMessage();
        reply.fail(kind, state, code, position(why), message, cause);
    }

    /** PostgreSQL and its relatives know where in the statement the mistake is. */
    private static int position(Throwable why) {
        try {
            Object message = why.getClass().getMethod("getServerErrorMessage").invoke(why);
            return message == null ? 0 : (Integer) message.getClass().getMethod("getPosition").invoke(message);
        } catch (ReflectiveOperationException | RuntimeException e) {
            return 0;
        }
    }
}
