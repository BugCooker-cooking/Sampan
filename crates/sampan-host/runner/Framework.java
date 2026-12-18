package sampan.runner;

import java.util.List;

/** A way to run tests. There is one implementation for each test framework. */
interface Framework {
    /**
     * Runs tests and reports them. Each request starts with a word that says what follows:
     *
     * <pre>
     * class    binary name
     * method   binary name of the class, name, simple names of the parameter types
     * again    what {@link Wire#add} was given as the id, one or two parts
     * package  folder with classes, package or nothing
     * </pre>
     *
     * @return whether nothing has failed
     */
    boolean run(Wire wire, List<String[]> requests) throws Exception;
}
